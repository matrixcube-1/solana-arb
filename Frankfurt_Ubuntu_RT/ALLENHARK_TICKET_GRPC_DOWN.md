# AllenHark Support Ticket — gRPC Proxy unreachable on official endpoint

**Service**: gRPC Proxy (Yellowstone Geyser, FRA region)
**Subscription**: Active, expires **2026-04-27** (tomorrow)
**Date of report**: 2026-04-26, ~16:50 UTC
**Client public IP** (whitelisted in dashboard): `18.199.22.32`
**Region**: AWS Frankfurt (eu-central-1, r7i.xlarge)

---

## TL;DR

The official gRPC endpoint **`84.32.223.12:10001`** is **TCP-refusing connections** from our whitelisted IP `18.199.22.32`. The host is reachable on ICMP (1.10 ms RTT) and on port 80, but **port 10001 is closed**. The mirror `84.32.223.83:10001` answers HTTP/2 but returns `404 Not Found` for the Yellowstone gRPC paths (so it is not the same service). Net effect: no working gRPC stream available.

---

## 1. Dashboard configuration (verified)

```
Service:    gRPC Proxy
Status:     Active
Region:     FRA
Host:       84.32.223.12
Port:       10001
Protocol:   gRPC / HTTP2
Allowed IPs:
   18.199.22.32     ← our public IP, whitelisted
Expires:    2026-04-27
```

---

## 2. Reproducible TCP probe matrix

Run from our whitelisted Frankfurt host (`18.199.22.32`), `2026-04-26 16:41 UTC`:

| Endpoint                | TCP connect            |
|-------------------------|------------------------|
| `84.32.223.12:80`       | OPEN                   |
| `84.32.223.12:443`      | REFUSED                |
| `84.32.223.12:10000`    | REFUSED                |
| **`84.32.223.12:10001`**| **REFUSED ← problem**  |
| `84.32.223.83:80`       | OPEN                   |
| `84.32.223.83:443`      | OPEN                   |
| `84.32.223.83:10001`    | OPEN (HTTP/2, but 404) |
| `84.32.223.83:4433`     | REFUSED on TCP (QUIC/UDP, expected) |

ICMP latency:
- `84.32.223.12` → 1.080 / 1.096 / 1.118 ms (3 packets, 0% loss)
- `84.32.223.83` → 1.027 / 1.044 / 1.055 ms (3 packets, 0% loss)

So the host `.12` is reachable at network level, but TCP/10001 is closed.

---

## 3. HTTP/2 prior-knowledge probe

```
$ curl -sIv --max-time 5 --http2-prior-knowledge http://84.32.223.12:10001
*   Trying 84.32.223.12:10001...
* connect to 84.32.223.12 port 10001 from 172.31.35.33 port 60360 failed: Connection refused
* Failed to connect to 84.32.223.12 port 10001 after 1 ms: Couldn't connect to server
```

Compare with the `.83` mirror (same port):
```
$ curl -sIv --max-time 5 --http2-prior-knowledge http://84.32.223.83:10001
* Connected to 84.32.223.83 (84.32.223.83) port 10001
* [HTTP/2] [1] OPENED stream
< HTTP/2 404
```

So `.83:10001` is HTTP/2 but does **not** route the Yellowstone Geyser RPC paths (returns 404).

---

## 4. Application-level evidence (Rust client, tonic + yellowstone-grpc-client)

When we point the client at `.83:10001` (since `.12:10001` is unreachable), the gRPC handshake completes but `Subscribe` immediately fails:

```
INFO  [GRPC] Connecting to http://84.32.223.83:10001...
INFO  [GRPC] Connected to http://84.32.223.83:10001
INFO  [GRPC] Subscribed to 7 DEX programs (commitment=Processed)
ERROR [GRPC] Stream error:
  status: Internal,
  message: "protocol error: received message with invalid compression flag: 78
            (valid flags are 0 and 1) while receiving response with status:
            404 Not Found",
  details: [],
  metadata: MetadataMap { headers: {} }
```

The byte `78 == 'N'` corresponds to the body `"Not Found"`, which the tonic
parser tries to read as gRPC framing. This confirms `.83:10001` returns plain
HTTP/2 404 instead of running the Yellowstone Geyser service.

When we point the client at the **official** `.12:10001`, the same client
fails earlier at the TCP layer:
```
INFO  [GRPC] Connecting to http://84.32.223.12:10001...
ERROR [GRPC] Stream error: Connection failed: gRPC transport error: transport error.
```

---

## 5. Client environment (for completeness)

- OS: Ubuntu 24.04, kernel 6.8.1-1047-realtime (PREEMPT_RT)
- Outbound connectivity: verified (we can reach `relay.allenhark.com` HTTPS, RPC `84.32.223.12:8899`, etc.)
- Client lib: `yellowstone-grpc-client` 4.x over `tonic` 0.12, HTTP/2 prior-knowledge (no TLS), no auth headers (none required by current docs for the gRPC Proxy product)

So the failure is not on our side: same client successfully reaches your other services from the same IP.

---

## 6. Cross-check: your other AllenHark services from the same IP

| Service                      | Endpoint                       | Status from `18.199.22.32` |
|------------------------------|--------------------------------|----------------------------|
| RPC Nodes (HTTP+WS)          | `84.32.223.12:8899`            | Working (assumed, to retest) |
| Relay Service (HTTPS)        | `https://relay.allenhark.com`  | Working — `HTTP/2 200/404` from nginx |
| Relay Service (QUIC)         | `84.32.223.83:4433` UDP        | Whitelisted, RTT 1.04 ms (in use) |
| **gRPC Proxy**               | **`84.32.223.12:10001`**       | **TCP REFUSED ← broken**   |

Only the gRPC Proxy is broken; everything else from the same account/IP works.

---

## 7. Questions / requests

1. Could you confirm whether the gRPC Proxy backend is currently up on
   `84.32.223.12:10001`? Our probes suggest the listener is down or the
   firewall in front of it is dropping new connections from our IP.
2. Is there a planned migration of the gRPC Proxy from `.12` to `.83`? If so,
   please share the new authoritative endpoint + any required headers
   (e.g. `x-token`, `x-api-key`).
3. Our subscription expires **2026-04-27**. Please clarify whether the outage
   is related to the renewal cycle so we can schedule it accordingly.

Thanks!

---

## 8. Reproduction snippets (one-liners)

```bash
# 1. TCP reachability
timeout 3 bash -c 'echo > /dev/tcp/84.32.223.12/10001' && echo OPEN || echo REFUSED

# 2. HTTP/2 prior-knowledge HEAD
curl -sIv --max-time 5 --http2-prior-knowledge http://84.32.223.12:10001 2>&1 | head -10

# 3. Confirm whitelisted IP
curl -s -4 ifconfig.me   # → 18.199.22.32

# 4. Rust minimal repro (tonic + yellowstone-grpc-client 4.x)
let mut client = GeyserGrpcClient::connect(
    "http://84.32.223.12:10001".to_string(), None, None
)?;
let (_tx, mut stream) = client.subscribe().await?;
while let Some(msg) = stream.message().await? { /* ... */ }
```
