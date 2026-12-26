//! Lock-free `RecentBlockhash` cache (`ArcSwap`) & ERPC ShredStream Dirty-Set collision circuit-breaker.
//!
//! Enforces:
//! - **Invariant #3**: `RecentBlockhash` is maintained passively in RAM from Yellowstone Geyser
//!   `blocks_meta` (`0` HTTP RPC calls on the hot path, `~5 ns` lock-free `.load()`).
//! - **Invariant #6 & Module B**: ERPC ShredStream marks in-flight write-locked accounts at `slot`
//!   in a fixed 16,384-slot atomic ring (`ShredDirtySet`) **without ever mutating or corrupting**
//!   the certified `0-ULP` `AccountStore`.

use arc_swap::ArcSwap;
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Monotonic clock in milliseconds since process boot, offset by `+1` so `0` strictly means unset.
#[inline]
pub fn now_mono_slot_ms() -> u64 {
    static BOOT: OnceLock<Instant> = OnceLock::new();
    u64::try_from(BOOT.get_or_init(Instant::now).elapsed().as_millis())
        .unwrap_or(u64::MAX - 1)
        .saturating_add(1)
}

const SLOT_LOCK_BIT: u64 = 1u64 << 63;

fn global_slot_seen_ring() -> &'static [(AtomicU64, AtomicU64); 128] {
    static RING: OnceLock<[(AtomicU64, AtomicU64); 128]> = OnceLock::new();
    RING.get_or_init(|| std::array::from_fn(|_| (AtomicU64::new(0), AtomicU64::new(0))))
}

/// Torn-free seqlock read of `t0` for `expected_slot` from a single ring bucket.
#[inline]
fn read_bucket_t0(bucket: &(AtomicU64, AtomicU64), expected_slot: u64) -> Option<u64> {
    for _ in 0..4 {
        let s1 = bucket.0.load(Ordering::Acquire);
        if s1 != expected_slot {
            return None;
        }
        let t0 = bucket.1.load(Ordering::Relaxed);
        std::sync::atomic::fence(Ordering::Acquire);
        let s2 = bucket.0.load(Ordering::Relaxed);
        if s1 == s2 {
            return (t0 > 0).then_some(t0);
        }
    }
    None
}

/// Anchor monotonic `t0` (ms, `>= 1`) for `slot` at `observed_ms`, using a per-bucket
/// `SLOT_LOCK_BIT` CAS spinlock to prevent torn `(slot, t0)` pairs and ignoring backward
/// `cur > slot` ring collisions. Tightens `t0` downward whenever `cur == slot && anchor < old_t0`.
#[inline]
pub fn observe_slot_first_seen_global_at(slot: u64, observed_ms: u64, allow_backdate: bool) {
    if slot == 0 || (slot & SLOT_LOCK_BIT) != 0 {
        return;
    }
    let now = observed_ms.max(1);
    let ring = global_slot_seen_ring();
    let bucket = &ring[(slot as usize) & 127];

    // Fast lock-free check when already anchored with an earlier or equal timestamp.
    let mut anchor_ms = now;
    if allow_backdate {
        for delta in 1u64..=4 {
            let Some(prev_slot) = slot.checked_sub(delta) else {
                break;
            };
            if prev_slot == 0 {
                break;
            }
            let prev_b = &ring[(prev_slot as usize) & 127];
            if let Some(prev_t0) = read_bucket_t0(prev_b, prev_slot) {
                let extrap =
                    prev_t0.saturating_add(delta.saturating_mul(arb_config::DEFAULT_SLOT_DURATION_MS));
                // Clamp back-dating to at most 380 ms before `now` so delayed blocks never over-age.
                anchor_ms = now.min(extrap).max(now.saturating_sub(380)).max(1);
                break;
            }
        }
    }

    let cur_fast = bucket.0.load(Ordering::Acquire);
    if cur_fast != 0 && (cur_fast & SLOT_LOCK_BIT) == 0 {
        if cur_fast > slot {
            return;
        }
        if cur_fast == slot {
            if let Some(old_t0) = read_bucket_t0(bucket, slot) {
                if old_t0 <= anchor_ms {
                    return;
                }
            }
        }
    }

    // Acquire per-bucket lock bit via CAS.
    let locked_val = loop {
        let cur = bucket.0.load(Ordering::Relaxed);
        if (cur & SLOT_LOCK_BIT) != 0 {
            std::hint::spin_loop();
            continue;
        }
        if cur > slot {
            return;
        }
        if bucket
            .0
            .compare_exchange_weak(
                cur,
                cur | SLOT_LOCK_BIT,
                Ordering::Acquire,
                Ordering::Relaxed,
            )
            .is_ok()
        {
            break cur;
        }
    };

    if locked_val == slot {
        let old_t0 = bucket.1.load(Ordering::Relaxed);
        if old_t0 == 0 || anchor_ms < old_t0 {
            bucket.1.store(anchor_ms, Ordering::Relaxed);
        }
    } else if locked_val < slot {
        bucket.1.store(anchor_ms, Ordering::Relaxed);
    }
    bucket.0.store(slot, Ordering::Release);
}

