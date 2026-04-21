"""
Construit le dossier flashloan_solana_kamino — version finale.
Re-extrait les sources manquantes et construit tous les fichiers.
"""
import sys, json, re, os, shutil
sys.path.insert(0, r'c:\Workspace\solana-arb')
from jina_reader_client import extract_full

OUT = r"c:\Workspace\solana-arb\flashloan_solana_kamino"
os.makedirs(OUT, exist_ok=True)

def fetch(label, url, timeout=45):
    print(f"  [GET] {label}")
    try:
        r = extract_full(url, response_format="markdown", timeout=timeout)
        c = ""
        if isinstance(r, dict):
            c = r.get("data", {}).get("content", "") if "data" in r else r.get("content", "")
        if not c or "not available in your region" in c.lower() or len(c.strip()) < 80:
            print(f"        ⚠ vide ({len(c)} chars)")
            return ""
        print(f"        ✓ {len(c):,} chars")
        return c
    except Exception as e:
        print(f"        ✗ {str(e)[:70]}")
        return ""

# ── Extraire les sources clés ──────────────────────────────────────────────
sources = {
    "sdk_readme":    fetch("README klend-sdk",
                           "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/README.md"),
    "github_page":   fetch("GitHub klend-sdk",
                           "https://github.com/Kamino-Finance/klend-sdk"),
    "npmjs":         fetch("npmjs klend-sdk",
                           "https://www.npmjs.com/package/@kamino-finance/klend-sdk"),
    "jsdelivr":      fetch("jsdelivr file list",
                           "https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk"),
    "docs_home":     fetch("Kamino Docs Home",
                           "https://docs.kamino.finance/"),
    "docs_borrow":   fetch("Kamino Docs Borrow-Lend",
                           "https://docs.kamino.finance/products/borrow-lend"),
    "docs_multiply": fetch("Kamino Docs Multiply/Flash",
                           "https://docs.kamino.finance/products/multiply/how-it-works"),
    "docs_sdk":      fetch("Kamino Docs SDK",
                           "https://docs.kamino.finance/build-on-kamino/sdk-and-smart-contracts"),
    "docs_lp":       fetch("Kamino Litepaper",
                           "https://docs.kamino.finance/kamino-lend-litepaper"),
    "market_ts":     fetch("SDK market.ts",
                           "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/src/classes/market.ts",
                           timeout=60),
    "reserve_ts":    fetch("SDK reserve.ts",
                           "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/src/classes/reserve.ts",
                           timeout=60),
    "obligation_ts": fetch("SDK obligation.ts",
                           "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/src/classes/obligation.ts",
                           timeout=60),
    "pkg_json":      fetch("package.json",
                           "https://raw.githubusercontent.com/Kamino-Finance/klend-sdk/master/package.json"),
}

print(f"\nSources extraites: {sum(1 for v in sources.values() if v)}/{len(sources)}")

# ── Helper strip wrapper markdown ─────────────────────────────────────────
def strip_md_code(s):
    s = re.sub(r'^```[a-z]*\n', '', s, flags=re.MULTILINE)
    s = re.sub(r'\n```\s*$', '', s.strip())
    return s

def write(name, content):
    path = os.path.join(OUT, name)
    with open(path, 'w', encoding='utf-8') as f:
        f.write(content)
    kb = os.path.getsize(path) / 1024
    print(f"  → {name:48s} {kb:>7.1f} KB")

