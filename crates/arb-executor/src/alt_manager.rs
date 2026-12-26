//! P3.3 — Address Lookup Tables manager.
//!
//! # Purpose
//!
//! Solana transactions are hard-capped at **1232 bytes**. A standard
//! arbitrage cycle of length L=5 already references ≈ 25 unique accounts
//! (5 pools × 3 accounts/pool + tip wallet + DEX router + Kamino +
//! compute-budget + wSOL ATA + payer + program ids). L=6..8 cycles fall
//! off the cliff.
//!
//! Address Lookup Tables (ALTs) let a `VersionedTransaction` reference up
//! to 256 accounts by a 1-byte index each instead of the full 32-byte
//! pubkey. This module owns:
//!
//! 1. **Decision logic** — `should_use_alt()` returns `true` as soon as
//!    the plain layout would exceed the TX size limit.
//! 2. **Idempotent creation** — `create_lookup_table_ix()` plus the
//!    `ensure_alt_or_create()` helper so we never recreate an ALT that
//!    already exists.
//! 3. **Population** — `extend_ix()` batches up to 30 new entries per
//!    transaction (Solana limit for `ExtendLookupTable`).
//! 4. **Size estimation** — `estimate_tx_size_with_alt()` returns a
//!    conservative upper bound the caller can use to decide whether to
//!    split a bundle into multiple TXs.
//!
//! # Invariants (non-negotiable)
//!
//! * No implicit network call. All RPC work is done by the caller (the
//!   main bot has direct access to its RPC provider / localnet validators).
//! * Stub mode: pure-logic decisions must compile on Windows without
//!   `solana-sdk` so the CI stays fast and the tests can run there.
//! * Deterministic. The only randomness comes from `recent_slot` which
//!   the caller passes in.
//!
//! # No-degradation guarantee
//!
//! * The module is **pure-additive**. Callers that don't hold an
//!   `AltManager` produce the exact same TX as before (legacy / v0 path).
//! * `should_use_alt()` is a plain arithmetic check — zero allocations.
//! * `EXTEND_BATCH_LIMIT` matches the Solana program's on-chain constant
//!   (30). Exceeding it would have made the caller revert on-chain.

use std::collections::HashMap;

// Solana constants we rely on regardless of the `solana` feature.
// These are documented in solana-program/src/address_lookup_table/.

/// Maximum transaction size in bytes — Solana hard cap.
pub const MAX_TX_SIZE: usize = 1232;

/// Canonical Solana `SysvarSlotHashes` address (`SysvarS1otHashes111111111111111111111111111`).
pub const SYSVAR_SLOT_HASHES_ID: &str = "SysvarS1otHashes111111111111111111111111111";

/// Decode a guaranteed non-skipped, recently recorded parent slot from raw `SysvarSlotHashes`
/// bytes (`[count: u64_le, entries: (slot: u64_le, hash: [u8; 32]) * count]`).
/// Picks index `min(4, avail - 1)` (~5 slots behind the tip) so the slot is strictly present
/// in `SlotHashes` across `finalized`, `confirmed`, and `processed` validator banks.
pub fn parse_recent_slot_from_slot_hashes_data(data: &[u8]) -> Option<u64> {
    if data.len() < 8 {
        return None;
    }
    let count = u64::from_le_bytes(data[0..8].try_into().ok()?) as usize;
    let avail = count.min((data.len() - 8) / 40);
    if avail == 0 {
        return None;
    }
    let pick_idx = 4usize.min(avail - 1);
    let off = 8 + pick_idx * 40;
    let slot = u64::from_le_bytes(data[off..off + 8].try_into().ok()?);
    (slot > 0).then_some(slot)
}

/// Conservative per-account overhead in a v0 message *without* ALT.
/// Each account meta = 32 B pubkey + 1 B read/write flag ≈ 33 B.
/// We round up to 34 to leave a safety margin for encoding jitter.
pub const ACCOUNT_META_BYTES_NO_ALT: usize = 34;

/// Per-account overhead when the account is referenced through an ALT.
/// The v0 message encodes a single byte (index in the table).
pub const ACCOUNT_META_BYTES_WITH_ALT: usize = 1;

/// Fixed TX overhead we budget for: signatures(1×64) + message header(3) +
/// recent blockhash(32) + compiled instruction headers (pessimistic 80).
pub const TX_FIXED_OVERHEAD: usize = 64 + 3 + 32 + 80;

/// Threshold above which ALT starts saving bytes. Below 32 unique
/// accounts the ALT round-trip + lookup header costs more than it saves.
/// Source: empirical — Solana community recommendation ≈ 30-35.
pub const ALT_USEFUL_THRESHOLD: usize = 32;

/// Max accounts per ALT (Solana program constant).
pub const ALT_MAX_ADDRESSES: usize = 256;

/// Solana `SlotHashes` deactivation cooldown: an ALT deactivated at slot `S`
/// cannot be closed (`CloseLookupTable`) until `current_slot >= S + 513`.
pub const ALT_DEACTIVATION_COOLDOWN_SLOTS: u64 = 513;

/// Max bounded entries retained in `AltManager::deactivating_tables`.
pub const MAX_DEACTIVATING_ALTS: usize = 32;

/// Max addresses you can add per `ExtendLookupTable` instruction.
pub const EXTEND_BATCH_LIMIT: usize = 30;
/// Safe per-TX extend batch size so `[set_compute_unit_price, extend_lookup_table]` fits under the
/// `1,232`-byte Solana packet MTU (`24` x 32 B + headers ~= `1,062` B <= `1,232` B).
pub const EXTEND_WIRE_SAFE_BATCH: usize = 24;

/// Agave `DEFAULT_TX_ACCOUNT_LOCKS` — a transaction whose total account
/// key list (static + ALT-loaded) exceeds 64 is rejected cluster-side
/// with `TooManyAccountLocks` before execution. A v0+ALT message fits
/// the 1232 B cap but still reverts past 64 keys — size is not the
/// only cap. (accounts-db/src/account_locks.rs)
///
/// Counts READ+WRITE locks on the *total* key list — not per-instruction.
/// `feature_set::increase_tx_account_lock_limit` (128) is declared but
/// inactive on mainnet; bump this constant if it ever activates.
pub const MAX_TX_ACCOUNT_LOCKS: usize = 64;

/// Headroom below the 64-key cluster cap. `estimate_unique_accounts`
/// uses per-instruction approximations (6/swap, 8/borrow, …) that miss
/// CLMM tick arrays, extra ATAs, token-2022 programs, sysvars and the
/// ALT table account itself — real transactions run a few keys over
/// the estimate. Gating at 64−8 keeps borderline cycles honest.
pub const ACCOUNT_LOCK_HEADROOM: usize = 8;

/// Exact V0 wire-format base overhead for a single-signer transaction with no ALTs
/// (and `< 128` items per short_vec):
/// `1 (sig_count) + 64 (sig) + 1 (0x80 v0 prefix) + 3 (header) + 1 (keys_len)`
/// `+ 32 (recent_blockhash) + 1 (ix_len) + 1 (lut_len) = 104 B`.
pub const V0_BASE_OVERHEAD_BYTES: usize = 104;

/// Exact per-ALT section header overhead in `VersionedMessage::V0`:
/// `32 (table_pubkey) + 1 (writable_len) + 1 (readonly_len) = 34 B` (`len < 128`).
pub const V0_ALT_TABLE_OVERHEAD_BYTES: usize = 34;

/// Compact-u16 byte length (`solana_short_vec`) for a collection/payload length `n`.
#[inline]
pub const fn short_u16_len(n: usize) -> usize {
    if n < 0x80 {
        1
    } else if n < 0x4000 {
        2
    } else {
        3
    }
}

/// First-principles exact serialized byte length of a `VersionedTransaction`
/// wrapping `VersionedMessage::V0`: matches `bincode::serialize(&tx)` to 0 bytes.
pub fn exact_v0_wire_size_formula(
    num_signers: usize,
    static_keys: usize,
    ix_account_lens: &[usize],
    ix_data_lens: &[usize],
    alt_table_counts: &[(usize, usize)],
) -> usize {
    let sig_bytes = short_u16_len(num_signers) + 64 * num_signers;
    let header_and_bh = 1 + 3 + 32; // 0x80 prefix + MessageHeader(3) + recent_blockhash(32)
    let static_bytes = short_u16_len(static_keys) + 32 * static_keys;
    let ix_bytes: usize = short_u16_len(ix_account_lens.len())
        + ix_account_lens
            .iter()
            .zip(ix_data_lens.iter())
            .map(|(&accts, &dlen)| {
                1 + short_u16_len(accts) + accts + short_u16_len(dlen) + dlen
            })
            .sum::<usize>();
    let active_alts = alt_table_counts.iter().filter(|&&(w, r)| w + r > 0).count();
    let lut_bytes: usize = short_u16_len(active_alts)
        + alt_table_counts
            .iter()
            .filter(|&&(w, r)| w + r > 0)
            .map(|&(w, r)| 32 + short_u16_len(w) + w + short_u16_len(r) + r)
            .sum::<usize>();
    sig_bytes + header_and_bh + static_bytes + ix_bytes + lut_bytes
}

/// Exact serialized byte length of a `VersionedTransaction` wrapping `msg`
/// (with `num_required_signatures` signatures), to 0 bytes vs `bincode::serialize`.
#[cfg(feature = "solana")]
pub fn exact_v0_message_size(msg: &solana_sdk::message::v0::Message) -> usize {
    let ix_account_lens: Vec<usize> = msg.instructions.iter().map(|ci| ci.accounts.len()).collect();
    let ix_data_lens: Vec<usize> = msg.instructions.iter().map(|ci| ci.data.len()).collect();
    let alt_counts: Vec<(usize, usize)> = msg
        .address_table_lookups
        .iter()
        .map(|l| (l.writable_indexes.len(), l.readonly_indexes.len()))
        .collect();
    exact_v0_wire_size_formula(
        usize::from(msg.header.num_required_signatures),
        msg.account_keys.len(),
        &ix_account_lens,
        &ix_data_lens,
        &alt_counts,
    )
}

/// Exact Agave account-lock count (`static + ALT-loaded`) for a compiled list
/// of instructions and payer. The ALT table pubkey itself does NOT count.
#[cfg(feature = "solana")]
pub fn exact_ixs_account_locks(
    payer: &solana_sdk::pubkey::Pubkey,
    ixs: &[solana_sdk::instruction::Instruction],
) -> usize {
    let mut keys = std::collections::HashSet::with_capacity(64);
    keys.insert(*payer);
    for ix in ixs {
        keys.insert(ix.program_id);
        for meta in &ix.accounts {
            keys.insert(meta.pubkey);
        }
    }
    keys.len()
}

/// True when `unique_accounts` (which already includes payer/tip/etc
/// via `estimate_unique_accounts`) leaves too little lock headroom to
/// compile safely under the cluster's 64-key cap.
pub fn exceeds_account_lock_limit(unique_accounts: usize) -> bool {
    unique_accounts + ACCOUNT_LOCK_HEADROOM > MAX_TX_ACCOUNT_LOCKS
}

/// Address Lookup Table program ID (mainnet & devnet identical).
pub const ADDRESS_LOOKUP_TABLE_PROGRAM_ID: &str =
    "AddressLookupTab1e1111111111111111111111111";

/// Solana SIMD-0437 rent-exempt rate (`5,080` lamports per byte) & ALT layout sizes.
pub const ALT_RENT_LAMPORTS_PER_BYTE: u64 = 5_080;
pub const ALT_HEADER_RENT_LAMPORTS: u64 = (128 + 56) * ALT_RENT_LAMPORTS_PER_BYTE; // 934_720
pub const ALT_ADDR_RENT_LAMPORTS: u64 = 32 * ALT_RENT_LAMPORTS_PER_BYTE; // 162_560
pub const ALT_META_SIZE: usize = 56;
/// Wire-accurate ALT create/extend TX fee (`5_000` base sig + `5_000` priority fee @ `25_000 uL/CU * 200_000 CU`).
pub const ALT_TX_FEE_LAMPORTS: u64 = 10_000;

/// Estimate total lamports spent (recoverable rent + wire-accurate TX fees using
/// [`EXTEND_WIRE_SAFE_BATCH`] = 24 keys/TX) to create and/or extend an ALT with
/// `num_new_addresses`.
pub fn estimate_alt_provisioning_cost_lamports(
    needs_new_table: bool,
    num_new_addresses: usize,
) -> u64 {
    let create_cost = if needs_new_table {
        ALT_HEADER_RENT_LAMPORTS.saturating_add(ALT_TX_FEE_LAMPORTS)
    } else {
        0
    };
    let ext_batches = if num_new_addresses == 0 {
        0
    } else {
        num_new_addresses.div_ceil(EXTEND_WIRE_SAFE_BATCH) as u64
    };
    let ext_cost = (num_new_addresses as u64)
        .saturating_mul(ALT_ADDR_RENT_LAMPORTS)
        .saturating_add(ext_batches.saturating_mul(ALT_TX_FEE_LAMPORTS));
    create_cost.saturating_add(ext_cost)
}

/// Estimate total SOL spent (recoverable rent + wire-accurate TX fees) to
/// create and/or extend an ALT with `num_new_addresses`.
pub fn estimate_alt_provisioning_cost_sol(needs_new_table: bool, num_new_addresses: usize) -> f64 {
    estimate_alt_provisioning_cost_lamports(needs_new_table, num_new_addresses) as f64
        / 1_000_000_000.0
}

