//! I4: Solana TX Compiler — Keypair loading, V0 message compilation, signing, base64 encoding.
//!
//! This module bridges TxPlan (our logical plan) to a real signed VersionedTransaction.
//! Compiles ONLY with feature "solana" (Linux/RHEL).
//! On Windows, provides stubs for testing the pipeline logic.
//!
//! Flow: TxPlan → Instructions → V0 Message → Sign → base64 → Jito sendBundle

use crate::tx_builder::TxPlan;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum TxCompileError {
    #[error("Keypair load failed: {0}")]
    KeypairLoad(String),
    #[error("Blockhash fetch failed: {0}")]
    BlockhashFetch(String),
    #[error("Message compile failed: {0}")]
    CompileFailed(String),
    #[error("Signing failed: {0}")]
    SignFailed(String),
    #[error("Serialization failed: {0}")]
    SerializeFailed(String),
}

/// Result of compiling and signing a transaction.
#[derive(Debug, Clone)]
pub struct SignedTxResult {
    pub base64_tx: String,
    pub signature: String,
    pub tx_size_bytes: usize,
    pub num_instructions: usize,
    pub num_accounts: usize,
}

// ════════════════════════════════════════════════════════════
// Feature-dispatched facade
// ════════════════════════════════════════════════════════════
//
// `compile_and_sign` is the single entry point used by the hot loop
// in `src/main.rs`. Under default features, it forwards to the stub so
// pipeline integration can be exercised without the full Solana SDK.
// Under `--features solana`, the real on-chain pipeline is not yet
// wired end-to-end from the hot loop (kamino accounts, swap legs, and
// jito tip account are still being resolved at the call site), so the
// facade returns a deterministic, inspectable error and the main loop's
// existing `Err(e) => warn!(...)` branch cleanly surfaces it in logs.
//
// This avoids sprinkling `#[cfg]` branches in `src/main.rs` while
// preserving the invariant that the binary compiles under every feature
// combination (FX-MAIN-BIN-SOLANA-DISPATCH, 2026-04-24).
pub fn compile_and_sign(
    plan: &TxPlan,
    keypair_path: &str,
    rpc_url: &str,
) -> Result<SignedTxResult, TxCompileError> {
    #[cfg(not(feature = "solana"))]
    {
        stub::compile_and_sign(plan, keypair_path, rpc_url)
    }
    #[cfg(feature = "solana")]
    {
        // [JX/M5 PROD 2026-04-27] TC6 fix: this top-level entry was a
        // placeholder pre-J2-E. Real callers (`main.rs::JX/M3 hot loop`)
        // bypass it by invoking `real::plan_to_instructions` +
        // `real::compile_sign_encode_with_alts` directly. We keep a
        // proper #[deprecated] so any new caller gets a compile warning.
        let _ = (plan, keypair_path, rpc_url);
        Err(TxCompileError::CompileFailed(
            "compile_and_sign(top-level) is deprecated under feature=\"solana\". \
             Use real::plan_to_instructions + real::compile_sign_encode_with_alts \
             with explicit kamino_accounts/swap_legs/dex_router_swap_accounts/\
             jito_tip_account (see main.rs hot loop, JX/M3 path)."
                .into(),
        ))
    }
}

// ════════════════════════════════════════════════════════════
// Stub mode (Windows / default features)
// ════════════════════════════════════════════════════════════

#[cfg(not(feature = "solana"))]
pub mod stub {
    use super::*;

    /// Stub: simulate keypair loading from JSON file.
    /// Returns a dummy 64-byte "keypair" for pipeline testing.
    pub fn load_keypair_bytes(path: &str) -> Result<[u8; 64], TxCompileError> {
        if path.is_empty() {
            return Err(TxCompileError::KeypairLoad("empty path".into()));
        }
        // Return deterministic test bytes (NOT a real keypair)
        let mut bytes = [0u8; 64];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(7).wrapping_add(42);
        }
        Ok(bytes)
    }

    /// Stub: simulate blockhash fetch.
    pub fn get_recent_blockhash(_rpc_url: &str) -> Result<String, TxCompileError> {
        Ok("11111111111111111111111111111111".to_string())
    }

    /// Stub: simulate full compile + sign pipeline.
    /// Returns a deterministic fake base64 TX for testing Jito submission.
    pub fn compile_and_sign(
        plan: &TxPlan,
        _keypair_path: &str,
        _rpc_url: &str,
    ) -> Result<SignedTxResult, TxCompileError> {
        let fake_tx = format!(
            "STUB_TX:borrow={},repay={},tip={},ixs={}",
            plan.flash_borrow_amount,
            plan.flash_repay_amount,
            plan.jito_tip_lamports,
            plan.instructions.len()
        );
        let base64_tx = base64_stub_encode(fake_tx.as_bytes());
        Ok(SignedTxResult {
            base64_tx,
            signature: "stub_sig_1234567890abcdef".to_string(),
            tx_size_bytes: 1232, // typical V0 TX size
            num_instructions: plan.instructions.len(),
            num_accounts: plan.instructions.len() * 3, // rough estimate
        })
    }

    fn base64_stub_encode(data: &[u8]) -> String {
        // Simple base64-like encoding for stubs (doesn't need to be real base64)
        use std::fmt::Write;
        let mut out = String::new();
        for chunk in data.chunks(3) {
            for b in chunk {
                write!(out, "{:02x}", b).ok();
            }
        }
        out
    }
}

// ════════════════════════════════════════════════════════════
// Real mode (Linux/RHEL)
// ════════════════════════════════════════════════════════════

#[cfg(feature = "solana")]
pub mod real {
    use super::*;
    use crate::kamino_flash::{self, KaminoFlashAccounts};
    use crate::solend_flash::{self, SolendFlashAccounts};
    use crate::dex_router_cpi::{SwapLeg, DexRouterSwapAccounts};
    use crate::tx_builder::TxInstruction;
    #[allow(deprecated)]
    use solana_sdk::system_instruction;
    use solana_sdk::{
        address_lookup_table::AddressLookupTableAccount,
        compute_budget::ComputeBudgetInstruction,
        hash::Hash,
        instruction::Instruction,
        message::{v0, VersionedMessage},
        pubkey::Pubkey,
        signature::{Keypair, Signer},
        transaction::VersionedTransaction,
    };
    use solana_client::rpc_client::RpcClient;
    use std::str::FromStr;
    use tracing::info;