# ══════════════════════════════════════════════════════════════════════════
# 1. README.md
# ══════════════════════════════════════════════════════════════════════════
readme = """# flashloan_solana_kamino

> Documentation complète **Flash Loans Kamino KLend** sur Solana.
> Extraite via API Jina Reader — 21 Avril 2026.

---

## Contenu du dossier

| Fichier | Description |
|---------|-------------|
| `README.md` | Vue d'ensemble, adresses, usage rapide |
| `kamino_flashloan_documentation.md` | Documentation consolidée (~300 KB) |
| `kamino_flashloan_reference.js` | Snippets JS/TS Flash Loan prêts à l'emploi |
| `kamino_sdk_market.ts` | Source TypeScript complète — classe `KaminoMarket` |
| `kamino_sdk_reserve.ts` | Source TypeScript complète — classe `KaminoReserve` |
| `kamino_sdk_obligation.ts` | Source TypeScript complète — classe `KaminoObligation` |
| `kamino_sdk_readme.md` | README officiel du SDK `@kamino-finance/klend-sdk` |
| `kamino_package.json` | Dépendances npm du SDK |
| `kamino_docs_raw.json` | Données brutes d'extraction JSON |

---

## Adresses Mainnet (Solana)

| Composant | Adresse |
|-----------|---------|
| **KLend Program** | `KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD` |
| **Main Market** | `7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF` |
| **Devnet (Staging)** | `SLendK7ySfcEzyaFqy93gDnD3RtrpXJcnRwb6zFHJSh` |

---

## Flash Loan — Résumé technique

### Frais
- **9 bps** (0.09%) du montant emprunté

### Discriminateurs Anchor (8 bytes)

| Instruction | Hex |
|-------------|-----|
| `flash_borrow_reserve_liquidity` | `87 e7 34 a7 07 34 d4 c1` |
| `flash_repay_reserve_liquidity` | `b9 75 00 cb 60 f5 b4 ba` |

### Paramètre clé : `borrowIxIndex`
Index 0-based de l'instruction `flash_borrow` dans la transaction.

```
ix[0]: ComputeBudgetProgram.setComputeUnitLimit
ix[1]: ComputeBudgetProgram.setComputeUnitPrice
ix[2]: flash_borrow_reserve_liquidity   ← borrowIxIndex = 2
ix[3..N]: swaps DEX...
ix[N+1]: flash_repay_reserve_liquidity(borrowIxIndex=2)
ix[N+2]: SystemTransfer (Jito tip)
```

### Comptes requis (flash_borrow et flash_repay)

| Compte | Description |
|--------|-------------|
| `lendingMarket` | Adresse du market KLend |
| `lendingMarketAuthority` | PDA dérivé du market (`seeds=[market_address]`) |
| `reserve` | Adresse de la réserve du token à emprunter |
| `reserveLiquidityMint` | Mint du token |
| `reserveSourceLiquidityAta` | Vault de liquidité de la réserve |
| `userDestinationLiquidityAta` | ATA de l'utilisateur (recevra les fonds) |
| `userTransferAuthority` | Wallet signer |
| `sysvarInfo` | `SYSVAR_INSTRUCTIONS_PUBKEY` (**obligatoire** pour validation flash) |

---

## Installation

```bash
npm install @kamino-finance/klend-sdk @solana/web3.js decimal.js bn.js
```

---

## Quick Start — Flash Loan TypeScript

```typescript
import {
  KaminoMarket,
  getFlashLoanInstructions,
  DEFAULT_RECENT_SLOT_DURATION_MS,
} from '@kamino-finance/klend-sdk';
import {
  Connection, PublicKey, Keypair,
  ComputeBudgetProgram, VersionedTransaction, TransactionMessage,
} from '@solana/web3.js';
import BN from 'bn.js';

const KLEND_PROGRAM = new PublicKey('KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD');
const MARKET_ADDR   = new PublicKey('7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF');

async function flashLoan(
  connection: Connection,
  wallet: Keypair,
  mint: PublicKey,
  amount: BN,
  userAta: PublicKey,
  swapIxs: any[] = [],
) {
  const market = await KaminoMarket.load(connection, MARKET_ADDR, DEFAULT_RECENT_SLOT_DURATION_MS);
  await market.loadReserves();

  const reserve = market.getReserveByMint(mint);
  if (!reserve) throw new Error('Reserve not found');

  const authority = await market.getLendingMarketAuthority();

  // borrowIxIndex=2 : après 2 ComputeBudget instructions
  const { flashBorrowIx, flashRepayIx } = getFlashLoanInstructions({
    borrowIxIndex: 2,
    userTransferAuthority: wallet.publicKey,
    lendingMarketAuthority: authority,
    lendingMarketAddress: market.getAddress(),
    reserve: reserve.address,
    reserveLiquidityMint: mint,
    reserveSourceLiquidityAta: reserve.state.liquidity.supplyVault,
    userDestinationLiquidityAta: userAta,
    referrerTokenState: PublicKey.default,
    amount,
    programId: KLEND_PROGRAM,
  });

  const { blockhash } = await connection.getLatestBlockhash();
  const tx = new VersionedTransaction(
    new TransactionMessage({
      payerKey: wallet.publicKey,
      recentBlockhash: blockhash,
      instructions: [
        ComputeBudgetProgram.setComputeUnitLimit({ units: 800_000 }),
        ComputeBudgetProgram.setComputeUnitPrice({ microLamports: 0 }),
        flashBorrowIx,    // ix[2]
        ...swapIxs,
        flashRepayIx,
      ],
    }).compileToV0Message()
  );
  tx.sign([wallet]);
  return await connection.sendTransaction(tx);
}
```

---

## Pattern Arbitrage complet (Jito Bundle)

```typescript
// Transaction complète : flash borrow → swaps → flash repay → tip Jito
const instructions = [
  ComputeBudgetProgram.setComputeUnitLimit({ units: 800_000 }),
  ComputeBudgetProgram.setComputeUnitPrice({ microLamports: 0 }), // tip via bundle Jito
  flashBorrowIx,           // ix[2] — emprunter N tokens
  ...dexSwapInstructions,  // Raydium / Orca / Meteora / PumpSwap
  flashRepayIx,            // rembourser N tokens + 9bps fee
  SystemProgram.transfer({  // Jito tip ~40µSOL (PAS dans ALT)
    fromPubkey: wallet.publicKey,
    toPubkey: randomJitoTipAccount,
    lamports: 40_000,
  }),
];
```

---

## Méthodes SDK

### `KaminoMarket`

| Méthode | Description |
|---------|-------------|
| `KaminoMarket.load(connection, market, slotDuration)` | Charge un market |
| `market.loadReserves()` | Charge toutes les réserves |
| `market.getReserveByMint(mint)` | Trouve une réserve par mint |
| `market.getLendingMarketAuthority()` | PDA autorité du market |
| `market.getAddress()` | Adresse du market |

### `KaminoAction`

| Méthode | Description |
|---------|-------------|
| `KaminoAction.buildBorrowTxns(market, amount, mint, obligation, payer, env)` | TX borrow |
| `KaminoAction.buildRepayTxns(market, amount, mint, obligation, payer, env)` | TX repay |
| `KaminoAction.buildDepositTxns(market, amount, mint, obligation, payer, env)` | TX deposit |

---

## Intégration dans ce projet (solana-arb)

Dans `crates/arb-executor/src/lib.rs`, le pattern flash loan est implémenté via :
- `build_tx_plan()` → `flash_borrow` + DEX swaps + `flash_repay`
- `KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD` (mainnet)
- `borrowIxIndex` = index de l'instruction dans la TX compilée
- Fee 9bps calculé et vérifié par le programme on-chain

---

## Sources

| Source | URL |
|--------|-----|
| SDK GitHub | https://github.com/Kamino-Finance/klend-sdk |
| NPM | https://www.npmjs.com/package/@kamino-finance/klend-sdk |
| Documentation | https://docs.kamino.finance/ |
| Programme on-chain | https://github.com/Kamino-Finance/klend |

---

*Extraction via API Jina Reader — https://r.jina.ai — 21 Avril 2026*
"""
write("README.md", readme)

