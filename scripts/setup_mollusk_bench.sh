#!/usr/bin/env bash
# ==============================================================================
# scripts/setup_mollusk_bench.sh
# Creates an isolated Mollusk SVM benchmark crate OUTSIDE the main workspace
# (zero edits to workspace Cargo.toml / Cargo.lock).
#
# Usage:
#   bash scripts/setup_mollusk_bench.sh [BENCH_DIR] [ROUTER_SO_PATH]
# ==============================================================================
set -euo pipefail

BENCH_DIR="${1:-${HOME}/.cache/arb-mollusk-bench}"
ROUTER_SO="${2:-/var/lib/solana-arb/programs/arb_pinocchio_router.so}"

mkdir -p "${BENCH_DIR}/src"

cat > "${BENCH_DIR}/Cargo.toml" <<'EOF'
[package]
name = "arb-mollusk-bench"
version = "0.1.0"
edition = "2021"

[dependencies]
mollusk-svm = "=0.18.1"
solana-account = "=5.4.0"
solana-instruction = "=4.0.0"
solana-pubkey = "=4.4.0"
# Pin Agave/Solana 4.4.0 SVM transitive crates so mollusk-svm 0.18.1 resolves
# solana-svm-transaction 6.0.0 + solana-message 5.1.0 (avoiding 4.5.2 / 8.0.0 E0277).
solana-svm = "=4.4.0"
solana-program-runtime = "=4.4.0"
solana-bpf-loader-program = "=4.4.0"
solana-system-program = "=4.4.0"
solana-compute-budget = "=4.4.0"
solana-transaction-context = "=4.4.0"
solana-svm-callback = "=4.4.0"
solana-svm-feature-set = "=4.4.0"
solana-svm-log-collector = "=4.4.0"
solana-svm-timings = "=4.4.0"
solana-syscalls = "=4.4.0"
EOF

cat > "${BENCH_DIR}/src/main.rs" <<'EOF'
use mollusk_svm::Mollusk;
use solana_account::Account;
use solana_instruction::{AccountMeta, Instruction};
use solana_pubkey::Pubkey;

