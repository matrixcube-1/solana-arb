pub mod tokens;

use anyhow::Result;
use serde::Deserialize;
use std::fmt;
use std::path::Path;

// ── Top-level config ──

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppConfig {
    pub network: NetworkConfig,
    pub wallet: WalletConfig,
    pub hub: HubConfig,
    pub scanner: ScannerConfig,
    pub brain: BrainConfig,
    pub fees: FeesConfig,
    pub execution: ExecutionConfig,
    pub risk: RiskConfig,
    pub solver: SolverConfig,
    pub yellowstone: YellowstoneConfig,
    pub oracle: OracleConfig,
    #[serde(default)]
    pub rt: RtConfig,
    /// JX/M2a (2026-04-24): Kamino KLend flash-loan addresses.
    /// Optional to keep backward compat; defaults point at the production
    /// mainnet Main Market wSOL reserve (verified via `getProgramAccounts`
    /// against `KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD`).
    #[serde(default)]
    pub kamino: KaminoConfig,
    /// P5.4 (2026-04-28): Prometheus HTTP endpoint exposing `arb-metrics`.
    /// Disabled by default to keep behaviour bit-identical to pre-P5.4
    /// builds. Enable with `[metrics] enabled = true`.
    #[serde(default)]
    pub metrics: MetricsConfig,
    /// eRPC Geyser gRPC provider — preferred when `enabled`.
    #[serde(default)]
    pub erpc: ErpcConfig,
    /// BlockRazor transaction submission backend — preferred when `enabled`.
    #[serde(default)]
    pub blockrazor: BlockrazorConfig,
    #[serde(default)]
    pub erpc_swqos: ErpcSwqosConfig,
    /// OKX Pallas self-hosted aggregator (`okx/dex-solana-binary`) — optional.
    #[serde(default)]
    pub pallas: PallasConfig,
    /// Cycle whitelist / cascade routing configuration — optional.
    #[serde(default)]
    pub cycles: CyclesConfig,
    /// Frankfurt Pure-Integer (`0-ULP`) B2B WebSocket + OFA Dual-Mode configuration — optional.
    #[serde(default)]
    pub b2b: B2bEngineConfig,
}

impl AppConfig {
    pub fn load(path: &Path) -> Result<Self> {
        let contents = std::fs::read_to_string(path)?;
        let mut config: AppConfig = toml::from_str(&contents)?;
        config.expand_env();
        Ok(config)
    }

    /// Expand `{VAR}` and `${VAR}` placeholders across all configured URL /
    /// endpoint fields when the referenced environment variable is set and
    /// non-empty. Unset variables remain intact as `{VAR}` / `${VAR}` so
    /// [`Self::validate_live_ready`] rejects unexpanded live placeholders
    /// fail-closed instead of silently emitting empty credentials.
    pub fn expand_env(&mut self) {
        self.network.rpc_url = expand_env_placeholders(&self.network.rpc_url);
        self.network.rpc_ws_url = expand_env_placeholders(&self.network.rpc_ws_url);
        self.network.jito_block_engine_url =
            expand_env_placeholders(&self.network.jito_block_engine_url);
        self.network.okx_router_url = expand_env_placeholders(&self.network.okx_router_url);

        self.erpc.grpc_endpoint = expand_env_placeholders(&self.erpc.grpc_endpoint);
        self.erpc.rpc_endpoint = expand_env_placeholders(&self.erpc.rpc_endpoint);
        self.erpc.edge_rpc_endpoint = expand_env_placeholders(&self.erpc.edge_rpc_endpoint);
        self.erpc.shredstream_endpoint = expand_env_placeholders(&self.erpc.shredstream_endpoint);

        self.blockrazor.endpoint = expand_env_placeholders(&self.blockrazor.endpoint);

        self.pallas.base_url = expand_env_placeholders(&self.pallas.base_url);
        self.pallas.ops_url = expand_env_placeholders(&self.pallas.ops_url);

        self.yellowstone.endpoint = expand_env_placeholders(&self.yellowstone.endpoint);

        self.b2b.pinax_endpoint = expand_env_placeholders(&self.b2b.pinax_endpoint);
        self.b2b.pinax_jwt = expand_env_placeholders(&self.b2b.pinax_jwt);
        self.b2b.ofa.endpoint_url = expand_env_placeholders(&self.b2b.ofa.endpoint_url);
        self.b2b.ofa.auth_header = expand_env_placeholders(&self.b2b.ofa.auth_header);
        for ws in &mut self.b2b.ws_partners {
            ws.ws_url = expand_env_placeholders(&ws.ws_url);
            ws.auth_bearer = expand_env_placeholders(&ws.auth_bearer);
        }
    }

    /// Validate Pinocchio on-chain router configuration whenever enabled (both dry-run and live).
    pub fn validate_pinocchio_router_config(&self) -> Result<()> {
        if self.execution.pinocchio_router_enabled {
            let raw_pid = self.execution.pinocchio_router_program_id.trim();
            if raw_pid.is_empty() {
                anyhow::bail!(
                    "execution.pinocchio_router_enabled=true requires a non-empty execution.pinocchio_router_program_id"
                );
            }
            let decoded = bs58::decode(raw_pid).into_vec().map_err(|e| {
                anyhow::anyhow!(
                    "execution.pinocchio_router_program_id '{}' is invalid base58: {}",
                    raw_pid,
                    e
                )
            })?;
            if decoded.len() != 32 || decoded.iter().all(|&b| b == 0) {
                anyhow::bail!(
                    "execution.pinocchio_router_program_id '{}' must be a valid non-default 32-byte Solana pubkey",
                    raw_pid
                );
            }
            if self.execution.in_ram_svm_sim_enabled
                && self.execution.pinocchio_router_elf_path.trim().is_empty()
            {
                anyhow::bail!(
                    "execution.pinocchio_router_enabled=true with in_ram_svm_sim_enabled=true requires non-empty execution.pinocchio_router_elf_path"
                );
            }
        }
        Ok(())
    }

    /// Validate structural config invariants independent of dry-run vs live mode.
    pub fn validate(&self) -> Result<()> {
        self.erpc_swqos.validate()?;
        self.rt.validate()?;
        if !(100..=2_000).contains(&self.execution.slot_duration_ms) {
            anyhow::bail!(
                "execution.slot_duration_ms must be within 100..=2000 (got {})",
                self.execution.slot_duration_ms
            );
        }
        if self.execution.shred_swqos_max_prio_lamports > 0
            && self.execution.shred_swqos_tier2_max_prio_lamports
                > self.execution.shred_swqos_max_prio_lamports
        {
            anyhow::bail!(
                "execution.shred_swqos_tier2_max_prio_lamports ({}) must be <= execution.shred_swqos_max_prio_lamports ({})",
                self.execution.shred_swqos_tier2_max_prio_lamports,
                self.execution.shred_swqos_max_prio_lamports
            );
        }
        if self.erpc.enabled && self.erpc.udp_shreds_enabled {
            let bind = self.erpc.udp_shreds_bind.trim();
            if bind.parse::<std::net::SocketAddr>().is_err() {
                anyhow::bail!("erpc.udp_shreds_bind '{}' must be a valid ip:port", bind);
            }
            for ip in &self.erpc.udp_shreds_allow_ips {
                if ip.trim().parse::<std::net::IpAddr>().is_err() {
                    anyhow::bail!("erpc.udp_shreds_allow_ips entry '{}' is not a valid IP", ip);
                }
            }
            let mode = self.erpc.udp_shreds_recovery_mode.trim().to_ascii_lowercase();
            if !matches!(mode.as_str(), "data_only" | "data-only" | "dataonly" | "recover" | "fec" | "rs") {
                anyhow::bail!(
                    "erpc.udp_shreds_recovery_mode '{}' must be 'data_only' or 'recover'",
                    self.erpc.udp_shreds_recovery_mode
                );
            }
        }
        if !self.b2b.max_borrow_wsol.is_finite() || self.b2b.max_borrow_wsol < 0.0 {
            anyhow::bail!(
                "b2b.max_borrow_wsol must be finite and >= 0.0 (got {})",
                self.b2b.max_borrow_wsol
            );
        }
        if !self.b2b.max_borrow_usdc.is_finite() || self.b2b.max_borrow_usdc < 0.0 {
            anyhow::bail!(
                "b2b.max_borrow_usdc must be finite and >= 0.0 (got {})",
                self.b2b.max_borrow_usdc
            );
        }
        if !self.b2b.min_net_profit_usdc.is_finite() || self.b2b.min_net_profit_usdc < 0.0 {
            anyhow::bail!(
                "b2b.min_net_profit_usdc must be finite and >= 0.0 (got {})",
                self.b2b.min_net_profit_usdc
            );
        }
        if !self.fees.kamino_flash_fee_bps.is_finite()
            || !(0.0..=1_000.0).contains(&self.fees.kamino_flash_fee_bps)
        {
            anyhow::bail!(
                "fees.kamino_flash_fee_bps must be finite and within [0.0, 1000.0] (got {})",
                self.fees.kamino_flash_fee_bps
            );
        }
        if !self.brain.budget_sol.is_finite() || self.brain.budget_sol < 0.0 {
            anyhow::bail!(
                "brain.budget_sol must be finite and >= 0.0 (got {})",
                self.brain.budget_sol
            );
        }
        if self.kamino.wsol_reserve.trim().is_empty()
            || self.kamino.usdc_reserve.trim().is_empty()
            || self.kamino.wsol_reserve == self.kamino.usdc_reserve
            || self.kamino.wsol_supply_vault == self.kamino.usdc_supply_vault
            || self.kamino.wsol_fee_vault == self.kamino.usdc_fee_vault
        {
            anyhow::bail!(
                "kamino WSOL and USDC reserves/vaults must be non-empty and mutually distinct"
            );
        }
        self.validate_pinocchio_router_config()?;
        Ok(())
    }

    /// Validate that no live endpoint URL still carries an unexpanded `{...}`
    /// or `${...}` placeholder (or a dangling empty `api-key=` parameter),
    /// failing closed before the engine connects to external providers.
    pub fn validate_live_ready(&self) -> Result<()> {
        let fields: &[(&str, &str)] = &[
            ("network.rpc_url", &self.network.rpc_url),
            ("network.rpc_ws_url", &self.network.rpc_ws_url),
            ("network.jito_block_engine_url", &self.network.jito_block_engine_url),
            ("network.okx_router_url", &self.network.okx_router_url),
            ("erpc.grpc_endpoint", &self.erpc.grpc_endpoint),
            ("erpc.rpc_endpoint", &self.erpc.rpc_endpoint),
            ("erpc.edge_rpc_endpoint", &self.erpc.edge_rpc_endpoint),
            ("erpc.shredstream_endpoint", &self.erpc.shredstream_endpoint),
            ("blockrazor.endpoint", &self.blockrazor.endpoint),
            ("pallas.base_url", &self.pallas.base_url),
            ("pallas.ops_url", &self.pallas.ops_url),
            ("yellowstone.endpoint", &self.yellowstone.endpoint),
        ];

        for &(name, val) in fields {
            if contains_unexpanded_placeholder(val) {
                anyhow::bail!(
                    "unexpanded environment placeholder in {}: {}",
                    name,
                    redact_url(val)
                );
            }
            if has_empty_secret_param(val) {
                anyhow::bail!(
                    "empty credential query parameter in {}: {}",
                    name,
                    redact_url(val)
                );
            }
        }

        self.erpc_swqos.validate()?;

        if self.b2b.enabled {
            self.b2b.validate_ready(self.execution.dry_run)?;
            self.b2b.ofa.validate_ready(self.execution.dry_run)?;
        }

        if !self.execution.dry_run && self.blockrazor.enabled {
            if self.blockrazor.resolve_api_key().trim().is_empty() {
                anyhow::bail!(
                    "blockrazor.enabled=true with dry_run=false requires a non-empty BlockRazor API key"
                );
            }
        }

        if !self.execution.dry_run
            && self.execution.exact_quotes
            && self.execution.exact_max_slot_lag == 0
        {
            anyhow::bail!(
                "execution.dry_run=false with execution.exact_quotes=true requires execution.exact_max_slot_lag > 0 (recommended: 2)"
            );
        }
        if !(0.0..=25.0).contains(&self.execution.inter_leg_safety_bps)
            || !self.execution.inter_leg_safety_bps.is_finite()
        {
            anyhow::bail!(
                "execution.inter_leg_safety_bps must be within [0.0, 25.0] (got {})",
                self.execution.inter_leg_safety_bps
            );
        }
        if self.execution.inter_leg_atomic_guard > 1_000 {
            anyhow::bail!(
                "execution.inter_leg_atomic_guard must be <= 1000 (got {})",
                self.execution.inter_leg_atomic_guard
            );
        }
        self.validate_pinocchio_router_config()?;
        if !self.execution.dry_run
            && self.execution.pinocchio_router_enabled
            && self.execution.in_ram_svm_sim_enabled
        {
            let elf_p = self.execution.pinocchio_router_elf_path.trim();
            if !std::path::Path::new(elf_p).is_file() {
                anyhow::bail!(
                    "live pinocchio_router_enabled=true with in_ram_svm_sim_enabled=true requires existing ELF file at '{}'",
                    elf_p
                );
            }
        }
        if self.execution.geyser_send_enabled
            && self.execution.whale_trap_gross_lamports > 0
            && self.execution.whale_trap_max_prio_lamports == 0
        {
            let has_non_swqos_whale_rail = self.execution.jito_bundle_enabled
                || self.blockrazor.enabled
                || (self.erpc_swqos.enabled && self.erpc_swqos.tip_enabled);
            if !has_non_swqos_whale_rail {
                anyhow::bail!(
                    "execution.geyser_send_enabled=true with whale_trap_gross_lamports={} and whale_trap_max_prio_lamports=0 drops all Geyser opportunities >= {} lamports when no Jito/BlockRazor/SWQoS-tip rail is enabled (set whale_trap_gross_lamports=0 or whale_trap_max_prio_lamports > 0)",
                    self.execution.whale_trap_gross_lamports,
                    self.execution.whale_trap_gross_lamports,
                );
            }
        }

        Ok(())
    }

    pub fn profit_threshold_log(&self) -> f64 {
        (1.0 + self.brain.min_profit_threshold_pct / 100.0).ln()
    }

    pub fn synth_penalty_log(&self) -> f64 {
        (1.0 - self.brain.synth_penalty_bps / 10_000.0).ln()
    }

    /// Effective Solana RPC URL. eRPC takes precedence when enabled AND an
    /// RPC endpoint is configured — it is the configured provider —
    /// otherwise we fall back to `network.rpc_url`.
    pub fn effective_rpc_url(&self) -> String {
        if self.erpc.enabled && !self.erpc.rpc_endpoint.is_empty() {
            expand_env_placeholders(&self.erpc.rpc_endpoint)
        } else {
            expand_env_placeholders(&self.network.rpc_url)
        }
    }

    /// Effective ERPC Edge JSON-RPC URL for ERPC-exclusive calls (`getLeaderSlots`),
    /// falling back to `effective_rpc_url()` when `erpc.edge_rpc_endpoint` is empty.
    pub fn effective_edge_rpc_url(&self) -> String {
        if self.erpc.enabled && !self.erpc.edge_rpc_endpoint.trim().is_empty() {
            expand_env_placeholders(self.erpc.edge_rpc_endpoint.trim())
        } else {
            self.effective_rpc_url()
        }
    }

    /// Effective WS URL (same precedence; we keep WS from NetworkConfig —
    /// eRPC exposes no distinct WebSocket endpoint).
    pub fn effective_ws_url(&self) -> String {
        expand_env_placeholders(&self.network.rpc_ws_url)
    }

    /// [AUDIT-4 P1.2c] Declared-but-unwired config fields that were set to
    /// a non-default value — they parse and are accepted but no runtime
    /// code path reads them. Each entry is a human-readable warning.
    pub fn unwired_field_warnings(&self) -> Vec<String> {
        let mut w = Vec::new();
        if !self.erpc.shredstream_endpoint.is_empty() {
            // Wired into `frankfurt_b2b_engine` pre-block Jito ShredstreamProxy consumer.
        }
        if self.pallas.enabled {
            w.push("[pallas] enabled=true but PallasClient is not wired into the runtime".into());
        }
        if self.cycles.enabled
            || !self.cycles.hub_mints.is_empty()
            || !self.cycles.whitelist_mints.is_empty()
        {
            w.push("[cycles] is configured but no cyclic-arbitrage path reads it".into());
        }
        if !self.oracle.pyth_sol_usd_feed.is_empty() {
            w.push("[oracle] pyth_sol_usd_feed is set but no Pyth oracle client is wired".into());
        }
        if self.execution.timeout_ms != 250 {
            w.push(format!(
                "execution.timeout_ms={} is set but no runtime path reads it",
                self.execution.timeout_ms
            ));
        }
        if !self.network.okx_router_url.is_empty() {
            w.push("network.okx_router_url is set but no OKX router client is wired".into());
        }
        if self.scanner.mode != default_scanner_mode() {
            w.push(format!(
                "scanner.mode='{}' is set but no runtime path reads it",
                self.scanner.mode
            ));
        }
        if !self.network.rpc_ws_url.is_empty() {
            w.push("network.rpc_ws_url is set but no WebSocket consumer is wired".into());
        }
        if self.execution.preblock_skip_window_ms > 0 {
            // Enforced via `ShredDirtySet` pre-block write-lock collision guard in `arb-b2b-engine`.
        }
        if (self.fees.priority_fee_profit_share_pct - default_priority_fee_profit_share_pct()).abs()
            > 1e-9
        {
            w.push(format!(
                "fees.priority_fee_profit_share_pct={} is set but frankfurt_b2b_engine uses RTT-tier EV k instead",
                self.fees.priority_fee_profit_share_pct
            ));
        }
        w
    }
}

/// Mask secret query/header values (`api-key=`, `api_key=`, `apikey=`,
/// `x-token=`, `x_token=`, `token=`) and URL basic-auth credentials
/// (`scheme://user:pass@host`) to `<REDACTED>`.
///
/// Safe to apply to standalone URLs as well as full error / log messages
/// containing embedded URLs (e.g. `reqwest::Error` Display strings).
pub fn redact_url(s: &str) -> String {
    let stage1 = redact_basic_auth(s);
    redact_secret_kv(&stage1)
}

/// Alias of [`redact_url`] for scrubbing error Display strings that may embed
/// credentialed RPC/gRPC URLs.
pub fn redact_err_str(s: &str) -> String {
    redact_url(s)
}

fn redact_basic_auth(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(scheme_sep) = rest.find("://") {
        let after_scheme = scheme_sep + 3;
        out.push_str(&rest[..after_scheme]);
        rest = &rest[after_scheme..];
        let auth_end = rest
            .find(|c: char| matches!(c, '/' | '?' | '#' | ' ' | '\t' | '\r' | '\n' | ')' | '"' | '\''))
            .unwrap_or(rest.len());
        let authority = &rest[..auth_end];
        if let Some(at_pos) = authority.rfind('@') {
            let userinfo = &authority[..at_pos];
            if userinfo != "<REDACTED>" && !userinfo.is_empty() {
                out.push_str("<REDACTED>@");
                out.push_str(&authority[at_pos + 1..]);
            } else {
                out.push_str(authority);
            }
        } else {
            out.push_str(authority);
        }
        rest = &rest[auth_end..];
    }
    out.push_str(rest);
    out
}

