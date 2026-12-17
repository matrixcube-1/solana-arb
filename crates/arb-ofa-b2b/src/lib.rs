//! `arb-ofa-b2b` — Module C Transport Layer:
//! - Inbound B2B Pre-Block WebSockets (Kolibrio Frankfurt Searcher Stream, FLOWRA 200ms Visible OOA,
//!   Frankfurt Tx Senders & Tier-2 Telegram Bots 80/20 white-label).
//! - Outbound OFA Dual-Mode HTTP/2 Transports (`FullAtomicCapture` with `?rev_recv=...&tx_broadcast_mode=...`
//!   + `BackrunOnlySignal` with `?rev_recv=...&tx_broadcast_mode=backrun_only`).
//! - Built-in Stage-1 `dry_run` shadow-mode capability returning deterministic `dry-run-kolibrio-...`
//!   receipts after full wire validation/serialization with zero network broadcast.

pub mod ofa_dual;
pub mod ws_b2b;

use anyhow::Result;
use arb_b2b_engine::SignedV0Payload;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

pub use ofa_dual::{
    build_bloxroute_submit_body, build_helius_rebate_url_and_body, build_kolibrio_jsonrpc_body,
    build_kolibrio_jsonrpc_body_with_encoding, build_kolibrio_ofa_url,
    build_kolibrio_ofa_url_and_body, encode_kolibrio_wire_tx, normalize_kolibrio_endpoint_url,
    KolibrioBroadcastMode, KolibrioQueryOptions, KolibrioTxEncoding, OfaDualModeHttpTransport,
    OfaProviderFlavor, KOLIBRIO_SOL_RPC_FRA, KOLIBRIO_SOL_RPC_GLOBAL, KOLIBRIO_SOL_RPC_NY,
    KOLIBRIO_SOL_RPC_SLC, KOLIBRIO_SOL_RPC_TOKYO, MAX_SOLANA_V0_WIRE_BYTES,
};
pub use ws_b2b::{
    build_outbound_b2b_reply, format_ws_authorization_header, parse_inbound_b2b_frame,
    prepare_outbound_b2b_reply, run_b2b_websocket_session,
    run_b2b_websocket_session_with_dry_run, run_b2b_websocket_session_with_hooks,
    run_b2b_websocket_supervisor, run_b2b_websocket_supervisor_with_dry_run,
    run_b2b_websocket_supervisor_with_hooks, B2bPartnerKind, B2bWsSessionConfig, ParsedB2bOrder,
};

/// Receipt returned after dispatching (or Stage-1 `dry_run` validating) a verified `<= 1232 B` signed V0 transaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmissionReceipt {
    pub channel: String,
    pub signature_b58: String,
    pub provider_id: Option<String>,
    pub accepted: bool,
    pub elapsed_us: u64,
}

/// Pluggable transport abstraction so a new OFA / B2B endpoint is added without touching solver or V0 math.
#[async_trait]
pub trait OfaAndB2bTransport: Send + Sync {
    fn channel_name(&self) -> &'static str;
    async fn submit_signed_v0(&self, payload: &SignedV0Payload) -> Result<SubmissionReceipt>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use arb_b2b_engine::{
        ArbOpportunity, B2bBidPolicy, OfaSubmissionConfig, RouteComplexityClass,
        DEFAULT_CALIBRATED_REBATE_BPS,
    };
    use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
    use futures_util::{SinkExt, StreamExt};
    use smallvec::SmallVec;
    use solana_sdk::pubkey::Pubkey;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::net::TcpListener;
    use tokio::sync::watch;
    use tokio_tungstenite::tungstenite::Message;

    fn dummy_signed_payload(rebate_lamports: u64, net_profit_raw: u64) -> SignedV0Payload {
        SignedV0Payload {
            raw_tx_bytes: vec![1u8; 420],
            base64_tx: B64.encode(vec![1u8; 420]),
            signature_b58: "5K8mockSig111111111111111111111111111111111111".to_string(),
            opportunity: ArbOpportunity {
                opportunity_id: 42,
                detect_slot: 480_123_456,
                borrow_mint: Pubkey::new_unique(),
                flash_borrow_raw: 5_000_000_000,
                kamino_fee_raw: 55_000,
                expected_out_raw: 5_100_055_000,
                gross_profit_raw: 100_000_000,
                base_tx_fee_lamports: 15_000,
                partner_rebate_lamports: rebate_lamports,
                relay_tip_lamports: 0,
                net_profit_raw,
                calibrated_cu_limit: 260_000,
                priority_micro_lamports: 1_000,
                use_own_wsol: false,
                complexity: RouteComplexityClass::ThreeHopMixedDlmm,
                legs: SmallVec::new(),
            },
        }
    }

