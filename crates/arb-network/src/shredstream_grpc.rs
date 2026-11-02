//! eRPC Direct Shreds — Jito-compatible `ShredstreamProxy` gRPC client.
//!
//! Subscribes to `shredstream.ShredstreamProxy/SubscribeEntries` and
//! streams `Entry { slot, entries }` where `entries` is a bincode-
//! serialized `Vec<solana_entry::entry::Entry>` — the pre-block feed
//! (~500ms before Geyser confirms the same state). Messages are hand-
//! derived with prost — the wire type is 3 fields, no protoc needed.
//!
//! Pure additive: nothing runs unless `erpc.shredstream_endpoint` is set.

#[cfg(feature = "grpc")]
mod imp {
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct SubscribeEntriesRequest {}

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct Entry {
        #[prost(uint64, tag = "1")]
        pub slot: u64,
        /// bincode `Vec<solana_entry::entry::Entry>`.
        #[prost(bytes = "vec", tag = "2")]
        pub entries: Vec<u8>,
    }

    use tokio::sync::mpsc;
    use tonic::transport::{Channel, ClientTlsConfig, Endpoint};
    use tracing::{error, info, warn};

    /// Raw shred entry batch: slot + still-serialized entries payload.
    /// Decoding happens consumer-side (hot loop) to keep this task lean.
    #[derive(Debug)]
    pub struct ShredBatch {
        pub slot: u64,
        pub entries: Vec<u8>,
    }

    /// x-token metadata auth — same scheme as eRPC Geyser. tonic's
    /// `Endpoint` has no `interceptor`; the auth is applied by wrapping
    /// the channel in `InterceptedService` before handing it to `Grpc`.
    type AuthInterceptor = dyn FnMut(
            tonic::Request<()>,
        ) -> Result<tonic::Request<()>, tonic::Status>
        + Send
        + 'static;

    fn make_auth_interceptor(
        x_token: Option<String>,
    ) -> Result<Box<AuthInterceptor>, String> {
        let meta: Option<tonic::metadata::MetadataValue<tonic::metadata::Ascii>> =
            x_token.map(|t| t.parse()).transpose().map_err(
                |e: tonic::metadata::errors::InvalidMetadataValue| {
                    format!("x-token metadata: {e}")
                },
            )?;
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
    ) -> Result<(), String> {
        let mut ep = Endpoint::from_shared(endpoint.to_string())
            .map_err(|e| format!("invalid endpoint: {e}"))?
            .connect_timeout(std::time::Duration::from_secs(5));
        // NOTE: no per-request `.timeout()` — this is a long-lived
        // server stream; a request timeout would kill it every N s.
        // Staleness is detected by the stream erroring out instead.
        if endpoint.starts_with("https://") {
            ep = ep
                .tls_config(ClientTlsConfig::new().with_webpki_roots())
                .map_err(|e| format!("tls: {e}"))?;
        }
        let interceptor = make_auth_interceptor(x_token)?;
        let channel: Channel = ep
            .connect()
            .await
            .map_err(|e| format!("connect: {e}"))?;
        info!("[SHRED] Connected to {endpoint}");

        let svc = tonic::service::interceptor::InterceptedService::new(
            channel, interceptor,
        );
        let mut client = tonic::client::Grpc::new(svc);
        // Generated stubs call `ready()` before every RPC — our hand-
        // written call must do the same or the tower Buffer panics with
        // "buffer full; poll_ready must be called first".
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

        info!("[SHRED] Subscribed — streaming entries");
        use tokio_stream::StreamExt;
        let mut n: u64 = 0;
        while let Some(item) = stream.next().await {
            let entry = item.map_err(|e| format!("stream: {e}"))?;
            n += 1;
            if n % 2000 == 0 {
                info!("[SHRED] {} entries streamed (slot {})", n, entry.slot);
            }
            match sender.try_send(ShredBatch {
                slot: entry.slot,
                entries: entry.entries,
            }) {
                Ok(()) => {}
                Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                    warn!("[SHRED] Channel full, dropping entry (slot {})", entry.slot);
                }
                Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                    return Err("consumer disconnected".into());
                }
            }
        }
        Err("stream ended".into())
    }

    /// Reconnect loop, same backoff shape as `grpc_stream`.
    pub async fn run_shredstream(
        endpoint: String,
        x_token: Option<String>,
        sender: mpsc::Sender<ShredBatch>,
    ) {
        let mut delay = std::time::Duration::from_secs(1);
        let max = std::time::Duration::from_secs(30);
        loop {
            match connect_and_stream(&endpoint, x_token.clone(), &sender).await {
                Err(e) => {
                    error!("[SHRED] {}. Reconnecting in {:?}", e, delay);
                }
                Ok(()) => {
                    warn!("[SHRED] Stream ended cleanly; reconnecting");
                    delay = std::time::Duration::from_millis(100);
                }
            }
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(max);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use prost::Message as _;

        #[test]
        fn entry_wire_format_matches_jito_proto() {
            // field 1 uint64 varint (tag 0x08), field 2 bytes (tag 0x12)
            let e = Entry { slot: 42, entries: vec![1, 2, 3] };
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