fn redact_secret_kv(s: &str) -> String {
    const KEYS: &[&str] = &[
        "x-api-key=",
        "x_api_key=",
        "api-key=",
        "api_key=",
        "apikey=",
        "x-token=",
        "x_token=",
        "token=",
    ];
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;

    while i < bytes.len() {
        let boundary_ok = if i == 0 {
            true
        } else {
            let prev = bytes[i - 1];
            !prev.is_ascii_alphanumeric() && prev != b'_' && prev != b'-'
        };

        let mut matched_key_len = None;
        if boundary_ok {
            for key in KEYS {
                let klen = key.len();
                if i + klen <= bytes.len() && bytes[i..i + klen].eq_ignore_ascii_case(key.as_bytes())
                {
                    matched_key_len = Some(klen);
                    break;
                }
            }
        }

        if let Some(klen) = matched_key_len {
            out.push_str(&s[i..i + klen]);
            let val_start = i + klen;
            let mut val_end = val_start;
            while val_end < bytes.len() {
                let b = bytes[val_end];
                if matches!(
                    b,
                    b'&' | b'#' | b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'' | b')' | b']' | b',' | b';'
                ) {
                    break;
                }
                val_end += 1;
            }
            if val_end > val_start {
                out.push_str("<REDACTED>");
            }
            i = val_end;
        } else {
            let Some(ch) = s[i..].chars().next() else {
                break;
            };
            out.push(ch);
            i += ch.len_utf8();
        }
    }

    out
}

