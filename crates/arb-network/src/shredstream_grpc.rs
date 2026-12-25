//! eRPC Direct Shreds — Jito-compatible `ShredstreamProxy` gRPC client.
//!
//! Subscribes to `shredstream.ShredstreamProxy/SubscribeEntries` and streams
//! `Entry { slot, entries }` where `entries` is serialized `Vec<solana_entry::entry::Entry>`
//! (Agave 4.2 SIMD-0385 Transaction V1 `0x81`, V0 `0x80`, and Legacy) — the pre-block feed
//! (~300–500 ms before Geyser confirms the same slot state).

#[cfg(not(feature = "grpc"))]
use tokio::sync::{mpsc, watch};

use crate::shred_entries::ShredTxIndex;

/// Raw shred entry batch: `slot` + still-serialized `entries` payload + optional pre-parsed metadata.
#[derive(Debug, Clone)]
pub struct ShredBatch {
    pub slot: u64,
    pub entries: Vec<u8>,
    pub tx_index: Option<Vec<ShredTxIndex>>,
    pub fec_set_index: Option<u32>,
    pub max_shred_index: Option<u32>,
    pub reference_tick: Option<u8>,
    pub last_in_slot: bool,
}

#[cfg(feature = "grpc")]
mod imp {
    use super::ShredBatch;
    use tokio::sync::{mpsc, watch};
    use tonic::transport::{Channel, ClientTlsConfig, Endpoint};
    use tracing::{error, info, warn};

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct SubscribeEntriesRequest {}

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Entry {
        #[prost(uint64, tag = "1")]
        pub slot: u64,
        /// Serialized `Vec<solana_entry::entry::Entry>`.
        #[prost(bytes = "vec", tag = "2")]
        pub entries: Vec<u8>,
    }

    type AuthInterceptor =
        dyn FnMut(tonic::Request<()>) -> Result<tonic::Request<()>, tonic::Status> + Send + 'static;

    pub fn make_auth_interceptor(
        x_token: Option<String>,
    ) -> Result<Box<AuthInterceptor>, String> {
        let meta: Option<tonic::metadata::MetadataValue<tonic::metadata::Ascii>> = x_token
            .filter(|t| !t.trim().is_empty())
            .map(|t| t.parse())
            .transpose()
            .map_err(|e: tonic::metadata::errors::InvalidMetadataValue| {
                format!("x-token metadata: {e}")
            })?;
        Ok(Box::new(move |mut req: tonic::Request<()>| {
            if let Some(m) = &meta {
                req.metadata_mut().insert("x-token", m.clone());
            }
            Ok(req)
        }))
    }

