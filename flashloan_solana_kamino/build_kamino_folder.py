"""
Construit le dossier flashloan_solana_kamino avec tous les fichiers finaux propres.
"""
import json, re, os

RAW_JSON = r"c:\Workspace\solana-arb\kamino_docs_raw.json"
OUT_DIR  = r"c:\Workspace\solana-arb\flashloan_solana_kamino"
os.makedirs(OUT_DIR, exist_ok=True)

# ─────────────────────────────────────────────────────────────────────────────
# Charger les données brutes
# ─────────────────────────────────────────────────────────────────────────────
with open(RAW_JSON, 'r', encoding='utf-8') as f:
    raw = json.load(f)

def get_content(r: dict) -> str:
    c = ""
    if isinstance(r.get("data"), dict):
        d = r["data"]
        c = d.get("data", {}).get("content", "") if "data" in d else d.get("content", "")
    if not c:
        c = r.get("content", "")
    if "not available in your region" in c.lower():
        return ""
    return c

def get_label(r: dict) -> str:
    return r.get("label", r.get("url", ""))

# ─────────────────────────────────────────────────────────────────────────────
# 1. README.md
# ─────────────────────────────────────────────────────────────────────────────
readme = r"""# flashloan_solana_kamino

> Documentation complète sur les **Flash Loans Kamino (KLend)** sur Solana.
> Extraite via API Jina Reader — 21 Avril 2026.

---

## Contenu du dossier

| Fichier | Description |
|---------|-------------|
| `README.md` | Ce fichier — vue d'ensemble, adresses, usage |
| `kamino_flashloan_documentation.md` | Documentation complète (309 KB) |
| `kamino_sdk_market.ts` | Source TypeScript : classe `KaminoMarket` |
| `kamino_sdk_reserve.ts` | Source TypeScript : classe `KaminoReserve` |
| `kamino_sdk_obligation.ts` | Source TypeScript : classe `KaminoObligation` |
| `kamino_sdk_readme.md` | README officiel du SDK klend-sdk |
| `kamino_flashloan_reference.js` | Snippets JS/TS Flash Loan prêts à l'emploi |
| `kamino_package_info.json` | Métadonnées npm `@kamino-finance/klend-sdk` |
| `kamino_docs_raw.json` | Données brutes d'extraction (37 sources) |

---

## Programme IDs — Solana Mainnet

| Composant | Adresse |
|-----------|---------|
| **KLend Program** | `KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD` |
| **Main Market** | `7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF` |
| **Devnet Staging** | `SLendK7ySfcEzyaFqy93gDnD3RtrpXJcnRwb6zFHJSh` |

---

## Flash Loan — Résumé

### Frais
- **9 bps** (0.09%) du montant emprunté, prélevés au moment du `flash_repay`.

### Discriminateurs d'instructions (8 bytes Anchor)

| Instruction | Hex |
|-------------|-----|
| `flash_borrow_reserve_liquidity` | `87 e7 34 a7 07 34 d4 c1` |
| `flash_repay_reserve_liquidity` | `b9 75 00 cb 60 f5 b4 ba` |

### Paramètre critique : `borrowIxIndex`
Le champ `borrowIxIndex` dans `flash_repay` **doit** correspondre à l'index (0-based) de l'instruction `flash_borrow` dans la transaction. Si la transaction contient :
```
ix[0]: ComputeBudgetSetLimit
ix[1]: ComputeBudgetSetPrice
ix[2]: flash_borrow   ← borrowIxIndex = 2
ix[3..N]: swaps...
ix[N+1]: flash_repay(borrowIxIndex=2)
```

---

## Installation SDK

```bash
npm install @kamino-finance/klend-sdk @solana/web3.js decimal.js
# ou
yarn add @kamino-finance/klend-sdk @solana/web3.js decimal.js
```

---

## Usage rapide — Flash Loan TypeScript

```typescript
import {
  KaminoMarket,
  KaminoAction,
  DEFAULT_RECENT_SLOT_DURATION_MS,
  getFlashLoanInstructions,
} from '@kamino-finance/klend-sdk';
import { Connection, PublicKey } from '@solana/web3.js';

const KLEND_PROGRAM_ID = new PublicKey('KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD');
const MAIN_MARKET     = new PublicKey('7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF');

async function flashLoan(connection: Connection, wallet: Keypair, mintAddress: PublicKey, amount: BN) {
  // 1. Charger le market
  const market = await KaminoMarket.load(connection, MAIN_MARKET, DEFAULT_RECENT_SLOT_DURATION_MS);
  await market.loadReserves();

  // 2. Trouver la réserve pour le token
  const reserve = market.getReserveByMint(mintAddress);
  if (!reserve) throw new Error('Reserve not found');

  // 3. Construire les instructions flash loan
  const lendingMarketAuthority = await market.getLendingMarketAuthority();
  const { flashBorrowIx, flashRepayIx } = getFlashLoanInstructions({
    borrowIxIndex: 2,                    // ← position dans la TX (après 2 ComputeBudget)
    userTransferAuthority: wallet.publicKey,
    lendingMarketAuthority,
    lendingMarketAddress: market.getAddress(),
    reserve: reserve.address,
    reserveLiquidityMint: mintAddress,
    reserveSourceLiquidityAta: reserve.state.liquidity.supplyVault,
    userDestinationLiquidityAta: userTokenAccount,
    referrerTokenState: PublicKey.default,
    amount,
    programId: KLEND_PROGRAM_ID,
  });

  // 4. Construire la transaction
  const tx = new Transaction();
  tx.add(ComputeBudgetProgram.setComputeUnitLimit({ units: 800_000 }));
  tx.add(ComputeBudgetProgram.setComputeUnitPrice({ microLamports: 0 }));
  tx.add(flashBorrowIx);   // ix[2]
  // ... swaps arbitrage ici ...
  tx.add(flashRepayIx);    // ix[N+1], borrowIxIndex=2

  return tx;
}
```

---

## Méthodes clés — `KaminoMarket`

| Méthode | Description |
|---------|-------------|
| `KaminoMarket.load(connection, marketAddress, slotDuration)` | Charge un market |
| `market.loadReserves()` | Charge toutes les réserves |
| `market.getReserveByMint(mint)` | Trouve une réserve par mint |
| `market.getLendingMarketAuthority()` | Retourne l'autorité PDA du market |
| `market.getAddress()` | Adresse du market |

## Méthodes clés — `KaminoAction`

| Méthode | Description |
|---------|-------------|
| `KaminoAction.buildBorrowTxns(...)` | Construit une TX de borrow |
| `KaminoAction.buildRepayTxns(...)` | Construit une TX de repay |
| `KaminoAction.buildDepositTxns(...)` | Construit une TX de dépôt |

---

## Comptes requis pour flash_borrow / flash_repay

| Compte | Description |
|--------|-------------|
| `lendingMarket` | Adresse du market KLend |
| `lendingMarketAuthority` | PDA dérivé du market |
| `reserve` | Adresse de la réserve (token à emprunter) |
| `reserveLiquidityMint` | Mint du token |
| `reserveSourceLiquidityAta` | Vault de liquidité de la réserve |
| `userDestinationLiquidityAta` | ATA de l'utilisateur (recevra les fonds) |
| `userTransferAuthority` | Signer wallet |
| `sysvarInfo` | `SYSVAR_INSTRUCTIONS_PUBKEY` (obligatoire pour flash) |

---

## Intégration Arbitrage (Pattern Jito + Kamino)

```typescript
// Pattern complet : flash loan + swap + repay + tip Jito
const tx = new VersionedTransaction(
  new TransactionMessage({
    payerKey: wallet.publicKey,
    recentBlockhash: blockhash,
    instructions: [
      ComputeBudgetProgram.setComputeUnitLimit({ units: 800_000 }),
      ComputeBudgetProgram.setComputeUnitPrice({ microLamports: 0 }),
      flashBorrowIx,           // ix[2] — emprunter X tokens
      ...swapInstructions,     // swaps DEX (Raydium, Orca, etc.)
      flashRepayIx,            // rembourser X + 9bps
      jitoTipTransfer,         // tip au block engine Jito
    ],
  }).compileToV0Message(addressLookupTableAccounts),
);
```

---

## Sources

- **SDK**: https://github.com/Kamino-Finance/klend-sdk
- **NPM**: https://www.npmjs.com/package/@kamino-finance/klend-sdk
- **Docs**: https://docs.kamino.finance/
- **Program**: https://github.com/Kamino-Finance/klend
- **Explorer**: https://explorer.solana.com/address/KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD

---

*Extraction via API Jina Reader — https://r.jina.ai*
"""

