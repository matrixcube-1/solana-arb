# flashloan_solana_kamino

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