/// Exact `O(1)` solver for the largest number of ALT keys `k <= max_keys.min(ALT_MAX_ADDRESSES)`
/// whose total provisioning cost fits within `cur_bal_lamports - reserve_lamports`.
pub fn max_affordable_alt_keys(
    cur_bal_lamports: u64,
    reserve_lamports: u64,
    needs_new_table: bool,
    max_keys: usize,
) -> usize {
    let cap = max_keys.min(ALT_MAX_ADDRESSES);
    if cap == 0 || cur_bal_lamports <= reserve_lamports {
        return 0;
    }
    let budget = cur_bal_lamports - reserve_lamports;
    let create_cost = if needs_new_table {
        ALT_HEADER_RENT_LAMPORTS.saturating_add(ALT_TX_FEE_LAMPORTS)
    } else {
        0
    };
    if budget < create_cost {
        return 0;
    }
    let mut k = (((budget - create_cost) / ALT_ADDR_RENT_LAMPORTS) as usize).min(cap);
    while k > 0 && estimate_alt_provisioning_cost_lamports(needs_new_table, k) > budget {
        k -= 1;
    }
    k
}

/// Zero-dependency parser for an on-chain Solana `AddressLookupTable` account
/// (`56`-byte LookupTableMeta header + `N * 32`-byte pubkeys). Fails closed on
/// uninitialized, deactivated (`deactivation_slot != u64::MAX`), authority-less,
/// or authority-mismatched tables.
pub fn parse_onchain_alt_account(
    table_pubkey: &str,
    data: &[u8],
    expected_authority: Option<&str>,
) -> Result<AltRecord, AltError> {
    if data.len() < ALT_META_SIZE || (data.len() - ALT_META_SIZE) % 32 != 0 {
        return Err(AltError::InvalidAccount(format!(
            "unexpected ALT data length {} bytes",
            data.len()
        )));
    }
    let state_disc = u32::from_le_bytes(data[0..4].try_into().expect("4 bytes"));
    if state_disc != 1 {
        return Err(AltError::InvalidAccount(format!(
            "ALT {} state discriminator {} != 1 (LookupTable)",
            table_pubkey, state_disc
        )));
    }
    let deactivation_slot = u64::from_le_bytes(data[4..12].try_into().expect("8 bytes"));
    if deactivation_slot != u64::MAX {
        return Err(AltError::InvalidAccount(format!(
            "ALT {} is deactivated at slot {}",
            table_pubkey, deactivation_slot
        )));
    }
    let last_extended_slot = u64::from_le_bytes(data[12..20].try_into().expect("8 bytes"));
    let last_extended_slot_start_index = usize::from(data[20]);
    if data[21] != 1 {
        return Err(AltError::InvalidAccount(format!(
            "ALT {} is immutable (authority=None)",
            table_pubkey
        )));
    }
    let authority = bs58::encode(&data[22..54]).into_string();
    if let Some(exp) = expected_authority {
        if authority != exp {
            return Err(AltError::InvalidAccount(format!(
                "ALT {} authority {} != expected {}",
                table_pubkey, authority, exp
            )));
        }
    }
    let addresses: Vec<String> = data[ALT_META_SIZE..]
        .chunks_exact(32)
        .map(|chunk| bs58::encode(chunk).into_string())
        .collect();
    Ok(AltRecord {
        table_pubkey: table_pubkey.to_string(),
        authority,
        len: addresses.len(),
        created_at_slot: last_extended_slot,
        last_extended_slot_start_index: last_extended_slot_start_index.min(addresses.len()),
        addresses,
    })
}

/// Read-only parser for any active on-chain `AddressLookupTable` (owned or
/// shared/frozen immutable `authority == None`), enabling multi-ALT V0 lookups
/// across both authority-owned tables and public protocol tables.
pub fn parse_onchain_alt_account_readonly(
    table_pubkey: &str,
    data: &[u8],
) -> Result<AltRecord, AltError> {
    if data.len() < ALT_META_SIZE || (data.len() - ALT_META_SIZE) % 32 != 0 {
        return Err(AltError::InvalidAccount(format!(
            "unexpected ALT data length {} bytes",
            data.len()
        )));
    }
    let state_disc = u32::from_le_bytes(data[0..4].try_into().expect("4 bytes"));
    if state_disc != 1 {
        return Err(AltError::InvalidAccount(format!(
            "ALT {} state discriminator {} != 1 (LookupTable)",
            table_pubkey, state_disc
        )));
    }
    let deactivation_slot = u64::from_le_bytes(data[4..12].try_into().expect("8 bytes"));
    if deactivation_slot != u64::MAX {
        return Err(AltError::InvalidAccount(format!(
            "ALT {} is deactivated at slot {}",
            table_pubkey, deactivation_slot
        )));
    }
    let last_extended_slot = u64::from_le_bytes(data[12..20].try_into().expect("8 bytes"));
    let last_extended_slot_start_index = usize::from(data[20]);
    let authority = if data[21] == 1 {
        bs58::encode(&data[22..54]).into_string()
    } else {
        String::new()
    };
    let addresses: Vec<String> = data[ALT_META_SIZE..]
        .chunks_exact(32)
        .map(|chunk| bs58::encode(chunk).into_string())
        .collect();
    Ok(AltRecord {
        table_pubkey: table_pubkey.to_string(),
        authority,
        len: addresses.len(),
        created_at_slot: last_extended_slot,
        last_extended_slot_start_index: last_extended_slot_start_index.min(addresses.len()),
        addresses,
    })
}

// ════════════════════════════════════════════════════════════
// Core decision logic — available in all modes (stub + real)
// ════════════════════════════════════════════════════════════

/// Return `true` when the bundle of `unique_accounts` unique pubkeys is
/// better off sent through an ALT. The answer is based on two criteria:
///
/// 1. The plain (no-ALT) estimated TX size would exceed [`MAX_TX_SIZE`].
/// 2. `unique_accounts >= ALT_USEFUL_THRESHOLD`.
///
/// Either condition flips the return value to `true`.
pub fn should_use_alt(unique_accounts: usize, instruction_data_bytes: usize) -> bool {
    if unique_accounts >= ALT_USEFUL_THRESHOLD {
        return true;
    }
    let plain_size = estimate_tx_size_no_alt(unique_accounts, instruction_data_bytes);
    plain_size > MAX_TX_SIZE
}

/// Conservative upper bound on the serialized TX size when **no** ALT is
/// used. Useful for callers that want to pre-flight whether a bundle
/// will fit without paying for a real `simulateTransaction`.
pub fn estimate_tx_size_no_alt(unique_accounts: usize, instruction_data_bytes: usize) -> usize {
    TX_FIXED_OVERHEAD
        + unique_accounts * ACCOUNT_META_BYTES_NO_ALT
        + instruction_data_bytes
}

/// Conservative upper bound on the serialized TX size when an ALT is
/// used. `accounts_in_alt` must be a subset of the TX's referenced
/// accounts (the rest stay inline).
pub fn estimate_tx_size_with_alt(
    unique_accounts: usize,
    accounts_in_alt: usize,
    instruction_data_bytes: usize,
) -> usize {
    let accounts_in_alt = accounts_in_alt.min(unique_accounts);
    let inline_accounts = unique_accounts - accounts_in_alt;
    // One lookup table section per ALT: 32 B table pubkey + 1 B writable_count
    // + 1 B readonly_count + per-account index (1 B each). We keep a single
    // ALT scenario here (matches the real-world bot configuration).
    let lookup_section = 32 + 1 + 1 + accounts_in_alt * ACCOUNT_META_BYTES_WITH_ALT;
    TX_FIXED_OVERHEAD
        + inline_accounts * ACCOUNT_META_BYTES_NO_ALT
        + lookup_section
        + instruction_data_bytes
}

// ════════════════════════════════════════════════════════════
// In-memory cache of known ALTs — pure logic, shared by modes
// ════════════════════════════════════════════════════════════

/// In-memory record of a provisioned ALT. Mirrors the subset of
/// `solana_address_lookup_table::state::AddressLookupTable` that the
/// bot actually queries at runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AltRecord {
    /// Base58 pubkey of the lookup table account.
    pub table_pubkey: String,
    /// Authority (signer who can extend/close the ALT).
    pub authority: String,
    /// Current number of accounts stored in the table.
    pub len: usize,
    /// Slot at which the ALT was created (or `last_extended_slot` when hydrated from chain).
    pub created_at_slot: u64,
    /// On-chain `LookupTableMeta.last_extended_slot_start_index` (`data[20]`): entries at
    /// `idx < last_extended_slot_start_index` were extended in an earlier slot and are already warm.
    pub last_extended_slot_start_index: usize,
    /// JX/M3 (2026-04-26) — cumulative list of base-58 addresses, in the
    /// **exact same order** as they were appended on-chain via
    /// `ExtendLookupTable`. The Solana V0 message resolver indexes into
    /// the on-chain ALT by position, so any
    /// `AddressLookupTableAccount` we hand to
    /// `compile_sign_encode_with_alts` must carry a Vec whose entries
    /// align byte-for-byte with the on-chain prefix (or the full table).
    /// This field maintains that invariant locally so the hot loop can
    /// rebuild the SDK type without an extra `getAccountInfo` round-trip.
    /// Empty for a freshly created ALT (no `Extend` issued yet).
    pub addresses: Vec<String>,
}