with open(os.path.join(OUT_DIR, "README.md"), 'w', encoding='utf-8') as f:
    f.write(readme)
print("✓ README.md")

# ─────────────────────────────────────────────────────────────────────────────
# 2. Copier / écrire les fichiers TS source extraits
# ─────────────────────────────────────────────────────────────────────────────
ts_map = {
    "SDK: market.ts":      "kamino_sdk_market.ts",
    "SDK: reserve.ts":     "kamino_sdk_reserve.ts",
    "SDK: obligation.ts":  "kamino_sdk_obligation.ts",
    "README klend-sdk":    "kamino_sdk_readme.md",
    "Utils: rpc":          "kamino_sdk_rpc.ts",
    "package.json":        "kamino_package_info.json",
}

for r in raw:
    label = get_label(r)
    content = get_content(r)
    if not content or len(content.strip()) < 100:
        continue
    if label in ts_map:
        fname = ts_map[label]
        # Pour les fichiers TS, strip le wrapper markdown si présent
        if fname.endswith('.ts'):
            content = re.sub(r'^```[a-z]*\n', '', content, flags=re.MULTILINE)
            content = re.sub(r'\n```\s*$', '', content.strip(), flags=re.MULTILINE)
        with open(os.path.join(OUT_DIR, fname), 'w', encoding='utf-8') as f:
            f.write(content)
        print(f"✓ {fname} ({len(content):,} chars)")

