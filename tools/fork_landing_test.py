#!/usr/bin/env python3
import json, urllib.request, base64, time, os
from solders.keypair import Keypair
from solders.pubkey import Pubkey
from solders.transaction import Transaction
from solders.message import Message
from solders.hash import Hash
from solders.system_program import transfer, TransferParams

FORK_RPC = 'http://127.0.0.1:8899'
EDGE = 'https://edge.erpc.global?api-key=' + os.environ['ERPC_EDGE_KEY']
SHIM = 'http://127.0.0.1:8080/api/v1/transactions?bundleOnly=true'

def rpc(url, method, params):
    body = json.dumps({'jsonrpc':'2.0','id':1,'method':method,'params':params}).encode()
    req = urllib.request.Request(url, data=body, headers={'Content-Type':'application/json'})
    return json.loads(urllib.request.urlopen(req, timeout=15).read())

kp = Keypair.from_bytes(json.load(open('/etc/solana-arb/keypair.json')))
bh = rpc(EDGE, 'getLatestBlockhash', [{'commitment':'confirmed'}])['result']['value']['blockhash']
print('real mainnet blockhash:', bh)
ix = transfer(TransferParams(from_pubkey=kp.pubkey(), to_pubkey=kp.pubkey(), lamports=1))
bh_h = Hash.from_string(bh)
msg = Message.new_with_blockhash([ix], kp.pubkey(), bh_h)
tx = Transaction([kp], msg, bh_h)
b64 = base64.b64encode(bytes(tx)).decode()
resp = rpc(SHIM, 'sendTransaction', [b64, {'encoding':'base64'}])
print('resp:', json.dumps(resp)[:400])
sig = resp.get('result')
if sig:
    time.sleep(2)
    st = rpc(FORK_RPC, 'getSignatureStatuses', [[sig]])
    print('status:', json.dumps(st['result']['value']))