impl AltRecord {
    /// JX/M3: rebuild a `solana_sdk::address_lookup_table::AddressLookupTableAccount`
    /// from this cached record, parsing both the table pubkey and every
    /// address through `Pubkey::from_str`. Returns
    /// [`AltError::InvalidPubkey`] on the first malformed string — the
    /// caller must then fall back to the no-ALT path so the cycle still
    /// flows.
    ///
    /// Stub-mode (no `solana` feature) is intentionally absent: there is
    /// no `AddressLookupTableAccount` type to construct without the SDK,
    /// and the helper is only used by the real `compile_and_sign_real`
    /// path.
    #[cfg(feature = "solana")]
    pub fn to_lookup_account(
        &self,
    ) -> Result<solana_sdk::address_lookup_table::AddressLookupTableAccount, AltError> {
        use solana_sdk::pubkey::Pubkey;
        use std::str::FromStr;

        let key = Pubkey::from_str(&self.table_pubkey)
            .map_err(|_| AltError::InvalidPubkey(self.table_pubkey.clone()))?;
        let mut addresses = Vec::with_capacity(self.addresses.len());
        for s in &self.addresses {
            let pk = Pubkey::from_str(s).map_err(|_| AltError::InvalidPubkey(s.clone()))?;
            addresses.push(pk);
        }
        Ok(solana_sdk::address_lookup_table::AddressLookupTableAccount { key, addresses })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeactivatingAltRecord {
    pub table_pubkey: String,
    pub authority: String,
    pub deactivated_at_slot: u64,
}

/// Thread-safe manager that caches ALT metadata and dedupes creation.
///
/// The cache is keyed by **authority** (typically the bot's payer),
/// which matches the on-chain PDA derivation (`find_program_address`
/// uses `[authority, recent_slot]`). That way two boots of the bot
/// with the same keypair will reconnect to the same ALT instead of
/// spawning a fresh one each time.
#[derive(Debug, Clone, Default)]
pub struct AltManager {
    /// Maps authority pubkey → active writable ALT for that authority.
    tables: HashMap<String, AltRecord>,
    /// Cumulative active ALTs (prior full authority tables + active writable + shared read-only),
    /// deduplicated by `table_pubkey` so V0 message compilation can compress across ALL tables
    /// simultaneously without evicting already-paid 256-entry ALTs.
    all_tables: Vec<AltRecord>,
    /// Deactivating ALTs awaiting the Solana `>= 513`-slot cooldown before `CloseLookupTable`.
    deactivating_tables: Vec<DeactivatingAltRecord>,
}

impl AltManager {
    pub fn new() -> Self {
        Self::default()
    }

    fn upsert_all_table(&mut self, record: AltRecord) {
        if let Some(existing) = self
            .all_tables
            .iter_mut()
            .find(|r| r.table_pubkey == record.table_pubkey)
        {
            *existing = record;
        } else {
            self.all_tables.push(record);
        }
    }

    /// Register an authority-owned ALT. Retains all previously filled ALTs in
    /// `all_tables` for multi-ALT V0 message compression, while pointing `tables`
    /// (the active writable extension target) to the same table on extend updates
    /// or to whichever owned table has the most remaining room (`len <= prev.len`).
    pub fn insert(&mut self, record: AltRecord) {
        self.upsert_all_table(record.clone());
        let replace_active = match self.tables.get(&record.authority) {
            None => true,
            Some(prev) => {
                prev.table_pubkey == record.table_pubkey
                    || record.len <= prev.len
                    || prev.len >= ALT_MAX_ADDRESSES
            }
        };
        if replace_active {
            self.tables.insert(record.authority.clone(), record);
        }
    }

    /// Register a read-only (shared or already-full archival) ALT for V0 lookups
    /// without replacing the authority's active writable extension target.
    pub fn insert_readonly(&mut self, record: AltRecord) {
        self.upsert_all_table(record);
    }

    /// Lookup the active writable ALT by authority.
    pub fn get(&self, authority: &str) -> Option<&AltRecord> {
        self.tables.get(authority)
    }

    /// All cached ALTs available for multi-ALT V0 compilation.
    pub fn all_records(&self) -> &[AltRecord] {
        &self.all_tables
    }

    /// Evict `table_pubkey` from active/snapshot tables BEFORE submitting `DeactivateLookupTable`
    /// and track `deactivated_at_slot` for the Solana `>= 513`-slot `CloseLookupTable` cooldown.
    pub fn begin_rotation(
        &mut self,
        authority: &str,
        table_pubkey: &str,
        deactivated_at_slot: u64,
    ) -> Option<AltRecord> {
        let pos = self
            .all_tables
            .iter()
            .position(|r| r.table_pubkey == table_pubkey && r.authority == authority)?;
        let removed = self.all_tables.remove(pos);

        if self
            .tables
            .get(authority)
            .is_some_and(|cur| cur.table_pubkey == table_pubkey)
        {
            self.tables.remove(authority);
            if let Some(replacement) = self
                .all_tables
                .iter()
                .filter(|r| r.authority == authority)
                .min_by_key(|r| (r.len >= ALT_MAX_ADDRESSES, r.len))
                .cloned()
            {
                self.tables.insert(authority.to_string(), replacement);
            }
        }

        if let Some(existing) = self
            .deactivating_tables
            .iter_mut()
            .find(|d| d.table_pubkey == table_pubkey)
        {
            existing.deactivated_at_slot = existing.deactivated_at_slot.max(deactivated_at_slot);
        } else {
            if self.deactivating_tables.len() >= MAX_DEACTIVATING_ALTS {
                self.deactivating_tables.remove(0);
            }
            self.deactivating_tables.push(DeactivatingAltRecord {
                table_pubkey: removed.table_pubkey.clone(),
                authority: removed.authority.clone(),
                deactivated_at_slot,
            });
        }
        Some(removed)
    }

    /// Refresh `deactivated_at_slot` monotonically for a table already in `deactivating_tables`
    /// once `DeactivateLookupTable` lands on-chain at a higher slot than the pre-send snapshot.
    pub fn update_deactivated_slot(&mut self, table_pubkey: &str, deactivated_at_slot: u64) -> bool {
        if let Some(existing) = self
            .deactivating_tables
            .iter_mut()
            .find(|d| d.table_pubkey == table_pubkey)
        {
            existing.deactivated_at_slot = existing.deactivated_at_slot.max(deactivated_at_slot);
            true
        } else {
            false
        }
    }

    /// Determine whether an existing owned ALT should be rotated (`begin_rotation` +
    /// `DeactivateLookupTable`) before creating a new ALT.
    ///
    /// Never rotates when `owned_count == 0` or `cur_bal_lamports < required_lamports`:
    /// deactivation does not reclaim rent for `>= 513` slots, so rotating while underfunded
    /// would destroy an active ALT and then skip creating its replacement.
    pub fn should_rotate_alt_before_create(
        owned_count: usize,
        max_managed_alts: usize,
        cur_bal_lamports: u64,
        required_lamports: u64,
    ) -> bool {
        if owned_count == 0 || max_managed_alts == 0 || cur_bal_lamports < required_lamports {
            return false;
        }
        owned_count >= max_managed_alts
    }

    /// Roll back a local rotation transition if `DeactivateLookupTable` failed before landing on-chain.
    pub fn rollback_rotation(&mut self, record: AltRecord) {
        self.deactivating_tables
            .retain(|d| d.table_pubkey != record.table_pubkey);
        self.insert(record);
    }

    /// Pick the coldest authority-owned table for rotation (least overlap with `hot_keys`,
    /// preferring full tables and oldest `created_at_slot`).
    pub fn pick_rotation_candidate(
        &self,
        authority: &str,
        hot_keys: &std::collections::HashSet<String>,
    ) -> Option<AltRecord> {
        self.all_tables
            .iter()
            .filter(|r| r.authority == authority)
            .min_by_key(|r| {
                let hot_overlap = r.addresses.iter().filter(|a| hot_keys.contains(*a)).count();
                let has_room = r.len < ALT_MAX_ADDRESSES;
                (has_room, hot_overlap, r.created_at_slot)
            })
            .cloned()
    }

    /// Return all deactivating ALTs whose `>= 513`-slot Solana cooldown has elapsed at `current_slot`.
    pub fn ready_to_close_tables(&self, current_slot: u64) -> Vec<DeactivatingAltRecord> {
        self.deactivating_tables
            .iter()
            .filter(|d| {
                current_slot >= d.deactivated_at_slot.saturating_add(ALT_DEACTIVATION_COOLDOWN_SLOTS)
            })
            .cloned()
            .collect()
    }

    pub fn deactivating_records(&self) -> &[DeactivatingAltRecord] {
        &self.deactivating_tables
    }

    pub fn complete_close(&mut self, table_pubkey: &str) -> Option<DeactivatingAltRecord> {
        let pos = self
            .deactivating_tables
            .iter()
            .position(|d| d.table_pubkey == table_pubkey)?;
        Some(self.deactivating_tables.remove(pos))
    }

    pub fn save_deactivating_alts(
        path: &std::path::Path,
        entries: &[DeactivatingAltRecord],
    ) -> std::io::Result<()> {
        let pairs: Vec<(String, u64)> = entries
            .iter()
            .map(|d| (d.table_pubkey.clone(), d.deactivated_at_slot))
            .collect();
        Self::write_pending_alts(path, &pairs)
    }

    pub fn load_deactivating_alts(
        path: &std::path::Path,
        authority: &str,
    ) -> Vec<DeactivatingAltRecord> {
        Self::load_pending_alts(path)
            .into_iter()
            .take(MAX_DEACTIVATING_ALTS)
            .map(|(table_pubkey, deactivated_at_slot)| DeactivatingAltRecord {
                table_pubkey,
                authority: authority.to_string(),
                deactivated_at_slot,
            })
            .collect()
    }

    pub fn restore_deactivating_records(&mut self, recs: Vec<DeactivatingAltRecord>) {
        for rec in recs {
            if self
                .deactivating_tables
                .iter()
                .any(|d| d.table_pubkey == rec.table_pubkey)
            {
                continue;
            }
            if self.deactivating_tables.len() >= MAX_DEACTIVATING_ALTS {
                break;
            }
            self.deactivating_tables.push(rec);
        }
    }

    /// Total number of cached ALTs across `all_tables`.
    pub fn total_table_count(&self) -> usize {
        self.all_tables.len()
    }

    /// Union of all base58 addresses indexed across every cached ALT.
    pub fn all_cached_addresses(&self) -> std::collections::HashSet<String> {
        let mut out = std::collections::HashSet::new();
        for rec in &self.all_tables {
            for addr in &rec.addresses {
                out.insert(addr.clone());
            }
        }
        out
    }

    /// Rebuild `AddressLookupTableAccount` slice across ALL cached ALTs for multi-ALT V0 compile.
    #[cfg(feature = "solana")]
    pub fn all_lookup_accounts(
        &self,
    ) -> Vec<solana_sdk::address_lookup_table::AddressLookupTableAccount> {
        self.all_tables
            .iter()
            .filter_map(|r| r.to_lookup_account().ok())
            .collect()
    }

    /// Remove an ALT from the cache (e.g. on `CloseLookupTable` event
    /// observed via gRPC so the next TX falls back to legacy layout).
    pub fn evict(&mut self, authority: &str) -> Option<AltRecord> {
        self.all_tables.retain(|r| r.authority != authority);
        self.tables.remove(authority)
    }

    /// Number of cached active authority tables.
    pub fn len(&self) -> usize {
        self.tables.len()
    }

    /// `true` iff no ALT is cached yet.
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty() && self.all_tables.is_empty()
    }

    /// Return `true` when the ALT for `authority` has room for
    /// `additional_len` more addresses. Used by `ensure_alt_or_create`
    /// to decide between `extend` and `create_new`.
    pub fn has_room(&self, authority: &str, additional_len: usize) -> bool {
        match self.tables.get(authority) {
            Some(rec) => rec.len.saturating_add(additional_len) <= ALT_MAX_ADDRESSES,
            None => true, // no table yet — any new ALT starts empty
        }
    }

    /// Increment the cached length after a successful `ExtendLookupTable`.
    /// Returns the new length, or `None` if the authority is unknown.
    pub fn record_extend(&mut self, authority: &str, extended_by: usize) -> Option<usize> {
        let rec = self.tables.get_mut(authority)?;
        rec.len = rec.len.saturating_add(extended_by).min(ALT_MAX_ADDRESSES);
        let pk = rec.table_pubkey.clone();
        let new_len = rec.len;
        if let Some(all_rec) = self.all_tables.iter_mut().find(|r| r.table_pubkey == pk) {
            all_rec.len = new_len;
        }
        Some(new_len)
    }

    /// Atomically persist the active ALT table pubkey to a sidecar file (`*.tmp` + rename).
    pub fn save_table_pubkey(path: &std::path::Path, table_pubkey: &str) -> std::io::Result<()> {
        Self::save_table_pubkeys(path, &[table_pubkey.trim().to_string()])
    }

    /// Atomically persist multiple ALT table pubkeys (one per line, deduplicated).
    pub fn save_table_pubkeys(
        path: &std::path::Path,
        table_pubkeys: &[String],
    ) -> std::io::Result<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let mut seen = std::collections::HashSet::new();
        let mut body = String::new();
        for pk in table_pubkeys {
            let t = pk.trim();
            if !t.is_empty() && seen.insert(t.to_string()) {
                body.push_str(t);
                body.push('\n');
            }
        }
        let mut tmp_os = path.as_os_str().to_os_string();
        tmp_os.push(".tmp");
        let tmp = std::path::PathBuf::from(tmp_os);
        std::fs::write(&tmp, body)?;
        std::fs::rename(&tmp, path)
    }

    /// Load a previously persisted ALT table pubkey from disk (`None` if missing or empty).
    pub fn load_table_pubkey(path: &std::path::Path) -> Option<String> {
        Self::load_table_pubkeys(path).into_iter().last()
    }

    /// Atomically record a derived ALT pubkey + `recent_slot` as `pending` **before** `sendTransaction`
    /// so transient network errors never trigger orphan-ALT creation loops.
    pub fn save_pending_alt(
        path: &std::path::Path,
        table_pubkey: &str,
        recent_slot: u64,
    ) -> std::io::Result<()> {
        let mut entries = Self::load_pending_alts(path);
        let pk = table_pubkey.trim().to_string();
        if pk.is_empty() {
            return Ok(());
        }
        if let Some((_, slot_ref)) = entries.iter_mut().find(|(k, _)| k == &pk) {
            *slot_ref = (*slot_ref).min(recent_slot);
        } else {
            entries.push((pk, recent_slot));
        }
        Self::write_pending_alts(path, &entries)
    }

    /// Load pending `(table_pubkey, recent_slot)` entries written prior to `sendTransaction`.
    pub fn load_pending_alts(path: &std::path::Path) -> Vec<(String, u64)> {
        let Ok(s) = std::fs::read_to_string(path) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for line in s.lines() {
            let t = line.trim();
            if t.is_empty() {
                continue;
            }
            let mut it = t.split_whitespace();
            let Some(pk) = it.next() else { continue };
            let slot = it.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            if !out.iter().any(|(k, _)| k == pk) {
                out.push((pk.to_string(), slot));
            }
        }
        out
    }

    /// Remove a confirmed or expired pending ALT entry atomically.
    pub fn remove_pending_alt(path: &std::path::Path, table_pubkey: &str) -> std::io::Result<()> {
        if !path.exists() {
            return Ok(());
        }
        let target = table_pubkey.trim();
        let entries: Vec<(String, u64)> = Self::load_pending_alts(path)
            .into_iter()
            .filter(|(k, _)| k != target)
            .collect();
        Self::write_pending_alts(path, &entries)
    }

    fn write_pending_alts(
        path: &std::path::Path,
        entries: &[(String, u64)],
    ) -> std::io::Result<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let mut body = String::new();
        for (k, slot) in entries {
            body.push_str(k);
            body.push(' ');
            body.push_str(&slot.to_string());
            body.push('\n');
        }
        let mut tmp_os = path.as_os_str().to_os_string();
        tmp_os.push(".tmp");
        let tmp = std::path::PathBuf::from(tmp_os);
        std::fs::write(&tmp, body)?;
        std::fs::rename(&tmp, path)
    }

    /// Load all persisted ALT table pubkeys from disk (supports multi-line sidecars).
    pub fn load_table_pubkeys(path: &std::path::Path) -> Vec<String> {
        let Ok(s) = std::fs::read_to_string(path) else {
            return Vec::new();
        };
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for line in s.lines() {
            let t = line.trim();
            if !t.is_empty() && seen.insert(t.to_string()) {
                out.push(t.to_string());
            }
        }
        out
    }
}

// ════════════════════════════════════════════════════════════
// Stub mode — Windows & CI (no solana-sdk)
// ════════════════════════════════════════════════════════════

#[cfg(not(feature = "solana"))]
pub mod stub {
    #[allow(unused_imports)]
    use super::*;

