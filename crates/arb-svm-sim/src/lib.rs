//! In-RAM Solana SVM transaction pre-simulator backed by `litesvm` (`0.18.5`, Agave `4.3.2`,
//! native sBPF v3 & SIMD-0385 Transaction v1 support) and fed directly from
//! `arb_quote_exact::AccountStore` (`(owner, lamports, data)`).
//!
//! Eliminates HTTP `-32016 StaleRpcMinContextSlot` blocks on Geyser `tx_br` gating by
//! simulating assembled `VersionedTransaction`s in-process in sub-millisecond time.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use arb_quote_exact::store::AccountStore;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use litesvm::LiteSVM;
use parking_lot::{Mutex, RwLock};
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::json;
use solana_account::Account as SvmAccount;
use solana_address::Address as SvmAddress;
use solana_clock::Clock as SvmClock;
use solana_compute_budget::compute_budget::ComputeBudget as SvmComputeBudget;
use solana_sdk::{
    account::Account,
    address_lookup_table::AddressLookupTableAccount,
    bpf_loader_upgradeable,
    clock::Clock,
    message::VersionedMessage,
    pubkey::Pubkey,
    system_program,
    transaction::VersionedTransaction,
};
use solana_transaction::versioned::VersionedTransaction as SvmVersionedTransaction;

#[inline]
fn to_svm_addr(pk: Pubkey) -> SvmAddress {
    SvmAddress::new_from_array(pk.to_bytes())
}

#[inline]
fn from_svm_addr(addr: SvmAddress) -> Pubkey {
    Pubkey::new_from_array(addr.to_bytes())
}

#[inline]
fn to_svm_account(acc: &Account) -> SvmAccount {
    SvmAccount {
        lamports: acc.lamports,
        data: acc.data.clone(),
        owner: to_svm_addr(acc.owner),
        executable: acc.executable,
        rent_epoch: acc.rent_epoch,
    }
}

#[inline]
fn from_svm_account(acc: SvmAccount) -> Account {
    Account {
        lamports: acc.lamports,
        data: acc.data,
        owner: from_svm_addr(acc.owner),
        executable: acc.executable,
        rent_epoch: acc.rent_epoch,
    }
}

#[inline]
fn to_svm_clock(clk: &Clock) -> SvmClock {
    SvmClock {
        slot: clk.slot,
        epoch_start_timestamp: clk.epoch_start_timestamp,
        epoch: clk.epoch,
        leader_schedule_epoch: clk.leader_schedule_epoch,
        unix_timestamp: clk.unix_timestamp,
    }
}

#[inline]
fn to_svm_tx(tx: &VersionedTransaction) -> std::result::Result<SvmVersionedTransaction, String> {
    let bytes = bincode::serialize(tx).map_err(|e| format!("serialize tx: {e}"))?;
    bincode::deserialize(&bytes).map_err(|e| format!("deserialize svm tx: {e}"))
}

/// Synthetic fee-payer pubkey used exclusively for isolated pre-block CoW replay in RAM.
pub const SYNTH_PREBLOCK_VICTIM_PK: Pubkey = Pubkey::new_from_array([0xA7; 32]);
/// Ephemeral in-RAM ALT pubkeys used to compress oversized (`> 38` static keys) `v0` twins for
/// `litesvm 0.6.1`, whose `solana-compute-budget-instruction 2.2.4` panics if any
/// `program_id_index >= PACKET_DATA_SIZE / 32` (`38`).
const SYNTH_INRAM_ALT_PK: Pubkey = Pubkey::new_from_array([0xA8; 32]);
const SYNTH_INRAM_VICTIM_ALT_PK: Pubkey = Pubkey::new_from_array([0xA9; 32]);
const LITESVM_MAX_STATIC_KEYS: usize = 38;

/// Wide measurement CU ceiling used during Stage-1 in-RAM simulation so legacy bundled
/// `spl_token-3.5.0.so` (`~5,100` CU/CPI vs `~76` CU Mainnet `p-token`) never triggers a false
/// `ComputationalBudgetExceeded` before Stage-2 structural CU projection.
pub const SIM_MEASURE_CU_CAP: u64 = 400_000;

/// Legacy `spl_token-3.5.0.so` (`BPFLoader2`) vs Mainnet `p-token` (`SIMD-0266`) per-CPI CU delta
/// (`~4,600` CU transfer + `~538` CU `BPFLoader2` account-data fee - `~76` CU `p-token`, conservatively `5,000` CU).
pub const LEGACY_TOKENKEG_CPI_CU_OFFSET: u64 = 5_000;
/// Additional legacy `ATokenGPv` + `spl_token-3.5.0.so` cold-ATA initialization overcount (`3` `Tokenkeg` CPIs).
pub const LEGACY_COLD_TOKENKEG_ATA_CU_OFFSET: u64 = 9_500;

/// BPF Upgradeable Loader v3 program ID (whose programdata accounts store the ELF).
const BPF_LOADER_UPGRADEABLE: Pubkey =
    solana_sdk::pubkey!("BPFLoaderUpgradeab1e11111111111111111111111");
const BPF_LOADER_V2: Pubkey = solana_sdk::pubkey!("BPFLoader2111111111111111111111111111111111");
const BPF_LOADER_V1: Pubkey = solana_sdk::pubkey!("BPFLoader1111111111111111111111111111111111");

const ALT_PROGRAM_ID: Pubkey =
    solana_sdk::pubkey!("AddressLookupTab1e1111111111111111111111111");
pub const SPL_TOKEN_PROGRAM_ID: Pubkey =
    solana_sdk::pubkey!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