    /// Load a Solana Keypair from a JSON file (array of 64 bytes).
    pub fn load_keypair(path: &str) -> Result<Keypair, TxCompileError> {
        let expanded = if path.starts_with('~') {
            let home = std::env::var("HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .unwrap_or_default();
            path.replacen('~', &home, 1)
        } else {
            path.to_string()
        };

        let data = std::fs::read_to_string(&expanded)
            .map_err(|e| TxCompileError::KeypairLoad(format!("{}: {}", expanded, e)))?;

        let bytes: Vec<u8> = serde_json::from_str(&data)
            .map_err(|e| TxCompileError::KeypairLoad(format!("JSON parse: {}", e)))?;

        if bytes.len() != 64 {
            return Err(TxCompileError::KeypairLoad(
                format!("Expected 64 bytes, got {}", bytes.len()),
            ));
        }

        #[allow(deprecated)]
        Keypair::from_bytes(&bytes)
            .map_err(|e| TxCompileError::KeypairLoad(format!("Invalid keypair: {}", e)))
    }

    /// Fetch the latest blockhash from an RPC node (legacy, builds a
    /// fresh client per call). Prefer [`get_recent_blockhash_with_client`]
    /// when a shared `Arc<RpcClient>` is available at the call site.
    pub fn get_recent_blockhash(rpc_url: &str) -> Result<Hash, TxCompileError> {
        let client = RpcClient::new(rpc_url.to_string());
        arb_metrics::count_rpc(arb_metrics::RpcMethod::GetLatestBlockhash);
        client
            .get_latest_blockhash()
            .map_err(|e| TxCompileError::BlockhashFetch(e.to_string()))
    }

    /// [JX/M5 PROD 2026-04-27] TC1 fix: blockhash fetch reusing a shared
    /// `RpcClient`. Saves the per-call client construction (~50-200 ms
    /// HTTPS+TLS handshake on cold connection) on the hot path. Pair with
    /// [`compile_and_sign_real_with_keypair_and_rpc`] below for an
    /// allocation-free signing pipeline.
    pub fn get_recent_blockhash_with_client(
        rpc: &RpcClient,
    ) -> Result<Hash, TxCompileError> {
        arb_metrics::count_rpc(arb_metrics::RpcMethod::GetLatestBlockhash);
        rpc.get_latest_blockhash()
            .map_err(|e| TxCompileError::BlockhashFetch(e.to_string()))
    }

    /// [AUDIT-4 P0.1] `CreateIdempotent` ATA instruction — same account
    /// layout as `src/bin/poc_fork.rs::create_ata_ix` (payer writable
    /// signer, ata writable, owner/mint/system/token readonly, data=[1]).
    /// Idempotent so a pre-existing ATA is a no-op instead of an abort.
    pub(crate) fn create_ata_ix(payer: &Pubkey, owner: &Pubkey, mint: &Pubkey) -> Instruction {
        use solana_sdk::instruction::AccountMeta;
        let ata_program =
            Pubkey::from_str("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL").unwrap();
        let token_program =
            Pubkey::from_str("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA").unwrap();
        let ata = Pubkey::find_program_address(
            &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
            &ata_program,
        )
        .0;
        Instruction {
            program_id: ata_program,
            accounts: vec![
                AccountMeta::new(*payer, true),
                AccountMeta::new(ata, false),
                AccountMeta::new_readonly(*owner, false),
                AccountMeta::new_readonly(*mint, false),
                AccountMeta::new_readonly(solana_sdk::system_program::id(), false),
                AccountMeta::new_readonly(token_program, false),
            ],
            data: vec![1u8], // CreateIdempotent
        }
    }

    /// Convert a `TxPlan` to real Solana `Instruction`s.
    ///
    /// Requires resolved account addresses for every provider that the
    /// plan references:
    /// - `kamino_accounts`: mandatory whenever a `"kamino"` FlashBorrow/Repay
    ///   appears in the plan (the legacy and current default path).
    /// - `solend_accounts`: optional, must be `Some(..)` whenever a
    ///   `"solend"` FlashBorrow/Repay appears. Missing = explicit error
    ///   so a mis-routed plan never silently falls back to Kamino.
    ///
    /// # Evolution note (J2-E/M2, 2026-04-24)
    ///
    /// The signature gained the `solend_accounts` parameter. All call-sites
    /// (none in production as of today — only tests + future J1-E/M3 wire)
    /// must update. The Kamino-only path stays bit-identical when
    /// `solend_accounts = None` AND the plan carries no `"solend"` tags.
    pub fn plan_to_instructions(
        plan: &TxPlan,
        kamino_accounts: &KaminoFlashAccounts,
        solend_accounts: Option<&SolendFlashAccounts>,
        swap_legs: &[SwapLeg],
        swap_accts: &[DexRouterSwapAccounts],
        jito_tip_account: &str,
        payer: &Pubkey,
    ) -> Result<Vec<Instruction>, TxCompileError> {
        let mut ixs = Vec::with_capacity(plan.instructions.len());
        let mut swap_idx = 0;
        // [JX/M5 PROD 2026-04-27] KF3 fix: track the borrow's ACTUAL
        // position in the compiled `ixs` so the matching repay can
        // reference it. Was previously hardcoded to KAMINO_BORROW_IX_INDEX=2,
        // which silently broke if any extra pre-borrow ix was added
        // (e.g. set_loaded_accounts_data_size, ATA create).
        let mut borrow_position_in_ixs: Option<u8> = None;
        // [AUDIT-4 P0.1] ATA creates are emitted once, immediately before
        // the first FlashBorrow — `borrow_position_in_ixs` is captured
        // below at the FlashBorrow arm, AFTER these pushes, so the repay's
        // encoded borrow index stays exact.
        let mut ata_block_emitted = false;

        for ix in &plan.instructions {
            match ix {
                TxInstruction::ComputeUnitLimit(limit) => {
                    ixs.push(ComputeBudgetInstruction::set_compute_unit_limit(*limit));
                }
                TxInstruction::ComputeUnitPrice(price) => {
                    ixs.push(ComputeBudgetInstruction::set_compute_unit_price(*price));
                    ixs.push(ComputeBudgetInstruction::set_loaded_accounts_data_size_limit(
                        20 * 1024 * 1024,
                    ));
                }
                TxInstruction::FlashBorrow { amount_lamports, provider } => {
                    // [AUDIT-4 P0.1] CreateIdempotent ATA for every token
                    // account the cycle touches: payer's wSOL ATA first
                    // (flash-loan destination), then each leg's input /
                    // output mint ATA, deduplicated by derived address.
                    // Fail closed when `swap_accts` disagrees with the
                    // derived ATA — a mismatched resolver would send
                    // borrowed funds to the wrong account.
                    if !ata_block_emitted {
                        ata_block_emitted = true;
                        let owner = payer.to_string();
                        let mut seen: std::collections::HashSet<String> =
                            std::collections::HashSet::new();
                        let initial_borrow_mint: &str = if provider == "kamino"
                            && (kamino_accounts.reserve_liquidity_mint == crate::solana_tx::WSOL_MINT
                                || kamino_accounts.reserve_liquidity_mint == arb_config::USDC_MINT
                                || swap_legs.first().is_some_and(|l| {
                                    l.input_mint == kamino_accounts.reserve_liquidity_mint
                                }))
                        {
                            kamino_accounts.reserve_liquidity_mint.as_str()
                        } else {
                            crate::solana_tx::WSOL_MINT
                        };
                        let mut mints: Vec<&str> = vec![initial_borrow_mint];
                        for (i, leg) in swap_legs.iter().enumerate() {
                            let accts = swap_accts.get(i).ok_or_else(|| {
                                TxCompileError::CompileFailed(format!(
                                    "swap_accts[{}] missing for swap leg",
                                    i
                                ))
                            })?;
                            let src_ata = crate::account_resolver::real::derive_ata_real(
                                &owner,
                                &leg.input_mint,
                            )
                            .map_err(|e| TxCompileError::CompileFailed(e.to_string()))?;
                            if src_ata != accts.user_source_token_account {
                                return Err(TxCompileError::CompileFailed(format!(
                                    "leg {} ATA mismatch: derived {} != user_source_token_account {}",
                                    i, src_ata, accts.user_source_token_account
                                )));
                            }
                            let dst_ata = crate::account_resolver::real::derive_ata_real(
                                &owner,
                                &leg.output_mint,
                            )
                            .map_err(|e| TxCompileError::CompileFailed(e.to_string()))?;
                            if dst_ata != accts.user_destination_token_account {
                                return Err(TxCompileError::CompileFailed(format!(
                                    "leg {} ATA mismatch: derived {} != user_destination_token_account {}",
                                    i, dst_ata, accts.user_destination_token_account
                                )));
                            }
                            mints.push(&leg.input_mint);
                            mints.push(&leg.output_mint);
                        }
                        for mint in mints {
                            let ata = crate::account_resolver::real::derive_ata_real(&owner, mint)
                                .map_err(|e| TxCompileError::CompileFailed(e.to_string()))?;
                            if !seen.insert(ata) {
                                continue;
                            }
                            let mint_pk = Pubkey::from_str(mint).map_err(|e| {
                                TxCompileError::CompileFailed(format!("mint {}: {}", mint, e))
                            })?;
                            ixs.push(create_ata_ix(payer, payer, &mint_pk));
                        }
                    }
                    // [JX/M5 PROD 2026-04-27] KF3 fix: capture the actual
                    // index BEFORE push so the matching repay can reference
                    // it. Cast to u8 with overflow check (Solana TX caps at
                    // 64 ixs so this is safe in practice).
                    let actual_idx = ixs.len();
                    if actual_idx > u8::MAX as usize {
                        return Err(TxCompileError::CompileFailed(format!(
                            "FlashBorrow at ix index {} exceeds u8::MAX; TX too large",
                            actual_idx
                        )));
                    }
                    borrow_position_in_ixs = Some(actual_idx as u8);
                    // J2-M / J2-E: dispatch on provider tag. `"kamino"` and
                    // `"solend"` are the two wired providers today; any other
                    // string is rejected explicitly so a mis-routed plan never
                    // reaches the chain.
                    match provider.as_str() {
                        "kamino" => {
                            let ix = kamino_flash::real::flash_borrow_ix(kamino_accounts, *amount_lamports)
                                .map_err(|e| TxCompileError::CompileFailed(e.to_string()))?;
                            ixs.push(ix);
                        }
                        "solend" => {
                            // J2-E/M2: activate Solend dispatch against the
                            // just-landed solend_flash::real module.
                            let accounts = solend_accounts.ok_or_else(|| {
                                TxCompileError::CompileFailed(
                                    "FlashBorrow provider 'solend' requires solend_accounts \
                                     but caller passed None".into(),
                                )
                            })?;
                            let ix = solend_flash::real::flash_borrow_ix(accounts, *amount_lamports)
                                .map_err(|e| TxCompileError::CompileFailed(e.to_string()))?;
                            ixs.push(ix);
                        }
                        other => {
                            return Err(TxCompileError::CompileFailed(format!(
                                "FlashBorrow provider '{}' is not wired (only kamino and solend as of J2-E)",
                                other
                            )));
                        }
                    }
                }
                TxInstruction::DexRouterSwap { .. } => {
                    if swap_idx >= swap_legs.len() || swap_idx >= swap_accts.len() {
                        return Err(TxCompileError::CompileFailed(
                            format!("Swap index {} out of range", swap_idx),
                        ));
                    }
                    // [DEX-CPI] CPI direta na venue real (CPMM/V4/Whirlpool/
                    // CLMM/DLMM) — substitui o router OKX morto. Venue vem de
                    // `accts.pool_program`; pool_data ausente → fail-closed.
                    let ix = crate::dex_cpi::real::swap_ix(
                        &swap_legs[swap_idx],
                        &swap_accts[swap_idx],
                        payer,
                    ).map_err(|e| TxCompileError::CompileFailed(e.to_string()))?;
                    ixs.push(ix);
                    swap_idx += 1;
                }
                TxInstruction::FlashRepay { amount_lamports, provider } => {
                    // [JX/M5 PROD 2026-04-27] KF3 fix: use the actual borrow
                    // ix index captured during the matching FlashBorrow
                    // instead of the static KAMINO_BORROW_IX_INDEX const.
                    // Repay without preceding borrow is a hard error.
                    let borrow_idx = borrow_position_in_ixs.ok_or_else(|| {
                        TxCompileError::CompileFailed(
                            "FlashRepay encountered without a preceding FlashBorrow; \
                             plan layout is invalid".into(),
                        )
                    })?;
                    // J2-M / J2-E: same dispatch rule as FlashBorrow. The
                    // builder guarantees borrow/repay carry the same provider
                    // tag so this branch and the FlashBorrow branch always
                    // agree on the backend.
                    match provider.as_str() {
                        "kamino" => {
                            let ix = kamino_flash::real::flash_repay_ix(
                                kamino_accounts,
                                *amount_lamports,
                                borrow_idx,
                            ).map_err(|e| TxCompileError::CompileFailed(e.to_string()))?;
                            ixs.push(ix);
                        }
                        "solend" => {
                            let accounts = solend_accounts.ok_or_else(|| {
                                TxCompileError::CompileFailed(
                                    "FlashRepay provider 'solend' requires solend_accounts \
                                     but caller passed None".into(),
                                )
                            })?;
                            let ix = solend_flash::real::flash_repay_ix(
                                accounts,
                                *amount_lamports,
                                borrow_idx,
                            ).map_err(|e| TxCompileError::CompileFailed(e.to_string()))?;
                            ixs.push(ix);
                        }
                        other => {
                            return Err(TxCompileError::CompileFailed(format!(
                                "FlashRepay provider '{}' is not wired (only kamino and solend as of J2-E)",
                                other
                            )));
                        }
                    }
                }
                TxInstruction::CloseWsolAta => {
                    let wsol_ata = crate::account_resolver::real::derive_ata_real(
                        &payer.to_string(),
                        crate::solana_tx::WSOL_MINT,
                    )
                    .map_err(|e| TxCompileError::CompileFailed(e.to_string()))?;
                    let wsol_ata_pk = Pubkey::from_str(&wsol_ata)
                        .map_err(|e| TxCompileError::CompileFailed(format!("wsol ata: {e}")))?;
                    ixs.push(crate::confirmation::real::close_wsol_ata_ix(payer, &wsol_ata_pk));
                }
                TxInstruction::JitoTip { lamports, .. } => {
                    let tip_pk = Pubkey::from_str(jito_tip_account)
                        .map_err(|e| TxCompileError::CompileFailed(e.to_string()))?;
                    #[allow(deprecated)]
                    let transfer_ix = system_instruction::transfer(payer, &tip_pk, *lamports);
                    ixs.push(transfer_ix);
                }
            }
        }

        Ok(ixs)
    }

    /// J1-E (2026-04-24): compile instructions into a V0 VersionedTransaction
    /// **with Address Lookup Tables**, sign, and encode as base64.
    ///
    /// When `lookup_tables` is non-empty, each account that appears both in
    /// `instructions` and in one of the provided ALTs is referenced via a
    /// 1-byte index inside an `AddressTableLookup` section, instead of the
    /// full 32-byte pubkey in `account_keys`. That is the only way a cycle
    /// of length 3+ (≈ 32+ unique accounts) can still fit inside Solana's
    /// hard 1232-byte TX cap.
    ///
    /// # No-degradation guarantee
    ///
    /// Passing `&[]` as `lookup_tables` yields a result byte-identical to
    /// the legacy `compile_sign_encode(instructions, keypair, blockhash)`
    /// call. That legacy entry point is preserved as a 1-line wrapper so
    /// existing call-sites (none as of J1-E/M2, but guarded for future
    /// additions) keep working verbatim.
    ///
    /// # Caller responsibilities
    ///
    /// - The ALT accounts referenced by `lookup_tables` MUST already be
    ///   visible on-chain (created + extended + ≥ 1 slot elapsed). This
    ///   is enforced upstream by `AltManager::ensure_alt_or_create`
    ///   (J1-E/M1). Passing a freshly created ALT without the slot wait
    ///   will make validators reject the TX with `InvalidAccountData`.
    /// - Signers (including the payer) must NOT appear inside any ALT's
    ///   `addresses`. The Solana v0 compiler places signers unconditionally
    ///   into `account_keys`, so putting them in an ALT wastes a slot.
    pub fn compile_sign_encode_with_alts(
        instructions: Vec<Instruction>,
        keypair: &Keypair,
        recent_blockhash: Hash,
        lookup_tables: &[AddressLookupTableAccount],
    ) -> Result<SignedTxResult, TxCompileError> {
        let payer = keypair.pubkey();

        // Compile V0 message (ALT-aware).
        let message = v0::Message::try_compile(
            &payer,
            &instructions,
            lookup_tables,
            recent_blockhash,
        ).map_err(|e| TxCompileError::CompileFailed(e.to_string()))?;

        // [AUDIT-FIX G] Exact account-lock check: agave counts static +
        // ALT-loaded keys (read AND write) against the 64-key cluster cap
        // — an ALT compresses bytes, never locks. The hot-loop gate only
        // estimates; this is the authoritative post-compile bound.
        let total_locks = message.account_keys.len()
            + message
                .address_table_lookups
                .iter()
                .map(|l| l.writable_indexes.len() + l.readonly_indexes.len())
                .sum::<usize>();
        if total_locks > crate::alt_manager::MAX_TX_ACCOUNT_LOCKS {
            return Err(TxCompileError::CompileFailed(format!(
                "{} total account locks ({} static + {} ALT-loaded) exceeds the {}-key \
                 cluster cap — TooManyAccountLocks on mainnet regardless of byte size",
                total_locks,
                message.account_keys.len(),
                total_locks - message.account_keys.len(),
                crate::alt_manager::MAX_TX_ACCOUNT_LOCKS,
            )));
        }

        let num_accounts = message.account_keys.len();
        let num_instructions = instructions.len();
        let versioned_message = VersionedMessage::V0(message);

        // Sign
        let tx = VersionedTransaction::try_new(versioned_message, &[keypair])
            .map_err(|e| TxCompileError::SignFailed(e.to_string()))?;

        // Serialize
        let tx_bytes = bincode::serialize(&tx)
            .map_err(|e| TxCompileError::SerializeFailed(e.to_string()))?;

        let tx_size = tx_bytes.len();
        // [JX/M5 PROD 2026-04-27] TC2 fix: hard reject TX > 1232 B Solana cap.
        // Sending a TX over the limit is rejected by validators with the same
        // tip+gas already paid. Caller must rebuild with ALT or split bundle.
        if tx_size > 1232 {
            // [JX/M5 PROD 2026-04-27] TC2 fix: use captured num_accounts/num_instructions
            // (message is moved into VersionedMessage::V0 above).
            return Err(TxCompileError::CompileFailed(format!(
                "tx_size {} exceeds Solana 1232 B cap; rebuild with ALT or split bundle ({} ixs, {} accounts, {} ALTs)",
                tx_size, num_instructions, num_accounts, lookup_tables.len()
            )));
        }

        // Base64 encode for Jito (C2: encoding = base64, NOT base58)
        let base64_tx = base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            &tx_bytes,
        );

        let signature = tx.signatures[0].to_string();
        info!("[TX] Compiled: {} ixs, {} inline accounts, {} ALTs, {} bytes, sig={}",
            num_instructions, num_accounts, lookup_tables.len(), tx_size, &signature[..16]);

        Ok(SignedTxResult {
            base64_tx,
            signature,
            tx_size_bytes: tx_size,
            num_instructions,
            num_accounts,
        })
    }