    /// Return the opaque instruction bytes a real caller would need to
    /// invoke `create_lookup_table`. The actual Solana SDK build produces
    /// a full `Instruction` with accounts; here we only expose the
    /// deterministic parts so tests can assert on them.
    pub fn create_lookup_table_ix_data(recent_slot: u64, bump: u8) -> Vec<u8> {
        // Matches solana_program::address_lookup_table::instruction::
        // ProgramInstruction::CreateLookupTable { recent_slot, bump_seed }
        // which serializes as: [0u32_le, recent_slot:u64_le, bump:u8].
        let mut data = Vec::with_capacity(4 + 8 + 1);
        data.extend_from_slice(&0u32.to_le_bytes()); // discriminator = CreateLookupTable
        data.extend_from_slice(&recent_slot.to_le_bytes());
        data.push(bump);
        data
    }

    /// Opaque data for `ExtendLookupTable { new_addresses }`.
    pub fn extend_ix_data(num_new_addresses: usize) -> Vec<u8> {
        let mut data = Vec::with_capacity(4 + 8 + 32 * num_new_addresses);
        data.extend_from_slice(&2u32.to_le_bytes()); // discriminator = ExtendLookupTable
        data.extend_from_slice(&(num_new_addresses as u64).to_le_bytes());
        // Real addresses are appended by the caller in real mode; stub only
        // returns the prefix so tests can assert invariants.
        data
    }
}

// ════════════════════════════════════════════════════════════
// Real mode — Linux with solana-sdk
// ════════════════════════════════════════════════════════════

#[cfg(feature = "solana")]
pub mod real {
    use super::*;
    use solana_client::nonblocking::rpc_client::RpcClient as NonblockingRpcClient;
    use solana_sdk::{
        address_lookup_table::instruction as alt_ix,
        compute_budget::ComputeBudgetInstruction,
        instruction::Instruction,
        pubkey::Pubkey,
        signature::Keypair,
        signer::Signer,
        transaction::Transaction,
    };
    use std::str::FromStr;
    use std::time::Duration;
    use tracing::info;

    /// Build the instruction pair that **derives** a fresh ALT PDA and
    /// creates it on-chain. Returns `(create_ix, table_pubkey)`.
    ///
    /// The PDA derivation follows the Solana SDK (`derive_lookup_table_address`):
    /// `find_program_address(&[authority, recent_slot], &ALT_PROGRAM_ID)`.
    ///
    /// The caller is responsible for fetching `recent_slot` from their
    /// RPC before calling — this keeps the module network-free.
    pub fn create_lookup_table_ix(
        authority: &Pubkey,
        payer: &Pubkey,
        recent_slot: u64,
    ) -> (Instruction, Pubkey) {
        let (ix, table) = alt_ix::create_lookup_table(*authority, *payer, recent_slot);
        (ix, table)
    }

    /// Build `ExtendLookupTable` for up to [`EXTEND_BATCH_LIMIT`] addrs.
    /// Returns an error if `new_addresses.len()` exceeds the batch limit.
    pub fn extend_ix(
        table: &Pubkey,
        authority: &Pubkey,
        payer: &Pubkey,
        new_addresses: Vec<Pubkey>,
    ) -> Result<Instruction, AltError> {
        if new_addresses.len() > EXTEND_BATCH_LIMIT {
            return Err(AltError::BatchTooLarge {
                got: new_addresses.len(),
                max: EXTEND_BATCH_LIMIT,
            });
        }
        Ok(alt_ix::extend_lookup_table(
            *table,
            *authority,
            Some(*payer),
            new_addresses,
        ))
    }

    /// `#E5` Build `DeactivateLookupTable` instruction so a full retired ALT enters the
    /// cooldown slot window before [`close_lookup_table_ix`] reclaims its rent.
    pub fn deactivate_lookup_table_ix(table: &Pubkey, authority: &Pubkey) -> Instruction {
        alt_ix::deactivate_lookup_table(*table, *authority)
    }

    /// `#E5` Build `CloseLookupTable` instruction to permanently reclaim `~0.019 SOL` rent
    /// from a deactivated ALT into `recipient`.
    pub fn close_lookup_table_ix(
        table: &Pubkey,
        authority: &Pubkey,
        recipient: &Pubkey,
    ) -> Instruction {
        alt_ix::close_lookup_table(*table, *authority, *recipient)
    }

    /// Parse the base-58 program id into a real `Pubkey`, intended for
    /// code paths that need the ALT program pubkey in `AccountMeta` lists.
    pub fn alt_program_id() -> Result<Pubkey, AltError> {
        Pubkey::from_str(ADDRESS_LOOKUP_TABLE_PROGRAM_ID)
            .map_err(|_| AltError::InvalidPubkey(ADDRESS_LOOKUP_TABLE_PROGRAM_ID.into()))
    }

    // ═══════════════════════════════════════════════════════════
    // J1-E/M1 (2026-04-24) — async ALT provisioning
    // ═══════════════════════════════════════════════════════════

    /// Time we wait between `CreateLookupTable` and the first
    /// `ExtendLookupTable` that references the new ALT. Solana guarantees
    /// that a freshly created ALT becomes visible to validators in the
    /// slot **after** its creation (`~1 slot = DEFAULT_SLOT_DURATION_MS`), so we
    /// wait a shade more to account for the slot we're already in.
    pub const ALT_POST_CREATE_SETTLE_MS: u64 = 450;

    /// [SYN-F06] Minimum settle time after `ExtendLookupTable` confirms on-chain.
    /// Newly appended ALT addresses only activate at `last_extended_slot + 1`,
    /// so returning immediately in the same slot causes pre-execution
    /// `TransactionError::InvalidAddressLookupTableIndex`.
    pub const ALT_POST_EXTEND_SETTLE_MS: u64 = 450;

