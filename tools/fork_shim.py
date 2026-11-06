#!/usr/bin/env python3
# PoC shim: POST /api/v1/transactions* (Jito-style) -> fork sendTransaction,
# injecting skipPreflight (fork rejects its own synthetic blockhash in preflight).
import http.server, urllib.request, json, sys
FORK = 'http://127.0.0.1:8899/'
class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get('Content-Length', 0)))
        try:
            j = json.loads(body)
            if j.get('method') == 'sendTransaction' and isinstance(j.get('params'), list) and len(j['params']) > 1:
                j['params'][1]['skipPreflight'] = True
                body = json.dumps(j).encode()
            req = urllib.request.Request(FORK, data=body, headers={'Content-Type': 'application/json'})
            with urllib.request.urlopen(req, timeout=30) as r:
                resp = r.read()
            self.send_response(200); self.send_header('Content-Type', 'application/json'); self.end_headers()
            self.wfile.write(resp)
            sys.stderr.write('[shim] %s -> %s\n' % (j.get('method'), resp[:140].decode(errors='replace'))); sys.stderr.flush()
        except Exception as e:
            self.send_response(502); self.end_headers(); self.wfile.write(str(e).encode())
            sys.stderr.write('[shim] ERR %s\n' % e); sys.stderr.flush()
    def log_message(self, *a): pass
http.server.HTTPServer(('127.0.0.1', 8080), H).serve_forever()