    async fn connect_and_stream(
        endpoint: &str,
        x_token: Option<String>,
        sender: &mpsc::Sender<ShredBatch>,
        shutdown_rx: &mut watch::Receiver<bool>,
    ) -> Result<(), String> {
        let mut ep = Endpoint::from_shared(endpoint.to_string())
            .map_err(|e| format!("invalid endpoint: {e}"))?
            .connect_timeout(std::time::Duration::from_secs(5))
            .http2_adaptive_window(true);
        // Never set per-request `.timeout()` on a long-lived server-streaming RPC.
        if endpoint.starts_with("https://") {
            ep = ep
                .tls_config(ClientTlsConfig::new().with_webpki_roots())
                .map_err(|e| format!("tls: {e}"))?;
        }
        let interceptor = make_auth_interceptor(x_token)?;
        let channel: Channel = tokio::select! {
            biased;
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    return Ok(());
                }
                ep.connect().await.map_err(|e| format!("connect: {e}"))?
            }
            res = ep.connect() => res.map_err(|e| format!("connect: {e}"))?,
        };
        info!("[SHRED] Connected to {}", arb_config::redact_url(endpoint));

        let svc = tonic::service::interceptor::InterceptedService::new(channel, interceptor);
        let mut client = tonic::client::Grpc::new(svc).max_decoding_message_size(64 * 1024 * 1024);
        client
            .ready()
            .await
            .map_err(|e| format!("poll_ready: {e}"))?;
        let request = tonic::Request::new(SubscribeEntriesRequest {});
        let mut stream = client
            .server_streaming(
                request,
                tonic::codegen::http::uri::PathAndQuery::from_static(
                    "/shredstream.ShredstreamProxy/SubscribeEntries",
                ),
                tonic::codec::ProstCodec::<SubscribeEntriesRequest, Entry>::default(),
            )
            .await
            .map_err(|e| format!("subscribe: {e}"))?
            .into_inner();

        info!("[SHRED] Subscribed to /shredstream.ShredstreamProxy/SubscribeEntries — streaming entries");
        use tokio_stream::StreamExt;
        let mut n: u64 = 0;
        loop {
            let item_opt = tokio::select! {
                biased;
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        return Ok(());
                    }
                    continue;
                }
                next = stream.next() => next,
            };
            let Some(item) = item_opt else {
                break;
            };
            let entry = item.map_err(|e| format!("stream: {e}"))?;
            crate::shred_dirty::observe_slot_first_seen_global(entry.slot);
            n += 1;
            if n == 1 || n % 5_000 == 0 {
                info!("[SHRED] {} entries streamed (slot {})", n, entry.slot);
            }
            match sender.try_send(ShredBatch {
                slot: entry.slot,
                entries: entry.entries,
                tx_index: None,
                fec_set_index: None,
                max_shred_index: None,
                reference_tick: None,
                last_in_slot: false,
            }) {
                Ok(()) => {}
                Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                    if n % 256 == 0 {
                        warn!("[SHRED] Channel full, dropping entry (slot {})", entry.slot);
                    }
                }
                Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                    return Err("consumer disconnected".into());
                }
            }
        }
        Err("stream ended".into())
    }

    /// Reconnect loop with exponential backoff (`1 s -> 15 s`), shutting down cleanly via `shutdown_rx`.
    pub async fn run_shredstream_with_shutdown(
        endpoint: String,
        x_token: Option<String>,
        sender: mpsc::Sender<ShredBatch>,
        mut shutdown_rx: watch::Receiver<bool>,
    ) {
        let mut delay = std::time::Duration::from_secs(1);
        let max_delay = std::time::Duration::from_secs(15);
        while !*shutdown_rx.borrow() {
            let connected_at = std::time::Instant::now();
            match connect_and_stream(&endpoint, x_token.clone(), &sender, &mut shutdown_rx).await {
                Ok(()) => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                    warn!("[SHRED] Stream ended cleanly; reconnecting");
                    delay = std::time::Duration::from_millis(250);
                }
                Err(e) => {
                    if connected_at.elapsed() >= std::time::Duration::from_secs(30) {
                        delay = std::time::Duration::from_secs(1);
                    }
                    error!(
                        "[SHRED] {} ({}). Reconnecting in {:?}",
                        arb_config::redact_err_str(&e),
                        arb_config::redact_url(&endpoint),
                        delay
                    );
                }
            }
            if *shutdown_rx.borrow() {
                break;
            }
            tokio::select! {
                biased;
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() { break; }
                }
                _ = tokio::time::sleep(delay) => {}
            }
            delay = (delay * 2).min(max_delay);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use prost::Message as _;

        #[test]
        fn entry_wire_format_matches_jito_proto() {
            let e = Entry {
                slot: 42,
                entries: vec![1, 2, 3],
            };
            assert_eq!(e.encode_to_vec(), vec![0x08, 0x2A, 0x12, 0x03, 1, 2, 3]);
            let back = Entry::decode(&[0x08, 0x2A, 0x12, 0x03, 1, 2, 3][..]).unwrap();
            assert_eq!(back.slot, 42);
            assert_eq!(back.entries, vec![1, 2, 3]);
        }

        #[test]
        fn empty_request_encodes_to_nothing() {
            assert!(SubscribeEntriesRequest {}.encode_to_vec().is_empty());
        }

        #[test]
        fn interceptor_injects_x_token() {
            let mut f = make_auth_interceptor(Some("secret-key".into())).unwrap();
            let req = f(tonic::Request::new(())).unwrap();
            assert_eq!(
                req.metadata().get("x-token").unwrap().to_str().unwrap(),
                "secret-key"
            );
        }

        #[test]
        fn interceptor_none_leaves_metadata_empty() {
            let mut f = make_auth_interceptor(None).unwrap();
            let req = f(tonic::Request::new(())).unwrap();
            assert!(req.metadata().get("x-token").is_none());
        }
    }
}

#[cfg(feature = "grpc")]
pub use imp::*;

#[cfg(not(feature = "grpc"))]
pub async fn run_shredstream_with_shutdown(
    _endpoint: String,
    _x_token: Option<String>,
    _sender: mpsc::Sender<ShredBatch>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    while !*shutdown_rx.borrow() {
        if shutdown_rx.changed().await.is_err() {
            break;
        }
    }
}