    async fn wait_post_extend_slot_settle(rpc: &NonblockingRpcClient) {
        arb_metrics::count_rpc(arb_metrics::RpcMethod::Other);
        let base_slot = rpc.get_slot().await.ok();
        tokio::time::sleep(Duration::from_millis(ALT_POST_EXTEND_SETTLE_MS)).await;
        if let Some(s0) = base_slot {
            for _ in 0..5 {
                arb_metrics::count_rpc(arb_metrics::RpcMethod::Other);
                match rpc.get_slot().await {
                    Ok(cur) if cur > s0 => break,
                    Ok(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                    Err(_) => break,
                }
            }
        }
    }

    /// J1-E/M1: idempotent ALT provisioning primitive.
    ///
    /// Returns an [`AltRecord`] that the caller can pass to
    /// [`crate::tx_compiler::real::compile_sign_encode_with_alts`] as the
    /// resolved `AddressLookupTableAccount` source. Semantics:
    ///
    /// 1. **Cache hit + has room** — if an ALT is already cached for this
    ///    `authority` and has room for `additional_addresses.len()` more
    ///    entries, we extend it (zero RPC when `additional_addresses` is
    ///    empty, batched [`ExtendLookupTable`] calls otherwise) and return
    ///    the updated record.
    /// 2. **Cache miss OR cached ALT full** — we derive a fresh PDA via
    ///    [`create_lookup_table_ix`], submit the create TX via
    ///    [`NonblockingRpcClient::send_and_confirm_transaction`], wait
    ///    [`ALT_POST_CREATE_SETTLE_MS`] for the new ALT to propagate, then
    ///    optionally extend with `additional_addresses`.
    ///
    /// ## Caller contract
    ///
    /// - The manager is passed by reference (not `&mut`): this function
    ///   is async-cancellation-safe by leaving the manager untouched on
    ///   cancellation. The caller is expected to `manager.insert(result)`
    ///   synchronously **after** the await resolves.
    /// - `additional_addresses` must exclude signers (including
    ///   `authority.pubkey()`); those stay inline in every TX.
    ///
    /// ## Errors
    ///
    /// - [`AltError::Rpc`] on any RPC failure (get_slot, get_latest_blockhash,
    ///   send_and_confirm_transaction).
    /// - [`AltError::InvalidPubkey`] if a cached record carries a malformed
    ///   `table_pubkey` (shouldn't happen in practice, but defensive).
    /// - [`AltError::BatchTooLarge`] bubbled from `extend_ix` — impossible
    ///   here because we chunk by `EXTEND_BATCH_LIMIT` ourselves.
    pub async fn ensure_alt_or_create(
        rpc: &NonblockingRpcClient,
        manager: &AltManager,
        authority: &Keypair,
        additional_addresses: &[Pubkey],
    ) -> Result<AltRecord, AltError> {
        let auth_str = authority.pubkey().to_string();

        // Cache hit with room → extend (or no-op) and return.
        let mut had_full_alt = false;
        if let Some(rec) = manager.get(&auth_str) {
            if rec.len.saturating_add(additional_addresses.len()) <= ALT_MAX_ADDRESSES {
                if additional_addresses.is_empty() {
                    return Ok(rec.clone());
                }
                let extended =
                    extend_alt_on_chain(rpc, authority, rec, additional_addresses).await?;
                wait_post_extend_slot_settle(rpc).await;
                return Ok(extended);
            }
            // [JX/M5 PROD 2026-04-27] AM2 fix: cached ALT is full. Mark for
            // eviction so concurrent readers don't see a stale full ALT
            // while we provision a fresh one. The caller is still
            // responsible for inserting the new record (atomic reads stay
            // consistent because `manager` is `&` not `&mut`; eviction
            // signal is propagated via the returned record + log).
            had_full_alt = true;
            tracing::warn!(
                "[ALT] cached ALT {} for authority {} is full ({} entries). \
                 Provisioning fresh ALT — caller must `manager.insert(new_record)` \
                 to evict the stale entry.",
                rec.table_pubkey,
                auth_str,
                rec.len,
            );
        }
        let _ = had_full_alt; // hint: caller responsible for eviction

        // Cache miss (or full) → create fresh ALT.
        let fresh = create_new_alt(rpc, authority).await?;

        // Wait one slot for the new ALT account to be visible on-chain.
        // Without this delay the subsequent extend TX would hit
        // `InvalidAccountData` because the ALT ownership check runs
        // against the pre-commit state.
        tokio::time::sleep(Duration::from_millis(ALT_POST_CREATE_SETTLE_MS)).await;

        if additional_addresses.is_empty() {
            return Ok(fresh);
        }

        let extended = extend_alt_on_chain(rpc, authority, &fresh, additional_addresses).await?;
        wait_post_extend_slot_settle(rpc).await;
        Ok(extended)
    }

    /// Submit a `CreateLookupTable` transaction. Returns a `len=0` record.
    pub async fn create_new_alt(
        rpc: &NonblockingRpcClient,
        authority: &Keypair,
    ) -> Result<AltRecord, AltError> {
        create_new_alt_with_pending_path(rpc, authority, None).await
    }

    /// Submit a `CreateLookupTable` transaction without `isBlockhashValid`, persisting the
    /// deterministic derived ALT address in `pending_path` **before** `sendTransaction`.
    pub async fn create_new_alt_with_pending_path(
        rpc: &NonblockingRpcClient,
        authority: &Keypair,
        pending_path: Option<&std::path::Path>,
    ) -> Result<AltRecord, AltError> {
        arb_metrics::count_rpc(arb_metrics::RpcMethod::Other);
        let slot_hashes_pk = Pubkey::from_str(SYSVAR_SLOT_HASHES_ID)
            .map_err(|_| AltError::InvalidPubkey(SYSVAR_SLOT_HASHES_ID.into()))?;
        let recent_slot = match rpc.get_account(&slot_hashes_pk).await {
            Ok(acct) => match parse_recent_slot_from_slot_hashes_data(&acct.data) {
                Some(s) => s,
                None => rpc
                    .get_slot_with_commitment(
                        solana_sdk::commitment_config::CommitmentConfig::finalized(),
                    )
                    .await
                    .map_err(|e| AltError::Rpc(format!("get_slot(finalized): {}", e)))?,
            },
            Err(_) => match rpc
                .get_slot_with_commitment(
                    solana_sdk::commitment_config::CommitmentConfig::finalized(),
                )
                .await
            {
                Ok(s) => s,
                Err(_) => rpc
                    .get_slot()
                    .await
                    .map(|s| s.saturating_sub(5))
                    .map_err(|e| AltError::Rpc(format!("get_slot: {}", e)))?,
            },
        };

        let (create_ix, table_pk) =
            create_lookup_table_ix(&authority.pubkey(), &authority.pubkey(), recent_slot);
        let prio_ix = ComputeBudgetInstruction::set_compute_unit_price(25_000);

        let confirmed = solana_sdk::commitment_config::CommitmentConfig::confirmed();
        arb_metrics::count_rpc(arb_metrics::RpcMethod::GetLatestBlockhash);
        let (blockhash, last_valid_bh) = rpc
            .get_latest_blockhash_with_commitment(confirmed)
            .await
            .map_err(|e| AltError::Rpc(format!("get_latest_blockhash (create): {}", e)))?;

        if let Some(p) = pending_path {
            if let Err(e) = AltManager::save_pending_alt(p, &table_pk.to_string(), recent_slot) {
                tracing::warn!("[ALT] Failed persisting pending ALT {}: {}", table_pk, e);
            }
        }

        let tx = Transaction::new_signed_with_payer(
            &[prio_ix, create_ix],
            Some(&authority.pubkey()),
            &[authority],
            blockhash,
        );

        let sig = crate::confirmation::real::send_and_confirm_via_statuses(
            rpc,
            &tx,
            last_valid_bh,
            std::time::Duration::from_secs(45),
        )
        .await
        .map_err(|e| AltError::Rpc(format!("send_and_confirm_via_statuses (create): {}", e)))?;

        info!(
            "[ALT] Created new ALT: table={} recent_slot={} sig={}",
            table_pk, recent_slot, sig
        );

        Ok(AltRecord {
            table_pubkey: table_pk.to_string(),
            authority: authority.pubkey().to_string(),
            len: 0,
            created_at_slot: recent_slot,
            last_extended_slot_start_index: 0,
            // JX/M3: fresh ALT — no addresses appended yet.
            addresses: Vec::new(),
        })
    }

    /// Submit one or more `ExtendLookupTable` transactions, batched by
    /// [`EXTEND_BATCH_LIMIT`]. Returns an updated record with the new `len`
    /// **and** the cumulative `addresses` list updated so the caller can
    /// rebuild a valid `AddressLookupTableAccount` for V0 message
    /// compilation (JX/M3).
    pub async fn extend_alt_on_chain(
        rpc: &NonblockingRpcClient,
        authority: &Keypair,
        record: &AltRecord,
        new_addresses: &[Pubkey],
    ) -> Result<AltRecord, AltError> {
        if new_addresses.is_empty() {
            return Ok(record.clone());
        }

        let table_pk = Pubkey::from_str(&record.table_pubkey)
            .map_err(|_| AltError::InvalidPubkey(record.table_pubkey.clone()))?;

        let mut running_len = record.len;
        // JX/M3: clone the existing prefix and append each batch as it
        // commits on-chain — order MUST match the on-chain ALT or the V0
        // resolver will index into the wrong slot.
        let mut running_addresses = record.addresses.clone();

        // [JX/M5 PROD 2026-04-27] AM6 fix: fetch the latest blockhash ONCE
        // before the batch loop instead of per-batch. A blockhash is valid
        // for ~150 slots (60 s) — large enough to commit several Extend
        // batches sequentially. We re-fetch only on `BlockhashNotFound`
        // failure (handled by send_and_confirm internally), saving N-1
        // RPC roundtrips when more than one batch is needed.
        let confirmed = solana_sdk::commitment_config::CommitmentConfig::confirmed();
        arb_metrics::count_rpc(arb_metrics::RpcMethod::GetLatestBlockhash);
        let (mut blockhash, mut last_valid_bh) = rpc
            .get_latest_blockhash_with_commitment(confirmed)
            .await
            .map_err(|e| AltError::Rpc(format!("get_latest_blockhash (extend): {}", e)))?;

        for (batch_idx, batch) in new_addresses.chunks(EXTEND_WIRE_SAFE_BATCH).enumerate() {
            let ix = extend_ix(
                &table_pk,
                &authority.pubkey(),
                &authority.pubkey(),
                batch.to_vec(),
            )?;

            // Refresh blockhash if we've been looping for >100 batches (~> 60s
            // accumulated wallclock). Practically unreachable since N≤9 with
            // EXTEND_BATCH_LIMIT=30 covers ALT_MAX_ADDRESSES=256.
            if batch_idx > 0 && batch_idx % 100 == 0 {
                arb_metrics::count_rpc(arb_metrics::RpcMethod::GetLatestBlockhash);
                let (bh_new, lvbh_new) = rpc
                    .get_latest_blockhash_with_commitment(confirmed)
                    .await
                    .map_err(|e| AltError::Rpc(format!("get_latest_blockhash (refresh): {}", e)))?;
                blockhash = bh_new;
                last_valid_bh = lvbh_new;
            }

            let prio_ix = ComputeBudgetInstruction::set_compute_unit_price(25_000);
            let tx = Transaction::new_signed_with_payer(
                &[prio_ix, ix],
                Some(&authority.pubkey()),
                &[authority],
                blockhash,
            );

            let sig = crate::confirmation::real::send_and_confirm_via_statuses(
                rpc,
                &tx,
                last_valid_bh,
                std::time::Duration::from_secs(45),
            )
            .await
            .map_err(|e| {
                AltError::Rpc(format!("send_and_confirm_via_statuses (extend): {}", e))
            })?;

            running_len = running_len.saturating_add(batch.len()).min(ALT_MAX_ADDRESSES);
            // JX/M3: append committed batch to the cumulative address
            // list. Stop appending once we hit ALT_MAX_ADDRESSES so the
            // local Vec mirrors what the chain actually persists.
            for pk in batch.iter() {
                if running_addresses.len() >= ALT_MAX_ADDRESSES {
                    break;
                }
                running_addresses.push(pk.to_string());
            }
            info!(
                "[ALT] Extended {} with {} addrs, new_len={}, sig={}",
                table_pk,
                batch.len(),
                running_len,
                sig
            );
        }

        Ok(AltRecord {
            table_pubkey: record.table_pubkey.clone(),
            authority: record.authority.clone(),
            len: running_len,
            created_at_slot: record.created_at_slot,
            last_extended_slot_start_index: record.len.min(running_len),
            addresses: running_addresses,
        })
    }

    /// Fetch and verify an existing on-chain `AddressLookupTable` account for
    /// `expected_authority` so restarts reuse already-paid ALT rent.
    pub async fn hydrate_alt_from_chain(
        rpc: &NonblockingRpcClient,
        table_pubkey: &str,
        expected_authority: &Pubkey,
    ) -> Result<AltRecord, AltError> {
        let table_pk = Pubkey::from_str(table_pubkey)
            .map_err(|_| AltError::InvalidPubkey(table_pubkey.to_string()))?;
        arb_metrics::count_rpc(arb_metrics::RpcMethod::Other);
        let acct = rpc
            .get_account(&table_pk)
            .await
            .map_err(|e| AltError::Rpc(format!("getAccountInfo ALT {}: {}", table_pubkey, e)))?;
        if acct.owner.to_string() != ADDRESS_LOOKUP_TABLE_PROGRAM_ID {
            return Err(AltError::InvalidAccount(format!(
                "ALT {} owner {} != {}",
                table_pubkey, acct.owner, ADDRESS_LOOKUP_TABLE_PROGRAM_ID
            )));
        }
        parse_onchain_alt_account(
            table_pubkey,
            &acct.data,
            Some(&expected_authority.to_string()),
        )
    }

    /// Fetch and verify any active on-chain `AddressLookupTable` (owned or shared read-only).
    pub async fn hydrate_any_alt_from_chain(
        rpc: &NonblockingRpcClient,
        table_pubkey: &str,
    ) -> Result<AltRecord, AltError> {
        let table_pk = Pubkey::from_str(table_pubkey)
            .map_err(|_| AltError::InvalidPubkey(table_pubkey.to_string()))?;
        arb_metrics::count_rpc(arb_metrics::RpcMethod::Other);
        let acct = rpc
            .get_account(&table_pk)
            .await
            .map_err(|e| AltError::Rpc(format!("getAccountInfo ALT {}: {}", table_pubkey, e)))?;
        if acct.owner.to_string() != ADDRESS_LOOKUP_TABLE_PROGRAM_ID {
            return Err(AltError::InvalidAccount(format!(
                "ALT {} owner {} != {}",
                table_pubkey, acct.owner, ADDRESS_LOOKUP_TABLE_PROGRAM_ID
            )));
        }
        parse_onchain_alt_account_readonly(table_pubkey, &acct.data)
    }

    /// Submit `DeactivateLookupTable` on-chain and return the current slot at confirmation.
    pub async fn deactivate_alt_on_chain(
        rpc: &NonblockingRpcClient,
        authority: &Keypair,
        table_pubkey: &str,
    ) -> Result<u64, AltError> {
        let table_pk = Pubkey::from_str(table_pubkey)
            .map_err(|_| AltError::InvalidPubkey(table_pubkey.to_string()))?;
        let ix = deactivate_lookup_table_ix(&table_pk, &authority.pubkey());
        let prio_ix = ComputeBudgetInstruction::set_compute_unit_price(25_000);
        let confirmed = solana_sdk::commitment_config::CommitmentConfig::confirmed();
        arb_metrics::count_rpc(arb_metrics::RpcMethod::GetLatestBlockhash);
        let (blockhash, last_valid_bh) = rpc
            .get_latest_blockhash_with_commitment(confirmed)
            .await
            .map_err(|e| AltError::Rpc(format!("get_latest_blockhash (deactivate): {}", e)))?;
        let tx = Transaction::new_signed_with_payer(
            &[prio_ix, ix],
            Some(&authority.pubkey()),
            &[authority],
            blockhash,
        );
        let sig = crate::confirmation::real::send_and_confirm_via_statuses(
            rpc,
            &tx,
            last_valid_bh,
            std::time::Duration::from_secs(45),
        )
        .await
        .map_err(|e| AltError::Rpc(format!("send_and_confirm_via_statuses (deactivate): {}", e)))?;
        let slot = rpc.get_slot().await.unwrap_or(0);
        info!(
            "[ALT] Deactivated ALT {} at slot={} sig={} (cooldown {} slots before close)",
            table_pk, slot, sig, ALT_DEACTIVATION_COOLDOWN_SLOTS
        );
        Ok(slot)
    }

    /// Submit `CloseLookupTable` on-chain after the `>= 513`-slot cooldown to reclaim rent.
    pub async fn close_alt_on_chain(
        rpc: &NonblockingRpcClient,
        authority: &Keypair,
        recipient: &Pubkey,
        table_pubkey: &str,
    ) -> Result<(), AltError> {
        let table_pk = Pubkey::from_str(table_pubkey)
            .map_err(|_| AltError::InvalidPubkey(table_pubkey.to_string()))?;
        let ix = close_lookup_table_ix(&table_pk, &authority.pubkey(), recipient);
        let prio_ix = ComputeBudgetInstruction::set_compute_unit_price(25_000);
        let confirmed = solana_sdk::commitment_config::CommitmentConfig::confirmed();
        arb_metrics::count_rpc(arb_metrics::RpcMethod::GetLatestBlockhash);
        let (blockhash, last_valid_bh) = rpc
            .get_latest_blockhash_with_commitment(confirmed)
            .await
            .map_err(|e| AltError::Rpc(format!("get_latest_blockhash (close): {}", e)))?;
        let tx = Transaction::new_signed_with_payer(
            &[prio_ix, ix],
            Some(&authority.pubkey()),
            &[authority],
            blockhash,
        );
        let sig = crate::confirmation::real::send_and_confirm_via_statuses(
            rpc,
            &tx,
            last_valid_bh,
            std::time::Duration::from_secs(45),
        )
        .await
        .map_err(|e| AltError::Rpc(format!("send_and_confirm_via_statuses (close): {}", e)))?;
        info!("[ALT] Closed ALT {} and reclaimed rent sig={}", table_pk, sig);
        Ok(())
    }
}

use thiserror::Error;

#[derive(Error, Debug, PartialEq, Eq)]
pub enum AltError {
    #[error("invalid pubkey: {0}")]
    InvalidPubkey(String),
    #[error("extend batch too large: got {got}, max {max}")]
    BatchTooLarge { got: usize, max: usize },
    #[error("ALT full: {current} addresses already, cannot add {additional}")]
    AltFull { current: usize, additional: usize },
    /// J1-E/M1 (2026-04-24): RPC roundtrip failed (get_slot, get_latest_blockhash,
    /// send_transaction, etc.). Surfaces the underlying solana-client message.
    #[error("RPC error during ALT provisioning: {0}")]
    Rpc(String),
    /// J1-E/M1 (2026-04-24): transaction signing or serialisation failed.
    /// Typically indicates a malformed `Keypair` or a bincode serialise error.
    #[error("signing error during ALT provisioning: {0}")]
    Signing(String),
    #[error("invalid on-chain ALT account: {0}")]
    InvalidAccount(String),
}

// ════════════════════════════════════════════════════════════
// Tests — run on all platforms (stub API only)
// ════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(auth: &str, len: usize) -> AltRecord {
        AltRecord {
            table_pubkey: format!("TABLE_{}", auth),
            authority: auth.into(),
            len,
            created_at_slot: 100,
            last_extended_slot_start_index: 0,
            addresses: Vec::new(),
        }
    }

    // ─── decision logic ─────────────────────────────────────────────

    #[test]
    fn test_should_use_alt_when_accounts_gt_32() {
        // Primary trigger: too many accounts.
        assert!(should_use_alt(32, 200));
        assert!(should_use_alt(64, 200));
        // Below threshold and small TX: no ALT needed.
        assert!(!should_use_alt(10, 200));
    }

    #[test]
    fn test_should_use_alt_when_plain_size_overflows() {
        // Secondary trigger: low account count but huge ix data.
        assert!(should_use_alt(15, 1200));
        // Borderline: just under the cap stays in no-ALT mode.
        assert!(!should_use_alt(5, 100));
    }

    #[test]
    fn test_estimate_tx_size_with_alt_saves_bytes() {
        // 40 accounts, all in ALT → must be strictly smaller than plain.
        let plain = estimate_tx_size_no_alt(40, 200);
        let with = estimate_tx_size_with_alt(40, 40, 200);
        assert!(
            with < plain,
            "ALT must save bytes: plain={}, with_alt={}",
            plain,
            with
        );
    }

    #[test]
    fn test_estimate_tx_size_matches_on_empty_alt() {
        // 0 accounts in ALT → same as plain plus the small section header.
        let plain = estimate_tx_size_no_alt(20, 100);
        let with = estimate_tx_size_with_alt(20, 0, 100);
        assert_eq!(with, plain + 34); // + 32 table pubkey + 1 + 1 header
    }

    #[test]
    fn test_estimate_tx_size_clamps_alt_accounts_to_unique() {
        // Passing more than `unique_accounts` into ALT must not break.
        let a = estimate_tx_size_with_alt(10, 10, 50);
        let b = estimate_tx_size_with_alt(10, 50, 50);
        assert_eq!(a, b);
    }

    // ─── AltManager cache ───────────────────────────────────────────

    #[test]
    fn test_alt_creation_idempotent() {
        // Inserting twice for the same authority keeps a single record.
        let mut mgr = AltManager::new();
        mgr.insert(rec("AUTHORITY_A", 0));
        mgr.insert(rec("AUTHORITY_A", 10));
        assert_eq!(mgr.len(), 1);
        assert_eq!(mgr.get("AUTHORITY_A").unwrap().len, 10);
    }

    #[test]
    fn test_alt_manager_insert_get_evict() {
        let mut mgr = AltManager::new();
        assert!(mgr.is_empty());
        mgr.insert(rec("A", 5));
        mgr.insert(rec("B", 10));
        assert_eq!(mgr.len(), 2);
        assert_eq!(mgr.get("A").unwrap().len, 5);
        let evicted = mgr.evict("A");
        assert!(evicted.is_some());
        assert_eq!(mgr.len(), 1);
        assert!(mgr.get("A").is_none());
    }

    #[test]
    fn test_alt_manager_has_room() {
        let mut mgr = AltManager::new();
        mgr.insert(rec("A", 250));
        assert!(mgr.has_room("A", 6));
        assert!(!mgr.has_room("A", 7));
        // Unknown authority: always has room (fresh ALT starts empty).
        assert!(mgr.has_room("UNKNOWN", ALT_MAX_ADDRESSES));
    }

    #[test]
    fn test_alt_manager_record_extend_clamps_to_max() {
        let mut mgr = AltManager::new();
        mgr.insert(rec("A", 250));
        let new_len = mgr.record_extend("A", 1_000_000).unwrap();
        assert_eq!(new_len, ALT_MAX_ADDRESSES);
    }

    #[test]
    fn test_alt_manager_record_extend_unknown_returns_none() {
        let mut mgr = AltManager::new();
        assert!(mgr.record_extend("GHOST", 5).is_none());
    }

    // ─── Stub instruction data encoding ─────────────────────────────

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_create_ix_data_format() {
        let data = stub::create_lookup_table_ix_data(42_000_000, 255);
        // 4 (discr) + 8 (slot) + 1 (bump) = 13 bytes
        assert_eq!(data.len(), 13);
        assert_eq!(&data[0..4], &0u32.to_le_bytes());
        assert_eq!(
            u64::from_le_bytes(data[4..12].try_into().unwrap()),
            42_000_000
        );
        assert_eq!(data[12], 255);
    }

    #[cfg(not(feature = "solana"))]
    #[test]
    fn test_stub_extend_ix_data_discriminator() {
        let data = stub::extend_ix_data(5);
        assert_eq!(&data[0..4], &2u32.to_le_bytes());
        assert_eq!(
            u64::from_le_bytes(data[4..12].try_into().unwrap()),
            5
        );
    }

    // ─── Constants sanity ───────────────────────────────────────────

    #[test]
    fn test_alt_program_id_is_canonical() {
        // Must match the public Solana docs for the ALT program.
        assert_eq!(
            ADDRESS_LOOKUP_TABLE_PROGRAM_ID,
            "AddressLookupTab1e1111111111111111111111111"
        );
    }

    #[test]
    fn test_constants_reflect_solana_limits() {
        assert_eq!(ALT_MAX_ADDRESSES, 256);
        assert_eq!(EXTEND_BATCH_LIMIT, 30);
        assert_eq!(EXTEND_WIRE_SAFE_BATCH, 24);
        assert_eq!(MAX_TX_SIZE, 1232);
        assert_eq!(MAX_TX_ACCOUNT_LOCKS, 64);
    }

    #[cfg(feature = "solana")]
    #[test]
    fn test_extend_wire_safe_batch_fits_within_mtu() {
        use solana_sdk::compute_budget::ComputeBudgetInstruction;
        use solana_sdk::hash::Hash;
        use solana_sdk::signature::{keypair_from_seed, Signer};
        use solana_sdk::transaction::Transaction;

        let auth = keypair_from_seed(&[0x42u8; 32]).unwrap();
        let table_pk = solana_sdk::pubkey::Pubkey::new_unique();
        let addrs: Vec<solana_sdk::pubkey::Pubkey> = (0..EXTEND_WIRE_SAFE_BATCH)
            .map(|_| solana_sdk::pubkey::Pubkey::new_unique())
            .collect();
        let ix = real::extend_ix(&table_pk, &auth.pubkey(), &auth.pubkey(), addrs).unwrap();
        let prio_ix = ComputeBudgetInstruction::set_compute_unit_price(25_000);
        let tx = Transaction::new_signed_with_payer(
            &[prio_ix, ix],
            Some(&auth.pubkey()),
            &[&auth],
            Hash::new_unique(),
        );
        let raw = bincode::serialize(&tx).unwrap();
        assert!(
            raw.len() <= MAX_TX_SIZE,
            "extend TX with {} addrs exceeded MTU: {} > {}",
            EXTEND_WIRE_SAFE_BATCH,
            raw.len(),
            MAX_TX_SIZE
        );
    }

    // ─── Account-lock gate (agave DEFAULT_TX_ACCOUNT_LOCKS) ────────
    // A v0+ALT tx fits the 1232 B cap but still reverts with
    // `TooManyAccountLocks` when its total key list (static + loaded)
    // exceeds 64 — verified in accounts-db/src/account_locks.rs.

    #[test]
    fn test_account_lock_limit_gate() {
        // 56 unique + 8 headroom = 64 exactly → still passable.
        assert!(!exceeds_account_lock_limit(56));
        // 57+8 > 64 → dead on arrival, gate before even sizing.
        assert!(exceeds_account_lock_limit(57));
        // Live-observed unexecutable cycles.
        assert!(exceeds_account_lock_limit(74));
        assert!(exceeds_account_lock_limit(98));
        // Small cycles are unaffected.
        assert!(!exceeds_account_lock_limit(26));
        assert!(!exceeds_account_lock_limit(38));
    }

    // ─── J1-E/M1: ensure_alt_or_create async ─────────────────────

    /// Pure-logic test: the new `AltError::Rpc` and `AltError::Signing`
    /// variants must round-trip through `Display` and preserve the
    /// caller-supplied message. Guards against accidental attribute drift
    /// on the `thiserror` macro.
    #[test]
    fn test_alt_error_rpc_and_signing_variants_display() {
        let rpc = AltError::Rpc("connection refused".into());
        assert!(
            rpc.to_string().contains("RPC error") && rpc.to_string().contains("connection refused"),
            "Rpc variant must surface the inner message: got {:?}",
            rpc
        );
        let sign = AltError::Signing("bad keypair".into());
        assert!(
            sign.to_string().contains("signing") && sign.to_string().contains("bad keypair"),
            "Signing variant must surface the inner message: got {:?}",
            sign
        );
    }

    /// J1-E/M1 cache-hit fast path: when the manager already holds an ALT
    /// for the authority AND no new addresses need to be added, the
    /// function must return synchronously without any RPC call.
    ///
    /// This is testable without a live validator because the RPC handle is
    /// only touched when either a create or an extend is needed. We use a
    /// never-resolvable IPv4 (`127.0.0.1:1`) as a canary: if the code
    /// regressed and started touching the network here, the test would
    /// hang rather than fail silently.
    #[cfg(feature = "solana")]
    #[tokio::test]
    async fn test_ensure_alt_or_create_cache_hit_no_extend_is_rpc_free() {
        use solana_client::nonblocking::rpc_client::RpcClient as NonblockingRpcClient;
        use solana_sdk::signer::{keypair::keypair_from_seed, Signer};
        use std::time::Duration;

        let rpc = NonblockingRpcClient::new("http://127.0.0.1:1".to_string());
        let authority = keypair_from_seed(&[21u8; 32]).expect("valid seed");

        let cached = AltRecord {
            table_pubkey: "TABLE_CACHED".to_string(),
            authority: authority.pubkey().to_string(),
            len: 10,
            created_at_slot: 1_000,
            last_extended_slot_start_index: 0,
            addresses: Vec::new(),
        };
        let mut manager = AltManager::new();
        manager.insert(cached.clone());

        // Tight budget: if the code hits the bogus RPC, this times out.
        let result = tokio::time::timeout(
            Duration::from_millis(500),
            real::ensure_alt_or_create(&rpc, &manager, &authority, &[]),
        )
        .await
        .expect("cache-hit path must not touch RPC (timed out)")
        .expect("cache-hit path must not error");

        assert_eq!(result.table_pubkey, cached.table_pubkey);
        assert_eq!(result.len, cached.len);
        assert_eq!(result.created_at_slot, cached.created_at_slot);
    }

    // ─── JX/M3 (2026-04-26): AltRecord.addresses tracking ───────────

    /// `to_lookup_account` must surface a clean
    /// [`AltError::InvalidPubkey`] when the cached `table_pubkey` is not a
    /// valid base58 string. Guards the hot loop against silently shipping
    /// a malformed `AddressLookupTableAccount` into V0 message
    /// compilation.
    #[cfg(feature = "solana")]
    #[test]
    fn test_to_lookup_account_rejects_invalid_table_pubkey() {
        let bad = AltRecord {
            table_pubkey: "not_a_base58_pubkey!!!".into(),
            authority: "auth".into(),
            len: 0,
            created_at_slot: 0,
            last_extended_slot_start_index: 0,
            addresses: Vec::new(),
        };
        let err = bad.to_lookup_account().expect_err("must reject bad pubkey");
        match err {
            AltError::InvalidPubkey(s) => assert!(s.contains("not_a_base58")),
            other => panic!("expected InvalidPubkey, got {:?}", other),
        }
    }

    /// `to_lookup_account` round-trips a well-formed record into a real
    /// `AddressLookupTableAccount` whose `key` and `addresses` Vec match
    /// the cached strings byte-for-byte (after base58 parse). This is
    /// the contract the hot loop relies on: the V0 resolver indexes
    /// into `addresses` by position, so the order must be preserved.
    #[cfg(feature = "solana")]
    #[test]
    fn test_to_lookup_account_preserves_order_and_pubkeys() {
        use solana_sdk::pubkey::Pubkey;
        let pk1 = Pubkey::new_unique();
        let pk2 = Pubkey::new_unique();
        let pk3 = Pubkey::new_unique();
        let table = Pubkey::new_unique();
        let rec = AltRecord {
            table_pubkey: table.to_string(),
            authority: "auth".into(),
            len: 3,
            created_at_slot: 42,
            last_extended_slot_start_index: 0,
            addresses: vec![pk1.to_string(), pk2.to_string(), pk3.to_string()],
        };
        let acct = rec.to_lookup_account().expect("valid record");
        assert_eq!(acct.key, table);
        assert_eq!(acct.addresses, vec![pk1, pk2, pk3]);
    }

    #[test]
    fn test_parse_onchain_alt_account_valid_and_guards() {
        let auth_bytes = [7u8; 32];
        let auth_b58 = bs58::encode(&auth_bytes).into_string();
        let a1 = [11u8; 32];
        let a2 = [22u8; 32];
        let a3 = [33u8; 32];

        let mut data = Vec::with_capacity(ALT_META_SIZE + 3 * 32);
        data.extend_from_slice(&1u32.to_le_bytes()); // disc = LookupTable
        data.extend_from_slice(&u64::MAX.to_le_bytes()); // active (not deactivated)
        data.extend_from_slice(&477_417_226u64.to_le_bytes()); // last_extended_slot
        data.push(0u8); // padding_or_start_idx
        data.push(1u8); // has_authority = Some
        data.extend_from_slice(&auth_bytes);
        data.extend_from_slice(&[0u8; 2]); // meta pad
        data.extend_from_slice(&a1);
        data.extend_from_slice(&a2);
        data.extend_from_slice(&a3);
        assert_eq!(data.len(), ALT_META_SIZE + 3 * 32);

        let rec = parse_onchain_alt_account("TABLE_TEST", &data, Some(&auth_b58))
            .expect("valid ALT bytes must parse");
        assert_eq!(rec.table_pubkey, "TABLE_TEST");
        assert_eq!(rec.authority, auth_b58);
        assert_eq!(rec.len, 3);
        assert_eq!(rec.created_at_slot, 477_417_226);
        assert_eq!(
            rec.addresses,
            vec![
                bs58::encode(&a1).into_string(),
                bs58::encode(&a2).into_string(),
                bs58::encode(&a3).into_string(),
            ]
        );

        // Wrong authority must fail
        assert!(matches!(
            parse_onchain_alt_account("TABLE_TEST", &data, Some("WrongAuth")),
            Err(AltError::InvalidAccount(_))
        ));

        // Deactivated table must fail
        let mut deact = data.clone();
        deact[4..12].copy_from_slice(&477_417_000u64.to_le_bytes());
        assert!(matches!(
            parse_onchain_alt_account("TABLE_TEST", &deact, Some(&auth_b58)),
            Err(AltError::InvalidAccount(_))
        ));

        // Wrong discriminator must fail
        let mut bad_disc = data.clone();
        bad_disc[0..4].copy_from_slice(&0u32.to_le_bytes());
        assert!(matches!(
            parse_onchain_alt_account("TABLE_TEST", &bad_disc, Some(&auth_b58)),
            Err(AltError::InvalidAccount(_))
        ));

        // Malformed byte length must fail
        assert!(matches!(
            parse_onchain_alt_account("TABLE_TEST", &data[..ALT_META_SIZE + 17], None),
            Err(AltError::InvalidAccount(_))
        ));
    }

    #[test]
    fn test_estimate_alt_provisioning_cost_and_sidecar_roundtrip() {
        let zero = estimate_alt_provisioning_cost_sol(false, 0);
        assert_eq!(zero, 0.0);
        assert_eq!(estimate_alt_provisioning_cost_lamports(false, 0), 0);

        // 30 keys chunks into 2 wire-safe batches of 24 keys (`EXTEND_WIRE_SAFE_BATCH`).
        let ext_30 = estimate_alt_provisioning_cost_sol(false, 30);
        let expected_30_l = 30 * ALT_ADDR_RENT_LAMPORTS + 2 * ALT_TX_FEE_LAMPORTS;
        assert_eq!(estimate_alt_provisioning_cost_lamports(false, 30), expected_30_l);
        assert!((ext_30 - (expected_30_l as f64 / 1e9)).abs() < 1e-12);

        let create_and_35 = estimate_alt_provisioning_cost_sol(true, 35);
        let expected_35_l = ALT_HEADER_RENT_LAMPORTS
            + ALT_TX_FEE_LAMPORTS
            + 35 * ALT_ADDR_RENT_LAMPORTS
            + 2 * ALT_TX_FEE_LAMPORTS;
        assert_eq!(estimate_alt_provisioning_cost_lamports(true, 35), expected_35_l);
        assert!((create_and_35 - (expected_35_l as f64 / 1e9)).abs() < 1e-12);

        // 256 keys = 1 create TX + 11 wire-safe extend TXs (ceil(256/24) = 11) = 42_670_080 L.
        assert_eq!(
            estimate_alt_provisioning_cost_lamports(true, ALT_MAX_ADDRESSES),
            42_670_080
        );

        // P0-1 0.25 SOL exact solvency boundaries:
        // Post Pinocchio (~83.06M) + Own-WSOL (46.49M) + USDC ATA (1.49M) = 118_962_440 L native.
        // At 0.075 SOL reserve (75M L): full 256-key ALT fits cleanly (budget 43.96M >= 42.67M).
        assert_eq!(
            max_affordable_alt_keys(118_962_440, 75_000_000, true, 256),
            256
        );
        // At 0.105 SOL reserve (105M L): fits exact 79 prioritized keys instead of starving to 0!
        let k_105 = max_affordable_alt_keys(118_962_440, 105_000_000, true, 256);
        assert_eq!(k_105, 79);
        assert!(
            estimate_alt_provisioning_cost_lamports(true, k_105) <= 118_962_440 - 105_000_000
        );
        assert!(
            estimate_alt_provisioning_cost_lamports(true, k_105 + 1) > 118_962_440 - 105_000_000
        );
        // Budget below create header cost => 0 keys.
        assert_eq!(
            max_affordable_alt_keys(75_500_000, 75_000_000, true, 256),
            0
        );
        // Exact equality budget == cost(24) => 24 keys.
        let exact_24 = estimate_alt_provisioning_cost_lamports(true, 24);
        assert_eq!(
            max_affordable_alt_keys(75_000_000 + exact_24, 75_000_000, true, 256),
            24
        );
        assert_eq!(
            max_affordable_alt_keys(75_000_000 + exact_24 - 1, 75_000_000, true, 256),
            23
        );

        let dir = std::env::temp_dir().join(format!(
            "arb_alt_sidecar_test_{}",
            std::process::id()
        ));
        let path = dir.join("risk_state.alt");
        AltManager::save_table_pubkey(&path, "2ByuMi1Hh8bKZB2ZJh7U7KYHbVcoMskmwfdjZkSnnqE8")
            .expect("save sidecar");
        assert_eq!(
            AltManager::load_table_pubkey(&path).as_deref(),
            Some("2ByuMi1Hh8bKZB2ZJh7U7KYHbVcoMskmwfdjZkSnnqE8")
        );
        AltManager::save_table_pubkeys(
            &path,
            &[
                "2ByuMi1Hh8bKZB2ZJh7U7KYHbVcoMskmwfdjZkSnnqE8".into(),
                "7mM2D8s9ePFqUATSNK3E5xQCJmTsj2LsndfwEQCbVWk5".into(),
            ],
        )
        .expect("save multi sidecar");
        assert_eq!(
            AltManager::load_table_pubkeys(&path),
            vec![
                "2ByuMi1Hh8bKZB2ZJh7U7KYHbVcoMskmwfdjZkSnnqE8".to_string(),
                "7mM2D8s9ePFqUATSNK3E5xQCJmTsj2LsndfwEQCbVWk5".to_string(),
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_multi_alt_retains_full_tables_without_eviction() {
        let mut mgr = AltManager::new();
        mgr.insert(AltRecord {
            table_pubkey: "ALT_FULL_243".into(),
            authority: "AUTH_1".into(),
            len: 243,
            created_at_slot: 100,
            last_extended_slot_start_index: 0,
            addresses: vec!["ADDR_1".into(), "ADDR_2".into()],
        });
        mgr.insert(AltRecord {
            table_pubkey: "ALT_ACTIVE_160".into(),
            authority: "AUTH_1".into(),
            len: 160,
            created_at_slot: 200,
            last_extended_slot_start_index: 0,
            addresses: vec!["ADDR_2".into(), "ADDR_3".into()],
        });
        assert_eq!(mgr.total_table_count(), 2);
        assert_eq!(mgr.get("AUTH_1").unwrap().table_pubkey, "ALT_ACTIVE_160");
        let union = mgr.all_cached_addresses();
        assert_eq!(union.len(), 3);
        assert!(union.contains("ADDR_1") && union.contains("ADDR_2") && union.contains("ADDR_3"));
    }

    #[test]
    fn test_warm_alt_snapshot_enforces_strict_one_slot_warmup() {
        let cache = LockFreeWarmAltCache::new();
        // Address 1 extended at slot 100 -> usable_from_slot = 101.
        // Address 2 extended at slot 105 -> usable_from_slot = 106.
        let mut tbl = WarmAltTable::new("2ByuMi1Hh8bKZB2ZJh7U7KYHbVcoMskmwfdjZkSnnqE8".into());
        tbl.append_extended_batch(
            &["So11111111111111111111111111111111111111112".into()],
            100,
        );
        tbl.append_extended_batch(
            &["EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v".into()],
            105,
        );
        cache.publish(WarmAltSnapshot { tables: vec![tbl] });

        let snap = cache.load();
        // At slot 100: NEITHER address is warm yet (extended in current slot 100 -> unusable!).
        assert_eq!(snap.warm_address_count_at_slot(100), 0);
        // At slot 101: first batch is warm (`101 >= 100 + 1`), second batch is still cold.
        assert_eq!(snap.warm_address_count_at_slot(101), 1);
        assert_eq!(snap.warm_address_count_at_slot(105), 1);
        // At slot 106: both batches are warm (`106 >= 105 + 1`).
        assert_eq!(snap.warm_address_count_at_slot(106), 2);
    }

    #[test]
    fn alt_rotation_evicts_snapshot_and_enforces_513_slot_cooldown_before_close() {
        let mut mgr = AltManager::new();
        mgr.insert(AltRecord {
            table_pubkey: "ALT_COLD_1".into(),
            authority: "AUTH_1".into(),
            len: 256,
            created_at_slot: 100,
            last_extended_slot_start_index: 0,
            addresses: vec!["ADDR_COLD_1".into()],
        });
        mgr.insert(AltRecord {
            table_pubkey: "ALT_HOT_2".into(),
            authority: "AUTH_1".into(),
            len: 120,
            created_at_slot: 200,
            last_extended_slot_start_index: 0,
            addresses: vec!["ADDR_HOT_2".into()],
        });

        let cache = LockFreeWarmAltCache::new();
        cache.publish(WarmAltSnapshot::from_alt_manager(&mgr));
        assert_eq!(cache.load().tables.len(), 2);

        // Step 1: Evict rotating table from WarmAltSnapshot BEFORE DeactivateLookupTable.
        let evicted = mgr
            .begin_rotation("AUTH_1", "ALT_COLD_1", 1_000)
            .expect("rotation state machine must evict target table before deactivation");
        assert_eq!(evicted.table_pubkey, "ALT_COLD_1");
        cache.publish(WarmAltSnapshot::from_alt_manager(&mgr));

        let post_evict_snap = cache.load();
        assert!(
            !post_evict_snap
                .tables
                .iter()
                .any(|t| t.table_pubkey == "ALT_COLD_1"),
            "deactivating table must be evicted from WarmAltSnapshot before deactivation"
        );
        assert!(
            post_evict_snap
                .tables
                .iter()
                .any(|t| t.table_pubkey == "ALT_HOT_2"),
            "non-rotating table must remain warm in WarmAltSnapshot"
        );

        // Step 2: Enforce >= 513-slot cooldown before CloseLookupTable.
        assert!(
            mgr.ready_to_close_tables(1_000).is_empty(),
            "must not close at deactivation slot"
        );
        assert!(
            mgr.ready_to_close_tables(1_000 + ALT_DEACTIVATION_COOLDOWN_SLOTS - 1)
                .is_empty(),
            "must not close at +512 slots (< 513 cooldown)"
        );
        let ready = mgr.ready_to_close_tables(1_000 + ALT_DEACTIVATION_COOLDOWN_SLOTS);
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].table_pubkey, "ALT_COLD_1");
        assert_eq!(ready[0].deactivated_at_slot, 1_000);

        // Step 3: Completing close removes table from pending close queue.
        let closed = mgr
            .complete_close("ALT_COLD_1")
            .expect("complete_close must retire closed table");
        assert_eq!(closed.table_pubkey, "ALT_COLD_1");
        assert!(mgr.deactivating_records().is_empty());
    }

    #[test]
    fn alt_rotation_update_deactivated_slot_enforces_onchain_slot_cooldown() {
        let mut mgr = AltManager::new();
        mgr.insert(AltRecord {
            table_pubkey: "ALT_COLD_1".into(),
            authority: "AUTH_1".into(),
            len: 256,
            created_at_slot: 50,
            last_extended_slot_start_index: 0,
            addresses: vec!["ADDR_COLD_1".into()],
        });
        assert!(mgr.begin_rotation("AUTH_1", "ALT_COLD_1", 100).is_some());
        assert!(mgr.update_deactivated_slot("ALT_COLD_1", 120));
        // Monotonic max: an earlier slot observation must not regress the cooldown anchor.
        assert!(mgr.update_deactivated_slot("ALT_COLD_1", 90));
        assert!(!mgr.update_deactivated_slot("ALT_NON_EXISTENT", 200));
        assert!(
            mgr.ready_to_close_tables(100 + ALT_DEACTIVATION_COOLDOWN_SLOTS)
                .is_empty(),
            "must NOT be ready to close at 100 + 513 = 613 when on-chain deactivation landed at slot 120"
        );
        assert!(
            mgr.ready_to_close_tables(120 + ALT_DEACTIVATION_COOLDOWN_SLOTS - 1)
                .is_empty(),
            "must NOT be ready to close at 120 + 512 = 632"
        );
        let ready = mgr.ready_to_close_tables(120 + ALT_DEACTIVATION_COOLDOWN_SLOTS);
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].table_pubkey, "ALT_COLD_1");
        assert_eq!(ready[0].deactivated_at_slot, 120);
    }

    #[test]
    fn should_rotate_alt_before_create_blocks_self_eviction_when_unfunded() {
        let underfunded_bal = 107_000_000u64; // e.g. 0.107 SOL left after 1st ALT on 0.25 SOL
        let funded_bal = 150_000_000u64;
        let required_lamports = 110_000_000u64; // 0.105 reserve + ~0.005 create/extend

        assert!(
            !AltManager::should_rotate_alt_before_create(
                1,
                8,
                underfunded_bal,
                required_lamports
            ),
            "must never deactivate sole active ALT when balance < required_lamports"
        );
        assert!(
            !AltManager::should_rotate_alt_before_create(
                8,
                8,
                underfunded_bal,
                required_lamports
            ),
            "must never deactivate even at max_managed_alts when underfunded to replace"
        );
        assert!(!AltManager::should_rotate_alt_before_create(
            0,
            8,
            funded_bal,
            required_lamports
        ));
        assert!(
            !AltManager::should_rotate_alt_before_create(1, 8, funded_bal, required_lamports),
            "should retain 1st warm ALT and add 2nd when funded and below max_managed_alts"
        );
        assert!(AltManager::should_rotate_alt_before_create(
            8,
            8,
            funded_bal,
            required_lamports
        ));
        assert!(AltManager::should_rotate_alt_before_create(
            1,
            1,
            funded_bal,
            required_lamports
        ));
    }
}

