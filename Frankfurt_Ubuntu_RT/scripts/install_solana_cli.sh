#!/bin/bash
# Install Solana CLI (Agave) via Anza official installer
set -e
echo "=== Installing Solana/Agave CLI ==="
date
sh -c "$(curl -sSfL https://release.anza.xyz/stable/install)"
# Add to PATH for this shell + ubuntu login
export PATH="$HOME/.local/share/solana/install/active_release/bin:$PATH"
echo 'export PATH="$HOME/.local/share/solana/install/active_release/bin:$PATH"' >> ~/.bashrc
echo "=== Installed ==="
solana --version
echo "DONE"
date