pub const TOKEN_2022_PROGRAM_ID: Pubkey =
    solana_sdk::pubkey!("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
pub const ATA_PROGRAM_ID: Pubkey =
    solana_sdk::pubkey!("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
const CLOCK_SYSVAR_ID: Pubkey =
    solana_sdk::pubkey!("SysvarC1ock11111111111111111111111111111111");
const ALT_META_SIZE: usize = 56;

/// Built-in / default-loaded programs & sysvars already available inside `LiteSVM`.
const BUILTIN_OR_PRELOADED_IDS: &[Pubkey] = &[
    solana_sdk::pubkey!("11111111111111111111111111111111"), // System Program
    solana_sdk::pubkey!("ComputeBudget111111111111111111111111111111"), // ComputeBudget
    solana_sdk::pubkey!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"), // SPL Token
    solana_sdk::pubkey!("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"), // Token-2022
    solana_sdk::pubkey!("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"), // Associated Token
    solana_sdk::pubkey!("MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr"), // SPL Memo
    solana_sdk::pubkey!("Memo1UhkJRfHyvLMcVucJwxXeuD728EqVDDwQDxFMNo"), // SPL Memo v1
    solana_sdk::pubkey!("AddressLookupTab1e1111111111111111111111111"), // ALT Program
    BPF_LOADER_UPGRADEABLE, // BPF Upgradeable Loader v3
    solana_sdk::pubkey!("SysvarC1ock11111111111111111111111111111111"),
    solana_sdk::pubkey!("SysvarRent111111111111111111111111111111111"),
    solana_sdk::pubkey!("Sysvar1nstructions1111111111111111111111111"),
    solana_sdk::pubkey!("SysvarS1otHashes111111111111111111111111111"),
    solana_sdk::pubkey!("SysvarRecentB1ockHashes11111111111111111111"),
    solana_sdk::pubkey!("SysvarEpochSchedu1e111111111111111111111111"),
    solana_sdk::pubkey!("SysvarStakeHistory1111111111111111111111111"),
    solana_sdk::pubkey!("SysvarFees111111111111111111111111111111111"),
];

/// Outcome of an in-RAM SVM pre-simulation.
#[derive(Debug, Clone)]
pub enum InRamSvmOutcome {
    /// Simulation succeeded on-chain semantics with `units_consumed <= cu_limit`.
    Ok { units_consumed: u64, sim_us: u64 },
    /// Simulation reverted on-chain (slippage, profit assertion, custom error, CU exceeded).
    RuntimeError { err: String, sim_us: u64 },
    /// One or more invoked programs or referenced accounts were missing/incomplete in RAM.
    /// Callers MUST safely fall back to RPC simulation or skip-gate instead of false-rejecting,
    /// and may enqueue `missing_keys` for deduplicated background RPC/Geyser hydration.
    IncompleteState {
        reason: String,
        missing_keys: Vec<Pubkey>,
        sim_us: u64,
    },
}

/// Project `litesvm_cu` (`Stage-1` measurement) onto Mainnet `est_mainnet_cu` and a tight
/// `outbound_cu_limit` (`Stage-2`), accounting structurally for bundled legacy `spl_token-3.5.0.so`
/// overcount ONLY when Mainnet `p-token` (`Tokenkeg`) was not loaded directly into `LiteSVM`.
///
/// - `legacy_spl_counts = (n_tokenkeg_cpis, n_cold_tokenkeg_ata_creates)` (`0` for `Token-2022` transfers).
/// - Returns `(est_mainnet_cu, outbound_cu_limit)` where `outbound_cu_limit >= 95_000`.
#[inline]
pub fn project_mainnet_cu_limit(
    litesvm_cu: u64,
    legacy_spl_counts: (u32, u32),
    uses_legacy_bundled_tokenkeg: bool,
) -> (u64, u64) {
    let offset = if uses_legacy_bundled_tokenkeg {
        u64::from(legacy_spl_counts.0)
            .saturating_mul(LEGACY_TOKENKEG_CPI_CU_OFFSET)
            .saturating_add(
                u64::from(legacy_spl_counts.1)
                    .saturating_mul(LEGACY_COLD_TOKENKEG_ATA_CU_OFFSET),
            )
    } else {
        0
    };
    let est_mainnet_cu = litesvm_cu.saturating_sub(offset).max(25_000);
    let safety_bps: u128 = if uses_legacy_bundled_tokenkeg {
        10_800
    } else {
        11_000
    };
    let outbound_cu_limit =
        ((u128::from(est_mainnet_cu) * safety_bps).div_ceil(10_000) as u64).max(95_000);
    (est_mainnet_cu, outbound_cu_limit)
}

#[inline]
fn is_upgradeable_spl_override(pk: &Pubkey) -> bool {
    *pk == SPL_TOKEN_PROGRAM_ID || *pk == TOKEN_2022_PROGRAM_ID || *pk == ATA_PROGRAM_ID
}

#[inline]
fn is_builtin_or_sysvar(pk: &Pubkey) -> bool {
    BUILTIN_OR_PRELOADED_IDS.iter().any(|b| b == pk)
}

#[inline]
fn is_synth_inram_alt(pk: &Pubkey) -> bool {
    *pk == SYNTH_INRAM_ALT_PK || *pk == SYNTH_INRAM_VICTIM_ALT_PK
}

/// Compress a `VersionedMessage::V0` whose static account keys exceed `LITESVM_MAX_STATIC_KEYS`
/// (`38`, `solana_packet::PACKET_DATA_SIZE / 32`) by moving non-signer, non-program static keys
/// into a synthetic in-RAM ALT so `litesvm 0.6.1`'s `ComputeBudgetProgramIdFilter` never panics.
fn compress_oversized_v0_for_litesvm(
    tx: &VersionedTransaction,
    synth_alt_pk: Pubkey,
) -> std::result::Result<Option<(VersionedTransaction, AddressLookupTableAccount)>, String> {
    use solana_sdk::{
        instruction::CompiledInstruction,
        message::{v0::Message as V0Message, v0::MessageAddressTableLookup, MessageHeader},
    };

    let VersionedMessage::V0(v0) = &tx.message else {
        return Ok(None);
    };
    let old_static_len = v0.account_keys.len();
    if old_static_len <= LITESVM_MAX_STATIC_KEYS {
        return Ok(None);
    }

    let num_req_sigs = usize::from(v0.header.num_required_signatures);
    let num_ro_unsigned = usize::from(v0.header.num_readonly_unsigned_accounts);
    let Some(unsigned_ro_start) = old_static_len.checked_sub(num_ro_unsigned) else {
        return Err("invalid v0 header num_readonly_unsigned_accounts".to_string());
    };
    if num_req_sigs > unsigned_ro_start {
        return Err("invalid v0 header overlapping signers and readonly unsigned".to_string());
    }

    let mut program_static_indices: FxHashSet<usize> = FxHashSet::default();
    for ix in &v0.instructions {
        let pid_idx = usize::from(ix.program_id_index);
        if pid_idx >= old_static_len {
            return Err(format!("program_id_index {pid_idx} >= static len {old_static_len}"));
        }
        program_static_indices.insert(pid_idx);
    }

    let mut new_static_signers: Vec<(usize, Pubkey)> = Vec::with_capacity(num_req_sigs);
    let mut new_static_w_unsigned: Vec<(usize, Pubkey)> = Vec::new();
    let mut new_static_programs: Vec<(usize, Pubkey)> = Vec::with_capacity(program_static_indices.len());
    let mut moved_w: Vec<(usize, Pubkey)> = Vec::new();
    let mut moved_r: Vec<(usize, Pubkey)> = Vec::new();

    for (i, &pk) in v0.account_keys.iter().enumerate() {
        if i < num_req_sigs {
            new_static_signers.push((i, pk));
        } else if program_static_indices.contains(&i) {
            if i < unsigned_ro_start {
                new_static_w_unsigned.push((i, pk));
            } else {
                new_static_programs.push((i, pk));
            }
        } else if i < unsigned_ro_start {
            moved_w.push((i, pk));
        } else {
            moved_r.push((i, pk));
        }
    }

    let new_static_len =
        new_static_signers.len() + new_static_w_unsigned.len() + new_static_programs.len();
    if new_static_len > LITESVM_MAX_STATIC_KEYS {
        return Err(format!(
            "cannot compress v0 below {LITESVM_MAX_STATIC_KEYS} static keys ({new_static_len} signers+programs)"
        ));
    }
    let moved_total = moved_w.len() + moved_r.len();
    if moved_total == 0 || moved_total > 256 {
        return Err(format!("invalid synthetic ALT entry count {moved_total}"));
    }

    let old_alt_w_len: usize = v0
        .address_table_lookups
        .iter()
        .map(|l| l.writable_indexes.len())
        .sum();
    let old_alt_r_len: usize = v0
        .address_table_lookups
        .iter()
        .map(|l| l.readonly_indexes.len())
        .sum();
    let old_total = old_static_len
        .checked_add(old_alt_w_len)
        .and_then(|v| v.checked_add(old_alt_r_len))
        .ok_or_else(|| "account index overflow".to_string())?;
    if old_total > 256 {
        return Err(format!("total loaded accounts {old_total} > 256"));
    }

    let mut old_to_new = vec![0u8; old_total];
    let mut new_static_keys: Vec<Pubkey> = Vec::with_capacity(new_static_len);

    for (old_i, pk) in &new_static_signers {
        old_to_new[*old_i] = new_static_keys.len() as u8;
        new_static_keys.push(*pk);
    }
    for (old_i, pk) in &new_static_w_unsigned {
        old_to_new[*old_i] = new_static_keys.len() as u8;
        new_static_keys.push(*pk);
    }
    for (old_i, pk) in &new_static_programs {
        old_to_new[*old_i] = new_static_keys.len() as u8;
        new_static_keys.push(*pk);
    }

    // Existing ALT writable keys immediately follow `new_static_keys`.
    for j in 0..old_alt_w_len {
        old_to_new[old_static_len + j] = (new_static_len + j) as u8;
    }
    // Synthetic ALT writable keys follow existing ALT writable keys.
    let synth_w_base = new_static_len + old_alt_w_len;
    let mut synth_addrs: Vec<Pubkey> = Vec::with_capacity(moved_total);
    let mut synth_w_idxs: Vec<u8> = Vec::with_capacity(moved_w.len());
    for (k, (old_i, pk)) in moved_w.iter().enumerate() {
        old_to_new[*old_i] = (synth_w_base + k) as u8;
        synth_w_idxs.push(synth_addrs.len() as u8);
        synth_addrs.push(*pk);
    }
    // Existing ALT readonly keys follow all ALT writable keys.
    let old_r_new_base = synth_w_base + moved_w.len();
    for j in 0..old_alt_r_len {
        old_to_new[old_static_len + old_alt_w_len + j] = (old_r_new_base + j) as u8;
    }
    // Synthetic ALT readonly keys follow existing ALT readonly keys.
    let synth_r_base = old_r_new_base + old_alt_r_len;
    let mut synth_r_idxs: Vec<u8> = Vec::with_capacity(moved_r.len());
    for (k, (old_i, pk)) in moved_r.iter().enumerate() {
        old_to_new[*old_i] = (synth_r_base + k) as u8;
        synth_r_idxs.push(synth_addrs.len() as u8);
        synth_addrs.push(*pk);
    }

    let mut new_ixs = Vec::with_capacity(v0.instructions.len());
    for ix in &v0.instructions {
        let new_pid = *old_to_new
            .get(usize::from(ix.program_id_index))
            .ok_or_else(|| "remapped program_id_index out of bounds".to_string())?;
        let mut new_accts = Vec::with_capacity(ix.accounts.len());
        for &a in &ix.accounts {
            let mapped = *old_to_new
                .get(usize::from(a))
                .ok_or_else(|| format!("instruction account index {a} out of bounds ({old_total})"))?;
            new_accts.push(mapped);
        }
        new_ixs.push(CompiledInstruction {
            program_id_index: new_pid,
            accounts: new_accts,
            data: ix.data.clone(),
        });
    }

    let mut new_lookups = v0.address_table_lookups.clone();
    new_lookups.push(MessageAddressTableLookup {
        account_key: synth_alt_pk,
        writable_indexes: synth_w_idxs,
        readonly_indexes: synth_r_idxs,
    });

    let compressed_msg = V0Message {
        header: MessageHeader {
            num_required_signatures: v0.header.num_required_signatures,
            num_readonly_signed_accounts: v0.header.num_readonly_signed_accounts,
            num_readonly_unsigned_accounts: u8::try_from(new_static_programs.len())
                .map_err(|_| "too many static program keys".to_string())?,
        },
        account_keys: new_static_keys,
        recent_blockhash: v0.recent_blockhash,
        instructions: new_ixs,
        address_table_lookups: new_lookups,
    };
    let compressed_vtx = VersionedTransaction {
        signatures: tx.signatures.clone(),
        message: VersionedMessage::V0(compressed_msg),
    };
    let synth_alt = AddressLookupTableAccount {
        key: synth_alt_pk,
        addresses: synth_addrs,
    };
    Ok(Some((compressed_vtx, synth_alt)))
}

fn serialize_alt_account_bytes(addresses: &[Pubkey]) -> Vec<u8> {
    let mut data = vec![0u8; ALT_META_SIZE + addresses.len().saturating_mul(32)];
    data[0..4].copy_from_slice(&1u32.to_le_bytes()); // ProgramState::LookupTable
    data[4..12].copy_from_slice(&u64::MAX.to_le_bytes()); // deactivation_slot = active
    // Set last_extended_slot_start_index = addresses.len() so all entries are active even if Clock.slot == last_extended_slot.
    data[20] = u8::try_from(addresses.len().min(usize::from(u8::MAX))).unwrap_or(u8::MAX);
    for (idx, addr) in addresses.iter().enumerate() {
        let off = ALT_META_SIZE + idx * 32;
        data[off..off + 32].copy_from_slice(addr.as_ref());
    }
    data
}

/// Thread-safe in-RAM SVM pre-simulator wrapping `litesvm::LiteSVM`.
pub struct InRamSvmSimulator {
    svm: Mutex<LiteSVM>,
    loaded_programs: RwLock<FxHashSet<Pubkey>>,
    /// Exact on-chain `Program + ProgramData` byte lengths (for calibrated `SetLoadedAccountsDataSizeLimit`).
    program_loaded_sizes: RwLock<FxHashMap<Pubkey, usize>>,
    stateless_zero_data_pks: RwLock<FxHashSet<Pubkey>>,
    verified_absent_pks: RwLock<FxHashSet<Pubkey>>,
    /// Differential sync cache `(store_instance_id, mutation_seq_or_tag, eff_lamports)` avoiding
    /// redundant `10 KB` `TickArray`/`BinArray` heap clones and `AccountsDb` writes across sims.
    synced_accounts: Mutex<FxHashMap<Pubkey, (u64, u64, u64)>>,
    /// Differential ALT sync cache `(addresses.len(), last_address)`.
    synced_alts: Mutex<FxHashMap<Pubkey, (usize, Pubkey)>>,
    /// `(slot, unix_timestamp, epoch)` of the last `Clock` written into `LiteSVM` (ensures
    /// `Clock.slot` updates every slot even across consecutive slots sharing `unix_timestamp`).
    last_clock: Mutex<(u64, i64, u64)>,
    boot_ready: AtomicBool,
    mainnet_tokenkeg_loaded: AtomicBool,
    mainnet_ata_loaded: AtomicBool,
}

impl Default for InRamSvmSimulator {
    fn default() -> Self {
        Self::new_empty()
    }
}

impl InRamSvmSimulator {
    /// Create a new simulator with `sigverify` and `blockhash_check` disabled, `0` log/history
    /// allocation overhead, and a `400,000` CU measurement ceiling so Stage-1 never hits false
    /// `ComputationalBudgetExceeded` due to legacy bundled SPL Token overhead.
    pub fn new_empty() -> Self {
        let mut svm = LiteSVM::new()
            .with_sigverify(false)
            .with_blockhash_check(false)
            .with_transaction_history(0)
            .with_log_bytes_limit(Some(0))
            .with_compute_budget(SvmComputeBudget {
                compute_unit_limit: SIM_MEASURE_CU_CAP,
                ..SvmComputeBudget::new_with_defaults(false)
            });
        let init_clock = Clock {
            slot: 1,
            ..Clock::default()
        };
        svm.set_sysvar(&to_svm_clock(&init_clock));
        let mut stateless = FxHashSet::default();
        let jdf = solana_sdk::pubkey!("jitodontfront111111111111111111111111111111");
        let v4_auth = solana_sdk::pubkey!("5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1");
        let pumpswap_pid = solana_sdk::pubkey!("pAMMBay6oceH9fJKBRHGP5D4bD4sWpmSwMn52FMfXEA");
        let dlmm_pid = solana_sdk::pubkey!("LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo");
        let cpmm_pid = solana_sdk::pubkey!("CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C");
        stateless.insert(jdf);
        stateless.insert(v4_auth);
        stateless.insert(Pubkey::find_program_address(&[b"__event_authority"], &pumpswap_pid).0);
        stateless.insert(Pubkey::find_program_address(&[b"__event_authority"], &dlmm_pid).0);
        stateless.insert(
            Pubkey::find_program_address(&[b"vault_and_lp_mint_auth_seed"], &cpmm_pid).0,
        );
        stateless.insert(
            Pubkey::find_program_address(
                &[b"user_volume_accumulator", SYNTH_PREBLOCK_VICTIM_PK.as_ref()],
                &pumpswap_pid,
            )
            .0,
        );
        Self {
            svm: Mutex::new(svm),
            loaded_programs: RwLock::new(FxHashSet::default()),
            program_loaded_sizes: RwLock::new(FxHashMap::default()),
            stateless_zero_data_pks: RwLock::new(stateless),
            verified_absent_pks: RwLock::new(FxHashSet::default()),
            synced_accounts: Mutex::new(FxHashMap::default()),
            synced_alts: Mutex::new(FxHashMap::default()),
            last_clock: Mutex::new((0, 0, 0)),
            boot_ready: AtomicBool::new(true),
            mainnet_tokenkeg_loaded: AtomicBool::new(false),
            mainnet_ata_loaded: AtomicBool::new(false),
        }
    }

    pub fn set_boot_ready(&self, ready: bool) {
        self.boot_ready.store(ready, Ordering::Release);
    }

    pub fn is_boot_ready(&self) -> bool {
        self.boot_ready.load(Ordering::Acquire)
    }

    /// True when `Tokenkeg` is still backed by LiteSVM's bundled `spl_token-3.5.0.so`
    /// rather than Mainnet `p-token`, requiring structural Stage-2 CU offset subtraction.
    #[inline]
    pub fn uses_legacy_bundled_tokenkeg(&self) -> bool {
        !self.mainnet_tokenkeg_loaded.load(Ordering::Acquire)
    }

    #[inline]
    pub fn uses_legacy_bundled_ata(&self) -> bool {
        !self.mainnet_ata_loaded.load(Ordering::Acquire)
    }

    pub fn register_stateless_pda(&self, pk: Pubkey) {
        self.stateless_zero_data_pks.write().insert(pk);
    }

    pub fn sync_verified_absent_set(&self, absent: &FxHashSet<Pubkey>) {
        let mut guard = self.verified_absent_pks.write();
        guard.clear();
        guard.extend(absent.iter().copied());
    }

    /// Deploy an sBPF program ELF (`v0`..`v3`, including Agave 4.x SBPFv3 programs such as
    /// `Meteora DLMM`, `Pinocchio v3`, and Mainnet `p-token`) into the in-RAM SVM cache under
    /// `BPFLoaderUpgradeable` (`36 B` `Program` + `ProgramData`) so CPI account-data fees match Mainnet.
    pub fn load_program_elf(&self, program_id: Pubkey, elf: &[u8]) -> bool {
        if elf.len() < 64 || !elf.starts_with(b"\x7fELF") {
            tracing::warn!(program = %program_id, len = elf.len(), "Rejected non-ELF bytes before LiteSVM load");
            return false;
        }
        let (programdata_address, _) =
            Pubkey::find_program_address(&[program_id.as_ref()], &bpf_loader_upgradeable::id());

        let mut svm = self.svm.lock();
        match svm.add_program(to_svm_addr(program_id), elf) {
            Ok(()) => {
                drop(svm);
                {
                    let mut synced = self.synced_accounts.lock();
                    synced.remove(&program_id);
                    synced.remove(&programdata_address);
                }
                self.loaded_programs.write().insert(program_id);
                if program_id == SPL_TOKEN_PROGRAM_ID {
                    self.mainnet_tokenkeg_loaded.store(true, Ordering::Release);
                } else if program_id == ATA_PROGRAM_ID {
                    self.mainnet_ata_loaded.store(true, Ordering::Release);
                }
                true
            }
            Err(e) => {
                let _ = svm.set_account(to_svm_addr(programdata_address), SvmAccount::default());
                if is_upgradeable_spl_override(&program_id) {
                    tracing::info!(
                        program = %program_id,
                        error = ?e,
                        "[INRAM-SVM] Mainnet SPL ELF load failed; retaining bundled SPL ELF with structural Stage-2 CU calibration"
                    );
                } else {
                    tracing::warn!(program = %program_id, error = ?e, "Failed loading upgradeable sBPF ELF into LiteSVM");
                }
                false
            }
        }
    }

    /// Load an sBPF program ELF `.so` from disk into `LiteSVM`, logging and returning its SHA-256 hex digest.
    pub fn load_program_elf_from_path(&self, program_id: Pubkey, elf_path: &Path) -> Result<String> {
        use std::fmt::Write as _;

        let bytes = std::fs::read(elf_path)
            .with_context(|| format!("failed reading sBPF ELF at {}", elf_path.display()))?;
        if !self.load_program_elf(program_id, &bytes) {
            anyhow::bail!(
                "rejected or failed loading sBPF ELF for {} from {}",
                program_id,
                elf_path.display()
            );
        }
        let local_loaded_size = 36usize
            .saturating_add(45)
            .saturating_add(bytes.len().saturating_mul(2));
        self.program_loaded_sizes
            .write()
            .entry(program_id)
            .or_insert(local_loaded_size);
        let digest = solana_sdk::hash::hash(&bytes);
        let mut hex = String::with_capacity(64);
        for b in digest.to_bytes() {
            let _ = write!(&mut hex, "{:02x}", b);
        }
        tracing::info!(
            program = %program_id,
            elf_path = %elf_path.display(),
            sha256 = %hex,
            bytes = bytes.len(),
            "[INRAM-SVM] Loaded local sBPF program ELF into LiteSVM"
        );
        Ok(hex)
    }

    /// Returns true if `program_id` ELF has been loaded (or is a LiteSVM builtin).
    pub fn has_program(&self, program_id: &Pubkey) -> bool {
        is_builtin_or_sysvar(program_id) || self.loaded_programs.read().contains(program_id)
    }

    /// Number of external DEX / router program ELFs loaded in RAM.
    pub fn loaded_program_count(&self) -> usize {
        self.loaded_programs.read().len()
    }

    /// Load cached `<program_id>.so` ELFs from `cache_dir`, and fetch any missing
    /// upgradeable BPF programs from `rpc_url` (persisting to `cache_dir` when set).
    /// Also allows optional upgrade of `Tokenkeg` (`p-token`), `TokenzQd`, and `ATokenGPv`
    /// over LiteSVM's legacy bundled SPL ELFs when compatible with LiteSVM's sBPF runtime.
    pub async fn fetch_and_cache_mainnet_programs(
        &self,
        rpc_url: &str,
        program_ids: &[Pubkey],
        cache_dir: Option<&Path>,
    ) -> usize {
        if let Some(dir) = cache_dir {
            if let Err(e) = std::fs::create_dir_all(dir) {
                tracing::warn!(error = %e, dir = %dir.display(), "Failed creating SVM program cache dir");
            }
        }

        let mut loaded = 0usize;
        let mut to_fetch = Vec::new();
        for &pid in program_ids {
            if self.loaded_programs.read().contains(&pid) {
                loaded += 1;
                continue;
            }
            if is_builtin_or_sysvar(&pid) && !is_upgradeable_spl_override(&pid) {
                continue;
            }
            if let Some(dir) = cache_dir {
                let p = dir.join(format!("{pid}.so"));
                if let Ok(bytes) = std::fs::read(&p) {
                    if !bytes.is_empty() {
                        // Restore exact persisted Program + ProgramData byte length when available.
                        // When a pre-dumped `.so` lacks a `.size` sidecar (e.g. `solana program dump`),
                        // its file length already equals the on-chain ProgramData ELF buffer (`max_len`),
                        // so always record at least `bytes.len() + 36 (Program) + 45 (ProgramData hdr)`.
                        let disk_loaded_floor = bytes.len().saturating_add(36 + 45);
                        let size_p = dir.join(format!("{pid}.size"));
                        let recorded_sz = std::fs::read_to_string(&size_p)
                            .ok()
                            .and_then(|s| s.trim().parse::<usize>().ok())
                            .filter(|&sz| sz > 0)
                            .map_or(disk_loaded_floor, |exact_sz| exact_sz.max(disk_loaded_floor));
                        self.program_loaded_sizes
                            .write()
                            .entry(pid)
                            .and_modify(|cur| *cur = (*cur).max(recorded_sz))
                            .or_insert(recorded_sz);
                        if self.load_program_elf(pid, &bytes) {
                            loaded += 1;
                            continue;
                        }
                    }
                }
            }
            to_fetch.push(pid);
        }

        if to_fetch.is_empty() || rpc_url.trim().is_empty() {
            return loaded;
        }

        let client = match reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!(error = %e, "Failed building reqwest client for ELF fetch");
                return loaded;
            }
        };

        for pid in to_fetch {
            match fetch_program_elf_rpc(&client, rpc_url, pid).await {
                Ok((elf, exact_loaded_size)) if !elf.is_empty() => {
                    // Always cache exact on-chain Program + ProgramData bytes even if LiteSVM 0.6.1
                    // rejects an Agave SBPFv3 ELF header.
                    self.program_loaded_sizes
                        .write()
                        .insert(pid, exact_loaded_size);
                    if let Some(dir) = cache_dir {
                        let sz_p = dir.join(format!("{pid}.size"));
                        let sz_tmp = dir.join(format!("{pid}.size.tmp"));
                        if let Err(e) = std::fs::write(&sz_tmp, exact_loaded_size.to_string())
                            .and_then(|()| std::fs::rename(&sz_tmp, &sz_p))
                        {
                            let _ = std::fs::remove_file(&sz_tmp);
                            tracing::warn!(program = %pid, error = %e, "Failed writing cached ELF size sidecar atomically");
                        }
                    }
                    if self.load_program_elf(pid, &elf) {
                        if let Some(dir) = cache_dir {
                            let p = dir.join(format!("{pid}.so"));
                            let tmp = dir.join(format!("{pid}.so.tmp"));
                            if let Err(e) = std::fs::write(&tmp, &elf)
                                .and_then(|()| std::fs::rename(&tmp, &p))
                            {
                                let _ = std::fs::remove_file(&tmp);
                                tracing::warn!(program = %pid, error = %e, "Failed writing cached ELF atomically");
                            }
                        }
                        loaded += 1;
                    }
                }
                Ok(_) => {
                    tracing::warn!(program = %pid, "Fetched empty ELF from RPC");
                }
                Err(e) => {
                    tracing::warn!(program = %pid, error = %e, "Failed fetching BPF program ELF from RPC");
                }
            }
        }

        loaded
    }

    /// Lookup exact cached on-chain `Program + ProgramData` byte size for `program_id`.
    pub fn loaded_program_data_size(&self, program_id: &Pubkey) -> Option<usize> {
        self.program_loaded_sizes.read().get(program_id).copied()
    }

    /// Snapshot all cached `(program_id, loaded_data_bytes)` pairs.
    pub fn loaded_program_data_sizes(&self) -> Vec<(Pubkey, usize)> {
        self.program_loaded_sizes
            .read()
            .iter()
            .map(|(&pk, &sz)| (pk, sz))
            .collect()
    }

    /// Touch every loaded sBPF program ELF and LiteSVM's `SysvarCache` once at boot so
    /// cold instruction/TLB pages and sysvar cloning do not add first-trade jitter on `+0`.
    /// Leaves zero residual account state (ephemeral throwaway payer is cleared afterward).
    pub fn warmup_loaded_programs(&self) -> (usize, u64) {
        let t0 = std::time::Instant::now();
        let progs: Vec<Pubkey> = self.loaded_programs.read().iter().copied().collect();
        if progs.is_empty() {
            return (0, 0);
        }
        const WARMUP_PAYER: Pubkey = Pubkey::new_from_array([0x77; 32]);
        let mut svm = self.svm.lock();
        let warmup_svm_pk = to_svm_addr(WARMUP_PAYER);
        let prev_payer = svm.get_account(&warmup_svm_pk);
        let _ = svm.set_account(
            warmup_svm_pk,
            SvmAccount {
                lamports: 10_000_000,
                data: Vec::new(),
                owner: to_svm_addr(system_program::ID),
                executable: false,
                rent_epoch: 0,
            },
        );
        let warm_clk = Clock {
            slot: 1,
            unix_timestamp: 1,
            ..Clock::default()
        };
        svm.set_sysvar(&to_svm_clock(&warm_clk));
        let bh = solana_sdk::hash::Hash::new_from_array(svm.latest_blockhash().to_bytes());
        let mut warmed = 0usize;
        for pid in progs {
            let ix = solana_sdk::instruction::Instruction {
                program_id: pid,
                accounts: Vec::new(),
                data: Vec::new(),
            };
            if let Ok(msg) =
                solana_sdk::message::v0::Message::try_compile(&WARMUP_PAYER, &[ix], &[], bh)
            {
                let tx = VersionedTransaction {
                    signatures: vec![solana_sdk::signature::Signature::default()],
                    message: VersionedMessage::V0(msg),
                };
                if let Ok(svm_tx) = to_svm_tx(&tx) {
                    // Expected to return a program error on empty data — the goal is warming the
                    // runtime program-cache lookup, sysvar cache, and ELF code pages in RAM.
                    let _ = svm.simulate_transaction(svm_tx);
                    warmed += 1;
                }
            }
        }
        let _ = svm.set_account(warmup_svm_pk, prev_payer.unwrap_or_default());
        (warmed, t0.elapsed().as_micros() as u64)
    }

    /// Pre-simulate raw bincode-serialized `VersionedTransaction` bytes in RAM.
    pub fn simulate_v0_bytes_from_store(
        &self,
        raw_tx_bytes: &[u8],
        store: &AccountStore,
        alt_tables: &[AddressLookupTableAccount],
        cu_limit: u64,
    ) -> InRamSvmOutcome {
        self.simulate_v0_bytes_from_store_with_payer_lamports(
            raw_tx_bytes,
            store,
            alt_tables,
            cu_limit,
            500_000_000,
        )
    }

    pub fn simulate_v0_bytes_from_store_with_payer_lamports(
        &self,
        raw_tx_bytes: &[u8],
        store: &AccountStore,
        alt_tables: &[AddressLookupTableAccount],
        cu_limit: u64,
        payer_lamports_hint: u64,
    ) -> InRamSvmOutcome {
        let t0 = std::time::Instant::now();
        let Ok(tx) = bincode::deserialize::<VersionedTransaction>(raw_tx_bytes) else {
            return InRamSvmOutcome::IncompleteState {
                reason: "failed bincode deserialization of VersionedTransaction".to_string(),
                missing_keys: Vec::new(),
                sim_us: t0.elapsed().as_micros() as u64,
            };
        };
        self.simulate_v0_from_store_with_payer_lamports(
            &tx,
            store,
            alt_tables,
            cu_limit,
            payer_lamports_hint,
        )
    }

    /// Pre-simulate a `VersionedTransaction` completely in RAM using accounts from
    /// `AccountStore`, resolving V0 `address_table_lookups` against `alt_tables`.
    pub fn simulate_v0_from_store(
        &self,
        tx: &VersionedTransaction,
        store: &AccountStore,
        alt_tables: &[AddressLookupTableAccount],
        cu_limit: u64,
    ) -> InRamSvmOutcome {
        self.simulate_v0_from_store_with_payer_lamports(tx, store, alt_tables, cu_limit, 500_000_000)
    }

    pub fn simulate_v0_from_store_with_payer_lamports(
        &self,
        tx: &VersionedTransaction,
        store: &AccountStore,
        alt_tables: &[AddressLookupTableAccount],
        cu_limit: u64,
        payer_lamports_hint: u64,
    ) -> InRamSvmOutcome {
        self.simulate_v0_internal(tx, None, store, alt_tables, cu_limit, payer_lamports_hint)
    }

    /// Execute `victim_tx` onto a Copy-on-Write (`CoW`) overlay inside `LiteSVM` (injecting
    /// `ephemeral_overrides` only for that simulation), apply `post_accounts` to `svm`, simulate
    /// `our_tx` against that mutated post-swap state, and immediately roll back all `ephemeral_overrides`
    /// and dirty sync stamps so `AccountStore` and `LiteSVM` stay 100% isolated from third-party accounts.
    pub fn simulate_v0_with_preblock_victim_from_store(
        &self,
        victim_tx: &VersionedTransaction,
        ephemeral_overrides: &[(Pubkey, Account)],
        our_tx: &VersionedTransaction,
        store: &AccountStore,
        alt_tables: &[AddressLookupTableAccount],
        cu_limit: u64,
        payer_lamports_hint: u64,
    ) -> InRamSvmOutcome {
        self.simulate_v0_internal(
            our_tx,
            Some((victim_tx, ephemeral_overrides)),
            store,
            alt_tables,
            cu_limit,
            payer_lamports_hint,
        )
    }

    fn collect_tx_keys_and_hints(
        tx: &VersionedTransaction,
        alt_tables: &[AddressLookupTableAccount],
        loaded_progs: &FxHashSet<Pubkey>,
        all_keys: &mut Vec<Pubkey>,
        alt_updates: &mut Vec<(Pubkey, (usize, Pubkey), Account)>,
        synced_alts_snapshot: &FxHashMap<Pubkey, (usize, Pubkey)>,
        transfer_dests: &mut FxHashSet<Pubkey>,
        ata_targets: &mut FxHashSet<Pubkey>,
        el_us: &dyn Fn() -> u64,
    ) -> std::result::Result<(), InRamSvmOutcome> {
        let static_keys = tx.message.static_account_keys();
        let mut tx_keys: Vec<Pubkey> = Vec::with_capacity(static_keys.len() + 32);
        tx_keys.extend_from_slice(static_keys);

        if let VersionedMessage::V0(v0) = &tx.message {
            let mut writable_keys = Vec::with_capacity(32);
            let mut readonly_keys = Vec::with_capacity(32);
            for lookup in &v0.address_table_lookups {
                let Some(table) = alt_tables.iter().find(|t| t.key == lookup.account_key) else {
                    return Err(InRamSvmOutcome::IncompleteState {
                        reason: format!("missing ALT {}", lookup.account_key),
                        missing_keys: vec![lookup.account_key],
                        sim_us: el_us(),
                    });
                };
                for &idx in &lookup.writable_indexes {
                    let Some(&pk) = table.addresses.get(usize::from(idx)) else {
                        return Err(InRamSvmOutcome::IncompleteState {
                            reason: format!(
                                "ALT {} writable index {} out of range ({})",
                                lookup.account_key,
                                idx,
                                table.addresses.len()
                            ),
                            missing_keys: Vec::new(),
                            sim_us: el_us(),
                        });
                    };
                    writable_keys.push(pk);
                }
                for &idx in &lookup.readonly_indexes {
                    let Some(&pk) = table.addresses.get(usize::from(idx)) else {
                        return Err(InRamSvmOutcome::IncompleteState {
                            reason: format!(
                                "ALT {} readonly index {} out of range ({})",
                                lookup.account_key,
                                idx,
                                table.addresses.len()
                            ),
                            missing_keys: Vec::new(),
                            sim_us: el_us(),
                        });
                    };
                    readonly_keys.push(pk);
                }
                let alt_stamp = (
                    table.addresses.len(),
                    table.addresses.last().copied().unwrap_or_default(),
                );
                if (is_synth_inram_alt(&table.key)
                    || synced_alts_snapshot.get(&table.key) != Some(&alt_stamp))
                    && !alt_updates.iter().any(|(k, _, _)| *k == table.key)
                {
                    let alt_bytes = serialize_alt_account_bytes(&table.addresses);
                    alt_updates.push((
                        table.key,
                        alt_stamp,
                        Account {
                            lamports: 10_000_000,
                            data: alt_bytes,
                            owner: ALT_PROGRAM_ID,
                            executable: false,
                            rent_epoch: 0,
                        },
                    ));
                }
            }
            tx_keys.extend_from_slice(&writable_keys);
            tx_keys.extend_from_slice(&readonly_keys);
        }

        for ix in tx.message.instructions() {
            let pid_idx = ix.program_id_index as usize;
            let Some(&pid) = tx_keys.get(pid_idx) else {
                return Err(InRamSvmOutcome::IncompleteState {
                    reason: format!("missing top-level program index {pid_idx}"),
                    missing_keys: Vec::new(),
                    sim_us: el_us(),
                });
            };
            if !is_builtin_or_sysvar(&pid) && !loaded_progs.contains(&pid) {
                return Err(InRamSvmOutcome::IncompleteState {
                    reason: format!("unloaded program {pid}"),
                    missing_keys: Vec::new(),
                    sim_us: el_us(),
                });
            }
            // SystemProgram::Transfer discriminant is 2u32 LE (`data[0..4] == [2,0,0,0]`).
            if pid == system_program::ID
                && ix.data.len() >= 4
                && ix.data[..4] == 2u32.to_le_bytes()
                && ix.accounts.len() >= 2
            {
                if let Some(&dest_pk) = tx_keys.get(usize::from(ix.accounts[1])) {
                    transfer_dests.insert(dest_pk);
                }
            }
            // AssociatedToken Create / CreateIdempotent target ATA is account index 1.
            if pid == ATA_PROGRAM_ID && ix.accounts.len() >= 2 {
                if let Some(&ata_pk) = tx_keys.get(usize::from(ix.accounts[1])) {
                    ata_targets.insert(ata_pk);
                }
            }
        }

        all_keys.extend_from_slice(&tx_keys);
        Ok(())
    }

    fn simulate_v0_internal(
        &self,
        tx: &VersionedTransaction,
        preblock_victim: Option<(&VersionedTransaction, &[(Pubkey, Account)])>,
        store: &AccountStore,
        alt_tables: &[AddressLookupTableAccount],
        cu_limit: u64,
        payer_lamports_hint: u64,
    ) -> InRamSvmOutcome {
        let t0 = std::time::Instant::now();
        let el_us = || t0.elapsed().as_micros() as u64;

        let loaded_progs = self.loaded_programs.read();
        let stateless_pks = self.stateless_zero_data_pks.read();
        let verified_absent = self.verified_absent_pks.read();

        let mut synth_alts_owned: Vec<AddressLookupTableAccount> = Vec::new();
        let compressed_tx_owned: Option<VersionedTransaction> =
            match compress_oversized_v0_for_litesvm(tx, SYNTH_INRAM_ALT_PK) {
                Ok(Some((c_tx, synth_alt))) => {
                    synth_alts_owned.push(synth_alt);
                    Some(c_tx)
                }
                Ok(None) => None,
                Err(reason) => {
                    return InRamSvmOutcome::IncompleteState {
                        reason: format!("oversized v0 twin compression failed: {reason}"),
                        missing_keys: Vec::new(),
                        sim_us: el_us(),
                    };
                }
            };
        let eff_tx = compressed_tx_owned.as_ref().unwrap_or(tx);

        let compressed_victim_owned: Option<VersionedTransaction> =
            if let Some((victim_tx, _)) = preblock_victim {
                match compress_oversized_v0_for_litesvm(victim_tx, SYNTH_INRAM_VICTIM_ALT_PK) {
                    Ok(Some((c_vtx, synth_alt))) => {
                        synth_alts_owned.push(synth_alt);
                        Some(c_vtx)
                    }
                    Ok(None) => None,
                    Err(reason) => {
                        return InRamSvmOutcome::IncompleteState {
                            reason: format!("oversized victim v0 compression failed: {reason}"),
                            missing_keys: Vec::new(),
                            sim_us: el_us(),
                        };
                    }
                }
            } else {
                None
            };
        let eff_preblock_victim = preblock_victim.map(|(vtx, ov)| {
            (compressed_victim_owned.as_ref().unwrap_or(vtx), ov)
        });

        let eff_alts_owned: Vec<AddressLookupTableAccount>;
        let eff_alt_tables: &[AddressLookupTableAccount] = if synth_alts_owned.is_empty() {
            alt_tables
        } else {
            eff_alts_owned = alt_tables
                .iter()
                .cloned()
                .chain(synth_alts_owned.into_iter())
                .collect();
            &eff_alts_owned
        };

        let static_keys = eff_tx.message.static_account_keys();
        let mut all_keys: Vec<Pubkey> = Vec::with_capacity(static_keys.len() + 96);
        let mut alt_updates: Vec<(Pubkey, (usize, Pubkey), Account)> = Vec::new();
        let mut transfer_dests: FxHashSet<Pubkey> = FxHashSet::default();
        let mut ata_targets: FxHashSet<Pubkey> = FxHashSet::default();
        let our_key_count: usize;
        {
            let synced_alts_snapshot = self.synced_alts.lock();
            if let Err(outcome) = Self::collect_tx_keys_and_hints(
                eff_tx,
                eff_alt_tables,
                &loaded_progs,
                &mut all_keys,
                &mut alt_updates,
                &synced_alts_snapshot,
                &mut transfer_dests,
                &mut ata_targets,
                &el_us,
            ) {
                return outcome;
            }
            our_key_count = all_keys.len();
            if let Some((victim_tx, _)) = eff_preblock_victim {
                if let Err(outcome) = Self::collect_tx_keys_and_hints(
                    victim_tx,
                    eff_alt_tables,
                    &loaded_progs,
                    &mut all_keys,
                    &mut alt_updates,
                    &synced_alts_snapshot,
                    &mut transfer_dests,
                    &mut ata_targets,
                    &el_us,
                ) {
                    return outcome;
                }
            }
        }

        let mut ephemeral_set: FxHashSet<Pubkey> = FxHashSet::default();
        if let Some((_, overrides)) = preblock_victim {
            ephemeral_set.reserve(overrides.len());
            for (pk, _) in overrides {
                ephemeral_set.insert(*pk);
            }
        }

        let fee_payer_pk = static_keys.first().copied();
        let store_id = store.instance_id();
        let mut updates: Vec<(Pubkey, (u64, u64, u64), Account)> =
            Vec::with_capacity(all_keys.len());
        let mut missing_keys: Vec<Pubkey> = Vec::new();
        let mut seen: FxHashSet<Pubkey> = FxHashSet::default();
        seen.reserve(all_keys.len());
        let mut clock_override: Option<Clock> = None;
        let mut min_kamino_clock_slot: u64 = 0;
        let mut min_kamino_clock_ts: i64 = 0;
        const KAMINO_KLEND_PROGRAM_ID: Pubkey =
            Pubkey::from_str_const("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");
        if let Some((_owner, _lamports, data)) =
            store.get_account_for_svm(&CLOCK_SYSVAR_ID.to_bytes())
        {
            if data.len() >= 40 {
                if let (Ok(s), Ok(ets), Ok(ep), Ok(le), Ok(uts)) = (
                    data[0..8].try_into().map(u64::from_le_bytes),
                    data[8..16].try_into().map(i64::from_le_bytes),
                    data[16..24].try_into().map(u64::from_le_bytes),
                    data[24..32].try_into().map(u64::from_le_bytes),
                    data[32..40].try_into().map(i64::from_le_bytes),
                ) {
                    clock_override = Some(Clock {
                        slot: s,
                        epoch_start_timestamp: ets,
                        epoch: ep,
                        leader_schedule_epoch: le,
                        unix_timestamp: uts,
                    });
                }
            }
        }

        {
            let synced_guard = self.synced_accounts.lock();
            for (idx, &pk) in all_keys.iter().enumerate() {
                if !seen.insert(pk) {
                    continue;
                }
                let is_victim_only = preblock_victim.is_some() && idx >= our_key_count;
                if pk == CLOCK_SYSVAR_ID || ephemeral_set.contains(&pk) {
                    continue;
                }
                if (is_builtin_or_sysvar(&pk) && !loaded_progs.contains(&pk))
                    || loaded_progs.contains(&pk)
                {
                    continue;
                }
                if let Some((mutation_seq, owner_bytes, lamports, data)) =
                    store.get_account_for_svm_stamped(&pk.to_bytes())
                {
                    if owner_bytes == [0u8; 32] && !data.is_empty() {
                        return InRamSvmOutcome::IncompleteState {
                            reason: format!("account {pk} missing owner/lamports metadata"),
                            missing_keys: vec![pk],
                            sim_us: el_us(),
                        };
                    }
                    let owner = Pubkey::new_from_array(owner_bytes);
                    if (owner == BPF_LOADER_UPGRADEABLE
                        && data.len() >= 36
                        && data[0..4] == 2u32.to_le_bytes())
                        || ((owner == BPF_LOADER_V2 || owner == BPF_LOADER_V1) && !data.is_empty())
                    {
                        return InRamSvmOutcome::IncompleteState {
                            reason: format!("unloaded executable program account {pk}"),
                            missing_keys: Vec::new(),
                            sim_us: el_us(),
                        };
                    }
                    if !is_builtin_or_sysvar(&owner) && !loaded_progs.contains(&owner) {
                        return InRamSvmOutcome::IncompleteState {
                            reason: format!("unloaded CPI owner program {owner}"),
                            missing_keys: Vec::new(),
                            sim_us: el_us(),
                        };
                    }
                    // Kamino KLend `flash_borrow_reserve_liquidity` calls `refresh_reserve`,
                    // which executes `clock.slot.checked_sub(reserve.last_update.slot)` and
                    // fails with `MathOverflow` whenever `Clock` lags behind the Reserve account.
                    // Verify exact 8-byte Anchor `account:Reserve` discriminator (`sha256("account:Reserve")[0..8]`)
                    // before reading `last_update.slot` at `[16..24]` and `timestamp` at `[28..32]`.
                    const KAMINO_RESERVE_DISCRIMINATOR: [u8; 8] =
                        [0x2b, 0xf2, 0xcc, 0xca, 0x1a, 0xf7, 0x3b, 0x7f];
                    if owner == KAMINO_KLEND_PROGRAM_ID
                        && data.len() >= 4912
                        && data[0..8] == KAMINO_RESERVE_DISCRIMINATOR
                    {
                        if let (Ok(s_arr), Ok(ts_arr)) = (
                            <[u8; 8]>::try_from(&data[16..24]),
                            <[u8; 4]>::try_from(&data[28..32]),
                        ) {
                            min_kamino_clock_slot =
                                min_kamino_clock_slot.max(u64::from_le_bytes(s_arr));
                            min_kamino_clock_ts =
                                min_kamino_clock_ts.max(i64::from(u32::from_le_bytes(ts_arr)));
                        }
                    }
                    let eff_lamports = if fee_payer_pk == Some(pk) {
                        lamports.max(payer_lamports_hint)
                    } else {
                        lamports
                    };
                    let stamp = (store_id, mutation_seq, eff_lamports);
                    if synced_guard.get(&pk) != Some(&stamp) {
                        updates.push((
                            pk,
                            stamp,
                            Account {
                                lamports: eff_lamports,
                                data: data.to_vec(),
                                owner,
                                executable: false,
                                rent_epoch: 0,
                            },
                        ));
                    }
                    continue;
                }

                if fee_payer_pk == Some(pk) && payer_lamports_hint > 0 {
                    let stamp = (0, 1, payer_lamports_hint);
                    if synced_guard.get(&pk) != Some(&stamp) {
                        updates.push((
                            pk,
                            stamp,
                            Account {
                                lamports: payer_lamports_hint,
                                data: Vec::new(),
                                owner: system_program::ID,
                                executable: false,
                                rent_epoch: 0,
                            },
                        ));
                    }
                    continue;
                }
                if transfer_dests.contains(&pk) {
                    // Do not pollute `svm` or `synced_accounts` with victim-only transfer destinations;
                    // `CowOverlayGuard` tracks and rolls back accounts created during victim execution.
                    if !is_victim_only {
                        let stamp = (0, 2, 1_000_000);
                        if synced_guard.get(&pk) != Some(&stamp) {
                            updates.push((
                                pk,
                                stamp,
                                Account {
                                    lamports: 1_000_000,
                                    data: Vec::new(),
                                    owner: system_program::ID,
                                    executable: false,
                                    rent_epoch: 0,
                                },
                            ));
                        }
                    }
                    continue;
                }
                if ata_targets.contains(&pk)
                    || stateless_pks.contains(&pk)
                    || verified_absent.contains(&pk)
                {
                    if !is_victim_only {
                        let stamp = (0, 3, 0);
                        if synced_guard.get(&pk) != Some(&stamp) {
                            updates.push((pk, stamp, Account::default()));
                        }
                    }
                    continue;
                }

                if missing_keys.len() < 16 {
                    missing_keys.push(pk);
                }
            }
        }

        if !missing_keys.is_empty() {
            let reason = if missing_keys.len() == 1 {
                format!("account {} absent from AccountStore", missing_keys[0])
            } else {
                format!(
                    "{} accounts absent from AccountStore (first: {})",
                    missing_keys.len(),
                    missing_keys[0]
                )
            };
            return InRamSvmOutcome::IncompleteState {
                reason,
                missing_keys,
                sim_us: el_us(),
            };
        }

        if min_kamino_clock_slot > 0 || min_kamino_clock_ts > 0 {
            match clock_override {
                Some(ref mut clk) => {
                    clk.slot = clk.slot.max(min_kamino_clock_slot);
                    clk.unix_timestamp = clk.unix_timestamp.max(min_kamino_clock_ts);
                }
                None => {
                    clock_override = Some(Clock {
                        slot: min_kamino_clock_slot.max(1),
                        unix_timestamp: min_kamino_clock_ts,
                        ..Clock::default()
                    });
                }
            }
        }

        let mut svm = self.svm.lock();
        if let Some(mut clk) = clock_override {
            clk.slot = clk.slot.max(1);
            let stamp = (clk.slot, clk.unix_timestamp, clk.epoch);
            let mut last_clk = self.last_clock.lock();
            if *last_clk != stamp {
                svm.set_sysvar(&to_svm_clock(&clk));
                *last_clk = stamp;
            }
        }
        if !alt_updates.is_empty() {
            let mut synced_alts_guard = self.synced_alts.lock();
            for (pk, alt_stamp, acc) in alt_updates {
                if let Err(e) = svm.set_account(to_svm_addr(pk), to_svm_account(&acc)) {
                    return InRamSvmOutcome::IncompleteState {
                        reason: format!("set_account(ALT {pk}) failed: {e:?}"),
                        missing_keys: Vec::new(),
                        sim_us: el_us(),
                    };
                }
                if !is_synth_inram_alt(&pk) {
                    synced_alts_guard.insert(pk, alt_stamp);
                }
            }
        }
        if !updates.is_empty() {
            let mut synced_guard = self.synced_accounts.lock();
            if synced_guard.len() > 32_768 {
                synced_guard.clear();
            }
            for (pk, stamp, acc) in updates {
                if let Err(e) = svm.set_account(to_svm_addr(pk), to_svm_account(&acc)) {
                    return InRamSvmOutcome::IncompleteState {
                        reason: format!("set_account({pk}) failed: {e:?}"),
                        missing_keys: Vec::new(),
                        sim_us: el_us(),
                    };
                }
                synced_guard.insert(pk, stamp);
            }
        }

        struct CowOverlayGuard<'a> {
            svm: &'a mut LiteSVM,
            synced_accounts: &'a Mutex<FxHashMap<Pubkey, (u64, u64, u64)>>,
            synced_alts: &'a Mutex<FxHashMap<Pubkey, (usize, Pubkey)>>,
            saved_pre_overlay: Vec<(Pubkey, Option<Account>)>,
            saved_keys: FxHashSet<Pubkey>,
        }

        impl<'a> CowOverlayGuard<'a> {
            fn new(
                svm: &'a mut LiteSVM,
                synced_accounts: &'a Mutex<FxHashMap<Pubkey, (u64, u64, u64)>>,
                synced_alts: &'a Mutex<FxHashMap<Pubkey, (usize, Pubkey)>>,
                cap: usize,
            ) -> Self {
                Self {
                    svm,
                    synced_accounts,
                    synced_alts,
                    saved_pre_overlay: Vec::with_capacity(cap),
                    saved_keys: FxHashSet::default(),
                }
            }

            #[inline]
            fn record_pre_if_unseen(&mut self, pk: Pubkey, pre_opt: Option<Account>) {
                if self.saved_keys.insert(pk) {
                    self.saved_pre_overlay.push((pk, pre_opt));
                }
            }

            fn rollback(&mut self) {
                if self.saved_pre_overlay.is_empty() {
                    return;
                }
                let mut failed_pks: Vec<Pubkey> = Vec::new();
                for (pk, pre_opt) in self.saved_pre_overlay.drain(..).rev() {
                    let restore_acc = pre_opt.unwrap_or_default();
                    if self
                        .svm
                        .set_account(to_svm_addr(pk), to_svm_account(&restore_acc))
                        .is_err()
                    {
                        failed_pks.push(pk);
                    }
                }
                self.saved_keys.clear();
                if !failed_pks.is_empty() {
                    let mut synced_guard = self.synced_accounts.lock();
                    for pk in &failed_pks {
                        synced_guard.remove(pk);
                    }
                    drop(synced_guard);
                    let mut synced_alts_guard = self.synced_alts.lock();
                    for pk in &failed_pks {
                        synced_alts_guard.remove(pk);
                    }
                }
            }
        }

        impl Drop for CowOverlayGuard<'_> {
            fn drop(&mut self) {
                self.rollback();
            }
        }

        let eff_svm_tx = match to_svm_tx(eff_tx) {
            Ok(t) => t,
            Err(reason) => {
                return InRamSvmOutcome::IncompleteState {
                    reason,
                    missing_keys: Vec::new(),
                    sim_us: el_us(),
                };
            }
        };

        let sim_result = if let Some((victim_tx, overrides)) = eff_preblock_victim {
            let victim_svm_tx = match to_svm_tx(victim_tx) {
                Ok(t) => t,
                Err(reason) => {
                    return InRamSvmOutcome::IncompleteState {
                        reason,
                        missing_keys: Vec::new(),
                        sim_us: el_us(),
                    };
                }
            };
            let mut guard = CowOverlayGuard::new(
                &mut svm,
                &self.synced_accounts,
                &self.synced_alts,
                overrides.len().saturating_add(16),
            );
            for (pk, acc) in overrides {
                let svm_pk = to_svm_addr(*pk);
                if !guard.saved_keys.contains(pk) {
                    let cur = guard.svm.get_account(&svm_pk).map(from_svm_account);
                    guard.record_pre_if_unseen(*pk, cur);
                }
                if let Err(e) = guard.svm.set_account(svm_pk, to_svm_account(acc)) {
                    guard.rollback();
                    return InRamSvmOutcome::IncompleteState {
                        reason: format!("set_account(ephemeral {pk}) failed: {e:?}"),
                        missing_keys: Vec::new(),
                        sim_us: el_us(),
                    };
                }
            }
            match guard.svm.simulate_transaction(victim_svm_tx) {
                Ok(victim_info) => {
                    for (svm_pk, post_shared) in victim_info.post_accounts {
                        let pk = from_svm_addr(svm_pk);
                        if is_builtin_or_sysvar(&pk) || loaded_progs.contains(&pk) {
                            continue;
                        }
                        let post_acc = from_svm_account(SvmAccount::from(post_shared));
                        let cur_acc = guard.svm.get_account(&svm_pk).map(from_svm_account);
                        let unchanged = cur_acc
                            .as_ref()
                            .map_or(post_acc == Account::default(), |c| *c == post_acc);
                        if unchanged {
                            continue;
                        }
                        if !guard.saved_keys.contains(&pk) {
                            guard.record_pre_if_unseen(pk, cur_acc);
                        }
                        let _ = guard.svm.set_account(svm_pk, to_svm_account(&post_acc));
                    }
                }
                Err(failed) => {
                    guard.rollback();
                    return InRamSvmOutcome::RuntimeError {
                        err: format!("preblock_victim_reverted: {:?}", failed.err),
                        sim_us: el_us(),
                    };
                }
            }
            let res = guard.svm.simulate_transaction(eff_svm_tx);
            guard.rollback();
            res
        } else {
            svm.simulate_transaction(eff_svm_tx)
        };

        match sim_result {
            Ok(info) => {
                let units_consumed = info.meta.compute_units_consumed;
                if cu_limit > 0 && units_consumed > cu_limit {
                    InRamSvmOutcome::RuntimeError {
                        err: format!("CU exceeded: {units_consumed} > {cu_limit}"),
                        sim_us: el_us(),
                    }
                } else {
                    InRamSvmOutcome::Ok {
                        units_consumed,
                        sim_us: el_us(),
                    }
                }
            }
            Err(failed) => InRamSvmOutcome::RuntimeError {
                err: format!("{:?}", failed.err),
                sim_us: el_us(),
            },
        }
    }
}

