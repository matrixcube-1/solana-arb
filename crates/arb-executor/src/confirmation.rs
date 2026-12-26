//! Confirmation-based PnL accounting.
//!
//! [AUDIT-FIX E] Before this module the live path credited the solver's
//! *estimated* PnL the instant a relay accepted the submission — without
//! waiting for the tx to land, succeed, or revert. `submitted` is not
//! `realized`: a dropped tx costs nothing, a reverted tx costs only the
//! base fee, and a landed tx realizes whatever the on-chain balance
//! delta actually was.
//!
//! This module measures the realized delta from the transaction meta:
//! `payer lamports delta` + `wSOL token delta on accounts owned by the
//! payer`. Borrow/repay nets to ~0 inside the same tx (flash loan), so
//! the hub-mint delta IS the cycle's realized PnL minus fees/tip — no
//! oracle needed. Other mints are ignored: cycles that would end holding
//! a non-SOL asset are out of scope for the hub-balance ledger.
//!
//! Feature-gated: everything under `real` requires `solana` (RPC client +
//! transaction-status types). The pure delta logic is feature-free so
//! unit tests exercise it on every build.

use std::time::Duration;

/// Give up watching a signature after this long without a cluster
/// status. Solana transactions expire ~150 slots (~60-75 s) after their
/// blockhash; past this window a missing status means "never landed".
pub const CONFIRM_TIMEOUT: Duration = Duration::from_secs(90);
/// Standard SPL Token account (165 B) rent-exempt minimum in lamports (SIMD-0437).
pub const ATA_RENT_LAMPORTS: u64 = 1_488_440;
/// Standard SPL Token account (165 B) rent-exempt minimum in SOL (SIMD-0437).
pub const ATA_RENT_SOL: f64 = 0.001_488_440;
/// Token-2022 account with `ImmutableOwner` (170 B+) conservative rent-exempt minimum (SIMD-0437).
pub const TOKEN_2022_ATA_RENT_LAMPORTS: u64 = 1_574_800;
/// Token-2022 program ID.
pub const TOKEN_2022_PROGRAM: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";

/// Check raw SPL Token / Token-2022 account bytes for safe `CloseAccount` eligibility
/// (mirrors Token-2022 `.closable()` constraints: `Initialized`, closeAuthority None or `payer`,
/// `withheldAmount == 0`, not mid-transfer hook, no non-zero confidential balances).
pub fn is_token_account_closable_raw(raw: &[u8], payer: &[u8; 32]) -> bool {
    if raw.len() < 165 || raw.len() == 355 {
        return false;
    }
    if raw[108] != 1 {
        return false;
    }
    let close_auth_tag = u32::from_le_bytes([raw[129], raw[130], raw[131], raw[132]]);
    if close_auth_tag == 1 {
        if &raw[133..165] != payer {
            return false;
        }
    } else if close_auth_tag == 0 {
        if &raw[32..64] != payer {
            return false;
        }
    } else {
        return false;
    }
    if raw.len() > 165 {
        if raw[165] != 2 {
            return false;
        }
        let mut pos = 166usize;
        while pos + 4 <= raw.len() {
            let ext_type = u16::from_le_bytes([raw[pos], raw[pos + 1]]);
            let ext_len = u16::from_le_bytes([raw[pos + 2], raw[pos + 3]]) as usize;
            if ext_type == 0 {
                break;
            }
            let val_start = pos + 4;
            let Some(val_end) = val_start.checked_add(ext_len) else {
                return false;
            };
            let Some(val) = raw.get(val_start..val_end) else {
                return false;
            };
            match ext_type {
                // TransferFeeAmount: withheld_amount (u64 LE @ 0..8) must be 0.
                2 => {
                    if val.len() < 8 || val[0..8] != [0u8; 8] {
                        return false;
                    }
                }
                // ConfidentialTransferAccount (ext_type = 5, 295 B in spl-token-2022):
                // matches ConfidentialTransferAccount::closable() — pending_lo (33..97),
                // pending_hi (97..161), and available_balance (161..225) must all be zero.
                5 => {
                    if val.len() < 295 {
                        return false;
                    }
                    let pending_lo_nz = val[33..97].iter().any(|&b| b != 0);
                    let pending_hi_nz = val[97..161].iter().any(|&b| b != 0);
                    let avail_nz = val[161..225].iter().any(|&b| b != 0);
                    if pending_lo_nz || pending_hi_nz || avail_nz {
                        return false;
                    }
                }
                // TransferHookAccount (ext_type = 15): transferring flag must be 0.
                15 => {
                    if val.first().copied().unwrap_or(1) != 0 {
                        return false;
                    }
                }
                // ConfidentialTransferFeeAmount (ext_type = 17): withheld encrypted amount must be all zero.
                17 => {
                    if val.iter().any(|&b| b != 0) {
                        return false;
                    }
                }
                _ => {}
            }
            pos = val_end;
        }
    }
    true
}

/// Check `jsonParsed` SPL Token / Token-2022 `info` JSON for safe `CloseAccount` eligibility.
pub fn is_token_account_closable_parsed(info: &serde_json::Value, payer_b58: &str) -> bool {
    if info.get("state").and_then(|v| v.as_str()) != Some("initialized") {
        return false;
    }
    match info.get("closeAuthority") {
        Some(serde_json::Value::String(close_auth)) => {
            if close_auth != payer_b58 {
                return false;
            }
        }
        Some(serde_json::Value::Null) | None => {
            if info.get("owner").and_then(|v| v.as_str()) != Some(payer_b58) {
                return false;
            }
        }
        Some(_) => return false,
    }
    if let Some(exts) = info.get("extensions").and_then(|v| v.as_array()) {
        for ext in exts {
            let Some(kind) = ext.get("extension").and_then(|v| v.as_str()) else {
                continue;
            };
            let st = ext.get("state");
            match kind {
                "transferFeeAmount" => {
                    let withheld = st
                        .and_then(|s| s.get("withheldAmount"))
                        .and_then(|v| {
                            v.as_u64()
                                .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
                        })
                        .unwrap_or(1);
                    if withheld != 0 {
                        return false;
                    }
                }
                "transferHookAccount" => {
                    if st
                        .and_then(|s| s.get("transferring"))
                        .and_then(|v| v.as_bool())
                        != Some(false)
                    {
                        return false;
                    }
                }
                "confidentialTransferAccount" | "confidentialTransferFeeAmount" => {
                    // Fail closed on parsed confidential extensions (encrypted balances cannot be proven zero in JSON).
                    return false;
                }
                _ => {}
            }
        }
    }
    true
}

/// A token-account balance change attributed to one account in a tx.
/// `delta_ui` is `post - pre` in UI (decimal-adjusted) units — SOL units
/// for wSOL. `owner` is the token account's authority, when the meta
/// reported it.
#[derive(Debug, Clone)]
pub struct OwnedTokenDelta {
    pub mint: String,
    pub owner: Option<String>,
    pub delta_ui: f64,
}

/// Parse a raw SPL token amount string (`amount` + `decimals`) into UI units
/// **before** falling back to JSON `ui_amount`, avoiding RPC float truncation
/// on large balances.
#[inline]
pub fn parse_token_amount_ui(amount: &str, decimals: u8, ui_amount_fallback: Option<f64>) -> f64 {
    if let Ok(raw) = amount.trim().parse::<i128>() {
        return raw as f64 / 10f64.powi(decimals as i32);
    }
    ui_amount_fallback.unwrap_or(0.0)
}

/// Exact integer-first SPL token balance delta `post - pre` in UI units.
///
/// Subtracts raw `i128` base-unit strings BEFORE dividing by `10^decimals`
/// whenever decimals match, eliminating both JSON `uiAmount` float rounding
/// AND IEEE-754 catastrophic cancellation on large wSOL/vault balances.
#[inline]
pub fn token_balance_delta_ui(
    pre: Option<(&str, u8, Option<f64>)>,
    post: Option<(&str, u8, Option<f64>)>,
) -> f64 {
    match (pre, post) {
        (Some((pre_amt, pre_dec, pre_ui)), Some((post_amt, post_dec, post_ui))) => {
            if pre_dec == post_dec {
                if let (Ok(r_pre), Ok(r_post)) = (
                    pre_amt.trim().parse::<i128>(),
                    post_amt.trim().parse::<i128>(),
                ) {
                    return (r_post - r_pre) as f64 / 10f64.powi(post_dec as i32);
                }
            }
            parse_token_amount_ui(post_amt, post_dec, post_ui)
                - parse_token_amount_ui(pre_amt, pre_dec, pre_ui)
        }
        (None, Some((post_amt, post_dec, post_ui))) => {
            parse_token_amount_ui(post_amt, post_dec, post_ui)
        }
        (Some((pre_amt, pre_dec, pre_ui)), None) => {
            -parse_token_amount_ui(pre_amt, pre_dec, pre_ui)
        }
        (None, None) => 0.0,
    }
}

