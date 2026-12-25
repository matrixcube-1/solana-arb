//! Real sBPF `LiteSVM` integration test for the compiled `arb_pinocchio_router.so` ELF.
//!
//! On Windows (no `cargo build-sbf` sBPF toolchain installed), tests skip cleanly unless
//! `PINOCCHIO_ROUTER_REQUIRE_SBPF=1` is set. On Linux after `cargo build-sbf`, set:
//!   PINOCCHIO_ROUTER_REQUIRE_SBPF=1 PINOCCHIO_ROUTER_ELF_PATH=/var/lib/solana-arb/programs/arb_pinocchio_router.so \
//!     cargo test --locked -p arb-svm-sim --test pinocchio_router_sbpf_e2e -- --nocapture

use std::path::{Path, PathBuf};

use arb_quote_exact::store::AccountStore;
use arb_svm_sim::{InRamSvmOutcome, InRamSvmSimulator};
use solana_sdk::{
    hash::Hash,
    instruction::{AccountMeta, Instruction},
    message::{v0::Message as V0Message, VersionedMessage},
    pubkey::Pubkey,
    signature::{Keypair, Signer},
    transaction::VersionedTransaction,
};

const MAX_BUDGET_SBPF_BYTES: usize = 20_480;
const SPL_TOKEN_PROGRAM_ID: Pubkey =
    solana_sdk::pubkey!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");

fn resolve_router_elf_path() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("PINOCCHIO_ROUTER_ELF_PATH") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let candidates = [
        manifest_dir.join("../arb-pinocchio-router/target/deploy/arb_pinocchio_router.so"),
        PathBuf::from("/var/lib/solana-arb/programs/arb_pinocchio_router.so"),
    ];
    candidates.into_iter().find(|p| p.is_file())
}

fn deterministic_kp(seed_byte: u8) -> Keypair {
    let seed = [seed_byte; 32];
    solana_sdk::signature::keypair_from_seed(&seed).expect("deterministic keypair")
}

fn build_spl_token_account(mint: &Pubkey, owner: &Pubkey, amount: u64) -> Vec<u8> {
    let mut data = vec![0u8; 165];
    data[0..32].copy_from_slice(mint.as_ref());
    data[32..64].copy_from_slice(owner.as_ref());
    data[64..72].copy_from_slice(&amount.to_le_bytes());
    data[108] = 1; // AccountState::Initialized
    data
}

fn encode_two_hop_wire(
    flags: u8,
    amount_in: u64,
    min_gross_delta: u64,
    repay_total: u64,
    non_whitelisted_dex_idx: u8,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.push(1); // WIRE_VERSION = 1
    out.push(flags);
    out.push(2); // n_legs = 2
    out.push(1); // source_ata_idx = 1
    out.extend_from_slice(&amount_in.to_le_bytes());
    out.extend_from_slice(&min_gross_delta.to_le_bytes());
    out.extend_from_slice(&repay_total.to_le_bytes());

    for leg in 0..2u8 {
        let (in_ata, out_ata) = if leg == 0 { (1u8, 2u8) } else { (2u8, 1u8) };
        out.push(0); // dex_variant = RaydiumV4
        out.push(1); // a_to_b = true
        out.push(non_whitelisted_dex_idx);
        out.push(in_ata);
        out.push(out_ata);
        out.extend_from_slice(&0u32.to_le_bytes()); // writable_mask
        out.extend_from_slice(&0u32.to_le_bytes()); // signer_mask
        out.push(1); // acct_count = 1
        out.push(1); // acct_indices[0] = 1
    }
    out
}