# ─────────────────────────────────────────────────────────────────────────────
# 3. kamino_flashloan_documentation.md — version propre (sans nav GitHub)
# ─────────────────────────────────────────────────────────────────────────────
nav_patterns = [
    r'\[Skip to content\].*',
    r'## Navigation Menu.*?(?=\n#)',
    r'Toggle navigation.*',
    r'\[Sign in\].*',
    r'Appearance settings.*',
    r'\*\s+\nPlatform.*?(?=\n---)',
]

doc_sections = []
doc_sections.append("# Kamino Finance — Flash Loan & Deployment Documentation\n")
doc_sections.append("> **Sources**: https://github.com/Kamino-Finance/klend-sdk + https://docs.kamino.finance/\n")
doc_sections.append("> **Extraction**: API Jina Reader — 21 Avril 2026\n")
doc_sections.append("> **Focus**: Flash Loans, KLend SDK TypeScript, Deployment, Instructions\n")
doc_sections.append("\n---\n")

priority_labels = [
    "README klend-sdk",
    "GitHub klend-sdk",
    "npmjs: klend-sdk",
    "Kamino Docs: Home",
    "Kamino Docs: Borrow-Lend",
    "Kamino Docs: SDK",
    "Kamino docs: SDK contracts",
    "Kamino docs: multiply flash",
    "Kamino docs: litepaper",
    "jsdelivr: file list",
    "npm: package info",
    "SDK: market.ts",
    "SDK: reserve.ts",
    "SDK: obligation.ts",
    "Utils: rpc",
]