# ══════════════════════════════════════════════════════════════════════════
# 2. Fichiers TS source
# ══════════════════════════════════════════════════════════════════════════
ts_files = {
    "kamino_sdk_market.ts":     sources["market_ts"],
    "kamino_sdk_reserve.ts":    sources["reserve_ts"],
    "kamino_sdk_obligation.ts": sources["obligation_ts"],
    "kamino_sdk_readme.md":     sources["sdk_readme"],
    "kamino_package.json":      sources["pkg_json"],
}
for fname, content in ts_files.items():
    if content:
        if fname.endswith(".ts"):
            content = strip_md_code(content)
        write(fname, content)

# ══════════════════════════════════════════════════════════════════════════
# 3. kamino_flashloan_documentation.md
# ══════════════════════════════════════════════════════════════════════════
def clean_github_nav(text):
    """Retire le boilerplate de navigation GitHub."""
    # Chercher le début du vrai contenu README
    for marker in ["# 🛠", "## About", "Kamino Lend", "## README", "# Kamino"]:
        idx = text.find(marker)
        if idx > 500:
            return text[idx:]
    return text

doc_parts = [
    "# Kamino Finance — Flash Loan & Deployment Documentation\n",
    "> **Sources**: https://github.com/Kamino-Finance/klend-sdk + https://docs.kamino.finance/\n",
    "> **Extraction**: API Jina Reader (https://r.jina.ai)\n",
    "> **Date**: 21 Avril 2026\n",
    "> **Focus**: Flash Loans, KLend SDK TypeScript, Deployment, Instructions\n",
    "\n---\n",
]

