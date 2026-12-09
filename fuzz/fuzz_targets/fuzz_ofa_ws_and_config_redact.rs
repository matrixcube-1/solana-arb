#![no_main]

use arbitrary::Arbitrary;
use arb_b2b_engine::types::OfaSubmissionConfig;
use arb_config::{redact_err_str, redact_url};
use arb_monitor::{render_hft_tui_frame, MonitorSnapshot};
use arb_ofa_b2b::{
    build_bloxroute_submit_body, build_helius_rebate_url_and_body, build_kolibrio_ofa_url,
    format_ws_authorization_header, normalize_kolibrio_endpoint_url, parse_inbound_b2b_frame,
    B2bPartnerKind, B2bWsSessionConfig, KolibrioBroadcastMode, KolibrioQueryOptions,
};
use libfuzzer_sys::fuzz_target;
use solana_sdk::pubkey::Pubkey;

#[derive(Arbitrary, Debug)]
struct OfaWsConfigFuzzInput {
    text_a: String,
    text_b: String,
    raw_frame: Vec<u8>,
    is_binary: bool,
    partner_sel: u8,
    backrun_only: bool,
    delay_ms: Option<u64>,
    frontrun: Option<bool>,
    slot: u64,
    p99_us: u64,
    net_wsol: i64,
    net_usdc: i64,
}

fuzz_target!(|input: OfaWsConfigFuzzInput| {
    if input.text_a.len() > 2_048 || input.text_b.len() > 2_048 || input.raw_frame.len() > 4_096 {
        return;
    }

    // 1. Secret redaction invariant across arbitrary UTF-8 strings
    let _ = redact_url(&input.text_a);
    let _ = redact_err_str(&input.text_b);
    let embedded = format!("{} https://edge.erpc.global?api-key=SUPERSECRET99&u={}", input.text_a, input.text_b);
    let redacted = redact_url(&embedded);
    assert!(
        !redacted.contains("SUPERSECRET99"),
        "Secret leaked after redacting '{}': {}",
        embedded,
        redacted
    );

    // 2. WebSocket auth header & frame parsing (UTF-8 safe)
    let partner = match input.partner_sel % 3 {
        0 => B2bPartnerKind::KolibrioSealedWs,
        1 => B2bPartnerKind::FlowraVisibleOoaWs,
        _ => B2bPartnerKind::BilateralSenderWs,
    };
    let _ = format_ws_authorization_header(partner, &input.text_a);

    let rev = Pubkey::new_from_array([0x11u8; 32]);
    let cfg = B2bWsSessionConfig {
        partner,
        ws_url: "wss://fra-sol-rpc.kolibr.io/ws".into(),
        auth_bearer: Some(input.text_b.clone()),
        default_revshare_recipient: rev,
        calibrated_rebate_bps: [8_800, 8_300, 7_600, 8_000],
        flowra_max_rebate_bps: 9_000,
        bilateral_partner_rebate_bps: 8_000,
    };
    let _ = parse_inbound_b2b_frame(&cfg, &input.raw_frame, input.is_binary);

    // 3. Kolibrio / Helius / bloXroute URL & payload formatting
    let mode = if input.backrun_only {
        OfaSubmissionConfig::BackrunOnlySignal { rev_recv_address: rev }
    } else {
        OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: rev,
            priority_micro_lamports: 1_000,
        }
    };
    let _ = normalize_kolibrio_endpoint_url(&input.text_a);
    let url = build_kolibrio_ofa_url(
        &input.text_a,
        &mode,
        &KolibrioQueryOptions {
            atomic_broadcast_mode: Some(KolibrioBroadcastMode::Public),
            delay_ms: input.delay_ms,
            frontrun_protection: input.frontrun,
        },
    );
    if input.backrun_only {
        assert!(url.contains("tx_broadcast_mode=backrun_only"));
    }
    let _ = build_helius_rebate_url_and_body(&input.text_a, 1, "AQID", &mode);
    let _ = build_bloxroute_submit_body("AQID", &mode);

    // 4. Zero-float TUI renderer
    let snap = MonitorSnapshot {
        epoch_id: 1,
        slot: input.slot,
        watched_pools: 500,
        warm_alts: 4,
        warming_alts: 1,
        alt_extensions_queued: 2,
        solve_p50_us: 350,
        solve_p95_us: 900,
        solve_p99_us: input.p99_us,
        solve_max_us: input.p99_us,
        dispatched_b2b_ws: 10,
        dispatched_ofa_dual: 5,
        reconciled_landed: 8,
        reconciled_reverted: 1,
        reconciled_expired: 1,
        land_rate_bps: 8_000,
        cumulative_net_wsol_lamports: input.net_wsol,
        cumulative_net_usdc_micro: input.net_usdc,
        cumulative_partner_rebate_lamports: 50_000,
        dropped_telemetry_events: 0,
    };
    let frame = render_hft_tui_frame(&snap);
    assert!(!frame.is_empty());
});
