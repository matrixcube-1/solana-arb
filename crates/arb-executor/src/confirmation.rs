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
    let lamport_delta = lamports_post as i128 - lamports_pre as i128;
    let wsol_delta: f64 = token_deltas
        .iter()
        .filter(|d| d.mint == wsol_mint && d.owner.as_deref() == Some(payer))
        .map(|d| d.delta_ui)
        .sum();
    lamport_delta as f64 / 1e9 + wsol_delta
}

#[cfg(feature = "solana")]
pub mod real {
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
        arb_metrics::count_rpc(arb_metrics::RpcMethod::GetSignatureStatus);
        match rpc.get_signature_status(sig).await {
            Ok(Some(Ok(()))) => SigVerdict::ConfirmedOk,
            Ok(Some(Err(e))) => SigVerdict::ConfirmedErr(e.to_string()),
            Ok(None) | Err(_) => SigVerdict::Pending,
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
            max_supported_transaction_version: Some(0),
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

        Ok(super::realized_delta_sol(
            lamports_pre,
            lamports_post,
            &deltas,
            &payer.to_string(),
            wsol_mint,
        ))
    }

    /// On-chain hub balance of `payer`: native lamports + every wSOL
    /// token account it owns, in SOL units. Used at boot so the risk
    /// ledger starts from the wallet's real funds, not `budget_sol`.
    pub async fn fetch_hub_balance_sol(
        rpc: &RpcClient,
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
        let atas = rpc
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
            match rpc.get_token_account_balance(&ata).await {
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
}