sections = [
    ("## SDK README (officiel)", sources["sdk_readme"]),
    ("## GitHub klend-sdk", clean_github_nav(sources["github_page"]) if sources["github_page"] else ""),
    ("## NPM @kamino-finance/klend-sdk", sources["npmjs"]),
    ("## Kamino Docs — Accueil", sources["docs_home"]),
    ("## Kamino Docs — Borrow/Lend", sources["docs_borrow"]),
    ("## Kamino Docs — Multiply & Flash Loans", sources["docs_multiply"]),
    ("## Kamino Docs — SDK & Smart Contracts", sources["docs_sdk"]),
    ("## Kamino Docs — Litepaper", sources["docs_lp"]),
    ("## jsdelivr — Liste des fichiers du package", sources["jsdelivr"]),
    ("## Source: market.ts (KaminoMarket — premières 400 lignes)", "\n".join(sources["market_ts"].splitlines()[:400]) if sources["market_ts"] else ""),
    ("## Source: reserve.ts (premières 300 lignes)", "\n".join(sources["reserve_ts"].splitlines()[:300]) if sources["reserve_ts"] else ""),
    ("## Source: obligation.ts (premières 300 lignes)", "\n".join(sources["obligation_ts"].splitlines()[:300]) if sources["obligation_ts"] else ""),
]

for title, content in sections:
    if not content or len(content.strip()) < 50:
        continue
    doc_parts.append(f"\n---\n\n{title}\n\n{content}\n")

doc_parts.append("\n---\n*Documentation Kamino Flash Loan — API Jina Reader*\n")
write("kamino_flashloan_documentation.md", "\n".join(doc_parts))

# ══════════════════════════════════════════════════════════════════════════
# 4. kamino_flashloan_reference.js
# ══════════════════════════════════════════════════════════════════════════
js_parts = [
    "// ================================================================",
    "// Kamino Finance — Flash Loan JavaScript/TypeScript Reference",
    "// Source: https://github.com/Kamino-Finance/klend-sdk",
    "// Extraction: API Jina Reader — 21 Avril 2026",
    "// ================================================================",
    "//",
    "// PROGRAM IDs MAINNET:",
    "//   KLend:  KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD",
    "//   Market: 7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF",
    "//   Devnet: SLendK7ySfcEzyaFqy93gDnD3RtrpXJcnRwb6zFHJSh",
    "//",
    "// FLASH LOAN:",
    "//   Fee: 9 bps (0.09%)",
    "//   flash_borrow discriminator: [0x87,0xe7,0x34,0xa7,0x07,0x34,0xd4,0xc1]",
    "//   flash_repay discriminator:  [0xb9,0x75,0x00,0xcb,0x60,0xf5,0xb4,0xba]",
    "// ================================================================",
    "",
    "// ── SECTION 1: Flash Loan complet ──────────────────────────────",
    "",
    "import {",
    "  KaminoMarket,",
    "  getFlashLoanInstructions,",
    "  DEFAULT_RECENT_SLOT_DURATION_MS,",
    "} from '@kamino-finance/klend-sdk';",
    "import {",
    "  Connection, PublicKey, Keypair,",
    "  ComputeBudgetProgram, VersionedTransaction,",
    "  TransactionMessage, SystemProgram,",
    "} from '@solana/web3.js';",
    "import BN from 'bn.js';",
    "",
    "const KLEND_PROGRAM = new PublicKey('KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD');",
    "const MARKET_ADDR   = new PublicKey('7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF');",
    "",
    "async function executeFlashLoan(connection, wallet, mint, amount, userAta, swapIxs = []) {",
    "  const market = await KaminoMarket.load(connection, MARKET_ADDR, DEFAULT_RECENT_SLOT_DURATION_MS);",
    "  await market.loadReserves();",
    "  const reserve = market.getReserveByMint(mint);",
    "  if (!reserve) throw new Error(`Reserve not found: ${mint.toBase58()}`);",
    "  const authority = await market.getLendingMarketAuthority();",
    "",
    "  const { flashBorrowIx, flashRepayIx } = getFlashLoanInstructions({",
    "    borrowIxIndex: 2,  // ix[0]=ComputeLimit, ix[1]=ComputePrice, ix[2]=flashBorrow",
    "    userTransferAuthority: wallet.publicKey,",
    "    lendingMarketAuthority: authority,",
    "    lendingMarketAddress: market.getAddress(),",
    "    reserve: reserve.address,",
    "    reserveLiquidityMint: mint,",
    "    reserveSourceLiquidityAta: reserve.state.liquidity.supplyVault,",
    "    userDestinationLiquidityAta: userAta,",
    "    referrerTokenState: PublicKey.default,",
    "    amount,",
    "    programId: KLEND_PROGRAM,",
    "  });",
    "",
    "  const { blockhash } = await connection.getLatestBlockhash();",
    "  const tx = new VersionedTransaction(",
    "    new TransactionMessage({",
    "      payerKey: wallet.publicKey,",
    "      recentBlockhash: blockhash,",
    "      instructions: [",
    "        ComputeBudgetProgram.setComputeUnitLimit({ units: 800_000 }),",
    "        ComputeBudgetProgram.setComputeUnitPrice({ microLamports: 0 }),",
    "        flashBorrowIx,",
    "        ...swapIxs,",
    "        flashRepayIx,",
    "      ],",
    "    }).compileToV0Message()",
    "  );",
    "  tx.sign([wallet]);",
    "  return connection.sendTransaction(tx);",
    "}",
    "",
    "// ── SECTION 2: Pattern Arbitrage Jito Bundle ────────────────────",
    "",
    "async function buildArbBundle(connection, wallet, flashBorrowIx, flashRepayIx, swapIxs, jitoTipAccount, tipLamports = 40_000) {",
    "  const { blockhash } = await connection.getLatestBlockhash('confirmed');",
    "  const tx = new VersionedTransaction(",
    "    new TransactionMessage({",
    "      payerKey: wallet.publicKey,",
    "      recentBlockhash: blockhash,",
    "      instructions: [",
    "        ComputeBudgetProgram.setComputeUnitLimit({ units: 800_000 }),",
    "        ComputeBudgetProgram.setComputeUnitPrice({ microLamports: 0 }),",
    "        flashBorrowIx,       // ix[2] — borrowIxIndex=2",
    "        ...swapIxs,          // DEX swaps",
    "        flashRepayIx,        // repay + 9bps",
    "        SystemProgram.transfer({ fromPubkey: wallet.publicKey, toPubkey: jitoTipAccount, lamports: tipLamports }),",
    "      ],",
    "    }).compileToV0Message(/* addressLookupTableAccounts */)",
    "  );",
    "  tx.sign([wallet]);",
    "  return tx;",
    "}",
    "",
    "// ── SECTION 3: Snippets extraits de la documentation ────────────",
    "",
]