processed = set()
for target in priority_labels:
    for r in raw:
        label = get_label(r)
        if label != target or label in processed:
            continue
        content = get_content(r)
        if not content or len(content.strip()) < 100:
            continue
        url = r.get("url", "")

        # Nettoyer le boilerplate GitHub
        if "github.com" in url and not "raw.githubusercontent" in url:
            # Garder seulement après la section README
            readme_idx = content.find("## README")
            if readme_idx == -1:
                readme_idx = content.find("# 🛠")
            if readme_idx == -1:
                readme_idx = content.find("Kamino Lend")
            if readme_idx > 0:
                content = content[readme_idx:]

        doc_sections.append(f"\n---\n\n# {label}\n\n**Source**: `{url}`\n\n{content}\n")
        processed.add(label)

doc_content = "\n".join(doc_sections)
doc_content += "\n---\n*Documentation Kamino Flash Loan extraite via API Jina Reader*\n"

with open(os.path.join(OUT_DIR, "kamino_flashloan_documentation.md"), 'w', encoding='utf-8') as f:
    f.write(doc_content)
sz = os.path.getsize(os.path.join(OUT_DIR, "kamino_flashloan_documentation.md")) / 1024
print(f"✓ kamino_flashloan_documentation.md ({sz:.1f} KB)")

