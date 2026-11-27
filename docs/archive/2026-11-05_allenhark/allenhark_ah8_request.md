# AllenHark AH8 — Demande d'accès RPC (template Discord)

> **Objectif** : obtenir l'endpoint JSON-RPC HTTP privé AllenHark (`http://[IP]:[PORT]`) whitelisté pour notre IP Frankfurt `18.199.22.32`.
> **Discord** : https://discord.gg/JpzS72MAKG (canal RPC access / support)
> **Doc référence** : https://allenhark.com/docs/solana/rpc

---

## Pré-requis côté client (à vérifier avant envoi)

- [ ] Compte AllenHark actif avec API key existante `<REDACTED_ALLENHARK_API_KEY>`
- [ ] Paiement de l'abonnement RPC (~$49) effectué
- [ ] IP publique Frankfurt confirmée : `18.199.22.32` (AWS eu-central-1, instance `i-0ecf43c3ededd255e`)
- [ ] Security Group AWS `sg-0685bf2fd34a92b44` autorise sortie TCP vers `0.0.0.0/0` (déjà OK pour HTTPS/HTTP)

---

## Message à envoyer sur le Discord AllenHark

```
Hi AllenHark team,

I'd like to request access to the Solana mainnet JSON-RPC HTTP endpoint
per the documentation at https://allenhark.com/docs/solana/rpc.

Context:
- We are already active customers using your Relay (QUIC + HTTPS fallback)
  and gRPC Geyser stream from our Frankfurt co-located instance.
- API key: <REDACTED_ALLENHARK_API_KEY>
- Whitelisted IP (already registered with you): 18.199.22.32
  (AWS eu-central-1b, r7i.xlarge, PREEMPT_RT kernel 6.8.1-1047)
- Use case: pre-flight simulateTransaction calls on flash-loan
  arbitrage bundles before submission to the Relay. We need ~100 RPC
  calls/s at peak (within your default 100 rps/key rate limit).

Services currently active with AllenHark from this IP:
- [x] Relay QUIC 84.32.223.83:4433
- [x] Relay HTTPS fallback relay.allenhark.com:443
- [x] gRPC Geyser 185.191.118.175:10001
- [x] ShredStream UDP inbound on our 18.199.22.32:8001

Could you please:
1. Confirm the $49 RPC subscription has been activated on our account
2. Whitelist 18.199.22.32 for the RPC service
3. Provide the dedicated endpoint in the form http://[IP]:[PORT]
4. Confirm the supported methods include:
   - simulateTransaction (required for us)
   - getLatestBlockhash
   - getAccountInfo / getMultipleAccounts
   - getSlot / getMinimumBalanceForRentExemption

We'd also appreciate a brief SLA statement (expected p99 latency,
uptime target) for production planning purposes.

Thanks,
[Votre nom / pseudo Discord]
```

---

## À faire dès réception de l'endpoint

1. **Update config** `config_frankfurt.toml` ligne 111 :
   ```toml
   rpc_endpoint = "http://[IP_RECUE]:[PORT_RECU]"
   ```

2. **Test connectivité** depuis Frankfurt :
   ```bash
   curl --max-time 5 -X POST -H 'Content-Type: application/json' \
        -d '{"jsonrpc":"2.0","id":1,"method":"getSlot"}' \
        http://[IP_RECUE]:[PORT_RECU]
   ```
   Résultat attendu : `{"jsonrpc":"2.0","result":<slot_actuel_mainnet>,"id":1}` — slot doit être **≥ 280_000_000** (mainnet actuel 2026-04-21).

3. **Lancer P4.2 mainnet-sim** :
   ```bash
   ssh -i Frankfurt_Ubuntu_RT/keys/frankfurt-rt-key.pem ubuntu@18.199.22.32 \
     "RPC_URL='http://[IP]:[PORT]' /opt/solana-arb/target/release/examples/p42_flash_test"
   ```

4. **Critère succès P4.2** :
   - 10/10 simulations retournent `err: None`
   - logs contiennent `FlashBorrowReserveLiquidity` + `FlashRepayReserveLiquidity` + `success`
   - units consumed < 400_000 CU par simulation
   - Mettre à jour `STATUS.md` avec l'entrée `P4.2 VALIDATED`

5. **Activer `simulate_before_send` pour P3.1** dans `config_frankfurt.toml` :
   ```toml
   [execution]
   simulate_before_send = true  # déjà présent ligne 60
   ```

---

## Checklist whitelist whitelist (à confirmer par AllenHark avant test)

- [ ] IP `18.199.22.32` whitelistée sur le RPC endpoint dédié
- [ ] Rate limit : 100 req/s minimum (conforme à leur §5)
- [ ] Méthodes supportées (minimum) : `simulateTransaction`, `getLatestBlockhash`, `getAccountInfo`, `getMultipleAccounts`, `getSlot`, `getMinimumBalanceForRentExemption`
- [ ] Commitment levels : `processed`, `confirmed`, `finalized` tous disponibles
- [ ] Pas de filtering sur les accounts queried

---

## Références

- **Doc officielle AllenHark RPC** : https://allenhark.com/docs/solana/rpc
- **Discord AllenHark** : https://discord.gg/JpzS72MAKG
- **Config cible** : `config_frankfurt.toml` ligne 108-111
- **Référence ROADMAP** : section 9 ligne 588 (dépendance externe P3.1)
- **Bloquant P4.2** : `docs/p42_flash_loan_validation.md` section 2.4