const TOKEN_PROGRAM_ID: Pubkey =
    Pubkey::from_str_const("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const LOADER_V3_ID: Pubkey =
    Pubkey::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");
const RAYDIUM_CPMM_ID: Pubkey =
    Pubkey::from_str_const("CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C");
const ORCA_WHIRLPOOL_ID: Pubkey =
    Pubkey::from_str_const("whirLbMiicVdio4qvUfM5KAg6Ct8VwpYzGff3uctyCc");

fn make_spl_token_account(mint: &Pubkey, owner: &Pubkey, amount: u64) -> Account {
    let mut data = vec![0u8; 165];
    data[0..32].copy_from_slice(mint.as_ref());
    data[32..64].copy_from_slice(owner.as_ref());
    data[64..72].copy_from_slice(&amount.to_le_bytes());
    data[108] = 1; // AccountState::Initialized
    Account {
        lamports: 1_488_440,
        data,
        owner: TOKEN_PROGRAM_ID,
        executable: false,
        rent_epoch: 0,
    }
}

fn encode_two_hop_own_wsol_wire(amount_in: u64, min_gross_delta: u64) -> Vec<u8> {
    // 28-byte RouteHeader + 2 * (14-byte LegView header + acct_indices)
    // Accounts table:
    //   [0] payer (signer, writable)
    //   [1] source_wsol_ata (writable)
    //   [2] mid_token_ata (writable)
    //   [3] Raydium CPMM program (executable)
    //   [4] Orca Whirlpool program (executable)
    let mut buf = Vec::with_capacity(64);
    buf.push(1); // WIRE_VERSION = 1
    buf.push(0); // flags = 0 (Own-WSOL mode, 0 Kamino)
    buf.push(2); // n_legs = 2
    buf.push(1); // source_ata_idx = 1
    buf.extend_from_slice(&amount_in.to_le_bytes());
    buf.extend_from_slice(&min_gross_delta.to_le_bytes());
    buf.extend_from_slice(&0u64.to_le_bytes()); // repay_total = 0 in Own-WSOL mode

    // Leg 0: Raydium CPMM (variant 1), WSOL(1) -> MID(2), prog_idx=3
    buf.push(1); // dex_variant = 1 (Raydium CPMM)
    buf.push(1); // a_to_b = 1
    buf.push(3); // prog_idx = 3
    buf.push(1); // in_ata_idx = 1
    buf.push(2); // out_ata_idx = 2
    buf.extend_from_slice(&0b0111u32.to_le_bytes()); // writable_mask (3 accounts)
    buf.extend_from_slice(&0b0001u32.to_le_bytes()); // signer_mask (payer at hop idx 0)
    buf.push(3); // acct_count = 3
    buf.extend_from_slice(&[0, 1, 2]);

    // Leg 1: Orca Whirlpool V2 (variant 4), MID(2) -> WSOL(1), prog_idx=4
    buf.push(4); // dex_variant = 4 (Orca Whirlpool V2)
    buf.push(0); // a_to_b = 0
    buf.push(4); // prog_idx = 4
    buf.push(2); // in_ata_idx = 2
    buf.push(1); // out_ata_idx = 1
    buf.extend_from_slice(&0b0111u32.to_le_bytes());
    buf.extend_from_slice(&0b0001u32.to_le_bytes());
    buf.push(3);
    buf.extend_from_slice(&[0, 2, 1]);
    buf
}

fn main() {
    let program_id = Pubkey::new_unique();
    let elf_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "/var/lib/solana-arb/programs/arb_pinocchio_router.so".to_string());
    let programs_dir = std::path::Path::new(&elf_path)
        .parent()
        .unwrap_or_else(|| std::path::Path::new("/var/lib/solana-arb/programs"));

    if !std::path::Path::new(&elf_path).is_file() {
        eprintln!("ELF not found at {} — build with cargo-build-sbf first", elf_path);
        std::process::exit(1);
    }

    let elf = std::fs::read(&elf_path).expect("read router ELF");
    let mut mollusk = Mollusk::default();
    // Mollusk 0.18.1 add_program takes (&Pubkey, &str); load raw ELF bytes via LoaderV3 API.
    mollusk.add_program_with_loader_and_elf(&program_id, &LOADER_V3_ID, &elf);
    println!(
        "Loaded {} ({} bytes, budget <= 20,480 B: {}) into Mollusk 0.18.1",
        elf_path,
        elf.len(),
        if elf.len() <= 20_480 { "PASS" } else { "OVER_BUDGET" }
    );

    // Register router ELF as a lightweight executable sBPF target if real DEX fixtures are absent,
    // or load actual dumped Mainnet DEX ELFs when present under `programs_dir`.
    let cpmm_so = programs_dir.join(format!("{RAYDIUM_CPMM_ID}.so"));
    let orca_so = programs_dir.join(format!("{ORCA_WHIRLPOOL_ID}.so"));
    let cpmm_elf = std::fs::read(&cpmm_so).unwrap_or_else(|_| elf.clone());
    let orca_elf = std::fs::read(&orca_so).unwrap_or_else(|_| elf.clone());
    mollusk.add_program_with_loader_and_elf(&RAYDIUM_CPMM_ID, &LOADER_V3_ID, &cpmm_elf);
    mollusk.add_program_with_loader_and_elf(&ORCA_WHIRLPOOL_ID, &LOADER_V3_ID, &orca_elf);

    let payer = Pubkey::new_unique();
    let wsol_mint = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
    let mid_mint = Pubkey::new_unique();
    let source_wsol_ata = Pubkey::new_unique();
    let mid_token_ata = Pubkey::new_unique();

    let payer_acc = Account {
        lamports: 250_000_000,
        data: Vec::new(),
        owner: Pubkey::default(),
        executable: false,
        rent_epoch: 0,
    };
    let exec_stub = |so_bytes: Vec<u8>| Account {
        lamports: 1_000_000_000,
        data: so_bytes,
        owner: LOADER_V3_ID,
        executable: true,
        rent_epoch: 0,
    };

    // 1) Measure pure router entrypoint + wire parser + SPL/Token-2022 + double allowlist pre-flight CU
    //    (pass truncated 4-byte wire payload -> deterministic `0x400 ERR_INVALID_INPUT` baseline,
    //     then full 2-hop Own-WSOL pre-flight + first CPI dispatch).
    let baseline_ix = Instruction {
        program_id,
        accounts: vec![AccountMeta::new(payer, true)],
        data: vec![1, 0, 2, 0],
    };
    let base_res = mollusk.process_instruction(&baseline_ix, &[(payer, payer_acc.clone())]);
    println!(
        "[MOLLUSK-CU] Router entrypoint + header guard baseline: {} CU (result={:?})",
        base_res.compute_units_consumed, base_res.program_result
    );

    // 2) Full 2-hop Own-WSOL pre-flight validation + CPI invocation assembly (`invoke_hop_cpi`)
    let wire = encode_two_hop_own_wsol_wire(45_000_000, 110_000);
    let route_ix = Instruction {
        program_id,
        accounts: vec![
            AccountMeta::new(payer, true),
            AccountMeta::new(source_wsol_ata, false),
            AccountMeta::new(mid_token_ata, false),
            AccountMeta::new_readonly(RAYDIUM_CPMM_ID, false),
            AccountMeta::new_readonly(ORCA_WHIRLPOOL_ID, false),
        ],
        data: wire,
    };
    let route_accounts = vec![
        (payer, payer_acc),
        (
            source_wsol_ata,
            make_spl_token_account(&wsol_mint, &payer, 45_000_000),
        ),
        (mid_token_ata, make_spl_token_account(&mid_mint, &payer, 0)),
        (RAYDIUM_CPMM_ID, exec_stub(cpmm_elf)),
        (ORCA_WHIRLPOOL_ID, exec_stub(orca_elf)),
    ];
    let route_res = mollusk.process_instruction(&route_ix, &route_accounts);
    println!(
        "[MOLLUSK-CU] Router 2-hop Own-WSOL pre-flight + CPI invoke_unchecked dispatch: {} CU (result={:?})",
        route_res.compute_units_consumed, route_res.program_result
    );
}
EOF

if command -v cargo >/dev/null 2>&1; then
  if [[ ! -f "${BENCH_DIR}/Cargo.lock" ]] || ! (cd "${BENCH_DIR}" && cargo metadata --locked --format-version 1 >/dev/null 2>&1); then
    rm -f "${BENCH_DIR}/Cargo.lock"
    (cd "${BENCH_DIR}" && cargo generate-lockfile)
  fi
fi

echo "Created isolated Mollusk 0.18.1 benchmark crate at ${BENCH_DIR}"
echo "Run:"
echo "  (cd ${BENCH_DIR} && cargo check --locked && cargo run --locked --release -- ${ROUTER_SO})"