# ─────────────────────────────────────────────────────────────────────────────
# 4. kamino_flashloan_reference.js — snippets + sources TS complètes
# ─────────────────────────────────────────────────────────────────────────────
js_lines = [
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
    "//",
    "// SECTIONS:",
    "//   1. QUICK START — Flash Loan complet",
    "//   2. getFlashLoanInstructions — signature",
    "//   3. Arbitrage pattern (Jito + Kamino)",
    "//   4. Snippets extraits de la documentation",
    "//   5. Source: market.ts (KaminoMarket class — tronqué 300 lignes)",
    "// ================================================================",
    "",
    "// ================================================================",
    "// SECTION 1 — QUICK START: Flash Loan complet",
    "// ================================================================",
    "",
    "import {",
    "  KaminoMarket,",
    "  KaminoAction,",
    "  getFlashLoanInstructions,",
    "  DEFAULT_RECENT_SLOT_DURATION_MS,",
    "} from '@kamino-finance/klend-sdk';",
    "import {",
    "  Connection, PublicKey, Transaction, Keypair,",
    "  ComputeBudgetProgram, VersionedTransaction,",
    "  TransactionMessage, SystemProgram, SYSVAR_INSTRUCTIONS_PUBKEY,",
    "} from '@solana/web3.js';",
    "import BN from 'bn.js';",
    "",
    "const KLEND_PROGRAM_ID = new PublicKey('KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD');",
    "const MAIN_MARKET      = new PublicKey('7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF');",
    "const DEVNET_MARKET    = new PublicKey('SLendK7ySfcEzyaFqy93gDnD3RtrpXJcnRwb6zFHJSh');",
    "",
    "/**",
    " * Exécute un flash loan Kamino KLend.",
    " * @param connection  - RPC Solana",
    " * @param wallet      - Keypair signataire",
    " * @param mintAddress - Mint du token à emprunter",
    " * @param amount      - Montant en lamports/unités de base",
    " * @param userTokenAccount - ATA de l'utilisateur pour le token",
    " * @param swapInstructions - Instructions de swap DEX intercalées",
    " */",
    "async function executeFlashLoan(",
    "  connection: Connection,",
    "  wallet: Keypair,",
    "  mintAddress: PublicKey,",
    "  amount: BN,",
    "  userTokenAccount: PublicKey,",
    "  swapInstructions: TransactionInstruction[] = [],",
    "): Promise<string> {",
    "  // 1. Charger le market et les réserves",
    "  const market = await KaminoMarket.load(",
    "    connection, MAIN_MARKET, DEFAULT_RECENT_SLOT_DURATION_MS",
    "  );",
    "  await market.loadReserves();",
    "",
    "  // 2. Trouver la réserve",
    "  const reserve = market.getReserveByMint(mintAddress);",
    "  if (!reserve) throw new Error(`Reserve not found for mint: ${mintAddress.toBase58()}`);",
    "",
    "  // 3. Flash Loan Instructions",
    "  const lendingMarketAuthority = await market.getLendingMarketAuthority();",
    "",
    "  // borrowIxIndex = 2 car ix[0]=ComputeLimit, ix[1]=ComputePrice, ix[2]=flashBorrow",
    "  const { flashBorrowIx, flashRepayIx } = getFlashLoanInstructions({",
    "    borrowIxIndex: 2,",
    "    userTransferAuthority: wallet.publicKey,",
    "    lendingMarketAuthority,",
    "    lendingMarketAddress: market.getAddress(),",
    "    reserve: reserve.address,",
    "    reserveLiquidityMint: mintAddress,",
    "    reserveSourceLiquidityAta: reserve.state.liquidity.supplyVault,",
    "    userDestinationLiquidityAta: userTokenAccount,",
    "    referrerTokenState: PublicKey.default,",
    "    amount,",
    "    programId: KLEND_PROGRAM_ID,",
    "  });",
    "",
    "  // 4. Construire la transaction",
    "  const { blockhash } = await connection.getLatestBlockhash();",
    "  const message = new TransactionMessage({",
    "    payerKey: wallet.publicKey,",
    "    recentBlockhash: blockhash,",
    "    instructions: [",
    "      ComputeBudgetProgram.setComputeUnitLimit({ units: 800_000 }),",
    "      ComputeBudgetProgram.setComputeUnitPrice({ microLamports: 0 }),",
    "      flashBorrowIx,         // ix[2] — borrowIxIndex=2",
    "      ...swapInstructions,   // swaps arbitrage",
    "      flashRepayIx,          // repay + 9bps fee",
    "    ],",
    "  }).compileToV0Message();",
    "",
    "  const tx = new VersionedTransaction(message);",
    "  tx.sign([wallet]);",
    "  const sig = await connection.sendTransaction(tx, { skipPreflight: false });",
    "  return sig;",
    "}",
    "",
    "// ================================================================",
    "// SECTION 2 — getFlashLoanInstructions signature",
    "// ================================================================",
    "",
    "// interface FlashLoanInstructionsParams {",
    "//   borrowIxIndex: number;              // index 0-based de flash_borrow dans la TX",
    "//   userTransferAuthority: PublicKey;   // wallet signer",
    "//   lendingMarketAuthority: PublicKey;  // PDA du market",
    "//   lendingMarketAddress: PublicKey;    // adresse du market",
    "//   reserve: PublicKey;                 // adresse de la réserve",
    "//   reserveLiquidityMint: PublicKey;    // mint du token",
    "//   reserveSourceLiquidityAta: PublicKey; // vault de liquidité",
    "//   userDestinationLiquidityAta: PublicKey; // ATA utilisateur",
    "//   referrerTokenState: PublicKey;      // PublicKey.default si pas de referrer",
    "//   amount: BN;                         // montant à emprunter",
    "//   programId: PublicKey;               // KLend program ID",
    "// }",
    "",
    "// ================================================================",
    "// SECTION 3 — Arbitrage Pattern complet (Jito Bundle)",
    "// ================================================================",
    "",
    "async function buildArbBundle(",
    "  connection: Connection,",
    "  wallet: Keypair,",
    "  flashBorrowIx: TransactionInstruction,",
    "  flashRepayIx: TransactionInstruction,",
    "  swapIxs: TransactionInstruction[],",
    "  jitoTipLamports: number = 40_000,",
    "  jitoTipAccount: PublicKey,",
    ") {",
    "  const { blockhash } = await connection.getLatestBlockhash('confirmed');",
    "  const instructions = [",
    "    ComputeBudgetProgram.setComputeUnitLimit({ units: 800_000 }),",
    "    ComputeBudgetProgram.setComputeUnitPrice({ microLamports: 0 }), // bundle tip only",
    "    flashBorrowIx,    // ix[2]",
    "    ...swapIxs,       // DEX swaps (Raydium, Orca, Meteora, PumpSwap, etc.)",
    "    flashRepayIx,     // repay + fee 9bps",
    "    SystemProgram.transfer({  // Jito tip — PAS dans ALT",
    "      fromPubkey: wallet.publicKey,",
    "      toPubkey: jitoTipAccount,",
    "      lamports: jitoTipLamports,",
    "    }),",
    "  ];",
    "",
    "  const message = new TransactionMessage({",
    "    payerKey: wallet.publicKey,",
    "    recentBlockhash: blockhash,",
    "    instructions,",
    "  }).compileToV0Message(/* addressLookupTableAccounts */);",
    "",
    "  const tx = new VersionedTransaction(message);",
    "  tx.sign([wallet]);",
    "  return tx;",
    "}",
    "",
]

