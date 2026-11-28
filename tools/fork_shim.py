#!/usr/bin/env python3
"""Local JSON-RPC PoC shim forwarding to a Surfpool mainnet fork."""

import http.server
import json
import os
import sys
import urllib.request

FORK_URL = os.environ.get("FORK_URL", "http://127.0.0.1:8899/")
SHIM_PORT = int(os.environ.get("SHIM_PORT", "8080"))
REPLACE_BH = os.environ.get("FORK_SHIM_REPLACE_BH", "1") != "0"


class ShimHandler(http.server.BaseHTTPRequestHandler):
    def do_POST(self) -> None:
        length = int(self.headers.get("Content-Length", 0))
        body = self.rfile.read(length)
        try:
            payload = json.loads(body)
            method = payload.get("method")
            params = payload.get("params")
            if method == "sendTransaction" and isinstance(params, list):
                if len(params) == 1:
                    params.append({"encoding": "base64", "skipPreflight": True})
                elif isinstance(params[1], dict):
                    params[1]["skipPreflight"] = True
                body = json.dumps(payload).encode()
            elif method == "simulateTransaction" and REPLACE_BH and isinstance(params, list):
                if len(params) >= 2 and isinstance(params[1], dict):
                    params[1]["replaceRecentBlockhash"] = True
                    params[1]["sigVerify"] = False
                body = json.dumps(payload).encode()

            req = urllib.request.Request(
                FORK_URL, data=body, headers={"Content-Type": "application/json"}
            )
            with urllib.request.urlopen(req, timeout=30) as resp_obj:
                resp = resp_obj.read()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(resp)
            preview = resp[:140].decode(errors="replace")
            sys.stderr.write(f"[shim] {method} -> {preview}\n")
            sys.stderr.flush()
        except Exception as exc:
            self.send_response(502)
            self.end_headers()
            self.wfile.write(str(exc).encode())
            sys.stderr.write(f"[shim] ERR {exc}\n")
            sys.stderr.flush()

    def log_message(self, *_args: object) -> None:
        pass


if __name__ == "__main__":
    http.server.HTTPServer(("127.0.0.1", SHIM_PORT), ShimHandler).serve_forever()
