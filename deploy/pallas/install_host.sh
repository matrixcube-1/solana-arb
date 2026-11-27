#!/usr/bin/env bash
# ==============================================================================
# install_host.sh — Idempotent Ubuntu Host Setup for OKX Pallas (dex-solana)
# ==============================================================================
# Sets up:
#   - Dedicated unprivileged system user/group `pallas`
#   - Directory hierarchy under /opt/pallas and /etc/pallas
#   - Config templates (/etc/pallas/secrets.env @ 0600, /etc/pallas/pallas.env @ 0640)
#   - Hardened systemd service `/etc/systemd/system/pallas.service` bound to 127.0.0.1
#   - UFW loopback allow + external deny rules for ports 8080/tcp and 9100/tcp
#
# Zero inline secrets. Safe to re-run (idempotent; never overwrites existing env files).
# ==============================================================================
set -euo pipefail
umask 027

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PALLAS_USER="pallas"
PALLAS_GROUP="pallas"
INSTALL_ROOT="/opt/pallas"
ETC_DIR="/etc/pallas"
SYSTEMD_UNIT="/etc/systemd/system/pallas.service"
PALLAS_BINARY_SRC="${PALLAS_BINARY_SRC:-}"

log() {
    printf '[install_host] %s\n' "$*"
}

die() {
    printf '[install_host] ERROR: %s\n' "$*" >&2
    exit 1
}

if [ "$(id -u)" -ne 0 ]; then
    die "Must run as root (e.g., sudo ./install_host.sh)"
fi

# 1. Idempotent system group & user creation
if ! getent group "${PALLAS_GROUP}" >/dev/null 2>&1; then
    log "Creating system group: ${PALLAS_GROUP}"
    groupadd --system "${PALLAS_GROUP}"
fi

if ! id -u "${PALLAS_USER}" >/dev/null 2>&1; then
    log "Creating unprivileged system user: ${PALLAS_USER}"
    useradd --system \
        --gid "${PALLAS_GROUP}" \
        --home-dir "${INSTALL_ROOT}" \
        --no-create-home \
        --shell /usr/sbin/nologin \
        "${PALLAS_USER}"
fi

# 2. Idempotent directory layout & strict ownership/modes
log "Ensuring directory hierarchy under ${INSTALL_ROOT} and ${ETC_DIR}"
install -d -m 0755 -o root -g root "${INSTALL_ROOT}"
install -d -m 0755 -o root -g root "${INSTALL_ROOT}/bin"
install -d -m 0750 -o "${PALLAS_USER}" -g "${PALLAS_GROUP}" "${INSTALL_ROOT}/data"
install -d -m 0750 -o "${PALLAS_USER}" -g "${PALLAS_GROUP}" "${INSTALL_ROOT}/logs"
install -d -m 0750 -o root -g "${PALLAS_GROUP}" "${ETC_DIR}"

# 3. Install helper scripts into /opt/pallas/bin
if [ -f "${SCRIPT_DIR}/healthcheck.sh" ]; then
    install -m 0755 -o root -g root "${SCRIPT_DIR}/healthcheck.sh" "${INSTALL_ROOT}/bin/healthcheck.sh"
fi
if [ -f "${SCRIPT_DIR}/t1_smoke_test.py" ]; then
    install -m 0755 -o root -g root "${SCRIPT_DIR}/t1_smoke_test.py" "${INSTALL_ROOT}/bin/t1_smoke_test.py"
fi

# Optional binary installation if PALLAS_BINARY_SRC is provided
if [ -n "${PALLAS_BINARY_SRC}" ]; then
    if [ ! -f "${PALLAS_BINARY_SRC}" ]; then
        die "PALLAS_BINARY_SRC does not exist: ${PALLAS_BINARY_SRC}"
    fi
    log "Installing Pallas binary to ${INSTALL_ROOT}/bin/dex-solana"
    install -m 0755 -o root -g root "${PALLAS_BINARY_SRC}" "${INSTALL_ROOT}/bin/dex-solana"
fi

# 4. Populate config files ONLY if absent (never overwrite live operator configs)
if [ ! -f "${ETC_DIR}/secrets.env" ]; then
    log "Seeding placeholder ${ETC_DIR}/secrets.env (mode 0600, root:root)"
    install -m 0600 -o root -g root "${SCRIPT_DIR}/secrets.env.example" "${ETC_DIR}/secrets.env"
else
    log "Preserving existing ${ETC_DIR}/secrets.env (enforcing 0600 root:root)"
    chown root:root "${ETC_DIR}/secrets.env"
    chmod 0600 "${ETC_DIR}/secrets.env"
fi

if [ ! -f "${ETC_DIR}/pallas.env" ]; then
    log "Seeding placeholder ${ETC_DIR}/pallas.env (mode 0640, root:${PALLAS_GROUP})"
    install -m 0640 -o root -g "${PALLAS_GROUP}" "${SCRIPT_DIR}/pallas.env.example" "${ETC_DIR}/pallas.env"
else
    log "Preserving existing ${ETC_DIR}/pallas.env (enforcing 0640 root:${PALLAS_GROUP})"
    chown "root:${PALLAS_GROUP}" "${ETC_DIR}/pallas.env"
    chmod 0640 "${ETC_DIR}/pallas.env"
fi

# 5. Write preflight validator helper (rejects unreplaced <PLACEHOLDER> tokens & 104.238.181.77, never echoes values)
cat > "${INSTALL_ROOT}/bin/preflight_check.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail

SECRETS_FILE="/etc/pallas/secrets.env"
CONFIG_FILE="/etc/pallas/pallas.env"
BIN_PATH="/opt/pallas/bin/dex-solana"

if [ ! -x "${BIN_PATH}" ]; then
    printf '[pallas-preflight] ERROR: Binary missing or not executable at %s\n' "${BIN_PATH}" >&2
    exit 1
fi

for f in "${SECRETS_FILE}" "${CONFIG_FILE}"; do
    if [ ! -r "${f}" ]; then
        printf '[pallas-preflight] ERROR: Missing config file %s\n' "${f}" >&2
        exit 1
    fi
    # Check non-comment lines for unreplaced <...> placeholders without printing secret lines
    if grep -Eq '^[[:space:]]*[^#[:space:]].*<[A-Z0-9_]+>' "${f}"; then
        printf '[pallas-preflight] ERROR: Unreplaced <PLACEHOLDER> token detected in %s\n' "${f}" >&2
        exit 1
    fi
    # Fail closed if live Hoolink production server 104.238.181.77 (strictly out-of-scope — DO NOT TOUCH) appears anywhere in active config
    if grep -Eq '^[[:space:]]*[^#[:space:]].*104\.238\.181\.77' "${f}"; then
        printf '[pallas-preflight] ERROR: Forbidden endpoint IP detected in %s\n' "${f}" >&2
        exit 1
    fi
done

# Verify loopback binding enforcement in pallas.env
if grep -Eq '^[[:space:]]*(HOST|BIND_ADDR|METRICS_HOST)[[:space:]]*=[[:space:]]*0\.0\.0\.0' "${CONFIG_FILE}"; then
    printf '[pallas-preflight] ERROR: Wildcard 0.0.0.0 bind forbidden in %s; use 127.0.0.1\n' "${CONFIG_FILE}" >&2
    exit 1
fi
EOF
chown root:root "${INSTALL_ROOT}/bin/preflight_check.sh"
chmod 0755 "${INSTALL_ROOT}/bin/preflight_check.sh"

# 6. Install hardened systemd unit
log "Writing systemd unit: ${SYSTEMD_UNIT}"
cat > "${SYSTEMD_UNIT}" <<'EOF'
[Unit]
Description=OKX Pallas Local Solana DEX Router Daemon (dex-solana-binary)
Documentation=https://github.com/okx/dex-solana-binary
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=pallas
Group=pallas
WorkingDirectory=/opt/pallas/data

# PID 1 reads secrets.env (0600 root:root) before dropping privileges to User=pallas
Environment=HOST=127.0.0.1
Environment=BIND_ADDR=127.0.0.1
Environment=METRICS_HOST=127.0.0.1
Environment=PORT=8080
Environment=METRICS_PORT=9100
EnvironmentFile=/etc/pallas/secrets.env
EnvironmentFile=/etc/pallas/pallas.env

# Run preflight check as root (+) so it can inspect 0600 secrets.env without leaking contents
ExecStartPre=+/opt/pallas/bin/preflight_check.sh
ExecStart=/opt/pallas/bin/dex-solana

Restart=on-failure
RestartSec=3s
TimeoutStopSec=15s
LimitNOFILE=1048576

# Sandboxing & privilege hardening
NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=strict
ProtectHome=true
ProtectKernelTunables=true
ProtectKernelModules=true
ProtectControlGroups=true
RestrictSUIDSGID=true
LockPersonality=true
ReadWritePaths=/opt/pallas/data /opt/pallas/logs

StandardOutput=journal
StandardError=journal
SyslogIdentifier=pallas

[Install]
WantedBy=multi-user.target
EOF
chown root:root "${SYSTEMD_UNIT}"
chmod 0644 "${SYSTEMD_UNIT}"

if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
    log "Reloading systemd daemon"
    systemctl daemon-reload
fi

# 7. Configure UFW firewall rules (allow loopback, deny external ingress on 8080 & 9100)
if command -v ufw >/dev/null 2>&1; then
    log "Applying UFW rules: allow 127.0.0.1 loopback, deny external 8080/tcp & 9100/tcp"
    ufw allow in on lo to 127.0.0.1 port 8080 proto tcp comment 'pallas-api-loopback' >/dev/null
    ufw allow in on lo to 127.0.0.1 port 9100 proto tcp comment 'pallas-metrics-loopback' >/dev/null
    ufw deny in to any port 8080 proto tcp comment 'pallas-deny-external-8080' >/dev/null
    ufw deny in to any port 9100 proto tcp comment 'pallas-deny-external-9100' >/dev/null
    if ufw status | grep -q '^Status: active'; then
        ufw reload >/dev/null
    else
        log "NOTE: UFW rules staged. Verify SSH allow rule ('sudo ufw allow OpenSSH') before running 'sudo ufw enable'."
    fi
else
    log "WARNING: ufw not installed; install ufw ('apt-get install -y ufw') and block external ports 8080/tcp & 9100/tcp."
fi

log "Host setup complete."
log "Next steps:"
log "  1. Place verified okx/dex-solana-binary at ${INSTALL_ROOT}/bin/dex-solana (chmod 0755)"
log "  2. Populate ${ETC_DIR}/secrets.env (keep chmod 0600) and ${ETC_DIR}/pallas.env"
log "  3. Enable & start: sudo systemctl enable --now pallas.service"
log "  4. Verify readiness & Gate T1: ${INSTALL_ROOT}/bin/healthcheck.sh && python3 ${INSTALL_ROOT}/bin/t1_smoke_test.py --self-test"