/// Anchor monotonic `t0` (ms) for `slot` on its earliest physical observation (ShredStream,
/// Geyser `BlockMeta`, or Geyser `AccountUpdate`), back-dating via monotonic `400 ms` slot
/// cadence (`1 <= delta <= 4`, max `380 ms` back-date) when watched accounts were quiet early in `slot`.
#[inline]
pub fn observe_slot_first_seen_global(slot: u64) {
    observe_slot_first_seen_global_at(slot, now_mono_slot_ms(), true);
}

/// Exact monotonic elapsed milliseconds since `slot` began (`0` if `slot` has not been observed).
/// Uses torn-free seqlock verification (`b1.load(Relaxed); fence(Acquire); b0.load(Relaxed)`).
#[inline]
pub fn global_slot_elapsed_ms(slot: u64) -> u64 {
    if slot == 0 || (slot & SLOT_LOCK_BIT) != 0 {
        return 0;
    }
    let bucket = &global_slot_seen_ring()[(slot as usize) & 127];
    for _ in 0..4 {
        let s1 = bucket.0.load(Ordering::Acquire);
        if s1 != slot {
            return 0;
        }
        let t0 = bucket.1.load(Ordering::Relaxed);
        std::sync::atomic::fence(Ordering::Acquire);
        let s2 = bucket.0.load(Ordering::Relaxed);
        if s1 == s2 && t0 > 0 {
            return now_mono_slot_ms().saturating_sub(t0);
        }
    }
    0
}

#[inline]
fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Immutable blockhash stamp published atomically on every Geyser `BlockMeta` or RPC poll event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BlockhashStamp {
    pub slot: u64,
    pub blockhash: [u8; 32],
    pub block_height: u64,
    pub stored_unix_ms: u64,
}

/// Lock-free `ArcSwap` container for the latest `RecentBlockhash`.
#[derive(Debug)]
pub struct LockFreeBlockhashCache {
    inner: ArcSwap<BlockhashStamp>,
}

impl Default for LockFreeBlockhashCache {
    fn default() -> Self {
        Self::new()
    }
}

impl LockFreeBlockhashCache {
    pub fn new() -> Self {
        Self {
            inner: ArcSwap::from_pointee(BlockhashStamp::default()),
        }
    }

    /// Publish a newer `(slot, blockhash, block_height)` atomically via lock-free RCU.
    /// Older slots are strictly ignored with zero TOCTOU race across concurrent streams.
    pub fn store(&self, slot: u64, blockhash: [u8; 32], block_height: u64) -> bool {
        self.store_with_ms(slot, blockhash, block_height, now_unix_ms())
    }

    pub(crate) fn store_with_ms(
        &self,
        slot: u64,
        blockhash: [u8; 32],
        block_height: u64,
        stored_unix_ms: u64,
    ) -> bool {
        if blockhash == [0u8; 32] {
            return false;
        }
        let mut accepted = false;
        self.inner.rcu(|cur| {
            if slot < cur.slot {
                accepted = false;
                Arc::clone(cur)
            } else {
                accepted = true;
                let effective_ms = if blockhash == cur.blockhash && cur.stored_unix_ms > 0 {
                    cur.stored_unix_ms
                } else {
                    stored_unix_ms
                };
                Arc::new(BlockhashStamp {
                    slot,
                    blockhash,
                    block_height,
                    stored_unix_ms: effective_ms,
                })
            }
        });
        accepted
    }

    /// Decode a base58 blockhash string from Geyser `UpdateOneof::BlockMeta` and store it.
    pub fn store_b58(&self, slot: u64, blockhash_b58: &str, block_height: u64) -> bool {
        let mut buf = [0u8; 32];
        let Ok(written) = bs58::decode(blockhash_b58).onto(&mut buf) else {
            return false;
        };
        if written != 32 {
            return false;
        }
        self.store(slot, buf, block_height)
    }