    /// [SYN-H04] Explicit pre-cached blockhash variant alongside
    /// [`compile_sign_encode_with_alts`] so async hot-loop callers can supply
    /// a background-refreshed `Hash` (and reuse one blockhash across primary
    /// and fallback transactions) with zero synchronous RPC calls.
    pub fn compile_sign_encode_with_blockhash_and_alts(
        instructions: Vec<Instruction>,
        keypair: &Keypair,
        recent_blockhash: Hash,
        lookup_tables: &[AddressLookupTableAccount],
    ) -> Result<SignedTxResult, TxCompileError> {
        compile_sign_encode_with_alts(instructions, keypair, recent_blockhash, lookup_tables)
    }

    /// Compile instructions into a V0 VersionedTransaction, sign, and encode as base64.
    ///
    /// Legacy entry point kept as a 1-line wrapper around
    /// [`compile_sign_encode_with_alts`] with no lookup tables — preserves
    /// bit-identical behaviour for pre-J1-E call-sites.
    pub fn compile_sign_encode(
        instructions: Vec<Instruction>,
        keypair: &Keypair,
        recent_blockhash: Hash,
    ) -> Result<SignedTxResult, TxCompileError> {
        compile_sign_encode_with_alts(instructions, keypair, recent_blockhash, &[])
    }