    #[test]
    fn kolibrio_outbound_urls_and_jsonrpc_atomic_and_backrun_only_spec() {
        assert_eq!(KOLIBRIO_SOL_RPC_FRA, "https://fra-sol-rpc.kolibr.io/");
        assert_eq!(KOLIBRIO_SOL_RPC_GLOBAL, "https://sol-rpc.kolibr.io/");
        assert_eq!(KOLIBRIO_SOL_RPC_NY, "https://ny-sol-rpc.kolibr.io/");
        assert_eq!(KOLIBRIO_SOL_RPC_SLC, "https://slc-sol-rpc.kolibr.io/");
        assert_eq!(KOLIBRIO_SOL_RPC_TOKYO, "https://tokyo-sol-rpc.kolibr.io/");

        // Legacy placeholder URL automatically normalizes to official `fra-sol-rpc.kolibr.io`.
        assert_eq!(
            normalize_kolibrio_endpoint_url("https://fra-solana.kolibr.io"),
            "https://fra-sol-rpc.kolibr.io/"
        );
        assert_eq!(
            normalize_kolibrio_endpoint_url("https://fra-solana.kolibr.io?delay_ms=50"),
            "https://fra-sol-rpc.kolibr.io/?delay_ms=50"
        );

        let rev_pk = Pubkey::new_unique();
        let signed = dummy_signed_payload(0, 85_000_000);

        // 1. FullAtomicCapture -> `?rev_recv=<PK>&tx_broadcast_mode=public&frontrun_protection=true`
        //    with strict Solana `sendTransaction` JSON-RPC 2.0 body (`base64`).
        let atomic = OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: rev_pk,
            priority_micro_lamports: 2_500,
        };
        let (url_atomic, body_atomic) = build_kolibrio_ofa_url_and_body(
            KOLIBRIO_SOL_RPC_FRA,
            7,
            &signed.base64_tx,
            KolibrioTxEncoding::Base64,
            &atomic,
            &KolibrioQueryOptions::default(),
        );
        assert_eq!(
            url_atomic,
            format!(
                "https://fra-sol-rpc.kolibr.io/?rev_recv={rev_pk}&tx_broadcast_mode=public&frontrun_protection=true"
            )
        );
        assert_eq!(body_atomic["jsonrpc"], "2.0");
        assert_eq!(body_atomic["id"], 7);
        assert_eq!(body_atomic["method"], "sendTransaction");
        assert_eq!(body_atomic["params"][0], signed.base64_tx);
        assert_eq!(body_atomic["params"][1]["encoding"], "base64");
        assert_eq!(body_atomic["params"][1]["skipPreflight"], true);
        assert_eq!(body_atomic["params"][1]["maxRetries"], 0);
        // Official Kolibrio spec puts `rev_recv` and `tx_broadcast_mode` on the query string,
        // keeping `params[1]` strictly conformant with Solana's `RpcSendTransactionConfig`.
        assert!(body_atomic["params"][1].get("rev_recv").is_none());
        assert!(body_atomic["params"][1].get("backrun_only").is_none());

        // Legacy 3-arg helper stays 100% compatible.
        let compat_body = build_kolibrio_jsonrpc_body(7, "AQIDBA==", &atomic);
        assert_eq!(compat_body["method"], "sendTransaction");
        assert_eq!(compat_body["params"][0], "AQIDBA==");
        assert_eq!(compat_body["params"][1]["encoding"], "base64");
        assert_eq!(compat_body["params"][1]["skipPreflight"], true);