    /// Zero-wait hot-path read (`~5 ns`, `0` `.await`, `0` mutex).
    #[inline]
    pub fn load_latest(&self) -> BlockhashStamp {
        **self.inner.load()
    }

    /// Return the blockhash only when non-zero, within `max_slot_age` of `current_slot`,
    /// and within `45_000 ms` of wall-clock storage time.
    #[inline]
    pub fn load_fresh(&self, current_slot: u64, max_slot_age: u64) -> Option<[u8; 32]> {
        self.load_fresh_with_ttl(current_slot, max_slot_age, 45_000)
    }

    /// Return the blockhash only when non-zero, within `max_slot_age` of `current_slot`,
    /// and within `max_wall_ms` of wall-clock storage time (`0` disables wall-clock check).
    #[inline]
    pub fn load_fresh_with_ttl(
        &self,
        current_slot: u64,
        max_slot_age: u64,
        max_wall_ms: u64,
    ) -> Option<[u8; 32]> {
        let stamp = **self.inner.load();
        if stamp.blockhash == [0u8; 32] {
            return None;
        }
        if current_slot > 0 && stamp.slot.saturating_add(max_slot_age) < current_slot {
            return None;
        }
        if max_wall_ms > 0
            && stamp.stored_unix_ms > 0
            && now_unix_ms().saturating_sub(stamp.stored_unix_ms) > max_wall_ms
        {
            return None;
        }
        Some(stamp.blockhash)
    }
}

/// Process-wide passive Geyser `BlockMeta` cache fed automatically by `grpc_stream`.
pub fn global_blockhash_cache() -> &'static Arc<LockFreeBlockhashCache> {
    static GLOBAL: OnceLock<Arc<LockFreeBlockhashCache>> = OnceLock::new();
    GLOBAL.get_or_init(|| Arc::new(LockFreeBlockhashCache::new()))
}

/// Process-wide canonical `confirmed`-commitment blockhash cache (never overwritten by
/// `processed` Geyser `BlockMeta` updates).
pub fn global_confirmed_blockhash_cache() -> &'static Arc<LockFreeBlockhashCache> {
    static GLOBAL_CONFIRMED: OnceLock<Arc<LockFreeBlockhashCache>> = OnceLock::new();
    GLOBAL_CONFIRMED.get_or_init(|| Arc::new(LockFreeBlockhashCache::new()))
}

/// Number of 64-byte cache-line-aligned atomic buckets in [`ShredDirtySet`]
/// (power of two: `131_072 * 64 B = 8 MiB`, keeping birthday-paradox collision
/// probability `< 0.005%` across curated pool/vault sets with zero false sharing).
pub const SHRED_DIRTY_BUCKETS: usize = 131_072;
const SHRED_DIRTY_MASK: usize = SHRED_DIRTY_BUCKETS - 1;

#[derive(Clone, Copy, Default)]
struct BucketState {
    slot: u64,
    pk_tag: u64,
    pending_sigs: [u64; 4],
    pending_len: u8,
    fail_closed_slot: bool,
}

#[repr(align(64))]
struct DirtyBucket {
    lock: AtomicBool,
    state: UnsafeCell<BucketState>,
}

const _: () = assert!(std::mem::size_of::<DirtyBucket>() == 64);

impl DirtyBucket {
    #[inline]
    fn new() -> Self {
        Self {
            lock: AtomicBool::new(false),
            state: UnsafeCell::new(BucketState::default()),
        }
    }

    #[inline]
    fn with_lock<R, F: FnOnce(&mut BucketState) -> R>(&self, f: F) -> R {
        while self
            .lock
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            std::hint::spin_loop();
        }
        // SAFETY: guarded exclusively by `self.lock`.
        let out = unsafe { f(&mut *self.state.get()) };
        self.lock.store(false, Ordering::Release);
        out
    }
}

/// Lock-free (per-bucket spinlocked, zero-alloc) ShredStream in-flight write-lock detector.
///
/// Tracks `(slot, pk_tag, pending_sigs[..4], fail_closed_slot)` per bucket so that:
/// - Geyser updates `(pk, g_slot, g_sig8)` release exact pending shred signatures without ABA bugs.
/// - Bucket collisions (`1 / 16,384`) and `> 4` concurrent shreds in one slot fall back fail-closed.
pub struct ShredDirtySet {
    buckets: Box<[DirtyBucket]>,
    marked_events: AtomicU64,
}