// ════════════════════════════════════════════════════════════════════════════
// Invariant #5 & #6: Lock-free `ArcSwap` Warm ALT Snapshot (`1 slot warmup`)
// ════════════════════════════════════════════════════════════════════════════

/// One ALT table tracking per-entry `usable_from_slot = extended_landed_slot + 1`.
///
/// Because Solana's V0 address lookup resolver indexes by contiguous prefix position `0..N`,
/// if batch `k` was extended at slot `S`, only the contiguous prefix of addresses whose
/// `usable_from_slot <= current_slot` can be exposed in `AddressLookupTableAccount` at
/// `current_slot`, guaranteeing zero `InvalidAddressLookupTableIndex` errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WarmAltTable {
    pub table_pubkey: String,
    /// `(address_b58, usable_from_slot)` in exact on-chain index order `0..len`.
    pub entries: Vec<(String, u64)>,
}

impl WarmAltTable {
    pub fn new(table_pubkey: String) -> Self {
        Self {
            table_pubkey,
            entries: Vec::new(),
        }
    }

    /// Build from an existing on-chain `AltRecord` (`created_at_slot` holds `last_extended_slot`
    /// when parsed via [`parse_onchain_alt_account`]). Entries before `last_extended_slot_start_index`
    /// were extended in an earlier slot and are already warm (`usable_from = 0`); newer entries
    /// enforce `usable_from_slot = last_extended_slot + 1`.
    pub fn from_alt_record(rec: &AltRecord) -> Self {
        let tail_usable_from = if rec.created_at_slot == 0 {
            0
        } else {
            rec.created_at_slot.saturating_add(1)
        };
        let entries = rec
            .addresses
            .iter()
            .enumerate()
            .map(|(idx, a)| {
                let usable_from = if idx < rec.last_extended_slot_start_index {
                    0
                } else {
                    tail_usable_from
                };
                (a.clone(), usable_from)
            })
            .collect();
        Self {
            table_pubkey: rec.table_pubkey.clone(),
            entries,
        }
    }