async fn fetch_program_elf_rpc(
    client: &reqwest::Client,
    rpc_url: &str,
    program_id: Pubkey,
) -> Result<(Vec<u8>, usize)> {
    let prog_data = fetch_account_bytes_rpc(client, rpc_url, &program_id.to_string()).await?;
    // UpgradeableLoaderState::Program { programdata_address: Pubkey } =>
    // 4-byte discriminant `2u32.to_le_bytes()` + 32-byte `programdata_address`.
    if prog_data.0 == BPF_LOADER_UPGRADEABLE.to_bytes()
        && prog_data.1.len() >= 36
        && prog_data.1[0..4] == 2u32.to_le_bytes()
    {
        let pd_bytes: [u8; 32] = prog_data.1[4..36]
            .try_into()
            .context("invalid programdata pubkey")?;
        let pd_pk = Pubkey::new_from_array(pd_bytes);
        let (_, pd_raw) = fetch_account_bytes_rpc(client, rpc_url, &pd_pk.to_string()).await?;
        // ProgramData header is 45 bytes: 4B enum(3) + 8B slot + 1B Option tag + 32B authority
        anyhow::ensure!(
            pd_raw.len() > 45 && pd_raw[0..4] == 3u32.to_le_bytes(),
            "unexpected ProgramData header for {program_id}"
        );
        let total_loaded = prog_data.1.len().saturating_add(pd_raw.len());
        return Ok((pd_raw[45..].to_vec(), total_loaded));
    }
    // Non-upgradeable BPF loader v2 program account holds the ELF directly.
    let total_loaded = prog_data.1.len();
    Ok((prog_data.1, total_loaded))
}