// SAFETY: every bucket's `UnsafeCell<BucketState>` is accessed strictly under `DirtyBucket::lock`.
unsafe impl Sync for ShredDirtySet {}
unsafe impl Send for ShredDirtySet {}

impl Default for ShredDirtySet {
    fn default() -> Self {
        Self::new()
    }
}

impl ShredDirtySet {
    pub fn new() -> Self {
        let mut v = Vec::with_capacity(SHRED_DIRTY_BUCKETS);
        for _ in 0..SHRED_DIRTY_BUCKETS {
            v.push(DirtyBucket::new());
        }
        Self {
            buckets: v.into_boxed_slice(),
            marked_events: AtomicU64::new(0),
        }
    }

    #[inline]
    fn bucket_index(pubkey: &[u8; 32]) -> usize {
        // Fast 64-bit FNV-1a fold over the four 8-byte words of the 32-byte Pubkey.
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut i = 0;
        while i < 32 {
            let word = u64::from_le_bytes([
                pubkey[i],
                pubkey[i + 1],
                pubkey[i + 2],
                pubkey[i + 3],
                pubkey[i + 4],
                pubkey[i + 5],
                pubkey[i + 6],
                pubkey[i + 7],
            ]);
            h ^= word;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
            i += 8;
        }
        ((h ^ (h >> 32)) as usize) & SHRED_DIRTY_MASK
    }

    #[inline]
    fn pk_tag(pubkey: &[u8; 32]) -> u64 {
        // Independent 64-bit mix guarding against 1/16,384 bucket collisions.
        let mut h: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut i = 0;
        while i < 32 {
            let word = u64::from_le_bytes([
                pubkey[i],
                pubkey[i + 1],
                pubkey[i + 2],
                pubkey[i + 3],
                pubkey[i + 4],
                pubkey[i + 5],
                pubkey[i + 6],
                pubkey[i + 7],
            ]);
            h = h.rotate_left(13) ^ word.wrapping_mul(0xbf58_476d_1ce4_e5b9);
            h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
            i += 8;
        }
        h ^ (h >> 31)
    }

    /// Record that `pubkey` is write-locked by an in-flight transaction in `slot` (signature unknown -> fail-closed).
    #[inline]
    pub fn mark_write_locked(&self, pubkey: &[u8; 32], slot: u64) {
        self.mark_write_locked_with_sig(pubkey, slot, None);
    }

    /// Record that `pubkey` is write-locked by `(slot, sig8)`. Keeps up to 4 pending signatures
    /// per `(bucket, slot)` and degrades to fail-closed for that slot on overflow, collision, or `None`.
    #[inline]
    pub fn mark_write_locked_with_sig(&self, pubkey: &[u8; 32], slot: u64, sig8: Option<u64>) {
        if slot == 0 {
            return;
        }
        let idx = Self::bucket_index(pubkey);
        let tag = Self::pk_tag(pubkey);
        self.buckets[idx].with_lock(|st| {
            if slot < st.slot {
                return;
            }
            if slot > st.slot {
                *st = BucketState {
                    slot,
                    pk_tag: tag,
                    pending_sigs: [0u64; 4],
                    pending_len: 0,
                    fail_closed_slot: false,
                };
            } else if st.pk_tag != tag && (st.fail_closed_slot || st.pending_len > 0) {
                st.fail_closed_slot = true;
                return;
            } else {
                st.pk_tag = tag;
            }
            if st.fail_closed_slot {
                return;
            }
            let Some(s) = sig8 else {
                st.fail_closed_slot = true;
                return;
            };
            let len = st.pending_len as usize;
            if st.pending_sigs[..len].contains(&s) {
                return;
            }
            if len < 4 {
                st.pending_sigs[len] = s;
                st.pending_len += 1;
            } else {
                st.fail_closed_slot = true;
            }
        });
        self.marked_events.fetch_add(1, Ordering::Relaxed);
    }

