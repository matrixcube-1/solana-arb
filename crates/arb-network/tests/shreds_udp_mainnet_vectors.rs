use std::sync::atomic::Ordering;

use arb_network::leader_schedule::{LeaderScheduleSnapshot, LeaderScheduleTracker};
use arb_network::shred_entries::for_each_shred_tx;
use arb_network::shreds_udp::{
    parse_merkle_shred, rs_recover_data_shards, ShredUdpAssembler, ShredUdpRecoveryMode,
    ShredUdpStats,
};

struct MainnetFecFixture {
    slot: u64,
    fec_set_index: u32,
    leader_pk: [u8; 32],
    pkts: Vec<Vec<u8>>,
}

fn load_fixture() -> MainnetFecFixture {
    let raw = include_bytes!("fixtures/mainnet_fec_vector.bin");
    let slot = u64::from_le_bytes(raw[0..8].try_into().unwrap());
    let fec_set_index = u32::from_le_bytes(raw[8..12].try_into().unwrap());
    let mut leader_pk = [0u8; 32];
    leader_pk.copy_from_slice(&raw[12..44]);
    let num_pkts = u32::from_le_bytes(raw[44..48].try_into().unwrap()) as usize;
    let mut pos = 48usize;
    let mut pkts = Vec::with_capacity(num_pkts);
    for _ in 0..num_pkts {
        let len = u16::from_le_bytes(raw[pos..pos + 2].try_into().unwrap()) as usize;
        pos += 2;
        pkts.push(raw[pos..pos + len].to_vec());
        pos += len;
    }
    assert_eq!(pos, raw.len());
    assert_eq!(pkts.len(), 64);
    MainnetFecFixture {
        slot,
        fec_set_index,
        leader_pk,
        pkts,
    }
}

fn tracker_for_fixture(fx: &MainnetFecFixture, override_pk: Option<[u8; 32]>) -> LeaderScheduleTracker {
    let t = LeaderScheduleTracker::new();
    let pk = override_pk.unwrap_or(fx.leader_pk);
    let b58 = bs58::encode(pk).into_string();
    t.observe_slot(fx.slot);
    t.update(LeaderScheduleSnapshot {
        start_slot: fx.slot,
        slot_leaders: vec![b58],
        jito_identities: Default::default(),
        updated_at_ms: 1,
    });
    t
}

#[test]
fn mainnet_64_shreds_parse_and_share_single_merkle_root() {
    let fx = load_fixture();
    let first = parse_merkle_shred(&fx.pkts[0]).expect("first real Mainnet data shred must parse");
    assert!(first.chained);
    assert!(!first.resigned);
    assert_eq!(first.slot, fx.slot);
    assert_eq!(first.fec_set_index, fx.fec_set_index);
    for (i, pkt) in fx.pkts.iter().enumerate() {
        let p = parse_merkle_shred(pkt).unwrap_or_else(|| panic!("shred {i} failed to parse"));
        assert_eq!(p.merkle_root, first.merkle_root, "shred {i} root mismatch");
        assert_eq!(p.sig, first.sig, "shred {i} sig mismatch");
    }
}

#[cfg(feature = "grpc")]
#[test]
fn mainnet_ed25519_verification_accepts_valid_and_rejects_tampered() {
    let fx = load_fixture();
    let tracker = tracker_for_fixture(&fx, None);

    // Valid leader & unmodified shreds -> 1 FEC verified, 0 rejected
    let mut asm = ShredUdpAssembler::new(ShredUdpRecoveryMode::DataOnly, true, false);
    let stats = ShredUdpStats::default();
    let mut batches = 0usize;
    for p in &fx.pkts {
        batches += asm.ingest_packet(p, Some(&tracker), &stats).len();
    }
    assert_eq!(stats.sig_verified_fec.load(Ordering::Relaxed), 1);
    assert_eq!(stats.sig_rejected.load(Ordering::Relaxed), 0);
    assert_eq!(batches, 1);

    // 1-bit flipped signature -> rejected
    let mut bad_sig = fx.pkts[0].clone();
    bad_sig[0] ^= 0x01;
    let mut asm2 = ShredUdpAssembler::new(ShredUdpRecoveryMode::DataOnly, true, false);
    let stats2 = ShredUdpStats::default();
    assert!(asm2.ingest_packet(&bad_sig, Some(&tracker), &stats2).is_empty());
    assert_eq!(stats2.sig_rejected.load(Ordering::Relaxed), 1);

    // 1-bit flipped payload -> different Merkle root -> rejected
    let mut bad_pay = fx.pkts[0].clone();
    bad_pay[100] ^= 0x80;
    let mut asm3 = ShredUdpAssembler::new(ShredUdpRecoveryMode::DataOnly, true, false);
    let stats3 = ShredUdpStats::default();
    assert!(asm3.ingest_packet(&bad_pay, Some(&tracker), &stats3).is_empty());
    assert_eq!(stats3.sig_rejected.load(Ordering::Relaxed), 1);

    // Wrong leader pubkey -> rejected
    let mut wrong_pk = fx.leader_pk;
    wrong_pk[0] ^= 0xFF;
    let bad_tracker = tracker_for_fixture(&fx, Some(wrong_pk));
    let mut asm4 = ShredUdpAssembler::new(ShredUdpRecoveryMode::DataOnly, true, false);
    let stats4 = ShredUdpStats::default();
    assert!(asm4.ingest_packet(&fx.pkts[0], Some(&bad_tracker), &stats4).is_empty());
    assert_eq!(stats4.sig_rejected.load(Ordering::Relaxed), 1);
}