/// Realized hub-balance delta (SOL units) for `payer` from a landed tx.
///
/// `lamports_post - lamports_pre` captures the base fee, priority fee,
/// tip transfer and any native-SOL leg output — on a reverted tx all
/// instructions unwind, leaving exactly `-fee`. The wSOL term adds the
/// change on the payer's wrapped-SOL accounts (borrow fills and repay
/// drains cancel out; the residual is the cycle profit).
pub fn realized_delta_sol(
    lamports_pre: u64,
    lamports_post: u64,
    token_deltas: &[OwnedTokenDelta],
    payer: &str,
    wsol_mint: &str,
) -> f64 {
    realized_delta_sol_with_ata_rent(lamports_pre, lamports_post, 0, token_deltas, payer, wsol_mint)
}

/// Realized hub-balance delta neutralizing recoverable rent (`1,488,440`
/// lamports/ATA under SIMD-0437) transferred out of `payer` into newly initialized
/// payer-owned ATAs (`CreateIdempotent`), preventing `RiskManager` from
/// booking first-seen ATA creation rent as a fake trading loss.
pub fn realized_delta_sol_with_ata_rent(
    lamports_pre: u64,
    lamports_post: u64,
    newly_funded_payer_ata_rent_lamports: u64,
    token_deltas: &[OwnedTokenDelta],
    payer: &str,
    wsol_mint: &str,
) -> f64 {
    let lamport_delta = (lamports_post as i128 + newly_funded_payer_ata_rent_lamports as i128)
        - lamports_pre as i128;
    let wsol_delta: f64 = token_deltas
        .iter()
        .filter(|d| d.mint == wsol_mint && d.owner.as_deref() == Some(payer))
        .map(|d| d.delta_ui)
        .sum();
    lamport_delta as f64 / 1e9 + wsol_delta
}

#[cfg(feature = "solana")]
pub mod real {
    use std::time::Duration;
    use super::{OwnedTokenDelta, CONFIRM_TIMEOUT};
    use solana_client::nonblocking::rpc_client::RpcClient;
    use solana_sdk::{pubkey::Pubkey, signature::Signature};
    use std::collections::HashMap;
    use std::time::Instant;
    use tracing::warn;

    /// Cluster-side verdict for one submitted signature.
    pub enum SigVerdict {
        /// `getSignatureStatuses` → confirmed/finalized, `err: null`.
        ConfirmedOk,
        /// Landed but reverted — `err` non-null. Base fee was charged.
        ConfirmedErr(String),
        /// No status yet — still in flight or already dropped.
        Pending,
    }

    /// A submitted-but-unsettled tx awaiting its on-chain verdict.
    pub struct PendingTx {
        pub sig: Signature,
        pub sig_str: String,
        pub submitted_at: Instant,
        /// Estimated PnL kept for logging only — never credited.
        pub expected_pnl: f64,
    }

    impl PendingTx {
        pub fn new(
            sig_str: &str,
            expected_pnl: f64,
        ) -> Option<Self> {
            sig_str.parse::<Signature>().ok().map(|sig| Self {
                sig,
                sig_str: sig_str.to_string(),
                submitted_at: Instant::now(),
                expected_pnl,
            })
        }

        pub fn expired(&self) -> bool {
            self.submitted_at.elapsed() > CONFIRM_TIMEOUT
        }
    }

    /// One non-blocking status probe. RPC errors map to `Pending` so a
    /// flaky endpoint never drops a sig that may still land; expiry is
    /// the caller's call (`PendingTx::expired`).
    pub async fn probe_status(rpc: &RpcClient, sig: &Signature) -> SigVerdict {
        probe_status_with_slot(rpc, sig).await.0
    }

    /// Non-blocking status probe returning `(SigVerdict, landed_slot)`.
    pub async fn probe_status_with_slot(
        rpc: &RpcClient,
        sig: &Signature,
    ) -> (SigVerdict, Option<u64>) {
        arb_metrics::count_rpc(arb_metrics::RpcMethod::GetSignatureStatus);
        match rpc.get_signature_statuses(&[*sig]).await {
            Ok(resp) => match resp.value.into_iter().next().flatten() {
                Some(st) => {
                    let slot = Some(st.slot);
                    match st.err {
                        None => (SigVerdict::ConfirmedOk, slot),
                        Some(e) => (SigVerdict::ConfirmedErr(e.to_string()), slot),
                    }
                }
                None => (SigVerdict::Pending, None),
            },
            Err(_) => (SigVerdict::Pending, None),
        }
    }

    /// Realized hub delta from a *landed* tx's meta. `Err` on RPC/parse
    /// failure — caller decides whether a fallback estimate applies.
    pub async fn fetch_realized_delta_sol(
        rpc: &RpcClient,
        sig: &Signature,
        payer: &Pubkey,
        wsol_mint: &str,
    ) -> Result<f64, String> {
        use solana_rpc_client_api::config::RpcTransactionConfig;
        use solana_sdk::commitment_config::CommitmentConfig;
        use solana_transaction_status::{
            EncodedTransaction, UiMessage, UiTransactionEncoding,
        };

        arb_metrics::count_rpc(arb_metrics::RpcMethod::GetTransaction);
        let tx_cfg = RpcTransactionConfig {
            encoding: Some(UiTransactionEncoding::Json),
            commitment: Some(CommitmentConfig::confirmed()),
            max_supported_transaction_version: Some(1),
        };
        let tx = rpc
            .get_transaction_with_config(sig, tx_cfg)
            .await
            .map_err(|e| {
                format!(
                    "getTransaction {}: {}",
                    sig,
                    arb_config::redact_url(&e.to_string())
                )
            })?;
        let meta = tx
            .transaction
            .meta
            .as_ref()
            .ok_or_else(|| format!("tx {} has no meta", sig))?;
        if let Some(status_err) = &meta.err {
            warn!(
                "[CONFIRM] tx {} landed with err={:?} — realized delta is -fee only",
                sig, status_err
            );
        }

        // Locate the payer's index in the flattened account list — the
        // message's first signer is the fee payer, but we resolve by
        // pubkey so a multisig-funded tx still attributes correctly.
        let payer_idx = match &tx.transaction.transaction {
            EncodedTransaction::Json(ui_tx) => match &ui_tx.message {
                UiMessage::Parsed(m) => m
                    .account_keys
                    .iter()
                    .position(|k| k.pubkey == payer.to_string()),
                UiMessage::Raw(m) => m
                    .account_keys
                    .iter()
                    .position(|k| k == &payer.to_string()),
            },
            _ => None,
        }
        .ok_or_else(|| format!("tx {} meta: payer not in account_keys", sig))?;

        let lamports_pre = *meta
            .pre_balances
            .get(payer_idx)
            .ok_or_else(|| format!("pre_balances[{}] missing", payer_idx))?;
        let lamports_post = *meta
            .post_balances
            .get(payer_idx)
            .ok_or_else(|| format!("post_balances[{}] missing", payer_idx))?;

        // Merge pre/post token balances keyed by account_index.
        // `OptionSerializer` is not an Option — convert explicitly.
        let pre_vec: Option<&Vec<solana_transaction_status::UiTransactionTokenBalance>> =
            meta.pre_token_balances.as_ref().into();
        let post_vec: Option<&Vec<solana_transaction_status::UiTransactionTokenBalance>> =
            meta.post_token_balances.as_ref().into();
        let pre_by_idx: HashMap<u8, &solana_transaction_status::UiTransactionTokenBalance> = pre_vec
            .map(|v| v.iter().map(|b| (b.account_index, b)).collect())
            .unwrap_or_default();
        let post_by_idx: HashMap<u8, &solana_transaction_status::UiTransactionTokenBalance> = post_vec
            .map(|v| v.iter().map(|b| (b.account_index, b)).collect())
            .unwrap_or_default();

        fn as_tuple(
            b: &solana_transaction_status::UiTransactionTokenBalance,
        ) -> (&str, u8, Option<f64>) {
            (
                b.ui_token_amount.amount.as_str(),
                b.ui_token_amount.decimals,
                b.ui_token_amount.ui_amount,
            )
        }

        let mut deltas = Vec::new();
        for (idx, post) in &post_by_idx {
            let pre_tup = pre_by_idx.get(idx).map(|p| as_tuple(p));
            deltas.push(OwnedTokenDelta {
                mint: post.mint.clone(),
                owner: post.owner.as_ref().map(|o| o.to_string()),
                delta_ui: super::token_balance_delta_ui(pre_tup, Some(as_tuple(post))),
            });
        }
        for (idx, pre) in &pre_by_idx {
            if !post_by_idx.contains_key(idx) {
                deltas.push(OwnedTokenDelta {
                    mint: pre.mint.clone(),
                    owner: pre.owner.as_ref().map(|o| o.to_string()),
                    delta_ui: super::token_balance_delta_ui(Some(as_tuple(pre)), None),
                });
            }
        }

        let payer_str = payer.to_string();
        let mut newly_funded_ata_rent_lamports: u64 = 0;
        for (idx, post_tb) in &post_by_idx {
            let idx_usize = usize::from(*idx);
            if idx_usize == payer_idx {
                continue;
            }
            if post_tb.owner.as_ref().map(|o| o.as_str()) != Some(payer_str.as_str()) {
                continue;
            }
            if meta.pre_balances.get(idx_usize).copied() == Some(0) {
                let post_lam = meta.post_balances.get(idx_usize).copied().unwrap_or(0);
                let rent_only = if post_tb.mint == wsol_mint {
                    let wsol_raw = post_tb.ui_token_amount.amount.trim().parse::<u64>().unwrap_or(0);
                    post_lam.saturating_sub(wsol_raw)
                } else {
                    post_lam
                };
                newly_funded_ata_rent_lamports =
                    newly_funded_ata_rent_lamports.saturating_add(rent_only);
            }
        }

        Ok(super::realized_delta_sol_with_ata_rent(
            lamports_pre,
            lamports_post,
            newly_funded_ata_rent_lamports,
            &deltas,
            &payer_str,
            wsol_mint,
        ))
    }