# Extraire tous les snippets JS/TS des pages de doc
snippet_count = 0
for name, content in sources.items():
    if not content or len(content) < 100:
        continue
    if name in ("market_ts", "reserve_ts", "obligation_ts"):
        continue  # fichiers séparés
    snippets = re.findall(
        r'```(?:javascript|typescript|js|ts|jsx|tsx)?\n(.*?)```',
        content, re.DOTALL
    )
    if snippets:
        js_parts.append(f"\n// === FROM: {name} ===")
        for i, s in enumerate(snippets):
            s = s.strip()
            if len(s) > 40:
                js_parts.append(f"// snippet {snippet_count+1}")
                js_parts.append(s)
                js_parts.append("")
                snippet_count += 1

js_parts.append(f"\n// {snippet_count} snippets extraits")
js_parts.append("")
js_parts.append("// ── SECTION 4: Source market.ts (300 premières lignes) ─────────")
js_parts.append("// Source complète dans: kamino_sdk_market.ts")
js_parts.append("")

if sources["market_ts"]:
    js_parts.extend(sources["market_ts"].splitlines()[:300])

write("kamino_flashloan_reference.js", "\n".join(js_parts))

# ══════════════════════════════════════════════════════════════════════════
# 5. JSON brut
# ══════════════════════════════════════════════════════════════════════════
raw_data = [{"label": k, "url": "", "content": v, "chars": len(v)} for k, v in sources.items() if v]
write("kamino_docs_raw.json", json.dumps(raw_data, indent=2, ensure_ascii=False))

# ══════════════════════════════════════════════════════════════════════════
# Résumé
# ══════════════════════════════════════════════════════════════════════════
print(f"\n{'='*60}")
print(f"DOSSIER: {OUT}")
print(f"{'='*60}")
total = 0
for f in sorted(os.listdir(OUT)):
    kb = os.path.getsize(os.path.join(OUT, f)) / 1024
    total += kb
    print(f"  {f:<48} {kb:>7.1f} KB")
print(f"  {'─'*57}")
print(f"  {'TOTAL':<48} {total:>7.1f} KB")
print(f"\n✅ Dossier flashloan_solana_kamino prêt ({len(os.listdir(OUT))} fichiers)")