fn contains_unexpanded_placeholder(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if let Some(close_rel) = s[i + 1..].find('}') {
                let inner = &s[i + 1..i + 1 + close_rel];
                if !inner.is_empty()
                    && inner
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

fn has_empty_secret_param(s: &str) -> bool {
    const KEYS: &[&str] = &["?api-key=", "&api-key=", "?apikey=", "&apikey=", "?token=", "&token=", "?x-token=", "&x-token="];
    let lower = s.to_ascii_lowercase();
    for k in KEYS {
        if let Some(pos) = lower.find(k) {
            let after = pos + k.len();
            if after >= lower.len() || matches!(lower.as_bytes()[after], b'&' | b'#') {
                return true;
            }
        }
    }
    false
}

/// Expand `{VAR_NAME}` and `${VAR_NAME}` placeholders from environment
/// variables — lets secrets live in env instead of tracked TOML.
///
/// When `VAR_NAME` is unset or empty in `std::env`, the original placeholder
/// (`{VAR_NAME}` or `${VAR_NAME}`) is preserved verbatim so
/// [`AppConfig::validate_live_ready`] catches missing environment variables
/// fail-closed.
pub fn expand_env_placeholders(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        // Support `${VAR_NAME}`
        if i + 1 < bytes.len() && bytes[i] == b'$' && bytes[i + 1] == b'{' {
            if let Some(close_rel) = s[i + 2..].find('}') {
                let name = &s[i + 2..i + 2 + close_rel];
                if !name.is_empty()
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    match std::env::var(name) {
                        Ok(val) if !val.is_empty() => out.push_str(&val),
                        _ => out.push_str(&s[i..=i + 2 + close_rel]),
                    }
                    i += 2 + close_rel + 1;
                    continue;
                }
            }
        }

        // Support `{VAR_NAME}`
        if bytes[i] == b'{' {
            if let Some(close_rel) = s[i + 1..].find('}') {
                let name = &s[i + 1..i + 1 + close_rel];
                if !name.is_empty()
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    match std::env::var(name) {
                        Ok(val) if !val.is_empty() => out.push_str(&val),
                        _ => out.push_str(&s[i..=i + 1 + close_rel]),
                    }
                    i += 1 + close_rel + 1;
                    continue;
                }
            }
        }

        let Some(ch) = s[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

// ── Sub-configs ──

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetworkConfig {
    pub rpc_url: String,
    pub rpc_ws_url: String,
    pub jito_block_engine_url: String,
    pub jito_tip_accounts: Vec<String>,
    pub okx_router_url: String,
}

impl fmt::Debug for NetworkConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NetworkConfig")
            .field("rpc_url", &redact_url(&self.rpc_url))
            .field("rpc_ws_url", &redact_url(&self.rpc_ws_url))
            .field(
                "jito_block_engine_url",
                &redact_url(&self.jito_block_engine_url),
            )
            .field("jito_tip_accounts", &self.jito_tip_accounts)
            .field("okx_router_url", &redact_url(&self.okx_router_url))
            .finish()
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WalletConfig {
    pub keypair_path: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HubConfig {
    pub sol_mint: String,
    pub usdc_mint: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScannerConfig {
    /// Minimum measurable USD depth for a pool to emit graph edges.
    /// `0.0` disables. Pools with no SOL/USDC side are unmeasurable and
    /// carry `liquidity_usd = 0` — a positive floor therefore excludes
    /// them (fail-closed by design).
    pub min_pool_liquidity_usd: f64,
    /// [AUDIT-FIX LIQ] Operator-set SOL→USD price used to express pool
    /// depth in USD until the Pyth oracle lands. `0.0` (default) means
    /// "unknown": SOL-sided pools are then unmeasurable too.
    #[serde(default)]
    pub sol_usd_price: f64,
    pub max_tokens: usize,
    pub poll_interval_ms: u64,
    pub dexes: Vec<String>,
    #[serde(default = "default_scanner_mode")]
    pub mode: String,
}

fn default_scanner_mode() -> String {
    "dexscreener".into()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrainConfig {
    pub l_min: usize,
    pub l_max: usize,
    pub min_profit_threshold_pct: f64,
    pub max_candidates: usize,
    pub top_k_for_solver: usize,
    pub budget_sol: f64,
    pub max_simultaneous_cycles: usize,
    pub reference_trade_sol: f64,
    pub synth_penalty_bps: f64,
    /// [AUDIT #5] MLOFI impact coefficient applied per edge in
    /// `build_log_matrix_from_pools`: `W -= ln(1 + k·√(ref/reserve))`.
    /// `0.0` disables. `0.01` matches the pre-trade gate's `impact_k`.
    /// Default 0.0 keeps foreign TOMLs behaviour-neutral; deployment
    /// configs set it explicitly.
    #[serde(default)]
    pub mlofi_k: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeesConfig {
    pub base_tx_fee_sol: f64,
    /// [AUDIT-FIX B3] Renamed: the value now reaches
    /// `ComputeUnitPrice` which is denominated in MICRO-lamports per CU
    /// (the old `priority_fee_lamports` key was forwarded unconverted —
    /// a unit bug, inert at 0). The alias keeps stale configs loadable —
    /// an older replay binary requires the *old* key present, so
    /// deployment TOMLs carry both during transition.
    #[serde(alias = "priority_fee_lamports")]
    pub priority_fee_micro_lamports: u64,
    pub jito_tip_sol: f64,
    pub default_pool_fee_rate: f64,
    pub kamino_flash_fee_bps: f64,
    /// [JX/M5 PROD 2026-04-27] M1 fix: configurable tip / profit share.
    /// Was hardcoded to 50.0 in main.rs even though every config file
    /// already had this field (silently dropped by serde because it
    /// wasn't declared here). Range: 30-70%. Higher = more competitive
    /// for landing slot, lower = keep more profit. RPCFast checklist
    /// recommends 50-60% for HFT.
    #[serde(default = "default_tip_profit_share_pct")]
    pub tip_profit_share_pct: f64,
    /// Hard ceiling on tip in lamports (`0` = uncapped; default `250_000` lamports = `0.00025 SOL`).
    #[serde(default = "default_max_tip_lamports")]
    pub max_tip_lamports: u64,
    /// Fraction (%) of expected gross profit allocated to `SetComputeUnitPrice` on non-bundle paths.
    #[serde(default = "default_priority_fee_profit_share_pct")]
    pub priority_fee_profit_share_pct: f64,
    /// Hard ceiling on priority fee (`cu_limit * cu_price / 1e6`) in lamports on non-bundle paths.
    #[serde(default = "default_max_priority_fee_lamports")]
    pub max_priority_fee_lamports: u64,
    /// Small configurable net profit margin in lamports above `base_fee + channel_min_tip + flash_fee`.
    #[serde(default = "default_min_profit_margin_lamports")]
    pub min_profit_margin_lamports: u64,
}

fn default_tip_profit_share_pct() -> f64 {
    50.0
}
fn default_max_tip_lamports() -> u64 {
    250_000
}
fn default_priority_fee_profit_share_pct() -> f64 {
    5.0
}
fn default_max_priority_fee_lamports() -> u64 {
    50_000
}
fn default_min_profit_margin_lamports() -> u64 {
    2_000
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionConfig {
    pub max_slippage_bps: u16,
    pub timeout_ms: u64,
    pub compute_unit_limit: u32,
    pub dry_run: bool,
    /// [JX/M5 PROD 2026-04-27] M2 fix: configurable bundle rate limit.
    /// Min interval (ms) between two consecutive Jito bundle submissions.
    /// Was hardcoded to 1000 ms (1 bundle/sec). Default 200 ms (5/sec) is
    /// HFT-grade. Set to 0 to disable. Solana slot = 400 ms so 200 ms
    /// allows 2 attempts per slot which is the practical ceiling.
    #[serde(default = "default_bundle_rate_limit_ms")]
    pub bundle_rate_limit_ms: u64,
    /// Path to the operator "stop file". When it exists, the hot loop exits
    /// cleanly at the next tick boundary (kill-switch). Was hardcoded to
    /// `/opt/solana-arb/stop.txt`, which is unreachable inside
    /// containers/k8s — now configurable; default preserves legacy behavior.
    #[serde(default = "default_kill_switch_path")]
    pub kill_switch_path: String,
    /// [AUDIT-FIX DEC-PERSIST 2026-11-06] Persistent mint→decimals store.
    /// Decimals are immutable — persisting RPC-resolved values kills the
    /// per-restart `getMultipleAccounts` re-fetch storm on the priced
    /// edge endpoint. Line format: `R <mint> <decimals>`.
    #[serde(default = "default_decimals_store_path")]
    pub decimals_store_path: String,
    /// [AUDIT 2026-11-02] Pre-block staleness gate. A pool touched by an
    /// unconfirmed pre-block transaction has in-flight state — the
    /// reserves the MILP priced may already be stale. Cycles whose
    /// expanded path contains a pool touched within this window AND not
    /// yet re-confirmed by Geyser are skipped this tick. Default 800 ms
    /// ≈ 2 slots (the observed shred→confirm lag is ~300-500 ms).
    /// Set to 0 to disable (signal is still logged, never gated).
    #[serde(default = "default_preblock_skip_window_ms")]
    pub preblock_skip_window_ms: u64,
    /// [AUDIT 2026-11-03] Stale-pool TTL. A pool whose price-relevant
    /// data (account fields for CLMM; reserves incl. vault repricing
    /// for CP/DLMM) is older than this is excluded from edge-build —
    /// stale prices produce phantom cycles that fill the scan top_k
    /// (live: +98 trillion% "best" candidates, phantom depth=3e4 SOL).
    /// Default 60 s; set to 0 to disable freshness filtering.
    #[serde(default = "default_stale_pool_ttl_ms")]
    pub stale_pool_ttl_ms: u64,
    /// [F6 FIX] Pre-send simulateTransaction gate.
    #[serde(default)]
    pub simulate_before_send: bool,
    /// Optional dry-run shadow RPC check: when `true` alongside `dry_run = true`,
    /// simulates compiled V0 TXs (`replace_recent_blockhash = true`) without
    /// ever submitting on-chain.
    #[serde(default)]
    pub simulate_in_dry_run: bool,
    /// Enable zero-alloc SIMD-0385 Transaction v1 (`0x81`) egress encoding (`false` default).
    #[serde(default)]
    pub tx_v1_egress_enabled: bool,
    /// [F6 FIX] Budget of explicitly-addressed (non-ALT) accounts per TX.
    #[serde(default)]
    pub max_accounts_per_tx: usize,
    /// [F6 FIX — declared, intentionally unwired] Jito `jitodontfront`.
    #[serde(default)]
    pub jitodontfront_enabled: bool,
    /// [CALIBRATION 2026-11-05] Hot-pool scoping knobs.
    #[serde(default = "default_hot_window_ms")]
    pub hot_window_ms: u64,
    #[serde(default = "default_hot_pool_cap")]
    pub hot_pool_cap: usize,
    #[serde(default = "default_full_scan_every")]
    pub full_scan_every: u64,
    /// [FIX-2] Bit-exact quotes (`arb-quote-exact`) for sizing + gate.
    #[serde(default = "default_true")]
    pub exact_quotes: bool,
    /// Tick/bin arrays held on each side of the current one.
    #[serde(default = "default_exact_array_radius")]
    pub exact_array_radius: i32,
    /// [FIX-2] Keep the old `impact_k·√(q/depth)` AMM slippage gate on
    /// cycles that are exactly quoted.
    #[serde(default)]
    pub legacy_sqrt_slippage_gate: bool,
    /// [issue #3] Cold-start fail-closed.
    #[serde(default = "default_true")]
    pub skip_cold_start_cycles: bool,
    /// [issue #5] Maximum slot lag for `AccountStore::build_at_slot`.
    /// Recommended production value: `2` (≈ 800 ms on Solana's 400 ms slots).
    #[serde(default = "default_exact_max_slot_lag")]
    pub exact_max_slot_lag: u64,
    /// Optional pre-existing on-chain Address Lookup Table pubkey to hydrate
    /// at boot (reuses an already-paid authority ALT across restarts after
    /// on-chain owner/authority/active verification).
    #[serde(default)]
    pub alt_table_pubkey: String,
    /// Optional list of pre-existing on-chain Address Lookup Tables (owned or
    /// shared read-only Mainnet tables) hydrated together at boot for multi-ALT V0 compression.
    #[serde(default)]
    pub alt_table_pubkeys: Vec<String>,
    /// Minimum liquid SOL balance required AFTER provisioning/extending an ALT
    /// before background ALT expansion is permitted (`0.060` SOL default protects micro-canary).
    #[serde(default = "default_min_alt_extend_balance_sol")]
    pub min_alt_extend_balance_sol: f64,
    /// Inter-leg safety cushion in basis points applied strictly in cascade
    /// during exact quoting (`in_{k+1} = floor(out_k * (1 - bps/10_000)) - atomic_guard`).
    #[serde(default = "default_inter_leg_safety_bps")]
    pub inter_leg_safety_bps: f64,
    /// Fixed atomic base-unit guard subtracted from each intermediate leg output.
    #[serde(default = "default_inter_leg_atomic_guard")]
    pub inter_leg_atomic_guard: u64,
    /// Maximum simultaneous non-wSOL intermediate SPL ATAs allowed to avoid rent starvation.
    #[serde(default = "default_max_open_intermediate_atas")]
    pub max_open_intermediate_atas: usize,
    /// Close payer's wSOL ATA inline inside the atomic arb V0 TX (`FlashRepay -> CloseWsolAta -> Tip`).
    /// Defaults to `false` so persistent Own-WSOL ATAs are never accidentally closed when omitted.
    #[serde(default)]
    pub inline_close_wsol_ata: bool,
    /// DEXes (e.g. `["meteora_dlmm"]`) that participate in graph scanning, exact sizing,
    /// Multi-ALT V0 compilation, and live Mainnet `simulateTransaction` verification,
    /// but stop short of live broadcast (`[OBS-DEX]`) while pure non-observed runner-ups execute live.
    #[serde(default)]
    pub observe_only_dexes: Vec<String>,
    /// Master live-broadcast gate (`false` by default = strict `observe-only` even when `dry_run = false`).
    #[serde(default)]
    pub live_enabled: bool,
    /// Enable unauthenticated Jito `sendBundle` (`/api/v1/bundles`, `cu_price = 0`, no HTTP `[SIM]`,
    /// gated by Jito validator slot-leader schedule and `jito_bundle_min_interval_ms`).
    /// Fail-closed default `false` (100% pure ERPC mode).
    #[serde(default)]
    pub jito_bundle_enabled: bool,
    /// Client-side rate limit (ms) for unauthenticated Jito `sendBundle` (~1 req/s/IP/region = `1_050` ms).
    #[serde(default = "default_jito_bundle_min_interval_ms")]
    pub jito_bundle_min_interval_ms: u64,
    /// Output path for the per-opportunity JSONL capture journal (empty string disables).
    #[serde(default = "default_capture_journal_path")]
    pub capture_journal_path: String,
    /// Stage-2 sim-gate micro-retry delay (ms) when RPC returns `-32016` / `-32000` (`MinContextSlotNotReached`).
    #[serde(default = "default_simgate_min_slot_retry_ms")]
    pub simgate_min_slot_retry_ms: u64,
    /// Whether Stage-2 may dispatch ShredStream `PreBlockClientSwap` candidates directly before RPC simulation (`false` = shadow+ShredDirtySet guard only).
    #[serde(default)]
    pub shredstream_preblock_live_send: bool,
    /// Enable fast-path execution using persistent own-inventory WSOL ATA (omitting Kamino flash borrow/repay).
    #[serde(default)]
    pub own_wsol_enabled: bool,
    /// Enable in-RAM SVM (`LiteSVM`) pre-send simulation prior to HTTP RPC fallback on Geyser `tx_br`.
    #[serde(default = "default_true")]
    pub in_ram_svm_sim_enabled: bool,
    /// Enable local `LeaderScheduleTracker` to skip direct Jito bundle submissions on non-Jito slots.
    #[serde(default = "default_true")]
    pub leader_schedule_enabled: bool,
    /// Route multi-hop swaps through the single-instruction on-chain Pinocchio router program.
    #[serde(default)]
    pub pinocchio_router_enabled: bool,
    /// Base58 program ID of the deployed `arb-pinocchio-router` on-chain program.
    #[serde(default)]
    pub pinocchio_router_program_id: String,
    /// Local filesystem path to `arb_pinocchio_router.so` ELF loaded into `InRamSvmSimulator`.
    #[serde(default = "default_pinocchio_router_elf_path")]
    pub pinocchio_router_elf_path: String,
    /// Minimum gross profit (lamports, after flash fee, before priority fee / tip) required to dispatch (`0` = disabled).
    #[serde(default)]
    pub min_gross_profit_lamports: u64,
    /// Gross profit threshold (lamports) above which Geyser all-pay SWQoS priority fees are clamped to `whale_trap_max_prio_lamports` (`0` = disabled).
    #[serde(default)]
    pub whale_trap_gross_lamports: u64,
    /// Maximum Geyser all-pay SWQoS priority fee (lamports) when `gross_profit >= whale_trap_gross_lamports`.
    #[serde(default = "default_whale_trap_max_prio_lamports")]
    pub whale_trap_max_prio_lamports: u64,
    /// Maximum all-pay SWQoS transactions dispatched per detection slot (`0` = unlimited, `1` = strict 1 TX/slot write-lock guard).
    #[serde(default)]
    pub max_inflight_tx_per_slot: u32,
    /// Per-pool-pair cooldown in slots before re-dispatching SWQoS on the same pool pair (`0` = disabled).
    #[serde(default)]
    pub route_cooldown_slots: u64,
    /// Block Geyser all-pay SWQoS sends when target leader RTT is unknown (`None`) instead of failing open.
    #[serde(default)]
    pub fail_closed_on_unknown_rtt: bool,
    /// Maximum allowed leader RTT (ms) from Frankfurt for Geyser all-pay SWQoS sends (`25` ms default EU horizon).
    #[serde(default = "default_max_leader_rtt_ms")]
    pub max_leader_rtt_ms: u64,
    /// On `detect_slot % 4 == 3` (last slot of 4-slot rotation), require `leader(detect_slot + 1)` to also satisfy `max_leader_rtt_ms` for Geyser SWQoS sends.
    #[serde(default)]
    pub enforce_next_leader_on_last_slot: bool,
    /// Maximum projected Mainnet `SetComputeUnitLimit` allowed after 2-stage InRAM-SVM CU calibration (`0` = uncapped).
    #[serde(default = "default_max_outbound_cu_limit")]
    pub max_outbound_cu_limit: u32,
    /// Minimum gross profit (lamports, after flash fee, before priority fee / tip) required on the
    /// fast `Own-WSOL` path (`0` = fall back to `min_gross_profit_lamports`).
    #[serde(default = "default_min_gross_profit_own_wsol_lamports")]
    pub min_gross_profit_own_wsol_lamports: u64,
    /// Maximum Geyser all-pay ERPC SWQoS priority fee (lamports) for spreads below `geyser_jito_only_gross_lamports`.
    #[serde(default = "default_geyser_swqos_max_prio_lamports")]
    pub geyser_swqos_max_prio_lamports: u64,
    /// Gross profit threshold (lamports) at or above which Geyser bypasses all-pay SWQoS and
    /// routes strictly to zero-revert-cost `BlockRazor` / `Jito` rails (`0` = disabled).
    #[serde(default = "default_geyser_jito_only_gross_lamports")]
    pub geyser_jito_only_gross_lamports: u64,
    /// Maximum ShredStream pre-block ERPC SWQoS priority fee (lamports) on Tier-1 EU leaders (`RTT <= 12 ms`).
    #[serde(default = "default_shred_swqos_max_prio_lamports")]
    pub shred_swqos_max_prio_lamports: u64,
    /// Maximum ShredStream pre-block ERPC SWQoS priority fee (lamports) on Tier-2 EU leaders (`12 < RTT <= max_leader_rtt_ms`).
    #[serde(default = "default_shred_swqos_tier2_max_prio_lamports")]
    pub shred_swqos_tier2_max_prio_lamports: u64,
    /// When `false`, Geyser still updates `AccountStore`/balances/backfill in RAM,
    /// but skips outbound `+1` slot Geyser arbitrage evaluation & dispatch.
    /// Defaults to `false` (fail-closed `+0` Shred-only profile unless explicitly armed).
    #[serde(default)]
    pub geyser_send_enabled: bool,
    /// Minimum gross profit (lamports) required to co-send on public Jito (`0` = disabled).
    #[serde(default = "default_jito_min_gross_lamports")]
    pub jito_min_gross_lamports: u64,
    /// Send Jito public transactions via `/api/v1/transactions?bundleOnly=true` (`0`-cost revert protection).
    /// Fail-closed default `false` (100% pure ERPC mode).
    #[serde(default)]
    pub jito_bundle_only: bool,
    /// Nominal Solana slot duration in milliseconds (`400` ms default, validated `100..=2_000`).
    #[serde(default = "default_slot_duration_ms")]
    pub slot_duration_ms: u64,
    /// Minimum gross profit (lamports) required for ShredStream Tier-2 (`12 < RTT <= max_leader_rtt_ms`) bids.
    #[serde(default = "default_shred_tier2_min_gross_lamports")]
    pub shred_tier2_min_gross_lamports: u64,
    /// Option-B priority-fee target (lamports) on Jito co-send transactions.
    #[serde(default = "default_jito_option_b_prio_lamports")]
    pub jito_option_b_prio_lamports: u64,
}

/// Canonical Solana slot duration in milliseconds (`400` ms).
pub const DEFAULT_SLOT_DURATION_MS: u64 = 400;

fn default_slot_duration_ms() -> u64 {
    DEFAULT_SLOT_DURATION_MS
}

fn default_shred_tier2_min_gross_lamports() -> u64 {
    200_000
}

fn default_jito_option_b_prio_lamports() -> u64 {
    7_500
}

fn default_shred_swqos_tier2_max_prio_lamports() -> u64 {
    60_000
}

fn default_jito_min_gross_lamports() -> u64 {
    500_000
}

fn default_min_gross_profit_own_wsol_lamports() -> u64 {
    45_000
}

fn default_geyser_swqos_max_prio_lamports() -> u64 {
    45_000
}

fn default_geyser_jito_only_gross_lamports() -> u64 {
    800_000
}

fn default_shred_swqos_max_prio_lamports() -> u64 {
    95_000
}

fn default_whale_trap_max_prio_lamports() -> u64 {
    0
}

fn default_max_leader_rtt_ms() -> u64 {
    25
}

fn default_max_outbound_cu_limit() -> u32 {
    280_000
}

fn default_pinocchio_router_elf_path() -> String {
    "/var/lib/solana-arb/programs/arb_pinocchio_router.so".to_string()
}

fn default_simgate_min_slot_retry_ms() -> u64 {
    12
}

fn default_jito_bundle_min_interval_ms() -> u64 {
    1_050
}
fn default_capture_journal_path() -> String {
    "capture_journal.jsonl".to_string()
}

fn default_inter_leg_safety_bps() -> f64 {
    0.5
}
fn default_min_alt_extend_balance_sol() -> f64 {
    0.060
}
fn default_inter_leg_atomic_guard() -> u64 {
    2
}
fn default_max_open_intermediate_atas() -> usize {
    6
}

fn default_true() -> bool {
    true
}
fn default_exact_array_radius() -> i32 {
    3
}
fn default_exact_max_slot_lag() -> u64 {
    2
}

fn default_bundle_rate_limit_ms() -> u64 {
    200
}

fn default_hot_window_ms() -> u64 {
    2000
}

fn default_hot_pool_cap() -> usize {
    200
}

fn default_full_scan_every() -> u64 {
    150
}

/// BlockRazor's default plan caps `sendTransaction` at 3 TPS. When it is
/// the executor, the bundle rate limiter must not go below ~334 ms or the
/// provider answers 429 — this floors the configured interval up.
/// 1000 ms / 3 TPS = 333.33… → 334.
pub const BLOCKRAZOR_MIN_SEND_INTERVAL_MS: u64 = 334;

impl ExecutionConfig {
    /// Effective bundle submission interval.
    pub fn effective_bundle_rate_limit_ms(&self, blockrazor_enabled: bool) -> u64 {
        if blockrazor_enabled {
            self.bundle_rate_limit_ms
                .max(BLOCKRAZOR_MIN_SEND_INTERVAL_MS)
        } else {
            self.bundle_rate_limit_ms
        }
    }
}

fn default_kill_switch_path() -> String {
    "/opt/solana-arb/stop.txt".to_string()
}

fn default_decimals_store_path() -> String {
    "decimals_store.tsv".to_string()
}

fn default_preblock_skip_window_ms() -> u64 {
    800
}

fn default_stale_pool_ttl_ms() -> u64 {
    60_000
}

/// eRPC (erpc.global) — Yellowstone/Geyser gRPC provider.
#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErpcConfig {
    /// Master switch: when false the `[erpc]` section is ignored entirely.
    #[serde(default)]
    pub enabled: bool,
    /// Regional Geyser gRPC endpoint, e.g. "https://grpc-ams1.erpc.global".
    #[serde(default)]
    pub grpc_endpoint: String,
    /// eRPC API key. Passed as the Yellowstone `x-token` metadata.
    #[serde(default)]
    pub api_key: String,
    /// Name of an environment variable holding the API key.
    #[serde(default)]
    pub api_key_env: String,
    /// Optional RPC endpoint (e.g. Unlimited RPC node `"http://151.241.178.88:8899"` or Edge).
    #[serde(default)]
    pub rpc_endpoint: String,
    /// Optional dedicated ERPC Edge JSON-RPC endpoint for ERPC-exclusive methods such as
    /// `getLeaderSlots` (`https://edge.erpc.global?api-key={ERPC_EDGE_KEY}`); falls back to
    /// `rpc_endpoint` when empty.
    #[serde(default)]
    pub edge_rpc_endpoint: String,
    /// eRPC Direct Shreds gRPC endpoint (Jito `ShredstreamProxy` protocol).
    #[serde(default)]
    pub shredstream_endpoint: String,
    /// Legacy vault-balance RPC poller. Default OFF.
    #[serde(default)]
    pub vault_rpc_poller: bool,
    /// Session cap on estimated eRPC Edge JSON-RPC credits (`0` = unlimited).
    /// Trips a soft cold-start throttle at 80% and a hard guard at 100%.
    #[serde(default)]
    pub max_rpc_credits: u64,
    /// Opt-in background `getSlotLeaders` polling (default OFF to avoid burning
    /// Edge credits on purely cosmetic `[SLOT] leader=...` logging).
    #[serde(default)]
    pub poll_slot_leaders: bool,
    /// Poll ERPC `getLeaderSlots` (420 tokens / call, 100 slots) for measured leader latency.
    #[serde(default)]
    pub leader_slots_enabled: bool,
    #[serde(default = "default_leader_slots_refresh_secs")]
    pub leader_slots_refresh_secs: u64,
    /// ERPC observation region whose `pingToLeaders` entry is used (same metro as the server).
    #[serde(default = "default_erpc_region")]
    pub leader_slots_region: String,
    /// Enable native ERPC Premium Mesh Raw Shreds UDP ingestion (`0.0.0.0:10001`).
    #[serde(default)]
    pub udp_shreds_enabled: bool,
    /// Local UDP bind address (`ip:port`) for ERPC Raw Shreds forwarding.
    #[serde(default = "default_udp_shreds_bind")]
    pub udp_shreds_bind: String,
    /// Source IP allowlist (user-space defense-in-depth behind UFW `/32`). Empty = accept any.
    #[serde(default)]
    pub udp_shreds_allow_ips: Vec<String>,
    /// Recovery mode: `"data_only"` (lowest latency, fail-closed on gap) or `"recover"` (GF(2^8) RS(32,32)).
    #[serde(default = "default_udp_shreds_recovery_mode")]
    pub udp_shreds_recovery_mode: String,
    /// Verify leader Ed25519 signature over computed Merkle root once per FEC set.
    #[serde(default = "default_true")]
    pub udp_shreds_verify_sig: bool,
    /// Also keep gRPC ShredStream active alongside UDP Raw Shreds.
    #[serde(default)]
    pub udp_shreds_fallback_grpc: bool,
}

fn default_udp_shreds_bind() -> String {
    "0.0.0.0:10001".to_string()
}

fn default_udp_shreds_recovery_mode() -> String {
    "data_only".to_string()
}

fn default_leader_slots_refresh_secs() -> u64 {
    20
}
fn default_erpc_region() -> String {
    "frankfurt".to_string()
}

/// ERPC SWQoS Premium regions (one region and one public key per contract).
pub const ERPC_SWQOS_REGIONS: [&str; 6] =
    ["frankfurt", "amsterdam", "london", "ny", "tokyo", "singapore"];
/// Contract allowance: 50 transactions per second per key.
pub const ERPC_SWQOS_MAX_RPS: u32 = 50;
/// Minimum ERPC SWQoS block-engine tip (`erpc_sdk::swqos::MIN_TIP_LAMPORTS`), when tipping is enabled.
pub const ERPC_SWQOS_MIN_TIP_LAMPORTS: u64 = 1_000_000;

/// ERPC SWQoS Premium — pre-signed transactions over one persistent staked QUIC connection.
/// The identity keypair only authenticates the connection; it never signs a transaction.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErpcSwqosConfig {
    #[serde(default)]
    pub enabled: bool,
    /// Path to the QUIC identity keypair JSON registered in the ERPC dashboard.
    #[serde(default)]
    pub identity_path: String,
    /// Environment variable holding the identity keypair JSON (used when `identity_path` is empty).
    #[serde(default)]
    pub identity_env: String,
    #[serde(default = "default_erpc_region")]
    pub region: String,
    /// Optional `ip:port` override of the region's default QUIC entry.
    #[serde(default)]
    pub endpoint: String,
    #[serde(default = "default_erpc_swqos_max_rps")]
    pub max_rps: u32,
    /// Also dispatch ShredStream pre-block transactions (not pre-simulated, no revert protection).
    #[serde(default)]
    pub send_on_shred: bool,
    /// Optional ERPC SWQoS tip (`TIP_RECIPIENTS`, `>= 1_000_000` L). Disabled by default (`0` tip,
    /// `100%` `SetComputeUnitPrice` over staked QUIC).
    #[serde(default)]
    pub tip_enabled: bool,
    /// Minimum ERPC tip in lamports when `tip_enabled = true` (`>= 1_000_000` L).
    #[serde(default = "default_erpc_swqos_min_tip_lamports")]
    pub min_tip_lamports: u64,
}

fn default_erpc_swqos_max_rps() -> u32 {
    ERPC_SWQOS_MAX_RPS
}

fn default_erpc_swqos_min_tip_lamports() -> u64 {
    ERPC_SWQOS_MIN_TIP_LAMPORTS
}

impl Default for ErpcSwqosConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            identity_path: String::new(),
            identity_env: String::new(),
            region: default_erpc_region(),
            endpoint: String::new(),
            max_rps: default_erpc_swqos_max_rps(),
            send_on_shred: false,
            tip_enabled: false,
            min_tip_lamports: default_erpc_swqos_min_tip_lamports(),
        }
    }
}

impl ErpcSwqosConfig {
    /// Spacing between two sends, never faster than the contracted 50 RPS.
    pub fn min_send_interval_us(&self) -> u64 {
        let rps = if self.max_rps == 0 {
            ERPC_SWQOS_MAX_RPS
        } else {
            self.max_rps.min(ERPC_SWQOS_MAX_RPS)
        };
        1_000_000u64.div_ceil(u64::from(rps))
    }

    /// Fail-closed validation of an enabled section (a disabled one is always valid).
    pub fn validate(&self) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        if self.identity_path.trim().is_empty() && self.identity_env.trim().is_empty() {
            anyhow::bail!("erpc_swqos.enabled requires identity_path or identity_env");
        }
        let region = self.region.trim().to_ascii_lowercase();
        if !ERPC_SWQOS_REGIONS.contains(&region.as_str()) {
            anyhow::bail!("erpc_swqos.region '{}' is not an ERPC SWQoS region", self.region);
        }
        let endpoint = self.endpoint.trim();
        if !endpoint.is_empty() && endpoint.parse::<std::net::SocketAddr>().is_err() {
            anyhow::bail!("erpc_swqos.endpoint must be an ip:port socket address");
        }
        if self.tip_enabled && self.min_tip_lamports < ERPC_SWQOS_MIN_TIP_LAMPORTS {
            anyhow::bail!(
                "erpc_swqos.tip_enabled=true requires min_tip_lamports >= {} (got {})",
                ERPC_SWQOS_MIN_TIP_LAMPORTS,
                self.min_tip_lamports
            );
        }
        Ok(())
    }
}

impl fmt::Debug for ErpcConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let masked_key = if self.api_key.is_empty() {
            ""
        } else {
            "<REDACTED>"
        };
        f.debug_struct("ErpcConfig")
            .field("enabled", &self.enabled)
            .field("grpc_endpoint", &redact_url(&self.grpc_endpoint))
            .field("api_key", &masked_key)
            .field("api_key_env", &self.api_key_env)
            .field("rpc_endpoint", &redact_url(&self.rpc_endpoint))
            .field("edge_rpc_endpoint", &redact_url(&self.edge_rpc_endpoint))
            .field(
                "shredstream_endpoint",
                &redact_url(&self.shredstream_endpoint),
            )
            .field("vault_rpc_poller", &self.vault_rpc_poller)
            .field("max_rpc_credits", &self.max_rpc_credits)
            .field("poll_slot_leaders", &self.poll_slot_leaders)
            .field("leader_slots_enabled", &self.leader_slots_enabled)
            .field("leader_slots_refresh_secs", &self.leader_slots_refresh_secs)
            .field("leader_slots_region", &self.leader_slots_region)
            .field("udp_shreds_enabled", &self.udp_shreds_enabled)
            .field("udp_shreds_bind", &self.udp_shreds_bind)
            .field("udp_shreds_allow_ips", &self.udp_shreds_allow_ips)
            .field("udp_shreds_recovery_mode", &self.udp_shreds_recovery_mode)
            .field("udp_shreds_verify_sig", &self.udp_shreds_verify_sig)
            .field("udp_shreds_fallback_grpc", &self.udp_shreds_fallback_grpc)
            .finish()
    }
}

impl ErpcConfig {
    /// Resolved API key: literal `api_key` first, then `api_key_env`.
    /// Empty result means "no token" (IP-whitelist mode).
    pub fn resolve_api_key(&self) -> String {
        if !self.api_key.is_empty() {
            return self.api_key.clone();
        }
        if !self.api_key_env.is_empty() {
            return std::env::var(&self.api_key_env).unwrap_or_default();
        }
        String::new()
    }
}

/// BlockRazor (blockrazor.io) — low-latency transaction submission backend.
#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockrazorConfig {
    /// Master switch: when false, Jito submission is unchanged.
    #[serde(default)]
    pub enabled: bool,
    /// Regional base endpoint, e.g. "https://frankfurt.solana.blockrazor.io".
    #[serde(default)]
    pub endpoint: String,
    /// BlockRazor API key, sent as the `apikey` HTTP header.
    #[serde(default)]
    pub api_key: String,
    /// Name of an environment variable holding the API key.
    #[serde(default)]
    pub api_key_env: String,
    /// Submission mode: "fast" (default) or "sandwichMitigation".
    #[serde(default = "default_br_mode")]
    pub mode: String,
    /// sandwichMitigation only: consecutive whitelist-validator slots (3-13).
    #[serde(default = "default_br_safe_window")]
    pub safe_window: u32,
    /// revertProtection=true guarantees the TX does not fail on-chain.
    #[serde(default)]
    pub revert_protection: bool,
    /// Contracted `sendTransaction` rate (`0` = 3 TPS starter plan; raise to 25 on the pro plan).
    #[serde(default)]
    pub max_tps: u32,
}