async fn fetch_account_bytes_rpc(
    client: &reqwest::Client,
    rpc_url: &str,
    pubkey_b58: &str,
) -> Result<([u8; 32], Vec<u8>)> {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getAccountInfo",
        "params": [pubkey_b58, { "encoding": "base64", "commitment": "confirmed" }]
    });
    let resp: serde_json::Value = client
        .post(rpc_url)
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let val = resp
        .get("result")
        .and_then(|r| r.get("value"))
        .filter(|v| !v.is_null())
        .with_context(|| format!("account {pubkey_b58} not found on RPC"))?;
    let owner_str = val
        .get("owner")
        .and_then(|o| o.as_str())
        .context("missing owner")?;
    let owner_pk: Pubkey = owner_str.parse()?;
    let data_b64 = val
        .get("data")
        .and_then(|d| d.as_array())
        .and_then(|arr| arr.first())
        .and_then(|s| s.as_str())
        .context("missing base64 data")?;
    let data = B64.decode(data_b64)?;
    Ok((owner_pk.to_bytes(), data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::{
        hash::Hash,
        message::{v0::Message as V0Message, VersionedMessage},
        signature::{keypair::keypair_from_seed, Signer},
        system_instruction,
        transaction::VersionedTransaction,
    };

    fn deterministic_kp(seed_byte: u8) -> solana_sdk::signature::Keypair {
        keypair_from_seed(&[seed_byte; 32]).expect("deterministic 32B seed")
    }

    #[test]
    fn simulates_v0_transfer_ok_in_ram_under_5ms() {
        let sim = InRamSvmSimulator::new_empty();
        let payer = deterministic_kp(1);
        let recipient = deterministic_kp(2).pubkey();
        let mut store = AccountStore::new();
        let sys_owner = solana_sdk::system_program::ID.to_bytes();
        store.upsert_with_full_meta(
            payer.pubkey().to_bytes(),
            100,
            1,
            None,
            sys_owner,
            1_000_000_000,
            &[],
        );
        store.upsert_with_full_meta(recipient.to_bytes(), 100, 1, None, sys_owner, 0, &[]);

        let ix = system_instruction::transfer(&payer.pubkey(), &recipient, 10_000_000);
        let msg = V0Message::try_compile(&payer.pubkey(), &[ix], &[], Hash::new_unique())
            .expect("v0 compile");
        let tx =
            VersionedTransaction::try_new(VersionedMessage::V0(msg), &[&payer]).expect("sign");

        let out = sim.simulate_v0_from_store(&tx, &store, &[], 200_000);
        match out {
            InRamSvmOutcome::Ok {
                units_consumed,
                sim_us,
            } => {
                assert!(units_consumed > 0 && units_consumed <= 5_000);
                // First cold invocation may allocate internal SVM structures, should still be fast.
                assert!(sim_us < 100_000, "unexpectedly slow: {sim_us} us");
            }
            other => panic!("expected Ok, got {other:?}"),
        }

        // Warm call must finish well below 5 ms (5_000 us).
        let warm = sim.simulate_v0_from_store(&tx, &store, &[], 200_000);
        match warm {
            InRamSvmOutcome::Ok { sim_us, .. } => {
                assert!(sim_us < 5_000, "warm in-RAM sim took {sim_us} us");
            }
            other => panic!("expected Ok on warm run, got {other:?}"),
        }
    }

    #[test]
    fn rejects_insufficient_funds_as_runtime_error() {
        let sim = InRamSvmSimulator::new_empty();
        let payer = deterministic_kp(3);
        let recipient = deterministic_kp(4).pubkey();
        let mut store = AccountStore::new();
        let sys_owner = solana_sdk::system_program::ID.to_bytes();
        store.upsert_with_full_meta(
            payer.pubkey().to_bytes(),
            100,
            1,
            None,
            sys_owner,
            100_000, // far less than 1 SOL transfer
            &[],
        );
        store.upsert_with_full_meta(recipient.to_bytes(), 100, 1, None, sys_owner, 0, &[]);

        let ix = system_instruction::transfer(&payer.pubkey(), &recipient, 1_000_000_000);
        let msg = V0Message::try_compile(&payer.pubkey(), &[ix], &[], Hash::new_unique())
            .expect("v0 compile");
        let tx =
            VersionedTransaction::try_new(VersionedMessage::V0(msg), &[&payer]).expect("sign");

        let out = sim.simulate_v0_from_store(&tx, &store, &[], 200_000);
        assert!(
            matches!(out, InRamSvmOutcome::RuntimeError { .. }),
            "expected RuntimeError, got {out:?}"
        );
    }

    #[test]
    fn returns_incomplete_state_when_program_not_loaded() {
        let sim = InRamSvmSimulator::new_empty();
        let payer = deterministic_kp(5);
        let fake_prog = Pubkey::new_unique();
        let mut store = AccountStore::new();
        let sys_owner = solana_sdk::system_program::ID.to_bytes();
        store.upsert_with_full_meta(
            payer.pubkey().to_bytes(),
            100,
            1,
            None,
            sys_owner,
            1_000_000_000,
            &[],
        );

        let ix = solana_sdk::instruction::Instruction {
            program_id: fake_prog,
            accounts: vec![],
            data: vec![1, 2, 3],
        };
        let msg = V0Message::try_compile(&payer.pubkey(), &[ix], &[], Hash::new_unique())
            .expect("v0 compile");
        let tx =
            VersionedTransaction::try_new(VersionedMessage::V0(msg), &[&payer]).expect("sign");

        let out = sim.simulate_v0_from_store(&tx, &store, &[], 200_000);
        match out {
            InRamSvmOutcome::IncompleteState { reason, .. } => {
                assert!(reason.contains("unloaded program"));
            }
            other => panic!("expected IncompleteState, got {other:?}"),
        }
    }

    #[test]
    fn v36_stateless_pda_verified_absent_and_sysvar_clock_injection() {
        let sim = InRamSvmSimulator::new_empty();
        let payer = deterministic_kp(7);
        let stateless_pda = Pubkey::new_unique();
        let absent_pk = Pubkey::new_unique();
        sim.register_stateless_pda(stateless_pda);
        let mut absent_set = FxHashSet::default();
        absent_set.insert(absent_pk);
        sim.sync_verified_absent_set(&absent_set);

        let mut store = AccountStore::new();
        let mut clock_bytes = vec![0u8; 40];
        clock_bytes[0..8].copy_from_slice(&500_000_000u64.to_le_bytes());
        clock_bytes[32..40].copy_from_slice(&1_797_167_000i64.to_le_bytes());
        store.upsert_with_full_meta(
            CLOCK_SYSVAR_ID.to_bytes(),
            500_000_000,
            1,
            None,
            solana_sdk::sysvar::ID.to_bytes(),
            1,
            &clock_bytes,
        );

        // Simple memo-like system transfer referencing payer (via payer_lamports_hint) + stateless + absent accounts
        let dest = Pubkey::new_unique();
        let ix = solana_sdk::system_instruction::transfer(&payer.pubkey(), &dest, 10_000);
        let msg = V0Message::try_compile(&payer.pubkey(), &[ix], &[], Hash::new_unique())
            .expect("v0 compile");
        let tx =
            VersionedTransaction::try_new(VersionedMessage::V0(msg), &[&payer]).expect("sign");

        let out = sim.simulate_v0_from_store_with_payer_lamports(
            &tx,
            &store,
            &[],
            200_000,
            500_000_000,
        );
        assert!(
            matches!(out, InRamSvmOutcome::Ok { .. }),
            "expected Ok with payer_lamports_hint + SysvarClock, got {out:?}"
        );
    }

    #[test]
    fn invalid_elf_is_not_inserted_into_loaded_programs() {
        let sim = InRamSvmSimulator::new_empty();
        let pid = Pubkey::new_unique();
        assert!(!sim.load_program_elf(pid, b"not-an-elf"));
        assert!(!sim.has_program(&pid));
        assert_eq!(sim.loaded_program_count(), 0);

        // Passing header magic + >= 64B still fails LiteSVM ELF parsing via `set_account`.
        let mut corrupt_elf = vec![0u8; 128];
        corrupt_elf[..4].copy_from_slice(b"\x7fELF");
        assert!(!sim.load_program_elf(pid, &corrupt_elf));
        assert!(!sim.has_program(&pid));
        assert_eq!(sim.loaded_program_count(), 0);
        // Ensure failed upgradeable deployment did not leave a stray ProgramData account behind.
        let (pd_pk, _) = Pubkey::find_program_address(&[pid.as_ref()], &bpf_loader_upgradeable::id());
        assert!(
            sim.svm
                .lock()
                .get_account(&to_svm_addr(pd_pk))
                .is_none_or(|a| a.data.is_empty()),
            "stray ProgramData account must be cleared on ELF rejection"
        );
    }

    #[test]
    fn boot_ready_flag_toggles_cleanly() {
        let sim = InRamSvmSimulator::new_empty();
        assert!(sim.is_boot_ready());
        sim.set_boot_ready(false);
        assert!(!sim.is_boot_ready());
        sim.set_boot_ready(true);
        assert!(sim.is_boot_ready());
    }

    #[test]
    fn load_program_elf_from_path_fails_closed_on_missing_or_invalid_file() {
        let sim = InRamSvmSimulator::new_empty();
        let pid = Pubkey::new_unique();
        let missing = std::env::temp_dir().join("arb_svm_sim_missing_router_test.so");
        let _ = std::fs::remove_file(&missing);
        assert!(sim.load_program_elf_from_path(pid, &missing).is_err());

        let bad_file = std::env::temp_dir().join("arb_svm_sim_bad_router_test.so");
        std::fs::write(&bad_file, b"not-an-elf-binary").unwrap();
        let res = sim.load_program_elf_from_path(pid, &bad_file);
        let _ = std::fs::remove_file(&bad_file);
        assert!(res.is_err());
        assert!(!sim.has_program(&pid));
    }

    #[test]
    fn v0_with_alt_succeeds_without_sysvar_clock_in_store() {
        let sim = InRamSvmSimulator::new_empty();
        let payer = deterministic_kp(9);
        let recipient = deterministic_kp(10).pubkey();
        let mut store = AccountStore::new();
        let sys_owner = solana_sdk::system_program::ID.to_bytes();
        store.upsert_with_full_meta(
            payer.pubkey().to_bytes(),
            100,
            1,
            None,
            sys_owner,
            1_000_000_000,
            &[],
        );
        store.upsert_with_full_meta(recipient.to_bytes(), 100, 1, None, sys_owner, 0, &[]);

        let alt = AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: vec![recipient],
        };
        let ix = system_instruction::transfer(&payer.pubkey(), &recipient, 10_000_000);
        let msg = V0Message::try_compile(
            &payer.pubkey(),
            &[ix],
            std::slice::from_ref(&alt),
            Hash::new_unique(),
        )
        .expect("v0+alt compile");
        assert!(
            !msg.address_table_lookups.is_empty(),
            "test requires ALT lookup compression"
        );
        let tx =
            VersionedTransaction::try_new(VersionedMessage::V0(msg), &[&payer]).expect("sign");

        let out = sim.simulate_v0_from_store(&tx, &store, &[alt], 200_000);
        assert!(
            matches!(out, InRamSvmOutcome::Ok { .. }),
            "expected Ok on V0+ALT without SysvarClock in store, got {out:?}"
        );
    }

    #[test]
    fn unloaded_upgradeable_program_account_returns_incomplete_state_not_runtime_error() {
        let sim = InRamSvmSimulator::new_empty();
        let payer = deterministic_kp(11);
        let router_id = Pubkey::new_unique();
        let unpreloaded_dex = Pubkey::new_unique();
        let progdata_pk = Pubkey::new_unique();
        let mut store = AccountStore::new();
        let sys_owner = solana_sdk::system_program::ID.to_bytes();
        store.upsert_with_full_meta(
            payer.pubkey().to_bytes(),
            100,
            1,
            None,
            sys_owner,
            1_000_000_000,
            &[],
        );
        let mut router_elf = vec![0u8; 64];
        router_elf[..4].copy_from_slice(&2u32.to_le_bytes());
        router_elf[4..36].copy_from_slice(&progdata_pk.to_bytes());
        // Simulate an unloaded UpgradeableLoaderState::Program account (discriminant = 2) cached in AccountStore.
        store.upsert_with_full_meta(
            unpreloaded_dex.to_bytes(),
            100,
            1,
            None,
            BPF_LOADER_UPGRADEABLE.to_bytes(),
            1_000_000,
            &router_elf[..36],
        );
        // Reference `unpreloaded_dex` in a dummy CPI/helper account slot while `router_id` is loaded
        // or as an instruction program account: either way must map to IncompleteState, never RuntimeError.
        let mut prog_elf = Vec::new();
        prog_elf.extend_from_slice(b"\x7fELF");
        // Empty sim without `router_id` loaded also returns IncompleteState, so test directly with `unpreloaded_dex`
        // as an account read by a simple System/ComputeBudget tx where `unpreloaded_dex` sits in the store!
        let _ = router_id;
        let ix = solana_sdk::instruction::Instruction {
            program_id: solana_sdk::pubkey!("MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr"),
            accounts: vec![solana_sdk::instruction::AccountMeta::new_readonly(
                unpreloaded_dex,
                false,
            )],
            data: b"hi".to_vec(),
        };
        let msg = V0Message::try_compile(&payer.pubkey(), &[ix], &[], Hash::new_unique()).unwrap();
        let tx = VersionedTransaction::try_new(VersionedMessage::V0(msg), &[&payer]).unwrap();
        let out = sim.simulate_v0_from_store(&tx, &store, &[], 200_000);
        assert!(
            matches!(out, InRamSvmOutcome::IncompleteState { .. }),
            "unloaded UpgradeableLoaderState::Program in AccountStore must yield IncompleteState, got {out:?}"
        );
    }

    #[test]
    fn stage2a_cu_projection_matches_forensic_kamino_and_own_wsol_regimes() {
        // 1) Forensic Kamino + 2 SPL DEXes (`2PWoeqNK`: litesvm=211_600, mainnet=162_398, 7 Tokenkeg CPIs)
        let (est_kamino, out_kamino) = project_mainnet_cu_limit(211_600, (7, 0), true);
        assert_eq!(est_kamino, 176_600);
        // Must land strictly inside [+5%, +18%] above Mainnet 162_398 CU!
        assert!(
            out_kamino >= 170_518 && out_kamino <= 191_630,
            "Kamino SPL projected CU {out_kamino} outside [+5%, +18%] of 162_398"
        );

        // 2) Forensic Kamino + PumpSwap/MeteoraDLMM Token-2022 (`2aisvRMJ`: litesvm=222_828, mainnet=173_623, 7 Tokenkeg CPIs)
        let (_est_t22, out_t22) = project_mainnet_cu_limit(222_828, (7, 0), true);
        assert!(
            out_t22 >= 182_304 && out_t22 <= 204_875,
            "Kamino T22 projected CU {out_t22} outside [+5%, +18%] of 173_623"
        );

        // 3) Own-WSOL + Token-2022 2-hop (0 Kamino, 2 Tokenkeg CPIs: litesvm=108_224, real mainnet=98_000)
        //    A naive flat -45_000 offset would under-allocate (<98_000); structural offset lands at +10.2%!
        let (est_own, out_own) = project_mainnet_cu_limit(108_224, (2, 0), true);
        assert_eq!(est_own, 98_224);
        assert!(
            out_own >= 102_900 && out_own <= 115_640,
            "Own-WSOL T22 projected CU {out_own} outside [+5%, +18%] of 98_000"
        );

        // 4) Direct Mainnet `p-token` loaded (`uses_legacy_bundled_tokenkeg == false`): 0 offset, +10% safety
        let (est_native, out_native) = project_mainnet_cu_limit(162_400, (7, 1), false);
        assert_eq!(est_native, 162_400);
        assert_eq!(out_native, 178_640);
    }

    #[test]
    fn incomplete_state_collects_all_missing_keys_and_400k_cap_overrides_tight_tx_cu_ix() {
        let sim = InRamSvmSimulator::new_empty();
        assert!(sim.uses_legacy_bundled_tokenkeg());
        let payer = deterministic_kp(21);
        let missing_a = Pubkey::new_unique();
        let missing_b = Pubkey::new_unique();
        let mut store = AccountStore::new();
        let sys_owner = solana_sdk::system_program::ID.to_bytes();
        store.upsert_with_full_meta(
            payer.pubkey().to_bytes(),
            100,
            1,
            None,
            sys_owner,
            1_000_000_000,
            &[],
        );

        let memo_ix = solana_sdk::instruction::Instruction {
            program_id: solana_sdk::pubkey!("MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr"),
            accounts: vec![solana_sdk::instruction::AccountMeta::new_readonly(
                payer.pubkey(),
                true,
            )],
            data: b"stage2a_cu_probe".to_vec(),
        };
        // Even if ix[0] requests SetComputeUnitLimit(100) (far below Memo CU ~20k)
        // AND the V0 transaction carries a placeholder Signature::default() (defer_swqos_sign=true),
        // Stage-1 measurement cap (400_000) + sigverify=false measures true CU cleanly!
        let mut tight_cu_ix =
            solana_sdk::compute_budget::ComputeBudgetInstruction::set_compute_unit_limit(100);
        tight_cu_ix.accounts.push(
            solana_sdk::instruction::AccountMeta::new_readonly(missing_a, false),
        );
        tight_cu_ix.accounts.push(
            solana_sdk::instruction::AccountMeta::new_readonly(missing_b, false),
        );
        let msg = V0Message::try_compile(
            &payer.pubkey(),
            &[tight_cu_ix, memo_ix],
            &[],
            Hash::new_unique(),
        )
        .unwrap();
        let tx = VersionedTransaction {
            signatures: vec![solana_sdk::signature::Signature::default()],
            message: VersionedMessage::V0(msg),
        };

        match sim.simulate_v0_from_store(&tx, &store, &[], SIM_MEASURE_CU_CAP) {
            InRamSvmOutcome::IncompleteState { missing_keys, .. } => {
                assert_eq!(missing_keys, vec![missing_a, missing_b]);
            }
            other => panic!("expected IncompleteState with both missing keys, got {other:?}"),
        }

        // Now backfill both missing accounts and confirm Stage-1 400k cap measures Memo cleanly despite ix[0]=100 CU!
        store.upsert_with_full_meta(missing_a.to_bytes(), 100, 1, None, sys_owner, 1, &[]);
        store.upsert_with_full_meta(missing_b.to_bytes(), 100, 1, None, sys_owner, 1, &[]);
        match sim.simulate_v0_from_store(&tx, &store, &[], SIM_MEASURE_CU_CAP) {
            InRamSvmOutcome::Ok { units_consumed, .. } => {
                assert!(units_consumed > 100, "Memo must consume > 100 CU: {units_consumed}");
            }
            other => panic!("expected Ok under SIM_MEASURE_CU_CAP, got {other:?}"),
        }
    }

    #[test]
    fn clock_slot_updates_even_at_identical_unix_timestamp() {
        let sim = InRamSvmSimulator::new_empty();
        let payer = deterministic_kp(31);
        let recipient = deterministic_kp(32).pubkey();
        let mut store = AccountStore::new();
        let sys_owner = solana_sdk::system_program::ID.to_bytes();
        store.upsert_with_full_meta(payer.pubkey().to_bytes(), 100, 1, None, sys_owner, 1_000_000_000, &[]);
        store.upsert_with_full_meta(recipient.to_bytes(), 100, 1, None, sys_owner, 0, &[]);

        let write_clock = |st: &mut AccountStore, slot: u64, uts: i64| {
            let mut clk = vec![0u8; 40];
            clk[0..8].copy_from_slice(&slot.to_le_bytes());
            clk[32..40].copy_from_slice(&uts.to_le_bytes());
            st.upsert_with_full_meta(
                CLOCK_SYSVAR_ID.to_bytes(),
                slot,
                slot,
                None,
                solana_sdk::sysvar::ID.to_bytes(),
                1,
                &clk,
            );
        };
        let ix = system_instruction::transfer(&payer.pubkey(), &recipient, 1_000_000);
        let msg = V0Message::try_compile(&payer.pubkey(), &[ix], &[], Hash::new_unique()).unwrap();
        let tx = VersionedTransaction::try_new(VersionedMessage::V0(msg), &[&payer]).unwrap();

        write_clock(&mut store, 482_417_000, 1_797_200_000);
        assert!(matches!(
            sim.simulate_v0_from_store(&tx, &store, &[], SIM_MEASURE_CU_CAP),
            InRamSvmOutcome::Ok { .. }
        ));
        assert_eq!(*sim.last_clock.lock(), (482_417_000, 1_797_200_000, 0));

        // Same `unix_timestamp`, next slot -> `Clock.slot` MUST advance in LiteSVM!
        write_clock(&mut store, 482_417_001, 1_797_200_000);
        assert!(matches!(
            sim.simulate_v0_from_store(&tx, &store, &[], SIM_MEASURE_CU_CAP),
            InRamSvmOutcome::Ok { .. }
        ));
        assert_eq!(*sim.last_clock.lock(), (482_417_001, 1_797_200_000, 0));
    }

    #[test]
    fn preblock_cow_overlay_exposes_victim_post_state_and_rolls_back_cleanly() {
        let sim = InRamSvmSimulator::new_empty();
        let victim_payer = SYNTH_PREBLOCK_VICTIM_PK;
        let our_payer = deterministic_kp(41);
        let shared_acct = deterministic_kp(42).pubkey();
        let mut store = AccountStore::new();
        let sys_owner = solana_sdk::system_program::ID.to_bytes();
        // Store holds 0 lamports for `shared_acct` initially, and `our_payer` starts at 100k.
        store.upsert_with_full_meta(our_payer.pubkey().to_bytes(), 100, 1, None, sys_owner, 500_000, &[]);
        store.upsert_with_full_meta(shared_acct.to_bytes(), 100, 1, None, sys_owner, 0, &[]);

        // Victim funds `shared_acct` with 2_000_000 lamports (`ephemeral_overrides` gives victim SOL).
        let v_ix = system_instruction::transfer(&victim_payer, &shared_acct, 2_000_000);
        let v_msg = V0Message::try_compile(&victim_payer, &[v_ix], &[], Hash::new_unique()).unwrap();
        let victim_tx = VersionedTransaction {
            signatures: vec![solana_sdk::signature::Signature::default()],
            message: VersionedMessage::V0(v_msg),
        };
        let overrides = vec![(
            victim_payer,
            Account {
                lamports: 10_000_000,
                data: Vec::new(),
                owner: solana_sdk::system_program::ID,
                executable: false,
                rent_epoch: 0,
            },
        )];

        // Test transaction verifying rollback: `our_payer` pays `shared_acct`, while `victim_tx` funded it.
        // Better: `victim_tx` sends from `victim_payer` -> `our_payer.pubkey()`!
        // Because `store` only has 1_000_000 lamports on `our_payer`, transferring 2_500_000 from `our_payer`
        // SUCCEEDS ONLY when CoW overlay exposes `victim_tx` post-accounts, then FAILS once rolled back!
        let v_fund_ix = system_instruction::transfer(&victim_payer, &our_payer.pubkey(), 2_000_000);
        let v_fund_msg =
            V0Message::try_compile(&victim_payer, &[v_fund_ix], &[], Hash::new_unique()).unwrap();
        let v_fund_tx = VersionedTransaction {
            signatures: vec![solana_sdk::signature::Signature::default()],
            message: VersionedMessage::V0(v_fund_msg),
        };
        let _ = victim_tx;

        let our_ix = system_instruction::transfer(&our_payer.pubkey(), &shared_acct, 1_500_000);
        let our_msg =
            V0Message::try_compile(&our_payer.pubkey(), &[our_ix], &[], Hash::new_unique()).unwrap();
        let our_tx =
            VersionedTransaction::try_new(VersionedMessage::V0(our_msg), &[&our_payer]).unwrap();

        // 1. Without victim overlay (payer hint = 500_000): insufficient funds.
        assert!(matches!(
            sim.simulate_v0_from_store_with_payer_lamports(&our_tx, &store, &[], SIM_MEASURE_CU_CAP, 500_000),
            InRamSvmOutcome::RuntimeError { .. }
        ));

        // 2. With CoW victim overlay funding `our_payer` (+2_000_000 L): MUST PASS!
        assert!(matches!(
            sim.simulate_v0_with_preblock_victim_from_store(
                &v_fund_tx,
                &overrides,
                &our_tx,
                &store,
                &[],
                SIM_MEASURE_CU_CAP,
                500_000,
            ),
            InRamSvmOutcome::Ok { .. }
        ));

        // 3. Immediately afterward, normal simulation MUST roll back and revert again!
        assert!(matches!(
            sim.simulate_v0_from_store_with_payer_lamports(&our_tx, &store, &[], SIM_MEASURE_CU_CAP, 500_000),
            InRamSvmOutcome::RuntimeError { .. }
        ));
        assert!(sim
            .svm
            .lock()
            .get_account(&to_svm_addr(victim_payer))
            .is_none_or(|a| a.lamports == 0));
    }

    #[test]
    fn load_program_elf_gracefully_rejects_corrupt_sbpfv3_header_and_loads_real_sbpfv3_when_present() {
        let sim = InRamSvmSimulator::new_empty();
        let pid = Pubkey::new_unique();
        // Truncated/corrupt 64B ELF with SBPFv3 flags must still fail closed cleanly.
        let mut fake_elf = vec![0u8; 64];
        fake_elf[0..4].copy_from_slice(b"\x7fELF");
        fake_elf[18..20].copy_from_slice(&0xf7u16.to_le_bytes()); // EM_BPF
        fake_elf[48..52].copy_from_slice(&3u32.to_le_bytes()); // SBPFv3
        fake_elf[56..58].copy_from_slice(&3u16.to_le_bytes()); // e_phnum = 3
        assert!(!sim.load_program_elf(pid, &fake_elf));
        assert!(!sim.has_program(&pid));

        // When real Mainnet SBPFv3 ELFs exist on the Linux host, verify litesvm 0.18.5 loads them natively!
        for (label, prog_str, path_str) in [
            (
                "MeteoraDLMM_SBPFv3",
                "LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo",
                "/var/lib/solana-arb/programs/LBUZKhRxPF3XUpBCjp4YzTKgLccjZhTSDM9YuVaPwxo.so",
            ),
            (
                "PinocchioRouter_SBPFv3",
                "8aMe8dqx9yaikk6TfJwg26UQxw7HkNNuD8gP3xjMn3Po",
                "/var/lib/solana-arb/programs/arb_pinocchio_router_mainnet_v3.so",
            ),
        ] {
            let p = Path::new(path_str);
            if p.is_file() {
                let real_pid = Pubkey::from_str_const(prog_str);
                let sha = sim
                    .load_program_elf_from_path(real_pid, p)
                    .unwrap_or_else(|e| panic!("{label} SBPFv3 ELF failed to load in litesvm 0.18.5: {e}"));
                assert!(!sha.is_empty());
                assert!(sim.has_program(&real_pid), "{label} must be registered as loaded");
            }
        }
    }

    #[test]
    fn preblock_cow_rollback_zero_evictions_exact_bytes_mutation_seq_and_new_account() {
        let sim = InRamSvmSimulator::new_empty();
        let victim_payer = SYNTH_PREBLOCK_VICTIM_PK;
        let our_payer = deterministic_kp(51);
        let shared_acct = deterministic_kp(52).pubkey();
        let newly_created = deterministic_kp(53).pubkey();
        let mut store = AccountStore::new();
        let sys_owner = solana_sdk::system_program::ID.to_bytes();
        store.upsert_with_full_meta(our_payer.pubkey().to_bytes(), 100, 1, None, sys_owner, 500_000, &[]);
        store.upsert_with_full_meta(shared_acct.to_bytes(), 100, 1, None, sys_owner, 1_234_567, &[]);

        // Seed `synced_accounts` with a normal run first.
        let noop_ix = system_instruction::transfer(&our_payer.pubkey(), &shared_acct, 1);
        let noop_msg =
            V0Message::try_compile(&our_payer.pubkey(), &[noop_ix], &[], Hash::new_unique()).unwrap();
        let noop_tx =
            VersionedTransaction::try_new(VersionedMessage::V0(noop_msg), &[&our_payer]).unwrap();
        assert!(matches!(
            sim.simulate_v0_from_store_with_payer_lamports(&noop_tx, &store, &[], SIM_MEASURE_CU_CAP, 500_000),
            InRamSvmOutcome::Ok { .. }
        ));
        let pre_synced_len = sim.synced_accounts.lock().len();
        let pre_shared_stamp = sim.synced_accounts.lock().get(&shared_acct).copied();
        assert!(pre_synced_len >= 2 && pre_shared_stamp.is_some());

        // Victim modifies `shared_acct` AND creates `newly_created` (previously absent).
        let v_ixs = vec![
            system_instruction::transfer(&victim_payer, &shared_acct, 999_999),
            system_instruction::transfer(&victim_payer, &newly_created, 2_000_000),
        ];
        let v_msg = V0Message::try_compile(&victim_payer, &v_ixs, &[], Hash::new_unique()).unwrap();
        let v_tx = VersionedTransaction {
            signatures: vec![solana_sdk::signature::Signature::default()],
            message: VersionedMessage::V0(v_msg),
        };
        let overrides = vec![(
            victim_payer,
            Account {
                lamports: 10_000_000,
                data: Vec::new(),
                owner: solana_sdk::system_program::ID,
                executable: false,
                rent_epoch: 0,
            },
        )];
        assert!(matches!(
            sim.simulate_v0_with_preblock_victim_from_store(
                &v_tx,
                &overrides,
                &noop_tx,
                &store,
                &[],
                SIM_MEASURE_CU_CAP,
                500_000,
            ),
            InRamSvmOutcome::Ok { .. }
        ));

        // 0 evictions in `synced_accounts` and exact restored state!
        assert_eq!(sim.synced_accounts.lock().len(), pre_synced_len);
        assert_eq!(sim.synced_accounts.lock().get(&shared_acct).copied(), pre_shared_stamp);
        assert_eq!(
            sim.svm
                .lock()
                .get_account(&to_svm_addr(shared_acct))
                .map(|a| a.lamports),
            Some(1_234_567)
        );
        assert_eq!(
            sim.svm
                .lock()
                .get_account(&to_svm_addr(newly_created))
                .map(from_svm_account)
                .unwrap_or_default(),
            Account::default()
        );
        assert_eq!(
            sim.svm
                .lock()
                .get_account(&to_svm_addr(victim_payer))
                .map(from_svm_account)
                .unwrap_or_default(),
            Account::default()
        );

        // Subsequent AccountStore mutation_seq update propagates properly.
        store.upsert_with_full_meta(shared_acct.to_bytes(), 101, 2, None, sys_owner, 7_777_777, &[]);
        assert!(matches!(
            sim.simulate_v0_from_store_with_payer_lamports(&noop_tx, &store, &[], SIM_MEASURE_CU_CAP, 500_000),
            InRamSvmOutcome::Ok { .. }
        ));
        assert_eq!(
            sim.svm
                .lock()
                .get_account(&to_svm_addr(shared_acct))
                .map(|a| a.lamports),
            Some(7_777_777)
        );

        // Reverting victim_tx rolls back overrides with 0 evictions.
        let bad_v_ix = system_instruction::transfer(&victim_payer, &shared_acct, 50_000_000);
        let bad_v_msg =
            V0Message::try_compile(&victim_payer, &[bad_v_ix], &[], Hash::new_unique()).unwrap();
        let bad_v_tx = VersionedTransaction {
            signatures: vec![solana_sdk::signature::Signature::default()],
            message: VersionedMessage::V0(bad_v_msg),
        };
        let pre_revert_stamp = sim.synced_accounts.lock().get(&shared_acct).copied();
        assert!(matches!(
            sim.simulate_v0_with_preblock_victim_from_store(
                &bad_v_tx,
                &overrides,
                &noop_tx,
                &store,
                &[],
                SIM_MEASURE_CU_CAP,
                500_000,
            ),
            InRamSvmOutcome::RuntimeError { ref err, .. } if err.contains("preblock_victim_reverted")
        ));
        assert_eq!(sim.synced_accounts.lock().get(&shared_acct).copied(), pre_revert_stamp);
        assert_eq!(
            sim.svm
                .lock()
                .get_account(&to_svm_addr(victim_payer))
                .map(from_svm_account)
                .unwrap_or_default(),
            Account::default()
        );
        assert_eq!(
            sim.svm
                .lock()
                .get_account(&to_svm_addr(shared_acct))
                .map(|a| a.lamports),
            Some(7_777_777)
        );
    }

    #[test]
    fn litesvm_accepts_oversized_v0_twin_gt_1232_bytes_in_ram() {
        use solana_sdk::{
            compute_budget::ComputeBudgetInstruction,
            hash::Hash,
            message::{v0::Message as V0Message, VersionedMessage},
            system_instruction,
        };

        let sim = InRamSvmSimulator::new_empty();
        let mut store = AccountStore::with_max_slot_lag(2);
        let payer = Pubkey::new_unique();

        // Build a 0-ALT `v0` transaction referencing 45 unique static accounts (> 38 LiteSVM
        // FILTER_SIZE and > 1,232 B v0 UDP packet cap, while staying <= 64 account locks):
        // payer + 42 distinct transfer destinations + ComputeBudget + SystemProgram.
        let mut ixs = Vec::with_capacity(45);
        ixs.push(ComputeBudgetInstruction::set_compute_unit_limit(200_000));
        ixs.push(ComputeBudgetInstruction::set_compute_unit_price(10_000));
        ixs.push(ComputeBudgetInstruction::set_loaded_accounts_data_size_limit(512 * 1024));
        for _ in 0..42 {
            let dest = Pubkey::new_unique();
            store.track(dest.to_bytes());
            store.upsert_with_full_meta(
                dest.to_bytes(),
                100,
                1,
                None,
                solana_sdk::system_program::ID.to_bytes(),
                1_000_000,
                &[],
            );
            ixs.push(system_instruction::transfer(&payer, &dest, 1_000));
        }
        store.advance_watermark(100);

        let msg = V0Message::try_compile(&payer, &ixs, &[], Hash::new_unique()).unwrap();
        assert!(
            msg.account_keys.len() > LITESVM_MAX_STATIC_KEYS,
            "test must exercise synthetic ALT compression (> 38 static keys), got {}",
            msg.account_keys.len()
        );
        let oversized_vtx = VersionedTransaction {
            signatures: vec![solana_sdk::signature::Signature::default()],
            message: VersionedMessage::V0(msg),
        };
        let serialized_len = bincode::serialize(&oversized_vtx).unwrap().len();
        assert!(
            serialized_len > 1_232,
            "ephemeral v0 twin must strictly exceed 1,232 B, got {serialized_len} B"
        );

        let outcome = sim.simulate_v0_from_store_with_payer_lamports(
            &oversized_vtx,
            &store,
            &[],
            SIM_MEASURE_CU_CAP,
            10_000_000,
        );
        assert!(
            matches!(outcome, InRamSvmOutcome::Ok { units_consumed, .. } if units_consumed > 0),
            "litesvm 0.6.1 must execute oversized (>1232 B) v0 twin in RAM without panic/wire-size rejection, got: {outcome:?}"
        );
        assert!(
            !sim.synced_alts.lock().contains_key(&SYNTH_INRAM_ALT_PK),
            "synthetic in-RAM ALT must never pollute synced_alts cache"
        );

        // Second oversized v0 twin with a different destination pubkey + an existing real ALT
        // must also remap all indices accurately without hitting stale synthetic ALT state.
        let dest2 = Pubkey::new_unique();
        let existing_alt_dest = Pubkey::new_unique();
        let existing_alt = AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: vec![existing_alt_dest],
        };
        let mut ixs2 = ixs[..44].to_vec();
        ixs2.push(system_instruction::transfer(&payer, &dest2, 2_500));
        ixs2.push(system_instruction::transfer(&payer, &existing_alt_dest, 3_000));
        let msg2 = V0Message::try_compile(
            &payer,
            &ixs2,
            std::slice::from_ref(&existing_alt),
            Hash::new_unique(),
        )
        .unwrap();
        assert!(msg2.account_keys.len() > LITESVM_MAX_STATIC_KEYS);
        assert_eq!(msg2.address_table_lookups.len(), 1);
        let oversized_vtx2 = VersionedTransaction {
            signatures: vec![solana_sdk::signature::Signature::default()],
            message: VersionedMessage::V0(msg2),
        };
        let outcome2 = sim.simulate_v0_from_store_with_payer_lamports(
            &oversized_vtx2,
            &store,
            &[existing_alt],
            SIM_MEASURE_CU_CAP,
            10_000_000,
        );
        assert!(
            matches!(outcome2, InRamSvmOutcome::Ok { units_consumed, .. } if units_consumed > 0),
            "second oversized v0 twin (with existing ALT + synthetic ALT) must succeed cleanly, got: {outcome2:?}"
        );
    }

    #[test]
    fn litesvm_oversized_v0_edge_cases_37_38_39_64_multi_alt_and_cow_rollback() {
        use solana_sdk::{
            compute_budget::ComputeBudgetInstruction,
            hash::Hash,
            instruction::AccountMeta,
            message::{v0::Message as V0Message, VersionedMessage},
            signature::Signature,
            system_instruction, sysvar,
        };

        let make_store = |dests: &[Pubkey]| {
            let mut store = AccountStore::with_max_slot_lag(2);
            for d in dests {
                store.track(d.to_bytes());
                store.upsert_with_full_meta(
                    d.to_bytes(),
                    100,
                    1,
                    None,
                    system_program::ID.to_bytes(),
                    1_000_000,
                    &[],
                );
            }
            store.advance_watermark(100);
            store
        };

        let sim = InRamSvmSimulator::new_empty();
        let payer = Pubkey::new_unique();

        // 1. Exact 37-static-key (<= 38) 0-ALT tx exceeding 1,232 B via repeated instructions,
        //    plus 38 (boundary), 39 (first compressed), and 64 (MAX_TX_ACCOUNT_LOCKS) static keys.
        for (n_dests, extra_dups) in [(34usize, 8usize), (35, 0), (36, 0), (61, 0)] {
            let dests: Vec<Pubkey> = (0..n_dests).map(|_| Pubkey::new_unique()).collect();
            let store = make_store(&dests);
            let mut ixs = vec![
                ComputeBudgetInstruction::set_compute_unit_limit(200_000),
                ComputeBudgetInstruction::set_compute_unit_price(10_000),
                ComputeBudgetInstruction::set_loaded_accounts_data_size_limit(64 * 1024),
            ];
            for (idx, d) in dests.iter().enumerate() {
                let mut t = system_instruction::transfer(&payer, d, 1_000);
                if n_dests == 36 && idx == 0 {
                    // Include SysvarInstructions / Rent / Clock (Kamino flashloan pattern)
                    t.accounts.push(AccountMeta::new_readonly(sysvar::instructions::ID, false));
                    t.accounts.push(AccountMeta::new_readonly(sysvar::rent::ID, false));
                    t.accounts.push(AccountMeta::new_readonly(sysvar::clock::ID, false));
                }
                ixs.push(t);
            }
            for d in &dests[..extra_dups] {
                ixs.push(system_instruction::transfer(&payer, d, 500));
            }
            let msg = V0Message::try_compile(&payer, &ixs, &[], Hash::new_unique()).unwrap();
            let vtx = VersionedTransaction {
                signatures: vec![Signature::default()],
                message: VersionedMessage::V0(msg),
            };
            if n_dests == 34 || n_dests == 61 {
                assert!(bincode::serialize(&vtx).unwrap().len() > 1_232);
            }
            let out = sim.simulate_v0_from_store_with_payer_lamports(
                &vtx,
                &store,
                &[],
                SIM_MEASURE_CU_CAP,
                100_000_000,
            );
            assert!(
                matches!(out, InRamSvmOutcome::Ok { .. }),
                "n_dests={n_dests} failed: {out:?}"
            );
        }

        // 2. CoW oversized victim (> 38 static keys) + oversized our_tx (> 38 static keys) +
        //    2 existing real ALTs with BOTH writable and readonly lookups + static readonly accounts,
        //    proving exact index remapping and complete CoW rollback isolation.
        let dests: Vec<Pubkey> = (0..40).map(|_| Pubkey::new_unique()).collect();
        let static_ro = Pubkey::new_unique();
        let (alt1_w, alt1_r) = (Pubkey::new_unique(), Pubkey::new_unique());
        let (alt2_w, alt2_r) = (Pubkey::new_unique(), Pubkey::new_unique());
        let mut all = dests.clone();
        all.extend_from_slice(&[static_ro, alt1_w, alt1_r, alt2_w, alt2_r]);
        let store = make_store(&all);
        let alt1 = AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: vec![alt1_w, alt1_r],
        };
        let alt2 = AddressLookupTableAccount {
            key: Pubkey::new_unique(),
            addresses: vec![alt2_w, alt2_r],
        };
        let real_alts = [alt1, alt2];

        // Oversized victim funds `payer` by +5_000_000 lamports.
        let mut v_ixs = vec![ComputeBudgetInstruction::set_compute_unit_limit(200_000)];
        for d in &dests {
            v_ixs.push(system_instruction::transfer(&SYNTH_PREBLOCK_VICTIM_PK, d, 1_000));
        }
        v_ixs.push(system_instruction::transfer(
            &SYNTH_PREBLOCK_VICTIM_PK,
            &payer,
            5_000_000,
        ));
        let v_msg =
            V0Message::try_compile(&SYNTH_PREBLOCK_VICTIM_PK, &v_ixs, &[], Hash::new_unique())
                .unwrap();
        assert!(v_msg.account_keys.len() > LITESVM_MAX_STATIC_KEYS);
        let victim_vtx = VersionedTransaction {
            signatures: vec![Signature::default()],
            message: VersionedMessage::V0(v_msg),
        };
        let overrides = vec![(
            SYNTH_PREBLOCK_VICTIM_PK,
            Account {
                lamports: 100_000_000,
                data: Vec::new(),
                owner: system_program::ID,
                executable: false,
                rent_epoch: 0,
            },
        )];

        // Oversized our_tx transfers 4_000_000 lamports across alt1_w + alt2_w (only affordable if victim ran!).
        let mut o_ixs = vec![ComputeBudgetInstruction::set_compute_unit_limit(200_000)];
        for d in &dests {
            let mut t = system_instruction::transfer(&payer, d, 1_000);
            t.accounts.push(AccountMeta::new_readonly(static_ro, false));
            o_ixs.push(t);
        }
        let mut t1 = system_instruction::transfer(&payer, &alt1_w, 2_000_000);
        t1.accounts.push(AccountMeta::new_readonly(alt1_r, false));
        o_ixs.push(t1);
        let mut t2 = system_instruction::transfer(&payer, &alt2_w, 2_000_000);
        t2.accounts.push(AccountMeta::new_readonly(alt2_r, false));
        o_ixs.push(t2);
        let o_msg =
            V0Message::try_compile(&payer, &o_ixs, &real_alts, Hash::new_unique()).unwrap();
        assert!(o_msg.account_keys.len() > LITESVM_MAX_STATIC_KEYS);
        assert_eq!(o_msg.address_table_lookups.len(), 2);
        assert_eq!(o_msg.address_table_lookups[0].writable_indexes.len(), 1);
        assert_eq!(o_msg.address_table_lookups[0].readonly_indexes.len(), 1);
        assert_eq!(o_msg.address_table_lookups[1].writable_indexes.len(), 1);
        assert_eq!(o_msg.address_table_lookups[1].readonly_indexes.len(), 1);
        let our_vtx = VersionedTransaction {
            signatures: vec![Signature::default()],
            message: VersionedMessage::V0(o_msg),
        };

        // Without victim: insufficient funds (500k < 4M).
        let no_victim = sim.simulate_v0_from_store_with_payer_lamports(
            &our_vtx,
            &store,
            &real_alts,
            SIM_MEASURE_CU_CAP,
            500_000,
        );
        assert!(matches!(no_victim, InRamSvmOutcome::RuntimeError { .. }));

        // With oversized CoW victim: succeeds cleanly.
        let with_victim = sim.simulate_v0_with_preblock_victim_from_store(
            &victim_vtx,
            &overrides,
            &our_vtx,
            &store,
            &real_alts,
            SIM_MEASURE_CU_CAP,
            500_000,
        );
        assert!(
            matches!(with_victim, InRamSvmOutcome::Ok { .. }),
            "CoW oversized victim + 2-ALT our_tx must succeed: {with_victim:?}"
        );

        // After rollback: standalone our_tx must revert again (zero leaked victim balance).
        let post_rollback = sim.simulate_v0_from_store_with_payer_lamports(
            &our_vtx,
            &store,
            &real_alts,
            SIM_MEASURE_CU_CAP,
            500_000,
        );
        assert!(matches!(post_rollback, InRamSvmOutcome::RuntimeError { .. }));
        assert!(!sim.synced_alts.lock().contains_key(&SYNTH_INRAM_ALT_PK));
        assert!(!sim.synced_alts.lock().contains_key(&SYNTH_INRAM_VICTIM_ALT_PK));
    }

    #[test]
    fn kamino_reserve_ahead_of_clock_advances_litesvm_clock_to_prevent_refresh_reserve_overflow() {
        use solana_sdk::instruction::AccountMeta;

        let klend_prog =
            Pubkey::from_str_const("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");
        let sim = InRamSvmSimulator::new_empty();
        sim.loaded_programs.write().insert(klend_prog);

        let payer = deterministic_kp(91);
        let recipient = deterministic_kp(92).pubkey();
        let kamino_reserve = Pubkey::new_unique();
        let mut reserve_data = vec![0u8; 8624];
        reserve_data[0..8].copy_from_slice(&[0x2b, 0xf2, 0xcc, 0xca, 0x1a, 0xf7, 0x3b, 0x7f]); // account:Reserve discriminator
        reserve_data[8..16].copy_from_slice(&1u64.to_le_bytes()); // version = 1
        reserve_data[16..24].copy_from_slice(&486_060_775u64.to_le_bytes()); // last_update.slot
        reserve_data[28..32].copy_from_slice(&1_776_000_020u32.to_le_bytes()); // last_update.timestamp

        // 1. Lagging Clock sysvar (slot 486_060_769 < reserve.last_update.slot 486_060_775)
        let mut store = AccountStore::new();
        let sys_owner = system_program::ID.to_bytes();
        store.upsert_with_full_meta(
            payer.pubkey().to_bytes(),
            486_060_769,
            1,
            None,
            sys_owner,
            1_000_000_000,
            &[],
        );
        store.upsert_with_full_meta(recipient.to_bytes(), 486_060_769, 1, None, sys_owner, 0, &[]);
        store.upsert_with_full_meta(
            kamino_reserve.to_bytes(),
            486_060_775,
            1,
            None,
            klend_prog.to_bytes(),
            100_000_000,
            &reserve_data,
        );
        let mut clock_bytes = vec![0u8; 40];
        clock_bytes[0..8].copy_from_slice(&486_060_769u64.to_le_bytes());
        clock_bytes[32..40].copy_from_slice(&1_776_000_010i64.to_le_bytes());
        store.upsert_with_full_meta(
            CLOCK_SYSVAR_ID.to_bytes(),
            486_060_769,
            1,
            None,
            solana_sdk::sysvar::ID.to_bytes(),
            1_000_000,
            &clock_bytes,
        );

        let mut ix = system_instruction::transfer(&payer.pubkey(), &recipient, 1_000_000);
        ix.accounts.push(AccountMeta::new_readonly(kamino_reserve, false));
        let msg = V0Message::try_compile(&payer.pubkey(), &[ix], &[], Hash::new_unique()).unwrap();
        let tx =
            VersionedTransaction::try_new(VersionedMessage::V0(msg), &[&payer]).expect("sign");

        let out = sim.simulate_v0_from_store(&tx, &store, &[], 200_000);
        assert!(matches!(out, InRamSvmOutcome::Ok { .. }), "got {out:?}");
        let (clk_slot, clk_ts, _) = *sim.last_clock.lock();
        assert!(
            clk_slot >= 486_060_775,
            "LiteSVM Clock slot ({clk_slot}) must be >= Kamino reserve.last_update.slot (486_060_775)"
        );
        assert!(
            clk_ts >= 1_776_000_020,
            "LiteSVM Clock unix_timestamp ({clk_ts}) must be >= Kamino reserve.last_update.timestamp (1_776_000_020)"
        );

        // 2. Missing Clock sysvar completely -> must still synthesize Clock >= reserve.last_update
        let sim2 = InRamSvmSimulator::new_empty();
        sim2.loaded_programs.write().insert(klend_prog);
        let mut store_no_clk = AccountStore::new();
        store_no_clk.upsert_with_full_meta(
            payer.pubkey().to_bytes(),
            486_060_775,
            1,
            None,
            sys_owner,
            1_000_000_000,
            &[],
        );
        store_no_clk.upsert_with_full_meta(
            recipient.to_bytes(),
            486_060_775,
            1,
            None,
            sys_owner,
            0,
            &[],
        );
        store_no_clk.upsert_with_full_meta(
            kamino_reserve.to_bytes(),
            486_060_775,
            1,
            None,
            klend_prog.to_bytes(),
            100_000_000,
            &reserve_data,
        );
        let out2 = sim2.simulate_v0_from_store(&tx, &store_no_clk, &[], 200_000);
        assert!(matches!(out2, InRamSvmOutcome::Ok { .. }), "got {out2:?}");
        let (clk_slot2, clk_ts2, _) = *sim2.last_clock.lock();
        assert!(
            clk_slot2 >= 486_060_775 && clk_ts2 >= 1_776_000_020,
            "missing SysvarClock must still synthesize Clock >= Kamino reserve.last_update (got slot={clk_slot2}, ts={clk_ts2})"
        );
    }

    #[test]
    fn non_reserve_klend_account_with_wrong_discriminator_must_not_corrupt_litesvm_clock() {
        use solana_sdk::instruction::AccountMeta;

        let klend_prog =
            Pubkey::from_str_const("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");
        let sim = InRamSvmSimulator::new_empty();
        sim.loaded_programs.write().insert(klend_prog);

        let payer = deterministic_kp(93);
        let recipient = deterministic_kp(94).pubkey();
        let non_reserve = Pubkey::new_unique();
        // Large KLend-owned account (>= 4912 B) whose 8-byte discriminator is NOT `account:Reserve`,
        // containing a huge bogus u64 at [16..24] and u32 at [28..32].
        let mut fake_data = vec![0u8; 8624];
        fake_data[0..8].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF, 0x11, 0x22, 0x33, 0x44]);
        fake_data[16..24].copy_from_slice(&(u64::MAX - 5).to_le_bytes());
        fake_data[28..32].copy_from_slice(&u32::MAX.to_le_bytes());

        let mut store = AccountStore::new();
        let sys_owner = system_program::ID.to_bytes();
        store.upsert_with_full_meta(
            payer.pubkey().to_bytes(),
            486_060_769,
            1,
            None,
            sys_owner,
            1_000_000_000,
            &[],
        );
        store.upsert_with_full_meta(recipient.to_bytes(), 486_060_769, 1, None, sys_owner, 0, &[]);
        store.upsert_with_full_meta(
            non_reserve.to_bytes(),
            486_060_769,
            1,
            None,
            klend_prog.to_bytes(),
            100_000_000,
            &fake_data,
        );
        let mut clock_bytes = vec![0u8; 40];
        clock_bytes[0..8].copy_from_slice(&486_060_769u64.to_le_bytes());
        clock_bytes[32..40].copy_from_slice(&1_776_000_010i64.to_le_bytes());
        store.upsert_with_full_meta(
            CLOCK_SYSVAR_ID.to_bytes(),
            486_060_769,
            1,
            None,
            solana_sdk::sysvar::ID.to_bytes(),
            1_000_000,
            &clock_bytes,
        );

        let mut ix = system_instruction::transfer(&payer.pubkey(), &recipient, 1_000_000);
        ix.accounts.push(AccountMeta::new_readonly(non_reserve, false));
        let msg = V0Message::try_compile(&payer.pubkey(), &[ix], &[], Hash::new_unique()).unwrap();
        let tx =
            VersionedTransaction::try_new(VersionedMessage::V0(msg), &[&payer]).expect("sign");

        let out = sim.simulate_v0_from_store(&tx, &store, &[], 200_000);
        assert!(matches!(out, InRamSvmOutcome::Ok { .. }), "got {out:?}");
        let (clk_slot, clk_ts, _) = *sim.last_clock.lock();
        assert_eq!(
            clk_slot, 486_060_769,
            "non-Reserve KLend account must NOT advance LiteSVM Clock.slot to bogus bytes (got {clk_slot})"
        );
        assert_eq!(
            clk_ts, 1_776_000_010,
            "non-Reserve KLend account must NOT advance LiteSVM Clock.unix_timestamp (got {clk_ts})"
        );
    }

    #[test]
    fn disk_cached_so_without_size_sidecar_records_full_programdata_floor() {
        use std::future::Future;
        let dir = std::env::temp_dir().join(format!(
            "arb_svm_sim_sidecar_floor_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Write a pre-dumped 10 MiB .so without a `.size` sidecar (like `solana program dump`)
        // plus one with an explicit `.size` sidecar to verify `program_loaded_sizes` is populated
        // BEFORE `load_program_elf` even when `.size` is absent.
        let pid_no_sidecar = Pubkey::new_unique();
        let fake_klend = vec![0u8; 10 * 1024 * 1024];
        std::fs::write(dir.join(format!("{pid_no_sidecar}.so")), &fake_klend).unwrap();

        let pid_with_sidecar = Pubkey::new_unique();
        let fake_small = vec![0u8; 1024];
        std::fs::write(dir.join(format!("{pid_with_sidecar}.so")), &fake_small).unwrap();
        std::fs::write(
            dir.join(format!("{pid_with_sidecar}.size")),
            "10485796",
        )
        .unwrap();

        let sim = InRamSvmSimulator::new_empty();
        // `rpc_url = ""` returns immediately after synchronous disk scan (1 poll, zero tokio dep).
        let pids = [pid_no_sidecar, pid_with_sidecar];
        let fut = sim.fetch_and_cache_mainnet_programs("", &pids, Some(&dir));
        let mut fut = Box::pin(fut);
        const VTABLE: std::task::RawWakerVTable = std::task::RawWakerVTable::new(
            |p| std::task::RawWaker::new(p, &VTABLE),
            |_| {},
            |_| {},
            |_| {},
        );
        // SAFETY: no-op static vtable waker for a future that never yields (`rpc_url == ""`).
        let waker = unsafe { std::task::Waker::from_raw(std::task::RawWaker::new(std::ptr::null(), &VTABLE)) };
        let mut cx = std::task::Context::from_waker(&waker);
        assert!(matches!(fut.as_mut().poll(&mut cx), std::task::Poll::Ready(_)));

        assert_eq!(
            sim.loaded_program_data_size(&pid_no_sidecar),
            Some(10 * 1024 * 1024 + 81),
            "pre-dumped .so without .size sidecar must still record full Program+ProgramData floor"
        );
        assert_eq!(
            sim.loaded_program_data_size(&pid_with_sidecar),
            Some(10_485_796),
            ".size sidecar must take precedence when larger than .so bytes + 81"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn warmup_loaded_programs_is_idempotent_and_leaves_zero_payer_residue() {
        let sim = InRamSvmSimulator::new_empty();
        // Empty simulator returns (0, _) cleanly.
        assert_eq!(sim.warmup_loaded_programs().0, 0);
        // Simulate a loaded program entry (builtin SystemProgram is always invocable) and verify
        // warmup runs cleanly and clears the ephemeral payer afterward.
        sim.loaded_programs.write().insert(system_program::ID);
        let (warmed, _us) = sim.warmup_loaded_programs();
        assert_eq!(warmed, 1);
        let payer_after = sim
            .svm
            .lock()
            .get_account(&to_svm_addr(Pubkey::new_from_array([0x77; 32])));
        assert!(
            payer_after.as_ref().map_or(true, |a| a.lamports == 0 && a.data.is_empty()),
            "warmup throwaway payer must be restored cleanly"
        );
    }
}