#[test]
fn synthetic_resigned_chained_merkle_variants_parse() {
    let fx = load_fixture();
    // Real Agave resigned data shred (`0xb6`) keeps packet length 1203 B (retransmitter sig in last 64 B)
    let mut data_resigned = fx.pkts[0].clone();
    data_resigned[64] = (data_resigned[64] & 0x0f) | 0xb0;
    let d_len = data_resigned.len();
    data_resigned[d_len - 64..d_len].fill(0x42);
    // Keep header size field within the smaller erasure capacity (1203 - 64 - 120 - 32 = 987)
    data_resigned[86..88].copy_from_slice(&200u16.to_le_bytes());
    let pd = parse_merkle_shred(&data_resigned).expect("0xb6 resigned data shred must parse");
    assert!(pd.chained && pd.resigned);
    assert_eq!(pd.raw.len(), 1_203);

    // Real Agave resigned coding shred (`0x76`) keeps packet length 1228 B (retransmitter sig in last 64 B)
    let mut code_resigned = fx.pkts[32].clone();
    code_resigned[64] = (code_resigned[64] & 0x0f) | 0x70;
    let c_len = code_resigned.len();
    code_resigned[c_len - 64..c_len].fill(0x24);
    let pc = parse_merkle_shred(&code_resigned).expect("0x76 resigned code shred must parse");
    assert!(pc.chained && pc.resigned);
    assert_eq!(pc.raw.len(), 1_228);
}

#[test]
fn multiregion_dedup_and_data_only_contiguous_vs_gap_fail_closed() {
    let fx = load_fixture();
    let tracker = tracker_for_fixture(&fx, None);

    // Contiguous feed twice (simulating 2 ERPC Mesh source IPs)
    let mut asm = ShredUdpAssembler::new(ShredUdpRecoveryMode::DataOnly, true, false);
    let stats = ShredUdpStats::default();
    let mut emitted = Vec::new();
    for p in &fx.pkts {
        emitted.extend(asm.ingest_packet(p, Some(&tracker), &stats));
    }
    for p in &fx.pkts {
        emitted.extend(asm.ingest_packet(p, Some(&tracker), &stats));
    }
    assert_eq!(stats.dedup_dropped.load(Ordering::Relaxed), 64);
    assert_eq!(emitted.len(), 1);
    let tx_cnt = for_each_shred_tx(&emitted[0].entries, |_| ()).expect("valid Entry batch");
    assert!(tx_cnt > 0, "expected >= 1 transaction in real Mainnet FEC set");

    // Drop 1 intermediate data shred (index 11) in data_only -> MUST fail closed (0 batches emitted)
    let mut asm_gap = ShredUdpAssembler::new(ShredUdpRecoveryMode::DataOnly, true, false);
    let stats_gap = ShredUdpStats::default();
    let mut gap_emitted = Vec::new();
    for (i, p) in fx.pkts.iter().enumerate() {
        if i == 11 {
            continue;
        }
        gap_emitted.extend(asm_gap.ingest_packet(p, Some(&tracker), &stats_gap));
    }
    assert!(gap_emitted.is_empty(), "data_only must fail closed on missing data shred");
}