#[test]
fn compiled_pinocchio_router_sbpf_passes_size_rent_and_litesvm_guard_execution() {
    let require_sbpf = std::env::var("PINOCCHIO_ROUTER_REQUIRE_SBPF")
        .map(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let Some(elf_path) = resolve_router_elf_path() else {
        if require_sbpf {
            panic!(
                "PINOCCHIO_ROUTER_REQUIRE_SBPF is enabled but arb_pinocchio_router.so was not found"
            );
        }
        eprintln!(
            "[SKIP] arb_pinocchio_router.so not built on this host; run Linux preflight / cargo build-sbf to execute real sBPF test."
        );
        return;
    };

    let elf_bytes = std::fs::read(&elf_path).expect("read compiled router ELF");
    assert!(
        !elf_bytes.is_empty() && elf_bytes.len() <= MAX_BUDGET_SBPF_BYTES,
        "ELF size {} bytes exceeds budget {} bytes (keeps --max-len rent low on 0.25 SOL test budget)",
        elf_bytes.len(),
        MAX_BUDGET_SBPF_BYTES
    );
    let max_len_rent_lamports =
        ((128u64 + 45 + elf_bytes.len() as u64) * 5_080) + ((128 + 36) * 5_080);
    println!(
        "[SBPF E2E] ELF={} size={}B exact_max_len_rent={}L ({:.6} SOL)",
        elf_path.display(),
        elf_bytes.len(),
        max_len_rent_lamports,
        max_len_rent_lamports as f64 / 1_000_000_000.0
    );

    let sim = InRamSvmSimulator::new_empty();
    let router_id = Pubkey::new_unique();
    let sha256 = sim
        .load_program_elf_from_path(router_id, &elf_path)
        .expect("load compiled Pinocchio sBPF ELF into LiteSVM");
    assert_eq!(sha256.len(), 64);

    let payer = deterministic_kp(11);
    let mint_a = deterministic_kp(12).pubkey();
    let mint_b = deterministic_kp(13).pubkey();
    let source_ata = deterministic_kp(14).pubkey();
    let mid_ata = deterministic_kp(15).pubkey();
    let rogue_dex = deterministic_kp(16).pubkey();

    let mut store = AccountStore::new();
    let spl_owner = SPL_TOKEN_PROGRAM_ID.to_bytes();
    store.upsert_with_full_meta(
        source_ata.to_bytes(),
        100,
        1,
        None,
        spl_owner,
        2_039_280,
        &build_spl_token_account(&mint_a, &payer.pubkey(), 100_000_000),
    );
    store.upsert_with_full_meta(
        mid_ata.to_bytes(),
        100,
        1,
        None,
        spl_owner,
        2_039_280,
        &build_spl_token_account(&mint_b, &payer.pubkey(), 0),
    );
    store.upsert_with_full_meta(
        rogue_dex.to_bytes(),
        100,
        1,
        None,
        solana_sdk::bpf_loader_upgradeable::ID.to_bytes(),
        1,
        &[],
    );

    // 1) Malformed short wire payload must revert via real sBPF entrypoint with Custom(0x400 = 1024).
    let ix_malformed = Instruction {
        program_id: router_id,
        accounts: vec![AccountMeta::new(payer.pubkey(), true)],
        data: vec![1, 0, 2, 0],
    };
    let msg_bad = V0Message::try_compile(&payer.pubkey(), &[ix_malformed], &[], Hash::new_unique())
        .expect("compile malformed router v0");
    let tx_bad = VersionedTransaction::try_new(VersionedMessage::V0(msg_bad), &[&payer]).unwrap();
    match sim.simulate_v0_from_store_with_payer_lamports(&tx_bad, &store, &[], 50_000, 250_000_000)
    {
        InRamSvmOutcome::RuntimeError { err, sim_us } => {
            assert!(
                err.contains("Custom(1024)") || err.contains("Custom(0x400)"),
                "expected Custom(1024/0x400) from sBPF wire parser, got: {err}"
            );
            println!("[SBPF E2E] Malformed payload guard verified in {sim_us} us: {err}");
        }
        other => panic!("expected RuntimeError on malformed wire payload, got {other:?}"),
    }

    // 2) Full SPL source_ata + 2-hop header targeting non-whitelisted DEX program -> Custom(0x400 = 1024).
    let wire_rogue = encode_two_hop_wire(0, 50_000_000, 10_000, 0, 3);
    let ix_rogue = Instruction {
        program_id: router_id,
        accounts: vec![
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new(source_ata, false),
            AccountMeta::new(mid_ata, false),
            AccountMeta::new_readonly(rogue_dex, false),
        ],
        data: wire_rogue,
    };
    let msg_rogue =
        V0Message::try_compile(&payer.pubkey(), &[ix_rogue], &[], Hash::new_unique())
            .expect("compile rogue dex v0");
    let tx_rogue =
        VersionedTransaction::try_new(VersionedMessage::V0(msg_rogue), &[&payer]).unwrap();
    match sim.simulate_v0_from_store_with_payer_lamports(
        &tx_rogue,
        &store,
        &[],
        100_000,
        250_000_000,
    ) {
        InRamSvmOutcome::RuntimeError { err, sim_us } => {
            assert!(
                err.contains("Custom(1024)") || err.contains("Custom(0x400)"),
                "expected Custom(1024/0x400) whitelist reject from real sBPF binary, got: {err}"
            );
            println!("[SBPF E2E] 6-DEX whitelist sBPF check verified in {sim_us} us: {err}");
        }
        other => panic!("expected RuntimeError on rogue DEX whitelist test, got {other:?}"),
    }

    // 3) P0-2 regression: unloaded 36-byte UpgradeableLoaderState::Program in AccountStore
    //    must fail closed with IncompleteState, never false RuntimeError.
    let unpreloaded_dex = Pubkey::new_unique();
    let mut prog_bytes = vec![0u8; 36];
    prog_bytes[..4].copy_from_slice(&2u32.to_le_bytes());
    prog_bytes[4..36].copy_from_slice(&Pubkey::new_unique().to_bytes());
    store.upsert_with_full_meta(
        unpreloaded_dex.to_bytes(),
        100,
        2,
        None,
        solana_sdk::bpf_loader_upgradeable::ID.to_bytes(),
        1_000_000,
        &prog_bytes,
    );
    let ix_unloaded = Instruction {
        program_id: router_id,
        accounts: vec![
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new(source_ata, false),
            AccountMeta::new(mid_ata, false),
            AccountMeta::new_readonly(unpreloaded_dex, false),
        ],
        data: encode_two_hop_wire(0, 50_000_000, 10_000, 0, 3),
    };
    let msg_unloaded =
        V0Message::try_compile(&payer.pubkey(), &[ix_unloaded], &[], Hash::new_unique()).unwrap();
    let tx_unloaded =
        VersionedTransaction::try_new(VersionedMessage::V0(msg_unloaded), &[&payer]).unwrap();
    match sim.simulate_v0_from_store_with_payer_lamports(
        &tx_unloaded,
        &store,
        &[],
        100_000,
        250_000_000,
    ) {
        InRamSvmOutcome::IncompleteState { reason, .. } => {
            println!("[SBPF E2E] Unloaded Upgradeable program guard verified: {reason}");
        }
        other => panic!("expected IncompleteState for unloaded Upgradeable program, got {other:?}"),
    }
    // 4) Privilege escalation: signer_mask demands signer on non-signer `source_ata`
    //    must be rejected by `sol_invoke_signed_c` with `PrivilegeEscalation` when
    //    the real sBPF runtime executes `invoke_unchecked`.
    let raydium_v4_id =
        solana_sdk::pubkey!("675kPX9MHTjS2zt1qfr1NYHuzeLXfQM9H24wFSUt1Mp8");
    assert!(sim.load_program_elf(raydium_v4_id, &elf_bytes));
    store.upsert_with_full_meta(
        raydium_v4_id.to_bytes(),
        100,
        1,
        None,
        solana_sdk::bpf_loader_upgradeable::ID.to_bytes(),
        1,
        &[],
    );
    let mut wire_priv = encode_two_hop_wire(0, 50_000_000, 10_000, 0, 3);
    wire_priv[28 + 9..28 + 13].copy_from_slice(&0b0001u32.to_le_bytes()); // acct_indices[0] = 1 = source_ata (non-signer)
    let ix_priv = Instruction {
        program_id: router_id,
        accounts: vec![
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new(source_ata, false),
            AccountMeta::new(mid_ata, false),
            AccountMeta::new_readonly(raydium_v4_id, false),
        ],
        data: wire_priv,
    };
    let msg_priv =
        V0Message::try_compile(&payer.pubkey(), &[ix_priv], &[], Hash::new_unique()).unwrap();
    let tx_priv =
        VersionedTransaction::try_new(VersionedMessage::V0(msg_priv), &[&payer]).unwrap();
    match sim.simulate_v0_from_store_with_payer_lamports(
        &tx_priv,
        &store,
        &[],
        100_000,
        250_000_000,
    ) {
        InRamSvmOutcome::RuntimeError { err, .. } => {
            assert!(
                err.contains("PrivilegeEscalation"),
                "expected PrivilegeEscalation from sol_invoke_signed_c, got: {err}"
            );
            println!("[SBPF E2E] PrivilegeEscalation guard verified: {err}");
        }
        other => panic!("expected RuntimeError(PrivilegeEscalation) from sol_invoke_signed_c, got {other:?}"),
    }
}


#[test]
#[ignore]
fn bench_litesvm_cow_preblock_victim_and_pinocchio_sbpf_release() {
    use arb_svm_sim::SYNTH_PREBLOCK_VICTIM_PK;
    use solana_sdk::{
        account::Account,
        signature::Signature,
        system_instruction,
    };
    use std::time::Instant;

    let elf_path = resolve_router_elf_path()
        .expect("arb_pinocchio_router.so required for release LiteSVM CoW benchmark");
    let sim = InRamSvmSimulator::new_empty();
    let router_id = Pubkey::new_unique();
    sim.load_program_elf_from_path(router_id, &elf_path)
        .expect("load compiled Pinocchio sBPF ELF into LiteSVM");

    let victim_payer = SYNTH_PREBLOCK_VICTIM_PK;
    let our_payer = deterministic_kp(41);
    let shared_acct = deterministic_kp(42).pubkey();
    let mint_a = deterministic_kp(12).pubkey();
    let mint_b = deterministic_kp(13).pubkey();
    let source_ata = deterministic_kp(14).pubkey();
    let mid_ata = deterministic_kp(15).pubkey();
    let rogue_dex = deterministic_kp(16).pubkey();

    let mut store = AccountStore::new();
    let sys_owner = solana_sdk::system_program::ID.to_bytes();
    let spl_owner = SPL_TOKEN_PROGRAM_ID.to_bytes();
    store.upsert_with_full_meta(our_payer.pubkey().to_bytes(), 100, 1, None, sys_owner, 500_000, &[]);
    store.upsert_with_full_meta(shared_acct.to_bytes(), 100, 1, None, sys_owner, 0, &[]);
    store.upsert_with_full_meta(rogue_dex.to_bytes(), 100, 1, None, sys_owner, 0, &[]);
    store.upsert_with_full_meta(
        source_ata.to_bytes(),
        100,
        1,
        None,
        spl_owner,
        2_039_280,
        &build_spl_token_account(&mint_a, &our_payer.pubkey(), 100_000_000),
    );
    store.upsert_with_full_meta(
        mid_ata.to_bytes(),
        100,
        1,
        None,
        spl_owner,
        2_039_280,
        &build_spl_token_account(&mint_b, &our_payer.pubkey(), 0),
    );

    let v_fund_ix = system_instruction::transfer(&victim_payer, &our_payer.pubkey(), 2_000_000);
    let v_fund_msg =
        V0Message::try_compile(&victim_payer, &[v_fund_ix], &[], Hash::new_unique()).unwrap();
    let v_fund_tx = VersionedTransaction {
        signatures: vec![Signature::default()],
        message: VersionedMessage::V0(v_fund_msg),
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

    let our_transfer_ix = system_instruction::transfer(&our_payer.pubkey(), &shared_acct, 1_500_000);
    let our_transfer_msg =
        V0Message::try_compile(&our_payer.pubkey(), &[our_transfer_ix], &[], Hash::new_unique())
            .unwrap();
    let our_transfer_tx =
        VersionedTransaction::try_new(VersionedMessage::V0(our_transfer_msg), &[&our_payer])
            .unwrap();

    let ix_rogue = Instruction {
        program_id: router_id,
        accounts: vec![
            AccountMeta::new(our_payer.pubkey(), true),
            AccountMeta::new(source_ata, false),
            AccountMeta::new(mid_ata, false),
            AccountMeta::new_readonly(rogue_dex, false),
        ],
        data: encode_two_hop_wire(0, 50_000_000, 10_000, 0, 3),
    };
    let msg_rogue =
        V0Message::try_compile(&our_payer.pubkey(), &[ix_rogue], &[], Hash::new_unique())
            .unwrap();
    let tx_rogue =
        VersionedTransaction::try_new(VersionedMessage::V0(msg_rogue), &[&our_payer]).unwrap();

    let report = |label: &str, mut samples: Vec<u64>| {
        samples.sort_unstable();
        let n = samples.len();
        let pct = |p: usize| -> u64 {
            let idx = (n.saturating_sub(1) * p + 50) / 100;
            samples[idx]
        };
        println!(
            "[BENCH RELEASE] {label} (n={n}): min={}us p50={}us p95={}us p99={}us max={}us",
            samples[0],
            pct(50),
            pct(95),
            pct(99),
            samples[n - 1]
        );
    };

    // (i) CoW preblock victim overlay + SOL transfer TX
    for _ in 0..20 {
        let out = sim.simulate_v0_with_preblock_victim_from_store(
            &v_fund_tx,
            &overrides,
            &our_transfer_tx,
            &store,
            &[],
            200_000,
            500_000,
        );
        assert!(matches!(out, InRamSvmOutcome::Ok { .. }));
    }
    let mut cow_transfer_us = Vec::with_capacity(200);
    for _ in 0..200 {
        let t0 = Instant::now();
        let out = sim.simulate_v0_with_preblock_victim_from_store(
            &v_fund_tx,
            &overrides,
            &our_transfer_tx,
            &store,
            &[],
            200_000,
            500_000,
        );
        let dt = t0.elapsed().as_micros() as u64;
        assert!(matches!(out, InRamSvmOutcome::Ok { .. }));
        cow_transfer_us.push(dt);
    }
    assert!(matches!(
        sim.simulate_v0_from_store_with_payer_lamports(&our_transfer_tx, &store, &[], 200_000, 500_000),
        InRamSvmOutcome::RuntimeError { .. }
    ));
    report("cow_preblock_victim_plus_transfer", cow_transfer_us);

    // (ii) CoW preblock victim overlay + compiled Pinocchio sBPF router TX
    for _ in 0..20 {
        let out = sim.simulate_v0_with_preblock_victim_from_store(
            &v_fund_tx,
            &overrides,
            &tx_rogue,
            &store,
            &[],
            200_000,
            500_000,
        );
        match out {
            InRamSvmOutcome::RuntimeError { ref err, .. }
                if err.contains("Custom(1024)") || err.contains("Custom(0x400)") => {}
            other => panic!("unexpected CoW+sBPF outcome: {other:?}"),
        }
    }
    let mut cow_sbpf_us = Vec::with_capacity(200);
    for _ in 0..200 {
        let t0 = Instant::now();
        let out = sim.simulate_v0_with_preblock_victim_from_store(
            &v_fund_tx,
            &overrides,
            &tx_rogue,
            &store,
            &[],
            200_000,
            500_000,
        );
        let dt = t0.elapsed().as_micros() as u64;
        assert!(matches!(
            out,
            InRamSvmOutcome::RuntimeError { ref err, .. }
                if err.contains("Custom(1024)") || err.contains("Custom(0x400)")
        ));
        cow_sbpf_us.push(dt);
    }
    report("cow_preblock_victim_plus_pinocchio_sbpf_whitelist", cow_sbpf_us);
}