    /// Build an SPL Token `CloseAccount` instruction sweeping `wsol_ata`'s wrapped
    /// SOL + rent lamports directly into `payer`'s Native SOL balance.
    pub fn close_wsol_ata_ix(
        payer: &Pubkey,
        wsol_ata: &Pubkey,
    ) -> solana_sdk::instruction::Instruction {
        use solana_sdk::instruction::{AccountMeta, Instruction};
        let token_program: Pubkey = crate::solana_tx::TOKEN_PROGRAM
            .parse()
            .expect("valid SPL Token program constant");
        Instruction {
            program_id: token_program,
            accounts: vec![
                AccountMeta::new(*wsol_ata, false),
                AccountMeta::new(*payer, false),
                AccountMeta::new_readonly(*payer, true),
            ],
            data: vec![9u8], // spl_token::instruction::TokenInstruction::CloseAccount
        }
    }

    /// Build an SPL Token `Burn` instruction (`tag = 8`) to clear sub-cent residual
    /// intermediate dust prior to `CloseAccount` rent reclamation.
    pub fn burn_spl_token_ix(
        ata: &Pubkey,
        mint: &Pubkey,
        owner: &Pubkey,
        amount: u64,
    ) -> solana_sdk::instruction::Instruction {
        use solana_sdk::instruction::{AccountMeta, Instruction};
        let token_program: Pubkey = crate::solana_tx::TOKEN_PROGRAM
            .parse()
            .expect("valid SPL Token program constant");
        let mut data = Vec::with_capacity(9);
        data.push(8u8); // spl_token::instruction::TokenInstruction::Burn
        data.extend_from_slice(&amount.to_le_bytes());
        Instruction {
            program_id: token_program,
            accounts: vec![
                AccountMeta::new(*ata, false),
                AccountMeta::new(*mint, false),
                AccountMeta::new_readonly(*owner, true),
            ],
            data,
        }
    }

    /// Pure state transition for `send_and_confirm_via_statuses` (zero network I/O, unit-testable).
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum StatusPollVerdict {
        Confirmed,
        Failed(String),
        Expired,
        Pending,
    }

    /// Evaluate a single `getSignatureStatuses(searchTransactionHistory=false)` + `getBlockHeight(confirmed)` poll.
    #[inline]
    pub fn evaluate_status_poll(
        status_opt: Option<(bool /* satisfies_confirmed */, Option<String> /* err */)>,
        current_block_height_confirmed: Option<u64>,
        last_valid_block_height: u64,
    ) -> StatusPollVerdict {
        if let Some((is_confirmed, err_opt)) = status_opt {
            if let Some(e) = err_opt {
                return StatusPollVerdict::Failed(e);
            }
            if is_confirmed {
                return StatusPollVerdict::Confirmed;
            }
        }
        if let Some(bh) = current_block_height_confirmed {
            if bh > last_valid_block_height {
                return StatusPollVerdict::Expired;
            }
        }
        StatusPollVerdict::Pending
    }

    /// Send and confirm a transaction **without** calling `isBlockhashValid` (`-32601` on ERPC Unlimited RPC).
    /// Uses `sendTransaction`, `getSignatureStatuses(searchTransactionHistory=false)`, and
    /// `getBlockHeight(confirmed)` against the matching `confirmed` `last_valid_block_height`.
    pub async fn send_and_confirm_via_statuses(
        rpc: &RpcClient,
        tx: &solana_sdk::transaction::Transaction,
        last_valid_block_height: u64,
        timeout: Duration,
    ) -> Result<Signature, String> {
        let confirmed = solana_sdk::commitment_config::CommitmentConfig::confirmed();
        let send_cfg = solana_rpc_client_api::config::RpcSendTransactionConfig {
            preflight_commitment: Some(confirmed.commitment),
            ..Default::default()
        };
        arb_metrics::count_rpc(arb_metrics::RpcMethod::Other);
        let sig = rpc
            .send_transaction_with_config(tx, send_cfg)
            .await
            .map_err(|e| format!("sendTransaction: {}", arb_config::redact_url(&e.to_string())))?;

        let started = std::time::Instant::now();
        let mut last_resend = started;
        loop {
            if started.elapsed() >= timeout {
                return Err(format!("confirmation timeout after {}s for sig {}", timeout.as_secs(), sig));
            }
            tokio::time::sleep(Duration::from_millis(arb_config::DEFAULT_SLOT_DURATION_MS)).await;
            let status_opt = match rpc.get_signature_statuses(&[sig]).await {
                Ok(resp) => resp.value.into_iter().next().flatten().map(|st| {
                    let ok = st.satisfies_commitment(confirmed);
                    let err_s = st.err.map(|e| format!("{e:?}"));
                    (ok, err_s)
                }),
                Err(_) => None,
            };
            let bh_opt = rpc.get_block_height_with_commitment(confirmed).await.ok();
            match evaluate_status_poll(status_opt, bh_opt, last_valid_block_height) {
                StatusPollVerdict::Confirmed => return Ok(sig),
                StatusPollVerdict::Failed(e) => return Err(format!("tx failed on-chain: {e}")),
                StatusPollVerdict::Expired => {
                    return Err(format!(
                        "blockhash expired (confirmed bh > {last_valid_block_height}) for sig {sig}"
                    ));
                }
                StatusPollVerdict::Pending => {
                    if last_resend.elapsed() >= Duration::from_secs(2) {
                        let _ = rpc.send_transaction_with_config(tx, send_cfg).await;
                        last_resend = std::time::Instant::now();
                    }
                }
            }
        }
    }

