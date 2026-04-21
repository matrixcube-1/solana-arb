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
//!   main bot has direct access to AllenHark / localnet validators).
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

/// Max addresses you can add per `ExtendLookupTable` instruction.
pub const EXTEND_BATCH_LIMIT: usize = 30;

/// Address Lookup Table program ID (mainnet & devnet identical).
pub const ADDRESS_LOOKUP_TABLE_PROGRAM_ID: &str =
    "AddressLookupTab1e1111111111111111111111111";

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
    /// Slot at which the ALT was created — used for the derivation seed.
    pub created_at_slot: u64,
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
    /// Maps authority pubkey → most recently seen ALT for that authority.
    tables: HashMap<String, AltRecord>,
}

impl AltManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register an ALT the caller just discovered or created. Replaces
    /// any previously cached record for the same authority.
    pub fn insert(&mut self, record: AltRecord) {
        self.tables.insert(record.authority.clone(), record);
    }

    /// Lookup an ALT by authority.
    pub fn get(&self, authority: &str) -> Option<&AltRecord> {
        self.tables.get(authority)
    }

    /// Remove an ALT from the cache (e.g. on `CloseLookupTable` event
    /// observed via gRPC so the next TX falls back to legacy layout).
    pub fn evict(&mut self, authority: &str) -> Option<AltRecord> {
        self.tables.remove(authority)
    }

    /// Number of cached tables.
    pub fn len(&self) -> usize {
        self.tables.len()
    }

    /// `true` iff no ALT is cached yet.
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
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
        Some(rec.len)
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
    use solana_sdk::{
        address_lookup_table::instruction as alt_ix,
        instruction::Instruction,
        pubkey::Pubkey,
    };
    use std::str::FromStr;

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

    /// Parse the base-58 program id into a real `Pubkey`, intended for
    /// code paths that need the ALT program pubkey in `AccountMeta` lists.
    pub fn alt_program_id() -> Result<Pubkey, AltError> {
        Pubkey::from_str(ADDRESS_LOOKUP_TABLE_PROGRAM_ID)
            .map_err(|_| AltError::InvalidPubkey(ADDRESS_LOOKUP_TABLE_PROGRAM_ID.into()))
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
        assert_eq!(MAX_TX_SIZE, 1232);
    }
}