        // 2. BackrunOnlySignal -> enforces `tx_broadcast_mode=backrun_only` (even overriding an
        //    accidental `tx_broadcast_mode=public` on base_endpoint!) and supports `Base58` encoding.
        let signal = OfaSubmissionConfig::BackrunOnlySignal {
            rev_recv_address: rev_pk,
        };
        let b58_tx = encode_kolibrio_wire_tx(&signed, KolibrioTxEncoding::Base58).unwrap();
        assert_eq!(
            bs58::decode(&b58_tx).into_vec().unwrap(),
            signed.raw_tx_bytes
        );
        let (url_signal, body_signal) = build_kolibrio_ofa_url_and_body(
            "https://fra-sol-rpc.kolibr.io/?tx_broadcast_mode=public&delay_ms=50",
            8,
            &b58_tx,
            KolibrioTxEncoding::Base58,
            &signal,
            &KolibrioQueryOptions::default(),
        );
        assert!(url_signal.contains(&format!("rev_recv={rev_pk}")));
        assert!(url_signal.contains("tx_broadcast_mode=backrun_only"));
        assert!(!url_signal.contains("tx_broadcast_mode=public"));
        assert!(url_signal.contains("delay_ms=50"));
        assert_eq!(body_signal["params"][0], b58_tx);
        assert_eq!(body_signal["params"][1]["encoding"], "base58");

        // 3. Authenticated Kolibrio modes (`jito`, `tips_rebate`, `subsidy`) fail closed in live mode without GUID/api_key.
        let unauth_jito = OfaDualModeHttpTransport::new(
            OfaProviderFlavor::KolibrioFrankfurt,
            KOLIBRIO_SOL_RPC_FRA,
            None,
            atomic,
            200,
        )
        .unwrap()
        .with_kolibrio_options(KolibrioQueryOptions {
            atomic_broadcast_mode: Some(KolibrioBroadcastMode::Jito),
            delay_ms: Some(0),
            frontrun_protection: Some(true),
        });
        assert!(unauth_jito.prepare_wire_request(&signed, &atomic).is_err());

        let unauth_tips_rebate = OfaDualModeHttpTransport::new(
            OfaProviderFlavor::KolibrioFrankfurt,
            KOLIBRIO_SOL_RPC_FRA,
            None,
            atomic,
            200,
        )
        .unwrap()
        .with_kolibrio_options(KolibrioQueryOptions {
            atomic_broadcast_mode: Some(KolibrioBroadcastMode::TipsRebate),
            delay_ms: Some(50),
            frontrun_protection: Some(true),
        });
        assert!(unauth_tips_rebate
            .prepare_wire_request(&signed, &atomic)
            .is_err());

        let authed_tips_rebate = OfaDualModeHttpTransport::new(
            OfaProviderFlavor::KolibrioFrankfurt,
            KOLIBRIO_SOL_RPC_FRA,
            Some("550e8400-e29b-41d4-a716-446655440000".into()),
            atomic,
            200,
        )
        .unwrap()
        .with_kolibrio_options(KolibrioQueryOptions {
            atomic_broadcast_mode: Some(KolibrioBroadcastMode::TipsRebate),
            delay_ms: Some(50),
            frontrun_protection: Some(true),
        });
        let (tips_url, _) = authed_tips_rebate
            .prepare_wire_request(&signed, &atomic)
            .unwrap();
        assert!(tips_url.contains("tx_broadcast_mode=tips_rebate"));
        assert!(tips_url.contains("delay_ms=50"));
        assert!(tips_url.contains("api_key=550e8400-e29b-41d4-a716-446655440000"));

        // Ensure an endpoint that already carries `api_key=...` does not get a duplicate query parameter.
        let authed_existing_key = OfaDualModeHttpTransport::new(
            OfaProviderFlavor::KolibrioFrankfurt,
            "https://fra-sol-rpc.kolibr.io/?api_key=already-in-url",
            Some("550e8400-e29b-41d4-a716-446655440000".into()),
            atomic,
            200,
        )
        .unwrap();
        let (existing_url, _) = authed_existing_key
            .prepare_wire_request(&signed, &atomic)
            .unwrap();
        assert_eq!(existing_url.matches("api_key=").count(), 1);
        assert!(existing_url.contains("api_key=already-in-url"));