    fn cached_spl_token_rent_slot() -> &'static std::sync::Mutex<Option<(std::time::Instant, u64)>> {
        static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<(std::time::Instant, u64)>>> =
            std::sync::OnceLock::new();
        CACHE.get_or_init(|| std::sync::Mutex::new(None))
    }

    /// Fetch SPL Token account rent exemption with a 10-minute in-process cache.
    async fn fetch_spl_token_rent_cached(read_rpc: &RpcClient) -> Result<u64, String> {
        const SPL_TOKEN_ACCOUNT_LEN: usize = 165;
        const RENT_CACHE_TTL: Duration = Duration::from_secs(600);
        if let Ok(guard) = cached_spl_token_rent_slot().lock() {
            if let Some((ts, lamports)) = *guard {
                if ts.elapsed() < RENT_CACHE_TTL && lamports > 0 {
                    return Ok(lamports);
                }
            }
        }
        let rent = read_rpc
            .get_minimum_balance_for_rent_exemption(SPL_TOKEN_ACCOUNT_LEN)
            .await
            .map_err(|e| {
                format!(
                    "rent exemption (rebalance): {}",
                    arb_config::redact_url(&e.to_string())
                )
            })?;
        if let Ok(mut guard) = cached_spl_token_rent_slot().lock() {
            *guard = Some((std::time::Instant::now(), rent));
        }
        Ok(rent)
    }

    /// Build a Token / Token-2022 `CloseAccount` instruction (`tag = 9`) under `token_program`.
    pub fn close_token_account_ix(
        token_program: &Pubkey,
        payer: &Pubkey,
        ata: &Pubkey,
    ) -> solana_sdk::instruction::Instruction {
        use solana_sdk::instruction::{AccountMeta, Instruction};
        Instruction {
            program_id: *token_program,
            accounts: vec![
                AccountMeta::new(*ata, false),
                AccountMeta::new(*payer, false),
                AccountMeta::new_readonly(*payer, true),
            ],
            data: vec![9u8], // CloseAccount
        }
    }

    /// Build a Token / Token-2022 `BurnChecked` instruction (`tag = 15`) under `token_program`.
    pub fn burn_checked_token_ix(
        token_program: &Pubkey,
        ata: &Pubkey,
        mint: &Pubkey,
        owner: &Pubkey,
        amount: u64,
        decimals: u8,
    ) -> solana_sdk::instruction::Instruction {
        use solana_sdk::instruction::{AccountMeta, Instruction};
        let mut data = Vec::with_capacity(10);
        data.push(15u8); // BurnChecked
        data.extend_from_slice(&amount.to_le_bytes());
        data.push(decimals);
        Instruction {
            program_id: *token_program,
            accounts: vec![
                AccountMeta::new(*ata, false),
                AccountMeta::new(*mint, false),
                AccountMeta::new_readonly(*owner, true),
            ],
            data,
        }
    }

    /// Open non-wSOL intermediate ATA metadata returned by [`fetch_open_intermediate_atas_with_program`].
    #[derive(Debug, Clone)]
    pub struct OpenIntermediateAta {
        pub ata: Pubkey,
        pub mint: Pubkey,
        pub raw_amount: u64,
        pub lamports: u64,
        pub decimals: Option<u8>,
        pub token_program: Pubkey,
    }

    /// Detailed outcome of a `#E2` dust intermediate ATA reclaim sweep.
    #[derive(Debug, Clone, Default)]
    pub struct ReclaimedDustAtas {
        /// `(ata_pubkey, reclaimed_lamports)` for every ATA confirmed closed on-chain.
        pub closed_atas: Vec<(Pubkey, u64)>,
        pub lamports_reclaimed: u64,
        pub tx_count: usize,
        pub partial_err: Option<String>,
    }

    const CANONICAL_WSOL_MINT: Pubkey =
        solana_sdk::pubkey!("So11111111111111111111111111111111111111112");
    const CANONICAL_USDC_MINT: Pubkey =
        solana_sdk::pubkey!("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");

    #[inline]
    fn is_protected_hub_mint(mint: &Pubkey, extra_protected_mints: &[Pubkey]) -> bool {
        *mint == CANONICAL_WSOL_MINT
            || *mint == CANONICAL_USDC_MINT
            || extra_protected_mints.contains(mint)
    }

    /// Fetch all open, closable non-hub (non-WSOL, non-USDC, and not in `protected_mints`)
    /// SPL Token AND Token-2022 accounts owned by `payer`.
    pub async fn fetch_open_intermediate_atas_excluding_mints(
        rpc: &RpcClient,
        payer: &Pubkey,
        protected_mints: &[Pubkey],
    ) -> Result<Vec<OpenIntermediateAta>, String> {
        use base64::Engine as _;
        let spl_program: Pubkey = crate::solana_tx::TOKEN_PROGRAM
            .parse()
            .expect("valid SPL Token program constant");
        let t22_program: Pubkey = super::TOKEN_2022_PROGRAM
            .parse()
            .expect("valid Token-2022 program constant");
        let payer_b58 = payer.to_string();
        let payer_bytes = payer.to_bytes();

        let mut out = Vec::new();
        for tok_prog in [spl_program, t22_program] {
            arb_metrics::count_rpc(arb_metrics::RpcMethod::Other);
            let keyed_accts = match rpc
                .get_token_accounts_by_owner(
                    payer,
                    solana_rpc_client_api::request::TokenAccountsFilter::ProgramId(tok_prog),
                )
                .await
            {
                Ok(v) => v,
                Err(e) => {
                    if tok_prog == spl_program {
                        return Err(format!(
                            "getTokenAccountsByOwner: {}",
                            arb_config::redact_url(&e.to_string())
                        ));
                    }
                    warn!(
                        "[CONFIRM] Token-2022 getTokenAccountsByOwner failed (skipping T22 sweep): {}",
                        arb_config::redact_url(&e.to_string())
                    );
                    continue;
                }
            };

            for keyed in keyed_accts {
                let Ok(ata_pk) = keyed.pubkey.parse::<Pubkey>() else {
                    continue;
                };
                let Ok(val) = serde_json::to_value(&keyed.account) else {
                    continue;
                };
                let lamports = val.get("lamports").and_then(|v| v.as_u64()).unwrap_or(0);
                let parsed_info = val.pointer("/data/parsed/info");
                let (mint_pk, raw_amt, decimals) = if let Some(info) = parsed_info {
                    if !super::is_token_account_closable_parsed(info, &payer_b58) {
                        continue;
                    }
                    let Some(mint_str) = info.get("mint").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let Ok(mint) = mint_str.parse::<Pubkey>() else {
                        continue;
                    };
                    let amt = info
                        .pointer("/tokenAmount/amount")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(0);
                    let dec = info
                        .pointer("/tokenAmount/decimals")
                        .and_then(|v| v.as_u64())
                        .and_then(|d| u8::try_from(d).ok());
                    (mint, amt, dec)
                } else if let Some(b64_str) = val
                    .get("data")
                    .and_then(|d| d.as_array())
                    .and_then(|arr| arr.first())
                    .and_then(|v| v.as_str())
                {
                    let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(b64_str) else {
                        continue;
                    };
                    if !super::is_token_account_closable_raw(&raw, &payer_bytes) {
                        continue;
                    }
                    let Ok(mint_bytes) = <[u8; 32]>::try_from(&raw[0..32]) else {
                        continue;
                    };
                    let Ok(amt_bytes) = <[u8; 8]>::try_from(&raw[64..72]) else {
                        continue;
                    };
                    (Pubkey::from(mint_bytes), u64::from_le_bytes(amt_bytes), None)
                } else {
                    continue;
                };
                if is_protected_hub_mint(&mint_pk, protected_mints) {
                    continue;
                }
                out.push(OpenIntermediateAta {
                    ata: ata_pk,
                    mint: mint_pk,
                    raw_amount: raw_amt,
                    lamports,
                    decimals,
                    token_program: tok_prog,
                });
            }
        }
        Ok(out)
    }

    /// Fetch all open, closable non-hub (non-wSOL and non-USDC) SPL Token AND Token-2022 accounts owned by `payer`.
    pub async fn fetch_open_intermediate_atas_with_program(
        rpc: &RpcClient,
        payer: &Pubkey,
        wsol_mint: &Pubkey,
    ) -> Result<Vec<OpenIntermediateAta>, String> {
        fetch_open_intermediate_atas_excluding_mints(rpc, payer, std::slice::from_ref(wsol_mint))
            .await
    }

    /// Fetch all open non-hub SPL Token and Token-2022 accounts owned by `payer`:
    /// returns `(ata_pubkey, mint_pubkey, raw_token_amount, lamports)`.
    pub async fn fetch_open_intermediate_atas(
        rpc: &RpcClient,
        payer: &Pubkey,
        wsol_mint: &Pubkey,
    ) -> Result<Vec<(Pubkey, Pubkey, u64, u64)>, String> {
        let items = fetch_open_intermediate_atas_with_program(rpc, payer, wsol_mint).await?;
        Ok(items
            .into_iter()
            .map(|x| (x.ata, x.mint, x.raw_amount, x.lamports))
            .collect())
    }

    /// Reclaim SOL rent from open non-hub intermediate ATAs holding `<= max_dust_raw_units`
    /// by issuing `BurnChecked` (`tag = 15`, when `amt > 0`) + `CloseAccount` (`tag = 9`)
    /// under each ATA's owning token program (SPL Token or Token-2022), while strictly
    /// preserving canonical WSOL, canonical USDC, and all `protected_mints` hub ATAs.
    pub async fn reclaim_dust_intermediate_atas_excluding_mints_with_read_rpc(
        send_rpc: &RpcClient,
        read_rpc: &RpcClient,
        payer_kp: &solana_sdk::signer::keypair::Keypair,
        protected_mints: &[Pubkey],
        max_dust_raw_units: u64,
    ) -> Result<ReclaimedDustAtas, String> {
        use solana_sdk::signer::Signer;
        let payer = payer_kp.pubkey();
        let atas =
            fetch_open_intermediate_atas_excluding_mints(read_rpc, &payer, protected_mints).await?;
        let eligible: Vec<OpenIntermediateAta> = atas
            .into_iter()
            .filter(|x| {
                x.raw_amount <= max_dust_raw_units && (x.raw_amount == 0 || x.decimals.is_some())
            })
            .collect();
        if eligible.is_empty() {
            return Ok(ReclaimedDustAtas::default());
        }
        let confirmed = solana_sdk::commitment_config::CommitmentConfig::confirmed();
        let mut out = ReclaimedDustAtas::default();
        for chunk in eligible.chunks(6) {
            let mut ixs = Vec::with_capacity(chunk.len() * 2);
            let mut chunk_lamports = 0u64;
            for item in chunk {
                if item.raw_amount > 0 {
                    let dec = item.decimals.unwrap_or(0);
                    ixs.push(burn_checked_token_ix(
                        &item.token_program,
                        &item.ata,
                        &item.mint,
                        &payer,
                        item.raw_amount,
                        dec,
                    ));
                }
                ixs.push(close_token_account_ix(&item.token_program, &payer, &item.ata));
                chunk_lamports = chunk_lamports.saturating_add(item.lamports);
            }
            arb_metrics::count_rpc(arb_metrics::RpcMethod::GetLatestBlockhash);
            let (bh, last_valid_bh) = match send_rpc
                .get_latest_blockhash_with_commitment(confirmed)
                .await
            {
                Ok(v) => v,
                Err(e) => {
                    let msg = format!(
                        "getLatestBlockhash (reclaim): {}",
                        arb_config::redact_url(&e.to_string())
                    );
                    if out.closed_atas.is_empty() {
                        return Err(msg);
                    }
                    out.partial_err = Some(msg);
                    break;
                }
            };
            let tx = solana_sdk::transaction::Transaction::new_signed_with_payer(
                &ixs,
                Some(&payer),
                &[payer_kp],
                bh,
            );
            if let Err(e) =
                send_and_confirm_via_statuses(send_rpc, &tx, last_valid_bh, Duration::from_secs(45))
                    .await
            {
                let msg = format!("reclaim dust ATA tx: {e}");
                if out.closed_atas.is_empty() {
                    return Err(msg);
                }
                out.partial_err = Some(msg);
                break;
            }
            for item in chunk {
                out.closed_atas.push((item.ata, item.lamports));
            }
            out.lamports_reclaimed = out.lamports_reclaimed.saturating_add(chunk_lamports);
            out.tx_count += 1;
        }
        Ok(out)
    }

    /// Reclaim SOL rent from open intermediate ATAs holding `<= max_dust_raw_units`
    /// by issuing `BurnChecked` (`tag = 15`, when `amt > 0`) + `CloseAccount` (`tag = 9`)
    /// under each ATA's owning token program (SPL Token or Token-2022).
    /// Returns `(atas_closed, lamports_reclaimed)`.
    pub async fn reclaim_dust_intermediate_atas(
        rpc: &RpcClient,
        payer_kp: &solana_sdk::signer::keypair::Keypair,
        wsol_mint: &Pubkey,
        max_dust_raw_units: u64,
    ) -> Result<(usize, u64), String> {
        reclaim_dust_intermediate_atas_with_read_rpc(rpc, rpc, payer_kp, wsol_mint, max_dust_raw_units).await
    }

    pub async fn reclaim_dust_intermediate_atas_with_read_rpc(
        send_rpc: &RpcClient,
        read_rpc: &RpcClient,
        payer_kp: &solana_sdk::signer::keypair::Keypair,
        wsol_mint: &Pubkey,
        max_dust_raw_units: u64,
    ) -> Result<(usize, u64), String> {
        let rep = reclaim_dust_intermediate_atas_excluding_mints_with_read_rpc(
            send_rpc,
            read_rpc,
            payer_kp,
            std::slice::from_ref(wsol_mint),
            max_dust_raw_units,
        )
        .await?;
        Ok((rep.closed_atas.len(), rep.lamports_reclaimed))
    }

    /// `#E8` Ephemeral WSOL -> Native SOL treasury rebalancer: opens a temporary 165-byte WSOL
    /// token account, transfers `unwrap_lamports` from the canonical `wsol_ata`, and closes
    /// **only the ephemeral account** into `payer` — keeping canonical `wsol_ata` open and lock-free
    /// so active Own-WSOL arbitrages never hit `AccountNotInitialized`.
    pub async fn maybe_rebalance_wsol_to_native_ephemeral(
        rpc: &RpcClient,
        payer_kp: &solana_sdk::signer::keypair::Keypair,
        min_native_sol: f64,
        target_native_sol: f64,
        min_wsol_reserve_lamports: u64,
    ) -> Result<Option<String>, String> {
        maybe_rebalance_wsol_to_native_ephemeral_with_read_rpc(
            rpc,
            rpc,
            payer_kp,
            min_native_sol,
            target_native_sol,
            min_wsol_reserve_lamports,
        )
        .await
    }

    /// Detailed outcome of a `#E8` ephemeral WSOL -> Native SOL rebalance transaction.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct WsolRebalanceReport {
        pub signature: String,
        pub unwrapped_lamports: u64,
        pub post_wsol_lamports: u64,
    }

    pub async fn maybe_rebalance_wsol_to_native_ephemeral_with_read_rpc(
        rpc: &RpcClient,
        read_rpc: &RpcClient,
        payer_kp: &solana_sdk::signer::keypair::Keypair,
        min_native_sol: f64,
        target_native_sol: f64,
        min_wsol_reserve_lamports: u64,
    ) -> Result<Option<String>, String> {
        maybe_rebalance_wsol_to_native_ephemeral_detailed_with_read_rpc(
            rpc,
            read_rpc,
            payer_kp,
            min_native_sol,
            target_native_sol,
            min_wsol_reserve_lamports,
        )
        .await
        .map(|opt| opt.map(|r| r.signature))
    }

    pub async fn maybe_rebalance_wsol_to_native_ephemeral_detailed_with_read_rpc(
        rpc: &RpcClient,
        read_rpc: &RpcClient,
        payer_kp: &solana_sdk::signer::keypair::Keypair,
        min_native_sol: f64,
        target_native_sol: f64,
        min_wsol_reserve_lamports: u64,
    ) -> Result<Option<WsolRebalanceReport>, String> {
        use solana_sdk::instruction::{AccountMeta, Instruction};
        use solana_sdk::signer::Signer;
        let payer = payer_kp.pubkey();
        arb_metrics::count_rpc(arb_metrics::RpcMethod::GetBalance);
        let native_lamports = rpc
            .get_balance(&payer)
            .await
            .map_err(|e| format!("getBalance (rebalance): {}", arb_config::redact_url(&e.to_string())))?;
        let min_native_l = if min_native_sol.is_finite() && min_native_sol > 0.0 {
            (min_native_sol * 1e9).round() as u64
        } else {
            0
        };
        if native_lamports >= min_native_l {
            return Ok(None);
        }
        let target_native_l = if target_native_sol.is_finite() && target_native_sol > min_native_sol {
            (target_native_sol * 1e9).round() as u64
        } else {
            min_native_l.saturating_mul(2)
        };
        let deficit_l = target_native_l.saturating_sub(native_lamports).max(5_000_000);

        let wsol_ata: Pubkey = crate::account_resolver::real::derive_ata_real(
            &payer.to_string(),
            crate::solana_tx::WSOL_MINT,
        )
        .map_err(|e| format!("derive wsol ata: {e}"))?
        .parse()
        .map_err(|e| format!("parse wsol ata: {e}"))?;
        let wsol_mint_pk: Pubkey = crate::solana_tx::WSOL_MINT
            .parse()
            .map_err(|e| format!("parse wsol mint: {e}"))?;
        let token_program: Pubkey = crate::solana_tx::TOKEN_PROGRAM
            .parse()
            .map_err(|e| format!("parse token program: {e}"))?;

        arb_metrics::count_rpc(arb_metrics::RpcMethod::Other);
        let Ok(wsol_acc) = rpc.get_account(&wsol_ata).await else {
            return Ok(None);
        };
        if wsol_acc.data.len() < 72 {
            return Ok(None);
        }
        let raw_wsol = u64::from_le_bytes(
            wsol_acc.data[64..72].try_into().unwrap_or([0u8; 8]),
        );
        let excess_wsol = raw_wsol.saturating_sub(min_wsol_reserve_lamports);
        let unwrap_lamports = excess_wsol.min(deficit_l);
        if unwrap_lamports < 5_000_000 {
            return Ok(None);
        }

        const SPL_TOKEN_ACCOUNT_LEN: usize = 165;
        let eph_rent = fetch_spl_token_rent_cached(read_rpc).await?;
        let confirmed = solana_sdk::commitment_config::CommitmentConfig::confirmed();
        arb_metrics::count_rpc(arb_metrics::RpcMethod::GetLatestBlockhash);
        let (bh, last_valid_bh) = rpc
            .get_latest_blockhash_with_commitment(confirmed)
            .await
            .map_err(|e| format!("getLatestBlockhash (rebalance): {}", arb_config::redact_url(&e.to_string())))?;

        let mut seed_buf = [0u8; 8];
        seed_buf.copy_from_slice(&bh.to_bytes()[..8]);
        let seed = format!("reb{:016x}", u64::from_le_bytes(seed_buf));
        let eph_pk = Pubkey::create_with_seed(&payer, &seed, &token_program)
            .map_err(|e| format!("create_with_seed (rebalance): {e}"))?;
        let create_eph_ix = solana_sdk::system_instruction::create_account_with_seed(
            &payer,
            &eph_pk,
            &payer,
            &seed,
            eph_rent,
            SPL_TOKEN_ACCOUNT_LEN as u64,
            &token_program,
        );
        let mut init_data = Vec::with_capacity(33);
        init_data.push(18u8); // SPL Token InitializeAccount3
        init_data.extend_from_slice(&payer.to_bytes());
        let init_eph_ix = Instruction {
            program_id: token_program,
            accounts: vec![
                AccountMeta::new(eph_pk, false),
                AccountMeta::new_readonly(wsol_mint_pk, false),
            ],
            data: init_data,
        };
        let mut transfer_data = Vec::with_capacity(9);
        transfer_data.push(3u8); // SPL Token Transfer
        transfer_data.extend_from_slice(&unwrap_lamports.to_le_bytes());
        let transfer_ix = Instruction {
            program_id: token_program,
            accounts: vec![
                AccountMeta::new(wsol_ata, false),
                AccountMeta::new(eph_pk, false),
                AccountMeta::new_readonly(payer, true),
            ],
            data: transfer_data,
        };
        let close_eph_ix = close_wsol_ata_ix(&payer, &eph_pk);

        let tx = solana_sdk::transaction::Transaction::new_signed_with_payer(
            &[create_eph_ix, init_eph_ix, transfer_ix, close_eph_ix],
            Some(&payer),
            &[payer_kp],
            bh,
        );
        let sig = send_and_confirm_via_statuses(rpc, &tx, last_valid_bh, Duration::from_secs(45))
            .await
            .map_err(|e| format!("ephemeral wsol rebalance tx: {e}"))?;
        Ok(Some(WsolRebalanceReport {
            signature: sig.to_string(),
            unwrapped_lamports: unwrap_lamports,
            post_wsol_lamports: raw_wsol.saturating_sub(unwrap_lamports),
        }))
    }

    /// Safe wrapper delegating to [`maybe_rebalance_wsol_to_native_ephemeral`]:
    /// never closes the canonical `wsol_ata` while `Own-WSOL` trading is live.
    pub async fn maybe_unwrap_wsol_if_native_low(
        rpc: &RpcClient,
        payer_kp: &solana_sdk::signer::keypair::Keypair,
        min_native_sol: f64,
    ) -> Result<Option<String>, String> {
        maybe_rebalance_wsol_to_native_ephemeral(
            rpc,
            payer_kp,
            min_native_sol,
            min_native_sol * 2.0,
            5_000_000,
        )
        .await
    }

    /// On-chain hub balance of `payer`: native lamports + every wSOL
    /// token account it owns, in SOL units. Used at boot so the risk
    /// ledger starts from the wallet's real funds, not `budget_sol`.
    pub async fn fetch_hub_balance_sol(
        rpc: &RpcClient,
        payer: &Pubkey,
        wsol_mint: &Pubkey,
    ) -> Result<f64, String> {
        fetch_hub_balance_sol_with_read_rpc(rpc, rpc, payer, wsol_mint).await
    }

    pub async fn fetch_hub_balance_sol_with_read_rpc(
        rpc: &RpcClient,
        read_rpc: &RpcClient,
        payer: &Pubkey,
        wsol_mint: &Pubkey,
    ) -> Result<f64, String> {
        arb_metrics::count_rpc(arb_metrics::RpcMethod::GetBalance);
        let lamports = rpc
            .get_balance(payer)
            .await
            .map_err(|e| format!("getBalance: {}", arb_config::redact_url(&e.to_string())))?;
        let mut sol = lamports as f64 / 1e9;

        arb_metrics::count_rpc(arb_metrics::RpcMethod::Other);
        let atas = read_rpc
            .get_token_accounts_by_owner(
                payer,
                solana_rpc_client_api::request::TokenAccountsFilter::Mint(
                    *wsol_mint,
                ),
            )
            .await
            .map_err(|e| {
                format!(
                    "getTokenAccountsByOwner: {}",
                    arb_config::redact_url(&e.to_string())
                )
            })?;
        for keyed in atas {
            let ata: Pubkey = keyed
                .pubkey
                .parse()
                .map_err(|_| format!("bad ata pubkey {}", keyed.pubkey))?;
            arb_metrics::count_rpc(arb_metrics::RpcMethod::Other);
            match read_rpc.get_token_account_balance(&ata).await {
                Ok(b) => {
                    sol += super::parse_token_amount_ui(&b.amount, b.decimals, b.ui_amount);
                }
                Err(e) => warn!(
                    "[CONFIRM] token balance {} unread: {}",
                    keyed.pubkey,
                    arb_config::redact_url(&e.to_string())
                ),
            }
        }
        Ok(sol)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAYER: &str = "Payer11111111111111111111111111111111111";
    const WSOL: &str = "So11111111111111111111111111111111111111112";
    const OTHER: &str = "OtherMint1111111111111111111111111111111";

    #[test]
    fn test_delta_lamports_only() {
        // +0.25 SOL profit, fee+tip already netted inside the delta.
        let d = realized_delta_sol(10_000_000_000, 10_250_000_000, &[], PAYER, WSOL);
        assert!((d - 0.25).abs() < 1e-9);
    }

    #[test]
    fn test_delta_reverted_tx_is_negative_fee() {
        // Reverted tx: only the fee left the account.
        let d = realized_delta_sol(10_000_000_000, 9_999_995_000, &[], PAYER, WSOL);
        assert!((d + 0.000_005).abs() < 1e-12);
    }

    #[test]
    fn test_delta_counts_payer_wsol_only() {
        let deltas = vec![
            OwnedTokenDelta { mint: WSOL.into(), owner: Some(PAYER.into()), delta_ui: 0.4 },
            // Same mint but different owner (pool vault) → must not count.
            OwnedTokenDelta { mint: WSOL.into(), owner: Some(OTHER.into()), delta_ui: 99.0 },
            // Payer-owned but another mint (dust) → excluded from hub ledger.
            OwnedTokenDelta { mint: OTHER.into(), owner: Some(PAYER.into()), delta_ui: 5.0 },
            // Owner unknown → excluded (can't attribute).
            OwnedTokenDelta { mint: WSOL.into(), owner: None, delta_ui: 7.0 },
        ];
        let d = realized_delta_sol(1_000_000_000, 999_995_000, &deltas, PAYER, WSOL);
        // -0.000005 lamport fee + 0.4 wSOL = 0.399995 SOL realized.
        assert!((d - 0.399_995).abs() < 1e-9, "got {}", d);
    }

    #[test]
    fn test_delta_flash_cycle_roundtrip() {
        // Borrow 10 wSOL → swaps → repay 10.0009 wSOL. pre/post wSOL
        // nets ~0; profit lands as lamports (unwrapped) + wSOL residual.
        let deltas = vec![
            OwnedTokenDelta { mint: WSOL.into(), owner: Some(PAYER.into()), delta_ui: 0.012 },
        ];
        let d = realized_delta_sol(5_000_000_000, 5_030_000_000, &deltas, PAYER, WSOL);
        assert!((d - 0.042).abs() < 1e-9);
    }

    #[test]
    fn test_integer_amount_parsed_before_rounded_json_ui_amount() {
        // RPC JSON `uiAmount` often truncates to ~6-7 sig figs on large balances
        // (e.g. both pre and post report `1000.0`), which previously zeroed out real
        // lamport-scale wSOL profits/losses!
        let pre = Some(("1000000000000", 9u8, Some(1000.0)));
        let post = Some(("1000000045678", 9u8, Some(1000.0)));
        let d = token_balance_delta_ui(pre, post);
        assert!(
            (d - 0.000_045_678).abs() < 1e-15,
            "integer amount must beat rounded ui_amount (got {d})"
        );
        // Fallback still works if raw amount string is malformed.
        assert!((parse_token_amount_ui("invalid", 9, Some(1.25)) - 1.25).abs() < 1e-12);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_pending_tx_parses_and_expires() {
        use solana_sdk::signature::Signature;
        let sig = Signature::new_unique().to_string();
        let p = real::PendingTx::new(&sig, 0.5).expect("valid sig must parse");
        assert_eq!(p.sig_str, sig);
        assert!(!p.expired());
        assert!(real::PendingTx::new("not-a-sig", 0.0).is_none());
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_evaluate_status_poll_without_is_blockhash_valid() {
        use real::{evaluate_status_poll, StatusPollVerdict};
        assert_eq!(
            evaluate_status_poll(Some((true, None)), Some(100), 150),
            StatusPollVerdict::Confirmed
        );
        assert_eq!(
            evaluate_status_poll(Some((false, Some("Custom(769)".into()))), Some(100), 150),
            StatusPollVerdict::Failed("Custom(769)".into())
        );
        assert_eq!(
            evaluate_status_poll(None, Some(151), 150),
            StatusPollVerdict::Expired
        );
        assert_eq!(
            evaluate_status_poll(Some((false, None)), Some(150), 150),
            StatusPollVerdict::Pending
        );
    }

    #[test]
    fn test_token_2022_closable_raw_and_parsed_guards() {
        let payer = [0x11u8; 32];
        let attacker = [0x22u8; 32];

        let mut base = vec![0u8; 178];
        base[32..64].copy_from_slice(&payer);
        base[108] = 1; // Initialized
        base[165] = 2; // AccountType::Account
        // TransferFeeAmount (ext_type = 2, len = 8, withheld = 0)
        base[166..168].copy_from_slice(&2u16.to_le_bytes());
        base[168..170].copy_from_slice(&8u16.to_le_bytes());
        assert!(is_token_account_closable_raw(&base, &payer));

        // Non-zero withheld fee blocks close.
        let mut withheld = base.clone();
        withheld[170..178].copy_from_slice(&1u64.to_le_bytes());
        assert!(!is_token_account_closable_raw(&withheld, &payer));

        // Close authority reassigned to attacker blocks close.
        let mut bad_close = base.clone();
        bad_close[129..133].copy_from_slice(&1u32.to_le_bytes());
        bad_close[133..165].copy_from_slice(&attacker);
        assert!(!is_token_account_closable_raw(&bad_close, &payer));

        // MemoTransfer (ext_type = 8) with require_incoming_transfer_memos = 1 does NOT block close!
        let mut memo = vec![0u8; 171];
        memo[32..64].copy_from_slice(&payer);
        memo[108] = 1;
        memo[165] = 2;
        memo[166..168].copy_from_slice(&8u16.to_le_bytes());
        memo[168..170].copy_from_slice(&1u16.to_le_bytes());
        memo[170] = 1;
        assert!(is_token_account_closable_raw(&memo, &payer));

        // TransferHookAccount (ext_type = 15) mid-transfer blocks close.
        let mut hook = vec![0u8; 171];
        hook[32..64].copy_from_slice(&payer);
        hook[108] = 1;
        hook[165] = 2;
        hook[166..168].copy_from_slice(&15u16.to_le_bytes());
        hook[168..170].copy_from_slice(&1u16.to_le_bytes());
        hook[170] = 1;
        assert!(!is_token_account_closable_raw(&hook, &payer));

        // ConfidentialTransferFeeAmount (ext_type = 17) with non-zero withheld fee blocks close.
        let mut ct_fee = vec![0u8; 170 + 64];
        ct_fee[32..64].copy_from_slice(&payer);
        ct_fee[108] = 1;
        ct_fee[165] = 2;
        ct_fee[166..168].copy_from_slice(&17u16.to_le_bytes());
        ct_fee[168..170].copy_from_slice(&64u16.to_le_bytes());
        ct_fee[170] = 1;
        assert!(!is_token_account_closable_raw(&ct_fee, &payer));

        // ConfidentialTransferAccount (ext_type = 5, exact 295 B layout): zero balances closable,
        // non-zero encrypted balance blocked.
        let mut ct_acct = vec![0u8; 170 + 295];
        ct_acct[32..64].copy_from_slice(&payer);
        ct_acct[108] = 1;
        ct_acct[165] = 2;
        ct_acct[166..168].copy_from_slice(&5u16.to_le_bytes());
        ct_acct[168..170].copy_from_slice(&295u16.to_le_bytes());
        assert!(is_token_account_closable_raw(&ct_acct, &payer));
        ct_acct[170 + 161] = 1; // available_balance non-zero
        assert!(!is_token_account_closable_raw(&ct_acct, &payer));

        // Extended Mint cosplay (data[165] == 1) blocks close.
        let mut mint_cosplay = base.clone();
        mint_cosplay[165] = 1;
        assert!(!is_token_account_closable_raw(&mint_cosplay, &payer));

        // Parsed JSON checks.
        let ok_json = serde_json::json!({
            "state": "initialized",
            "owner": "Payer1111",
            "extensions": [
                { "extension": "transferFeeAmount", "state": { "withheldAmount": "0" } },
                { "extension": "transferHookAccount", "state": { "transferring": false } }
            ]
        });
        assert!(is_token_account_closable_parsed(&ok_json, "Payer1111"));

        // Fail closed on missing state, missing owner/closeAuthority, or missing transferring flag.
        assert!(!is_token_account_closable_parsed(
            &serde_json::json!({ "owner": "Payer1111" }),
            "Payer1111"
        ));
        assert!(!is_token_account_closable_parsed(
            &serde_json::json!({ "state": "initialized" }),
            "Payer1111"
        ));
        assert!(!is_token_account_closable_parsed(
            &serde_json::json!({
                "state": "initialized",
                "owner": "Payer1111",
                "extensions": [{ "extension": "transferHookAccount", "state": {} }]
            }),
            "Payer1111"
        ));

        let bad_fee_json = serde_json::json!({
            "state": "initialized",
            "owner": "Payer1111",
            "extensions": [
                { "extension": "transferFeeAmount", "state": { "withheldAmount": "42" } }
            ]
        });
        assert!(!is_token_account_closable_parsed(&bad_fee_json, "Payer1111"));

        let conf_json = serde_json::json!({
            "state": "initialized",
            "owner": "Payer1111",
            "extensions": [
                { "extension": "confidentialTransferAccount", "state": {} }
            ]
        });
        assert!(!is_token_account_closable_parsed(&conf_json, "Payer1111"));
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_burn_checked_and_close_token_account_ix_encoding() {
        use solana_sdk::pubkey::Pubkey;
        let t22: Pubkey = TOKEN_2022_PROGRAM.parse().unwrap();
        let ata = Pubkey::new_unique();
        let mint = Pubkey::new_unique();
        let payer = Pubkey::new_unique();
        let burn = real::burn_checked_token_ix(&t22, &ata, &mint, &payer, 123_456, 6);
        assert_eq!(burn.program_id, t22);
        assert_eq!(burn.data.len(), 10);
        assert_eq!(burn.data[0], 15);
        assert_eq!(&burn.data[1..9], &123_456u64.to_le_bytes());
        assert_eq!(burn.data[9], 6);
        let close = real::close_token_account_ix(&t22, &payer, &ata);
        assert_eq!(close.program_id, t22);
        assert_eq!(close.data, vec![9]);
    }

    #[cfg(feature = "solana")]
    #[tokio::test]
    async fn reclaim_dust_intermediate_atas_preserves_canonical_wsol_and_usdc_hub_atas() {
        use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
        use solana_client::nonblocking::rpc_client::RpcClient;
        use solana_sdk::{
            hash::Hash,
            pubkey::Pubkey,
            signature::{keypair_from_seed, Signer},
            transaction::Transaction,
        };
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let payer_kp = keypair_from_seed(&[0x77u8; 32]).unwrap();
        let payer_pk = payer_kp.pubkey();
        let wsol_mint: Pubkey = "So11111111111111111111111111111111111111112"
            .parse()
            .unwrap();
        let usdc_mint: Pubkey = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"
            .parse()
            .unwrap();
        let meme_zero_mint = Pubkey::new_unique();
        let meme_dust_mint = Pubkey::new_unique();
        let meme_rich_mint = Pubkey::new_unique();

        let wsol_ata = Pubkey::new_unique();
        let usdc_ata = Pubkey::new_unique();
        let meme_zero_ata = Pubkey::new_unique();
        let meme_dust_ata = Pubkey::new_unique();
        let meme_rich_ata = Pubkey::new_unique();
        let spl_prog_str = crate::solana_tx::TOKEN_PROGRAM;
        let bh_b58 = Hash::new_unique().to_string();

        let mk_parsed_acct = |ata: Pubkey, mint: Pubkey, amt: u64, dec: u8, rent: u64| {
            serde_json::json!({
                "pubkey": ata.to_string(),
                "account": {
                    "lamports": rent,
                    "owner": spl_prog_str,
                    "executable": false,
                    "rentEpoch": 0,
                    "space": 165,
                    "data": {
                        "program": "spl-token",
                        "space": 165,
                        "parsed": {
                            "type": "account",
                            "info": {
                                "isNative": mint == wsol_mint,
                                "mint": mint.to_string(),
                                "owner": payer_pk.to_string(),
                                "state": "initialized",
                                "tokenAmount": {
                                    "amount": amt.to_string(),
                                    "decimals": dec,
                                    "uiAmount": 0.0,
                                    "uiAmountString": "0"
                                }
                            }
                        }
                    }
                }
            })
        };

        let spl_accounts = serde_json::json!([
            mk_parsed_acct(wsol_ata, wsol_mint, 0, 9, 1_488_440),
            // Persistent USDC hub borrow ATA with 500 micro-USDC ($0.0005 <= 1_000 dust threshold):
            // MUST NEVER be burned or closed by #E2!
            mk_parsed_acct(usdc_ata, usdc_mint, 500, 6, 1_488_440),
            mk_parsed_acct(meme_zero_ata, meme_zero_mint, 0, 6, 1_488_440),
            mk_parsed_acct(meme_dust_ata, meme_dust_mint, 250, 6, 1_488_440),
            mk_parsed_acct(meme_rich_ata, meme_rich_mint, 5_000, 6, 1_488_440),
        ]);

        let sent_txs: Arc<Mutex<Vec<Transaction>>> = Arc::new(Mutex::new(Vec::new()));
        let sent_txs_srv = Arc::clone(&sent_txs);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let srv = tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let spl_accts = spl_accounts.clone();
                let bh = bh_b58.clone();
                let txs_store = Arc::clone(&sent_txs_srv);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 65_536];
                    let Ok(n) = sock.read(&mut buf).await else { return };
                    if n == 0 {
                        return;
                    }
                    let req_str = String::from_utf8_lossy(&buf[..n]);
                    let body = req_str.split("\r\n\r\n").nth(1).unwrap_or("");
                    let Ok(req_json) = serde_json::from_str::<serde_json::Value>(body) else {
                        return;
                    };
                    let id = req_json.get("id").cloned().unwrap_or(serde_json::json!(1));
                    let method = req_json.get("method").and_then(|v| v.as_str()).unwrap_or("");
                    let resp_result = match method {
                        "getTokenAccountsByOwner" => {
                            let prog = req_json
                                .pointer("/params/1/programId")
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let val = if prog == spl_prog_str {
                                spl_accts
                            } else {
                                serde_json::json!([])
                            };
                            serde_json::json!({
                                "context": { "slot": 100 },
                                "value": val
                            })
                        }
                        "getLatestBlockhash" => serde_json::json!({
                            "context": { "slot": 100 },
                            "value": {
                                "blockhash": bh,
                                "lastValidBlockHeight": 250
                            }
                        }),
                        "sendTransaction" => {
                            let raw_b64 = req_json
                                .pointer("/params/0")
                                .and_then(|v| v.as_str())
                                .unwrap_or("");
                            let raw = B64.decode(raw_b64).unwrap();
                            let tx: Transaction = bincode::deserialize(&raw).unwrap();
                            let sig = tx.signatures[0].to_string();
                            txs_store.lock().unwrap().push(tx);
                            serde_json::json!(sig)
                        }
                        "getSignatureStatuses" => serde_json::json!({
                            "context": { "slot": 101 },
                            "value": [{
                                "slot": 101,
                                "confirmations": 1,
                                "err": null,
                                "status": { "Ok": null },
                                "confirmationStatus": "confirmed"
                            }]
                        }),
                        "getBlockHeight" => serde_json::json!(200u64),
                        _ => serde_json::json!(null),
                    };
                    let resp_body = serde_json::json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": resp_result
                    })
                    .to_string();
                    let http = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp_body.len(),
                        resp_body
                    );
                    let _ = sock.write_all(http.as_bytes()).await;
                });
            }
        });

        let rpc = RpcClient::new(format!("http://{addr}"));
        let (closed, reclaimed) = real::reclaim_dust_intermediate_atas_with_read_rpc(
            &rpc, &rpc, &payer_kp, &wsol_mint, 1_000,
        )
        .await
        .expect("reclaim succeeds");
        // Also verify custom hub mint exclusion + detailed `ReclaimedDustAtas` output:
        let detailed = real::reclaim_dust_intermediate_atas_excluding_mints_with_read_rpc(
            &rpc,
            &rpc,
            &payer_kp,
            &[wsol_mint, usdc_mint, meme_zero_mint],
            1_000,
        )
        .await
        .expect("detailed reclaim succeeds");
        srv.abort();

        // ONLY the 2 intermediate memecoin ATAs (`meme_zero_ata` and `meme_dust_ata`) may be closed;
        // `wsol_ata`, `usdc_ata` (even at <= 1_000 micro-USDC!), and `meme_rich_ata` MUST stay open!
        assert_eq!(
            closed, 2,
            "persistent USDC hub ATA must NEVER be burned or closed by #E2 reaper"
        );
        assert_eq!(reclaimed, 2 * 1_488_440);
        assert_eq!(
            detailed.closed_atas,
            vec![(meme_dust_ata, 1_488_440)],
            "custom protected mint list must also exclude specified mints and report exact closed ATAs"
        );
        assert_eq!(detailed.lamports_reclaimed, 1_488_440);
        assert_eq!(detailed.tx_count, 1);
        assert!(detailed.partial_err.is_none());
        let captured = sent_txs.lock().unwrap();
        assert_eq!(captured.len(), 2);
        let keys = &captured[0].message.account_keys;
        assert!(!keys.contains(&usdc_ata), "USDC hub ATA must not be touched");
        assert!(!keys.contains(&usdc_mint), "USDC mint must not be burned");
        assert!(!keys.contains(&wsol_ata), "WSOL hub ATA must not be touched");
        assert!(!keys.contains(&meme_rich_ata), "non-dust ATA must not be touched");
        assert!(keys.contains(&meme_zero_ata));
        assert!(keys.contains(&meme_dust_ata));
    }
}