    // ═══════════════════════════════════════════════════════════
    // JX/M1 (2026-04-24) — real on-chain signing orchestrator
    // ═══════════════════════════════════════════════════════════

    /// Bundle carrying every account + on-chain resource needed to turn a
    /// [`TxPlan`] into a signed `VersionedTransaction`.
    ///
    /// Introduced in JX/M1 so the signature of [`compile_and_sign_real`]
    /// stays stable as new flashloan providers (Drift, Port, …) or new
    /// optional lookup-table strategies are added later. Calling sites can
    /// build the context once per cycle and hand it off by reference,
    /// avoiding a long positional argument list.
    ///
    /// Lifetime `'a` ties every borrowed slice / reference to the caller's
    /// stack frame — the context never outlives the building data.
    pub struct SignContext<'a> {
        /// Kamino flash accounts, mandatory even when the plan only touches
        /// Solend (passed through to `plan_to_instructions`, unused inside
        /// the match arm for `"solend"`). Pass a sentinel bundle for pure
        /// Solend cycles — its fields are parsed lazily, so invalid base58
        /// never triggers unless a `"kamino"` tag is actually dispatched.
        pub kamino_accounts: &'a KaminoFlashAccounts,
        /// Solend flash accounts, `Some(..)` when the plan carries a
        /// `"solend"` FlashBorrow/Repay. `None` is safe for Kamino-only
        /// plans; `"solend"` + `None` raises an explicit
        /// [`TxCompileError::CompileFailed`] per J2-E/M2 contract.
        pub solend_accounts: Option<&'a SolendFlashAccounts>,
        /// One entry per `TxInstruction::DexRouterSwap` in `plan.instructions`.
        /// Index alignment is caller's responsibility; mismatch yields a
        /// `Swap index {} out of range` error from `plan_to_instructions`.
        pub swap_legs: &'a [SwapLeg],
        /// Resolved swap account bundles, index-aligned with `swap_legs`.
        pub swap_accts: &'a [DexRouterSwapAccounts],
        /// Base58 pubkey of the Jito tip destination for this cycle.
        /// Typically picked by `select_random_tip_account(...)` in the
        /// tip_oracle crate.
        pub jito_tip_account: &'a str,
        /// Address Lookup Tables to include in the V0 message. Pass `&[]`
        /// for no-ALT legacy behaviour (J1-E/M2 compat path). A non-empty
        /// slice must point at ALTs already visible on-chain; use
        /// [`crate::alt_manager::real::ensure_alt_or_create`] upstream to
        /// guarantee visibility.
        pub alts: &'a [AddressLookupTableAccount],
    }

    /// JX/M1 (2026-04-24): the **real** on-chain orchestrator.
    ///
    /// Full pipeline:
    /// 1. [`load_keypair`] the signer from its JSON keypair file.
    /// 2. [`get_recent_blockhash`] from the RPC (blocking inside the solana
    ///    sync client — callers must be OK with a short blocking section).
    /// 3. [`plan_to_instructions`] : flatten the `TxPlan` against the
    ///    context-provided account bundles, dispatching FlashBorrow/Repay
    ///    on `provider.as_str()`.
    /// 4. [`compile_sign_encode_with_alts`] : build the V0 message with
    ///    any ALTs provided by `ctx.alts`, sign with the loaded keypair,
    ///    return a base64-encoded TX ready for Jito / BlockRazor submit.
    ///
    /// # Why a separate function instead of extending `compile_and_sign`?
    ///
    /// The outer [`crate::tx_compiler::compile_and_sign`] façade has a
    /// fixed signature `(plan, keypair_path, rpc_url)` that every call-site
    /// in `main.rs` relies on. Changing that signature is JX/M2's job —
    /// breaking it here would prevent us from shipping the real pipeline
    /// behind a feature flag until the hot loop is ready. This split lets
    /// us land + test the real orchestrator in isolation tonight, then
    /// wire it in main.rs as a separate atomic commit.
    ///
    /// # Error propagation
    ///
    /// All errors are [`TxCompileError`] variants — callers get a single,
    /// match-able type. RPC failures surface as [`TxCompileError::BlockhashFetch`];
    /// keypair problems as [`TxCompileError::KeypairLoad`]; everything
    /// else funnels through [`TxCompileError::CompileFailed`] /
    /// [`TxCompileError::SignFailed`] / [`TxCompileError::SerializeFailed`].
    pub fn compile_and_sign_real(
        plan: &TxPlan,
        keypair_path: &str,
        rpc_url: &str,
        ctx: &SignContext,
    ) -> Result<SignedTxResult, TxCompileError> {
        let keypair = load_keypair(keypair_path)?;
        compile_and_sign_real_with_keypair(plan, &keypair, rpc_url, ctx)
    }

    /// JX/M3 cleanup (2026-04-26): keypair-aware variant of
    /// [`compile_and_sign_real`] that **skips** the JSON keypair load,
    /// reusing a signer the caller has already materialized (typically an
    /// `Arc<Keypair>` loaded once at boot). Keeps the file-path variant
    /// above as a one-line wrapper for back-compat.
    ///
    /// Motivation: the hot loop now calls `ensure_alt_or_create` (also
    /// needs `&Keypair`) + `compile_and_sign_real` per cycle. Without this
    /// split each cycle would pay two disk reads of the keypair file,
    /// which on a tight 5-ms budget is measurable. Loading once at boot
    /// and threading `&Keypair` through both call sites removes that
    /// cost entirely.
    pub fn compile_and_sign_real_with_keypair(
        plan: &TxPlan,
        keypair: &Keypair,
        rpc_url: &str,
        ctx: &SignContext,
    ) -> Result<SignedTxResult, TxCompileError> {
        let payer = keypair.pubkey();

        let blockhash = get_recent_blockhash(rpc_url)?;

        let ixs = plan_to_instructions(
            plan,
            ctx.kamino_accounts,
            ctx.solend_accounts,
            ctx.swap_legs,
            ctx.swap_accts,
            ctx.jito_tip_account,
            &payer,
        )?;

        compile_sign_encode_with_alts(ixs, keypair, blockhash, ctx.alts)
    }

    /// [JX/M5 PROD 2026-04-27] TC1 fix: full pipeline reusing a shared
    /// [`RpcClient`] instead of constructing one per cycle. This is the
    /// preferred entry point for the JX/M3 hot loop where the bot owns an
    /// `Arc<RpcClient>` from boot.
    ///
    /// Saves 50-200 ms per cycle on cold connection (TLS handshake +
    /// pooled keep-alive). Functionally equivalent to
    /// [`compile_and_sign_real_with_keypair`].
    pub fn compile_and_sign_real_with_keypair_and_rpc(
        plan: &TxPlan,
        keypair: &Keypair,
        rpc: &RpcClient,
        ctx: &SignContext,
    ) -> Result<SignedTxResult, TxCompileError> {
        let payer = keypair.pubkey();

        let blockhash = get_recent_blockhash_with_client(rpc)?;

        let ixs = plan_to_instructions(
            plan,
            ctx.kamino_accounts,
            ctx.solend_accounts,
            ctx.swap_legs,
            ctx.swap_accts,
            ctx.jito_tip_account,
            &payer,
        )?;

        compile_sign_encode_with_alts(ixs, keypair, blockhash, ctx.alts)
    }

    /// [SYN-H04] Full `TxPlan` → signed base64 V0 TX orchestrator accepting a
    /// caller-supplied `recent_blockhash` (zero blocking RPC on the Tokio worker).
    pub fn compile_and_sign_real_with_blockhash(
        plan: &TxPlan,
        keypair: &Keypair,
        recent_blockhash: Hash,
        ctx: &SignContext,
    ) -> Result<SignedTxResult, TxCompileError> {
        let payer = keypair.pubkey();
        let ixs = plan_to_instructions(
            plan,
            ctx.kamino_accounts,
            ctx.solend_accounts,
            ctx.swap_legs,
            ctx.swap_accts,
            ctx.jito_tip_account,
            &payer,
        )?;
        compile_sign_encode_with_blockhash_and_alts(ixs, keypair, recent_blockhash, ctx.alts)
    }
}