    /// Acknowledge a Geyser-committed update `(pubkey, g_slot, g_sig8)` and clear matching pending sig.
    #[inline]
    pub fn ack_geyser_tx(&self, pubkey: &[u8; 32], g_slot: u64, g_sig8: Option<u64>) {
        let Some(s) = g_sig8 else {
            return;
        };
        let idx = Self::bucket_index(pubkey);
        let tag = Self::pk_tag(pubkey);
        self.buckets[idx].with_lock(|st| {
            if st.slot != g_slot || st.fail_closed_slot || st.pk_tag != tag {
                return;
            }
            let len = st.pending_len as usize;
            for i in 0..len {
                if st.pending_sigs[i] == s {
                    let last = len - 1;
                    st.pending_sigs[i] = st.pending_sigs[last];
                    st.pending_sigs[last] = 0;
                    st.pending_len -= 1;
                    break;
                }
            }
        });
    }

    /// `true` if an in-flight transaction write-locked `pubkey` at `>= min_slot`.
    #[inline]
    pub fn is_dirty_at_or_after(&self, pubkey: &[u8; 32], min_slot: u64) -> bool {
        if min_slot == 0 {
            return false;
        }
        let idx = Self::bucket_index(pubkey);
        let st = self.buckets[idx].with_lock(|s| *s);
        st.slot >= min_slot && (st.fail_closed_slot || st.pending_len > 0)
    }

    /// Exact anti-ABA dirty check against `AccountStore`:
    /// releases `pubkey` iff `st.slot < min_slot`, `last_write_slot > st.slot`, or every pending
    /// `sig8` in `st.slot` has already been applied (`has_applied(st.slot, sig8)`).
    #[inline]
    pub fn is_dirty_checked<F>(
        &self,
        pubkey: &[u8; 32],
        min_slot: u64,
        last_write_slot: Option<u64>,
        has_applied: F,
    ) -> bool
    where
        F: Fn(u64, u64) -> bool,
    {
        if min_slot == 0 {
            return false;
        }
        let idx = Self::bucket_index(pubkey);
        let tag = Self::pk_tag(pubkey);
        let st = self.buckets[idx].with_lock(|s| *s);
        if st.slot < min_slot {
            return false;
        }
        if last_write_slot.is_some_and(|lws| lws > st.slot) {
            return false;
        }
        if st.fail_closed_slot {
            return true;
        }
        if st.pending_len == 0 {
            return false;
        }
        if st.pk_tag != tag {
            return true;
        }
        let len = (st.pending_len as usize).min(4);
        st.pending_sigs[..len]
            .iter()
            .any(|&s| !has_applied(st.slot, s))
    }

    /// Parse a raw Solana wire transaction (Legacy or V0) from a ShredStream entry
    /// and mark every static **writable** account key dirty at `slot`.
    /// Returns the number of writable keys marked.
    pub fn ingest_inflight_tx_bytes(&self, raw_tx: &[u8], slot: u64) -> usize {
        self.ingest_inflight_tx_filtered(raw_tx, slot, |_| true)
    }

    /// Filtered ShredStream ingestion: marks ONLY writable keys matching `is_watched`
    /// (e.g., curated pools & vaults in `PoolUniverse`), eliminating birthday-paradox noise
    /// from unrelated Solana transactions in the same slot.
    pub fn ingest_inflight_tx_filtered<F>(&self, raw_tx: &[u8], slot: u64, is_watched: F) -> usize
    where
        F: Fn(&[u8; 32]) -> bool,
    {
        let Some(keys) = extract_tx_writable_static_keys(raw_tx) else {
            return 0;
        };
        let mut marked = 0usize;
        for k in &keys {
            if is_watched(k) {
                self.mark_write_locked(k, slot);
                marked += 1;
            }
        }
        marked
    }

    pub fn total_marked_events(&self) -> u64 {
        self.marked_events.load(Ordering::Relaxed)
    }
}

/// Decode a Solana `short_vec` (`compact-u16`) length at `*cursor`, advancing `*cursor`.
#[inline]
pub fn read_compact_u16(data: &[u8], cursor: &mut usize) -> Option<usize> {
    let mut val: usize = 0;
    let mut shift = 0u32;
    for i in 0..3 {
        let b = *data.get(*cursor)?;
        *cursor += 1;
        if i > 0 && b == 0 {
            return None; // non-minimal trailing 0x00
        }
        val |= ((b & 0x7F) as usize) << shift;
        if (b & 0x80) == 0 {
            if i == 2 && b > 0x03 {
                return None; // overflow beyond u16
            }
            return Some(val);
        }
        shift += 7;
    }
    None
}