#[test]
fn recover_mode_reconstructs_4_dropped_real_mainnet_data_shreds_bit_for_bit() {
    let fx = load_fixture();
    let tracker = tracker_for_fixture(&fx, None);

    // Reference contiguous entries bytes
    let mut asm_ref = ShredUdpAssembler::new(ShredUdpRecoveryMode::DataOnly, true, false);
    let stats_ref = ShredUdpStats::default();
    let mut ref_batches = Vec::new();
    for p in &fx.pkts[..32] {
        ref_batches.extend(asm_ref.ingest_packet(p, Some(&tracker), &stats_ref));
    }
    assert_eq!(ref_batches.len(), 1);

    // Direct RS(32,32) bit-for-bit test dropping positions 0, 5, 17, 31
    let dropped = [0usize, 5, 17, 31];
    let parsed_all: Vec<_> = fx.pkts.iter().map(|p| parse_merkle_shred(p).unwrap()).collect();
    let shard_len = parsed_all[0].erasure_shard().len();
    let d_present: Vec<(usize, &[u8])> = (0..32)
        .filter(|i| !dropped.contains(i))
        .map(|i| (i, parsed_all[i].erasure_shard()))
        .collect();
    let c_present: Vec<(usize, &[u8])> = (0..4)
        .map(|i| (i, parsed_all[32 + i].erasure_shard()))
        .collect();
    let rec = rs_recover_data_shards(32, 32, &d_present, &c_present, shard_len)
        .expect("RS(32,32) must recover 4 dropped shreds");
    assert_eq!(rec.len(), 4);
    for (idx, bytes) in &rec {
        assert_eq!(bytes.as_slice(), parsed_all[*idx].erasure_shard(), "shard {idx} mismatch");
    }

    // End-to-end assembler Recover mode with those 4 data shreds dropped
    let mut asm_rec = ShredUdpAssembler::new(ShredUdpRecoveryMode::Recover, true, false);
    let stats_rec = ShredUdpStats::default();
    let mut rec_batches = Vec::new();
    for (i, p) in fx.pkts.iter().enumerate() {
        if dropped.contains(&i) {
            continue;
        }
        rec_batches.extend(asm_rec.ingest_packet(p, Some(&tracker), &stats_rec));
    }
    assert_eq!(stats_rec.fec_recovered_shreds.load(Ordering::Relaxed), 4);
    assert_eq!(rec_batches.len(), 1);
    assert_eq!(rec_batches[0].entries, ref_batches[0].entries);
}

#[test]
fn slot_window_anti_dos_and_bounded_ring_eviction() {
    let fx = load_fixture();
    let tracker = tracker_for_fixture(&fx, None);
    let mut asm = ShredUdpAssembler::new(ShredUdpRecoveryMode::DataOnly, false, true);
    let stats = ShredUdpStats::default();

    // Mutate slot far into future (> ref + 16) -> dropped
    let mut future = fx.pkts[0].clone();
    future[65..73].copy_from_slice(&(fx.slot + 100).to_le_bytes());
    assert!(asm.ingest_packet(&future, Some(&tracker), &stats).is_empty());
    assert_eq!(stats.out_of_window.load(Ordering::Relaxed), 1);

    // Mutate slot into past (< ref - 2) -> dropped
    let mut past = fx.pkts[0].clone();
    past[65..73].copy_from_slice(&(fx.slot - 10).to_le_bytes());
    assert!(asm.ingest_packet(&past, Some(&tracker), &stats).is_empty());
    assert_eq!(stats.out_of_window.load(Ordering::Relaxed), 2);

    // Push 100 advancing slots without tracker cap -> active ring strictly <= 64
    for offset in 0u64..100 {
        let mut p = fx.pkts[0].clone();
        p[65..73].copy_from_slice(&(fx.slot + offset).to_le_bytes());
        let _ = asm.ingest_packet(&p, None, &stats);
    }
    assert!(asm.active_slot_count() <= 64);
}


#[cfg(feature = "grpc")]
fn sha256_simple(parts: &[&[u8]]) -> [u8; 32] {
    solana_sdk::hash::hashv(parts).to_bytes()
}

