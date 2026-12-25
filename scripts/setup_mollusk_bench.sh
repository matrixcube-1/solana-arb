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
mollusk-svm = "0.18.1"
solana-account = "5"
solana-instruction = "4"
solana-pubkey = "4"
EOF

cat > "${BENCH_DIR}/src/main.rs" <<'EOF'
use mollusk_svm::Mollusk;
use solana_pubkey::Pubkey;

fn main() {
    let program_id = Pubkey::new_unique();
    let elf_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "/var/lib/solana-arb/programs/arb_pinocchio_router.so".to_string());
    let mut mollusk = Mollusk::default();
    if std::path::Path::new(&elf_path).is_file() {
        let elf = std::fs::read(&elf_path).expect("read router ELF");
        // Mollusk 0.18.1 2-arg add_program(&Pubkey, &[u8]) API
        mollusk.add_program(&program_id, &elf);
        println!("Loaded {} ({} bytes) into Mollusk 0.18.1", elf_path, elf.len());
    } else {
        eprintln!("ELF not found at {} — build with cargo-build-sbf first", elf_path);
    }
}
EOF

echo "Created isolated Mollusk 0.18.1 benchmark crate at ${BENCH_DIR}"
echo "Run:"
echo "  (cd ${BENCH_DIR} && cargo run --release -- ${ROUTER_SO})"