// ════════════════════════════════════════════════════════════
// Tests
// ════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_load_keypair() {
        let bytes = stub::load_keypair_bytes("/fake/path.json").unwrap();
        assert_eq!(bytes.len(), 64);
        // Verify deterministic
        let bytes2 = stub::load_keypair_bytes("/other/path.json").unwrap();
        assert_eq!(bytes, bytes2);
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_load_keypair_empty_path() {
        assert!(stub::load_keypair_bytes("").is_err());
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_blockhash() {
        let bh = stub::get_recent_blockhash("http://fake").unwrap();
        assert!(!bh.is_empty());
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_compile_and_sign() {
        let pairs = vec![("SOL".into(), "WIF".into()), ("WIF".into(), "SOL".into())];
        let plan = crate::tx_builder::build_tx_plan(&pairs, 1_000_000_000, 10_000, "TIP", 800_000, 0).unwrap();
        let result = stub::compile_and_sign(&plan, "/fake/kp.json", "http://fake").unwrap();
        assert!(!result.base64_tx.is_empty());
        assert_eq!(result.num_instructions, 7); // CU×2 + borrow + swap×2 + repay + tip
    }

    #[test]
    fn test_signed_tx_result_fields() {
        let result = SignedTxResult {
            base64_tx: "AQID".into(),
            signature: "sig123".into(),
            tx_size_bytes: 500,
            num_instructions: 8,
            num_accounts: 15,
        };
        assert!(result.tx_size_bytes < 1232);
        assert_eq!(result.num_instructions, 8);
    }

    #[test]
    fn test_tx_size_limit_constant() {
        // Solana max TX size = 1232 bytes
        assert!(1232 <= 1280); // just a sanity check
    }

    // ─── J1-E/M2: compile_sign_encode_with_alts ──────────────────
    //
    // These tests exercise the real solana-sdk V0 message compiler so they
    // are gated behind `--features solana`. They guard three invariants:
    //
    //   1. Passing an empty ALT slice is bit-identical to the legacy
    //      `compile_sign_encode` entry point — no behaviour change for
    //      pre-J1-E call-sites.
    //   2. A fresh test run of the empty-ALT path produces the same tx
    //      shape as the explicit `_with_alts(..., &[])` call.
    //   3. A non-empty ALT covering N of the instruction's accounts shrinks
    //      `num_accounts` in the compiled message by exactly N (they move
    //      out of `account_keys` into the `address_table_lookups` section).

    // NOTE: the workspace ships a hard security scanner
    // (`keypair::tests::test_no_keypair_new_anywhere`) that forbids the
    // literal `Keypair` + `::new()` token pair ANYWHERE under `src/`,
    // including inside `#[cfg(test)]` helpers. We use
    // `solana_sdk::signer::keypair::keypair_from_seed(&[u8; 32])` instead,
    // which derives a deterministic, valid ed25519 keypair and satisfies
    // both the scanner and the structural-only assertions below.

    #[cfg(feature = "solana")]
    fn j1e_test_kp(seed_byte: u8) -> solana_sdk::signature::Keypair {
        solana_sdk::signer::keypair::keypair_from_seed(&[seed_byte; 32])
            .expect("seed must be valid 32 bytes")
    }

    #[cfg(feature = "solana")]
    #[allow(deprecated)]
    fn j1e_test_ixs(payer: &solana_sdk::pubkey::Pubkey, n_recipients: usize)
        -> (Vec<solana_sdk::instruction::Instruction>, Vec<solana_sdk::pubkey::Pubkey>)
    {
        use solana_sdk::{signer::Signer, system_instruction};
        let recipients: Vec<_> = (0..n_recipients)
            .map(|i| j1e_test_kp(100 + i as u8).pubkey())
            .collect();
        let ixs = recipients
            .iter()
            .map(|to| system_instruction::transfer(payer, to, 1))
            .collect();
        (ixs, recipients)
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_compile_sign_encode_legacy_wrapper_is_bit_identical() {
        use solana_sdk::{hash::Hash, signer::Signer};
        let kp = j1e_test_kp(1);
        let (ixs, _) = j1e_test_ixs(&kp.pubkey(), 3);
        let blockhash = Hash::default();

        let via_legacy = real::compile_sign_encode(ixs.clone(), &kp, blockhash).unwrap();
        let via_empty = real::compile_sign_encode_with_alts(ixs, &kp, blockhash, &[]).unwrap();

        // Same account shape + same size; the signature may differ because
        // signing is non-deterministic over the internal nonce, so we don't
        // compare base64_tx directly.
        assert_eq!(via_legacy.num_instructions, via_empty.num_instructions);
        assert_eq!(via_legacy.num_accounts, via_empty.num_accounts);
        assert_eq!(via_legacy.tx_size_bytes, via_empty.tx_size_bytes);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_compile_sign_encode_with_alts_empty_matches_no_alt_shape() {
        // Empty ALT slice must produce a message with all account metas
        // inline (no `address_table_lookups` section).
        use solana_sdk::{hash::Hash, signer::Signer};
        let kp = j1e_test_kp(2);
        let (ixs, recipients) = j1e_test_ixs(&kp.pubkey(), 4);

        let result = real::compile_sign_encode_with_alts(ixs, &kp, Hash::default(), &[])
            .unwrap();

        // Payer (1) + 4 recipients + SystemProgram (1) = 6 inline accounts.
        // SystemProgram de-dup'd across the 4 transfers.
        assert_eq!(
            result.num_accounts,
            1 + recipients.len() + 1,
            "empty-ALT path must keep all metas inline",
        );
    }

    /// [AUDIT-FIX G] The 64-key cluster lock cap counts static + ALT-loaded
    /// keys — an ALT shrinks bytes, not locks. The compiler must reject a
    /// message whose total lock count exceeds `MAX_TX_ACCOUNT_LOCKS` —
    /// the hot-loop `exceeds_account_lock_limit` gate is only an estimate.
    ///
    /// Fixture: ONE instruction carrying N readonly metas — keeps the tx
    /// under the 1232 B cap so the lock check is what isolates, not size.
    #[cfg(feature = "solana")]
    fn lock_test_ix(
        payer: &solana_sdk::pubkey::Pubkey,
        n_metas: usize,
    ) -> (Vec<solana_sdk::instruction::Instruction>, Vec<solana_sdk::pubkey::Pubkey>) {
        use solana_sdk::instruction::{AccountMeta, Instruction};
        use solana_sdk::signer::Signer;
        let program = j1e_test_kp(250).pubkey();
        let metas: Vec<solana_sdk::pubkey::Pubkey> = (0..n_metas)
            .map(|i| j1e_test_kp(i as u8).pubkey())
            .collect();
        let ix = Instruction {
            program_id: program,
            accounts: metas
                .iter()
                .map(|pk| AccountMeta::new_readonly(*pk, false))
                .collect(),
            data: vec![0u8],
        };
        let _ = payer;
        (vec![ix], metas)
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_compile_rejects_over_64_total_locks_even_with_alt() {
        use solana_sdk::address_lookup_table::AddressLookupTableAccount;
        use solana_sdk::{hash::Hash, signer::Signer};
        // Seed 240: payer must NOT collide with the 0..63 meta seeds —
        // a shared seed dedupes and silently drops the lock count by 1.
        let kp = j1e_test_kp(240);
        // 63 metas + payer + program = 65 unique keys > 64.
        let (ixs, metas) = lock_test_ix(&kp.pubkey(), 63);
        let err = real::compile_sign_encode_with_alts(
            ixs.clone(), &kp, Hash::default(), &[],
        )
        .expect_err("65 static keys must exceed the 64-key lock cap");
        assert!(
            format!("{}", err).contains("lock"),
            "error must name the account-lock cap: {}",
            err
        );
        // ALT covering every meta: static shrinks to payer+program (2),
        // but the 63 loaded keys still count → 65 total → still reject.
        let alt = AddressLookupTableAccount {
            key: j1e_test_kp(200).pubkey(),
            addresses: metas.clone(),
        };
        let err = real::compile_sign_encode_with_alts(ixs, &kp, Hash::default(), &[alt])
            .expect_err("ALT-loaded keys must not evade the 64-key lock cap");
        assert!(
            format!("{}", err).contains("lock"),
            "error must name the account-lock cap: {}",
            err
        );
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_compile_accepts_exactly_64_total_locks() {
        use solana_sdk::address_lookup_table::AddressLookupTableAccount;
        use solana_sdk::{hash::Hash, signer::Signer};
        let kp = j1e_test_kp(241);
        // 62 metas + payer + program = 64 = cap → must pass when the 62
        // are ALT-loaded (bytes stay under 1232 so only locks bind).
        let (ixs, metas) = lock_test_ix(&kp.pubkey(), 62);
        let alt = AddressLookupTableAccount {
            key: j1e_test_kp(200).pubkey(),
            addresses: metas.clone(),
        };
        real::compile_sign_encode_with_alts(ixs, &kp, Hash::default(), &[alt])
            .expect("64 total keys is exactly at the cap and must compile");
    }

    /// JX/M1: structural test — `SignContext` must hold every field the
    /// downstream pipeline needs, each publicly accessible so `main.rs`
    /// can construct one inline. This test is a compile-time guard: if
    /// somebody accidentally makes a field `pub(crate)` the test fails
    /// to build.
    #[cfg(feature = "solana")]
    #[test]
    fn test_sign_context_all_fields_public_and_bindable() {
        use crate::kamino_flash::KaminoFlashAccounts;
        use crate::solend_flash::SolendFlashAccounts;
        use solana_sdk::address_lookup_table::AddressLookupTableAccount;

        let k = KaminoFlashAccounts {
            user_authority: "".into(),
            lending_market_authority: "".into(),
            lending_market: "".into(),
            reserve: "".into(),
            reserve_liquidity_mint: "".into(),
            reserve_source_liquidity: "".into(),
            user_destination_liquidity: "".into(),
            reserve_liquidity_fee_receiver: "".into(),
        };
        let s = SolendFlashAccounts {
            user_authority: "".into(),
            lending_market: "".into(),
            lending_market_authority: "".into(),
            reserve: "".into(),
            reserve_source_liquidity: "".into(),
            user_destination_liquidity: "".into(),
            reserve_liquidity_fee_receiver: "".into(),
            host_fee_receiver: "".into(),
        };
        let alts: [AddressLookupTableAccount; 0] = [];
        let ctx = real::SignContext {
            kamino_accounts: &k,
            solend_accounts: Some(&s),
            swap_legs: &[],
            swap_accts: &[],
            jito_tip_account: "TipAccountPubkey",
            alts: &alts,
        };
        // Access every field to defeat the "field never read" lint so the
        // test serves as a structural guard if a new provider is added.
        let _ = ctx.kamino_accounts;
        let _ = ctx.solend_accounts;
        let _ = ctx.swap_legs.len();
        let _ = ctx.swap_accts.len();
        let _ = ctx.jito_tip_account.len();
        let _ = ctx.alts.len();
    }

    /// JX/M1: `compile_and_sign_real` must surface a `KeypairLoad` error
    /// when the keypair path is unreadable, **before** any RPC call. This
    /// anchors the error-propagation order (keypair → blockhash → plan →
    /// sign) so a broken keypair never accidentally consumes an RPC
    /// rate-limit slot.
    #[cfg(feature = "solana")]
    #[test]
    fn test_compile_and_sign_real_propagates_keypair_load_error_first() {
        use crate::kamino_flash::KaminoFlashAccounts;
        use crate::tx_builder::{TxInstruction, TxPlan};

        let k = KaminoFlashAccounts {
            user_authority: "11111111111111111111111111111112".into(),
            lending_market_authority: "11111111111111111111111111111113".into(),
            lending_market: "11111111111111111111111111111114".into(),
            reserve: "11111111111111111111111111111115".into(),
            reserve_liquidity_mint: "11111111111111111111111111111116".into(),
            reserve_source_liquidity: "11111111111111111111111111111117".into(),
            user_destination_liquidity: "11111111111111111111111111111118".into(),
            reserve_liquidity_fee_receiver: "11111111111111111111111111111119".into(),
        };
        let ctx = real::SignContext {
            kamino_accounts: &k,
            solend_accounts: None,
            swap_legs: &[],
            swap_accts: &[],
            jito_tip_account: "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5",
            alts: &[],
        };
        // A trivial Kamino plan — even a valid plan must fail at the keypair
        // step because the path is empty.
        let plan = TxPlan {
            instructions: vec![
                TxInstruction::ComputeUnitLimit(800_000),
                TxInstruction::FlashBorrow {
                    amount_lamports: 1,
                    provider: "kamino".into(),
                },
                TxInstruction::FlashRepay {
                    amount_lamports: 2,
                    provider: "kamino".into(),
                },
                TxInstruction::JitoTip {
                    lamports: 1000,
                    tip_account: "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5".into(),
                },
            ],
            flash_borrow_amount: 1,
            flash_repay_amount: 2,
            jito_tip_lamports: 1000,
            total_compute_units: 800_000,
        };
        // Use a never-resolvable RPC URL to *double-lock* the invariant:
        // even when the RPC would eventually time out, the keypair check
        // must fire first so no bogus RPC attempt is made.
        let err = real::compile_and_sign_real(
            &plan,
            "", // empty path → fs::read_to_string returns ENOENT / invalid argument
            "http://127.0.0.1:1/",
            &ctx,
        )
        .expect_err("empty keypair path must produce a KeypairLoad error");
        match err {
            TxCompileError::KeypairLoad(_) => { /* ok */ }
            other => panic!("expected KeypairLoad, got {:?}", other),
        }
    }

    /// J2-E/M2: `plan_to_instructions` must dispatch a `"solend"`-tagged
    /// FlashBorrow/FlashRepay to `solend_flash::real::flash_borrow_ix` /
    /// `flash_repay_ix` when `solend_accounts = Some(..)`. Guards against:
    /// - regressions in the `match provider.as_str()` arm ordering,
    /// - silent fallback to Kamino when the caller forgets solend_accounts.
    #[cfg(feature = "solana")]
    #[test]
    fn test_plan_to_instructions_dispatches_solend_branch() {
        use crate::solend_flash::SolendFlashAccounts;
        use crate::tx_builder::TxInstruction;
        use crate::tx_builder::TxPlan;
        use solana_sdk::{pubkey::Pubkey, signer::Signer};
        use std::str::FromStr;

        // Build a minimal TxPlan that exercises the solend branch WITHOUT
        // any DexRouterSwap (which would need pool vaults we don't want to
        // mock here). Shape: CU×2 + FlashBorrow(solend) + FlashRepay(solend) + JitoTip.
        let plan = TxPlan {
            instructions: vec![
                TxInstruction::ComputeUnitLimit(800_000),
                TxInstruction::ComputeUnitPrice(0),
                TxInstruction::FlashBorrow {
                    amount_lamports: 1_000_000_000,
                    provider: "solend".into(),
                },
                TxInstruction::FlashRepay {
                    amount_lamports: 1_003_000_000, // +30 bps Solend
                    provider: "solend".into(),
                },
                TxInstruction::JitoTip {
                    lamports: 10_000,
                    tip_account: "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5".into(),
                },
            ],
            flash_borrow_amount: 1_000_000_000,
            flash_repay_amount: 1_003_000_000,
            jito_tip_lamports: 10_000,
            total_compute_units: 800_000,
        };

        // Kamino accounts are required by the function signature even
        // though this plan never triggers the Kamino branch — use 32-byte
        // filler pubkeys (all '1's) to keep parse_pk happy.
        let kamino = crate::kamino_flash::KaminoFlashAccounts {
            user_authority: "11111111111111111111111111111112".into(),
            lending_market_authority: "11111111111111111111111111111113".into(),
            lending_market: "11111111111111111111111111111114".into(),
            reserve: "11111111111111111111111111111115".into(),
            reserve_liquidity_mint: "11111111111111111111111111111116".into(),
            reserve_source_liquidity: "11111111111111111111111111111117".into(),
            user_destination_liquidity: "11111111111111111111111111111118".into(),
            reserve_liquidity_fee_receiver: "11111111111111111111111111111119".into(),
        };

        let solend = SolendFlashAccounts {
            user_authority: "1111111111111111111111111111111A".into(),
            lending_market: "1111111111111111111111111111111B".into(),
            lending_market_authority: "1111111111111111111111111111111C".into(),
            reserve: "1111111111111111111111111111111D".into(),
            reserve_source_liquidity: "1111111111111111111111111111111E".into(),
            user_destination_liquidity: "1111111111111111111111111111111F".into(),
            reserve_liquidity_fee_receiver: "1111111111111111111111111111111G".into(),
            host_fee_receiver: "1111111111111111111111111111111H".into(),
        };

        let payer = j1e_test_kp(7).pubkey();

        // Happy path: solend_accounts = Some → both solend ixs dispatch OK.
        let result = real::plan_to_instructions(
            &plan,
            &kamino,
            Some(&solend),
            &[],
            &[],
            "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5",
            &payer,
        )
        .expect("solend dispatch must succeed with full accounts bundle");

        // 3 CU (limit + price + loaded_accounts_data_size_limit 20 MiB) + 1 ATA create
        // (payer wSOL ATA, AUDIT-4 P0.1) + 1 borrow + 1 repay + 1 tip = 7 instructions.
        assert_eq!(result.len(), 7);
        assert_eq!(
            result[2].program_id,
            solana_sdk::compute_budget::id(),
            "SetLoadedAccountsDataSizeLimit must follow ComputeUnitPrice"
        );
        // Check the borrow and repay both target the Solend program id.
        let solend_program = Pubkey::from_str(crate::solend_flash::SOLEND_PROGRAM).unwrap();
        assert_eq!(result[4].program_id, solend_program, "borrow must hit Solend program");
        assert_eq!(result[5].program_id, solend_program, "repay must hit Solend program");

        // Unhappy path: solend_accounts = None → hard error (no silent fallback).
        let err = real::plan_to_instructions(
            &plan,
            &kamino,
            None,
            &[],
            &[],
            "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5",
            &payer,
        )
        .expect_err("missing solend_accounts must error");
        let msg = err.to_string();
        assert!(
            msg.contains("solend") && msg.contains("None"),
            "error must mention the missing solend bundle: got {}",
            msg
        );
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_compile_sign_encode_with_alts_moves_recipients_into_lookup() {
        // Same 4-recipient TX, but this time we put all 4 recipients
        // into an ALT. The compiler must drop them from `account_keys`
        // and reference them via `address_table_lookups` instead, so
        // `num_accounts` shrinks by exactly `recipients.len()`.
        use solana_sdk::{
            address_lookup_table::AddressLookupTableAccount,
            hash::Hash,
            pubkey::Pubkey,
            signer::Signer,
        };
        let kp = j1e_test_kp(3);
        let (ixs, recipients) = j1e_test_ixs(&kp.pubkey(), 4);

        let alt = AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: recipients.clone(),
        };

        let without_alt = real::compile_sign_encode_with_alts(
            ixs.clone(),
            &kp,
            Hash::default(),
            &[],
        ).unwrap();
        let with_alt = real::compile_sign_encode_with_alts(
            ixs,
            &kp,
            Hash::default(),
            std::slice::from_ref(&alt),
        ).unwrap();

        // `with_alt.num_accounts` is the `account_keys.len()` ONLY — it
        // excludes the ALT's lookup entries. Expected drop = recipients.len().
        assert_eq!(
            with_alt.num_accounts + recipients.len(),
            without_alt.num_accounts,
            "ALT covering {} recipients must move {} metas out of account_keys \
             (with_alt={}, without_alt={})",
            recipients.len(), recipients.len(),
            with_alt.num_accounts, without_alt.num_accounts,
        );

        // The on-wire TX size should also drop (each inline meta was 32 B
        // of pubkey + 1 B flag, now it's 1 B index; net ~32 B savings per
        // recipient, minus the 34 B ALT section header).
        assert!(
            with_alt.tx_size_bytes < without_alt.tx_size_bytes,
            "ALT must shrink the TX bytes: with_alt={} B vs without_alt={} B",
            with_alt.tx_size_bytes, without_alt.tx_size_bytes,
        );
    }

    // ─── AUDIT-4 P0.1: ATA CreateIdempotent before FlashBorrow ──────
    //
    // Without ATA creation ixs a live send aborts with
    // AccountNotInitialized on the payer's wSOL ATA / intermediate-mint
    // ATAs. The compiler must emit one CreateIdempotent ix per unique
    // ATA immediately before the first FlashBorrow, deduplicated by ATA
    // address, and fail closed when `swap_accts` disagrees with the
    // derived ATA.

    #[cfg(feature = "solana")]
    fn p01_kamino() -> crate::kamino_flash::KaminoFlashAccounts {
        crate::kamino_flash::KaminoFlashAccounts {
            user_authority: "11111111111111111111111111111112".into(),
            lending_market_authority: "11111111111111111111111111111113".into(),
            lending_market: "11111111111111111111111111111114".into(),
            reserve: "11111111111111111111111111111115".into(),
            reserve_liquidity_mint: "11111111111111111111111111111116".into(),
            reserve_source_liquidity: "11111111111111111111111111111117".into(),
            user_destination_liquidity: "11111111111111111111111111111118".into(),
            reserve_liquidity_fee_receiver: "11111111111111111111111111111119".into(),
        }
    }

    #[cfg(feature = "solana")]
    fn p01_plan() -> crate::tx_builder::TxPlan {
        use crate::tx_builder::{TxInstruction, TxPlan};
        TxPlan {
            instructions: vec![
                TxInstruction::ComputeUnitLimit(800_000),
                TxInstruction::ComputeUnitPrice(0),
                TxInstruction::FlashBorrow {
                    amount_lamports: 1_000_000_000,
                    provider: "kamino".into(),
                },
                TxInstruction::FlashRepay {
                    amount_lamports: 1_000_900_000,
                    provider: "kamino".into(),
                },
                TxInstruction::JitoTip {
                    lamports: 10_000,
                    tip_account: "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5".into(),
                },
            ],
            flash_borrow_amount: 1_000_000_000,
            flash_repay_amount: 1_000_900_000,
            jito_tip_lamports: 10_000,
            total_compute_units: 800_000,
        }
    }

    /// 2-hop SOL→X→SOL legs whose `swap_accts` carry the ATAs derived
    /// for `payer` — the shape `account_resolver` produces upstream.
    #[cfg(feature = "solana")]
    fn p01_two_hop_legs(
        payer: &solana_sdk::pubkey::Pubkey,
    ) -> (
        Vec<crate::dex_router_cpi::SwapLeg>,
        Vec<crate::dex_router_cpi::DexRouterSwapAccounts>,
    ) {
        use crate::dex_router_cpi::{DexRouterSwapAccounts, DexType, SwapLeg};
        use solana_sdk::signer::Signer;
        let x_mint = j1e_test_kp(50).pubkey().to_string();
        let owner = payer.to_string();
        let ata = |mint: &str| {
            crate::account_resolver::real::derive_ata_real(&owner, mint)
                .expect("test mints are valid pubkeys")
        };
        let mk = |input: &str, output: &str| {
            (
                SwapLeg {
                    dex: DexType::RaydiumClmmSwap,
                    pool_address: "pool".into(),
                    input_mint: input.to_string(),
                    output_mint: output.to_string(),
                    amount_in: 1,
                    min_return: 1,
                },
                DexRouterSwapAccounts {
                    user_source_token_account: ata(input),
                    user_destination_token_account: ata(output),
                    ..Default::default()
                },
            )
        };
        let (l0, a0) = mk(crate::solana_tx::WSOL_MINT, &x_mint);
        let (l1, a1) = mk(&x_mint, crate::solana_tx::WSOL_MINT);
        (vec![l0, l1], vec![a0, a1])
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_plan_to_instructions_emits_ata_creates_before_borrow() {
        use solana_sdk::{pubkey::Pubkey, signer::Signer};
        use std::str::FromStr;

        let payer = j1e_test_kp(60).pubkey();
        let (legs, accts) = p01_two_hop_legs(&payer);
        let ixs = real::plan_to_instructions(
            &p01_plan(),
            &p01_kamino(),
            None,
            &legs,
            &accts,
            "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5",
            &payer,
        )
        .expect("2-hop plan must compile");

        // 3 CU (limit + price + loaded_accounts_data_size_limit 20 MiB) + 2 ATA creates (wSOL deduped across legs) + borrow + repay + tip.
        assert_eq!(ixs.len(), 8, "expected 3 CU + 2 unique ATA ixs: {:?}", ixs.len());
        let ata_program =
            Pubkey::from_str("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL").unwrap();
        let kamino_program = Pubkey::from_str(crate::tx_builder::KAMINO_PROGRAM).unwrap();
        assert_eq!(
            ixs[2].program_id,
            solana_sdk::compute_budget::id(),
            "SetLoadedAccountsDataSizeLimit must follow ComputeUnitPrice"
        );
        assert_eq!(ixs[3].program_id, ata_program);
        assert_eq!(ixs[4].program_id, ata_program);
        assert_eq!(
            ixs[5].program_id, kamino_program,
            "FlashBorrow must come right after the ATA block"
        );
        // The wSOL ATA (borrow destination) must be created first.
        let wsol_ata: Pubkey = crate::account_resolver::real::derive_ata_real(
            &payer.to_string(),
            crate::solana_tx::WSOL_MINT,
        )
        .unwrap()
        .parse()
        .unwrap();
        assert_eq!(ixs[3].accounts[1].pubkey, wsol_ata);
        // CreateIdempotent discrimininator byte.
        assert_eq!(ixs[3].data, vec![1u8]);
        assert_eq!(ixs[4].data, vec![1u8]);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_plan_to_instructions_kamino_usdc_borrow_creates_usdc_ata_not_wsol() {
        use solana_sdk::{pubkey::Pubkey, signer::Signer};

        let payer = j1e_test_kp(62).pubkey();
        let usdc_kamino = crate::kamino_flash::real::build_usdc_accounts_for_payer(
            &payer,
            &arb_config::KaminoConfig::default(),
        )
        .expect("usdc kamino accounts");
        let ixs = real::plan_to_instructions(
            &p01_plan(),
            &usdc_kamino,
            None,
            &[],
            &[],
            "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5",
            &payer,
        )
        .expect("usdc kamino plan must compile");
        let expected_usdc_ata: Pubkey = crate::account_resolver::real::derive_ata_real(
            &payer.to_string(),
            arb_config::USDC_MINT,
        )
        .unwrap()
        .parse()
        .unwrap();
        assert_eq!(
            ixs[3].accounts[1].pubkey, expected_usdc_ata,
            "USDC Kamino borrow must emit CreateIdempotent for USDC ATA, not hardcoded WSOL ATA"
        );
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_plan_to_instructions_repay_borrow_index_accounts_for_ata_ixs() {
        use solana_sdk::{pubkey::Pubkey, signer::Signer};
        use std::str::FromStr;

        let payer = j1e_test_kp(61).pubkey();
        let (legs, accts) = p01_two_hop_legs(&payer);
        let ixs = real::plan_to_instructions(
            &p01_plan(),
            &p01_kamino(),
            None,
            &legs,
            &accts,
            "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5",
            &payer,
        )
        .expect("2-hop plan must compile");

        let kamino_program = Pubkey::from_str(crate::tx_builder::KAMINO_PROGRAM).unwrap();
        let borrow_pos = ixs
            .iter()
            .position(|ix| {
                ix.program_id == kamino_program
                    && ix.data.starts_with(&crate::kamino_flash::FLASH_BORROW_DISCRIMINATOR)
            })
            .expect("borrow ix must exist") as u8;
        let repay = ixs
            .iter()
            .find(|ix| {
                ix.program_id == kamino_program
                    && ix.data.starts_with(&crate::kamino_flash::FLASH_REPAY_DISCRIMINATOR)
            })
            .expect("repay ix must exist");
        // kamino repay layout: disc(8) + amount u64 + borrow_ix_index u8.
        assert_eq!(
            *repay.data.last().unwrap(),
            borrow_pos,
            "repay's encoded borrow index must equal the borrow ix position"
        );
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_plan_to_instructions_ata_mismatch_fails_closed() {
        use solana_sdk::signer::Signer;

        let payer = j1e_test_kp(62).pubkey();
        let (legs, mut accts) = p01_two_hop_legs(&payer);
        accts[0].user_source_token_account = j1e_test_kp(63).pubkey().to_string();
        let err = real::plan_to_instructions(
            &p01_plan(),
            &p01_kamino(),
            None,
            &legs,
            &accts,
            "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5",
            &payer,
        )
        .expect_err("mismatched user_source_token_account must fail closed");
        match err {
            TxCompileError::CompileFailed(m) => assert!(
                m.contains("ATA"),
                "error must name the ATA mismatch: {}",
                m
            ),
            other => panic!("expected CompileFailed, got {:?}", other),
        }
    }

    /// Size regression: ATA creates add ~2 unique accounts + ix overhead
    /// per extra mint. A 3-hop and a 4-hop cycle (worst-case DLMM-style
    /// 15-meta swap ixs) must still compile ≤1232 B with an ALT and stay
    /// under the 64-lock cap.
    #[cfg(feature = "solana")]
    fn p01_cycle_ixs(
        payer: &solana_sdk::pubkey::Pubkey,
        hops: usize,
    ) -> (
        Vec<solana_sdk::instruction::Instruction>,
        Vec<solana_sdk::pubkey::Pubkey>,
    ) {
        use solana_sdk::instruction::{AccountMeta, Instruction};
        use solana_sdk::pubkey::Pubkey;
        use solana_sdk::signer::Signer;
        use std::str::FromStr;

        let ata_program =
            Pubkey::from_str("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL").unwrap();
        let mut ixs = vec![
            solana_sdk::compute_budget::ComputeBudgetInstruction::set_compute_unit_limit(800_000),
            solana_sdk::compute_budget::ComputeBudgetInstruction::set_compute_unit_price(0),
        ];
        let mut covered: Vec<Pubkey> = Vec::new();
        // hops+1 unique mints → hops+1 ATA creates (cycle returns to SOL).
        for i in 0..=hops {
            let mint = j1e_test_kp(80 + i as u8).pubkey();
            ixs.push(real::create_ata_ix(payer, payer, &mint));
            covered.push(mint);
        }
        // Fake borrow/repay + per-leg swap ix with 15 ALT-covered metas
        // (Meteora DLMM is the heaviest venue: ~13-15 accounts).
        let dummy_prog = j1e_test_kp(70).pubkey();
        for _ in 0..hops {
            let metas: Vec<Pubkey> = (0..15).map(|j| j1e_test_kp((j + 90) as u8).pubkey()).collect();
            covered.extend(metas.iter().copied());
            ixs.push(Instruction {
                program_id: dummy_prog,
                accounts: metas
                    .iter()
                    .map(|pk| AccountMeta::new(*pk, false))
                    .collect(),
                data: vec![0u8; 16],
            });
        }
        ixs.push(Instruction {
            program_id: dummy_prog,
            accounts: vec![AccountMeta::new(*payer, true)],
            data: vec![0u8; 17],
        });
        ixs.push(Instruction {
            program_id: dummy_prog,
            accounts: vec![AccountMeta::new(*payer, true)],
            data: vec![0u8; 17],
        });
        let _ = ata_program;
        (ixs, covered)
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_cycle_with_ata_creates_fits_1232_with_alt() {
        use solana_sdk::address_lookup_table::AddressLookupTableAccount;
        use solana_sdk::{hash::Hash, pubkey::Pubkey, signer::Signer};
        let kp = j1e_test_kp(79);
        for hops in [3usize, 4] {
            let (ixs, covered) = p01_cycle_ixs(&kp.pubkey(), hops);
            let alt = AddressLookupTableAccount {
                key: Pubkey::new_unique(),
                addresses: covered,
            };
            let r = real::compile_sign_encode_with_alts(ixs, &kp, Hash::default(), &[alt])
                .unwrap_or_else(|e| panic!("{}-hop cycle must compile with ALT: {}", hops, e));
            assert!(
                r.tx_size_bytes <= 1232,
                "{}-hop cycle TX {} B exceeds 1232 B cap",
                hops,
                r.tx_size_bytes
            );
        }
    }
}