impl fmt::Debug for BlockrazorConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let masked_key = if self.api_key.is_empty() {
            ""
        } else {
            "<REDACTED>"
        };
        f.debug_struct("BlockrazorConfig")
            .field("enabled", &self.enabled)
            .field("endpoint", &redact_url(&self.endpoint))
            .field("api_key", &masked_key)
            .field("api_key_env", &self.api_key_env)
            .field("mode", &self.mode)
            .field("safe_window", &self.safe_window)
            .field("revert_protection", &self.revert_protection)
            .field("max_tps", &self.max_tps)
            .finish()
    }
}

fn default_br_mode() -> String {
    "fast".to_string()
}
fn default_br_safe_window() -> u32 {
    3
}

impl BlockrazorConfig {
    /// Minimum spacing between two `sendTransaction` calls for the contracted TPS
    /// (`ceil(1000 / max_tps)`, `max_tps` clamped to `1..=100`, `0` = 3 TPS).
    pub fn min_send_interval_ms(&self) -> u64 {
        if self.max_tps == 0 {
            return BLOCKRAZOR_MIN_SEND_INTERVAL_MS;
        }
        1_000u64.div_ceil(u64::from(self.max_tps.clamp(1, 100)))
    }

    /// Resolved API key: literal `api_key` first, then `api_key_env`.
    pub fn resolve_api_key(&self) -> String {
        if !self.api_key.is_empty() {
            return self.api_key.clone();
        }
        if !self.api_key_env.is_empty() {
            return std::env::var(&self.api_key_env).unwrap_or_default();
        }
        String::new()
    }
}

/// OKX Pallas (`okx/dex-solana-binary`) self-hosted router configuration.
///
/// Verified two-port layout:
/// - `base_url` (`PORT`, default `http://127.0.0.1:8080`):
///   `POST /swap-instruction`, `POST /swap`, `GET /program-id-to-label`, `POST /evict-pools`
/// - `ops_url` (`METRICS_PORT`, default `http://127.0.0.1:9100`):
///   `GET /health`, `GET /ready`, `GET /status`, `GET /metrics`
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PallasConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_pallas_base_url")]
    pub base_url: String,
    #[serde(default = "default_pallas_ops_url")]
    pub ops_url: String,
    #[serde(default = "default_pallas_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_pallas_slippage_pct")]
    pub slippage_percent: String,
    #[serde(default = "default_pallas_exec_mode")]
    pub execution_mode: String,
    #[serde(default)]
    pub enable_cyclic_arbitrage: bool,
    #[serde(default)]
    pub use_okx_sa: bool,
    #[serde(default)]
    pub direct_route: bool,
    #[serde(default)]
    pub dex_ids: String,
    #[serde(default = "default_pallas_max_slot_lag")]
    pub max_slot_lag: u64,
    #[serde(default = "default_pallas_max_fee_diff_bps")]
    pub max_fee_diff_bps: f64,
    #[serde(default = "default_true")]
    pub shadow_mode: bool,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub api_key_env: String,
}

impl Default for PallasConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            base_url: default_pallas_base_url(),
            ops_url: default_pallas_ops_url(),
            timeout_ms: default_pallas_timeout_ms(),
            slippage_percent: default_pallas_slippage_pct(),
            execution_mode: default_pallas_exec_mode(),
            enable_cyclic_arbitrage: false,
            use_okx_sa: false,
            direct_route: false,
            dex_ids: String::new(),
            max_slot_lag: default_pallas_max_slot_lag(),
            max_fee_diff_bps: default_pallas_max_fee_diff_bps(),
            shadow_mode: true,
            api_key: String::new(),
            api_key_env: String::new(),
        }
    }
}

impl fmt::Debug for PallasConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let masked_key = if self.api_key.is_empty() {
            ""
        } else {
            "<REDACTED>"
        };
        f.debug_struct("PallasConfig")
            .field("enabled", &self.enabled)
            .field("base_url", &redact_url(&self.base_url))
            .field("ops_url", &redact_url(&self.ops_url))
            .field("timeout_ms", &self.timeout_ms)
            .field("slippage_percent", &self.slippage_percent)
            .field("execution_mode", &self.execution_mode)
            .field("enable_cyclic_arbitrage", &self.enable_cyclic_arbitrage)
            .field("use_okx_sa", &self.use_okx_sa)
            .field("direct_route", &self.direct_route)
            .field("dex_ids", &self.dex_ids)
            .field("max_slot_lag", &self.max_slot_lag)
            .field("max_fee_diff_bps", &self.max_fee_diff_bps)
            .field("shadow_mode", &self.shadow_mode)
            .field("api_key", &masked_key)
            .field("api_key_env", &self.api_key_env)
            .finish()
    }
}

impl PallasConfig {
    pub fn resolve_api_key(&self) -> String {
        if !self.api_key.is_empty() {
            return self.api_key.clone();
        }
        if !self.api_key_env.is_empty() {
            return std::env::var(&self.api_key_env).unwrap_or_default();
        }
        String::new()
    }
}

fn default_pallas_base_url() -> String {
    "http://127.0.0.1:8080".to_string()
}
fn default_pallas_ops_url() -> String {
    "http://127.0.0.1:9100".to_string()
}
fn default_pallas_timeout_ms() -> u64 {
    100
}
fn default_pallas_slippage_pct() -> String {
    "0.5".to_string()
}
fn default_pallas_exec_mode() -> String {
    "singleTx".to_string()
}
fn default_pallas_max_slot_lag() -> u64 {
    1
}
fn default_pallas_max_fee_diff_bps() -> f64 {
    0.5
}

/// Cycle token whitelist & cascade configuration (`[cycles]` in `config_pallas.toml`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CyclesConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub hub_mints: Vec<String>,
    #[serde(default)]
    pub whitelist_mints: Vec<String>,
    #[serde(default = "default_cycles_max_hops")]
    pub max_hops: usize,
    #[serde(default = "default_true")]
    pub use_max_in_cascade: bool,
}

impl Default for CyclesConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hub_mints: Vec::new(),
            whitelist_mints: Vec::new(),
            max_hops: default_cycles_max_hops(),
            use_max_in_cascade: true,
        }
    }
}

fn default_cycles_max_hops() -> usize {
    4
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RiskConfig {
    pub min_hub_balance_sol: f64,
    pub max_consecutive_failures: u32,
    pub failure_cooldown_ms: u64,
    #[serde(default = "default_risk_state_path")]
    pub state_path: String,
    #[serde(default = "default_max_revert_rate_pct")]
    pub max_revert_rate_pct: f64,
    /// Optional cumulative realized loss breaker in SOL (`0.0` = disabled).
    #[serde(default)]
    pub max_daily_loss_sol: f64,
    /// Optional per-session in-memory realized loss stop in lamports (`0` = disabled; e.g. `3_000_000` = `0.003 SOL`).
    #[serde(default)]
    pub max_session_loss_lamports: u64,
    /// Trip a permanent automatic circuit-breaker (`CIRCUIT_BREAKER_TRIPPED`) after
    /// `max_consecutive_failures` consecutive failed/losing executions.
    #[serde(default)]
    pub circuit_breaker_on_max_failures: bool,
}

fn default_max_revert_rate_pct() -> f64 {
    100.0
}

fn default_risk_state_path() -> String {
    "risk_state.json".to_string()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SolverConfig {
    pub mip_time_limit: f64,
    pub mip_rel_gap: f64,
    pub min_profit_threshold_solver: f64,
    pub latency_budget_ms: f64,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct YellowstoneConfig {
    pub endpoint: String,
    #[serde(default)]
    pub x_token: String,
    #[serde(default = "default_commitment")]
    pub commitment: String,
    #[serde(default = "default_reconnect_delay")]
    pub reconnect_delay_ms: u64,
    #[serde(default = "default_buffer_capacity")]
    pub buffer_capacity: usize,
    #[serde(default = "default_grpc_timeout")]
    pub grpc_timeout_ms: u64,
    #[serde(default = "default_http_timeout")]
    pub http_timeout_ms: u64,
    #[serde(default)]
    pub pool_accounts: Vec<String>,
    /// Runtime-forwarded `scanner.dexes` allowlist so Geyser owner subscriptions
    /// skip unrequested high-churn valuation venues (`pumpswap`).
    #[serde(skip)]
    pub allowed_dexes: Vec<String>,
}

impl fmt::Debug for YellowstoneConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let masked_tok = if self.x_token.is_empty() {
            ""
        } else {
            "<REDACTED>"
        };
        f.debug_struct("YellowstoneConfig")
            .field("endpoint", &redact_url(&self.endpoint))
            .field("x_token", &masked_tok)
            .field("commitment", &self.commitment)
            .field("reconnect_delay_ms", &self.reconnect_delay_ms)
            .field("buffer_capacity", &self.buffer_capacity)
            .field("grpc_timeout_ms", &self.grpc_timeout_ms)
            .field("http_timeout_ms", &self.http_timeout_ms)
            .field("pool_accounts", &self.pool_accounts)
            .finish()
    }
}

fn default_commitment() -> String {
    "processed".into()
}
fn default_reconnect_delay() -> u64 {
    1000
}
fn default_buffer_capacity() -> usize {
    32768
}
fn default_grpc_timeout() -> u64 {
    5000
}
fn default_http_timeout() -> u64 {
    200
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OracleConfig {
    #[serde(default)]
    pub pyth_sol_usd_feed: String,
    #[serde(default = "default_pyth_max_confidence")]
    pub pyth_max_confidence_bps: f64,
    #[serde(default = "default_pyth_max_age")]
    pub pyth_max_age_ms: u64,
}

fn default_pyth_max_confidence() -> f64 {
    50.0
}
fn default_pyth_max_age() -> u64 {
    2000
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RtConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_brain_cpu")]
    pub brain_cpu: usize,
    #[serde(default = "default_network_cpu")]
    pub network_cpu: usize,
    /// Optional dedicated core for `fra-shred-dec` on `>= 5`-core hosts (`None` = co-locate on `network_cpu` below `fra-shred-udp` FIFO priority).
    #[serde(default)]
    pub decode_cpu: Option<usize>,
    #[serde(default = "default_execution_cpu")]
    pub execution_cpu: usize,
    #[serde(default = "default_brain_priority")]
    pub brain_priority: i32,
    #[serde(default)]
    pub mlockall: bool,
    #[serde(default = "default_prefault_stack")]
    pub prefault_stack_bytes: usize,
}

impl Default for RtConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            brain_cpu: default_brain_cpu(),
            network_cpu: default_network_cpu(),
            decode_cpu: None,
            execution_cpu: default_execution_cpu(),
            brain_priority: default_brain_priority(),
            mlockall: false,
            prefault_stack_bytes: default_prefault_stack(),
        }
    }
}

impl RtConfig {
    /// Validate RT CPU core assignments against a given `online_cpus` count when `self.enabled`.
    pub fn validate_with_online_cpus(&self, online_cpus: usize) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        let mut roles: [(&str, usize); 4] = [
            ("rt.brain_cpu", self.brain_cpu),
            ("rt.network_cpu", self.network_cpu),
            ("rt.execution_cpu", self.execution_cpu),
            ("rt.decode_cpu", usize::MAX),
        ];
        let count = if let Some(decode_cpu) = self.decode_cpu {
            roles[3].1 = decode_cpu;
            4
        } else {
            3
        };
        for &(role, cpu) in &roles[..count] {
            if cpu >= 1024 || cpu >= online_cpus {
                anyhow::bail!(
                    "{role}={cpu} is out of bounds (online_cpus={online_cpus}, max_cpu_setsize=1024)"
                );
            }
        }
        for i in 0..count {
            for j in (i + 1)..count {
                if roles[i].1 == roles[j].1 {
                    anyhow::bail!(
                        "colliding RT CPU core {}: {} and {} must use distinct cores",
                        roles[i].1,
                        roles[i].0,
                        roles[j].0
                    );
                }
            }
        }
        Ok(())
    }

    /// Validate RT CPU core assignments against the host's online parallelism.
    pub fn validate(&self) -> Result<()> {
        let online_cpus = std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1);
        self.validate_with_online_cpus(online_cpus)
    }
}

fn default_brain_cpu() -> usize {
    1
}
fn default_network_cpu() -> usize {
    2
}
fn default_execution_cpu() -> usize {
    3
}
fn default_brain_priority() -> i32 {
    90
}
fn default_prefault_stack() -> usize {
    8_388_608
}

// ═════════════════════════════════════════════════════════════════════════
// JX/M2a (2026-04-24): KaminoConfig — flash-loan addresses for Main Market.
// ═════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KaminoConfig {
    /// KLend program id — `KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD` on mainnet.
    #[serde(default = "default_kamino_program")]
    pub program: String,

    /// Main Market account — `7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF`.
    #[serde(default = "default_kamino_main_market")]
    pub main_market: String,

    /// wSOL reserve account inside `main_market` —
    /// `d4A2prbA2whesmvHaL88BH6Ewn5N4bTSU2Ze8P6Bc4Q`.
    #[serde(default = "default_kamino_wsol_reserve")]
    pub wsol_reserve: String,

    /// Reserve's wSOL supply vault —
    /// `GafNuUXj9rxGLn4y79dPu6MHSuPWeJR6UtTWuexpGh3U`.
    #[serde(default = "default_kamino_wsol_supply_vault")]
    pub wsol_supply_vault: String,

    /// Reserve's fee receiver vault —
    /// `3JNof8s453bwG5UqiXBLJc77NRQXezYYEBbk3fqnoKph`. Receives the 0.1 bp
    /// flash-loan fee on every successful Kamino flash loan.
    #[serde(default = "default_kamino_wsol_fee_vault")]
    pub wsol_fee_vault: String,

    /// USDC reserve account inside `main_market` —
    /// `D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59` (~39.5M USDC liquidity).
    #[serde(default = "default_kamino_usdc_reserve")]
    pub usdc_reserve: String,

    /// Reserve's USDC supply vault —
    /// `Bgq7trRgVMeq33yt235zM2onQ4bRDBsY5EWiTetF4qw6`.
    #[serde(default = "default_kamino_usdc_supply_vault")]
    pub usdc_supply_vault: String,

    /// Reserve's USDC fee receiver vault —
    /// `BbDUrk1bVtSixgQsPLBJFZEF7mwGstnD5joA1WzYvYFX`.
    #[serde(default = "default_kamino_usdc_fee_vault")]
    pub usdc_fee_vault: String,
}

impl Default for KaminoConfig {
    fn default() -> Self {
        Self {
            program: default_kamino_program(),
            main_market: default_kamino_main_market(),
            wsol_reserve: default_kamino_wsol_reserve(),
            wsol_supply_vault: default_kamino_wsol_supply_vault(),
            wsol_fee_vault: default_kamino_wsol_fee_vault(),
            usdc_reserve: default_kamino_usdc_reserve(),
            usdc_supply_vault: default_kamino_usdc_supply_vault(),
            usdc_fee_vault: default_kamino_usdc_fee_vault(),
        }
    }
}

fn default_kamino_program() -> String {
    "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD".into()
}
fn default_kamino_main_market() -> String {
    "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF".into()
}
fn default_kamino_wsol_reserve() -> String {
    "d4A2prbA2whesmvHaL88BH6Ewn5N4bTSU2Ze8P6Bc4Q".into()
}
fn default_kamino_wsol_supply_vault() -> String {
    "GafNuUXj9rxGLn4y79dPu6MHSuPWeJR6UtTWuexpGh3U".into()
}
fn default_kamino_wsol_fee_vault() -> String {
    "3JNof8s453bwG5UqiXBLJc77NRQXezYYEBbk3fqnoKph".into()
}
fn default_kamino_usdc_reserve() -> String {
    "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59".into()
}
fn default_kamino_usdc_supply_vault() -> String {
    "Bgq7trRgVMeq33yt235zM2onQ4bRDBsY5EWiTetF4qw6".into()
}
fn default_kamino_usdc_fee_vault() -> String {
    "BbDUrk1bVtSixgQsPLBJFZEF7mwGstnD5joA1WzYvYFX".into()
}

// ═════════════════════════════════════════════════════════════════════════
// P5.4 (2026-04-28): MetricsConfig — Prometheus HTTP endpoint
// ═════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricsConfig {
    #[serde(default)]
    pub enabled: bool,

    #[serde(default = "default_metrics_bind")]
    pub bind: String,
}

impl Default for MetricsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind: default_metrics_bind(),
        }
    }
}

fn default_metrics_bind() -> String {
    "127.0.0.1:9091".into()
}

// ═════════════════════════════════════════════════════════════════════════
// Frankfurt Pure-Integer (`0-ULP`) B2B WebSocket + OFA Dual-Mode Config
// ═════════════════════════════════════════════════════════════════════════

/// Official Kolibrio Solana Orderflow Service regional endpoint in Frankfurt (`docs.kolibrio.xyz`).
pub const KOLIBRIO_OFA_ENDPOINT_FRA: &str = "https://fra-sol-rpc.kolibr.io/";
/// Official Kolibrio Solana Orderflow Service main/global endpoint in Amsterdam (`docs.kolibrio.xyz`).
pub const KOLIBRIO_OFA_ENDPOINT_GLOBAL: &str = "https://sol-rpc.kolibr.io/";
/// Official Kolibrio Solana Orderflow Service regional endpoint in New York (`docs.kolibrio.xyz`).
pub const KOLIBRIO_OFA_ENDPOINT_NY: &str = "https://ny-sol-rpc.kolibr.io/";
/// Official Kolibrio Solana Orderflow Service regional endpoint in Salt Lake City (`docs.kolibrio.xyz`).
pub const KOLIBRIO_OFA_ENDPOINT_SLC: &str = "https://slc-sol-rpc.kolibr.io/";
/// Official Kolibrio Solana Orderflow Service regional endpoint in Tokyo (`docs.kolibrio.xyz`).
pub const KOLIBRIO_OFA_ENDPOINT_TOKYO: &str = "https://tokyo-sol-rpc.kolibr.io/";

