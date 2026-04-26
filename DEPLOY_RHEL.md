# DEPLOY — RHEL RT Tokyo + Frankfurt

## Prerequisites

```bash
# RHEL 9.x with kernel-rt
sudo dnf install -y kernel-rt kernel-rt-devel tuned-profiles-realtime
sudo tuned-adm profile realtime
sudo grubby --set-default /boot/vmlinuz-*rt*
# Reboot required after kernel-rt install

# Rust toolchain
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
rustup default stable

# Build dependencies
sudo dnf install -y gcc openssl-devel pkg-config protobuf-compiler
```

## Step 1: Clone and Enable Features

```bash
# On RHEL server
cd /opt
git clone <repo-url> solana-arb
cd solana-arb
```

### Enable Yellowstone gRPC (I3)

Edit `crates/arb-network/Cargo.toml`:
```toml
# Uncomment these lines:
grpc = ["dep:yellowstone-grpc-proto", "dep:yellowstone-grpc-client", "dep:prost"]

# And in [dependencies]:
prost = { workspace = true, optional = true }
yellowstone-grpc-proto = { git = "https://github.com/rpcpool/yellowstone-grpc", branch = "master", optional = true }
yellowstone-grpc-client = { git = "https://github.com/rpcpool/yellowstone-grpc", branch = "master", optional = true }
```

### Verify solana-sdk compatibility

If yellowstone pinned `solana-sdk ~2.0`, adjust workspace `Cargo.toml`:
```toml
solana-sdk = "~2.0.10"
solana-client = "~2.0.10"
```

## Step 2: Build

```bash
# Full build with all features
cargo build --release --features "arb-executor/solana,arb-network/grpc"

# Verify
cargo test --workspace --features "arb-executor/solana"
```

## Step 3: System Tuning (RHEL RT)

```bash
# Isolate CPUs 2,3,4 from scheduler
sudo grubby --update-kernel=ALL --args="isolcpus=2,3,4 nohz_full=2,3,4 rcu_nocbs=2,3,4"

# Disable THP (latency jitter)
echo never | sudo tee /sys/kernel/mm/transparent_hugepage/enabled

# Increase file descriptors
echo "* soft nofile 65536" | sudo tee -a /etc/security/limits.conf
echo "* hard nofile 65536" | sudo tee -a /etc/security/limits.conf
```

## Step 4: Create Wallet

```bash
# Generate new keypair
solana-keygen new -o /opt/solana-arb/arb-wallet.json --no-bip39-passphrase

# Fund with 0.1 SOL for gas + tips
solana transfer <WALLET_PUBKEY> 0.1 --from <FUNDING_WALLET>

# Verify
solana balance $(solana-keygen pubkey /opt/solana-arb/arb-wallet.json)
```

## Step 5: Configure

### Tokyo (primary)
```bash
cp config_tokyo.toml config.toml
# Edit:
#   wallet.keypair_path = "/opt/solana-arb/arb-wallet.json"
#   execution.dry_run = true   # START IN DRY RUN
```

### Frankfurt (secondary)
```bash
cp config_frankfurt.toml config.toml
# Same edits
```

## Step 6: Test on Devnet (Phase B)

```bash
# Use Kamino Staging program
# Edit config.toml: network.rpc_url = "https://api.devnet.solana.com"
# The staging program ID is: SLendK7ySfcEzyaFqy93gDnD3RtrpXJcnRwb6zFHJSh

# Dry run
./target/release/solana-arb config.toml
```

## Step 7: Go Live

```bash
# 1. Set dry_run = false
# 2. Start with small budget (0.05 SOL)
# 3. Monitor logs

# Run as systemd service
sudo cp solana-arb.service /etc/systemd/system/
sudo systemctl enable --now solana-arb

# Logs
journalctl -u solana-arb -f
```

## Systemd Service

Create `/etc/systemd/system/solana-arb.service`:
```ini
[Unit]
Description=Solana DEX Arbitrage Bot
After=network.target

[Service]
Type=simple
User=arb
WorkingDirectory=/opt/solana-arb
ExecStart=/opt/solana-arb/target/release/solana-arb config.toml
Restart=always
RestartSec=5
LimitNOFILE=65536
CPUAffinity=2 3 4
Nice=-20
IOSchedulingClass=realtime

[Install]
WantedBy=multi-user.target
```

## Feature Flags Summary

| Feature | Crate | Effect |
|---------|-------|--------|
| `solana` | arb-executor | Real Kamino IX, DEX Router CPI, TX compile+sign |
| `grpc` | arb-network | Real Yellowstone gRPC stream (replaces stub) |

## Verification Commands

```bash
cargo test --workspace                          # 293+ PASS
cargo test --test flaw_verification             # 19 PASS
cargo test --test production_readiness          # 37 PASS
cargo clippy --workspace                        # 0 errors
cargo audit                                     # CVE check
```