/// Zero-dependency wire parser returning all static **writable** 32-byte account pubkeys
/// from a serialized Solana `VersionedTransaction` (SIMD-0385 V1 `0x81`, V0 `0x80`, and Legacy).
pub fn extract_tx_writable_static_keys(raw_tx: &[u8]) -> Option<Vec<[u8; 32]>> {
    if raw_tx.first() == Some(&0x81) {
        let num_req_sigs = usize::from(*raw_tx.get(1)?);
        let num_ro_signed = usize::from(*raw_tx.get(2)?);
        let num_ro_unsigned = usize::from(*raw_tx.get(3)?);
        if num_req_sigs == 0 || num_req_sigs > 64 {
            return None;
        }
        let mask = u32::from_le_bytes(raw_tx.get(4..8)?.try_into().ok()?);
        if (mask & !0x1F) != 0 || ((mask & 0b11) != 0 && (mask & 0b11) != 0b11) {
            return None;
        }
        // 32 B lifetime @ 8..40, n_ixs @ 40, n_addr @ 41
        let n_ixs = usize::from(*raw_tx.get(40)?);
        let n_addr = usize::from(*raw_tx.get(41)?);
        if n_addr == 0
            || n_addr > 64
            || num_req_sigs > n_addr
            || num_ro_signed > num_req_sigs
            || num_req_sigs.saturating_add(num_ro_unsigned) > n_addr
            || n_ixs > 64
        {
            return None;
        }
        let addrs_start = 42usize;
        let addrs_end = addrs_start.checked_add(n_addr.checked_mul(32)?)?;
        let mut c = addrs_end.checked_add((mask.count_ones() as usize).checked_mul(4)?)?;
        let hdrs_end = c.checked_add(n_ixs.checked_mul(4)?)?;
        let hdrs = raw_tx.get(c..hdrs_end)?;
        c = hdrs_end;
        for i in 0..n_ixs {
            let h = &hdrs[i * 4..i * 4 + 4];
            if usize::from(h[0]) >= n_addr {
                return None;
            }
            let payload = usize::from(h[1]).checked_add(usize::from(u16::from_le_bytes([h[2], h[3]])))?;
            c = c.checked_add(payload)?;
        }
        let total_len = c.checked_add(num_req_sigs.checked_mul(64)?)?;
        if total_len != raw_tx.len() {
            return None;
        }
        let writable_signed_end = num_req_sigs.checked_sub(num_ro_signed)?;
        let unsigned_count = n_addr - num_req_sigs;
        if num_ro_unsigned > unsigned_count {
            return None;
        }
        let writable_unsigned_end = n_addr - num_ro_unsigned;
        let mut out =
            Vec::with_capacity(writable_signed_end + (writable_unsigned_end - num_req_sigs));
        for idx in 0..n_addr {
            let is_writable =
                idx < writable_signed_end || (idx >= num_req_sigs && idx < writable_unsigned_end);
            if is_writable {
                let off = addrs_start + idx * 32;
                let mut pk = [0u8; 32];
                pk.copy_from_slice(&raw_tx[off..off + 32]);
                out.push(pk);
            }
        }
        return Some(out);
    }

    let mut c = 0usize;
    let num_sigs = read_compact_u16(raw_tx, &mut c)?;
    let sig_bytes = num_sigs.checked_mul(64)?;
    c = c.checked_add(sig_bytes)?;
    let first = *raw_tx.get(c)?;
    if (first & 0x80) != 0 {
        // VersionedMessage::V0 (version 0 == 0x80)
        if first != 0x80 {
            return None;
        }
        c += 1;
    }
    let num_req_sigs = usize::from(*raw_tx.get(c)?);
    let num_ro_signed = usize::from(*raw_tx.get(c + 1)?);
    let num_ro_unsigned = usize::from(*raw_tx.get(c + 2)?);
    c += 3;

    let num_keys = read_compact_u16(raw_tx, &mut c)?;
    let keys_end = c.checked_add(num_keys.checked_mul(32)?)?;
    // Require non-zero signature count matching header and at least 32 trailing bytes for recent_blockhash.
    if num_sigs == 0
        || num_sigs != num_req_sigs
        || keys_end.checked_add(32)? > raw_tx.len()
        || num_req_sigs > num_keys
    {
        return None;
    }
    let writable_signed_end = num_req_sigs.checked_sub(num_ro_signed)?;
    let unsigned_count = num_keys - num_req_sigs;
    if num_ro_unsigned > unsigned_count {
        return None;
    }
    let writable_unsigned_end = num_keys - num_ro_unsigned;

    let mut out = Vec::with_capacity(writable_signed_end + (writable_unsigned_end - num_req_sigs));
    for idx in 0..num_keys {
        let is_writable =
            idx < writable_signed_end || (idx >= num_req_sigs && idx < writable_unsigned_end);
        if is_writable {
            let off = c + idx * 32;
            let mut pk = [0u8; 32];
            pk.copy_from_slice(&raw_tx[off..off + 32]);
            out.push(pk);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_free_blockhash_cache_enforces_monotonic_slot_and_freshness() {
        let cache = LockFreeBlockhashCache::new();
        assert_eq!(cache.load_fresh(100, 50), None);

        let bh1 = [0xAAu8; 32];
        let bh2 = [0xBBu8; 32];
        assert!(cache.store(100, bh1, 90));
        assert_eq!(cache.load_fresh(120, 50), Some(bh1));
        assert_eq!(cache.load_fresh(160, 50), None); // stale > 50 slots

        // Older slot rejected
        assert!(!cache.store(99, bh2, 89));
        assert_eq!(cache.load_latest().blockhash, bh1);

        // Newer slot accepted
        assert!(cache.store(105, bh2, 95));
        assert_eq!(cache.load_latest().blockhash, bh2);
    }

    #[test]
    fn lock_free_blockhash_cache_enforces_wall_clock_ttl() {
        let cache = LockFreeBlockhashCache::new();
        let bh = [0xCCu8; 32];
        let old_ms = now_unix_ms().saturating_sub(46_000);
        assert!(cache.store_with_ms(200, bh, 190, old_ms));
        assert_eq!(cache.load_fresh(200, 90), None);
        assert_eq!(cache.load_fresh_with_ttl(200, 90, 45_000), None);
        assert_eq!(cache.load_fresh_with_ttl(200, 90, 0), Some(bh));
    }

    #[test]
    fn lock_free_blockhash_cache_stalled_rpc_same_blockhash_does_not_reset_ttl() {
        let cache = LockFreeBlockhashCache::new();
        let bh = [0xDDu8; 32];
        let now = now_unix_ms();
        assert!(cache.store_with_ms(300, bh, 290, now.saturating_sub(46_000)));
        // Re-storing the exact same blockhash on the same or bumped slot must preserve age.
        assert!(cache.store_with_ms(300, bh, 290, now));
        assert_eq!(cache.load_fresh_with_ttl(300, 90, 45_000), None);
    }

    #[test]
    fn shred_dirty_set_and_v0_wire_parser_extract_writable_keys_only() {
        let dirty = ShredDirtySet::new();
        let payer = [1u8; 32];
        let ro_signed = [2u8; 32];
        let pool_writable = [3u8; 32];
        let prog_readonly = [4u8; 32];

        // Construct a minimal V0 wire TX: 2 sigs (1 writable, 1 ro_signed), 4 static keys (1 writable unsigned, 1 ro unsigned)
        let mut raw = Vec::new();
        raw.push(2u8); // 2 signatures
        raw.extend_from_slice(&[0u8; 128]);
        raw.push(0x80); // V0 prefix
        raw.extend_from_slice(&[2u8, 1u8, 1u8]); // header: req=2, ro_signed=1, ro_unsigned=1
        raw.push(4u8); // 4 keys
        raw.extend_from_slice(&payer);
        raw.extend_from_slice(&ro_signed);
        raw.extend_from_slice(&pool_writable);
        raw.extend_from_slice(&prog_readonly);
        raw.extend_from_slice(&[0u8; 32]); // recent blockhash

        let marked = dirty.ingest_inflight_tx_bytes(&raw, 500);
        assert_eq!(marked, 2);
        assert!(dirty.is_dirty_at_or_after(&payer, 500));
        assert!(dirty.is_dirty_at_or_after(&pool_writable, 500));
        assert!(!dirty.is_dirty_at_or_after(&ro_signed, 500));
        assert!(!dirty.is_dirty_at_or_after(&prog_readonly, 500));
        assert!(!dirty.is_dirty_at_or_after(&pool_writable, 501));
    }

    #[test]
    fn shred_dirty_set_and_v1_simd0385_parser_extract_writable_keys_only() {
        let dirty = ShredDirtySet::new();
        let payer = [11u8; 32];
        let ro_signed = [12u8; 32];
        let pool_writable = [13u8; 32];
        let prog_readonly = [14u8; 32];

        let mut v1 = Vec::new();
        v1.push(0x81);
        v1.extend_from_slice(&[2u8, 1u8, 1u8]); // 2 req sigs, 1 ro_s, 1 ro_u
        v1.extend_from_slice(&0u32.to_le_bytes()); // mask = 0
        v1.extend_from_slice(&[0u8; 32]); // lifetime
        v1.push(1u8); // n_ixs = 1
        v1.push(4u8); // n_addr = 4
        v1.extend_from_slice(&payer);
        v1.extend_from_slice(&ro_signed);
        v1.extend_from_slice(&pool_writable);
        v1.extend_from_slice(&prog_readonly);
        v1.extend_from_slice(&[3u8, 1u8, 2u8, 0u8]); // ix hdr: pid=3, 1 acct, 2 B data
        v1.extend_from_slice(&[2u8, 0xAA, 0xBB]); // 1 acct + 2 B data
        v1.extend_from_slice(&[0u8; 128]); // 2 sigs at END

        let marked = dirty.ingest_inflight_tx_bytes(&v1, 777);
        assert_eq!(marked, 2);
        assert!(dirty.is_dirty_at_or_after(&payer, 777));
        assert!(dirty.is_dirty_at_or_after(&pool_writable, 777));
        assert!(!dirty.is_dirty_at_or_after(&ro_signed, 777));
        assert!(!dirty.is_dirty_at_or_after(&prog_readonly, 777));
    }

    #[test]
    fn dirty_set_tracks_pending_sigs_aba_double_shred_and_overflow_fail_closed() {
        let dirty = ShredDirtySet::new();
        let pk = [0x55u8; 32];
        let s1 = 0x1111_u64;
        let s2 = 0x2222_u64;
        let s3 = 0x3333_u64;
        let s4 = 0x4444_u64;
        let s5 = 0x5555_u64;

        // Double shred in same slot: stays dirty after s1 is applied, clears only once BOTH s1 and s2 apply.
        dirty.mark_write_locked_with_sig(&pk, 800, Some(s1));
        dirty.mark_write_locked_with_sig(&pk, 800, Some(s2));
        assert!(dirty.is_dirty_checked(&pk, 800, Some(800), |sl, sg| sl == 800 && sg == s1));
        dirty.ack_geyser_tx(&pk, 800, Some(s1));
        assert!(dirty.is_dirty_checked(&pk, 800, Some(800), |sl, sg| sl == 800 && sg == s1));
        assert!(!dirty.is_dirty_checked(&pk, 800, Some(800), |sl, sg| sl == 800 && (sg == s1 || sg == s2)));
        dirty.ack_geyser_tx(&pk, 800, Some(s2));
        assert!(!dirty.is_dirty_checked(&pk, 800, Some(800), |_, _| false));

        // 5th concurrent shred in same slot overflows inline [u64; 4] -> fail-closed until slot > 800.
        for s in [s1, s2, s3, s4, s5] {
            dirty.mark_write_locked_with_sig(&pk, 800, Some(s));
        }
        assert!(dirty.is_dirty_checked(&pk, 800, Some(800), |_, _| true));
        assert!(!dirty.is_dirty_checked(&pk, 801, Some(801), |_, _| false));
        assert!(!dirty.is_dirty_checked(&pk, 800, Some(801), |_, _| false));
    }

    #[test]
    fn slot_first_seen_cas_tightens_and_ignores_backward_collisions() {
        let base_slot = 900_000_000u64 + (now_mono_slot_ms() & 0x7FFF) * 128;
        let now = now_mono_slot_ms();
        assert!(now >= 1);

        // Anchor later timestamp first, then tighten downward with an earlier observation.
        observe_slot_first_seen_global_at(base_slot, now.saturating_add(50), false);
        let b = &global_slot_seen_ring()[(base_slot as usize) & 127];
        assert_eq!(b.0.load(Ordering::Acquire), base_slot);
        let t_late = b.1.load(Ordering::Relaxed);
        observe_slot_first_seen_global_at(base_slot, now.saturating_add(10), false);
        let t_early = b.1.load(Ordering::Relaxed);
        assert!(t_early < t_late, "expected anchor to tighten: {t_early} < {t_late}");

        // Backward collision (same bucket, lower slot) must be ignored.
        observe_slot_first_seen_global_at(base_slot - 128, now, false);
        assert_eq!(b.0.load(Ordering::Acquire), base_slot);
        assert_eq!(b.1.load(Ordering::Relaxed), t_early);
    }
}