fn normalize_kolibrio_cfg_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return KOLIBRIO_OFA_ENDPOINT_FRA.to_string();
    }
    let upgraded = trimmed
        .replacen("://fra-solana.kolibr.io", "://fra-sol-rpc.kolibr.io", 1)
        .replacen("://sol-rpc.kolibri.io", "://sol-rpc.kolibr.io", 1);
    if let Some(scheme_idx) = upgraded.find("://") {
        let after_scheme = &upgraded[scheme_idx + 3..];
        let q_idx = after_scheme.find(['?', '#']);
        let authority_and_path = match q_idx {
            Some(pos) => &after_scheme[..pos],
            None => after_scheme,
        };
        if !authority_and_path.contains('/') {
            return match q_idx {
                Some(pos) => {
                    let abs_q = scheme_idx + 3 + pos;
                    format!("{}/{}", &upgraded[..abs_q], &upgraded[abs_q..])
                }
                None => format!("{upgraded}/"),
            };
        }
    }
    upgraded
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct B2bEngineConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_pinax_endpoint")]
    pub pinax_endpoint: String,
    #[serde(default)]
    pub pinax_jwt: String,
    #[serde(default = "default_pinax_jwt_env")]
    pub pinax_jwt_env: String,
    #[serde(default = "default_curator_refresh_secs")]
    pub curator_refresh_secs: u64,
    /// When `true`, freeze `GraphCurator` (`PoolUniverse` & Geyser subscription) after Epoch 2 warm-up.
    #[serde(default)]
    pub freeze_after_warmup: bool,
    #[serde(default = "default_curator_max_pools")]
    pub max_curated_pools: usize,
    #[serde(default)]
    pub revshare_default_recipient: String,
    #[serde(default)]
    pub allow_usdc_borrow: bool,
    /// Flash-loan / inventory ceiling per cycle in SOL (`0` = derive from `brain.budget_sol`).
    #[serde(default)]
    pub max_borrow_wsol: f64,
    /// Flash-loan ceiling per cycle in USDC (`0` = legacy `budget_sol * sol_usd_price`).
    /// The live Kamino vault (99.5% of available liquidity) always clamps it further.
    #[serde(default)]
    pub max_borrow_usdc: f64,
    /// Minimum net profit kept on USDC-borrowed cycles, in USDC (`0` = solver default `0.003`).
    #[serde(default)]
    pub min_net_profit_usdc: f64,
    #[serde(default)]
    pub ws_partners: Vec<B2bWsPartnerConfig>,
    #[serde(default)]
    pub ofa: B2bOfaConfig,
    #[serde(default)]
    pub monitor: B2bMonitorConfig,
}

impl Default for B2bEngineConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            pinax_endpoint: default_pinax_endpoint(),
            pinax_jwt: String::new(),
            pinax_jwt_env: default_pinax_jwt_env(),
            curator_refresh_secs: default_curator_refresh_secs(),
            freeze_after_warmup: false,
            max_curated_pools: default_curator_max_pools(),
            revshare_default_recipient: String::new(),
            allow_usdc_borrow: false,
            max_borrow_wsol: 0.0,
            max_borrow_usdc: 0.0,
            min_net_profit_usdc: 0.0,
            ws_partners: Vec::new(),
            ofa: B2bOfaConfig::default(),
            monitor: B2bMonitorConfig::default(),
        }
    }
}

impl B2bEngineConfig {
    pub fn resolve_pinax_jwt(&self) -> String {
        if !self.pinax_jwt.trim().is_empty() {
            return self.pinax_jwt.clone();
        }
        if !self.pinax_jwt_env.trim().is_empty() {
            if let Ok(v) = std::env::var(&self.pinax_jwt_env) {
                if !v.trim().is_empty() {
                    return v;
                }
            }
        }
        String::new()
    }

    /// Validate B2B OFA + WS partner endpoints and credential placeholders.
    pub fn validate_ready(&self, dry_run: bool) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        if !dry_run {
            if contains_unexpanded_placeholder(&self.pinax_endpoint) {
                anyhow::bail!(
                    "unexpanded environment placeholder in b2b.pinax_endpoint: {}",
                    redact_url(&self.pinax_endpoint)
                );
            }
            if contains_unexpanded_placeholder(&self.pinax_jwt) {
                anyhow::bail!("unexpanded environment placeholder in b2b.pinax_jwt");
            }
        }
        self.ofa.validate_ready(dry_run)?;
        for (idx, ws) in self.ws_partners.iter().enumerate() {
            ws.validate_ready(dry_run)
                .map_err(|e| anyhow::anyhow!("b2b.ws_partners[{idx}]: {e}"))?;
        }
        Ok(())
    }
}

impl fmt::Debug for B2bEngineConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("B2bEngineConfig")
            .field("enabled", &self.enabled)
            .field("pinax_endpoint", &redact_url(&self.pinax_endpoint))
            .field(
                "pinax_jwt",
                &if self.pinax_jwt.is_empty() { "" } else { "<REDACTED>" },
            )
            .field("pinax_jwt_env", &self.pinax_jwt_env)
            .field("curator_refresh_secs", &self.curator_refresh_secs)
            .field("freeze_after_warmup", &self.freeze_after_warmup)
            .field("max_curated_pools", &self.max_curated_pools)
            .field("revshare_default_recipient", &self.revshare_default_recipient)
            .field("allow_usdc_borrow", &self.allow_usdc_borrow)
            .field("max_borrow_wsol", &self.max_borrow_wsol)
            .field("max_borrow_usdc", &self.max_borrow_usdc)
            .field("min_net_profit_usdc", &self.min_net_profit_usdc)
            .field("ws_partners", &self.ws_partners)
            .field("ofa", &self.ofa)
            .field("monitor", &self.monitor)
            .finish()
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct B2bWsPartnerConfig {
    /// `"kolibrio"`, `"flowra"`, or `"bilateral"`
    pub kind: String,
    pub ws_url: String,
    #[serde(default)]
    pub auth_bearer: String,
    #[serde(default)]
    pub revshare_recipient: String,
    #[serde(default = "default_flowra_max_bps")]
    pub flowra_max_rebate_bps: u16,
    #[serde(default = "default_bilateral_bps")]
    pub bilateral_partner_rebate_bps: u16,
}

impl Default for B2bWsPartnerConfig {
    fn default() -> Self {
        Self {
            kind: "kolibrio".to_string(),
            ws_url: String::new(),
            auth_bearer: String::new(),
            revshare_recipient: String::new(),
            flowra_max_rebate_bps: default_flowra_max_bps(),
            bilateral_partner_rebate_bps: default_bilateral_bps(),
        }
    }
}

impl B2bWsPartnerConfig {
    pub fn is_kolibrio(&self) -> bool {
        matches!(
            self.kind.trim().to_ascii_lowercase().as_str(),
            "kolibrio" | "kolibrio_ws" | "kolibrio_ofa" | "kolibrio_fra"
        )
    }

    /// Resolve literal `auth_bearer`, falling back to `KOLIBRIO_WS_TOKEN` / `KOLIBRIO_AUTH_HEADER`
    /// environment variables for Kolibrio partners when `auth_bearer` is unset.
    pub fn resolve_auth_bearer(&self) -> Option<String> {
        let trimmed = self.auth_bearer.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
        if self.is_kolibrio() {
            for env_key in ["KOLIBRIO_WS_TOKEN", "KOLIBRIO_AUTH_HEADER"] {
                if let Ok(val) = std::env::var(env_key) {
                    let v = val.trim();
                    if !v.is_empty() {
                        return Some(v.to_string());
                    }
                }
            }
        }
        None
    }

    pub fn validate_ready(&self, dry_run: bool) -> Result<()> {
        let k = self.kind.trim().to_ascii_lowercase();
        if !matches!(
            k.as_str(),
            "kolibrio"
                | "kolibrio_ws"
                | "kolibrio_ofa"
                | "kolibrio_fra"
                | "flowra"
                | "flowra_ooa"
                | "bilateral"
                | "sender"
                | "tg_bot"
        ) {
            anyhow::bail!("unknown B2B WS partner kind '{}'", self.kind);
        }
        let url = self.ws_url.trim();
        if !(url.starts_with("wss://") || url.starts_with("ws://")) {
            anyhow::bail!(
                "B2B WS partner '{}' requires ws:// or wss:// URL (got {})",
                self.kind,
                redact_url(url)
            );
        }
        if !dry_run {
            if contains_unexpanded_placeholder(url) {
                anyhow::bail!(
                    "unexpanded environment placeholder in ws_url: {}",
                    redact_url(url)
                );
            }
            if has_empty_secret_param(url) {
                anyhow::bail!(
                    "empty credential query parameter in ws_url: {}",
                    redact_url(url)
                );
            }
            if contains_unexpanded_placeholder(&self.auth_bearer) {
                anyhow::bail!("unexpanded environment placeholder in auth_bearer");
            }
        }
        Ok(())
    }
}

impl fmt::Debug for B2bWsPartnerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("B2bWsPartnerConfig")
            .field("kind", &self.kind)
            .field("ws_url", &redact_url(&self.ws_url))
            .field(
                "auth_bearer",
                &if self.auth_bearer.is_empty() { "" } else { "<REDACTED>" },
            )
            .field("revshare_recipient", &self.revshare_recipient)
            .field("flowra_max_rebate_bps", &self.flowra_max_rebate_bps)
            .field("bilateral_partner_rebate_bps", &self.bilateral_partner_rebate_bps)
            .finish()
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct B2bOfaConfig {
    #[serde(default)]
    pub enabled: bool,
    /// `"kolibrio"`, `"helius"`, or `"bloxroute"`
    #[serde(default = "default_ofa_provider")]
    pub provider: String,
    #[serde(default = "default_ofa_endpoint")]
    pub endpoint_url: String,
    #[serde(default)]
    pub auth_header: String,
    #[serde(default)]
    pub rev_recv_address: String,
    #[serde(default)]
    pub backrun_only: bool,
    #[serde(default = "default_ofa_prio_micro")]
    pub priority_micro_lamports: u64,
    #[serde(default = "default_ofa_timeout_ms")]
    pub timeout_ms: u64,
    /// Kolibrio `tx_broadcast_mode` (`""` = automatic, `"public"`, `"jito"`, `"tips_rebate"`,
    /// `"subsidy"`, or `"backrun_only"`).
    #[serde(default)]
    pub broadcast_mode: String,
    /// Optional auction hold delay (`delay_ms=<MS>` on Kolibrio OFA query string).
    #[serde(default)]
    pub delay_ms: Option<u64>,
    /// Optional malicious-leader protection override (`frontrun_protection=true|false`).
    #[serde(default)]
    pub frontrun_protection: Option<bool>,
}

impl Default for B2bOfaConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: default_ofa_provider(),
            endpoint_url: default_ofa_endpoint(),
            auth_header: String::new(),
            rev_recv_address: String::new(),
            backrun_only: false,
            priority_micro_lamports: default_ofa_prio_micro(),
            timeout_ms: default_ofa_timeout_ms(),
            broadcast_mode: String::new(),
            delay_ms: None,
            frontrun_protection: None,
        }
    }
}

impl B2bOfaConfig {
    pub fn is_kolibrio(&self) -> bool {
        matches!(
            self.provider.trim().to_ascii_lowercase().as_str(),
            "kolibrio" | "kolibrio_fra" | "kolibrio_ofa"
        )
    }

    /// Return the normalized OFA endpoint URL (upgrading legacy `fra-solana.kolibr.io`
    /// hostnames to the official `https://fra-sol-rpc.kolibr.io/` endpoint when `is_kolibrio()`).
    pub fn normalized_endpoint_url(&self) -> String {
        if self.is_kolibrio() {
            normalize_kolibrio_cfg_url(&self.endpoint_url)
        } else {
            self.endpoint_url.trim().to_string()
        }
    }

    /// Resolve literal `auth_header` (Kolibrio `Authorization` GUID / Bearer / API key),
    /// falling back to `KOLIBRIO_AUTH_HEADER` or `KOLIBRIO_API_KEY` env vars when `is_kolibrio()`.
    pub fn resolve_auth_header(&self) -> Option<String> {
        let trimmed = self.auth_header.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
        if self.is_kolibrio() {
            for env_key in ["KOLIBRIO_AUTH_HEADER", "KOLIBRIO_API_KEY"] {
                if let Ok(val) = std::env::var(env_key) {
                    let v = val.trim();
                    if !v.is_empty() {
                        return Some(v.to_string());
                    }
                }
            }
        }
        None
    }

    pub fn validate_ready(&self, dry_run: bool) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        let prov = self.provider.trim().to_ascii_lowercase();
        if !matches!(
            prov.as_str(),
            "kolibrio" | "kolibrio_fra" | "kolibrio_ofa" | "helius" | "bloxroute"
        ) {
            anyhow::bail!(
                "unknown b2b.ofa.provider '{}' (expected 'kolibrio', 'helius', or 'bloxroute')",
                self.provider
            );
        }
        if prov == "helius" && self.backrun_only {
            anyhow::bail!(
                "b2b.ofa.provider='helius' does not support backrun_only=true (no server-side hold queue)"
            );
        }
        let url = self.normalized_endpoint_url();
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            anyhow::bail!(
                "b2b.ofa.endpoint_url must start with https:// or http:// (got {})",
                redact_url(&url)
            );
        }
        if !dry_run {
            if contains_unexpanded_placeholder(&url) {
                anyhow::bail!(
                    "unexpanded environment placeholder in b2b.ofa.endpoint_url: {}",
                    redact_url(&url)
                );
            }
            if has_empty_secret_param(&url) {
                anyhow::bail!(
                    "empty credential query parameter in b2b.ofa.endpoint_url: {}",
                    redact_url(&url)
                );
            }
            if contains_unexpanded_placeholder(&self.auth_header) {
                anyhow::bail!("unexpanded environment placeholder in b2b.ofa.auth_header");
            }
        }
        let mode = self.broadcast_mode.trim().to_ascii_lowercase();
        if !mode.is_empty()
            && !matches!(
                mode.as_str(),
                "public" | "jito" | "tips_rebate" | "subsidy" | "backrun_only"
            )
        {
            anyhow::bail!(
                "unknown b2b.ofa.broadcast_mode '{}' (expected 'public', 'jito', 'tips_rebate', 'subsidy', or 'backrun_only')",
                self.broadcast_mode
            );
        }
        if !dry_run
            && self.is_kolibrio()
            && matches!(mode.as_str(), "jito" | "subsidy" | "tips_rebate")
            && self.resolve_auth_header().is_none()
            && !url.contains("api_key=")
        {
            anyhow::bail!(
                "b2b.ofa.broadcast_mode='{}' requires Authorization/api_key auth on Kolibrio",
                self.broadcast_mode
            );
        }
        Ok(())
    }
}

impl fmt::Debug for B2bOfaConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("B2bOfaConfig")
            .field("enabled", &self.enabled)
            .field("provider", &self.provider)
            .field("endpoint_url", &redact_url(&self.endpoint_url))
            .field(
                "auth_header",
                &if self.auth_header.is_empty() { "" } else { "<REDACTED>" },
            )
            .field("rev_recv_address", &self.rev_recv_address)
            .field("backrun_only", &self.backrun_only)
            .field("priority_micro_lamports", &self.priority_micro_lamports)
            .field("timeout_ms", &self.timeout_ms)
            .field("broadcast_mode", &self.broadcast_mode)
            .field("delay_ms", &self.delay_ms)
            .field("frontrun_protection", &self.frontrun_protection)
            .finish()
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct B2bMonitorConfig {
    #[serde(default = "default_b2b_wal_jsonl")]
    pub wal_jsonl_path: String,
    #[serde(default = "default_b2b_sqlite_sql")]
    pub sqlite_sql_log_path: String,
    #[serde(default = "default_b2b_tui_interval_secs")]
    pub tui_refresh_secs: u64,
}

impl Default for B2bMonitorConfig {
    fn default() -> Self {
        Self {
            wal_jsonl_path: default_b2b_wal_jsonl(),
            sqlite_sql_log_path: default_b2b_sqlite_sql(),
            tui_refresh_secs: default_b2b_tui_interval_secs(),
        }
    }
}

fn default_pinax_endpoint() -> String {
    "https://api.pinax.network".into()
}
fn default_pinax_jwt_env() -> String {
    "THEGRAPH_TOKEN_API_JWT".into()
}
fn default_curator_refresh_secs() -> u64 {
    480
}
fn default_curator_max_pools() -> usize {
    1_500
}
fn default_flowra_max_bps() -> u16 {
    9_000
}
fn default_bilateral_bps() -> u16 {
    8_000
}
fn default_ofa_provider() -> String {
    "kolibrio".into()
}
fn default_ofa_endpoint() -> String {
    KOLIBRIO_OFA_ENDPOINT_FRA.into()
}
fn default_ofa_prio_micro() -> u64 {
    1_000
}
fn default_ofa_timeout_ms() -> u64 {
    250
}
fn default_b2b_wal_jsonl() -> String {
    "logs/trades_b2b_wal.jsonl".into()
}
fn default_b2b_sqlite_sql() -> String {
    "logs/trades_b2b_sqlite.sql".into()
}
fn default_b2b_tui_interval_secs() -> u64 {
    15
}

// ── Constants ──

pub const SOL_MINT: &str = "So11111111111111111111111111111111111111112";
pub const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
/// [AUDIT-4 P2.4d] USD Tether mainnet mint — USD-anchored like USDC ($1)
/// in `pool_liquidity_usd` so USDT-sided pools aren't "unmeasurable".
pub const USDT_MINT: &str = "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB";

pub const KAMINO_MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
pub const KAMINO_PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";