    /// Append a batch confirmed on-chain at `landed_slot`. Enforces `usable_from_slot = landed_slot + 1`.
    pub fn append_extended_batch(&mut self, addrs: &[String], landed_slot: u64) {
        let usable_from = landed_slot.saturating_add(1);
        for a in addrs {
            if self.entries.len() >= ALT_MAX_ADDRESSES {
                break;
            }
            self.entries.push((a.clone(), usable_from));
        }
    }

    /// Contiguous prefix count of addresses strictly warm at `current_slot`.
    pub fn warm_prefix_len(&self, current_slot: u64) -> usize {
        self.entries
            .iter()
            .take_while(|(_, usable_from)| *usable_from <= current_slot)
            .count()
    }
}

/// Immutable multi-ALT snapshot read in `~5 ns` via [`LockFreeWarmAltCache`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WarmAltSnapshot {
    pub tables: Vec<WarmAltTable>,
}

impl WarmAltSnapshot {
    pub fn from_alt_manager(mgr: &AltManager) -> Self {
        Self {
            tables: mgr
                .all_records()
                .iter()
                .map(WarmAltTable::from_alt_record)
                .collect(),
        }
    }

    pub fn without_table(&self, table_pubkey: &str) -> Self {
        let mut next = self.clone();
        next.tables.retain(|t| t.table_pubkey != table_pubkey);
        next
    }