        // 4. Oversize V0 (> 1,232 B) fails closed.
        let mut oversize = signed.clone();
        oversize.raw_tx_bytes = vec![0xAA; MAX_SOLANA_V0_WIRE_BYTES + 1];
        assert!(encode_kolibrio_wire_tx(&oversize, KolibrioTxEncoding::Base64).is_err());
        assert!(authed_tips_rebate
            .prepare_wire_request(&oversize, &atomic)
            .is_err());
    }

    #[test]
    fn helius_and_bloxroute_builders_attach_rebate_address() {
        let rev_pk = Pubkey::new_unique();
        let mode = OfaSubmissionConfig::BackrunOnlySignal {
            rev_recv_address: rev_pk,
        };
        let (url, body) = build_helius_rebate_url_and_body(
            "https://fra-sender.helius-rpc.com/fast",
            99,
            "AQID",
            &mode,
        );
        assert_eq!(
            url,
            format!("https://fra-sender.helius-rpc.com/fast?rebate-address={rev_pk}")
        );
        assert_eq!(body["params"][0], "AQID");

        let bx = build_bloxroute_submit_body("AQID", &mode);
        assert_eq!(bx["frontRunningProtection"], true);
        assert_eq!(bx["revenueAddress"], rev_pk.to_string());
        assert_eq!(bx["backrunOnly"], true);

        // Helius does NOT have a `backrun_only` hold queue -> must fail-closed if configured as BackrunOnlySignal!
        assert!(OfaDualModeHttpTransport::new(
            OfaProviderFlavor::HeliusBackrunRebate,
            "https://fra-sender.helius-rpc.com/fast",
            None,
            mode,
            200,
        )
        .is_err());
    }

    #[test]
    fn kolibrio_ws_events_and_replies_alongside_flowra_and_bilateral() {
        let default_rev = Pubkey::new_unique();
        let frame_rev = Pubkey::new_unique();
        let fake_client_tx = vec![0x80u8; 180];
        let fake_b64 = B64.encode(&fake_client_tx);
        let fake_b58 = bs58::encode(&fake_client_tx).into_string();

        // 1. Kolibrio Searcher WS: GUID vs Bearer auth header formatting
        assert_eq!(
            format_ws_authorization_header(
                B2bPartnerKind::KolibrioSealedWs,
                "550e8400-e29b-41d4-a716-446655440000"
            ),
            "550e8400-e29b-41d4-a716-446655440000"
        );
        assert_eq!(
            format_ws_authorization_header(B2bPartnerKind::KolibrioSealedWs, "opaque-tok-1"),
            "Bearer opaque-tok-1"
        );
        assert_eq!(
            format_ws_authorization_header(B2bPartnerKind::FlowraVisibleOoaWs, "Bearer already"),
            "Bearer already"
        );

        let kol_cfg = B2bWsSessionConfig {
            partner: B2bPartnerKind::KolibrioSealedWs,
            ws_url: "wss://fra-sol-rpc.kolibr.io/ws".to_string(),
            auth_bearer: Some("550e8400-e29b-41d4-a716-446655440000".to_string()),
            default_revshare_recipient: default_rev,
            calibrated_rebate_bps: DEFAULT_CALIBRATED_REBATE_BPS,
            flowra_max_rebate_bps: 9_000,
            bilateral_partner_rebate_bps: 8_000,
        };

        // Kolibrio JSON-RPC 2.0 object `params` with numeric `id`, base58 `signal`, `rev_recv`, and `delay_ms`
        let kol_inbound_num = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 4242u64,
            "method": "kolibrio_orderflowSignal",
            "params": {
                "signal": fake_b58,
                "rev_recv": frame_rev.to_string(),
                "delay_ms": 50u64
            }
        });
        let kol_order_num =
            parse_inbound_b2b_frame(&kol_cfg, kol_inbound_num.to_string().as_bytes(), false)
                .expect("valid Kolibrio numeric-id signal frame");
        assert_eq!(kol_order_num.auction_or_request_id, "4242");
        assert_eq!(kol_order_num.raw_json_id, serde_json::json!(4242u64));
        assert_eq!(kol_order_num.client_tx_bytes, fake_client_tx);
        assert_eq!(kol_order_num.deadline_ms, Some(50));
        assert_eq!(kol_order_num.revshare_recipient(), frame_rev);

        let signed_kol = dummy_signed_payload(18_000_000, 81_985_000);
        let kol_reply = build_outbound_b2b_reply(&kol_order_num, &signed_kol);
        assert_eq!(kol_reply["jsonrpc"], "2.0");
        assert_eq!(kol_reply["id"], 4242u64);
        assert_eq!(kol_reply["method"], "jito_backrun");
        assert_eq!(kol_reply["params"]["auction_id"], "4242");
        assert_eq!(kol_reply["params"]["backrun_tx"], signed_kol.base64_tx);
        assert_eq!(kol_reply["params"]["encoding"], "base64");
        assert_eq!(kol_reply["params"]["signature"], signed_kol.signature_b58);
        assert_eq!(kol_reply["params"]["bid_lamports"], 18_000_000u64);
        assert_eq!(kol_reply["params"]["rev_recv"], frame_rev.to_string());

        // Kolibrio JSON-RPC 2.0 array `params: [{...}]` and PubSub `params.result` notifications
        let kol_inbound_arr = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "orderflow_auction",
            "params": [{
                "auction_id": "kol-arr-77",
                "unsigned_tx": fake_b64,
                "window_ms": 65u64
            }]
        });
        let kol_order_arr =
            parse_inbound_b2b_frame(&kol_cfg, kol_inbound_arr.to_string().as_bytes(), false)
                .expect("valid Kolibrio array-params signal frame");
        assert_eq!(kol_order_arr.raw_json_id, serde_json::json!("kol-arr-77"));
        assert_eq!(kol_order_arr.deadline_ms, Some(65));
        assert_eq!(kol_order_arr.revshare_recipient(), default_rev);

        let kol_inbound_pubsub = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "kolibrio_subscription",
            "params": {
                "subscription": "sub-fra-01",
                "result": {
                    "signal_id": "kol-pub-88",
                    "tx_base64": fake_b64,
                    "delay_ms": 40u64
                }
            }
        });
        let kol_order_pub =
            parse_inbound_b2b_frame(&kol_cfg, kol_inbound_pubsub.to_string().as_bytes(), false)
                .expect("valid Kolibrio PubSub signal frame");
        assert_eq!(kol_order_pub.raw_json_id, serde_json::json!("kol-pub-88"));
        assert_eq!(kol_order_pub.deadline_ms, Some(40));

        // 2. FLOWRA 200ms Visible OOA non-regression
        let flowra_cfg = B2bWsSessionConfig {
            partner: B2bPartnerKind::FlowraVisibleOoaWs,
            ws_url: "wss://ooa.flowra.io/ws".to_string(),
            auth_bearer: None,
            default_revshare_recipient: default_rev,
            calibrated_rebate_bps: DEFAULT_CALIBRATED_REBATE_BPS,
            flowra_max_rebate_bps: 9_000,
            bilateral_partner_rebate_bps: 8_000,
        };
        let inbound_json = serde_json::json!({
            "auction_id": "flw-cycle-901",
            "tx_base64": fake_b64,
            "current_best_bid_lamports": 12_500_000u64,
            "min_increment_lamports": 50_000u64,
            "revshare_address": frame_rev.to_string(),
            "cycle_remaining_ms": 140u64
        });
        let order =
            parse_inbound_b2b_frame(&flowra_cfg, inbound_json.to_string().as_bytes(), false)
                .expect("valid FLOWRA frame");
        assert_eq!(order.auction_or_request_id, "flw-cycle-901");
        assert_eq!(order.client_tx_bytes, fake_client_tx);
        assert_eq!(
            order.policy,
            B2bBidPolicy::VisibleOutbid {
                current_best_bid_lamports: 12_500_000,
                min_increment_lamports: 50_000,
                max_rebate_bps: 9_000,
                revshare_recipient: frame_rev,
            }
        );

        let signed = dummy_signed_payload(12_550_000, 87_435_000);
        let reply = build_outbound_b2b_reply(&order, &signed);
        assert_eq!(reply["type"], "submit_bid");
        assert_eq!(reply["auction_id"], "flw-cycle-901");
        assert_eq!(reply["bid_lamports"], 12_550_000);
        assert_eq!(reply["signed_v0_base64"], signed.base64_tx);

        // 3. Frankfurt 80/20 Bilateral Tx Sender non-regression
        let bilat_cfg = B2bWsSessionConfig {
            partner: B2bPartnerKind::BilateralSenderWs,
            ws_url: "wss://fra-sender.partner.io/ws".to_string(),
            ..flowra_cfg
        };
        let bilat_in = serde_json::json!({
            "request_id": "snd-101",
            "client_tx": B64.encode(&fake_client_tx),
            "partner_rebate_bps": 8_000u64
        });
        let bilat_order =
            parse_inbound_b2b_frame(&bilat_cfg, bilat_in.to_string().as_bytes(), false).unwrap();
        let bilat_reply = build_outbound_b2b_reply(&bilat_order, &signed);
        assert_eq!(bilat_reply["request_id"], "snd-101");
        assert_eq!(bilat_reply["client_rebate_lamports"], 12_550_000);
        assert_eq!(bilat_reply["backrun_v0_base64"], signed.base64_tx);
    }

    #[tokio::test]
    async fn dry_run_guarantees_zero_network_broadcast_for_ofa_http_and_b2b_ws() {
        // Part A: Outbound Kolibrio OFA HTTP transport with `dry_run = true`
        let http_spy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http_addr = http_spy.local_addr().unwrap();
        let http_connections = Arc::new(AtomicUsize::new(0));
        let http_conn_cl = Arc::clone(&http_connections);
        let http_spy_task = tokio::spawn(async move {
            while let Ok((_sock, _peer)) = http_spy.accept().await {
                http_conn_cl.fetch_add(1, Ordering::SeqCst);
            }
        });

        let rev_pk = Pubkey::new_unique();
        let atomic_mode = OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: rev_pk,
            priority_micro_lamports: 1_500,
        };
        let backrun_mode = OfaSubmissionConfig::BackrunOnlySignal {
            rev_recv_address: rev_pk,
        };
        let transport = OfaDualModeHttpTransport::new(
            OfaProviderFlavor::KolibrioFrankfurt,
            format!("http://{http_addr}/?delay_ms=50"),
            Some("550e8400-e29b-41d4-a716-446655440000".into()),
            atomic_mode,
            200,
        )
        .unwrap()
        .with_dry_run(true);
        assert!(transport.is_dry_run());

        let signed = dummy_signed_payload(10_000_000, 90_000_000);
        let receipt_atomic = transport.submit_signed_v0(&signed).await.unwrap();
        assert!(receipt_atomic.accepted);
        assert_eq!(receipt_atomic.channel, "ofa_kolibrio_fra");
        assert_eq!(receipt_atomic.signature_b58, signed.signature_b58);
        let pid_atomic = receipt_atomic.provider_id.expect("dry-run provider_id");
        assert!(
            pid_atomic.starts_with("dry-run-kolibrio-atomic-42-"),
            "unexpected atomic dry-run id: {pid_atomic}"
        );

        let receipt_backrun = transport
            .submit_signed_v0_with_mode(&signed, &backrun_mode)
            .await
            .unwrap();
        assert!(receipt_backrun.accepted);
        let pid_backrun = receipt_backrun.provider_id.expect("dry-run provider_id");
        assert!(
            pid_backrun.starts_with("dry-run-kolibrio-backrun-only-42-"),
            "unexpected backrun dry-run id: {pid_backrun}"
        );

        tokio::time::sleep(Duration::from_millis(25)).await;
        assert_eq!(
            http_connections.load(Ordering::SeqCst),
            0,
            "dry_run OFA HTTP transport must open ZERO TCP connections"
        );
        http_spy_task.abort();

        // Part B: Inbound -> Outbound Kolibrio B2B WebSocket session with `dry_run = true`
        let ws_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ws_addr = ws_listener.local_addr().unwrap();
        let server_received_bids = Arc::new(AtomicUsize::new(0));
        let server_bids_cl = Arc::clone(&server_received_bids);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (order_processed_tx, order_processed_rx) = tokio::sync::oneshot::channel::<()>();

        let fake_signal_b64 = B64.encode(vec![0x42u8; 160]);
        let server_task = tokio::spawn(async move {
            let (tcp, _) = ws_listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            let frame = serde_json::json!({
                "jsonrpc": "2.0",
                "id": "kol-shadow-1",
                "method": "kolibrio_orderflowSignal",
                "params": {
                    "signal": fake_signal_b64,
                    "delay_ms": 500u64
                }
            });
            ws.send(Message::Text(frame.to_string())).await.unwrap();
            while let Some(Ok(msg)) = ws.next().await {
                match msg {
                    Message::Text(_) | Message::Binary(_) => {
                        server_bids_cl.fetch_add(1, Ordering::SeqCst);
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
        });

        let ws_cfg = B2bWsSessionConfig {
            partner: B2bPartnerKind::KolibrioSealedWs,
            ws_url: format!("ws://{ws_addr}/ws"),
            auth_bearer: Some("550e8400-e29b-41d4-a716-446655440000".into()),
            default_revshare_recipient: rev_pk,
            calibrated_rebate_bps: DEFAULT_CALIBRATED_REBATE_BPS,
            flowra_max_rebate_bps: 9_000,
            bilateral_partner_rebate_bps: 8_000,
        };

        // Direct unit verification of `prepare_outbound_b2b_reply(..., dry_run = true)`
        let sample_order = parse_inbound_b2b_frame(
            &ws_cfg,
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": "kol-shadow-1",
                "params": { "signal": B64.encode(vec![0x42u8; 160]), "delay_ms": 50u64 }
            })
            .to_string()
            .as_bytes(),
            false,
        )
        .unwrap();
        let (dry_wire, dry_ws_receipt) =
            prepare_outbound_b2b_reply(&sample_order, &signed, true).unwrap();
        assert!(dry_wire.is_none(), "dry_run WS reply must suppress wire frame");
        assert!(dry_ws_receipt
            .provider_id
            .as_deref()
            .unwrap()
            .starts_with("dry-run-kolibrio-kol-shadow-1-"));

        let solve_calls = Arc::new(AtomicUsize::new(0));
        let solve_calls_cl = Arc::clone(&solve_calls);
        let notify_cell = std::sync::Mutex::new(Some(order_processed_tx));
        let signed_for_ws = signed.clone();

        let client_task = tokio::spawn(async move {
            run_b2b_websocket_session_with_dry_run(ws_cfg, true, shutdown_rx, move |_order| {
                solve_calls_cl.fetch_add(1, Ordering::SeqCst);
                if let Ok(mut guard) = notify_cell.lock() {
                    if let Some(tx) = guard.take() {
                        let _ = tx.send(());
                    }
                }
                Some(signed_for_ws.clone())
            })
            .await
            .unwrap()
        });

        tokio::time::timeout(Duration::from_secs(3), order_processed_rx)
            .await
            .expect("WS order solved timeout")
            .unwrap();
        tokio::time::sleep(Duration::from_millis(25)).await;
        let _ = shutdown_tx.send(true);

        let sent_live = tokio::time::timeout(Duration::from_secs(3), client_task)
            .await
            .unwrap()
            .unwrap();
        let _ = tokio::time::timeout(Duration::from_secs(2), server_task).await;

        assert_eq!(solve_calls.load(Ordering::SeqCst), 1);
        assert_eq!(sent_live, 0, "dry_run WS session must send 0 live replies");
        assert_eq!(
            server_received_bids.load(Ordering::SeqCst),
            0,
            "WS peer must receive ZERO bid frames in dry_run mode"
        );
    }

    #[tokio::test]
    async fn secret_redaction_scrubs_ofa_and_ws_configs_and_live_http_errors() {
        let rev_pk = Pubkey::new_unique();
        let mode = OfaSubmissionConfig::FullAtomicCapture {
            rev_recv_address: rev_pk,
            priority_micro_lamports: 1_000,
        };

        let ofa_transport = OfaDualModeHttpTransport::new(
            OfaProviderFlavor::KolibrioFrankfurt,
            "https://user:BASIC_PASS_SECRET_000@fra-sol-rpc.kolibr.io/?api_key=QUERY_API_KEY_SECRET_222&delay_ms=50",
            Some("KOLIBRIO_GUID_SECRET_111".into()),
            mode,
            150,
        )
        .unwrap();
        let ofa_dbg = format!("{ofa_transport:?}");
        assert!(!ofa_dbg.contains("BASIC_PASS_SECRET_000"), "{ofa_dbg}");
        assert!(!ofa_dbg.contains("QUERY_API_KEY_SECRET_222"), "{ofa_dbg}");
        assert!(!ofa_dbg.contains("KOLIBRIO_GUID_SECRET_111"), "{ofa_dbg}");
        assert!(ofa_dbg.contains("<REDACTED>"));

        let ws_cfg = B2bWsSessionConfig {
            partner: B2bPartnerKind::KolibrioSealedWs,
            ws_url: "wss://fra-sol-rpc.kolibr.io/ws?token=WS_QUERY_TOK_SECRET_444&x-token=WS_XTOK_445".into(),
            auth_bearer: Some("WS_BEARER_SECRET_333".into()),
            default_revshare_recipient: rev_pk,
            calibrated_rebate_bps: DEFAULT_CALIBRATED_REBATE_BPS,
            flowra_max_rebate_bps: 9_000,
            bilateral_partner_rebate_bps: 8_000,
        };
        let ws_dbg = format!("{ws_cfg:?}");
        assert!(!ws_dbg.contains("WS_QUERY_TOK_SECRET_444"), "{ws_dbg}");
        assert!(!ws_dbg.contains("WS_XTOK_445"), "{ws_dbg}");
        assert!(!ws_dbg.contains("WS_BEARER_SECRET_333"), "{ws_dbg}");
        assert!(ws_dbg.contains("<REDACTED>"));

        // Live HTTP failure against an immediately-closed local port must scrub query secrets from reqwest::Error!
        let ephemeral = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_addr = ephemeral.local_addr().unwrap();
        drop(ephemeral);

        let live_transport = OfaDualModeHttpTransport::new(
            OfaProviderFlavor::KolibrioFrankfurt,
            format!("http://{closed_addr}/?api_key=LIVE_ERR_API_KEY_SECRET_555&token=LIVE_ERR_TOK_666"),
            Some("LIVE_GUID_SECRET_777".into()),
            mode,
            100,
        )
        .unwrap();
        let signed = dummy_signed_payload(0, 50_000_000);
        let err = live_transport
            .submit_signed_v0(&signed)
            .await
            .expect_err("closed local port must fail");
        let err_chain = format!("{err:#}");
        assert!(
            !err_chain.contains("LIVE_ERR_API_KEY_SECRET_555"),
            "leaked api_key in HTTP error: {err_chain}"
        );
        assert!(
            !err_chain.contains("LIVE_ERR_TOK_666"),
            "leaked token in HTTP error: {err_chain}"
        );
        assert!(!err_chain.contains("LIVE_GUID_SECRET_777"));
    }

    #[tokio::test]
    async fn http_200_null_or_missing_result_is_rejected() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for _ in 0..2 {
                if let Ok((mut sock, _)) = listener.accept().await {
                    let mut buf = [0u8; 2048];
                    let _ = sock.read(&mut buf).await;
                    let body = r#"{"jsonrpc":"2.0","id":1,"result":null}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            }
        });

        let rev_pk = Pubkey::new_unique();
        let mode = OfaSubmissionConfig::BackrunOnlySignal {
            rev_recv_address: rev_pk,
        };
        let transport = OfaDualModeHttpTransport::new(
            OfaProviderFlavor::KolibrioFrankfurt,
            format!("http://{addr}/"),
            None,
            mode,
            500,
        )
        .unwrap();
        let signed = dummy_signed_payload(0, 50_000_000);
        let err = transport
            .submit_signed_v0(&signed)
            .await
            .expect_err("null result on HTTP 200 must fail");
        assert!(err.to_string().contains("result"), "{err}");
    }

    #[test]
    fn format_ws_authorization_header_handles_multibyte_utf8_without_panic() {
        let h = format_ws_authorization_header(B2bPartnerKind::KolibrioSealedWs, "🦀🦀éé");
        assert_eq!(h, "Bearer 🦀🦀éé");
    }
}