/// The 8 OFFICIAL Jito tip accounts, verbatim from
/// https://docs.jito.wtf/lowlatencytxnsend/#response-example-tips.
pub const JITO_TIP_ACCOUNTS: &[&str] = &[
    "96gYZGLnJYVFmbjzopPSU6QiEV5fGqZNyN9nmNhvrZU5",
    "HFqU5x63VTqvQss8hp11i4wVV8bD44PvwucfZ2bU7gRe",
    "Cw8CFyM9FkoMi7K7Crf6HNQqf4uEMzpKw6QNghXLvLkY",
    "ADaUMid9yfUytqMBgopwjb2DTLSokTSzL1zt6iGPaS49",
    "DfXygSm4jCyNCybVYYK6DwvWqjKee8pbDmJGcLWNDXjh",
    "ADuUkR4vqLUMWXxW9gh6D6L8pMSawimctcNZ5pGwDcEt",
    "DttWaMuVvTiduZRnguLF7jNxTgiMBZ1hyAumKUiL2KRL",
    "3AVi9Tg9Uo68tJfuvoKvqKNWKkC5wPdSSdeBnizKZ6jT",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v37_blockrazor_send_interval_follows_max_tps() {
        let with_tps = |max_tps: u32| BlockrazorConfig {
            max_tps,
            ..BlockrazorConfig::default()
        };
        // Unset (0) keeps the 3 TPS starter plan: 1000 / 3 rounded up.
        assert_eq!(with_tps(0).min_send_interval_ms(), 334);
        assert_eq!(with_tps(3).min_send_interval_ms(), BLOCKRAZOR_MIN_SEND_INTERVAL_MS);
        assert_eq!(with_tps(25).min_send_interval_ms(), 40);
        assert_eq!(with_tps(7).min_send_interval_ms(), 143);
        // Absurd values are clamped to 100 TPS.
        assert_eq!(with_tps(5_000).min_send_interval_ms(), 10);
        let parsed: BlockrazorConfig = toml::from_str("enabled = true\nmax_tps = 25").unwrap();
        assert_eq!(parsed.min_send_interval_ms(), 40);
    }

    #[test]
    fn v37_b2b_borrow_caps_and_usdc_floor_parse_from_toml_and_default_to_zero() {
        let legacy: B2bEngineConfig = toml::from_str("enabled = true").unwrap();
        assert_eq!(legacy.max_borrow_wsol, 0.0);
        assert_eq!(legacy.max_borrow_usdc, 0.0);
        assert_eq!(legacy.min_net_profit_usdc, 0.0);
        let cfg: B2bEngineConfig = toml::from_str(
            "max_borrow_wsol = 3000.0\nmax_borrow_usdc = 500000.0\nmin_net_profit_usdc = 0.25",
        )
        .unwrap();
        assert_eq!(cfg.max_borrow_wsol, 3_000.0);
        assert_eq!(cfg.max_borrow_usdc, 500_000.0);
        assert_eq!(cfg.min_net_profit_usdc, 0.25);
    }

    #[test]
    fn v37_erpc_swqos_config_defaults_and_fail_closed_validation() {
        let d = ErpcSwqosConfig::default();
        assert!(!d.enabled);
        assert_eq!(d.region, "frankfurt");
        assert_eq!(d.max_rps, 50);
        assert!(!d.send_on_shred);
        assert_eq!(d.min_send_interval_us(), 20_000);
        // Disabled sections never fail validation.
        assert!(d.validate().is_ok());

        let enabled = |f: &dyn Fn(&mut ErpcSwqosConfig)| {
            let mut c = ErpcSwqosConfig {
                enabled: true,
                identity_path: "/etc/solana-arb/erpc-swqos-identity.json".into(),
                ..ErpcSwqosConfig::default()
            };
            f(&mut c);
            c
        };
        assert!(enabled(&|_| {}).validate().is_ok());
        // No QUIC identity => refuse to start the rail.
        assert!(enabled(&|c| c.identity_path.clear()).validate().is_err());
        assert!(enabled(&|c| {
            c.identity_path.clear();
            c.identity_env = "ERPC_SWQOS_IDENTITY".into();
        })
        .validate()
        .is_ok());
        assert!(enabled(&|c| c.region = "mars".into()).validate().is_err());
        assert!(enabled(&|c| c.endpoint = "not-a-socket".into()).validate().is_err());
        assert!(enabled(&|c| c.endpoint = "64.130.57.62:11809".into()).validate().is_ok());
        // The contract allows 50 RPS per key: never pace faster than that.
        assert_eq!(enabled(&|c| c.max_rps = 500).min_send_interval_us(), 20_000);
        assert_eq!(enabled(&|c| c.max_rps = 10).min_send_interval_us(), 100_000);
        assert_eq!(enabled(&|c| c.max_rps = 0).min_send_interval_us(), 20_000);
        // Optional ERPC tip: disabled by default, requires >= 1_000_000 L when enabled.
        assert!(!d.tip_enabled);
        assert_eq!(d.min_tip_lamports, ERPC_SWQOS_MIN_TIP_LAMPORTS);
        assert!(enabled(&|c| {
            c.tip_enabled = true;
            c.min_tip_lamports = 999_999;
        })
        .validate()
        .is_err());
        assert!(enabled(&|c| {
            c.tip_enabled = true;
            c.min_tip_lamports = 1_000_000;
        })
        .validate()
        .is_ok());

        let parsed: ErpcConfig =
            toml::from_str("enabled = true\nleader_slots_enabled = true").unwrap();
        assert!(parsed.leader_slots_enabled);
        assert_eq!(parsed.leader_slots_refresh_secs, 20);
        assert_eq!(parsed.leader_slots_region, "frankfurt");
        assert_eq!(parsed.edge_rpc_endpoint, "");
    }

    #[test]
    fn test_erpc_resolve_api_key_prefers_literal() {
        std::env::set_var("ERPC_TEST_KEY_LITERAL_1", "env-val");
        let c = ErpcConfig {
            api_key: "lit-val".into(),
            api_key_env: "ERPC_TEST_KEY_LITERAL_1".into(),
            ..ErpcConfig::default()
        };
        assert_eq!(c.resolve_api_key(), "lit-val");
        std::env::remove_var("ERPC_TEST_KEY_LITERAL_1");
    }

    #[test]
    fn test_erpc_resolve_api_key_env_fallback() {
        std::env::set_var("ERPC_TEST_KEY_ENV_1", "env-secret");
        let c = ErpcConfig {
            api_key_env: "ERPC_TEST_KEY_ENV_1".into(),
            ..ErpcConfig::default()
        };
        assert_eq!(c.resolve_api_key(), "env-secret");
        std::env::remove_var("ERPC_TEST_KEY_ENV_1");
    }

    #[test]
    fn test_erpc_resolve_api_key_empty_when_unset() {
        let c = ErpcConfig {
            api_key_env: "ERPC_TEST_KEY_MISSING_1".into(),
            ..ErpcConfig::default()
        };
        assert_eq!(c.resolve_api_key(), "");
    }

    #[test]
    fn test_blockrazor_resolve_api_key_env_fallback() {
        std::env::set_var("BR_TEST_KEY_ENV_1", "br-secret");
        let c = BlockrazorConfig {
            api_key_env: "BR_TEST_KEY_ENV_1".into(),
            ..BlockrazorConfig::default()
        };
        assert_eq!(c.resolve_api_key(), "br-secret");
        std::env::remove_var("BR_TEST_KEY_ENV_1");
    }

    #[test]
    fn test_redact_url_masks_all_secret_params_and_preserves_clean_urls() {
        assert_eq!(
            redact_url("https://edge.erpc.global?api-key=my-secret-uuid-1234"),
            "https://edge.erpc.global?api-key=<REDACTED>"
        );
        assert_eq!(
            redact_url("https://edge.erpc.global?api-key=sec1&commitment=processed"),
            "https://edge.erpc.global?api-key=<REDACTED>&commitment=processed"
        );
        assert_eq!(
            redact_url("wss://edge.erpc.global/?apikey=sec2&x-token=sec3&token=sec4"),
            "wss://edge.erpc.global/?apikey=<REDACTED>&x-token=<REDACTED>&token=<REDACTED>"
        );
        assert_eq!(
            redact_url("error sending request for url (https://edge.erpc.global?api-key=sec-99): timeout"),
            "error sending request for url (https://edge.erpc.global?api-key=<REDACTED>): timeout"
        );
        assert_eq!(
            redact_url("https://user:supersecret@restic.example.com/repo"),
            "https://<REDACTED>@restic.example.com/repo"
        );
        // Must NOT corrupt unrelated identifiers like `max_tokens=5000`.
        assert_eq!(
            redact_url("https://api.mainnet-beta.solana.com?max_tokens=5000"),
            "https://api.mainnet-beta.solana.com?max_tokens=5000"
        );
        // Idempotent when already redacted.
        let once = redact_url("https://edge.erpc.global?api-key=abc");
        assert_eq!(redact_url(&once), once);
    }

    #[test]
    fn test_expand_env_placeholders_braced_and_dollar_braced() {
        std::env::set_var("ARB_CFG_TEST_HOST", "grpc-fra.example.com");
        std::env::set_var("ARB_CFG_TEST_TOKEN", "tok-val-42");

        let expanded1 = expand_env_placeholders("https://{ARB_CFG_TEST_HOST}?api-key={ARB_CFG_TEST_TOKEN}");
        assert_eq!(expanded1, "https://grpc-fra.example.com?api-key=tok-val-42");

        let expanded2 = expand_env_placeholders("https://${ARB_CFG_TEST_HOST}?api-key=${ARB_CFG_TEST_TOKEN}");
        assert_eq!(expanded2, "https://grpc-fra.example.com?api-key=tok-val-42");

        // Unset placeholder stays intact so `validate_live_ready` rejects it fail-closed.
        std::env::remove_var("ARB_CFG_UNSET_PLACEHOLDER_XYZ");
        let unexpanded = expand_env_placeholders("https://edge.example.com?api-key={ARB_CFG_UNSET_PLACEHOLDER_XYZ}");
        assert_eq!(
            unexpanded,
            "https://edge.example.com?api-key={ARB_CFG_UNSET_PLACEHOLDER_XYZ}"
        );

        std::env::remove_var("ARB_CFG_TEST_HOST");
        std::env::remove_var("ARB_CFG_TEST_TOKEN");
    }

    #[test]
    fn test_validate_live_ready_rejects_unexpanded_and_passes_when_expanded() {
        let mut cfg: AppConfig = toml::from_str(include_str!("../../../config.toml")).unwrap();
        cfg.network.rpc_url = "https://edge.example.com?api-key={ARB_CFG_MISSING_LIVE_VAR}".into();
        let err = cfg.validate_live_ready().unwrap_err().to_string();
        assert!(err.contains("network.rpc_url"), "unexpected err: {err}");

        std::env::set_var("ARB_CFG_LIVE_TEST_KEY", "expanded-ok");
        cfg.network.rpc_url = "https://edge.example.com?api-key=${ARB_CFG_LIVE_TEST_KEY}".into();
        cfg.erpc.rpc_endpoint = "https://edge.example.com?api-key={ARB_CFG_LIVE_TEST_KEY}".into();
        cfg.expand_env();
        assert!(cfg.validate_live_ready().is_ok());
        std::env::remove_var("ARB_CFG_LIVE_TEST_KEY");
    }

    #[test]
    fn test_validate_live_ready_rejects_zero_exact_max_slot_lag_in_live_mode() {
        let mut cfg: AppConfig = toml::from_str(include_str!("../../../config.toml")).unwrap();
        cfg.network.rpc_url = "https://rpc.example.invalid".into();
        cfg.erpc.rpc_endpoint = "https://edge.example.invalid".into();
        cfg.blockrazor.enabled = false;
        cfg.execution.dry_run = false;
        cfg.execution.exact_quotes = true;
        cfg.execution.exact_max_slot_lag = 0;

        let err = cfg
            .validate_live_ready()
            .expect_err("live mode with exact_quotes=true and exact_max_slot_lag=0 must fail closed")
            .to_string();
        assert!(
            err.contains("exact_max_slot_lag"),
            "unexpected error: {err}"
        );

        // Positive lag passes live validation.
        cfg.execution.exact_max_slot_lag = 2;
        assert!(cfg.validate_live_ready().is_ok());

        // Dry-run allows exact_max_slot_lag = 0.
        cfg.execution.exact_max_slot_lag = 0;
        cfg.execution.dry_run = true;
        assert!(cfg.validate_live_ready().is_ok());

        // Live with exact_quotes = false allows exact_max_slot_lag = 0.
        cfg.execution.dry_run = false;
        cfg.execution.exact_quotes = false;
        assert!(cfg.validate_live_ready().is_ok());
    }

    #[test]
    fn test_custom_debug_redacts_secrets() {
        let net = NetworkConfig {
            rpc_url: "https://edge.example.com?api-key=SUPER_SECRET_1".into(),
            rpc_ws_url: "wss://edge.example.com?apikey=SUPER_SECRET_2".into(),
            jito_block_engine_url: "https://jito.example.com?token=SUPER_SECRET_3".into(),
            jito_tip_accounts: vec![],
            okx_router_url: "http://127.0.0.1:8080".into(),
        };
        let net_dbg = format!("{:?}", net);
        assert!(!net_dbg.contains("SUPER_SECRET"));
        assert!(net_dbg.contains("<REDACTED>"));

        let erpc = ErpcConfig {
            enabled: true,
            grpc_endpoint: "https://grpc.example.com?x-token=SUPER_SECRET_4".into(),
            api_key: "SUPER_SECRET_5".into(),
            api_key_env: "ERPC_API_KEY".into(),
            rpc_endpoint: "https://edge.example.com?api-key=SUPER_SECRET_6".into(),
            edge_rpc_endpoint: "https://edge.example.com?api-key=SUPER_SECRET_EDGE".into(),
            shredstream_endpoint: String::new(),
            vault_rpc_poller: false,
            max_rpc_credits: 0,
            poll_slot_leaders: false,
            leader_slots_enabled: false,
            leader_slots_refresh_secs: 20,
            leader_slots_region: "frankfurt".into(),
            udp_shreds_enabled: false,
            udp_shreds_bind: default_udp_shreds_bind(),
            udp_shreds_allow_ips: Vec::new(),
            udp_shreds_recovery_mode: default_udp_shreds_recovery_mode(),
            udp_shreds_verify_sig: true,
            udp_shreds_fallback_grpc: false,
        };
        let erpc_dbg = format!("{:?}", erpc);
        assert!(!erpc_dbg.contains("SUPER_SECRET"));
        assert!(erpc_dbg.contains("<REDACTED>"));

        let br = BlockrazorConfig {
            enabled: true,
            endpoint: "https://frankfurt.solana.blockrazor.io".into(),
            api_key: "SUPER_SECRET_7".into(),
            api_key_env: String::new(),
            mode: "fast".into(),
            safe_window: 3,
            revert_protection: false,
            max_tps: 0,
        };
        let br_dbg = format!("{:?}", br);
        assert!(!br_dbg.contains("SUPER_SECRET_7"));
        assert!(br_dbg.contains("<REDACTED>"));

        let pallas = PallasConfig {
            api_key: "SUPER_SECRET_8".into(),
            ..PallasConfig::default()
        };
        let pallas_dbg = format!("{:?}", pallas);
        assert!(!pallas_dbg.contains("SUPER_SECRET_8"));
        assert!(pallas_dbg.contains("<REDACTED>"));
    }

    fn exec_cfg(rate_ms: u64) -> ExecutionConfig {
        ExecutionConfig {
            max_slippage_bps: 50,
            timeout_ms: 250,
            compute_unit_limit: 400_000,
            dry_run: true,
            bundle_rate_limit_ms: rate_ms,
            kill_switch_path: "/tmp/x".into(),
            decimals_store_path: "dec.tsv".into(),
            preblock_skip_window_ms: 800,
            stale_pool_ttl_ms: 60_000,
            simulate_before_send: false,
            simulate_in_dry_run: false,
            tx_v1_egress_enabled: false,
            max_accounts_per_tx: 0,
            jitodontfront_enabled: false,
            hot_window_ms: 2000,
            hot_pool_cap: 200,
            full_scan_every: 150,
            exact_quotes: true,
            exact_array_radius: 3,
            legacy_sqrt_slippage_gate: false,
            skip_cold_start_cycles: true,
            exact_max_slot_lag: 2,
            alt_table_pubkey: String::new(),
            alt_table_pubkeys: Vec::new(),
            min_alt_extend_balance_sol: 0.060,
            inter_leg_safety_bps: 0.5,
            inter_leg_atomic_guard: 2,
            max_open_intermediate_atas: 6,
            inline_close_wsol_ata: true,
            observe_only_dexes: Vec::new(),
            live_enabled: false,
            jito_bundle_enabled: false,
            jito_bundle_min_interval_ms: 1_050,
            capture_journal_path: "capture_journal.jsonl".into(),
            simgate_min_slot_retry_ms: 12,
            shredstream_preblock_live_send: false,
            own_wsol_enabled: false,
            in_ram_svm_sim_enabled: true,
            leader_schedule_enabled: true,
            pinocchio_router_enabled: false,
            pinocchio_router_program_id: String::new(),
            pinocchio_router_elf_path: default_pinocchio_router_elf_path(),
            min_gross_profit_lamports: 0,
            whale_trap_gross_lamports: 0,
            whale_trap_max_prio_lamports: default_whale_trap_max_prio_lamports(),
            max_inflight_tx_per_slot: 0,
            route_cooldown_slots: 0,
            fail_closed_on_unknown_rtt: false,
            max_leader_rtt_ms: default_max_leader_rtt_ms(),
            enforce_next_leader_on_last_slot: false,
            max_outbound_cu_limit: default_max_outbound_cu_limit(),
            min_gross_profit_own_wsol_lamports: default_min_gross_profit_own_wsol_lamports(),
            geyser_swqos_max_prio_lamports: default_geyser_swqos_max_prio_lamports(),
            geyser_jito_only_gross_lamports: default_geyser_jito_only_gross_lamports(),
            shred_swqos_max_prio_lamports: default_shred_swqos_max_prio_lamports(),
            shred_swqos_tier2_max_prio_lamports: default_shred_swqos_tier2_max_prio_lamports(),
            geyser_send_enabled: true,
            jito_min_gross_lamports: default_jito_min_gross_lamports(),
            jito_bundle_only: false,
            slot_duration_ms: default_slot_duration_ms(),
            shred_tier2_min_gross_lamports: default_shred_tier2_min_gross_lamports(),
            jito_option_b_prio_lamports: default_jito_option_b_prio_lamports(),
        }
    }

    #[test]
    fn test_udp_shreds_config_defaults_and_validation() {
        let parsed: ErpcConfig = toml::from_str(
            "enabled = true\nudp_shreds_enabled = true\nudp_shreds_bind = \"0.0.0.0:10001\"\nudp_shreds_allow_ips = [\"1.2.3.4\"]\nudp_shreds_recovery_mode = \"recover\"",
        )
        .expect("udp shreds config parses");
        assert!(parsed.udp_shreds_enabled);
        assert_eq!(parsed.udp_shreds_bind, "0.0.0.0:10001");
        assert_eq!(parsed.udp_shreds_allow_ips, vec!["1.2.3.4".to_string()]);
        assert_eq!(parsed.udp_shreds_recovery_mode, "recover");
        assert!(parsed.udp_shreds_verify_sig);
        assert!(!parsed.udp_shreds_fallback_grpc);

        let mut app = AppConfig::load(std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../config.kolibrio.frankfurt.live_025sol.example.toml"
        )))
        .expect("example config loads");
        app.erpc.udp_shreds_enabled = true;
        app.erpc.udp_shreds_recovery_mode = "invalid_mode".into();
        assert!(app.validate().is_err());
        app.erpc.udp_shreds_recovery_mode = "data_only".into();
        assert!(app.validate().is_ok());
    }

    #[test]
    fn test_vault_rpc_poller_defaults_off() {
        let cfg = ErpcConfig::default();
        assert!(!cfg.vault_rpc_poller);
        assert_eq!(cfg.max_rpc_credits, 0);
        assert!(!cfg.poll_slot_leaders);
        let parsed: ErpcConfig = toml::from_str(
            "enabled = true\nvault_rpc_poller = true\nmax_rpc_credits = 800000\npoll_slot_leaders = true",
        )
        .unwrap();
        assert!(parsed.vault_rpc_poller);
        assert_eq!(parsed.max_rpc_credits, 800_000);
        assert!(parsed.poll_slot_leaders);
    }

    #[test]
    fn test_preblock_skip_window_defaults_and_explicit() {
        let toml_default: ExecutionConfig = toml::from_str(
            r#"max_slippage_bps=50
timeout_ms=250
compute_unit_limit=400000
dry_run=true"#,
        )
        .unwrap();
        assert_eq!(toml_default.preblock_skip_window_ms, 800);

        let toml_set: ExecutionConfig = toml::from_str(
            r#"max_slippage_bps=50
timeout_ms=250
compute_unit_limit=400000
dry_run=true
preblock_skip_window_ms=1500"#,
        )
        .unwrap();
        assert_eq!(toml_set.preblock_skip_window_ms, 1500);
    }

    #[test]
    fn test_stale_pool_ttl_defaults_and_disable() {
        let toml_default: ExecutionConfig = toml::from_str(
            r#"max_slippage_bps=50
timeout_ms=250
compute_unit_limit=400000
dry_run=true"#,
        )
        .unwrap();
        assert_eq!(toml_default.stale_pool_ttl_ms, 60_000);

        let toml_off: ExecutionConfig = toml::from_str(
            r#"max_slippage_bps=50
timeout_ms=250
compute_unit_limit=400000
dry_run=true
stale_pool_ttl_ms=0"#,
        )
        .unwrap();
        assert_eq!(toml_off.stale_pool_ttl_ms, 0);
    }

    #[test]
    fn test_br_floor_applies_when_blockrazor_enabled() {
        assert_eq!(
            exec_cfg(200).effective_bundle_rate_limit_ms(true),
            BLOCKRAZOR_MIN_SEND_INTERVAL_MS
        );
    }

    #[test]
    fn test_br_floor_respects_slower_configured_limit() {
        assert_eq!(exec_cfg(500).effective_bundle_rate_limit_ms(true), 500);
    }

    #[test]
    fn test_br_floor_overrides_explicit_zero() {
        assert_eq!(
            exec_cfg(0).effective_bundle_rate_limit_ms(true),
            BLOCKRAZOR_MIN_SEND_INTERVAL_MS
        );
    }

    #[test]
    fn test_br_floor_untouched_when_blockrazor_disabled() {
        assert_eq!(exec_cfg(200).effective_bundle_rate_limit_ms(false), 200);
        assert_eq!(exec_cfg(0).effective_bundle_rate_limit_ms(false), 0);
    }

    #[test]
    fn test_profit_threshold_log() {
        let cfg = BrainConfig {
            l_min: 3,
            l_max: 8,
            min_profit_threshold_pct: 0.3,
            max_candidates: 200,
            top_k_for_solver: 30,
            budget_sol: 10.0,
            max_simultaneous_cycles: 5,
            reference_trade_sol: 0.1,
            synth_penalty_bps: 2.5,
            mlofi_k: 0.0,
        };
        let log_val = (1.0 + cfg.min_profit_threshold_pct / 100.0).ln();
        assert!(log_val > 0.0);
        assert!((log_val - 0.002996).abs() < 0.001);
    }

    #[test]
    fn test_synth_penalty_log() {
        let val = (1.0_f64 - 2.5 / 10_000.0).ln();
        assert!(val < 0.0);
        assert!((val - (-0.000250)).abs() < 0.0001);
    }

    #[test]
    fn test_constants_valid() {
        assert!(
            SOL_MINT.len() >= 32,
            "SOL_MINT too short: {}",
            SOL_MINT.len()
        );
        assert!(
            USDC_MINT.len() >= 32,
            "USDC_MINT too short: {}",
            USDC_MINT.len()
        );
        assert_eq!(JITO_TIP_ACCOUNTS.len(), 8);
    }

    #[test]
    fn test_kamino_config_defaults_match_validated_mainnet_addresses() {
        let c = KaminoConfig::default();
        assert_eq!(c.program, "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD");
        assert_eq!(
            c.main_market,
            "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF"
        );
        assert_eq!(
            c.wsol_reserve,
            "d4A2prbA2whesmvHaL88BH6Ewn5N4bTSU2Ze8P6Bc4Q"
        );
        assert_eq!(
            c.wsol_supply_vault,
            "GafNuUXj9rxGLn4y79dPu6MHSuPWeJR6UtTWuexpGh3U"
        );
        assert_eq!(
            c.wsol_fee_vault,
            "3JNof8s453bwG5UqiXBLJc77NRQXezYYEBbk3fqnoKph"
        );
    }

    #[test]
    fn test_kamino_config_serde_default_reinstates_all_mainnet_fields() {
        let toml_input = "";
        let c: KaminoConfig =
            toml::from_str(toml_input).expect("empty TOML must build default KaminoConfig");
        assert_eq!(c, KaminoConfig::default());
    }

    #[test]
    fn test_kamino_config_toml_override_wins_over_default() {
        let toml_input = r#"
            program = "PROGRAM_OVERRIDE_11111111111111111111"
            main_market = "MARKET_OVERRIDE_111111111111111111"
            wsol_reserve = "RESERVE_OVERRIDE_11111111111111111"
            wsol_supply_vault = "SUPPLY_OVERRIDE_111111111111111111"
            wsol_fee_vault = "FEE_OVERRIDE_111111111111111111111"
        "#;
        let c: KaminoConfig = toml::from_str(toml_input).unwrap();
        assert_eq!(c.program, "PROGRAM_OVERRIDE_11111111111111111111");
        assert_eq!(c.main_market, "MARKET_OVERRIDE_111111111111111111");
        assert_eq!(c.wsol_reserve, "RESERVE_OVERRIDE_11111111111111111");
        assert_eq!(c.wsol_supply_vault, "SUPPLY_OVERRIDE_111111111111111111");
        assert_eq!(c.wsol_fee_vault, "FEE_OVERRIDE_111111111111111111111");
    }

    #[test]
    fn test_kamino_config_partial_toml_override() {
        let toml_input = r#"
            main_market = "ONLY_MARKET_OVERRIDE_111111111111"
        "#;
        let c: KaminoConfig = toml::from_str(toml_input).unwrap();
        assert_eq!(c.main_market, "ONLY_MARKET_OVERRIDE_111111111111");
        assert_eq!(c.program, default_kamino_program());
        assert_eq!(c.wsol_reserve, default_kamino_wsol_reserve());
        assert_eq!(c.wsol_supply_vault, default_kamino_wsol_supply_vault());
        assert_eq!(c.wsol_fee_vault, default_kamino_wsol_fee_vault());
    }

    #[test]
    fn test_metrics_config_defaults_safe() {
        let c = MetricsConfig::default();
        assert!(!c.enabled, "metrics must default to DISABLED (opt-in)");
        assert_eq!(
            c.bind, "127.0.0.1:9091",
            "default bind must be loopback, not 0.0.0.0"
        );
    }

    #[test]
    fn test_metrics_config_serde_default_when_section_missing() {
        let c: MetricsConfig = toml::from_str("").unwrap();
        assert!(!c.enabled);
        assert_eq!(c.bind, "127.0.0.1:9091");
    }

    #[test]
    fn test_metrics_config_toml_overrides() {
        let toml_input = r#"
            enabled = true
            bind = "0.0.0.0:9092"
        "#;
        let c: MetricsConfig = toml::from_str(toml_input).unwrap();
        assert!(c.enabled);
        assert_eq!(c.bind, "0.0.0.0:9092");
    }

    #[test]
    fn test_metrics_config_partial_override_bind_default() {
        let toml_input = "enabled = true\n";
        let c: MetricsConfig = toml::from_str(toml_input).unwrap();
        assert!(c.enabled);
        assert_eq!(c.bind, default_metrics_bind());
    }

    #[test]
    fn test_simulate_in_dry_run_defaults_false_and_parses_true() {
        let def: ExecutionConfig = toml::from_str(
            "max_slippage_bps=50\ntimeout_ms=250\ncompute_unit_limit=400000\ndry_run=true",
        )
        .unwrap();
        assert!(!def.simulate_in_dry_run);
        let enabled: ExecutionConfig = toml::from_str(
            "max_slippage_bps=50\ntimeout_ms=250\ncompute_unit_limit=400000\ndry_run=true\nsimulate_in_dry_run=true",
        )
        .unwrap();
        assert!(enabled.simulate_in_dry_run);
    }

    /// [AUDIT-4 P1.2b] A typo'd key must fail loudly instead of being
    /// silently ignored.
    #[test]
    fn test_unknown_field_rejected() {
        let src = "[execution]\ndry_runn = true\n";
        let res: Result<AppConfig, _> = toml::from_str(src);
        let err = res.expect_err("typo'd key must not parse");
        assert!(
            err.to_string().contains("unknown field"),
            "expected unknown-field error, got: {err}"
        );
    }

    /// [AUDIT-4 P1.2c] Declared-but-unwired fields surface startup
    /// warnings only when set to a non-default value.
    #[test]
    fn test_unwired_field_warnings() {
        let mut app: AppConfig = toml::from_str(include_str!("../../../config.toml")).unwrap();
        app.erpc.shredstream_endpoint = "grpc://shred".into();
        app.pallas.enabled = true;
        app.cycles.enabled = true;
        app.oracle.pyth_sol_usd_feed = "feed".into();
        app.execution.jitodontfront_enabled = true;
        app.execution.timeout_ms = 999;
        app.network.okx_router_url = "https://okx".into();
        app.scanner.mode = "other".into();
        app.network.rpc_ws_url = "ws://x".into();
        app.fees.priority_fee_profit_share_pct = 45.0;
        let w = app.unwired_field_warnings();
        for needle in [
            "pallas",
            "cycles",
            "pyth_sol_usd_feed",
            "timeout_ms=999",
            "okx_router_url",
            "scanner.mode",
            "rpc_ws_url",
            "priority_fee_profit_share_pct=45",
        ] {
            assert!(w.iter().any(|m| m.contains(needle)), "missing warning for {needle}: {w:?}");
        }
        // `shredstream_endpoint`, `preblock_skip_window_ms`, and `jitodontfront_enabled` are wired:
        assert!(!w.iter().any(|m| m.contains("shredstream_endpoint")));
        assert!(!w.iter().any(|m| m.contains("preblock_skip_window_ms")));
        assert!(!w.iter().any(|m| m.contains("jitodontfront_enabled")));
        // Defaults → no warnings.
        let mut quiet = app.clone();
        quiet.erpc.shredstream_endpoint = String::new();
        quiet.pallas.enabled = false;
        quiet.cycles = CyclesConfig::default();
        quiet.oracle.pyth_sol_usd_feed = String::new();
        quiet.execution.jitodontfront_enabled = false;
        quiet.execution.timeout_ms = 250;
        quiet.network.okx_router_url = String::new();
        quiet.scanner.mode = default_scanner_mode();
        quiet.network.rpc_ws_url = String::new();
        quiet.execution.preblock_skip_window_ms = 0;
        quiet.fees.priority_fee_profit_share_pct = default_priority_fee_profit_share_pct();
        assert!(quiet.unwired_field_warnings().is_empty());
    }

    // ─── Shipped config files must stay parseable & safe ──────────
    #[test]
    fn test_shipped_configs_parse() {
        for (name, src) in [
            ("config.toml", include_str!("../../../config.toml")),
            (
                "config_frankfurt_rt.toml",
                include_str!("../../../config_frankfurt_rt.toml"),
            ),
            (
                "config_shadow_frankfurt.toml",
                include_str!("../../../config_shadow_frankfurt.toml"),
            ),
            (
                "config_devnet.toml",
                include_str!("../../../config_devnet.toml"),
            ),
            (
                "config_frankfurt.toml",
                include_str!("../../../config_frankfurt.toml"),
            ),
            (
                "config_mainnet_canary.toml",
                include_str!("../../../config_mainnet_canary.toml"),
            ),
            (
                "config_tokyo.toml",
                include_str!("../../../config_tokyo.toml"),
            ),
            (
                "config_live_minimal.toml",
                include_str!("../../../config_live_minimal.toml"),
            ),
            (
                "config_poc_fork.toml",
                include_str!("../../../config_poc_fork.toml"),
            ),
            (
                "config_pallas.toml",
                include_str!("../../../config_pallas.toml"),
            ),
        ] {
            let cfg: AppConfig =
                toml::from_str(src).unwrap_or_else(|e| panic!("{name} failed to parse: {e}"));
            assert!(
                cfg.execution.dry_run,
                "shipped {name} must default to dry_run = true"
            );
            assert!(
                cfg.scanner.sol_usd_price > 0.0,
                "shipped {name} must set positive scanner.sol_usd_price"
            );
            for mint in cfg
                .cycles
                .hub_mints
                .iter()
                .chain(cfg.cycles.whitelist_mints.iter())
            {
                let raw = bs58::decode(mint)
                    .into_vec()
                    .unwrap_or_else(|e| panic!("{name}: invalid base58 mint {mint}: {e}"));
                assert_eq!(raw.len(), 32, "{name}: mint {mint} is not 32 bytes");
                assert_ne!(
                    mint, "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4",
                    "{name}: Jupiter v6 program ID used as token mint"
                );
            }
        }

        // Also validate gitignored local `config_live5.toml` when present on disk.
        let local_live5 = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config_live5.toml");
        if local_live5.exists() {
            let src = std::fs::read_to_string(&local_live5).expect("read config_live5.toml");
            let cfg: AppConfig =
                toml::from_str(&src).expect("config_live5.toml must parse into AppConfig");
            assert!(cfg.execution.dry_run, "config_live5.toml must keep dry_run = true");
            assert_eq!(cfg.execution.exact_max_slot_lag, 2);
        }
    }

    #[test]
    fn alt_table_pubkey_defaults_empty_and_parses_when_set() {
        let base_toml = include_str!("../../../config_mainnet_canary.toml");
        let cfg_default: AppConfig = toml::from_str(base_toml).expect("base toml");
        assert!(cfg_default.execution.alt_table_pubkey.is_empty());

        let with_alt = base_toml.replacen(
            "exact_max_slot_lag = 2",
            "exact_max_slot_lag = 2\nalt_table_pubkey = \"2ByuMi1Hh8bKZB2ZJh7U7KYHbVcoMskmwfdjZkSnnqE8\"",
            1,
        );
        let cfg_set: AppConfig = toml::from_str(&with_alt).expect("toml with alt_table_pubkey");
        assert_eq!(
            cfg_set.execution.alt_table_pubkey,
            "2ByuMi1Hh8bKZB2ZJh7U7KYHbVcoMskmwfdjZkSnnqE8"
        );
    }

    #[test]
    fn cascade_and_ata_guard_defaults_parse_and_validate() {
        let base_toml = include_str!("../../../config_mainnet_canary.toml");
        let mut cfg: AppConfig = toml::from_str(base_toml).expect("base toml");
        assert!((cfg.execution.inter_leg_safety_bps - 0.5).abs() < 1e-12);
        assert_eq!(cfg.execution.inter_leg_atomic_guard, 2);
        assert_eq!(cfg.execution.max_open_intermediate_atas, 6);
        assert!(!cfg.execution.inline_close_wsol_ata);
        assert!(!cfg.execution.geyser_send_enabled);
        assert!(
            cfg.execution.shred_swqos_max_prio_lamports
                >= cfg.execution.shred_swqos_tier2_max_prio_lamports,
            "Tier-1 Shred SWQoS cap must never default below Tier-2"
        );
        assert!(cfg.execution.observe_only_dexes.is_empty());
        assert!(cfg.execution.alt_table_pubkeys.is_empty());
        assert!((cfg.execution.min_alt_extend_balance_sol - 0.060).abs() < 1e-12);

        cfg.network.rpc_url = "https://rpc.example.invalid".into();
        cfg.network.rpc_ws_url = "wss://rpc.example.invalid".into();
        cfg.erpc.grpc_endpoint = "https://grpc.example.invalid".into();
        cfg.erpc.rpc_endpoint = "https://rpc.example.invalid".into();
        cfg.erpc.shredstream_endpoint = "".into();
        cfg.blockrazor.enabled = false;
        assert!(cfg.validate_live_ready().is_ok());

        cfg.execution.inter_leg_safety_bps = 30.0;
        assert!(cfg.validate_live_ready().is_err());
        cfg.execution.inter_leg_safety_bps = 1.0;
        cfg.execution.inter_leg_atomic_guard = 1001;
        assert!(cfg.validate_live_ready().is_err());
    }

    #[test]
    fn test_b2b_kolibrio_config_defaults_normalization_validation_and_redaction() {
        let ofa_def = B2bOfaConfig::default();
        assert_eq!(ofa_def.provider, "kolibrio");
        assert_eq!(ofa_def.endpoint_url, KOLIBRIO_OFA_ENDPOINT_FRA);
        assert_eq!(
            ofa_def.normalized_endpoint_url(),
            "https://fra-sol-rpc.kolibr.io/"
        );

        let legacy = B2bOfaConfig {
            enabled: true,
            provider: "kolibrio".into(),
            endpoint_url: "https://fra-solana.kolibr.io?delay_ms=50&api_key=TOP_SECRET_KOL_1".into(),
            auth_header: "SUPER_SECRET_GUID_2".into(),
            rev_recv_address: String::new(),
            backrun_only: true,
            priority_micro_lamports: 1_000,
            timeout_ms: 250,
            ..B2bOfaConfig::default()
        };
        assert_eq!(
            legacy.normalized_endpoint_url(),
            "https://fra-sol-rpc.kolibr.io/?delay_ms=50&api_key=TOP_SECRET_KOL_1"
        );
        assert!(legacy.validate_ready(false).is_ok());

        let dbg = format!("{legacy:?}");
        assert!(!dbg.contains("TOP_SECRET_KOL_1"), "leaked url key: {dbg}");
        assert!(!dbg.contains("SUPER_SECRET_GUID_2"), "leaked auth guid: {dbg}");
        assert!(dbg.contains("<REDACTED>"));

        let unexpanded_live = B2bOfaConfig {
            endpoint_url: "https://fra-sol-rpc.kolibr.io/?api_key={MISSING_KOL_KEY}".into(),
            ..legacy.clone()
        };
        assert!(unexpanded_live.validate_ready(true).is_ok());
        assert!(unexpanded_live.validate_ready(false).is_err());

        let jito_mode_no_auth = B2bOfaConfig {
            enabled: true,
            broadcast_mode: "jito".into(),
            auth_header: String::new(),
            delay_ms: Some(0),
            frontrun_protection: Some(true),
            ..B2bOfaConfig::default()
        };
        assert!(jito_mode_no_auth.validate_ready(false).is_err());

        let jito_mode_ok = B2bOfaConfig {
            auth_header: "550e8400-e29b-41d4-a716-446655440000".into(),
            ..jito_mode_no_auth
        };
        assert!(jito_mode_ok.validate_ready(false).is_ok());

        let bad_mode = B2bOfaConfig {
            enabled: true,
            broadcast_mode: "invalid_mode".into(),
            ..B2bOfaConfig::default()
        };
        assert!(bad_mode.validate_ready(true).is_err());

        let tips_rebate_no_auth = B2bOfaConfig {
            enabled: true,
            broadcast_mode: "tips_rebate".into(),
            auth_header: String::new(),
            ..B2bOfaConfig::default()
        };
        assert!(tips_rebate_no_auth.validate_ready(false).is_err());

        let ws_cfg = B2bWsPartnerConfig {
            kind: "kolibrio".into(),
            ws_url: "wss://fra-sol-rpc.kolibr.io/ws?token=SECRET_WS_TOK_3".into(),
            auth_bearer: "SECRET_BEARER_4".into(),
            ..B2bWsPartnerConfig::default()
        };
        assert!(ws_cfg.is_kolibrio());
        assert!(ws_cfg.validate_ready(false).is_ok());
        let ws_dbg = format!("{ws_cfg:?}");
        assert!(!ws_dbg.contains("SECRET_WS_TOK_3"));
        assert!(!ws_dbg.contains("SECRET_BEARER_4"));
        assert!(ws_dbg.contains("<REDACTED>"));
    }

    #[test]
    fn redact_url_handles_multibyte_utf8_without_char_boundary_panic() {
        let input = "HTTP 402 — échec https://edge.erpc.global?api-key=sec123&x=🦀";
        let out = redact_url(input);
        assert!(!out.contains("sec123"), "secret leaked: {out}");
        assert!(out.contains("api-key=<REDACTED>"));
        assert!(out.contains("échec"));
        assert!(out.contains("🦀"));
    }

    #[test]
    fn app_config_validate_checks_erpc_swqos_and_live_requires_blockrazor() {
        let mut cfg: AppConfig =
            toml::from_str(include_str!("../../../config_mainnet_canary.toml")).unwrap();
        cfg.network.rpc_url = "https://rpc.example.invalid".into();
        cfg.network.rpc_ws_url = "wss://rpc.example.invalid".into();
        cfg.erpc.grpc_endpoint = "https://grpc.example.invalid".into();
        cfg.erpc.rpc_endpoint = "https://rpc.example.invalid".into();
        cfg.erpc.shredstream_endpoint = String::new();

        // Invalid erpc_swqos (enabled without identity) fails AppConfig::validate()
        cfg.erpc_swqos.enabled = true;
        cfg.erpc_swqos.identity_path.clear();
        cfg.erpc_swqos.identity_env.clear();
        assert!(cfg.validate().is_err());

        // Valid erpc_swqos passes AppConfig::validate()
        cfg.erpc_swqos.identity_path = "/etc/solana-arb/id.json".into();
        assert!(cfg.validate().is_ok());

        // Decoupled: erpc_swqos.enabled=true works autonomously WITHOUT blockrazor.enabled=true
        cfg.blockrazor.enabled = false;
        assert!(cfg.validate_live_ready().is_ok());

        // With blockrazor.enabled = true as well, validate_live_ready passes
        cfg.blockrazor.enabled = true;
        assert!(cfg.validate_live_ready().is_ok());

        // Dedicated edge_rpc_endpoint takes precedence over rpc_endpoint, and falls back when empty
        cfg.erpc.enabled = true;
        cfg.erpc.rpc_endpoint = "http://151.241.178.88:8899".into();
        cfg.erpc.edge_rpc_endpoint.clear();
        assert_eq!(cfg.effective_rpc_url(), "http://151.241.178.88:8899");
        assert_eq!(cfg.effective_edge_rpc_url(), "http://151.241.178.88:8899");
        cfg.erpc.edge_rpc_endpoint = "https://edge.example.invalid?api-key={UNSET_EDGE_KEY}".into();
        assert!(cfg.validate_live_ready().is_err());
        cfg.erpc.edge_rpc_endpoint = "https://edge.example.invalid?api-key=ok".into();
        assert_eq!(cfg.effective_rpc_url(), "http://151.241.178.88:8899");
        assert_eq!(cfg.effective_edge_rpc_url(), "https://edge.example.invalid?api-key=ok");
        assert!(cfg.validate_live_ready().is_ok());

        // Pinocchio router validation: empty / invalid / default rejected when enabled
        // in BOTH validate() (Stage-1 dry-run --check-only) AND validate_live_ready().
        cfg.execution.pinocchio_router_enabled = true;
        assert!(cfg.validate().is_err());
        assert!(cfg.validate_live_ready().is_err());
        cfg.execution.pinocchio_router_program_id = "11111111111111111111111111111111".into();
        assert!(cfg.validate().is_err());
        assert!(cfg.validate_live_ready().is_err());
        cfg.execution.pinocchio_router_program_id = "not_base58_000".into();
        assert!(cfg.validate().is_err());
        assert!(cfg.validate_live_ready().is_err());
        cfg.execution.pinocchio_router_program_id =
            "9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin".into();
        // Empty elf_path with both pinocchio_router_enabled and in_ram_svm_sim_enabled must fail.
        let saved_elf_path = cfg.execution.pinocchio_router_elf_path.clone();
        cfg.execution.in_ram_svm_sim_enabled = true;
        cfg.execution.pinocchio_router_elf_path.clear();
        assert!(cfg.validate().is_err());
        cfg.execution.pinocchio_router_elf_path = saved_elf_path;
        assert!(cfg.validate().is_ok());
        assert!(cfg.validate_live_ready().is_ok());

        // In live mode (dry_run = false) with in_ram_svm_sim_enabled, missing ELF file must fail.
        cfg.execution.dry_run = false;
        cfg.execution.pinocchio_router_elf_path = "/nonexistent/arb_pinocchio_router.so".into();
        assert!(cfg.validate_live_ready().is_err());
    }

    #[test]
    fn stage2a_execution_and_risk_guards_parse_from_live_025sol_profile() {
        let cfg: AppConfig = toml::from_str(include_str!(
            "../../../config.kolibrio.frankfurt.live_025sol.example.toml"
        ))
        .expect("live_025sol example profile must parse strictly under deny_unknown_fields");
        assert!(cfg.validate().is_ok());
        assert_eq!(cfg.fees.max_priority_fee_lamports, 300_000);
        assert_eq!(cfg.execution.exact_max_slot_lag, 1);
        assert_eq!(cfg.execution.min_gross_profit_lamports, 160_000);
        assert_eq!(cfg.execution.min_gross_profit_own_wsol_lamports, 110_000);
        assert_eq!(cfg.execution.geyser_swqos_max_prio_lamports, 145_000);
        assert!(!cfg.execution.geyser_send_enabled);
        assert_eq!(cfg.execution.geyser_jito_only_gross_lamports, 0);
        assert_eq!(cfg.execution.shred_swqos_max_prio_lamports, 200_000);
        assert_eq!(cfg.execution.shred_swqos_tier2_max_prio_lamports, 120_000);
        assert!(!cfg.execution.jito_bundle_enabled);
        assert!(!cfg.execution.jito_bundle_only);
        assert_eq!(cfg.execution.jito_min_gross_lamports, 0);
        assert!(cfg.network.jito_block_engine_url.is_empty());
        assert!(cfg.network.jito_tip_accounts.is_empty());
        assert!(!cfg.erpc_swqos.tip_enabled);
        assert_eq!(cfg.erpc_swqos.min_tip_lamports, 0);
        assert!(cfg.b2b.freeze_after_warmup);
        assert_eq!(cfg.execution.jito_bundle_min_interval_ms, 1_100);
        assert_eq!(cfg.execution.whale_trap_gross_lamports, 5_000_000);
        assert_eq!(cfg.execution.whale_trap_max_prio_lamports, 0);
        assert_eq!(cfg.execution.max_inflight_tx_per_slot, 1);
        assert_eq!(cfg.execution.route_cooldown_slots, 2);
        assert!(cfg.execution.fail_closed_on_unknown_rtt);
        assert_eq!(cfg.execution.max_leader_rtt_ms, 25);
        assert!(cfg.execution.enforce_next_leader_on_last_slot);
        assert_eq!(cfg.execution.max_outbound_cu_limit, 280_000);
        assert_eq!(cfg.risk.max_consecutive_failures, 6);
        assert!((cfg.risk.max_revert_rate_pct - 100.0).abs() < 1e-12);
        assert!(!cfg.risk.circuit_breaker_on_max_failures);
        assert!((cfg.risk.max_daily_loss_sol - 0.015).abs() < 1e-12);
        assert_eq!(cfg.risk.max_session_loss_lamports, 3_000_000);
        assert!(!cfg.b2b.ofa.enabled);
        assert!(!cfg.blockrazor.enabled);
        assert_eq!(cfg.blockrazor.mode, "sandwichMitigation");
        assert!(cfg.blockrazor.revert_protection);
        assert!(cfg.erpc_swqos.send_on_shred);
        assert_eq!(cfg.rt.decode_cpu, None);
    }

    #[test]
    fn pure_erpc_safe_rust_defaults_and_optional_decode_cpu() {
        let exec_def: ExecutionConfig = toml::from_str(
            "max_slippage_bps=50\ntimeout_ms=250\ncompute_unit_limit=400000\ndry_run=true",
        )
        .expect("minimal ExecutionConfig parses");
        assert!(!exec_def.inline_close_wsol_ata);
        assert!(!exec_def.geyser_send_enabled);
        assert_eq!(exec_def.shred_swqos_max_prio_lamports, 95_000);
        assert_eq!(exec_def.shred_swqos_tier2_max_prio_lamports, 60_000);
        assert!(exec_def.shred_swqos_max_prio_lamports > exec_def.shred_swqos_tier2_max_prio_lamports);

        let rt_def: RtConfig = toml::from_str("").expect("empty RtConfig parses");
        assert_eq!(rt_def.brain_cpu, 1);
        assert_eq!(rt_def.network_cpu, 2);
        assert_eq!(rt_def.decode_cpu, None);
        assert_eq!(rt_def.execution_cpu, 3);
        assert_eq!(RtConfig::default().brain_cpu, 1);
        assert_eq!(RtConfig::default().network_cpu, 2);
        assert_eq!(RtConfig::default().execution_cpu, 3);
        assert_eq!(RtConfig::default().decode_cpu, None);

        let rt_dec: RtConfig =
            toml::from_str("enabled = true\ndecode_cpu = 4\n").expect("decode_cpu parses");
        assert!(rt_dec.enabled);
        assert_eq!(rt_dec.decode_cpu, Some(4));
    }

    #[test]
    fn rt_config_rejects_duplicate_and_out_of_range_cpus() {
        let valid = RtConfig {
            enabled: true,
            brain_cpu: 1,
            network_cpu: 2,
            decode_cpu: Some(4),
            execution_cpu: 3,
            ..RtConfig::default()
        };
        assert!(valid.validate_with_online_cpus(8).is_ok());

        let colliding = RtConfig {
            enabled: true,
            brain_cpu: 2,
            network_cpu: 3,
            decode_cpu: Some(2),
            execution_cpu: 4,
            ..RtConfig::default()
        };
        assert!(colliding.validate_with_online_cpus(8).is_err());

        let colliding_pair = RtConfig {
            enabled: true,
            brain_cpu: 1,
            network_cpu: 3,
            decode_cpu: None,
            execution_cpu: 3,
            ..RtConfig::default()
        };
        assert!(colliding_pair.validate_with_online_cpus(8).is_err());

        let disabled_colliding = RtConfig {
            enabled: false,
            ..colliding.clone()
        };
        assert!(disabled_colliding.validate_with_online_cpus(2).is_ok());

        let mut cfg: AppConfig = toml::from_str(include_str!(
            "../../../config.kolibrio.frankfurt.live_025sol.example.toml"
        ))
        .expect("live_025sol example profile parses");

        cfg.rt.enabled = true;
        cfg.rt.brain_cpu = 2;
        cfg.rt.network_cpu = 3;
        cfg.rt.execution_cpu = 4;
        cfg.rt.decode_cpu = Some(2);
        assert!(
            cfg.validate().is_err(),
            "RtConfig with colliding brain_cpu=2 and decode_cpu=2 MUST fail validate()"
        );
    }

    #[test]
    fn rt_config_rejects_out_of_range_cpu_id() {
        let out_of_online = RtConfig {
            enabled: true,
            brain_cpu: 1,
            network_cpu: 2,
            decode_cpu: None,
            execution_cpu: 99,
            ..RtConfig::default()
        };
        assert!(out_of_online.validate_with_online_cpus(8).is_err());

        let out_of_cpuset = RtConfig {
            enabled: true,
            brain_cpu: 1,
            network_cpu: 2,
            decode_cpu: Some(1024),
            execution_cpu: 3,
            ..RtConfig::default()
        };
        assert!(out_of_cpuset.validate_with_online_cpus(2048).is_err());

        let mut cfg: AppConfig = toml::from_str(include_str!(
            "../../../config.kolibrio.frankfurt.live_025sol.example.toml"
        ))
        .expect("live_025sol example profile parses");

        cfg.rt.enabled = true;
        cfg.rt.brain_cpu = 1;
        cfg.rt.network_cpu = 2;
        cfg.rt.execution_cpu = 99;
        cfg.rt.decode_cpu = None;
        assert!(
            cfg.validate().is_err(),
            "RtConfig with out-of-range execution_cpu=99 MUST fail validate()"
        );
    }

    #[test]
    fn execution_config_prudent_shred_defaults_and_tier2_cap_invariant() {
        let exec_def: ExecutionConfig = toml::from_str(
            "max_slippage_bps=50\ntimeout_ms=250\ncompute_unit_limit=400000\ndry_run=true",
        )
        .expect("minimal ExecutionConfig parses");
        assert_eq!(exec_def.shred_swqos_max_prio_lamports, 95_000);
        assert_eq!(exec_def.shred_swqos_tier2_max_prio_lamports, 60_000);
        assert_eq!(exec_def.slot_duration_ms, DEFAULT_SLOT_DURATION_MS);
        assert_eq!(DEFAULT_SLOT_DURATION_MS, 400);
        assert_eq!(exec_def.shred_tier2_min_gross_lamports, 200_000);
        assert_eq!(exec_def.jito_option_b_prio_lamports, 7_500);

        let mut cfg: AppConfig = toml::from_str(include_str!(
            "../../../config.kolibrio.frankfurt.live_025sol.example.toml"
        ))
        .expect("live_025sol example profile parses");
        cfg.execution.shred_swqos_max_prio_lamports = 60_000;
        cfg.execution.shred_swqos_tier2_max_prio_lamports = 90_000;
        assert!(
            cfg.validate().is_err(),
            "tier2 > tier1 MUST be rejected by AppConfig::validate()"
        );

        // slot_duration_ms bounds (100..=2_000)
        cfg.execution.shred_swqos_tier2_max_prio_lamports = 60_000;
        cfg.execution.slot_duration_ms = 99;
        assert!(cfg.validate().is_err());
        cfg.execution.slot_duration_ms = 2_001;
        assert!(cfg.validate().is_err());
        cfg.execution.slot_duration_ms = 100;
        assert!(cfg.validate().is_ok());
        cfg.execution.slot_duration_ms = 2_000;
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn live_025sol_profile_has_zero_unwired_warnings() {
        let cfg: AppConfig = toml::from_str(include_str!(
            "../../../config.kolibrio.frankfurt.live_025sol.example.toml"
        ))
        .expect("live_025sol example profile parses");
        assert!(
            cfg.unwired_field_warnings().is_empty(),
            "live_025sol.example.toml emitted unwired warnings: {:?}",
            cfg.unwired_field_warnings()
        );
    }

    #[test]
    fn validate_rejects_invalid_flash_borrow_caps_and_kamino_fee_bps() {
        let base: AppConfig = toml::from_str(include_str!(
            "../../../config.kolibrio.frankfurt.live_025sol.example.toml"
        ))
        .expect("live_025sol example profile parses");
        assert!(base.validate().is_ok());
        assert_eq!(base.b2b.max_borrow_wsol, 2_000.0);
        assert_eq!(base.b2b.max_borrow_usdc, 500_000.0);
        assert_eq!(base.brain.budget_sol, 2_000.0);

        let mut neg_wsol = base.clone();
        neg_wsol.b2b.max_borrow_wsol = -1.0;
        assert!(neg_wsol.validate().is_err(), "negative max_borrow_wsol must fail validate()");

        let mut nan_usdc = base.clone();
        nan_usdc.b2b.max_borrow_usdc = f64::NAN;
        assert!(nan_usdc.validate().is_err(), "NaN max_borrow_usdc must fail validate()");

        let mut neg_min_usdc = base.clone();
        neg_min_usdc.b2b.min_net_profit_usdc = -0.01;
        assert!(neg_min_usdc.validate().is_err(), "negative min_net_profit_usdc must fail validate()");

        let mut bad_fee_neg = base.clone();
        bad_fee_neg.fees.kamino_flash_fee_bps = -0.1;
        assert!(bad_fee_neg.validate().is_err(), "negative kamino_flash_fee_bps must fail validate()");

        let mut bad_fee_huge = base.clone();
        bad_fee_huge.fees.kamino_flash_fee_bps = 1001.0;
        assert!(bad_fee_huge.validate().is_err(), "kamino_flash_fee_bps > 1000 must fail validate()");

        let mut bad_budget = base.clone();
        bad_budget.brain.budget_sol = -10.0;
        assert!(bad_budget.validate().is_err(), "negative brain.budget_sol must fail validate()");

        let mut dup_kamino = base.clone();
        dup_kamino.kamino.usdc_reserve = dup_kamino.kamino.wsol_reserve.clone();
        assert!(dup_kamino.validate().is_err(), "duplicate WSOL/USDC kamino reserves must fail validate()");
    }

    #[test]
    fn p1_2_validate_live_ready_rejects_pure_erpc_geyser_whale_trap_zero_prio_deadspot() {
        let mut cfg: AppConfig = toml::from_str(include_str!(
            "../../../config.kolibrio.frankfurt.live_025sol.example.toml"
        ))
        .expect("live_025sol example profile parses");
        // Satisfy live URL placeholder check with a synthetic non-placeholder URL.
        cfg.erpc.rpc_endpoint = "http://127.0.0.1:8899".into();

        // Shipped profile has geyser_send_enabled=false -> whale_trap only applies to Geyser -> OK.
        assert!(!cfg.execution.geyser_send_enabled);
        assert!(cfg.validate_live_ready().is_ok());

        // Flipping geyser_send_enabled=true on Pure-ERPC (no Jito/BR/tip) with whale_trap_max_prio=0
        // would silently drop 100% of Geyser opportunities >= 5M L -> must fail closed!
        cfg.execution.geyser_send_enabled = true;
        cfg.execution.whale_trap_gross_lamports = 5_000_000;
        cfg.execution.whale_trap_max_prio_lamports = 0;
        let err = cfg
            .validate_live_ready()
            .expect_err("Pure-ERPC Geyser whale_trap=5M with max_prio=0 must be rejected");
        assert!(
            err.to_string().contains("whale_trap_gross_lamports"),
            "unexpected error: {err}"
        );

        // Allowing a positive whale_trap_max_prio_lamports resolves the deadspot.
        let mut with_prio = cfg.clone();
        with_prio.execution.whale_trap_max_prio_lamports = 145_000;
        assert!(with_prio.validate_live_ready().is_ok());

        // Disabling whale_trap_gross_lamports (= 0) also resolves the deadspot.
        let mut no_trap = cfg;
        no_trap.execution.whale_trap_gross_lamports = 0;
        assert!(no_trap.validate_live_ready().is_ok());
    }
}

#[cfg(test)]
impl PartialEq for KaminoConfig {
    fn eq(&self, other: &Self) -> bool {
        self.program == other.program
            && self.main_market == other.main_market
            && self.wsol_reserve == other.wsol_reserve
            && self.wsol_supply_vault == other.wsol_supply_vault
            && self.wsol_fee_vault == other.wsol_fee_vault
            && self.usdc_reserve == other.usdc_reserve
            && self.usdc_supply_vault == other.usdc_supply_vault
            && self.usdc_fee_vault == other.usdc_fee_vault
    }
}