# Ajouter les snippets extraits de la doc
js_lines.append("// ================================================================")
js_lines.append("// SECTION 4 — Snippets extraits de la documentation Kamino")
js_lines.append("// ================================================================")
js_lines.append("")

snippet_sources = [
    "npmjs: klend-sdk",
    "GitHub klend-sdk",
    "Kamino Docs: Home",
    "Kamino Docs: Borrow-Lend",
    "Kamino docs: SDK contracts",
    "Kamino docs: multiply flash",
    "README klend-sdk",
]

snippet_count = 0
for target in snippet_sources:
    for r in raw:
        if get_label(r) != target:
            continue
        content = get_content(r)
        if not content:
            continue
        snippets = re.findall(
            r'```(?:javascript|typescript|js|ts|jsx|tsx|bash|sh|shell)?\n(.*?)```',
            content, re.DOTALL
        )
        if snippets:
            js_lines.append(f"\n// --- FROM: {target} ---")
            for i, s in enumerate(snippets):
                s = s.strip()
                if len(s) > 40:
                    js_lines.append(f"// snippet {snippet_count+1}")
                    js_lines.append(s)
                    js_lines.append("")
                    snippet_count += 1

# Ajouter début de market.ts (300 lignes max)
js_lines.append("// ================================================================")
js_lines.append("// SECTION 5 — Source: market.ts (KaminoMarket — 300 premières lignes)")
js_lines.append("// Full source: kamino_sdk_market.ts")
js_lines.append("// ================================================================")
js_lines.append("")

for r in raw:
    if get_label(r) == "SDK: market.ts":
        content = get_content(r)
        if content:
            lines_ts = content.splitlines()[:300]
            js_lines.extend(lines_ts)
        break

js_content = "\n".join(js_lines)
with open(os.path.join(OUT_DIR, "kamino_flashloan_reference.js"), 'w', encoding='utf-8') as f:
    f.write(js_content)
sz = os.path.getsize(os.path.join(OUT_DIR, "kamino_flashloan_reference.js")) / 1024
print(f"✓ kamino_flashloan_reference.js ({sz:.1f} KB, {snippet_count} snippets extraits)")

# ─────────────────────────────────────────────────────────────────────────────
# 5. Copier kamino_docs_raw.json
# ─────────────────────────────────────────────────────────────────────────────
import shutil
shutil.copy(RAW_JSON, os.path.join(OUT_DIR, "kamino_docs_raw.json"))
sz = os.path.getsize(os.path.join(OUT_DIR, "kamino_docs_raw.json")) / 1024
print(f"✓ kamino_docs_raw.json ({sz:.1f} KB)")

# ─────────────────────────────────────────────────────────────────────────────
# Résumé final
# ─────────────────────────────────────────────────────────────────────────────
print(f"\n{'='*60}")
print(f"DOSSIER: {OUT_DIR}")
print(f"{'='*60}")
total = 0
for f in sorted(os.listdir(OUT_DIR)):
    sz = os.path.getsize(os.path.join(OUT_DIR, f)) / 1024
    total += sz
    print(f"  {f:<45} {sz:>8.1f} KB")
print(f"  {'TOTAL':<45} {total:>8.1f} KB")