#[cfg(feature = "grpc")]
fn build_synth_merkle_fec_data(
    slot: u64,
    fec_set_index: u32,
    complete_last: bool,
    first_shred_payload: &[u8],
) -> Vec<Vec<u8>> {
    // Build 32 data shreds with proof_size = 5 (32-leaf tree, valid for pos 0..31).
    let mut leaves: Vec<Vec<u8>> = Vec::with_capacity(32);
    let proof_size = 5usize;
    let total_len = 1_203usize;
    let proof_start = total_len - proof_size * 20;
    let mut pkts = Vec::with_capacity(32);
    for pos in 0u32..32 {
        let mut pkt = vec![0u8; total_len];
        pkt[0..4].copy_from_slice(&fec_set_index.to_le_bytes());
        pkt[64] = 0x90 | (proof_size as u8);
        pkt[65..73].copy_from_slice(&slot.to_le_bytes());
        pkt[73..77].copy_from_slice(&(fec_set_index + pos).to_le_bytes());
        pkt[77..79].copy_from_slice(&50093u16.to_le_bytes());
        pkt[79..83].copy_from_slice(&fec_set_index.to_le_bytes());
        pkt[83..85].copy_from_slice(&1u16.to_le_bytes());
        let flags = if complete_last && pos == 31 { 0x40 } else { 0x00 };
        pkt[85] = flags;
        let pay: &[u8] = if pos == 0 { first_shred_payload } else { &[] };
        let size = (88 + pay.len()) as u16;
        pkt[86..88].copy_from_slice(&size.to_le_bytes());
        pkt[88..88 + pay.len()].copy_from_slice(pay);
        let h = sha256_simple(&[b"\x00SOLANA_MERKLE_SHREDS_LEAF", &pkt[64..proof_start]]);
        leaves.push(h.to_vec());
        pkts.push(pkt);
    }
    let mut levels: Vec<Vec<[u8; 32]>> = Vec::new();
    levels.push(leaves.iter().map(|v| v.as_slice().try_into().unwrap()).collect());
    while levels.last().unwrap().len() > 1 {
        let prev = levels.last().unwrap();
        let mut next = Vec::with_capacity(prev.len() / 2);
        for pair in prev.chunks(2) {
            let n = sha256_simple(&[b"\x01SOLANA_MERKLE_SHREDS_NODE", &pair[0][..20], &pair[1][..20]]);
            next.push(n);
        }
        levels.push(next);
    }
    for pos in 0usize..32 {
        let mut idx = pos;
        for lvl in 0..proof_size {
            let sib = levels[lvl][idx ^ 1];
            let off = proof_start + lvl * 20;
            pkts[pos][off..off + 20].copy_from_slice(&sib[..20]);
            idx >>= 1;
        }
    }
    pkts
}

#[cfg(feature = "grpc")]
#[test]
fn cross_fec_out_of_order_shreds_wait_cleanly_without_seg_drop() {
    let mut asm = ShredUdpAssembler::new(ShredUdpRecoveryMode::DataOnly, false, true);
    let stats = ShredUdpStats::default();
    let slot = 485_200_000u64;
    let mut tick_entry = vec![0u8; 56];
    tick_entry[0..8].copy_from_slice(&1u64.to_le_bytes());

    // Segment 0: FEC 0 (0..=31), complete at 31 -> emits batch 1.
    let fec0 = build_synth_merkle_fec_data(slot, 0, true, &tick_entry);
    let mut out0 = Vec::new();
    for p in &fec0 {
        out0.extend(asm.ingest_packet(p, None, &stats));
    }
    assert_eq!(out0.len(), 1);
    assert_eq!(stats.segments_invalid_dropped.load(Ordering::Relaxed), 0);

    // Segment 1 spans FEC 32 (32..=63, no complete flag) + FEC 64 (64..=95, complete at 95).
    // Deliver ALL of FEC 64 FIRST (out of order), then trickle in FEC 32!
    let fec32 = build_synth_merkle_fec_data(slot, 32, false, &tick_entry);
    let fec64 = build_synth_merkle_fec_data(slot, 64, true, &[]);
    let mut out1 = Vec::new();
    for p in &fec64 {
        out1.extend(asm.ingest_packet(p, None, &stats));
    }
    assert!(out1.is_empty(), "must wait for FEC 32 instead of emitting mid-entry");
    assert_eq!(stats.segments_invalid_dropped.load(Ordering::Relaxed), 0);

    for p in &fec32[..31] {
        out1.extend(asm.ingest_packet(p, None, &stats));
    }
    assert!(out1.is_empty());
    assert_eq!(stats.segments_invalid_dropped.load(Ordering::Relaxed), 0);

    // Final missing shred of FEC 32 arrives -> emits complete 32..=95 cleanly!
    out1.extend(asm.ingest_packet(&fec32[31], None, &stats));
    assert_eq!(out1.len(), 1);
    assert_eq!(stats.segments_invalid_dropped.load(Ordering::Relaxed), 0);
}
