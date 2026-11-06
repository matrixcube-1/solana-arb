import requests, time, base64, json, random, os
URL = os.environ.get("RPC_URL", "https://api.mainnet-beta.solana.com")
S = requests.Session()
def call(method, params, tries=12):
    delay = 1.0
    for i in range(tries):
        try:
            r = S.post(URL, json={"jsonrpc":"2.0","id":1,"method":method,"params":params}, timeout=30)
            if r.status_code == 429 or r.status_code >= 500:
                time.sleep(delay + random.random()); delay = min(delay*1.7, 20); continue
            j = r.json()
            if "error" in j:
                if j["error"].get("code") in (-32005, 429, -32429):
                    time.sleep(delay); delay=min(delay*1.7,20); continue
                raise RuntimeError(j["error"])
            return j["result"]
        except requests.RequestException:
            time.sleep(delay); delay = min(delay*1.7, 20)
    raise RuntimeError(f"rpc {method} failed")
def multi(keys, commitment="confirmed"):
    out = {}; slot=None
    for i in range(0, len(keys), 100):
        res = call("getMultipleAccounts", [keys[i:i+100], {"encoding":"base64","commitment":commitment}])
        slot = res["context"]["slot"] if slot is None else min(slot, res["context"]["slot"])
        for k, v in zip(keys[i:i+100], res["value"]):
            out[k] = None if v is None else {"owner": v["owner"], "data": base64.b64decode(v["data"][0]), "lamports": v["lamports"]}
    return slot, out
def get_tx(sig):
    return call("getTransaction",[sig,{"encoding":"json","maxSupportedTransactionVersion":1,"commitment":"confirmed"}])
def tx_keys(tx):
    keys=list(tx["transaction"]["message"]["accountKeys"])
    la=tx["meta"].get("loadedAddresses") or {}
    return keys+la.get("writable",[])+la.get("readonly",[])