    pub fn warm_address_count_at_slot(&self, current_slot: u64) -> usize {
        self.tables
            .iter()
            .map(|t| t.warm_prefix_len(current_slot))
            .sum()
    }

    /// Merge or insert an extended `AddressLookupTableAccount` atomically while preserving
    /// earlier `usable_from_slot` timestamps on already-warm prefix entries and enforcing
    /// `activation_slot` on newly appended entries.
    #[cfg(feature = "solana")]
    pub fn merge_extended_table(
        &self,
        table: solana_sdk::address_lookup_table::AddressLookupTableAccount,
        activation_slot: u64,
    ) -> Self {
        let pk_str = table.key.to_string();
        let mut next = self.clone();
        if let Some(existing) = next.tables.iter_mut().find(|t| t.table_pubkey == pk_str) {
            let mut merged_entries = Vec::with_capacity(table.addresses.len().min(ALT_MAX_ADDRESSES));
            for (idx, addr) in table.addresses.into_iter().take(ALT_MAX_ADDRESSES).enumerate() {
                let addr_str = addr.to_string();
                let usable_from = match existing.entries.get(idx) {
                    Some((prev_addr, prev_slot)) if *prev_addr == addr_str => *prev_slot,
                    _ => activation_slot,
                };
                merged_entries.push((addr_str, usable_from));
            }
            existing.entries = merged_entries;
        } else {
            let entries = table
                .addresses
                .into_iter()
                .take(ALT_MAX_ADDRESSES)
                .map(|addr| (addr.to_string(), activation_slot))
                .collect();
            next.tables.push(WarmAltTable {
                table_pubkey: pk_str,
                entries,
            });
        }
        next
    }

    /// Build `AddressLookupTableAccount` list containing **only** addresses whose
    /// 1-slot warmup has completed (`current_slot >= usable_from_slot`).
    /// Memoizes parsed `Pubkey` vectors by `(table_pubkey, entries.len())` so hot-path
    /// lookups execute in `< 0.2 µs` with zero repeated Base58 big-int parsing.
    #[cfg(feature = "solana")]
    pub fn active_lookup_accounts_at_slot(
        &self,
        current_slot: u64,
    ) -> Vec<solana_sdk::address_lookup_table::AddressLookupTableAccount> {
        use solana_sdk::{address_lookup_table::AddressLookupTableAccount, pubkey::Pubkey};
        use std::collections::HashMap;
        use std::str::FromStr;
        use std::sync::{OnceLock, RwLock};

        static PARSED_ALT_CACHE: OnceLock<RwLock<HashMap<(String, usize), (Pubkey, Vec<Pubkey>)>>> =
            OnceLock::new();
        let cache = PARSED_ALT_CACHE.get_or_init(|| RwLock::new(HashMap::new()));

        let mut out = Vec::with_capacity(self.tables.len());
        for tbl in &self.tables {
            let prefix = tbl.warm_prefix_len(current_slot);
            if prefix == 0 {
                continue;
            }
            let cache_key = (tbl.table_pubkey.clone(), tbl.entries.len());
            if let Ok(r) = cache.read() {
                if let Some((key, full_addrs)) = r.get(&cache_key) {
                    if prefix <= full_addrs.len() {
                        out.push(AddressLookupTableAccount {
                            key: *key,
                            addresses: full_addrs[..prefix].to_vec(),
                        });
                        continue;
                    }
                }
            }
            let Ok(key) = Pubkey::from_str(&tbl.table_pubkey) else {
                continue;
            };
            let mut full_addrs = Vec::with_capacity(tbl.entries.len());
            let mut valid = true;
            for (addr_str, _) in &tbl.entries {
                match Pubkey::from_str(addr_str) {
                    Ok(pk) => full_addrs.push(pk),
                    Err(_) => {
                        valid = false;
                        break;
                    }
                }
            }
            if valid && prefix <= full_addrs.len() && prefix > 0 {
                let slice_addrs = full_addrs[..prefix].to_vec();
                if let Ok(mut w) = cache.write() {
                    if w.len() >= 256 {
                        w.clear();
                    }
                    w.insert(cache_key, (key, full_addrs));
                }
                out.push(AddressLookupTableAccount {
                    key,
                    addresses: slice_addrs,
                });
            }
        }
        out
    }
}

/// Lock-free `ArcSwap` wrapper publishing [`WarmAltSnapshot`] from background ALT workers
/// to the `< 2 ms` RT hot loop with `0 ns` lock contention.
#[derive(Debug, Default)]
pub struct LockFreeWarmAltCache {
    inner: arc_swap::ArcSwap<WarmAltSnapshot>,
}

impl LockFreeWarmAltCache {
    pub fn new() -> Self {
        Self {
            inner: arc_swap::ArcSwap::from_pointee(WarmAltSnapshot::default()),
        }
    }

    pub fn publish(&self, snapshot: WarmAltSnapshot) {
        self.inner.store(std::sync::Arc::new(snapshot));
    }

    #[inline]
    pub fn load(&self) -> arc_swap::Guard<std::sync::Arc<WarmAltSnapshot>> {
        self.inner.load()
    }
}

#[cfg(test)]
mod wire_formula_tests {
    use super::exact_v0_wire_size_formula;

    #[test]
    fn exact_v0_wire_size_formula_ignores_empty_alt_entries() {
        let with_zero = exact_v0_wire_size_formula(1, 5, &[3, 4], &[8, 16], &[(0, 0), (2, 3)]);
        let compact = exact_v0_wire_size_formula(1, 5, &[3, 4], &[8, 16], &[(2, 3)]);
        assert_eq!(with_zero, compact);
    }

    #[test]
    fn parse_recent_slot_from_slot_hashes_picks_safe_recent_entry() {
        use super::parse_recent_slot_from_slot_hashes_data;

        assert_eq!(parse_recent_slot_from_slot_hashes_data(&[]), None);
        assert_eq!(parse_recent_slot_from_slot_hashes_data(&0u64.to_le_bytes()), None);

        // 1 entry -> picks index 0
        let mut one = Vec::with_capacity(8 + 40);
        one.extend_from_slice(&1u64.to_le_bytes());
        one.extend_from_slice(&479_279_295u64.to_le_bytes());
        one.extend_from_slice(&[0xAAu8; 32]);
        assert_eq!(parse_recent_slot_from_slot_hashes_data(&one), Some(479_279_295));

        // 8 entries -> picks index 4 (5th slot behind tip)
        let mut eight = Vec::with_capacity(8 + 8 * 40);
        eight.extend_from_slice(&8u64.to_le_bytes());
        for i in 0..8u64 {
            eight.extend_from_slice(&(479_279_295u64 - i).to_le_bytes());
            eight.extend_from_slice(&[i as u8; 32]);
        }
        assert_eq!(
            parse_recent_slot_from_slot_hashes_data(&eight),
            Some(479_279_291)
        );
    }

    #[test]
    fn test_pending_alt_journal_idempotent_lifecycle() {
        use crate::AltManager;
        let dir = std::env::temp_dir().join(format!(
            "solana_arb_pending_alt_test_{}",
            std::process::id()
        ));
        let path = dir.join("alt_tables.pending");
        let _ = std::fs::remove_dir_all(&dir);
        AltManager::save_pending_alt(&path, "AltPk1111", 485_000_100).unwrap();
        AltManager::save_pending_alt(&path, "AltPk1111", 485_000_120).unwrap();
        AltManager::save_pending_alt(&path, "AltPk2222", 485_000_200).unwrap();
        let loaded = AltManager::load_pending_alts(&path);
        assert_eq!(
            loaded,
            vec![
                ("AltPk1111".to_string(), 485_000_100),
                ("AltPk2222".to_string(), 485_000_200),
            ]
        );
        AltManager::remove_pending_alt(&path, "AltPk1111").unwrap();
        assert_eq!(
            AltManager::load_pending_alts(&path),
            vec![("AltPk2222".to_string(), 485_000_200)]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_parse_alt_preserves_warm_prefix_via_last_extended_slot_start_index() {
        use super::{
            parse_onchain_alt_account, parse_onchain_alt_account_readonly, WarmAltTable,
            ALT_META_SIZE,
        };
        let mut data = vec![0u8; ALT_META_SIZE + 4 * 32];
        data[0..4].copy_from_slice(&1u32.to_le_bytes()); // LookupTable
        data[4..12].copy_from_slice(&u64::MAX.to_le_bytes()); // active
        data[12..20].copy_from_slice(&500u64.to_le_bytes()); // last_extended_slot = 500
        data[20] = 2; // indices 0,1 extended in earlier slot; 2,3 extended at slot 500
        data[21] = 1; // Some(authority)
        let auth = [0xAAu8; 32];
        data[22..54].copy_from_slice(&auth);
        for i in 0..4u8 {
            let off = ALT_META_SIZE + (i as usize) * 32;
            data[off..off + 32].fill(i + 1);
        }
        let auth_b58 = bs58::encode(&auth).into_string();
        let rec = parse_onchain_alt_account("Table111", &data, Some(&auth_b58)).unwrap();
        assert_eq!(rec.last_extended_slot_start_index, 2);
        let warm = WarmAltTable::from_alt_record(&rec);
        assert_eq!(warm.warm_prefix_len(500), 2);
        assert_eq!(warm.warm_prefix_len(501), 4);

        // Readonly parser preserves it identically too.
        let rec_ro = parse_onchain_alt_account_readonly("Table111", &data).unwrap();
        assert_eq!(rec_ro.last_extended_slot_start_index, 2);
        assert_eq!(WarmAltTable::from_alt_record(&rec_ro).warm_prefix_len(500), 2);

        // Out-of-range start_index clamps safely to addresses.len().
        data[20] = 99;
        let rec_clamped = parse_onchain_alt_account_readonly("Table111", &data).unwrap();
        assert_eq!(rec_clamped.last_extended_slot_start_index, 4);
        assert_eq!(WarmAltTable::from_alt_record(&rec_clamped).warm_prefix_len(500), 4);
    }
}
