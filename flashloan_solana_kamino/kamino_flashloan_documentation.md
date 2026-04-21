# Kamino Finance — Flash Loan & Deployment Documentation

> **Sources**: https://github.com/Kamino-Finance/klend-sdk + https://docs.kamino.finance/

> **Extraction**: API Jina Reader (https://r.jina.ai)

> **Date**: 21 Avril 2026

> **Focus**: Flash Loans, KLend SDK TypeScript, Deployment, Instructions


---


---

## SDK README (officiel)

## Installation

```shell
# npm
npm install @kamino-finance/klend-sdk

# yarn
yarn add @kamino-finance/klend-sdk
```

# Kamino Lending Typescript SDK

This is the Kamino Lending Typescript SDK to interact with the Kamino Lend smart contract

## Basic usage

### Reading data

```typescript
// There are three levels of data you can request (and cache) about the lending market.
// 1. Initalize market with parameters and metadata
const market = await KaminoMarket.load(
  connection,
  address("7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF") // main market address. Defaults to 'Main' market
);
console.log(market.reserves.map((reserve) => reserve.config.loanToValueRatio));

// 2. Refresh reserves
await market.loadReserves();

const usdcReserve = market.getReserve("USDC");
console.log(usdcReserve?.stats.totalDepositsWads.toString());

// Refresh all cached data
market.refreshAll();

const obligation = market.getObligationByWallet("WALLET_PK");
console.log(obligation.stats.borrowLimit);
```

### Perform lending action

```typescript
const kaminoAction = await KaminoAction.buildDepositTxns(
  kaminoMarket,
  amountBase,
  symbol,
  new VanillaObligation(PROGRAM_ID),
);

const env = await initEnv('mainnet-beta');
await sendTransactionFromAction(env, sendTransaction); // sendTransaction from wallet adapter or custom
```

### Getting a vanilla obligation for a user
```ts
  const kaminoMarket = await KaminoMarket.load(env.provider.connection, marketAddress, DEFAULT_RECENT_SLOT_DURATION_MS, programId);

  const obligation = await kaminoMarket!.getUserVanillaObligation(user);

  // to check the reserve is used in the obligation
  const isReservePartOfObligation = kaminoMarket!.isReserveInObligation(obligation, reserve);
```

### Getting a list of user obligations for a specific reserve 
```ts
  const kaminoMarket = await KaminoMarket.load(env.provider.connection, marketAddress, DEFAULT_RECENT_SLOT_DURATION_MS, programId);

  const obligations = await kaminoMarket!.getAllUserObligationsForReserve(user, reserve);
```

### Getting a list of user obligations for a specific reserve with caching
1. Fetch all user obligations, this should be cached as it takes longer to fetch
```ts
  const kaminoMarket = await KaminoMarket.load(env.provider.connection, marketAddress, DEFAULT_RECENT_SLOT_DURATION_MS, programId); 

  const allUserObligations = await kaminoMarket!.getAllUserObligations(user);
```

```ts 
  allUserObligations.forEach(obligation  => {
    if (obligation !== null) {
      for (const deposits of obligation.deposits.keys()) {
        if (deposits.equals(reserve)) {
          finalObligations.push(obligation);
        }
      }
      for (const borrows of obligation.borrows.keys()) {
        if (borrows.equals(reserve)) {
          finalObligations.push(obligation);
        }
      }
    }
  });
```

## CLI

### Depositing

```sh
yarn cli deposit --url  --owner ./keypair.json --token USDH --amount 10 yarn cli deposit --url  --owner ./keypair.json --token SOL --amount 10 ``` ### Printing all lending markets The following will **print all lending markets' raw account data JSONs**: ```sh yarn cli print-all-lending-market-accounts --rpc  ``` The output is a stream of consecutive JSON documents, which makes it appropriate for further processing using `jq`. Use `yarn`'s `-s` option to skip the yarn version metadata from garbling the JSON output - e.g. the following will **print the autodeleverage enabled flag of every market, one per line**: ```sh yarn -s cli print-all-lending-market-accounts --rpc  | jq '.autodeleverageEnabled' ``` ### Printing all reserves The following will **print all reserves' raw account data JSONs**: ```sh yarn cli print-all-reserve-accounts --rpc  ``` The output is a stream of consecutive JSON documents, which makes it appropriate for further processing using `jq`. Use `yarn`'s `-s` option to skip the yarn version metadata from garbling the JSON output - e.g. the following will **print the last update slot of every reserve, one per line**: ```sh yarn -s cli print-all-reserve-accounts --rpc  | jq '.lastUpdate.slot' ``` ### Printing all obligations The following will **print all obligations' raw account data JSONs**: ```sh yarn cli print-all-obligation-accounts --rpc  ``` The output is a stream of consecutive JSON documents, which makes it appropriate for further processing using `jq`, with the following gotchas: - use `yarn`'s `-s` option to skip the yarn version metadata from garbling the JSON output, - use `jq`'s `--stream` mode to avoid buffering the entire output. With this in mind, the following will **print the last update slot of every obligation, one per line**: ```sh yarn -s cli print-all-obligation-accounts --rpc  | jq -cn --stream 'fromstream(1|truncate_stream(inputs)) | .lastUpdate.slot' ``` ## Codegen * Copy the new `idl` from the kamino-lending program to `src/idl.json` * `yarn codegen`


---

## GitHub klend-sdk

## About

🛠️ Kamino Lending TypeScript SDK

### Resources

[Readme](https://github.com/Kamino-Finance/klend-sdk#readme-ov-file)

### Uh oh!

There was an error while loading. [Please reload this page](https://github.com/Kamino-Finance/klend-sdk).

[Activity](https://github.com/Kamino-Finance/klend-sdk/activity)

[Custom properties](https://github.com/Kamino-Finance/klend-sdk/custom-properties)

### Stars

[**53** stars](https://github.com/Kamino-Finance/klend-sdk/stargazers)

### Watchers

[**6** watching](https://github.com/Kamino-Finance/klend-sdk/watchers)

### Forks

[**36** forks](https://github.com/Kamino-Finance/klend-sdk/forks)

[Report repository](https://github.com/contact/report-content?content_url=https%3A%2F%2Fgithub.com%2FKamino-Finance%2Fklend-sdk&report=Kamino-Finance+%28user%29)

## [Releases](https://github.com/Kamino-Finance/klend-sdk/releases)

No releases published

## [Packages 0](https://github.com/orgs/Kamino-Finance/packages?repo_name=klend-sdk)

 No packages published 

### Uh oh!

There was an error while loading. [Please reload this page](https://github.com/Kamino-Finance/klend-sdk).

## [Contributors 2](https://github.com/Kamino-Finance/klend-sdk/graphs/contributors)

*   [![Image 2: @kaminofinancebot](https://avatars.githubusercontent.com/u/181462120?s=64&v=4)](https://github.com/kaminofinancebot)[**kaminofinancebot**](https://github.com/kaminofinancebot)
*   [![Image 3: @peroxy](https://avatars.githubusercontent.com/u/15001760?s=64&v=4)](https://github.com/peroxy)[**peroxy**](https://github.com/peroxy)

## Languages

*   [TypeScript 100.0%](https://github.com/Kamino-Finance/klend-sdk/search?l=typescript)

## Footer

[](https://github.com/) © 2026 GitHub,Inc. 

### Footer navigation

*   [Terms](https://docs.github.com/site-policy/github-terms/github-terms-of-service)
*   [Privacy](https://docs.github.com/site-policy/privacy-policies/github-privacy-statement)
*   [Security](https://github.com/security)
*   [Status](https://www.githubstatus.com/)
*   [Community](https://github.community/)
*   [Docs](https://docs.github.com/)
*   [Contact](https://support.github.com/?tags=dotcom-footer)
*    Manage cookies 
*    Do not share my personal information 

 You can’t perform that action at this time.


---

## NPM @kamino-finance/klend-sdk

# @kamino-finance/klend-sdk - npm

skip to:[content](https://www.npmjs.com/package/@kamino-finance/klend-sdk#main)[package search](https://www.npmjs.com/package/@kamino-finance/klend-sdk#search)[sign in](https://www.npmjs.com/package/@kamino-finance/klend-sdk#signin)

*   [Pro](https://www.npmjs.com/products/pro)
*   [Teams](https://www.npmjs.com/products/teams)
*   [Pricing](https://www.npmjs.com/products)
*   [Documentation](https://docs.npmjs.com/)

npm

[](https://www.npmjs.com/)

Search

[Sign Up](https://www.npmjs.com/signup)[Sign In](https://www.npmjs.com/login)

# @kamino-finance/klend-sdk

![Image 1: TypeScript icon, indicating that this package has built-in type declarations](https://static-production.npmjs.com/4a2a680dfcadf231172b78b1d3beb975.svg)

7.3.22•Public•Published 20 days ago

*   [Readme](https://www.npmjs.com/package/@kamino-finance/klend-sdk?activeTab=readme)
*   [Code Beta](https://www.npmjs.com/package/@kamino-finance/klend-sdk?activeTab=code)
*   [20 Dependencies](https://www.npmjs.com/package/@kamino-finance/klend-sdk?activeTab=dependencies)
*   [20 Dependents](https://www.npmjs.com/package/@kamino-finance/klend-sdk?activeTab=dependents)
*   [372 Versions](https://www.npmjs.com/package/@kamino-finance/klend-sdk?activeTab=versions)

## Installation

[](https://www.npmjs.com/package/@kamino-finance/klend-sdk#installation)

undefinedshell
# npm
npm install @kamino-finance/klend-sdk

# yarn
yarn add @kamino-finance/klend-sdk
undefined

# Kamino Lending Typescript SDK

[](https://www.npmjs.com/package/@kamino-finance/klend-sdk#kamino-lending-typescript-sdk)

This is the Kamino Lending Typescript SDK to interact with the Kamino Lend smart contract

## Basic usage

[](https://www.npmjs.com/package/@kamino-finance/klend-sdk#basic-usage)

### Reading data

[](https://www.npmjs.com/package/@kamino-finance/klend-sdk#reading-data)

undefinedts
// There are three levels of data you can request (and cache) about the lending market.
// 1. Initalize market with parameters and metadata
const market = await KaminoMarket.load(
  connection,
  address("7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF") // main market address. Defaults to 'Main' market
);
console.log(market.reserves.map((reserve) => reserve.config.loanToValueRatio));

// 2. Refresh reserves
await market.loadReserves();

const usdcReserve = market.getReserve("USDC");
console.log(usdcReserve?.stats.totalDepositsWads.toString());

// Refresh all cached data
market.refreshAll();

const obligation = market.getObligationByWallet("WALLET_PK");
console.log(obligation.stats.borrowLimit);
undefined

### Perform lending action

[](https://www.npmjs.com/package/@kamino-finance/klend-sdk#perform-lending-action)

undefinedts
const kaminoAction = await KaminoAction.buildDepositTxns(
  kaminoMarket,
  amountBase,
  symbol,
  new VanillaObligation(PROGRAM_ID),
);

const env = await initEnv('mainnet-beta');
await sendTransactionFromAction(env, sendTransaction); // sendTransaction from wallet adapter or custom
undefined

### Getting a vanilla obligation for a user

[](https://www.npmjs.com/package/@kamino-finance/klend-sdk#getting-a-vanilla-obligation-for-a-user)

undefinedts
  const kaminoMarket = await KaminoMarket.load(env.provider.connection, marketAddress, DEFAULT_RECENT_SLOT_DURATION_MS, programId);

  const obligation = await kaminoMarket!.getUserVanillaObligation(user);

  // to check the reserve is used in the obligation
  const isReservePartOfObligation = kaminoMarket!.isReserveInObligation(obligation, reserve);
undefined

### Getting a list of user obligations for a specific reserve

[](https://www.npmjs.com/package/@kamino-finance/klend-sdk#getting-a-list-of-user-obligations-for-a-specific-reserve)

undefinedts
  const kaminoMarket = await KaminoMarket.load(env.provider.connection, marketAddress, DEFAULT_RECENT_SLOT_DURATION_MS, programId);

  const obligations = await kaminoMarket!.getAllUserObligationsForReserve(user, reserve);
undefined

### Getting a list of user obligations for a specific reserve with caching

[](https://www.npmjs.com/package/@kamino-finance/klend-sdk#getting-a-list-of-user-obligations-for-a-specific-reserve-with-caching)

1.   Fetch all user obligations, this should be cached as it takes longer to fetch

undefinedts
  const kaminoMarket = await KaminoMarket.load(env.provider.connection, marketAddress, DEFAULT_RECENT_SLOT_DURATION_MS, programId); 

  const allUserObligations = await kaminoMarket!.getAllUserObligations(user);
undefined

undefinedts
  allUserObligations.forEach(obligation  => {
    if (obligation !== null) {
      for (const deposits of obligation.deposits.keys()) {
        if (deposits.equals(reserve)) {
          finalObligations.push(obligation);
        }
      }
      for (const borrows of obligation.borrows.keys()) {
        if (borrows.equals(reserve)) {
          finalObligations.push(obligation);
        }
      }
    }
  });
undefined

## CLI

[](https://www.npmjs.com/package/@kamino-finance/klend-sdk#cli)

### Depositing

[](https://www.npmjs.com/package/@kamino-finance/klend-sdk#depositing)

undefinedshell
yarn cli deposit --url <RPC> --owner ./keypair.json --token USDH --amount 10
yarn cli deposit --url <RPC> --owner ./keypair.json --token SOL --amount 10
undefined

### Printing all lending markets

[](https://www.npmjs.com/package/@kamino-finance/klend-sdk#printing-all-lending-markets)

The following will **print all lending markets' raw account data JSONs**:

undefinedshell
yarn cli print-all-lending-market-accounts --rpc <RPC>
undefined

The output is a stream of consecutive JSON documents, which makes it appropriate for further processing using `jq`. Use `yarn`'s `-s` option to skip the yarn version metadata from garbling the JSON output - e.g. the following will **print the autodeleverage enabled flag of every market, one per line**:

undefinedshell
yarn -s cli print-all-lending-market-accounts --rpc <RPC> | jq '.autodeleverageEnabled'
undefined

### Printing all reserves

[](https://www.npmjs.com/package/@kamino-finance/klend-sdk#printing-all-reserves)

The following will **print all reserves' raw account data JSONs**:

undefinedshell
yarn cli print-all-reserve-accounts --rpc <RPC>
undefined

The output is a stream of consecutive JSON documents, which makes it appropriate for further processing using `jq`. Use `yarn`'s `-s` option to skip the yarn version metadata from garbling the JSON output - e.g. the following will **print the last update slot of every reserve, one per line**:

undefinedshell
yarn -s cli print-all-reserve-accounts --rpc <RPC> | jq '.lastUpdate.slot'
undefined

### Printing all obligations

[](https://www.npmjs.com/package/@kamino-finance/klend-sdk#printing-all-obligations)

The following will **print all obligations' raw account data JSONs**:

undefinedshell
yarn cli print-all-obligation-accounts --rpc <RPC>
undefined

The output is a stream of consecutive JSON documents, which makes it appropriate for further processing using `jq`, with the following gotchas:

*   use `yarn`'s `-s` option to skip the yarn version metadata from garbling the JSON output,
*   use `jq`'s `--stream` mode to avoid buffering the entire output.

With this in mind, the following will **print the last update slot of every obligation, one per line**:

undefinedshell
yarn -s cli print-all-obligation-accounts --rpc <RPC> | jq -cn --stream 'fromstream(1|truncate_stream(inputs)) | .lastUpdate.slot'
undefined

## Codegen

[](https://www.npmjs.com/package/@kamino-finance/klend-sdk#codegen)

*   Copy the new `idl` from the kamino-lending program to `src/idl.json`
*   `yarn codegen`

## Readme

### Keywords

*   [solana](https://www.npmjs.com/search?q=keywords:solana)
*   [anchor](https://www.npmjs.com/search?q=keywords:anchor)
*   [klend](https://www.npmjs.com/search?q=keywords:klend)
*   [kamino](https://www.npmjs.com/search?q=keywords:kamino)

## Package Sidebar

### Install

`npm i @kamino-finance/klend-sdk`

### Homepage

[kamino.finance](https://kamino.finance/)

### Weekly Downloads

13,189

### Version

7.3.22

### License

MIT

### Last publish

4 days ago

### Collaborators

*   [![Image 2: kaminoadmin](https://www.npmjs.com/npm-avatar/eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJhdmF0YXJVUkwiOiJodHRwczovL3MuZ3JhdmF0YXIuY29tL2F2YXRhci9iYzRkMzc2YmUwYjI2NzAxODVjMDhjZDI2ODZjMTQyNT9zaXplPTEwMCZkZWZhdWx0PXJldHJvIn0.GotvDznczfFqMp_FGak7XaDwI5Ak_yWP2EscXShMsGc)](https://www.npmjs.com/~kaminoadmin) kaminoadmin 

[**Analyze security** with Socket](https://socket.dev/npm/package/%40kamino-finance%2Fklend-sdk)[**Check bundle size**](https://bundlephobia.com/package/%40kamino-finance%2Fklend-sdk)[**View package health**](https://snyk.io/advisor/npm-package/%40kamino-finance%2Fklend-sdk)[**Explore dependencies**](https://npmgraph.js.org/?q=%40kamino-finance%2Fklend-sdk)

[**Report** malware](https://www.npmjs.com/support?inquire=security&security-inquire=malware&package=%40kamino-finance%2Fklend-sdk&version=7.3.22)

## Footer

[](https://github.com/npm)

[](https://github.com/)

### Support

*   [Help](https://docs.npmjs.com/)
*   [Advisories](https://github.com/advisories)
*   [Status](http://status.npmjs.org/)
*   [Contact npm](https://www.npmjs.com/support)

### Company

*   [About](https://www.npmjs.com/about)
*   [Blog](https://github.blog/tag/npm/)
*   [Press](https://www.npmjs.com/press)

### Terms & Policies

*   [Policies](https://www.npmjs.com/policies/)
*   [Terms of Use](https://www.npmjs.com/policies/terms)
*   [Code of Conduct](https://www.npmjs.com/policies/conduct)
*   [Privacy](https://www.npmjs.com/policies/privacy)

Viewing @kamino-finance/klend-sdk version 7.3.22


---

## Kamino Docs — Accueil

# Overview - Kamino Docs

[Skip to main content](https://docs.kamino.finance/#content-area)

[Kamino Docs home page![Image 1: light logo](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/logo/light.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=41146f93128a10f923dfe0829b84ceeb)![Image 2: dark logo](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/logo/dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=b6e99efe3764aaa0562a24e1003f99dd)](https://kamino.com/docs)Docs

Search...

Ctrl K Ask AI

*   [Support](https://discord.com/invite/kamino)
*   [Open App](https://kamino.com/)
*   [Open App](https://kamino.com/)

Search...

Navigation

[Overview](https://docs.kamino.finance/docs)[Products](https://docs.kamino.finance/docs/products/lending-vaults)[Security & Risk](https://docs.kamino.finance/docs/security)[KMNO](https://docs.kamino.finance/docs/kmno)[Resources](https://docs.kamino.finance/docs/resources/brand)

![Image 3: Kamino hero](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/hero-image-with-k.png?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=e6df7fb24f221f008dc18aea9cc9fbdd)![Image 4: Kamino hero](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/dark-hero-background-with-k.png?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=ea7470e996fd502d8a7579754a1f7b10)

# Kamino Documentation

Explore the Kamino protocol with comprehensive documentation for developers, curators, and institutions.

[![Image 5: Buildkit](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-buildkit.svg?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=7cc09144da3cc3fd17764154d37b4a18) ## Buildkit Explore Kamino technical guides, SDKs and APIs.](https://docs.kamino.finance/docs/build/index)[![Image 6: Curators](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-curators.svg?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=6e619eea51d4bdb4f0e26be1711563ad) ## Curators Learn how to launch custom Kamino vaults and markets.](https://docs.kamino.finance/docs/curators/index)[![Image 7: Docs](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-docs.svg?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=1c8708de92e94e67de92afd9e0e00808) ## Docs Read more about Kamino Protocol.](https://docs.kamino.finance/docs/overview)

FOR PROTOCOL OPERATORS

## Curator Vaults

Launch custom lending vaults designed for your needs. Set allocation strategies and fee structures, manage risk parameters, and collect revenue on Kamino’s audited infrastructure.

[Learn about Curator Vaults](https://docs.kamino.finance/docs/curators/vaults/creating-a-vault)

1

### Deploy Vault

Initialize a lending vault that accepts a single deposit token.

2

### Set Allocation Strategy

Configure allocation weights, caps, and risk parameters across reserves.

3

### Route Assets

Distribute depositor assets across lending reserves and issue share tokens.

4

### Earn Revenue

Collect fees from vault operations and manage rewards distribution.

## Curators on Kamino

![Image 8: Allez Labs](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/allez-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=3312631c709f84d2ac3807c261ad57af)![Image 9: Allez Labs](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/allez-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=e2d209914f8266eb47c4a2334c3ffa1e)

![Image 10: Gauntlet](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/gauntlet-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=fa512c9cdc4cb699bd4d7ce88a475b9e)![Image 11: Gauntlet](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/gauntlet-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=b5ef4dbdca8741f325bac747fc53fa41)

![Image 12: Rockaway](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/rockaway-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=6c8417a8e85289343a9ee8c53ba9f244)![Image 13: Rockaway](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/rockaway-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=96e29d15084d31c2abadf7c256ce1dcb)

![Image 14: Steakhouse Financial](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/steakhouse-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=8c710519e2f57a3a45be5b22d746d809)![Image 15: Steakhouse Financial](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/steakhouse-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=ae0526279b9eaf22a1c5e696ce393552)

![Image 16: Sentora](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/sentora-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=cc727abf15098caaa59da3863853390c)![Image 17: Sentora](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/sentora-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=66c541f4efe88551f091b7800135fb5b)

DEVELOPER TOOLS

## Kamino APIs and SDK

Build faster on Kamino with open REST APIs for historical data and transaction building, or the TypeScript SDK for real-time reads and advanced vault operations.

Fast and open REST API endpoints

On-chain reads and transaction building

Access historical metrics and analytics via the REST API

Utilize advanced protocol operations and vault creation with SDK

[Explore Buildkit](https://kamino.com/docs/build)

```
import { createSolanaRpc, address, generateKeyPairSigner } from '@solana/kit';
import { KaminoVault } from '@kamino-finance/klend-sdk';
import { Decimal } from 'decimal.js';

const signer = await generateKeyPairSigner();

const vault = new KaminoVault(
  createSolanaRpc('https://api.mainnet-beta.solana.com'),
  address('HDsayqAsDWy3QvANGqh2yNraqcD8Fnjgh73Mhb3WRS5E')
);

const depositIxs = await vault.depositIxs(
  signer,
  new Decimal(100.0)
);
```

## Build with Kamino

Get the support you need to ship.

### [Support Join our Discord community to get help from the Kamino team and connect with other builders. Join Discord](https://discord.com/invite/kamino)### [GitHub Browse production-grade open source code powering billions in DeFi volume. Explore SDK](https://github.com/Kamino-Finance/klend-sdk)

Ctrl+I

Assistant

Responses are generated using AI and may contain mistakes.

![Image 18: Buildkit](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-buildkit.svg?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=7e7edd82d775e55aec1190e48bd61e82)

![Image 19: Curators](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-curators.svg?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=d1abd0f6355ca08b8576f49b3b26fa9b)

![Image 20: Docs](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-docs.svg?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=53e442e4e8df9f2414e06bbd3c033d44)

![Image 21: Allez Labs](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/allez-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=df7b50a84c180939b59c5071684f4d57)

![Image 22: Gauntlet](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/gauntlet-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=8d2359e4d4316bbfbeb6ac274201736a)

![Image 23: Rockaway](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/rockaway-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=74a050266715576e6e3ba54907fc98ca)

![Image 24: Steakhouse Financial](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/steakhouse-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=ff4f2bb607113a9be277dd8fb2b63ce4)

![Image 25: Sentora](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/sentora-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=f199a829f9dab0f9189f119bcd9b1bd7)

![Image 26: Kamino hero](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/hero-image-with-k.png?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=996746de08e04d3242740d5ae8446715)


---

## Kamino Docs — Borrow/Lend

# Overview - Kamino Docs

[Skip to main content](https://docs.kamino.finance/products/borrow-lend#content-area)

[Kamino Docs home page![Image 1: light logo](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/logo/light.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=41146f93128a10f923dfe0829b84ceeb)![Image 2: dark logo](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/logo/dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=b6e99efe3764aaa0562a24e1003f99dd)](https://kamino.com/docs)Docs

Search...

Ctrl K Ask AI

*   [Support](https://discord.com/invite/kamino)
*   [Open App](https://kamino.com/)
*   [Open App](https://kamino.com/)

Search...

Navigation

[Overview](https://docs.kamino.finance/docs)[Products](https://docs.kamino.finance/docs/products/lending-vaults)[Security & Risk](https://docs.kamino.finance/docs/security)[KMNO](https://docs.kamino.finance/docs/kmno)[Resources](https://docs.kamino.finance/docs/resources/brand)

![Image 3: Kamino hero](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/hero-image-with-k.png?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=e6df7fb24f221f008dc18aea9cc9fbdd)![Image 4: Kamino hero](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/dark-hero-background-with-k.png?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=ea7470e996fd502d8a7579754a1f7b10)

# Kamino Documentation

Explore the Kamino protocol with comprehensive documentation for developers, curators, and institutions.

[![Image 5: Buildkit](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-buildkit.svg?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=7cc09144da3cc3fd17764154d37b4a18) ## Buildkit Explore Kamino technical guides, SDKs and APIs.](https://docs.kamino.finance/docs/build/index)[![Image 6: Curators](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-curators.svg?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=6e619eea51d4bdb4f0e26be1711563ad) ## Curators Learn how to launch custom Kamino vaults and markets.](https://docs.kamino.finance/docs/curators/index)[![Image 7: Docs](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-docs.svg?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=1c8708de92e94e67de92afd9e0e00808) ## Docs Read more about Kamino Protocol.](https://docs.kamino.finance/docs/overview)

FOR PROTOCOL OPERATORS

## Curator Vaults

Launch custom lending vaults designed for your needs. Set allocation strategies and fee structures, manage risk parameters, and collect revenue on Kamino’s audited infrastructure.

[Learn about Curator Vaults](https://docs.kamino.finance/docs/curators/vaults/creating-a-vault)

1

### Deploy Vault

Initialize a lending vault that accepts a single deposit token.

2

### Set Allocation Strategy

Configure allocation weights, caps, and risk parameters across reserves.

3

### Route Assets

Distribute depositor assets across lending reserves and issue share tokens.

4

### Earn Revenue

Collect fees from vault operations and manage rewards distribution.

## Curators on Kamino

![Image 8: Allez Labs](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/allez-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=3312631c709f84d2ac3807c261ad57af)![Image 9: Allez Labs](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/allez-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=e2d209914f8266eb47c4a2334c3ffa1e)

![Image 10: Gauntlet](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/gauntlet-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=fa512c9cdc4cb699bd4d7ce88a475b9e)![Image 11: Gauntlet](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/gauntlet-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=b5ef4dbdca8741f325bac747fc53fa41)

![Image 12: Rockaway](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/rockaway-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=6c8417a8e85289343a9ee8c53ba9f244)![Image 13: Rockaway](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/rockaway-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=96e29d15084d31c2abadf7c256ce1dcb)

![Image 14: Steakhouse Financial](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/steakhouse-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=8c710519e2f57a3a45be5b22d746d809)![Image 15: Steakhouse Financial](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/steakhouse-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=ae0526279b9eaf22a1c5e696ce393552)

![Image 16: Sentora](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/sentora-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=cc727abf15098caaa59da3863853390c)![Image 17: Sentora](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/sentora-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=66c541f4efe88551f091b7800135fb5b)

DEVELOPER TOOLS

## Kamino APIs and SDK

Build faster on Kamino with open REST APIs for historical data and transaction building, or the TypeScript SDK for real-time reads and advanced vault operations.

Fast and open REST API endpoints

On-chain reads and transaction building

Access historical metrics and analytics via the REST API

Utilize advanced protocol operations and vault creation with SDK

[Explore Buildkit](https://kamino.com/docs/build)

```
import { createSolanaRpc, address, generateKeyPairSigner } from '@solana/kit';
import { KaminoVault } from '@kamino-finance/klend-sdk';
import { Decimal } from 'decimal.js';

const signer = await generateKeyPairSigner();

const vault = new KaminoVault(
  createSolanaRpc('https://api.mainnet-beta.solana.com'),
  address('HDsayqAsDWy3QvANGqh2yNraqcD8Fnjgh73Mhb3WRS5E')
);

const depositIxs = await vault.depositIxs(
  signer,
  new Decimal(100.0)
);
```

## Build with Kamino

Get the support you need to ship.

### [Support Join our Discord community to get help from the Kamino team and connect with other builders. Join Discord](https://discord.com/invite/kamino)### [GitHub Browse production-grade open source code powering billions in DeFi volume. Explore SDK](https://github.com/Kamino-Finance/klend-sdk)

Ctrl+I

Assistant

Responses are generated using AI and may contain mistakes.

![Image 18: Buildkit](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-buildkit.svg?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=7e7edd82d775e55aec1190e48bd61e82)

![Image 19: Curators](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-curators.svg?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=d1abd0f6355ca08b8576f49b3b26fa9b)

![Image 20: Docs](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-docs.svg?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=53e442e4e8df9f2414e06bbd3c033d44)

![Image 21: Allez Labs](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/allez-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=df7b50a84c180939b59c5071684f4d57)

![Image 22: Gauntlet](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/gauntlet-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=8d2359e4d4316bbfbeb6ac274201736a)

![Image 23: Rockaway](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/rockaway-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=74a050266715576e6e3ba54907fc98ca)

![Image 24: Steakhouse Financial](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/steakhouse-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=ff4f2bb607113a9be277dd8fb2b63ce4)

![Image 25: Sentora](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/sentora-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=f199a829f9dab0f9189f119bcd9b1bd7)

![Image 26: Kamino hero](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/hero-image-with-k.png?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=996746de08e04d3242740d5ae8446715)


---

## Kamino Docs — Multiply & Flash Loans

# Overview - Kamino Docs

[Skip to main content](https://docs.kamino.finance/products/multiply/how-it-works#content-area)

[Kamino Docs home page![Image 1: light logo](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/logo/light.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=41146f93128a10f923dfe0829b84ceeb)![Image 2: dark logo](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/logo/dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=b6e99efe3764aaa0562a24e1003f99dd)](https://kamino.com/docs)Docs

Search...

Ctrl K Ask AI

*   [Support](https://discord.com/invite/kamino)
*   [Open App](https://kamino.com/)
*   [Open App](https://kamino.com/)

Search...

Navigation

[Overview](https://docs.kamino.finance/docs)[Products](https://docs.kamino.finance/docs/products/lending-vaults)[Security & Risk](https://docs.kamino.finance/docs/security)[KMNO](https://docs.kamino.finance/docs/kmno)[Resources](https://docs.kamino.finance/docs/resources/brand)

![Image 3: Kamino hero](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/hero-image-with-k.png?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=e6df7fb24f221f008dc18aea9cc9fbdd)![Image 4: Kamino hero](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/dark-hero-background-with-k.png?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=ea7470e996fd502d8a7579754a1f7b10)

# Kamino Documentation

Explore the Kamino protocol with comprehensive documentation for developers, curators, and institutions.

[![Image 5: Buildkit](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-buildkit.svg?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=7cc09144da3cc3fd17764154d37b4a18) ## Buildkit Explore Kamino technical guides, SDKs and APIs.](https://docs.kamino.finance/docs/build/index)[![Image 6: Curators](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-curators.svg?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=6e619eea51d4bdb4f0e26be1711563ad) ## Curators Learn how to launch custom Kamino vaults and markets.](https://docs.kamino.finance/docs/curators/index)[![Image 7: Docs](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-docs.svg?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=1c8708de92e94e67de92afd9e0e00808) ## Docs Read more about Kamino Protocol.](https://docs.kamino.finance/docs/overview)

FOR PROTOCOL OPERATORS

## Curator Vaults

Launch custom lending vaults designed for your needs. Set allocation strategies and fee structures, manage risk parameters, and collect revenue on Kamino’s audited infrastructure.

[Learn about Curator Vaults](https://docs.kamino.finance/docs/curators/vaults/creating-a-vault)

1

### Deploy Vault

Initialize a lending vault that accepts a single deposit token.

2

### Set Allocation Strategy

Configure allocation weights, caps, and risk parameters across reserves.

3

### Route Assets

Distribute depositor assets across lending reserves and issue share tokens.

4

### Earn Revenue

Collect fees from vault operations and manage rewards distribution.

## Curators on Kamino

![Image 8: Allez Labs](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/allez-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=3312631c709f84d2ac3807c261ad57af)![Image 9: Allez Labs](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/allez-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=e2d209914f8266eb47c4a2334c3ffa1e)

![Image 10: Gauntlet](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/gauntlet-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=fa512c9cdc4cb699bd4d7ce88a475b9e)![Image 11: Gauntlet](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/gauntlet-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=b5ef4dbdca8741f325bac747fc53fa41)

![Image 12: Rockaway](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/rockaway-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=6c8417a8e85289343a9ee8c53ba9f244)![Image 13: Rockaway](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/rockaway-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=96e29d15084d31c2abadf7c256ce1dcb)

![Image 14: Steakhouse Financial](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/steakhouse-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=8c710519e2f57a3a45be5b22d746d809)![Image 15: Steakhouse Financial](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/steakhouse-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=ae0526279b9eaf22a1c5e696ce393552)

![Image 16: Sentora](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/sentora-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=cc727abf15098caaa59da3863853390c)![Image 17: Sentora](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/sentora-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=66c541f4efe88551f091b7800135fb5b)

DEVELOPER TOOLS

## Kamino APIs and SDK

Build faster on Kamino with open REST APIs for historical data and transaction building, or the TypeScript SDK for real-time reads and advanced vault operations.

Fast and open REST API endpoints

On-chain reads and transaction building

Access historical metrics and analytics via the REST API

Utilize advanced protocol operations and vault creation with SDK

[Explore Buildkit](https://kamino.com/docs/build)

```
import { createSolanaRpc, address, generateKeyPairSigner } from '@solana/kit';
import { KaminoVault } from '@kamino-finance/klend-sdk';
import { Decimal } from 'decimal.js';

const signer = await generateKeyPairSigner();

const vault = new KaminoVault(
  createSolanaRpc('https://api.mainnet-beta.solana.com'),
  address('HDsayqAsDWy3QvANGqh2yNraqcD8Fnjgh73Mhb3WRS5E')
);

const depositIxs = await vault.depositIxs(
  signer,
  new Decimal(100.0)
);
```

## Build with Kamino

Get the support you need to ship.

### [Support Join our Discord community to get help from the Kamino team and connect with other builders. Join Discord](https://discord.com/invite/kamino)### [GitHub Browse production-grade open source code powering billions in DeFi volume. Explore SDK](https://github.com/Kamino-Finance/klend-sdk)

Ctrl+I

Assistant

Responses are generated using AI and may contain mistakes.

![Image 18: Buildkit](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-buildkit.svg?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=7e7edd82d775e55aec1190e48bd61e82)

![Image 19: Curators](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-curators.svg?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=d1abd0f6355ca08b8576f49b3b26fa9b)

![Image 20: Docs](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-docs.svg?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=53e442e4e8df9f2414e06bbd3c033d44)

![Image 21: Allez Labs](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/allez-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=df7b50a84c180939b59c5071684f4d57)

![Image 22: Gauntlet](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/gauntlet-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=8d2359e4d4316bbfbeb6ac274201736a)

![Image 23: Rockaway](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/rockaway-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=74a050266715576e6e3ba54907fc98ca)

![Image 24: Steakhouse Financial](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/steakhouse-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=ff4f2bb607113a9be277dd8fb2b63ce4)

![Image 25: Sentora](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/sentora-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=f199a829f9dab0f9189f119bcd9b1bd7)

![Image 26: Kamino hero](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/hero-image-with-k.png?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=996746de08e04d3242740d5ae8446715)


---

## Kamino Docs — SDK & Smart Contracts

# Overview - Kamino Docs

[Skip to main content](https://docs.kamino.finance/build-on-kamino/sdk-and-smart-contracts#content-area)

[Kamino Docs home page![Image 1: light logo](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/logo/light.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=41146f93128a10f923dfe0829b84ceeb)![Image 2: dark logo](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/logo/dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=b6e99efe3764aaa0562a24e1003f99dd)](https://kamino.com/docs)Docs

Search...

Ctrl K Ask AI

*   [Support](https://discord.com/invite/kamino)
*   [Open App](https://kamino.com/)
*   [Open App](https://kamino.com/)

Search...

Navigation

[Overview](https://docs.kamino.finance/docs)[Products](https://docs.kamino.finance/docs/products/lending-vaults)[Security & Risk](https://docs.kamino.finance/docs/security)[KMNO](https://docs.kamino.finance/docs/kmno)[Resources](https://docs.kamino.finance/docs/resources/brand)

![Image 3: Kamino hero](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/hero-image-with-k.png?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=e6df7fb24f221f008dc18aea9cc9fbdd)![Image 4: Kamino hero](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/dark-hero-background-with-k.png?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=ea7470e996fd502d8a7579754a1f7b10)

# Kamino Documentation

Explore the Kamino protocol with comprehensive documentation for developers, curators, and institutions.

[![Image 5: Buildkit](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-buildkit.svg?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=7cc09144da3cc3fd17764154d37b4a18) ## Buildkit Explore Kamino technical guides, SDKs and APIs.](https://docs.kamino.finance/docs/build/index)[![Image 6: Curators](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-curators.svg?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=6e619eea51d4bdb4f0e26be1711563ad) ## Curators Learn how to launch custom Kamino vaults and markets.](https://docs.kamino.finance/docs/curators/index)[![Image 7: Docs](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-docs.svg?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=1c8708de92e94e67de92afd9e0e00808) ## Docs Read more about Kamino Protocol.](https://docs.kamino.finance/docs/overview)

FOR PROTOCOL OPERATORS

## Curator Vaults

Launch custom lending vaults designed for your needs. Set allocation strategies and fee structures, manage risk parameters, and collect revenue on Kamino’s audited infrastructure.

[Learn about Curator Vaults](https://docs.kamino.finance/docs/curators/vaults/creating-a-vault)

1

### Deploy Vault

Initialize a lending vault that accepts a single deposit token.

2

### Set Allocation Strategy

Configure allocation weights, caps, and risk parameters across reserves.

3

### Route Assets

Distribute depositor assets across lending reserves and issue share tokens.

4

### Earn Revenue

Collect fees from vault operations and manage rewards distribution.

## Curators on Kamino

![Image 8: Allez Labs](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/allez-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=3312631c709f84d2ac3807c261ad57af)![Image 9: Allez Labs](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/allez-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=e2d209914f8266eb47c4a2334c3ffa1e)

![Image 10: Gauntlet](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/gauntlet-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=fa512c9cdc4cb699bd4d7ce88a475b9e)![Image 11: Gauntlet](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/gauntlet-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=b5ef4dbdca8741f325bac747fc53fa41)

![Image 12: Rockaway](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/rockaway-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=6c8417a8e85289343a9ee8c53ba9f244)![Image 13: Rockaway](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/rockaway-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=96e29d15084d31c2abadf7c256ce1dcb)

![Image 14: Steakhouse Financial](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/steakhouse-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=8c710519e2f57a3a45be5b22d746d809)![Image 15: Steakhouse Financial](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/steakhouse-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=ae0526279b9eaf22a1c5e696ce393552)

![Image 16: Sentora](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/sentora-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=cc727abf15098caaa59da3863853390c)![Image 17: Sentora](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/sentora-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=66c541f4efe88551f091b7800135fb5b)

DEVELOPER TOOLS

## Kamino APIs and SDK

Build faster on Kamino with open REST APIs for historical data and transaction building, or the TypeScript SDK for real-time reads and advanced vault operations.

Fast and open REST API endpoints

On-chain reads and transaction building

Access historical metrics and analytics via the REST API

Utilize advanced protocol operations and vault creation with SDK

[Explore Buildkit](https://kamino.com/docs/build)

```
import { createSolanaRpc, address, generateKeyPairSigner } from '@solana/kit';
import { KaminoVault } from '@kamino-finance/klend-sdk';
import { Decimal } from 'decimal.js';

const signer = await generateKeyPairSigner();

const vault = new KaminoVault(
  createSolanaRpc('https://api.mainnet-beta.solana.com'),
  address('HDsayqAsDWy3QvANGqh2yNraqcD8Fnjgh73Mhb3WRS5E')
);

const depositIxs = await vault.depositIxs(
  signer,
  new Decimal(100.0)
);
```

## Build with Kamino

Get the support you need to ship.

### [Support Join our Discord community to get help from the Kamino team and connect with other builders. Join Discord](https://discord.com/invite/kamino)### [GitHub Browse production-grade open source code powering billions in DeFi volume. Explore SDK](https://github.com/Kamino-Finance/klend-sdk)

Ctrl+I

Assistant

Responses are generated using AI and may contain mistakes.

![Image 18: Buildkit](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-buildkit.svg?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=7e7edd82d775e55aec1190e48bd61e82)

![Image 19: Curators](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-curators.svg?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=d1abd0f6355ca08b8576f49b3b26fa9b)

![Image 20: Docs](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-docs.svg?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=53e442e4e8df9f2414e06bbd3c033d44)

![Image 21: Allez Labs](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/allez-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=df7b50a84c180939b59c5071684f4d57)

![Image 22: Gauntlet](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/gauntlet-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=8d2359e4d4316bbfbeb6ac274201736a)

![Image 23: Rockaway](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/rockaway-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=74a050266715576e6e3ba54907fc98ca)

![Image 24: Steakhouse Financial](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/steakhouse-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=ff4f2bb607113a9be277dd8fb2b63ce4)

![Image 25: Sentora](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/sentora-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=f199a829f9dab0f9189f119bcd9b1bd7)

![Image 26: Kamino hero](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/hero-image-with-k.png?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=996746de08e04d3242740d5ae8446715)


---

## Kamino Docs — Litepaper

# Overview - Kamino Docs

[Skip to main content](https://docs.kamino.finance/kamino-lend-litepaper#content-area)

[Kamino Docs home page![Image 1: light logo](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/logo/light.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=41146f93128a10f923dfe0829b84ceeb)![Image 2: dark logo](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/logo/dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=b6e99efe3764aaa0562a24e1003f99dd)](https://kamino.com/docs)Docs

Search...

Ctrl K Ask AI

*   [Support](https://discord.com/invite/kamino)
*   [Open App](https://kamino.com/)
*   [Open App](https://kamino.com/)

Search...

Navigation

[Overview](https://docs.kamino.finance/docs)[Products](https://docs.kamino.finance/docs/products/lending-vaults)[Security & Risk](https://docs.kamino.finance/docs/security)[KMNO](https://docs.kamino.finance/docs/kmno)[Resources](https://docs.kamino.finance/docs/resources/brand)

![Image 3: Kamino hero](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/hero-image-with-k.png?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=e6df7fb24f221f008dc18aea9cc9fbdd)![Image 4: Kamino hero](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/dark-hero-background-with-k.png?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=ea7470e996fd502d8a7579754a1f7b10)

# Kamino Documentation

Explore the Kamino protocol with comprehensive documentation for developers, curators, and institutions.

[![Image 5: Buildkit](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-buildkit.svg?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=7cc09144da3cc3fd17764154d37b4a18) ## Buildkit Explore Kamino technical guides, SDKs and APIs.](https://docs.kamino.finance/docs/build/index)[![Image 6: Curators](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-curators.svg?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=6e619eea51d4bdb4f0e26be1711563ad) ## Curators Learn how to launch custom Kamino vaults and markets.](https://docs.kamino.finance/docs/curators/index)[![Image 7: Docs](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-docs.svg?fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=1c8708de92e94e67de92afd9e0e00808) ## Docs Read more about Kamino Protocol.](https://docs.kamino.finance/docs/overview)

FOR PROTOCOL OPERATORS

## Curator Vaults

Launch custom lending vaults designed for your needs. Set allocation strategies and fee structures, manage risk parameters, and collect revenue on Kamino’s audited infrastructure.

[Learn about Curator Vaults](https://docs.kamino.finance/docs/curators/vaults/creating-a-vault)

1

### Deploy Vault

Initialize a lending vault that accepts a single deposit token.

2

### Set Allocation Strategy

Configure allocation weights, caps, and risk parameters across reserves.

3

### Route Assets

Distribute depositor assets across lending reserves and issue share tokens.

4

### Earn Revenue

Collect fees from vault operations and manage rewards distribution.

## Curators on Kamino

![Image 8: Allez Labs](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/allez-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=3312631c709f84d2ac3807c261ad57af)![Image 9: Allez Labs](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/allez-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=e2d209914f8266eb47c4a2334c3ffa1e)

![Image 10: Gauntlet](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/gauntlet-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=fa512c9cdc4cb699bd4d7ce88a475b9e)![Image 11: Gauntlet](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/gauntlet-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=b5ef4dbdca8741f325bac747fc53fa41)

![Image 12: Rockaway](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/rockaway-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=6c8417a8e85289343a9ee8c53ba9f244)![Image 13: Rockaway](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/rockaway-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=96e29d15084d31c2abadf7c256ce1dcb)

![Image 14: Steakhouse Financial](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/steakhouse-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=8c710519e2f57a3a45be5b22d746d809)![Image 15: Steakhouse Financial](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/steakhouse-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=ae0526279b9eaf22a1c5e696ce393552)

![Image 16: Sentora](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/sentora-logo.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=cc727abf15098caaa59da3863853390c)![Image 17: Sentora](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/sentora-logo-dark.svg?fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=66c541f4efe88551f091b7800135fb5b)

DEVELOPER TOOLS

## Kamino APIs and SDK

Build faster on Kamino with open REST APIs for historical data and transaction building, or the TypeScript SDK for real-time reads and advanced vault operations.

Fast and open REST API endpoints

On-chain reads and transaction building

Access historical metrics and analytics via the REST API

Utilize advanced protocol operations and vault creation with SDK

[Explore Buildkit](https://kamino.com/docs/build)

```
import { createSolanaRpc, address, generateKeyPairSigner } from '@solana/kit';
import { KaminoVault } from '@kamino-finance/klend-sdk';
import { Decimal } from 'decimal.js';

const signer = await generateKeyPairSigner();

const vault = new KaminoVault(
  createSolanaRpc('https://api.mainnet-beta.solana.com'),
  address('HDsayqAsDWy3QvANGqh2yNraqcD8Fnjgh73Mhb3WRS5E')
);

const depositIxs = await vault.depositIxs(
  signer,
  new Decimal(100.0)
);
```

## Build with Kamino

Get the support you need to ship.

### [Support Join our Discord community to get help from the Kamino team and connect with other builders. Join Discord](https://discord.com/invite/kamino)### [GitHub Browse production-grade open source code powering billions in DeFi volume. Explore SDK](https://github.com/Kamino-Finance/klend-sdk)

Ctrl+I

Assistant

Responses are generated using AI and may contain mistakes.

![Image 18: Buildkit](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-buildkit.svg?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=7e7edd82d775e55aec1190e48bd61e82)

![Image 19: Curators](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-curators.svg?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=d1abd0f6355ca08b8576f49b3b26fa9b)

![Image 20: Docs](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/icon-docs.svg?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=53e442e4e8df9f2414e06bbd3c033d44)

![Image 21: Allez Labs](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/allez-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=df7b50a84c180939b59c5071684f4d57)

![Image 22: Gauntlet](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/gauntlet-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=8d2359e4d4316bbfbeb6ac274201736a)

![Image 23: Rockaway](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/rockaway-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=74a050266715576e6e3ba54907fc98ca)

![Image 24: Steakhouse Financial](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/steakhouse-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=ff4f2bb607113a9be277dd8fb2b63ce4)

![Image 25: Sentora](https://mintcdn.com/kamino-3d73a151/EHpt5rRzyV5R3dXt/images/sentora-logo.svg?w=1650&fit=max&auto=format&n=EHpt5rRzyV5R3dXt&q=85&s=f199a829f9dab0f9189f119bcd9b1bd7)

![Image 26: Kamino hero](https://mintcdn.com/kamino-3d73a151/pAi_YiTcCFmfeT0G/docs/images/hero-image-with-k.png?w=1650&fit=max&auto=format&n=pAi_YiTcCFmfeT0G&q=85&s=996746de08e04d3242740d5ae8446715)


---

## jsdelivr — Liste des fichiers du package

# @kamino-finance/klend-sdk CDN by jsDelivr - A CDN for npm and GitHub

[![Image 1: jsDelivr](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/jsdelivr_icon.svg)](https://www.jsdelivr.com/)

![Image 2](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/magnifier.svg)

Toggle navigation

*   [About Us](https://www.jsdelivr.com/about)
*   [Network](https://www.jsdelivr.com/network)
*   [Stats](https://www.jsdelivr.com/statistics)
*   [Sponsors](https://www.jsdelivr.com/sponsors)
*   [Tools](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
    *   [Purge cache](https://www.jsdelivr.com/tools/purge)

    *   Convert from 
    *   [GitHub](https://www.jsdelivr.com/github)
    *   [Google Hosted Libraries](https://www.jsdelivr.com/google)
    *   [unpkg](https://www.jsdelivr.com/unpkg)
    *   [Skypack](https://www.jsdelivr.com/skypack)
    *   [esm.sh](https://www.jsdelivr.com/esmsh)

*   [Resources](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
    *   [Blog](https://www.jsdelivr.com/blog/)
    *   [Newsletter](https://jsdelivr.us11.list-manage.com/subscribe?u=0c85fe2c9a60310df9a3d6751&id=283887f736)
    *   [esm.run](https://www.jsdelivr.com/esm)
    *   Documentation 
    *   [Open Source CDN](https://www.jsdelivr.com/documentation)
    *   [Public API](https://www.jsdelivr.com/docs/data.jsdelivr.com)

*   [Globalping](https://globalping.io/)
*   [GitHub](https://github.com/jsdelivr/jsdelivr "GitHub")
*   [Twitter](https://twitter.com/jsDelivr "Twitter")
*   [Discord](https://www.jsdelivr.com/discord "Discord")

# @kamino-finance/klend-sdk

[![Image 3](https://gravatar.com/avatar/4618e6f28dff9f8c3cc13ea84955ea66)GitHub Actions](https://www.jsdelivr.com/?query=author%3A%20GitHub%20Actions)

esm

[![Image 4: @kamino-finance/klend-sdk JS library homepage](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/globe.svg)](https://kamino.finance/ "Homepage")[![Image 5: @kamino-finance/klend-sdk JS library on npm](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/npm.svg)](https://www.npmjs.com/package/@kamino-finance/klend-sdk "npm")[![Image 6: Download @kamino-finance/klend-sdk JS library](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/download.svg)](https://registry.npmjs.org/@kamino-finance/klend-sdk/-/klend-sdk-7.3.22.tgz "Download")

Typescript SDK for interacting with the Kamino Lending (klend) protocol

Version 7.3.22 License MIT[Vulnerabilities 3](https://snyk.io/advisor/npm-package/@kamino-finance/klend-sdk)

[![Image 7: @kamino-finance/klend-sdk JS library homepage](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/globe.svg)](https://kamino.finance/ "Homepage")

![Image 8: @kamino-finance/klend-sdk JS library on GitHub](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/github.disabled.svg)

[![Image 9: @kamino-finance/klend-sdk JS library on npm](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/npm.svg)](https://www.npmjs.com/package/@kamino-finance/klend-sdk "npm")

[![Image 10: Download @kamino-finance/klend-sdk JS library](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/download.svg)](https://registry.npmjs.org/@kamino-finance/klend-sdk/-/klend-sdk-7.3.22.tgz "Download")

Keywords

solana anchor klend kamino

INSTALL

Type:- [x] ESM Default 

Version:

[Static](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)![Image 11](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/chevron-down.white.svg)

![Image 12](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/magnifier.svg)

*   [Static](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Latest Patch](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Latest Minor](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Latest Major](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)

*   [7.3.22](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.21](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.20](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.19](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.18](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.17](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.16](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.15](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.14](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.13](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.12](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.11](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.10](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.9](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.8](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.7](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.6](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.2.6](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.2.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.2.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.2.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.2.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.2.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.2.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.1.10](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.1.9](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.1.8](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.1.7](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.1.6](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.1.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.1.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.1.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.1.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.1.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.1.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.0.13](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.0.12](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.0.11](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.0.10](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.0.9](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.0.8](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.0.7](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.0.6](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.0.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.0.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.0.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.0.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.0.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.0.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.15.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.15.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.15.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.15.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.15.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.14.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.14.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.14.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.14.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.14.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.14.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.24](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.23](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.22](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.21](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.20](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.19](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.18](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.17](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.16](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.15](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.14](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.13](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.12](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.11](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.10](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.9](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.8](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.7](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.6](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.12.8](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.12.7](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.12.6](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.12.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.12.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.12.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.12.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.12.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.12.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.18](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.17](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.16](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.15](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.14](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.13](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.12](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.11](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.10](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.9](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.8](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.7](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.6](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.34](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.33](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.32](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.31](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.30](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.29](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.28](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.27](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.26](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.25](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.24](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.23](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.22](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.21](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.20](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.19](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.18](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.17](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.16](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.15](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.14](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.13](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.12](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.11](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.10](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.9](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.8](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.7](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.6](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.9.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.8.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.7.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.6.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.5.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.5.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.4.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.4.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.4.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.4.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.3.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.14](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.13](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.12](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.11](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.10](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.9](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.8](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.7](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.6](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.1.11](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.1.10](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.1.9](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.1.8](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.1.7](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.1.6](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.1.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.1.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.1.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.1.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.1.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.1.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.0.7](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.0.6](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.0.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.0.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.0.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.0.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.0.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.0.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [4.1.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [4.0.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [4.0.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [4.0.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.26](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.25](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.24](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.23](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.22](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.21](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.20](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.19](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.18](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.17](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.16](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.15](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.14](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.13](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.12](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.11](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.10](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.9](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.8](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.7](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.6](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.2.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.1.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.0.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [3.0.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.13.10](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.13.9](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.13.8](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.13.7](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.13.6](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.13.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.13.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.13.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.13.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.13.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.13.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.12.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.12.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.12.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.11.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.21](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.20](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.19](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.18](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.17](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.16](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.15](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.14](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.13](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.12](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.11](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.10](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.9](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.8](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.7](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.10.6](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)

*   [7.4.0-beta.29](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.28](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.27](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.26](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.25](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.24](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.23](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.22](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.21](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.20](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.19](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.18](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.17](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.16](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.15](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.14](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.13](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.12](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.11](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.10](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.9](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.8](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.7](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.6](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.4.0-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.21-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.18-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.13-beta.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.13-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.10-beta.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.10-beta.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.10-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.7-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.3.5-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.2.6-beta.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.2.6-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [7.1.4-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.1.0-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.26](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.25](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.24](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.23](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.22](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.21](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.20](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.19](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.18](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.17](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.16](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.15](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.14](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.13](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.12](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.11](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.10](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.9](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.8](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.7](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.5](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.4](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.5-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [6.0.2-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.14.1-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.14.0-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.21-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.13.18-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.12.7-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.12.5-beta.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.12.5-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.12-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.6-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.5-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.3-beta.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.3-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.2-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.11.0-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.35-beta.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.35-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.28-beta.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.28-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.26-beta.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.26-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.25-beta.1](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.25-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.24-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.23-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.10.22-beta.0](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.2.9-fix](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [5.0.2-fix](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.13.6-kv-beta](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.12.2-kv-beta](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.12.0-SNAPSHOT.3](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.12.0-SNAPSHOT.2](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [2.12.0-SNAPSHOT](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)

![Image 13](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/settings-white.svg)

<script type="module">import kaminoFinanceklendSdk from'[https://cdn.jsdelivr.net/npm/@kamino-finance/klend-sdk@7.3.22/+esm](https://cdn.jsdelivr.net/npm/@kamino-finance/klend-sdk@7.3.22/+esm)'</script>

![Image 14](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/copy-btn.svg)
*   [Copy URL](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Copy HTML](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)

Open in jsfiddle[Learn more](https://www.jsdelivr.com/esm)

[![Image 15](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/book.svg)Readme](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)[![Image 16](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/settings.svg)Files](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk?tab=files)[![Image 17](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/statistics.svg)Statistics](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk?tab=stats)[Browse CDN![Image 18](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/external-link.svg)](https://cdn.jsdelivr.net/npm/@kamino-finance/klend-sdk/)

## Installation

```shell
# npm
npm install @kamino-finance/klend-sdk

# yarn
yarn add @kamino-finance/klend-sdk
```

# Kamino Lending Typescript SDK

This is the Kamino Lending Typescript SDK to interact with the Kamino Lend smart contract

## Basic usage

### Reading data

```typescript
// There are three levels of data you can request (and cache) about the lending market.
// 1. Initalize market with parameters and metadata
const market = await KaminoMarket.load(
  connection,
  address("7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF") // main market address. Defaults to 'Main' market
);
console.log(market.reserves.map((reserve) => reserve.config.loanToValueRatio));

// 2. Refresh reserves
await market.loadReserves();

const usdcReserve = market.getReserve("USDC");
console.log(usdcReserve?.stats.totalDepositsWads.toString());

// Refresh all cached data
market.refreshAll();

const obligation = market.getObligationByWallet("WALLET_PK");
console.log(obligation.stats.borrowLimit);
```

### Perform lending action

```typescript
const kaminoAction = await KaminoAction.buildDepositTxns(
  kaminoMarket,
  amountBase,
  symbol,
  new VanillaObligation(PROGRAM_ID),
);

const env = await initEnv('mainnet-beta');
await sendTransactionFromAction(env, sendTransaction); // sendTransaction from wallet adapter or custom
```

### Getting a vanilla obligation for a user

```ts
const kaminoMarket = await KaminoMarket.load(env.provider.connection, marketAddress, DEFAULT_RECENT_SLOT_DURATION_MS, programId);

  const obligation = await kaminoMarket!.getUserVanillaObligation(user);

  // to check the reserve is used in the obligation
  const isReservePartOfObligation = kaminoMarket!.isReserveInObligation(obligation, reserve);
```

### Getting a list of user obligations for a specific reserve

```ts
const kaminoMarket = await KaminoMarket.load(env.provider.connection, marketAddress, DEFAULT_RECENT_SLOT_DURATION_MS, programId);

  const obligations = await kaminoMarket!.getAllUserObligationsForReserve(user, reserve);
```

### Getting a list of user obligations for a specific reserve with caching

1.   Fetch all user obligations, this should be cached as it takes longer to fetch

```ts
const kaminoMarket = await KaminoMarket.load(env.provider.connection, marketAddress, DEFAULT_RECENT_SLOT_DURATION_MS, programId); 

  const allUserObligations = await kaminoMarket!.getAllUserObligations(user);
```

```ts
allUserObligations.forEach(obligation  => {
    if (obligation !== null) {
      for (const deposits of obligation.deposits.keys()) {
        if (deposits.equals(reserve)) {
          finalObligations.push(obligation);
        }
      }
      for (const borrows of obligation.borrows.keys()) {
        if (borrows.equals(reserve)) {
          finalObligations.push(obligation);
        }
      }
    }
  });
```

## CLI

### Depositing

```sh
yarn cli deposit --url <RPC> --owner ./keypair.json --token USDH --amount 10
yarn cli deposit --url <RPC> --owner ./keypair.json --token SOL --amount 10
```

### Printing all lending markets

The following will **print all lending markets' raw account data JSONs**:

```sh
yarn cli print-all-lending-market-accounts --rpc <RPC>
```

The output is a stream of consecutive JSON documents, which makes it appropriate for further processing using `jq`. Use `yarn`'s `-s` option to skip the yarn version metadata from garbling the JSON output - e.g. the following will **print the autodeleverage enabled flag of every market, one per line**:

```sh
yarn -s cli print-all-lending-market-accounts --rpc <RPC> | jq '.autodeleverageEnabled'
```

### Printing all reserves

The following will **print all reserves' raw account data JSONs**:

```sh
yarn cli print-all-reserve-accounts --rpc <RPC>
```

The output is a stream of consecutive JSON documents, which makes it appropriate for further processing using `jq`. Use `yarn`'s `-s` option to skip the yarn version metadata from garbling the JSON output - e.g. the following will **print the last update slot of every reserve, one per line**:

```sh
yarn -s cli print-all-reserve-accounts --rpc <RPC> | jq '.lastUpdate.slot'
```

### Printing all obligations

The following will **print all obligations' raw account data JSONs**:

```sh
yarn cli print-all-obligation-accounts --rpc <RPC>
```

The output is a stream of consecutive JSON documents, which makes it appropriate for further processing using `jq`, with the following gotchas:

*   use `yarn`'s `-s` option to skip the yarn version metadata from garbling the JSON output,
*   use `jq`'s `--stream` mode to avoid buffering the entire output.

With this in mind, the following will **print the last update slot of every obligation, one per line**:

```sh
yarn -s cli print-all-obligation-accounts --rpc <RPC> | jq -cn --stream 'fromstream(1|truncate_stream(inputs)) | .lastUpdate.slot'
```

## Codegen

*   Copy the new `idl` from the kamino-lending program to `src/idl.json`
*   `yarn codegen`

Statistics

[month](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)

![Image 19](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/chevron-down.svg)

![Image 20](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/magnifier.svg)

*   [month](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [quarter](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [year](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)

*   [Q1 2026](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [March 2026](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [February 2026](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [January 2026](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)

*   [2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q4 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [December 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [November 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [October 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q3 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [September 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [August 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [July 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q2 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [June 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [May 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [April 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q1 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [March 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [February 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [January 2025](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)

*   [2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q4 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [December 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [November 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [October 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q3 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [September 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [August 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [July 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q2 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [June 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [May 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [April 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q1 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [March 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [February 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [January 2024](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)

*   [2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q4 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [December 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [November 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [October 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q3 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [September 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [August 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [July 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q2 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [June 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [May 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [April 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q1 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [March 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [February 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [January 2023](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)

*   [2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q4 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [December 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [November 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [October 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q3 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [September 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [August 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [July 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q2 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [June 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [May 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [April 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q1 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [March 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [February 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [January 2022](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)

*   [2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q4 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [December 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [November 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [October 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q3 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [September 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [August 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [July 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q2 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [June 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [May 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [April 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q1 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [March 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [February 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [January 2021](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)

*   [2020](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q4 2020](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [December 2020](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [November 2020](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [October 2020](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q3 2020](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [September 2020](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [August 2020](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [July 2020](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [Q2 2020](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)
*   [June 2020](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)

Requests 4 965

Bandwidth 15 MB

Top version - 5.10.2 4 621

[Full @kamino-finance/klend-sdk Download Stats](https://www.jsdelivr.com/package/npm/@kamino-finance/klend-sdk)

The 43992nd most popular on jsDelivr

[![Image 21](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/twitter-white.svg) Share](https://twitter.com/intent/tweet?text=%40kamino-finance%2Fklend-sdk%20is%20the%2043992nd%20most%20popular%20package%20on%20%40jsDelivr%20CDN%2C%20with%204%20965%20hits%20in%20the%20last%20month%3A%20https%3A%2F%2Fwww.jsdelivr.com%2Fpackage%2Fnpm%2F%40kamino-finance%2Fklend-sdk)

Keywords

solana

anchor

klend

kamino

Get a badge for your package

![Image 22](https://data.jsdelivr.com/v1/package/npm/@kamino-finance/klend-sdk/badge)![Image 23](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/copy-btn-black.svg)![Image 24](https://www.jsdelivr.com/assets/c84fc1badc58b6071e439e123685bdd99fc02601/img/icons/alternate-btn.svg)

Maintained by[jsDelivr team and contributors](https://www.jsdelivr.com/about#people)

Founded by[Dmitriy Akulov](https://dakulov.com/)

Sign up to our newsletter

Subscribe

© jsdelivr.com, 2012 - 2026

© jsdelivr.com, 2012 - 2026

*   [About](https://www.jsdelivr.com/about)
*   [Our History](https://www.jsdelivr.com/history)
*   [Our Sponsors](https://www.jsdelivr.com/sponsors)
*   [Custom OSS CDN](https://www.jsdelivr.com/oss-cdn)
*   [Status](https://status.jsdelivr.com/)
*   [Terms & Policies](https://www.jsdelivr.com/terms)
*   [d@jsdelivr.com](mailto:d@jsdelivr.com)

Convert from:

*   [GitHub](https://www.jsdelivr.com/github)
*   [Google Hosted Libraries](https://www.jsdelivr.com/google)
*   [unpkg](https://www.jsdelivr.com/unpkg)
*   [Skypack](https://www.jsdelivr.com/skypack)
*   [esm.sh](https://www.jsdelivr.com/esmsh)

From our Blog

[jsDelivr will continue to serve CocoaPods packages](https://www.jsdelivr.com/blog/jsdelivr-will-continue-to-serve-cocoapods-packages/)[News: Globalping grows and goes independent](https://www.jsdelivr.com/blog/news-globalping-grows-and-goes-independent/)[jsDelivr May outage postmortem](https://www.jsdelivr.com/blog/jsdelivr-may-outage-postmortem/)[Joining forces with Algolia for an even better npm search](https://www.jsdelivr.com/blog/joining-forces-with-algolia-for-an-even-better-npm-search/)[New Website, Improved API, and ESM Support](https://www.jsdelivr.com/blog/jsdelivr-2023-esm-website-api/)


---

## Source: market.ts (KaminoMarket — premières 400 lignes)

import {
  Address,
  address,
  Base58EncodedBytes,
  Commitment,
  GetAccountInfoApi,
  GetBalanceApi,
  getBase58Decoder,
  GetMinimumBalanceForRentExemptionApi,
  GetMultipleAccountsApi,
  GetProgramAccountsApi,
  GetProgramAccountsDatasizeFilter,
  GetProgramAccountsMemcmpFilter,
  GetSlotApi,
  GetTokenAccountBalanceApi,
  Rpc,
  Slot,
} from '@solana/kit';
import { KaminoObligation } from './obligation';
import { KaminoReserve, KaminoReserveRpcApi, ReserveWithAddress } from './reserve';
import { LendingMarket, Obligation, ReferrerTokenState, Reserve, UserMetadata } from '../@codegen/klend/accounts';
import {
  AllOracleAccounts,
  BORROWS_LIMIT,
  cacheOrGetPythPrices,
  cacheOrGetScopePrice,
  cacheOrGetSwitchboardPrice,
  CandidatePrice,
  DEFAULT_PUBLIC_KEY,
  DEPOSITS_LIMIT,
  getAllOracleAccounts,
  getProgramAccounts,
  getTokenOracleData,
  isNotNullPubkey,
  lendingMarketAuthPda,
  LendingObligation,
  LeverageObligation,
  MultiplyObligation,
  ObligationType,
  PythPrices,
  referrerTokenStatePda,
  setOrAppend,
  userMetadataPda,
  VanillaObligation,
} from '../utils';
import BN from 'bn.js';
import Decimal from 'decimal.js';
import { FarmState } from '@kamino-finance/farms-sdk';
import { PROGRAM_ID } from '../@codegen/klend/programId';
import { PROGRAM_ID as FARMS_PROGRAM_ID } from '@kamino-finance/farms-sdk/dist/@codegen/farms/programId';
import { Scope, U16_MAX } from '@kamino-finance/scope-sdk';
import { OraclePrices } from '@kamino-finance/scope-sdk/dist/@codegen/scope/accounts/OraclePrices';
import { Fraction } from './fraction';
import { batchFetch, chunks, KaminoPrices, MintToPriceMap } from '@kamino-finance/kliquidity-sdk';
import { parseTokenSymbol, parseZeroPaddedUtf8 } from './utils';
import { ObligationZP } from '../@codegen/klend/zero_padding';
import { checkDefined } from '../utils/validations';
import { Buffer } from 'buffer';
import { fetchKaminoCdnData } from '../utils/readCdnData';

export type KaminoMarketRpcApi = GetAccountInfoApi &
  GetMultipleAccountsApi &
  GetProgramAccountsApi &
  GetSlotApi &
  GetMinimumBalanceForRentExemptionApi &
  GetTokenAccountBalanceApi &
  GetBalanceApi;

const base58Decoder = getBase58Decoder();

export interface ReserveRewardInfo {
  rewardsPerSecond: Decimal; // not lamport
  rewardsRemaining: Decimal; // not lamport
  rewardApr: Decimal;
  rewardMint: Address;
  totalInvestmentUsd: Decimal;
  rewardPrice: number;
}

export class KaminoMarket {
  private readonly rpc: Rpc; readonly address: Address; state: LendingMarket; reserves: Map; reservesActive: Map; readonly programId: Address; readonly farmsProgramId: Address; private readonly recentSlotDurationMs: number; // scope feeds used by all market reserves readonly scopeFeeds: Set; private constructor( rpc: Rpc, state: LendingMarket, marketAddress: Address, reserves: Map, recentSlotDurationMs: number, programId: Address = PROGRAM_ID, farmsProgramId: Address = FARMS_PROGRAM_ID ) { if (recentSlotDurationMs <= 0) { throw new Error('Recent slot duration cannot be 0'); } this.address = marketAddress; this.rpc = rpc; this.state = state; this.reserves = reserves; this.reservesActive = getReservesActive(this.reserves); this.programId = programId; this.farmsProgramId = farmsProgramId; this.recentSlotDurationMs = recentSlotDurationMs; this.scopeFeeds = new Set( Array.from(this.reserves.values()) .filter((r) => isNotNullPubkey(r.state.config.tokenInfo.scopeConfiguration.priceFeed)) .map((r) => r.state.config.tokenInfo.scopeConfiguration.priceFeed) ); } /** * TESTING ONLY! * * Used to create mock markets for testing */ static createMarket( rpc: Rpc, state: LendingMarket, marketAddress: Address, reserves: Map, recentSlotDurationMs: number, programId: Address = PROGRAM_ID ) { return new KaminoMarket(rpc, state, marketAddress, reserves, recentSlotDurationMs, programId); } /** * Load a new market with all of its associated reserves * @param rpc * @param marketAddress * @param recentSlotDurationMs * @param programId * @param withReserves */ static async load( rpc: Rpc, marketAddress: Address, recentSlotDurationMs: number, programId: Address = PROGRAM_ID, withReserves: boolean = true, farmsProgramId: Address = FARMS_PROGRAM_ID ) { const market = await LendingMarket.fetch(rpc, marketAddress, programId); if (market === null) { return null; } const reserves = withReserves ? await getReservesForMarket(marketAddress, rpc, programId, recentSlotDurationMs) : new Map(); return new KaminoMarket(rpc, market, marketAddress, reserves, recentSlotDurationMs, programId, farmsProgramId); } static loadWithReserves( connection: Rpc, market: LendingMarket, reserves: Map, marketAddress: Address, recentSlotDurationMs: number, programId: Address = PROGRAM_ID, farmsProgramId: Address = FARMS_PROGRAM_ID ) { return new KaminoMarket( connection, market, marketAddress, reserves, recentSlotDurationMs, programId, farmsProgramId ); } static async loadMultiple( connection: Rpc, markets: Address[], recentSlotDurationMs: number, programId: Address = PROGRAM_ID, withReserves: boolean = true, oracleAccounts?: AllOracleAccounts, farmsProgramId: Address = FARMS_PROGRAM_ID ) { const marketStates = await batchFetch(markets, (market) => LendingMarket.fetchMultiple(connection, market, programId) ); const kaminoMarkets = new Map(); for (let i = 0; i < markets.length; i++) { const market = marketStates[i]; const marketAddress = markets[i]; if (market === null) { throw Error(`Could not fetch LendingMarket account state for market ${marketAddress}`); } const marketReserves = withReserves ? await getReservesForMarket(marketAddress, connection, programId, recentSlotDurationMs, oracleAccounts) : new Map(); kaminoMarkets.set( marketAddress, new KaminoMarket( connection, market, marketAddress, marketReserves, recentSlotDurationMs, programId, farmsProgramId ) ); } return kaminoMarkets; } static async loadMultipleWithReserves( connection: Rpc, markets: Address[], reserves: Map>, recentSlotDurationMs: number, programId: Address = PROGRAM_ID, farmsProgramId: Address = FARMS_PROGRAM_ID ) { const marketStates = await batchFetch(markets, (market) => LendingMarket.fetchMultiple(connection, market, programId) ); const kaminoMarkets = new Map(); for (let i = 0; i < markets.length; i++) { const market = marketStates[i]; const marketAddress = markets[i]; if (market === null) { throw Error(`Could not fetch LendingMarket account state for market ${marketAddress}`); } const marketReserves = reserves.get(marketAddress); if (!marketReserves) { throw Error( `Could not get reserves for market ${marketAddress} from the reserves map argument supplied to this method` ); } kaminoMarkets.set( marketAddress, new KaminoMarket( connection, market, marketAddress, marketReserves, recentSlotDurationMs, programId, farmsProgramId ) ); } return kaminoMarkets; } async reload(): Promise { const market = await LendingMarket.fetch(this.rpc, this.getAddress(), this.programId); if (market === null) { return; } this.state = market; this.reserves = await getReservesForMarket(this.getAddress(), this.rpc, this.programId, this.recentSlotDurationMs); this.reservesActive = getReservesActive(this.reserves); } async reloadSingleReserve(reservePk: Address, reserveData?: Reserve): Promise { const reserve = await getSingleReserve(reservePk, this.rpc, this.recentSlotDurationMs, reserveData); this.reserves.set(reservePk, reserve); this.reservesActive.set(reservePk, reserve); } /** * Get the address of this market * @return market address public key */ getAddress(): Address { return this.address; } /** * Get a list of reserves for this market */ getReserves(): Array { return [...this.reserves.values()]; } getElevationGroup(elevationGroup: number) { return this.state.elevationGroups[elevationGroup - 1]; } /** * Returns this market's elevation group of the given ID, or `null` for the default group `0`, or throws an error * (including the given description) if the requested group does not exist. */ getExistingElevationGroup( elevationGroupId: number, description: string = 'Requested' ): ElevationGroupDescription | null { if (elevationGroupId === 0) { return null; } return checkDefined( this.getMarketElevationGroupDescriptions().find((candidate) => candidate.elevationGroup === elevationGroupId), `${description} elevation group ${elevationGroupId} not found` ); } getMinNetValueObligation(): Decimal { return new Fraction(this.state.minNetValueInObligationSf).toDecimal(); } /** * Get the authority PDA of this market * @return market authority public key */ async getLendingMarketAuthority(): Promise { return (await lendingMarketAuthPda(this.getAddress(), this.programId))[0]; } getName(): string { return parseZeroPaddedUtf8(this.state.name); } async getObligationDepositByWallet(owner: Address, mint: Address, obligationType: ObligationType): Promise { const obligation = await this.getObligationByWallet(owner, obligationType); return obligation?.getDepositByMint(mint)?.amount ?? new Decimal(0); } async getObligationBorrowByWallet(owner: Address, mint: Address, obligationType: ObligationType): Promise { const obligation = await this.getObligationByWallet(owner, obligationType); return obligation?.getBorrowByMint(mint)?.amount ?? new Decimal(0); } getTotalDepositTVL(): Decimal { let tvl = new Decimal(0); for (const reserve of this.reserves.values()) { tvl = tvl.add(reserve.getDepositTvl()); } return tvl; } getTotalBorrowTVL(): Decimal { let tvl = new Decimal(0); for (const reserve of this.reserves.values()) { tvl = tvl.add(reserve.getBorrowTvl()); } return tvl; } getMaxLeverageForPair(collTokenMint: Address, debtTokenMint: Address): number { const { maxLtv: maxCollateralLtv, borrowFactor } = this.getMaxAndLiquidationLtvAndBorrowFactorForPair( collTokenMint, debtTokenMint ); const maxLeverage = // const ltv = (coll * ltv_factor) / (debt * borrow_factor); 1 / (1 - (maxCollateralLtv * 100) / (borrowFactor * 100)); return maxLeverage; } getCommonElevationGroupsForPair(collReserve: KaminoReserve, debtReserve: KaminoReserve): number[] { const groupsColl = new Set(collReserve.state.config.elevationGroups); const groupsDebt = new Set(debtReserve.state.config.elevationGroups); return [...groupsColl].filter( (item) => groupsDebt.has(item) && item !== 0 && this.state.elevationGroups[item - 1].allowNewLoans !== 0 && collReserve.state.config.borrowLimitAgainstThisCollateralInElevationGroup[item - 1].gt(new BN(0)) && this.state.elevationGroups[item - 1].debtReserve === debtReserve.address ); } getMaxAndLiquidationLtvAndBorrowFactorForPair( collTokenMint: Address, debtTokenMint: Address ): { maxLtv: number; liquidationLtv: number; borrowFactor: number } { const collReserve: KaminoReserve | undefined = this.getReserveByMint(collTokenMint); const debtReserve: KaminoReserve | undefined = this.getReserveByMint(debtTokenMint); if (!collReserve || !debtReserve) { throw Error('Could not find one of the reserves.'); } const commonElevationGroups = this.getCommonElevationGroupsForPair(collReserve, debtReserve); // Ltv factor for coll token const maxCollateralLtv = commonElevationGroups.length === 0 ? collReserve.state.config.loanToValuePct : this.state.elevationGroups .filter((e) => commonElevationGroups.includes(e.id)) .reduce((acc, elem) => Math.max(acc, elem.ltvPct), 0); const liquidationLtv = commonElevationGroups.length === 0 ? collReserve.state.config.liquidationThresholdPct : this.state.elevationGroups .filter((e) => commonElevationGroups.includes(e.id)) .reduce((acc, elem) => Math.max(acc, elem.liquidationThresholdPct), 0); const borrowFactor = commonElevationGroups.length === 0 ? debtReserve?.state.config.borrowFactorPct.toNumber() / 100 : 1; return { maxLtv: maxCollateralLtv / 100, liquidationLtv: liquidationLtv / 100, borrowFactor }; } async getTotalProductTvl( productType: ObligationType ): Promise<{ tvl: Decimal; borrows: Decimal; deposits: Decimal; avgLeverage: Decimal }> { let obligations = (await this.getAllObligationsForMarket(productType.toArgs().tag)).filter( (obligation) => obligation.refreshedStats.userTotalBorrow.gt(0) || obligation.refreshedStats.userTotalDeposit.gt(0) ); switch (productType.toArgs().tag) { case VanillaObligation.tag: { break; } case LendingObligation.tag: { const mint = productType.toArgs().seed1; obligations = obligations.filter((obligation) => obligation.getDepositByMint(mint) !== undefined); break; } case MultiplyObligation.tag: case LeverageObligation.tag: { const collMint = productType.toArgs().seed1; const debtMint = productType.toArgs().seed2; obligations = obligations.filter( (obligation) => obligation.getDepositByMint(collMint) !== undefined && obligation.getBorrowByMint(debtMint) !== undefined ); break; } default: throw new Error('Invalid obligation type'); } const deposits = obligations.reduce( (acc, obligation) => acc.plus(obligation.refreshedStats.userTotalDeposit), new Decimal(0) ); const borrows = obligations.reduce( (acc, obligation) => acc.plus(obligation.refreshedStats.userTotalBorrow), new Decimal(0) ); const avgLeverage = obligations.reduce( (acc, obligations) => acc.plus(obligations.refreshedStats.leverage), new Decimal(0) ); return { tvl: deposits.sub(borrows), deposits, borrows, avgLeverage: avgLeverage.div(obligations.length) }; } /** * * @returns Number of active obligations in the market */ async getNumberOfObligations() { return (await this.getAllObligationsForMarket()) .filter( (obligation) => obligation.refreshedStats.userTotalBorrow.gt(0) || obligation.refreshedStats.userTotalDeposit.gt(0) ) .reduce((acc, _obligation) => acc + 1, 0); } async getObligationByWallet(Address: Address, obligationType: ObligationType): Promise { const { address } = this; if (!address) { throw Error('Market must be initialized to call initialize.'); } const obligationAddress = await obligationType.toPda(this.getAddress(), Address); return KaminoObligation.load(this, obligationAddress); } /** * @returns The max borrowable amount for leverage positions */ getMaxLeverageBorrowableAmount( collReserve: KaminoReserve, debtReserve: KaminoReserve, slot: Slot, requestElevationGroup: boolean, obligation?: KaminoObligation ): Decimal { return obligation ? obligation.getMaxBorrowAmount(this, debtReserve.getLiquidityMint(), slot, requestElevationGroup) : debtReserve.getMaxBorrowAmountWithCollReserve(this, collReserve); } async loadReserves(oracleAccounts?: AllOracleAccounts) { const addresses = [...this.reserves.keys()]; if (addresses.length === 0) { return; } const reserveAccounts = await this.rpc .getMultipleAccounts(addresses, { commitment: 'processed', encoding: 'base64' }) .send(); const deserializedReserves: ReserveWithAddress[] = reserveAccounts.value.map((reserve, i) => { if (reserve === null) { // maybe reuse old here throw new Error(`Reserve account ${addresses[i]} was not found`); } const reserveAccount = Reserve.decode(Buffer.from(reserve.data[0], 'base64')); if (!reserveAccount) { throw Error(`Could not parse reserve ${addresses[i]}`); } return { address: addresses[i], state: reserveAccount, }; }); const [reservesAndOracles, cdnResourcesData] = await Promise.all([ getTokenOracleData(this.getRpc(), deserializedReserves, oracleAccounts), fetchKaminoCdnData(), ]); const kaminoReserves = new Map(); reservesAndOracles.forEach(([{ address: reserveAddress, state: reserve }, oracle]) => { if (!oracle) { throw Error( `Could not find oracle for ${parseTokenSymbol( reserve.config.tokenInfo.name )} (${reserveAddress}) reserve in market ${reserve.lendingMarket}` ); } const kaminoReserve = KaminoReserve.initialize( reserveAddress, reserve, oracle, this.rpc, this.recentSlotDurationMs, cdnResourcesData ); kaminoReserves.set(kaminoReserve.address, kaminoReserve); }); this.reserves = kaminoReserves; this.reservesActive = getReservesActive(this.reserves); } async refreshAll() { const promises = [this.getReserves().every((reserve) => reserve.stats) ? this.loadReserves() : null].filter( (x) => x ); await Promise.all(promises); this.reservesActive = getReservesActive(this.reserves); } getReserveByAddress(address: Address) { return this.reserves.get(address); } /** * Returns this market's reserve of the given address, or throws an error (including the given description) if such * reserve does not exist. */ getExistingReserveByAddress(address: Address, description: string = 'Requested'): KaminoReserve { return checkDefined(this.getReserveByAddress(address), `${description} reserve ${address} not found`); } getReserveByMint(address: Address): KaminoReserve | undefined { for (const reserve of this.reserves.values()) { if (reserve.getLiquidityMint() === address) { return reserve; } } return undefined; } /** * Returns this market's reserve of the given mint address, or throws an error (including the given description) if * such reserve does not exist. */ getExistingReserveByMint(address: Address, description: string = 'Requested'): KaminoReserve { return checkDefined(this.getReserveByMint(address), `${description} reserve with mint ${address} not found`); } getReserveBySymbol(symbol: string) { for (const reserve of this.reserves.values()) { if (reserve.symbol === symbol) { return reserve; } } return undefined; } /** * Returns this market's reserve of the given symbol, or throws an error (including the given description) if * such reserve does not exist. */ getExistingReserveBySymbol(symbol: string, description: string = 'Requested'): KaminoReserve { return checkDefined(this.getReserveBySymbol(symbol), `${description} reserve with symbol ${symbol} not found`); } getReserveMintBySymbol(symbol: string) { return this.getReserveBySymbol(symbol)?.getLiquidityMint(); } async getReserveFarmInfo( mint: Address, getRewardPrice: (mint: Address) => Promise ): Promise<{ borrowingRewards: ReserveRewardInfo; depositingRewards: ReserveRewardInfo }> { const { address } = this; if (!address) { throw Error('Market must be initialized to call initialize.'); } if (!this.getReserves().every((reserve) => reserve.stats)) { await this.loadReserves(); } // Find the reserve const kaminoReserve = this.getReserveByMint(mint); if (!kaminoReserve) { throw Error(`Could not find reserve. ${mint}`); } const totalDepositAmount = lamportsToNumberDecimal( kaminoReserve.getLiquidityAvailableAmount(), kaminoReserve.stats.decimals ); const totalBorrowAmount = lamportsToNumberDecimal(kaminoReserve.getBorrowedAmount(), kaminoReserve.stats.decimals); const collateralFarmAddress = kaminoReserve.state.farmCollateral; const debtFarmAddress = kaminoReserve.state.farmDebt; const result = { borrowingRewards: { rewardsPerSecond: new Decimal(0), rewardsRemaining: new Decimal(0), rewardApr: new Decimal(0), rewardMint: DEFAULT_PUBLIC_KEY, totalInvestmentUsd: new Decimal(0), rewardPrice: 0, }, depositingRewards: { rewardsPerSecond: new Decimal(0), rewardsRemaining: new Decimal(0), rewardApr: new Decimal(0), rewardMint: DEFAULT_PUBLIC_KEY, totalInvestmentUsd: new Decimal(0), rewardPrice: 0, }, }; if (isNotNullPubkey(collateralFarmAddress)) { result.depositingRewards = await this.getRewardInfoForFarm( collateralFarmAddress, totalDepositAmount, getRewardPrice ); } if (isNotNullPubkey(debtFarmAddress)) { result.borrowingRewards = await this.getRewardInfoForFarm(debtFarmAddress, totalBorrowAmount, getRewardPrice); } return result; } async getRewardInfoForFarm( farmAddress: Address, totalInvestmentUsd: Decimal, getRewardPrice: (mint: Address) => Promise ): Promise { const farmState = await FarmState.fetch(this.getRpc(), farmAddress, this.farmsProgramId); if (!farmState) { throw Error(`Could not parse farm state. ${farmAddress}`); } const { token, rewardsAvailable, rewardScheduleCurve } = farmState.rewardInfos[0]; // TODO: marius fix const rewardPerSecondLamports = rewardScheduleCurve.points[0].rewardPerTimeUnit.toNumber(); const { mint, decimals: rewardDecimals } = token; const rewardPriceUsd = await getRewardPrice(mint); const rewardApr = this.calculateRewardAPR( rewardPerSecondLamports, rewardPriceUsd, totalInvestmentUsd, rewardDecimals.toNumber() ); return { rewardsPerSecond: new Decimal(rewardPerSecondLamports).dividedBy(10 ** rewardDecimals.toNumber()), rewardsRemaining: new Decimal(rewardsAvailable.toNumber()).dividedBy(10 ** rewardDecimals.toNumber()), rewardApr: rewardsAvailable.toNumber() > 0 ? rewardApr : new Decimal(0), rewardMint: mint, totalInvestmentUsd, rewardPrice: rewardPriceUsd, }; } calculateRewardAPR( rewardPerSecondLamports: number, rewardPriceUsd: number, totalInvestmentUsd: Decimal, rewardDecimals: number ): Decimal { const rewardsPerYear = new Decimal(rewardPerSecondLamports) .dividedBy(10 ** rewardDecimals) .times(365 * 24 * 60 * 60) .times(rewardPriceUsd); return rewardsPerYear.dividedBy(totalInvestmentUsd); } /** * Get all obligations for lending market, optionally filter by obligation tag * This function will likely require an RPC capable of returning more than the default 100k rows in a single scan * * @param tag */ async getAllObligationsForMarket(tag?: number): Promise { const filters: (GetProgramAccountsDatasizeFilter | GetProgramAccountsMemcmpFilter)[] = [ { dataSize: BigInt(Obligation.layout.span + 8), }, { memcmp: { offset: 32n, bytes: this.address.toString() as Base58EncodedBytes, encoding: 'base58', }, }, ]; if (tag !== undefined) { filters.push({ memcmp: { offset: 8n, bytes: base58Decoder.decode(new BN(tag).toBuffer()) as Base58EncodedBytes, encoding: 'base58', }, }); } const collateralExchangeRates = new Map(); const cumulativeBorrowRates = new Map(); const [slot, obligations] = await Promise.all([ this.rpc.getSlot().send(), getProgramAccounts( this.rpc, this.programId, ObligationZP.layout.span + 8, filters, { offset: 0, length: ObligationZP.layout.span + 8 } // truncate the padding ), ]); return obligations.map((obligation) => { if (obligation.data === null) { throw new Error('Invalid account'); } const obligationAccount = ObligationZP.decode(obligation.data); if (!obligationAccount) { throw Error('Could not parse obligation.'); } KaminoObligation.addRatesForObligation( this, obligationAccount, collateralExchangeRates, cumulativeBorrowRates, slot ); return new KaminoObligation( this, obligation.address, obligationAccount, collateralExchangeRates, cumulativeBorrowRates ); }); } /** * Get all obligations for lending market from an async generator filled with batches of 100 obligations each * @param tag * @example * const obligationsGenerator = market.batchGetAllObligationsForMarket(); * for await (const obligations of obligationsGenerator) { * console.log('got a batch of # obligations:', obligations.length); * } */ async *batchGetAllObligationsForMarket(tag?: number): AsyncGenerator { const filters: (GetProgramAccountsDatasizeFilter | GetProgramAccountsMemcmpFilter)[] = [ { dataSize: BigInt(Obligation.layout.span + 8), }, { memcmp: { offset: 32n, bytes: this.address.toString() as Base58EncodedBytes, encoding: 'base58', }, }, ]; if (tag !== undefined) { filters.push({ memcmp: { offset: 8n, bytes: base58Decoder.decode(new BN(tag).toBuffer()) as Base58EncodedBytes, encoding: 'base58', }, }); } const collateralExchangeRates = new Map(); const cumulativeBorrowRates = new Map(); const [obligationPubkeys, slot] = await Promise.all([ this.rpc .getProgramAccounts(this.programId, { filters, encoding: 'base64', dataSlice: { offset: 0, length: 0 }, }) .send(), this.rpc.getSlot().send(), ]); for (const batch of chunks( obligationPubkeys.map((x) => x.pubkey), 100 )) { const obligationAccounts = await this.rpc.getMultipleAccounts(batch, { encoding: 'base64' }).send(); const obligationsBatch: KaminoObligation[] = []; for (let i = 0; i < obligationAccounts.value.length; i++) { const obligation = obligationAccounts.value[i]; const pubkey = batch[i]; if (obligation === null) { continue; } const obligationAccount = Obligation.decode(Buffer.from(obligation.data[0], 'base64')); if (!obligationAccount) { throw Error(`Could not decode obligation ${pubkey.toString()}`); } KaminoObligation.addRatesForObligation( this, obligationAccount, collateralExchangeRates, cumulativeBorrowRates, slot ); obligationsBatch.push( new KaminoObligation(this, pubkey, obligationAccount, collateralExchangeRates, cumulativeBorrowRates) ); } yield obligationsBatch; } } async getAllObligationsByTag(tag: number, market: Address) { const [slot, obligations] = await Promise.all([ this.rpc.getSlot().send(), this.rpc .getProgramAccounts(this.programId, { filters: [ { dataSize: BigInt(Obligation.layout.span + 8), }, { memcmp: { offset: 8n, bytes: base58Decoder.decode(new BN(tag).toBuffer()) as Base58EncodedBytes, encoding: 'base58', }, }, { memcmp: { offset: 32n, bytes: market.toString() as Base58EncodedBytes, encoding: 'base58', }, }, ], encoding: 'base64', }) .send(), ]); const collateralExchangeRates = new Map(); const cumulativeBorrowRates = new Map(); return obligations.map((obligation) => { if (obligation.account === null) { throw new Error('Invalid account'); } if (obligation.account.owner !== this.programId) { throw new Error("account doesn't belong to this program"); } const obligationAccount = Obligation.decode(Buffer.from(obligation.account.data[0], 'base64')); if (!obligationAccount) { throw Error('Could not parse obligation.'); } KaminoObligation.addRatesForObligation( this, obligationAccount, collateralExchangeRates, cumulativeBorrowRates, slot ); return new KaminoObligation( this, obligation.pubkey, obligationAccount, collateralExchangeRates, cumulativeBorrowRates ); }); } /** * Retrieves all obligations that have deposited into the specified reserve. * * Iterates through all possible deposit slots up to DEPOSITS_LIMIT, applying filters to fetch obligations * from the program accounts where the deposited reserve matches the provided address. For each matching * obligation, it decodes the account data, validates ownership, and constructs KaminoObligation instances * with calculated rates. * * @param {Address} reserve - The address of the reserve to filter deposited obligations by. * @returns {Promise} A promise that resolves to an array of KaminoObligation objects representing all obligations that have deposited into the specified reserve. * @throws {Error} If an account is invalid or does not belong to this program, or if obligation parsing fails. */ async getAllObligationsByDepositedReserve(reserve: Address) { const finalObligations: KaminoObligation[] = []; for (let i = 0; i < DEPOSITS_LIMIT; i++) { const [slot, obligations] = await Promise.all([ this.rpc.getSlot().send(), this.rpc .getProgramAccounts(this.programId, { filters: [ { dataSize: BigInt(Obligation.layout.span + 8), }, { memcmp: { offset: 96n + 136n * BigInt(i), // the offset for the borrows array in the obligation account bytes: reserve.toString() as Base58EncodedBytes, encoding: 'base58', }, }, { memcmp: { offset: 32n, bytes: this.address.toString() as Base58EncodedBytes, encoding: 'base58', }, }, ], encoding: 'base64', }) .send(), ]); const collateralExchangeRates = new Map(); const cumulativeBorrowRates = new Map(); const obligationsBatch = obligations.map((obligation) => { if (obligation.account === null) { throw new Error('Invalid account'); } if (obligation.account.owner !== this.programId) { throw new Error("account doesn't belong to this program"); } const obligationAccount = Obligation.decode(Buffer.from(obligation.account.data[0], 'base64')); if (!obligationAccount) { throw Error('Could not parse obligation.'); } KaminoObligation.addRatesForObligation( this, obligationAccount, collateralExchangeRates, cumulativeBorrowRates, slot ); return new KaminoObligation( this, obligation.pubkey, obligationAccount, collateralExchangeRates, cumulativeBorrowRates ); }); finalObligations.push(...obligationsBatch); } return finalObligations; } /** * Retrieves all obligations that have borrowed from the specified reserve. * * Iterates through all possible borrow slots up to BORROWS_LIMIT, applying filters to fetch obligations * from the program accounts where the borrowed reserve matches the provided address. For each matching * obligation, it decodes the account data, validates ownership, and constructs KaminoObligation instances * with calculated rates. * * @param {Address} reserve - The address of the reserve to filter borrowed obligations by. * @returns {Promise} A promise that resolves to an array of KaminoObligation objects * representing all obligations that have borrowed from the specified reserve. * @throws {Error} If an account is invalid or does not belong to this program, or if obligation parsing fails. */ async getAllObligationsByBorrowedReserve(reserve: Address) { const finalObligations: KaminoObligation[] = []; for (let i = 0; i < BORROWS_LIMIT; i++) { const [slot, obligations] = await Promise.all([ this.rpc.getSlot().send(), this.rpc .getProgramAccounts(this.programId, { filters: [ { dataSize: BigInt(Obligation.layout.span + 8), }, { memcmp: { offset: 96n + 136n * 8n + 24n + 200n * BigInt(i), // the offset for the borrows array in the obligation account bytes: reserve.toString() as Base58EncodedBytes, encoding: 'base58', }, }, { memcmp: { offset: 32n, // lendingMarket address bytes: this.address.toString() as Base58EncodedBytes, encoding: 'base58', }, }, ], encoding: 'base64', }) .send(), ]); const collateralExchangeRates = new Map(); const cumulativeBorrowRates = new Map(); const obligationsBatch = obligations.map((obligation) => { if (obligation.account === null) { throw new Error('Invalid account'); } if (obligation.account.owner !== this.programId) { throw new Error("account doesn't belong to this program"); } const obligationAccount = Obligation.decode(Buffer.from(obligation.account.data[0], 'base64')); if (!obligationAccount) { throw Error('Could not parse obligation.'); } KaminoObligation.addRatesForObligation( this, obligationAccount, collateralExchangeRates, cumulativeBorrowRates, slot ); return new KaminoObligation( this, obligation.pubkey, obligationAccount, collateralExchangeRates, cumulativeBorrowRates ); }); finalObligations.push(...obligationsBatch); } return finalObligations; } async getAllUserObligations( user: Address, commitment: Commitment = 'processed', slot?: bigint ): Promise { const [currentSlot, obligations] = await Promise.all([ slot !== undefined ? Promise.resolve(slot) : this.rpc.getSlot().send(), this.rpc .getProgramAccounts(this.programId, { filters: [ { dataSize: BigInt(Obligation.layout.span + 8), }, { memcmp: { offset: 0n, bytes: base58Decoder.decode(Obligation.discriminator) as Base58EncodedBytes, encoding: 'base58', }, }, { memcmp: { offset: 64n, bytes: user.toString() as Base58EncodedBytes, encoding: 'base58', }, }, { memcmp: { offset: 32n, bytes: this.address.toString() as Base58EncodedBytes, encoding: 'base58', }, }, ], encoding: 'base64', commitment, }) .send(), ]); const collateralExchangeRates = new Map(); const cumulativeBorrowRates = new Map(); return obligations.map((obligation) => { if (obligation.account.owner !== this.programId) { throw new Error("account doesn't belong to this program"); } const obligationAccount = Obligation.decode(Buffer.from(obligation.account.data[0], 'base64')); if (!obligationAccount) { throw Error('Could not parse obligation.'); } KaminoObligation.addRatesForObligation( this, obligationAccount, collateralExchangeRates, cumulativeBorrowRates, currentSlot ); return new KaminoObligation( this, obligation.pubkey, obligationAccount, collateralExchangeRates, cumulativeBorrowRates ); }); } async getAllUserObligationsForReserve(user: Address, reserve: Address): Promise { const obligationAddresses: Address[] = []; obligationAddresses.push(await new VanillaObligation(this.programId).toPda(this.getAddress(), user)); const targetReserve = new Map(Array.from(this.reserves.entries())).get(reserve); if (!targetReserve) { throw Error(`Could not find reserve ${reserve}`); } for (const [key, kaminoReserve] of this.reserves) { if (targetReserve.address === key) { // skip target reserve continue; } obligationAddresses.push( await new MultiplyObligation( targetReserve.getLiquidityMint(), kaminoReserve.getLiquidityMint(), this.programId ).toPda(this.getAddress(), user) ); obligationAddresses.push( await new MultiplyObligation( kaminoReserve.getLiquidityMint(), targetReserve.getLiquidityMint(), this.programId ).toPda(this.getAddress(), user) ); obligationAddresses.push( await new LeverageObligation( targetReserve.getLiquidityMint(), kaminoReserve.getLiquidityMint(), this.programId ).toPda(this.getAddress(), user) ); obligationAddresses.push( await new LeverageObligation( kaminoReserve.getLiquidityMint(), targetReserve.getLiquidityMint(), this.programId ).toPda(this.getAddress(), user) ); } const batchSize = 100; const finalObligations: KaminoObligation[] = []; for (let batchStart = 0; batchStart < obligationAddresses.length; batchStart += batchSize) { const obligations = await this.getMultipleObligationsByAddress( obligationAddresses.slice(batchStart, batchStart + batchSize) ); obligations.forEach((obligation) => { if (obligation !== null) { for (const deposits of obligation.deposits.keys()) { if (deposits === reserve) { finalObligations.push(obligation); } } for (const borrows of obligation.borrows.keys()) { if (borrows === reserve) { finalObligations.push(obligation); } } } }); } return finalObligations; } async getUserVanillaObligation(user: Address): Promise { const vanillaObligationAddress = await new VanillaObligation(this.programId).toPda(this.getAddress(), user); const obligation = await this.getObligationByAddress(vanillaObligationAddress); if (!obligation) { throw new Error(`Could not find vanilla obligation ${vanillaObligationAddress}`); } return obligation; } isReserveInObligation(obligation: KaminoObligation, reserve: Address): boolean { for (const deposits of obligation.deposits.keys()) { if (deposits === reserve) { return true; } } for (const borrows of obligation.borrows.keys()) { if (borrows === reserve) { return true; } } return false; } async getUserObligationsByTag(tag: number, user: Address): Promise { const [currentSlot, obligations] = await Promise.all([ this.rpc.getSlot().send(), this.rpc .getProgramAccounts(this.programId, { filters: [ { dataSize: BigInt(Obligation.layout.span + 8), }, { memcmp: { offset: 8n, bytes: base58Decoder.decode(new BN(tag).toBuffer()) as Base58EncodedBytes, encoding: 'base58', }, }, { memcmp: { offset: 32n, bytes: this.address.toString() as Base58EncodedBytes, encoding: 'base58', }, }, { memcmp: { offset: 64n, bytes: user.toString() as Base58EncodedBytes, encoding: 'base58', }, }, ], encoding: 'base64', }) .send(), ]); const collateralExchangeRates = new Map(); const cumulativeBorrowRates = new Map(); return obligations.map((obligation) => { if (obligation.account.owner !== this.programId) { throw new Error("account doesn't belong to this program"); } const obligationAccount = Obligation.decode(Buffer.from(obligation.account.data[0], 'base64')); if (!obligationAccount) { throw Error('Could not parse obligation.'); } KaminoObligation.addRatesForObligation( this, obligationAccount, collateralExchangeRates, cumulativeBorrowRates, currentSlot ); return new KaminoObligation( this, obligation.pubkey, obligationAccount, collateralExchangeRates, cumulativeBorrowRates ); }); } async getObligationByAddress(address: Address) { if (!this.getReserves().every((reserve) => reserve.stats)) { await this.loadReserves(); } return KaminoObligation.load(this, address); } async getMultipleObligationsByAddress(addresses: Address[]) { return KaminoObligation.loadAll(this, addresses); } /** * Get the user metadata PDA and fetch and return the user metadata state if it exists * @return [address, userMetadataState] - The address of the user metadata PDA and the user metadata state, or null if it doesn't exist */ async getUserMetadata(user: Address): Promise<[Address, UserMetadata | null]> { const [address, _bump] = await userMetadataPda(user, this.programId); const userMetadata = await UserMetadata.fetch(this.rpc, address, this.programId); return [address, userMetadata]; } async getReferrerTokenStateForReserve( referrer: Address, reserve: Address ): Promise<[Address, ReferrerTokenState | null]> { const address = await referrerTokenStatePda(referrer, reserve, this.programId); const referrerTokenState = await ReferrerTokenState.fetch(this.rpc, address, this.programId); return [address, referrerTokenState]; } async getAllReferrerTokenStates(referrer: Address) { const referrerTokenStates = await this.rpc .getProgramAccounts(this.programId, { filters: [ { dataSize: BigInt(ReferrerTokenState.layout.span + 8), }, { memcmp: { offset: 8n, bytes: referrer.toString() as Base58EncodedBytes, encoding: 'base58', }, }, ], encoding: 'base64', }) .send(); const referrerTokenStatesForMints = new Map(); referrerTokenStates.forEach((referrerTokenState) => { if (referrerTokenState.account === null) { throw new Error('Invalid account'); } if (referrerTokenState.account.owner !== this.programId) { throw new Error("account doesn't belong to this program"); } const referrerTokenStateDecoded = ReferrerTokenState.decode( Buffer.from(referrerTokenState.account.data[0], 'base64') ); if (!referrerTokenStateDecoded) { throw Error('Could not parse obligation.'); } referrerTokenStatesForMints.set(referrerTokenStateDecoded.mint, referrerTokenStateDecoded); }); return referrerTokenStatesForMints; } async getAllReferrerFeesUnclaimed(referrer: Address) { const referrerTokenStatesForMints = await this.getAllReferrerTokenStates(referrer); const referrerFeesUnclaimedForMints = new Map(); for (const mint of referrerTokenStatesForMints.keys()) { referrerFeesUnclaimedForMints.set( mint, new Fraction(referrerTokenStatesForMints.get(mint)!.amountUnclaimedSf).toDecimal() ); } return referrerFeesUnclaimedForMints; } async getReferrerFeesUnclaimedForReserve(referrer: Address, reserve: KaminoReserve): Promise { const [, referrerTokenState] = await this.getReferrerTokenStateForReserve(referrer, reserve.address); return referrerTokenState ? new Fraction(referrerTokenState.amountUnclaimedSf).toDecimal() : new Decimal(0); } async getReferrerFeesCumulativeForReserve(referrer: Address, reserve: KaminoReserve): Promise { const [, referrerTokenState] = await this.getReferrerTokenStateForReserve(referrer, reserve.address); return referrerTokenState ? new Fraction(referrerTokenState.amountCumulativeSf).toDecimal() : new Decimal(0); } async getAllReferrerFeesCumulative(referrer: Address) { const referrerTokenStatesForMints = await this.getAllReferrerTokenStates(referrer); const referrerFeesCumulativeForMints = new Map(); for (const mint of referrerTokenStatesForMints.keys()) { referrerFeesCumulativeForMints.set( mint, new Fraction(referrerTokenStatesForMints.get(mint)!.amountUnclaimedSf).toDecimal() ); } return referrerFeesCumulativeForMints; } getReferrerUrl(baseUrl: string, referrer: Address) { return `${baseUrl}${referrer.toString()}`; } getReferrerFromUrl(baseUrl: string, url: string) { return address(url.split(baseUrl)[1]); } /** * Get the underlying rpc passed when instantiating this market * @return rpc */ getRpc(): Rpc { return this.rpc; } /** * Get all scope OraclePrices accounts for all market reserves * @param scope */ async getReserveOraclePrices(scope: Scope): Promise> { const reserveOraclePrices: Map = new Map(); const oraclePrices = await scope.getMultipleOraclePrices(Array.from(this.scopeFeeds.keys())); const oraclePriceMap = new Map(); for (const [feed, account] of oraclePrices) { oraclePriceMap.set(feed, account); } for (const [reserveAddress, reserve] of this.reserves) { reserveOraclePrices.set( reserveAddress, oraclePriceMap.get(reserve.state.config.tokenInfo.scopeConfiguration.priceFeed)! ); } return reserveOraclePrices; } /** * Get all Scope prices used by all the market reserves */ async getAllScopePrices(scope: Scope, allOraclePrices: Map): Promise { const spot: MintToPriceMap = {}; const twaps: MintToPriceMap = {}; for (const reserve of this.reserves.values()) { const tokenMint = reserve.getLiquidityMint().toString(); const tokenName = reserve.getTokenSymbol(); const oracle = reserve.state.config.tokenInfo.scopeConfiguration.priceFeed; const chain = reserve.state.config.tokenInfo.scopeConfiguration.priceChain; const twapChain = reserve.state.config.tokenInfo.scopeConfiguration.twapChain.filter((x) => x > 0); const oraclePrices = allOraclePrices.get(oracle); if (oraclePrices && oracle && isNotNullPubkey(oracle) && chain && Scope.isScopeChainValid(chain)) { const spotPrice = await scope.getPriceFromChain(chain, oraclePrices); spot[tokenMint] = { price: spotPrice.price, name: tokenName }; } if (oraclePrices && oracle && isNotNullPubkey(oracle) && twapChain && Scope.isScopeChainValid(twapChain)) { const twap = await scope.getPriceFromChain(twapChain, oraclePrices); twaps[tokenMint] = { price: twap.price, name: tokenName }; } } return { spot, twap: twaps }; } /** * Get all Scope/Pyth/Switchboard prices used by all the market reserves */ async getAllPrices(oracleAccounts?: AllOracleAccounts): Promise { const klendPrices: KlendPrices = { scope: { spot: {}, twap: {} }, pyth: { spot: {}, twap: {} }, switchboard: { spot: {}, twap: {} }, }; const allOracleAccounts = oracleAccounts ?? (await getAllOracleAccounts( this.rpc, this.getReserves().map((x) => x.state) )); const pythCache = new Map(); const switchboardCache = new Map(); const scopeCache = new Map(); for (const reserve of this.reserves.values()) { const tokenMint = reserve.getLiquidityMint().toString(); const tokenName = reserve.getTokenSymbol(); const scopeOracle = reserve.state.config.tokenInfo.scopeConfiguration.priceFeed; const spotChain = reserve.state.config.tokenInfo.scopeConfiguration.priceChain; const twapChain = reserve.state.config.tokenInfo.scopeConfiguration.twapChain.filter((x) => x > 0); const pythOracle = reserve.state.config.tokenInfo.pythConfiguration.price; const switchboardSpotOracle = reserve.state.config.tokenInfo.switchboardConfiguration.priceAggregator; const switchboardTwapOracle = reserve.state.config.tokenInfo.switchboardConfiguration.twapAggregator; if (isNotNullPubkey(scopeOracle)) { const scopePrices = { spot: cacheOrGetScopePrice(scopeOracle, scopeCache, allOracleAccounts, spotChain), twap: cacheOrGetScopePrice(scopeOracle, scopeCache, allOracleAccounts, twapChain), }; this.setPriceIfExist(klendPrices.scope, scopePrices.spot, scopePrices.twap, tokenMint, tokenName); } if (isNotNullPubkey(pythOracle)) { const pythPrices = cacheOrGetPythPrices(pythOracle, pythCache, allOracleAccounts); this.setPriceIfExist(klendPrices.pyth, pythPrices?.spot, pythPrices?.twap, tokenMint, tokenName); } if (isNotNullPubkey(switchboardSpotOracle)) { const switchboardPrices = { spot: cacheOrGetSwitchboardPrice(switchboardSpotOracle, switchboardCache, allOracleAccounts), twap: isNotNullPubkey(switchboardTwapOracle) ? cacheOrGetSwitchboardPrice(switchboardTwapOracle, switchboardCache, allOracleAccounts) : null, }; this.setPriceIfExist( klendPrices.switchboard, switchboardPrices.spot, switchboardPrices.twap, tokenMint, tokenName ); } } return klendPrices; } getCumulativeBorrowRatesByReserve(slot: Slot): Map { const cumulativeBorrowRates = new Map(); for (const reserve of this.reserves.values()) { cumulativeBorrowRates.set( reserve.address, reserve.getEstimatedCumulativeBorrowRate(slot, this.state.referralFeeBps) ); } return cumulativeBorrowRates; } getCollateralExchangeRatesByReserve(slot: Slot): Map { const collateralExchangeRates = new Map(); for (const reserve of this.reserves.values()) { collateralExchangeRates.set( reserve.address, reserve.getEstimatedCollateralExchangeRate(slot, this.state.referralFeeBps) ); } return collateralExchangeRates; } private setPriceIfExist( prices: KaminoPrices, spot: CandidatePrice | null | undefined, twap: CandidatePrice | null | undefined, mint: string, tokenName: string ) { if (spot) { prices.spot[mint] = { price: spot.price, name: tokenName }; } if (twap) { prices.twap[mint] = { price: twap.price, name: tokenName }; } } getRecentSlotDurationMs(): number { return this.recentSlotDurationMs; } /* Returns all elevation groups except the default one */ getMarketElevationGroupDescriptions(): ElevationGroupDescription[] { const elevationGroups: ElevationGroupDescription[] = []; // Partially build for (const elevationGroup of this.state.elevationGroups) { if (elevationGroup.id === 0) { continue; } elevationGroups.push({ collateralReserves: new Set([]), collateralLiquidityMints: new Set([]), debtReserve: elevationGroup.debtReserve, debtLiquidityMint: DEFAULT_PUBLIC_KEY, elevationGroup: elevationGroup.id, maxReservesAsCollateral: elevationGroup.maxReservesAsCollateral, }); } // Fill the remaining for (const reserve of this.reserves.values()) { const reserveLiquidityMint = reserve.getLiquidityMint(); const reserveAddress = reserve.address; const reserveElevationGroups = reserve.state.config.elevationGroups; for (const elevationGroupId of reserveElevationGroups) { if (elevationGroupId === 0) { continue; } const elevationGroupDescription = elevationGroups[elevationGroupId - 1]; if (elevationGroupDescription) { if (reserveAddress === elevationGroupDescription.debtReserve) { elevationGroups[elevationGroupId - 1].debtLiquidityMint = reserveLiquidityMint; } else { elevationGroups[elevationGroupId - 1].collateralReserves.add(reserveAddress); elevationGroups[elevationGroupId - 1].collateralLiquidityMints.add(reserveLiquidityMint); } } else { throw new Error(`Invalid elevation group id ${elevationGroupId} at reserve ${reserveAddress.toString()}`); } } } return elevationGroups; } /* Returns all elevation groups for a given combination of liquidity mints, except the default one */ getElevationGroupsForMintsCombination( collLiquidityMints: Address[], debtLiquidityMint?: Address ): ElevationGroupDescription[] { const allElevationGroups = this.getMarketElevationGroupDescriptions(); return allElevationGroups.filter((elevationGroupDescription) => { return ( collLiquidityMints.every((mint) => elevationGroupDescription.collateralLiquidityMints.has(mint)) && (debtLiquidityMint == undefined || debtLiquidityMint === elevationGroupDescription.debtLiquidityMint) ); }); } /* Returns all elevation groups for a given combination of reserves, except the default one */ getElevationGroupsForReservesCombination( collReserves: Address[], debtReserve?: Address ): ElevationGroupDescription[] { const allElevationGroups = this.getMarketElevationGroupDescriptions(); return allElevationGroups.filter((elevationGroupDescription) => { return ( collReserves.every((mint) => elevationGroupDescription.collateralReserves.has(mint)) && (debtReserve == undefined || debtReserve === elevationGroupDescription.debtReserve) ); }); } } export type BorrowCapsAndCounters = { // Utilization cap utilizationCap: Decimal; utilizationCurrentValue: Decimal; // Daily borrow cap netWithdrawalCap: Decimal; netWithdrawalCurrentValue: Decimal; netWithdrawalLastUpdateTs: Decimal; netWithdrawalIntervalDurationSeconds: Decimal; // Global cap globalDebtCap: Decimal; globalTotalBorrowed: Decimal; // Debt outside emode cap debtOutsideEmodeCap: Decimal; borrowedOutsideEmode: Decimal; // Debt against collateral caps debtAgainstCollateralReserveCaps: { collateralReserve: Address; elevationGroup: number; maxDebt: Decimal; currentValue: Decimal; }[]; }; export type ElevationGroupDescription = { collateralReserves: Set; collateralLiquidityMints: Set; debtReserve: Address; debtLiquidityMint: Address; elevationGroup: number; maxReservesAsCollateral: number; }; export type KlendPrices = { scope: KaminoPrices; pyth: KaminoPrices; switchboard: KaminoPrices; }; export async function getReserveStatesForMarket( marketAddress: Address, rpc: Rpc, programId: Address ): Promise { const reserves = await rpc .getProgramAccounts(programId, { filters: [ { dataSize: BigInt(Reserve.layout.span + 8), }, { memcmp: { offset: 32n, bytes: marketAddress.toString() as Base58EncodedBytes, encoding: 'base58', }, }, ], encoding: 'base64', }) .send(); return reserves.map((reserve) => { if (reserve.account === null) { throw new Error(`Reserve account ${reserve.pubkey} does not exist`); } const reserveAccount = Reserve.decode(Buffer.from(reserve.account.data[0], 'base64')); if (!reserveAccount) { throw Error(`Could not parse reserve ${reserve.pubkey}`); } return { address: reserve.pubkey, state: reserveAccount, }; }); } export async function getReservesForMarket( marketAddress: Address, rpc: Rpc, programId: Address, recentSlotDurationMs: number, oracleAccounts?: AllOracleAccounts ): Promise> { const deserializedReserves: ReserveWithAddress[] = await getReserveStatesForMarket(marketAddress, rpc, programId); const [reservesAndOracles, cdnResourcesData] = await Promise.all([ getTokenOracleData(rpc, deserializedReserves, oracleAccounts), fetchKaminoCdnData(), ]); const reservesByAddress = new Map(); reservesAndOracles.forEach(([{ address: reserveAddress, state: reserve }, oracle]) => { if (!oracle) { throw Error( `Could not find oracle for ${parseTokenSymbol( reserve.config.tokenInfo.name )} (${reserveAddress}) reserve in market ${reserve.lendingMarket}` ); } const kaminoReserve = KaminoReserve.initialize( reserveAddress, reserve, oracle, rpc, recentSlotDurationMs, cdnResourcesData ); reservesByAddress.set(kaminoReserve.address, kaminoReserve); }); return reservesByAddress; } export async function getSingleReserve( reservePk: Address, rpc: Rpc, recentSlotDurationMs: number, reserveData?: Reserve, oracleAccounts?: AllOracleAccounts ): Promise { const reserve = reserveData ?? (await Reserve.fetch(rpc, reservePk)); if (reserve === null) { throw new Error(`Reserve account ${reservePk} does not exist`); } const [reservesAndOracles, cdnResourcesData] = await Promise.all([ getTokenOracleData(rpc, [{ address: reservePk, state: reserve }], oracleAccounts), fetchKaminoCdnData(), ]); const [, oracle] = reservesAndOracles[0]; if (!oracle) { throw Error( `Could not find oracle for ${parseTokenSymbol(reserve.config.tokenInfo.name)} (${reservePk}) reserve in market ${ reserve.lendingMarket }` ); } return KaminoReserve.initialize(reservePk, reserve, oracle, rpc, recentSlotDurationMs, cdnResourcesData); } export function getReservesActive(reserves: Map): Map { const reservesActive = new Map(); for (const [key, reserve] of reserves) { if (reserve.state.config.status === 0) { reservesActive.set(key, reserve); } } return reservesActive; } /** * * @param kaminoMarket * @param reserves */ export function getTokenIdsForScopeRefresh(kaminoMarket: KaminoMarket, reserves: Address[]): Map { const tokenIds = new Map(); for (const reserveAddress of reserves) { const reserve = kaminoMarket.getReserveByAddress(reserveAddress); if (!reserve) { throw new Error(`Reserve not found for reserve ${reserveAddress}`); } const { scopeConfiguration } = reserve.state.config.tokenInfo; if (scopeConfiguration.priceFeed !== DEFAULT_PUBLIC_KEY) { let x = 0; while (scopeConfiguration.priceChain[x] !== U16_MAX) { setOrAppend(tokenIds, scopeConfiguration.priceFeed, scopeConfiguration.priceChain[x]); x++; } x = 0; while (scopeConfiguration.twapChain[x] !== U16_MAX) { setOrAppend(tokenIds, scopeConfiguration.priceFeed, scopeConfiguration.twapChain[x]); x++; } } } //TODO: remove code below // - currently Scope program does not allow multiple refreshPricesList instructions in one tx // - temporary fix is to only refresh one scope feed at this time const firstFeed = tokenIds.entries().next(); tokenIds.clear(); if (!firstFeed.done) { const [key, value] = firstFeed.value; tokenIds.set(key, value); } return tokenIds; } const lamportsToNumberDecimal = (amount: Decimal.Value, decimals: number): Decimal => { const factor = 10 ** decimals; return new Decimal(amount).div(factor); };


---

## Source: reserve.ts (premières 300 lignes)

/* eslint-disable max-classes-per-file */
import {
  Address,
  Instruction,
  Slot,
  TransactionSigner,
  Rpc,
  GetMinimumBalanceForRentExemptionApi,
  Option,
  none,
  some,
  isSome,
  GetProgramAccountsApi,
  GetAccountInfoApi,
  GetMultipleAccountsApi,
  SolanaRpcApiMainnet,
} from '@solana/kit';
import Decimal from 'decimal.js';
import {
  AllOracleAccounts,
  DEFAULT_PUBLIC_KEY,
  getTokenOracleData,
  globalConfigPda,
  INITIAL_COLLATERAL_RATE,
  lendingMarketAuthPda,
  MarketWithAddress,
  MIN_INITIAL_DEPOSIT,
  ONE_HUNDRED_PCT_IN_BPS,
  reservePdas,
  SLOTS_PER_SECOND,
  SLOTS_PER_YEAR,
  TokenOracleData,
  U64_MAX,
} from '../utils';
import { FeeCalculation, Fees, ReserveDataType, ReserveFarmInfo, ReserveRewardYield, ReserveStatus } from './shared';
import { Reserve, ReserveFields } from '../@codegen/klend/accounts';
import {
  CurvePointFields,
  ReserveConfig,
  ReserveStatus as ReserveStatusEnum,
  UpdateConfigMode,
  UpdateConfigModeKind,
  WithdrawalCaps,
} from '../@codegen/klend/types';
import { calculateAPYFromAPR, getBorrowRate, lamportsToNumberDecimal, parseTokenSymbol, positiveOrZero } from './utils';
import { CompositeConfigItem, ConfigUpdater, PriorityOrderedConfigUpdater } from './configItems';
import { bfToDecimal, Fraction } from './fraction';
import { ActionType } from './action';
import { BorrowCapsAndCounters, ElevationGroupDescription, KaminoMarket } from './market';
import {
  initReserve,
  InitReserveAccounts,
  updateReserveConfig,
  UpdateReserveConfigAccounts,
  UpdateReserveConfigArgs,
} from '../lib';
import { aprToApy, KaminoPrices } from '@kamino-finance/kliquidity-sdk';
import { FarmAndKey, FarmState, RewardInfo } from '@kamino-finance/farms-sdk';
import { TOKEN_PROGRAM_ADDRESS } from '@solana-program/token';
import { maxBigInt } from '../utils/bigint';
import { getCreateAccountInstruction, SYSTEM_PROGRAM_ADDRESS } from '@solana-program/system';
import { SYSVAR_RENT_ADDRESS } from '@solana/sysvars';
import { noopSigner } from '../utils/signer';
import { getRewardPerTimeUnitSecond } from './farm_utils';
import { Scope, ScopeEntryMetadata } from '@kamino-finance/scope-sdk';
import { fetchKaminoCdnData, KaminoCdnData } from '../utils/readCdnData';

export type KaminoReserveRpcApi = GetProgramAccountsApi & GetAccountInfoApi & GetMultipleAccountsApi;

export const DEFAULT_RECENT_SLOT_DURATION_MS = 400;

export class KaminoReserve {
  state: Reserve;
  address: Address;
  symbol: string;

  tokenOraclePrice: TokenOracleData;
  stats: ReserveDataType;
  private farmData: ReserveFarmInfo = { fetched: false, farms: [] };

  private rpc: Rpc; private readonly recentSlotDurationMs: number; private metadata?: ScopeEntryMetadata[]; constructor( state: Reserve, address: Address, tokenOraclePrice: TokenOracleData, connection: Rpc, recentSlotDurationMs: number ) { this.state = state; this.address = address; this.tokenOraclePrice = tokenOraclePrice; this.stats = {} as ReserveDataType; this.rpc = connection; this.symbol = parseTokenSymbol(state.config.tokenInfo.name); this.recentSlotDurationMs = recentSlotDurationMs; } static initialize( address: Address, state: Reserve, tokenOraclePrice: TokenOracleData, rpc: Rpc, recentSlotDurationMs: number, cdnResourcesData?: KaminoCdnData ): KaminoReserve { const reserve = new KaminoReserve(state, address, tokenOraclePrice, rpc, recentSlotDurationMs); reserve.stats = reserve.formatReserveData(state, cdnResourcesData?.deprecatedAssets ?? []); return reserve; } static async initializeFromAddress( address: Address, rpc: Rpc, recentSlotDurationMs: number, reserveState?: Reserve, oracleAccounts?: AllOracleAccounts ) { const reserve = reserveState ?? (await Reserve.fetch(rpc, address)); if (reserve === null) { throw new Error(`Reserve account ${address} does not exist`); } const tokenOracleDataWithReserve = await getTokenOracleData( rpc, [{ address: address, state: reserve }], oracleAccounts ); if (!tokenOracleDataWithReserve[0]) { throw new Error('Token oracle data not found'); } const tokenOracleData = tokenOracleDataWithReserve[0]![1]!; return new KaminoReserve(reserve, address, tokenOracleData, rpc, recentSlotDurationMs); } /// GETTERS /** * @returns the parsed token symbol of the reserve */ getTokenSymbol(): string { return parseTokenSymbol(this.state.config.tokenInfo.name); } /** * @returns list of logo names and human readable oracle descriptions */ async getOracleMetadata(): Promise<[string, string][]> { if (!this.metadata) { const scope = new Scope('mainnet-beta', this.rpc as Rpc); const { priceFeed, priceChain } = this.state.config.tokenInfo.scopeConfiguration; this.metadata = await scope.getChainMetadata({ prices: priceFeed }, priceChain); } return this.metadata.map((m) => [m.provider, m.name]); } /** * @returns the total borrowed amount of the reserve in lamports */ getBorrowedAmount(): Decimal { return new Fraction(this.state.liquidity.borrowedAmountSf).toDecimal(); } /** * @returns the available liquidity amount of the reserve in lamports */ getLiquidityAvailableAmount(): Decimal { return new Decimal(this.state.liquidity.availableAmount.toString()); } /** * * @returns the last cached price stored in the reserve in USD */ getReserveMarketPrice(): Decimal { return new Fraction(this.state.liquidity.marketPriceSf).toDecimal(); } /** * @returns the current market price of the reserve in USD */ getOracleMarketPrice(): Decimal { return this.tokenOraclePrice.price; } /** * @returns the total accumulated protocol fees of the reserve */ getAccumulatedProtocolFees(): Decimal { return new Fraction(this.state.liquidity.accumulatedProtocolFeesSf).toDecimal(); } /** * @returns the total accumulated referrer fees of the reserve */ getAccumulatedReferrerFees(): Decimal { return new Fraction(this.state.liquidity.accumulatedReferrerFeesSf).toDecimal(); } /** * @returns the total pending referrer fees of the reserve */ getPendingReferrerFees(): Decimal { return new Fraction(this.state.liquidity.pendingReferrerFeesSf).toDecimal(); } /** * * @returns the flash loan fee percentage of the reserve */ getFlashLoanFee = (): Decimal => { if (this.state.config.fees.flashLoanFeeSf.toString() === U64_MAX) { return new Decimal('0'); } return new Fraction(this.state.config.fees.flashLoanFeeSf).toDecimal(); }; /** * * @returns the origination fee percentage of the reserve */ getBorrowFee = (): Decimal => { return new Fraction(this.state.config.fees.originationFeeSf).toDecimal(); }; /** * * @returns the fixed interest rate allocated to the host */ getFixedHostInterestRate = (): Decimal => { return new Decimal(this.state.config.hostFixedInterestRateBps).div(10_000); }; /** * Use getEstimatedTotalSupply() for the most accurate value * @returns the stale total liquidity supply of the reserve from the last refresh */ getTotalSupply(): Decimal { return this.getLiquidityAvailableAmount() .add(this.getBorrowedAmount()) .sub(this.getAccumulatedProtocolFees()) .sub(this.getAccumulatedReferrerFees()) .sub(this.getPendingReferrerFees()); } /** * Calculates the total liquidity supply of the reserve */ getEstimatedTotalSupply(slot: Slot, referralFeeBps: number): Decimal { const { totalSupply } = this.getEstimatedDebtAndSupply(slot, referralFeeBps); return totalSupply; } /** * Use getEstimatedCumulativeBorrowRate() for the most accurate value * @returns the stale cumulative borrow rate of the reserve from the last refresh */ getCumulativeBorrowRate(): Decimal { return bfToDecimal(this.state.liquidity.cumulativeBorrowRateBsf); } /** * @Returns estimated cumulative borrow rate of the reserve */ getEstimatedCumulativeBorrowRate(currentSlot: Slot, referralFeeBps: number): Decimal { const currentBorrowRate = new Decimal(this.calculateBorrowAPR(currentSlot, referralFeeBps)); const slotsElapsed = maxBigInt(currentSlot - BigInt(this.state.lastUpdate.slot.toString()), 0n); const compoundInterest = this.approximateCompoundedInterest(currentBorrowRate, slotsElapsed); const previousCumulativeBorrowRate = this.getCumulativeBorrowRate(); return previousCumulativeBorrowRate.mul(compoundInterest); } /** * Use getEstimatedCollateralExchangeRate() for the most accurate value * @returns the stale exchange rate between the collateral tokens and the liquidity - this is a decimal number scaled by 1e18 */ getCollateralExchangeRate(): Decimal { const totalSupply = this.getTotalSupply(); const mintTotalSupply = this.state.collateral.mintTotalSupply; if (mintTotalSupply.isZero() || totalSupply.isZero()) { return INITIAL_COLLATERAL_RATE; } else { return new Decimal(mintTotalSupply.toString()).dividedBy(totalSupply.toString()); } } /** * * @returns the estimated exchange rate between the collateral tokens and the liquidity - this is a decimal number scaled by 1e18 */ getEstimatedCollateralExchangeRate(slot: Slot, referralFeeBps: number): Decimal { const totalSupply = this.getEstimatedTotalSupply(slot, referralFeeBps); const mintTotalSupply = this.state.collateral.mintTotalSupply; if (mintTotalSupply.isZero() || totalSupply.isZero()) { return INITIAL_COLLATERAL_RATE; } else { return new Decimal(mintTotalSupply.toString()).dividedBy(totalSupply.toString()); } } /** * * @returns the total USD value of the existing collateral in the reserve */ getDepositTvl = (): Decimal => { return new Decimal(this.getTotalSupply().toString()).mul(this.getOracleMarketPrice()).div(this.getMintFactor()); }; /** * * Get the total USD value of the borrowed assets from the reserve */ getBorrowTvl = (): Decimal => { return this.getBorrowedAmount().mul(this.getOracleMarketPrice()).div(this.getMintFactor()); }; /** * @returns 10^mint_decimals */ getMintFactor(): Decimal { return new Decimal(10).pow(this.getMintDecimals()); } /** * @returns mint_decimals of the liquidity token */ getMintDecimals(): number { return this.state.liquidity.mintDecimals.toNumber(); } /** * @returns the collateral farm address if it is set, otherwise none */ getCollateralFarmAddress(): Option { if (this.state.farmCollateral === DEFAULT_PUBLIC_KEY) { return none(); } return some(this.state.farmCollateral); } /** * @returns the debt farm address if it is set, otherwise none */ getDebtFarmAddress(): Option { if (this.state.farmDebt === DEFAULT_PUBLIC_KEY) { return none(); } return some(this.state.farmDebt); } /** * @Returns true if the total liquidity supply of the reserve is greater than the deposit limit */ depositLimitCrossed(): boolean { return this.getTotalSupply().gt(new Decimal(this.state.config.depositLimit.toString())); } /** * @Returns true if the total borrowed amount of the reserve is greater than the borrow limit */ borrowLimitCrossed(): boolean { return this.getBorrowedAmount().gt(new Decimal(this.state.config.borrowLimit.toString())); } /** * * @returns the max capacity of the deposit withdrawal cap */ getDepositWithdrawalCapCapacity(): Decimal { return new Decimal(this.state.config.depositWithdrawalCap.configCapacity.toString()); } /** * * @returns the current capacity of the deposit withdrawal cap */ getDepositWithdrawalCapCurrent(currentUnixTimestamp: number): Decimal { return this.getWithdrawalCapCurrent(this.state.config.depositWithdrawalCap, currentUnixTimestamp); } /** * * @returns the max capacity of the debt withdrawal cap */ getDebtWithdrawalCapCapacity(): Decimal { return new Decimal(this.state.config.debtWithdrawalCap.configCapacity.toString()); } /** * * @returns the borrow limit of the reserve outside the elevation group */ getBorrowLimitOutsideElevationGroup(): Decimal { return new Decimal(this.state.config.borrowLimitOutsideElevationGroup.toString()); } /** * * @returns the borrowed amount of the reserve outside the elevation group */ getBorrowedAmountOutsideElevationGroup(): Decimal { return new Decimal(this.state.borrowedAmountOutsideElevationGroup.toString()); } /** * * @returns the borrow limit against the collateral reserve in the elevation group */ getBorrowLimitAgainstCollateralInElevationGroup(elevationGroupIndex: number): Decimal { return new Decimal( this.state.config.borrowLimitAgainstThisCollateralInElevationGroup[elevationGroupIndex].toString() ); } /** * * @returns the borrowed amount against the collateral reserve in the elevation group */ getBorrowedAmountAgainstCollateralInElevationGroup(elevationGroupIndex: number): Decimal { return new Decimal(this.state.borrowedAmountsAgainstThisReserveInElevationGroups[elevationGroupIndex].toString()); } private getWithdrawalCapCurrent(caps: WithdrawalCaps, currentUnixTimestamp: number): Decimal { const intervalLength = Number(caps.configIntervalLengthSeconds.toString()); if (intervalLength === 0) { return new Decimal(0); } const elapsed = currentUnixTimestamp - Number(caps.lastIntervalStartTimestamp.toString()); if (elapsed >= intervalLength) { return new Decimal(0); } return new Decimal(caps.currentTotal.toString()); } /** * * @returns the current capacity of the debt withdrawal cap */ getDebtWithdrawalCapCurrent(currentUnixTimestamp: number): Decimal { return this.getWithdrawalCapCurrent(this.state.config.debtWithdrawalCap, currentUnixTimestamp); } getBorrowFactor(): Decimal { return new Decimal(this.state.config.borrowFactorPct.toString()).div(100); } calculateSupplyAPR(slot: Slot, referralFeeBps: number) { const currentUtilization = this.calculateUtilizationRatio(); const borrowRate = this.calculateEstimatedBorrowRate(slot, referralFeeBps); const protocolTakeRatePct = 1 - this.state.config.protocolTakeRatePct / 100; return currentUtilization * borrowRate * protocolTakeRatePct; } getEstimatedDebtAndSupply(slot: Slot, referralFeeBps: number): { totalBorrow: Decimal; totalSupply: Decimal } { const slotsElapsed = maxBigInt(slot - BigInt(this.state.lastUpdate.slot.toNumber()), 0n); let totalBorrow: Decimal; let totalSupply: Decimal; if (slotsElapsed === 0n) { totalBorrow = this.getBorrowedAmount(); totalSupply = this.getTotalSupply(); } else { const { newDebt, newAccProtocolFees, pendingReferralFees } = this.compoundInterest(slotsElapsed, referralFeeBps); const newTotalSupply = this.getLiquidityAvailableAmount() .add(newDebt) .sub(newAccProtocolFees) .sub(this.getAccumulatedReferrerFees()) .sub(pendingReferralFees); totalBorrow = newDebt; totalSupply = newTotalSupply; } return { totalBorrow, totalSupply }; } getEstimatedAccumulatedProtocolFees( slot: Slot, referralFeeBps: number ): { accumulatedProtocolFees: Decimal; compoundedVariableProtocolFee: Decimal; compoundedFixedHostFee: Decimal } { const slotsElapsed = maxBigInt(slot - BigInt(this.state.lastUpdate.slot.toString()), 0n); let accumulatedProtocolFees: Decimal; let compoundedVariableProtocolFee: Decimal; let compoundedFixedHostFee: Decimal; if (slotsElapsed === 0n) { accumulatedProtocolFees = this.getAccumulatedProtocolFees(); compoundedVariableProtocolFee = new Decimal(0); compoundedFixedHostFee = new Decimal(0); } else { const { newAccProtocolFees, variableProtocolFee, fixedHostFee } = this.compoundInterest( slotsElapsed, referralFeeBps ); accumulatedProtocolFees = newAccProtocolFees; compoundedVariableProtocolFee = variableProtocolFee; compoundedFixedHostFee = fixedHostFee; } return { accumulatedProtocolFees, compoundedVariableProtocolFee, compoundedFixedHostFee }; } calculateUtilizationRatio(): number { const totalBorrows = this.getBorrowedAmount(); const totalSupply = this.getTotalSupply(); if (totalSupply.eq(0)) { return 0; } return totalBorrows.dividedBy(totalSupply).toNumber(); } getEstimatedUtilizationRatio(slot: Slot, referralFeeBps: number): number { const { totalBorrow: estimatedTotalBorrowed, totalSupply: estimatedTotalSupply } = this.getEstimatedDebtAndSupply( slot, referralFeeBps ); if (estimatedTotalSupply.eq(0)) { return 0; } return estimatedTotalBorrowed.dividedBy(estimatedTotalSupply).toNumber(); } calcSimulatedUtilizationRatio( amount: Decimal, action: ActionType, slot: Slot, referralFeeBps: number, outflowAmount?: Decimal ): number { const { totalBorrow: previousTotalBorrowed, totalSupply: previousTotalSupply } = this.getEstimatedDebtAndSupply( slot, referralFeeBps ); switch (action) { case 'deposit': { const newTotalSupply = previousTotalSupply.add(amount); return previousTotalBorrowed.dividedBy(newTotalSupply).toNumber(); } case 'withdraw': { const newTotalSupply = previousTotalSupply.sub(amount); if (newTotalSupply.eq(0)) { return 0; } else { return previousTotalBorrowed.dividedBy(newTotalSupply).toNumber(); } } case 'borrow': { const newTotalBorrowed = previousTotalBorrowed.add(amount); return newTotalBorrowed.dividedBy(previousTotalSupply).toNumber(); } case 'repay': { const newTotalBorrowed = previousTotalBorrowed.sub(amount); return newTotalBorrowed.dividedBy(previousTotalSupply).toNumber(); } case 'depositAndBorrow': { const newTotalSupply = previousTotalSupply.add(amount); const newTotalBorrowed = previousTotalBorrowed.add(outflowAmount!); return newTotalBorrowed.dividedBy(newTotalSupply).toNumber(); } case 'repayAndWithdraw': { const newTotalBorrowed = previousTotalBorrowed.sub(amount); const newTotalSupply = previousTotalSupply.sub(outflowAmount!); if (newTotalSupply.eq(0)) { return 0; } return newTotalBorrowed.dividedBy(newTotalSupply).toNumber(); } case 'mint': { const newTotalSupply = previousTotalSupply.add(amount); return previousTotalBorrowed.dividedBy(newTotalSupply).toNumber(); } case 'redeem': { const newTotalSupply = previousTotalSupply.sub(amount); return previousTotalBorrowed.dividedBy(newTotalSupply).toNumber(); } default: throw Error(`Invalid action type ${action} for simulatedUtilizationRatio`); } } getMaxBorrowAmountWithCollReserve(market: KaminoMarket, collReserve: KaminoReserve): Decimal { const groups = market.state.elevationGroups; const commonElevationGroups = market.getCommonElevationGroupsForPair(collReserve, this); let eModeGroup = 0; if (commonElevationGroups.length !== 0) { const eModeGroupWithMaxLtvAndDebtReserve = commonElevationGroups.reduce((prev, curr) => { const prevGroup = groups.find((group) => group.id === prev); const currGroup = groups.find((group) => group.id === curr); return prevGroup!.ltvPct > currGroup!.ltvPct ? prev : curr; }); eModeGroup = groups.find((group) => group.id === eModeGroupWithMaxLtvAndDebtReserve)!.id; } const elevationGroupActivated = this.state.config.elevationGroups.includes(eModeGroup) && eModeGroup !== 0; const reserveAvailableAmount = this.getLiquidityAvailableAmount(); const reserveBorrowCapRemained = this.stats.reserveBorrowLimit.sub(this.getBorrowedAmount()); let maxBorrowAmount = Decimal.min(reserveAvailableAmount, reserveBorrowCapRemained); const currentUnixTimestamp = Math.floor(Date.now() / 1000); const debtWithdrawalCap = this.getDebtWithdrawalCapCapacity().sub( this.getDebtWithdrawalCapCurrent(currentUnixTimestamp) ); maxBorrowAmount = this.getDebtWithdrawalCapCapacity().gt(0) ? Decimal.min(maxBorrowAmount, debtWithdrawalCap) : maxBorrowAmount; let originationFeeRate = this.getBorrowFee(); // Inclusive fee rate originationFeeRate = originationFeeRate.div(originationFeeRate.add(new Decimal(1))); const borrowFee = maxBorrowAmount.mul(originationFeeRate); maxBorrowAmount = maxBorrowAmount.sub(borrowFee); const utilizationRatioLimit = this.state.config.utilizationLimitBlockBorrowingAbovePct / 100; const currentUtilizationRatio = this.calculateUtilizationRatio(); if (utilizationRatioLimit > 0 && currentUtilizationRatio > utilizationRatioLimit) { return new Decimal(0); } else if (utilizationRatioLimit > 0 && currentUtilizationRatio < utilizationRatioLimit) { const maxBorrowBasedOnUtilization = new Decimal(utilizationRatioLimit - currentUtilizationRatio).mul( this.getTotalSupply() ); maxBorrowAmount = Decimal.min(maxBorrowAmount, maxBorrowBasedOnUtilization); } let borrowLimitDependentOnElevationGroup = new Decimal(U64_MAX); if (!elevationGroupActivated) { borrowLimitDependentOnElevationGroup = this.getBorrowLimitOutsideElevationGroup().sub( this.getBorrowedAmountOutsideElevationGroup() ); } else { let maxDebtTakenAgainstCollaterals = new Decimal(U64_MAX); const maxDebtAllowedAgainstCollateral = collReserve .getBorrowLimitAgainstCollateralInElevationGroup(eModeGroup - 1) .sub(collReserve.getBorrowedAmountAgainstCollateralInElevationGroup(eModeGroup - 1)); maxDebtTakenAgainstCollaterals = Decimal.max( new Decimal(0), Decimal.min(maxDebtAllowedAgainstCollateral, maxDebtTakenAgainstCollaterals) ); borrowLimitDependentOnElevationGroup = maxDebtTakenAgainstCollaterals; } maxBorrowAmount = Decimal.min(maxBorrowAmount, borrowLimitDependentOnElevationGroup); return Decimal.max(new Decimal(0), maxBorrowAmount); } calcSimulatedBorrowRate( amount: Decimal, action: ActionType, slot: Slot, referralFeeBps: number, outflowAmount?: Decimal ) { const slotAdjustmentFactor = this.slotAdjustmentFactor(); const newUtilization = this.calcSimulatedUtilizationRatio(amount, action, slot, referralFeeBps, outflowAmount); const curve = truncateBorrowCurve(this.state.config.borrowRateCurve.points); return getBorrowRate(newUtilization, curve) * slotAdjustmentFactor; } calcSimulatedBorrowAPR( amount: Decimal, action: ActionType, slot: Slot, referralFeeBps: number, outflowAmount?: Decimal ) { return ( this.calcSimulatedBorrowRate(amount, action, slot, referralFeeBps, outflowAmount) + this.getFixedHostInterestRate().toNumber() * this.slotAdjustmentFactor() ); } calcSimulatedSupplyAPR( amount: Decimal, action: ActionType, slot: Slot, referralFeeBps: number, outflowAmount?: Decimal ) { const newUtilization = this.calcSimulatedUtilizationRatio(amount, action, slot, referralFeeBps, outflowAmount); const simulatedBorrowAPR = this.calcSimulatedBorrowRate(amount, action, slot, referralFeeBps, outflowAmount); const protocolTakeRatePct = 1 - this.state.config.protocolTakeRatePct / 100; return newUtilization * simulatedBorrowAPR * protocolTakeRatePct; } slotAdjustmentFactor(): number { return 1000 / SLOTS_PER_SECOND / this.recentSlotDurationMs; } calculateBorrowRate() { const slotAdjustmentFactor = this.slotAdjustmentFactor(); const currentUtilization = this.calculateUtilizationRatio(); const curve = truncateBorrowCurve(this.state.config.borrowRateCurve.points); return getBorrowRate(currentUtilization, curve) * slotAdjustmentFactor; } calculateEstimatedBorrowRate(slot: Slot, referralFeeBps: number) { const slotAdjustmentFactor = this.slotAdjustmentFactor(); const estimatedCurrentUtilization = this.getEstimatedUtilizationRatio(slot, referralFeeBps); const curve = truncateBorrowCurve(this.state.config.borrowRateCurve.points); return getBorrowRate(estimatedCurrentUtilization, curve) * slotAdjustmentFactor; } calculateBorrowAPR(slot: Slot, referralFeeBps: number) { const slotAdjustmentFactor = this.slotAdjustmentFactor(); const borrowRate = this.calculateEstimatedBorrowRate(slot, referralFeeBps); return borrowRate + this.getFixedHostInterestRate().toNumber() * slotAdjustmentFactor; } /** * @returns the mint of the reserve liquidity token */ getLiquidityMint(): Address { return this.state.liquidity.mintPubkey; } /** * @returns the token program of the reserve liquidity mint */ getLiquidityTokenProgram(): Address { return this.state.liquidity.tokenProgram; } /** * @returns the mint of the reserve collateral token , i.e. the cToken minted for depositing the liquidity token */ getCTokenMint(): Address { return this.state.collateral.mintPubkey; } calculateFees( amountLamports: Decimal, borrowFeeRate: Decimal, feeCalculation: FeeCalculation, referralFeeBps: number, hasReferrer: boolean ): Fees { const referralFeeRate = new Decimal(referralFeeBps).div(ONE_HUNDRED_PCT_IN_BPS); if (borrowFeeRate.gt('0') && amountLamports.gt('0')) { const needToAssessReferralFee = referralFeeRate.gt('0') && hasReferrer; const minimumFee = new Decimal('1'); // 1 token to market owner, nothing to referrer let borrowFeeAmount: Decimal; if (feeCalculation === FeeCalculation.Exclusive) { borrowFeeAmount = amountLamports.mul(borrowFeeRate); } else { const borrowFeeFactor = borrowFeeRate.div(borrowFeeRate.add('1')); borrowFeeAmount = amountLamports.mul(borrowFeeFactor); } const borrowFee = Decimal.max(borrowFeeAmount, minimumFee); if (borrowFee.gte(amountLamports)) { throw Error('Borrow amount is too small to receive liquidity after fees'); } const referralFee = needToAssessReferralFee ? referralFeeRate.eq(1) ? borrowFee : borrowFee.mul(referralFeeRate).floor() : new Decimal(0); const protocolFee = borrowFee.sub(referralFee); return { protocolFees: protocolFee, referrerFees: referralFee }; } else { return { protocolFees: new Decimal(0), referrerFees: new Decimal(0) }; } } calculateFlashLoanFees(flashLoanAmountLamports: Decimal, referralFeeBps: number, hasReferrer: boolean): Fees { return this.calculateFees( flashLoanAmountLamports, this.getFlashLoanFee(), FeeCalculation.Exclusive, referralFeeBps, hasReferrer ); } async load(tokenOraclePrice: TokenOracleData) { const [parsedData, cdnResourcesData] = await Promise.all([ Reserve.fetch(this.rpc, this.address), fetchKaminoCdnData(), ]); if (!parsedData) { throw Error(`Unable to parse data of reserve ${this.symbol}`); } this.state = parsedData; this.tokenOraclePrice = tokenOraclePrice; this.stats = this.formatReserveData(parsedData, cdnResourcesData?.deprecatedAssets ?? []); } totalSupplyAPY(currentSlot: Slot) { const { stats } = this; if (!stats) { throw Error('KaminoMarket must call loadRewards.'); } return calculateAPYFromAPR(this.calculateSupplyAPR(currentSlot, 0)); } totalBorrowAPY(currentSlot: Slot) { const { stats } = this; if (!stats) { throw Error('KaminoMarket must call loadRewards.'); } return calculateAPYFromAPR(this.calculateBorrowAPR(currentSlot, 0)); } async loadFarmStates(farmsProgramId?: Address) { if (!this.farmData.fetched) { const farmStates: FarmAndKey[] = []; const debtFarmAddress = this.getDebtFarmAddress(); if (isSome(debtFarmAddress)) { const farmState = await FarmState.fetch(this.rpc, debtFarmAddress.value, farmsProgramId); if (farmState !== null) { farmStates.push({ farmState, key: debtFarmAddress.value }); } } const collateralFarmAddress = this.getCollateralFarmAddress(); if (isSome(collateralFarmAddress)) { const farmState = await FarmState.fetch(this.rpc, collateralFarmAddress.value, farmsProgramId); if (farmState !== null) { farmStates.push({ farmState, key: collateralFarmAddress.value }); } } this.farmData.farms = farmStates; this.farmData.fetched = true; } } async getRewardYields(prices: KaminoPrices, farmsProgramId?: Address): Promise { const { stats } = this; if (!stats) { throw Error('KaminoMarket must call loadReserves.'); } await this.loadFarmStates(farmsProgramId); const yields: ReserveRewardYield[] = []; for (const farmAndKey of this.farmData.farms) { const isDebtReward = this.state.farmDebt === farmAndKey.key; for (const rewardInfo of farmAndKey.farmState.rewardInfos.filter( (x) => x.token.mint !== DEFAULT_PUBLIC_KEY && !x.rewardsAvailable.isZero() )) { const { apy, apr } = this.calculateRewardYield( prices, rewardInfo, isDebtReward, new Decimal(farmAndKey.farmState.totalActiveStakeScaled.toString()) ); if (apy.isZero() && apr.isZero()) { continue; } yields.push({ apy, apr, rewardInfo }); } } return yields; } calculateRewardYield( prices: KaminoPrices, rewardInfo: RewardInfo, isDebtReward: boolean, farmTotalStakeLamports: Decimal ) { const mintAddress = this.getLiquidityMint(); const rewardPerTimeUnitSecond = getRewardPerTimeUnitSecond(rewardInfo, farmTotalStakeLamports); const reserveToken = prices.spot[mintAddress.toString()]; const rewardToken = prices.spot[rewardInfo.token.mint.toString()]; if (rewardPerTimeUnitSecond.isZero() || reserveToken === undefined || rewardToken === undefined) { return { apy: new Decimal(0), apr: new Decimal(0) }; } const { decimals } = this.stats; const totalBorrows = this.getBorrowedAmount(); const totalSupply = this.getTotalSupply(); const totalAmount = isDebtReward ? lamportsToNumberDecimal(totalBorrows, decimals) : lamportsToNumberDecimal(totalSupply, decimals); const totalValue = totalAmount.mul(reserveToken.price); const rewardsInYear = rewardPerTimeUnitSecond.mul(60 * 60 * 24 * 365); const rewardsInYearValue = rewardsInYear.mul(rewardToken.price); const apr = rewardsInYearValue.div(totalValue); return { apy: aprToApy(apr, 365), apr }; } private formatReserveData(parsedData: ReserveFields, deprecatedAssets: string[]): ReserveDataType { const mintTotalSupply = new Decimal(parsedData.collateral.mintTotalSupply.toString()).div(this.getMintFactor()); let reserveStatus = ReserveStatus.Active; switch (parsedData.config.status) { case 0: reserveStatus = ReserveStatus.Active; break; case 1: reserveStatus = ReserveStatus.Obsolete; break; case 2: reserveStatus = ReserveStatus.Hidden; break; } const reserveIsUIDeprecated = deprecatedAssets.length > 0 ? deprecatedAssets.includes(this.address.toString()) : undefined; return { // Reserve config status: reserveStatus, mintAddress: parsedData.liquidity.mintPubkey, borrowCurve: truncateBorrowCurve(parsedData.config.borrowRateCurve.points), loanToValue: parsedData.config.loanToValuePct / 100, maxLiquidationBonus: parsedData.config.maxLiquidationBonusBps / 10000, minLiquidationBonus: parsedData.config.minLiquidationBonusBps / 10000, liquidationThreshold: parsedData.config.liquidationThresholdPct / 100, protocolTakeRate: parsedData.config.protocolTakeRatePct / 100, reserveDepositLimit: new Decimal(parsedData.config.depositLimit.toString()), reserveBorrowLimit: new Decimal(parsedData.config.borrowLimit.toString()), // Reserve info symbol: parseTokenSymbol(parsedData.config.tokenInfo.name), decimals: this.getMintDecimals(), accumulatedProtocolFees: this.getAccumulatedProtocolFees().div(this.getMintFactor()), mintTotalSupply, depositLimitCrossedTimestamp: parsedData.liquidity.depositLimitCrossedTimestamp.toNumber(), borrowLimitCrossedTimestamp: parsedData.liquidity.borrowLimitCrossedTimestamp.toNumber(), borrowFactor: parsedData.config.borrowFactorPct.toNumber(), isUIDeprecated: reserveIsUIDeprecated, }; } /** * Compound current borrow rate over elapsed slots * * This also calculates protocol fees, which are taken for all obligations that have borrowed from current reserve. * * This also calculates referral fees, which are taken into pendingReferralFees. * * https://github.com/Kamino-Finance/klend/blob/release/1.3.0/programs/klend/src/state/reserve.rs#L517 * * @param slotsElapsed * @param referralFeeBps */ private compoundInterest( slotsElapsed: bigint, referralFeeBps: number ): { newDebt: Decimal; netNewDebt: Decimal; variableProtocolFee: Decimal; fixedHostFee: Decimal; absoluteReferralFee: Decimal; maxReferralFees: Decimal; newAccProtocolFees: Decimal; pendingReferralFees: Decimal; } { const currentBorrowRate = this.calculateBorrowRate(); const protocolTakeRate = new Decimal(this.state.config.protocolTakeRatePct).div(100); const referralRate = new Decimal(referralFeeBps).div(10_000); const fixedHostInterestRate = this.getFixedHostInterestRate(); const compoundedInterestRate = this.approximateCompoundedInterest( new Decimal(currentBorrowRate).plus(fixedHostInterestRate), slotsElapsed ); const compoundedFixedRate = this.approximateCompoundedInterest(fixedHostInterestRate, slotsElapsed); const previousDebt = this.getBorrowedAmount(); const newDebt = previousDebt.mul(compoundedInterestRate); const fixedHostFee = previousDebt.mul(compoundedFixedRate).sub(previousDebt); const netNewDebt = newDebt.sub(previousDebt).sub(fixedHostFee); const variableProtocolFee = netNewDebt.mul(protocolTakeRate); const absoluteReferralFee = protocolTakeRate.mul(referralRate); const maxReferralFees = netNewDebt.mul(absoluteReferralFee); const newAccProtocolFees = variableProtocolFee .add(fixedHostFee) .sub(maxReferralFees) .add(this.getAccumulatedProtocolFees()); const pendingReferralFees = this.getPendingReferrerFees().add(maxReferralFees); return { newDebt, netNewDebt, variableProtocolFee, fixedHostFee, absoluteReferralFee, maxReferralFees, newAccProtocolFees, pendingReferralFees, }; } /** * Approximation to match the smart contract calculation * https://github.com/Kamino-Finance/klend/blob/release/1.3.0/programs/klend/src/state/reserve.rs#L1026 * @param rate * @param elapsedSlots * @private */ private approximateCompoundedInterest(rate: Decimal, elapsedSlots: bigint): Decimal { const base = rate.div(SLOTS_PER_YEAR); switch (elapsedSlots) { case 0n: return new Decimal(1); case 1n: return base.add(1); case 2n: return base.add(1).mul(base.add(1)); case 3n: return base.add(1).mul(base.add(1)).mul(base.add(1)); case 4n: // eslint-disable-next-line no-case-declarations const pow2 = base.add(1).mul(base.add(1)); return pow2.mul(pow2); } const exp = elapsedSlots; const expMinus1 = exp - 1n; const expMinus2 = exp - 2n; const basePow2 = base.mul(base); const basePow3 = basePow2.mul(base); const firstTerm = base.mul(exp.toString()); const secondTerm = basePow2.mul(exp.toString()).mul(expMinus1.toString()).div(2); const thirdTerm = basePow3.mul(exp.toString()).mul(expMinus1.toString()).mul(expMinus2.toString()).div(6); return new Decimal(1).add(firstTerm).add(secondTerm).add(thirdTerm); } getBorrowCapForReserve(market: KaminoMarket): BorrowCapsAndCounters { // Utilization cap const utilizationCap = this.state.config.utilizationLimitBlockBorrowingAbovePct; const utilizationCurrentValue = this.calculateUtilizationRatio(); // Daily borrow cap const withdrawalCap = this.state.config.debtWithdrawalCap; // Debt against collaterals in elevation groups const debtAgainstCollateralReserveCaps: { collateralReserve: Address; elevationGroup: number; maxDebt: Decimal; currentValue: Decimal; }[] = market .getMarketElevationGroupDescriptions() .filter((x) => x.debtReserve === this.address) .map((elevationGroupDescription: ElevationGroupDescription) => [...elevationGroupDescription.collateralReserves].map((collateralReserveAddress) => { const collRes = market.reserves.get(collateralReserveAddress)!; const debtLimitAgainstThisCollInGroup = collRes.state.config.borrowLimitAgainstThisCollateralInElevationGroup[ elevationGroupDescription.elevationGroup - 1 ].toString(); const debtCounterAgainstThisCollInGroup = collRes.state.borrowedAmountsAgainstThisReserveInElevationGroups[ elevationGroupDescription.elevationGroup - 1 ].toString(); return { collateralReserve: collRes.address, elevationGroup: elevationGroupDescription.elevationGroup, maxDebt: new Decimal(debtLimitAgainstThisCollInGroup), currentValue: new Decimal(debtCounterAgainstThisCollInGroup), }; }) ) .flat(); const caps: BorrowCapsAndCounters = { // Utilization cap utilizationCap: new Decimal(utilizationCap > 0 ? utilizationCap / 100 : 1), utilizationCurrentValue: new Decimal(utilizationCurrentValue), // Daily borrow cap netWithdrawalCap: new Decimal(withdrawalCap.configCapacity.toString()), netWithdrawalCurrentValue: new Decimal(withdrawalCap.currentTotal.toString()), netWithdrawalLastUpdateTs: new Decimal(withdrawalCap.lastIntervalStartTimestamp.toString()), netWithdrawalIntervalDurationSeconds: new Decimal(withdrawalCap.configIntervalLengthSeconds.toString()), // Global cap globalDebtCap: new Decimal(this.state.config.borrowLimit.toString()), globalTotalBorrowed: this.getBorrowedAmount(), // Debt outside emode cap debtOutsideEmodeCap: new Decimal(this.state.config.borrowLimitOutsideElevationGroup.toString()), borrowedOutsideEmode: this.getBorrowedAmountOutsideElevationGroup(), debtAgainstCollateralReserveCaps: debtAgainstCollateralReserveCaps, }; return caps; } /* This takes into account all the caps */ getLiquidityAvailableForDebtReserveGivenCaps( market: KaminoMarket, elevationGroups: number[], collateralReserves: Address[] = [] ): Decimal[] { const caps = this.getBorrowCapForReserve(market); const liquidityAvailable = this.getLiquidityAvailableAmount(); // Cap this to utilization cap first const utilizationRatioLimit = caps.utilizationCap; const currentUtilizationRatio = this.calculateUtilizationRatio(); const liquidityGivenUtilizationCap = this.getTotalSupply().mul( utilizationRatioLimit.minus(currentUtilizationRatio) ); const remainingDailyCap = caps.netWithdrawalIntervalDurationSeconds.eq(new Decimal(0)) ? new Decimal(U64_MAX) : caps.netWithdrawalCap.minus(caps.netWithdrawalCurrentValue); const remainingGlobalCap = caps.globalDebtCap.minus(caps.globalTotalBorrowed); const remainingOutsideEmodeCap = caps.debtOutsideEmodeCap.minus(caps.borrowedOutsideEmode); const available = elevationGroups.map((elevationGroup) => { if (elevationGroup === 0) { const availableInCrossMode = Decimal.min( positiveOrZero(liquidityAvailable), positiveOrZero(remainingOutsideEmodeCap), positiveOrZero(remainingDailyCap), positiveOrZero(remainingGlobalCap), positiveOrZero(liquidityGivenUtilizationCap) ); return availableInCrossMode; } else { let remainingInsideEmodeCaps = new Decimal(0); const capsGivenEgroup = caps.debtAgainstCollateralReserveCaps.filter( (x) => x.elevationGroup === elevationGroup ); if (capsGivenEgroup.length > 0) { remainingInsideEmodeCaps = Decimal.min( ...capsGivenEgroup.map((x) => { // check reserve is part of collReserves array if (collateralReserves.find((collateralReserve) => collateralReserve === x.collateralReserve)) { return x.maxDebt.minus(x.currentValue); } else { return new Decimal(U64_MAX); } }) ); } return Decimal.min( positiveOrZero(liquidityAvailable), positiveOrZero(remainingInsideEmodeCaps), positiveOrZero(remainingDailyCap), positiveOrZero(remainingGlobalCap), positiveOrZero(liquidityGivenUtilizationCap) ); } }); return available; } } const truncateBorrowCurve = (points: CurvePointFields[]): [number, number][] => { const curve: [number, number][] = []; for (const { utilizationRateBps, borrowRateBps } of points) { curve.push([utilizationRateBps / ONE_HUNDRED_PCT_IN_BPS, borrowRateBps / ONE_HUNDRED_PCT_IN_BPS]); if (utilizationRateBps === ONE_HUNDRED_PCT_IN_BPS) { break; } } return curve; }; export async function createReserveIxs( rpc: Rpc, owner: TransactionSigner, ownerLiquiditySource: Address, lendingMarket: Address, liquidityMint: Address, liquidityMintTokenProgram: Address, reserveAddress: TransactionSigner, programId: Address ): Promise { const size = BigInt(Reserve.layout.span + 8); const createReserveIx = getCreateAccountInstruction({ payer: owner, space: size, lamports: await rpc.getMinimumBalanceForRentExemption(size).send(), programAddress: programId, newAccount: reserveAddress, }); const { liquiditySupplyVault, collateralMint, collateralSupplyVault, feeVault } = await reservePdas( programId, reserveAddress.address ); const [lendingMarketAuthority] = await lendingMarketAuthPda(lendingMarket, programId); const accounts: InitReserveAccounts = { signer: owner, lendingMarket: lendingMarket, lendingMarketAuthority: lendingMarketAuthority, reserve: reserveAddress.address, reserveLiquidityMint: liquidityMint, reserveLiquiditySupply: liquiditySupplyVault, feeReceiver: feeVault, reserveCollateralMint: collateralMint, reserveCollateralSupply: collateralSupplyVault, initialLiquiditySource: ownerLiquiditySource, liquidityTokenProgram: liquidityMintTokenProgram, collateralTokenProgram: TOKEN_PROGRAM_ADDRESS, systemProgram: SYSTEM_PROGRAM_ADDRESS, rent: SYSVAR_RENT_ADDRESS, }; const initReserveIx = initReserve(accounts, undefined, programId); return [createReserveIx, initReserveIx]; } export async function updateReserveConfigIx( signer: TransactionSigner, marketAddress: Address, reserveAddress: Address, mode: UpdateConfigModeKind, value: Uint8Array, programId: Address, skipConfigIntegrityValidation: boolean = false ): Promise { const args: UpdateReserveConfigArgs = { mode, value, skipConfigIntegrityValidation, }; const globalConfig = await globalConfigPda(programId); const accounts: UpdateReserveConfigAccounts = { signer, lendingMarket: marketAddress, reserve: reserveAddress, globalConfig, }; return updateReserveConfig(args, accounts, undefined, programId); } export const RESERVE_CONFIG_UPDATER = new ConfigUpdater(UpdateConfigMode.fromDecoded, ReserveConfig, (config) => ({ [UpdateConfigMode.UpdateLoanToValuePct.kind]: config.loanToValuePct, [UpdateConfigMode.UpdateMaxLiquidationBonusBps.kind]: config.maxLiquidationBonusBps, [UpdateConfigMode.UpdateLiquidationThresholdPct.kind]: config.liquidationThresholdPct, [UpdateConfigMode.UpdateProtocolLiquidationFee.kind]: config.protocolLiquidationFeePct, [UpdateConfigMode.UpdateProtocolTakeRate.kind]: config.protocolTakeRatePct, [UpdateConfigMode.UpdateFeesOriginationFee.kind]: config.fees.originationFeeSf, [UpdateConfigMode.UpdateFeesFlashLoanFee.kind]: config.fees.flashLoanFeeSf, [UpdateConfigMode.DeprecatedUpdateFeesReferralFeeBps.kind]: [], // deprecated [UpdateConfigMode.UpdateDepositLimit.kind]: config.depositLimit, [UpdateConfigMode.UpdateBorrowLimit.kind]: config.borrowLimit, [UpdateConfigMode.UpdateTokenInfoLowerHeuristic.kind]: config.tokenInfo.heuristic.lower, [UpdateConfigMode.UpdateTokenInfoUpperHeuristic.kind]: config.tokenInfo.heuristic.upper, [UpdateConfigMode.UpdateTokenInfoExpHeuristic.kind]: config.tokenInfo.heuristic.exp, [UpdateConfigMode.UpdateTokenInfoTwapDivergence.kind]: config.tokenInfo.maxTwapDivergenceBps, [UpdateConfigMode.UpdateTokenInfoScopeTwap.kind]: config.tokenInfo.scopeConfiguration.twapChain, [UpdateConfigMode.UpdateTokenInfoScopeChain.kind]: config.tokenInfo.scopeConfiguration.priceChain, [UpdateConfigMode.UpdateTokenInfoName.kind]: config.tokenInfo.name, [UpdateConfigMode.UpdateTokenInfoPriceMaxAge.kind]: config.tokenInfo.maxAgePriceSeconds, [UpdateConfigMode.UpdateTokenInfoTwapMaxAge.kind]: config.tokenInfo.maxAgeTwapSeconds, [UpdateConfigMode.UpdateScopePriceFeed.kind]: config.tokenInfo.scopeConfiguration.priceFeed, [UpdateConfigMode.UpdatePythPrice.kind]: config.tokenInfo.pythConfiguration.price, [UpdateConfigMode.UpdateSwitchboardFeed.kind]: config.tokenInfo.switchboardConfiguration.priceAggregator, [UpdateConfigMode.UpdateSwitchboardTwapFeed.kind]: config.tokenInfo.switchboardConfiguration.twapAggregator, [UpdateConfigMode.UpdateBorrowRateCurve.kind]: config.borrowRateCurve, [UpdateConfigMode.UpdateEntireReserveConfig.kind]: [], // technically `config` would be a valid thing here, but we actually do NOT want entire config update among ixs produced for field-by-field updates [UpdateConfigMode.UpdateDebtWithdrawalCap.kind]: new CompositeConfigItem( config.debtWithdrawalCap.configCapacity, config.debtWithdrawalCap.configIntervalLengthSeconds ), [UpdateConfigMode.UpdateDepositWithdrawalCap.kind]: new CompositeConfigItem( config.depositWithdrawalCap.configCapacity, config.depositWithdrawalCap.configIntervalLengthSeconds ), [UpdateConfigMode.DeprecatedUpdateDebtWithdrawalCapCurrentTotal.kind]: [], // deprecated [UpdateConfigMode.DeprecatedUpdateDepositWithdrawalCapCurrentTotal.kind]: [], // deprecated [UpdateConfigMode.UpdateBadDebtLiquidationBonusBps.kind]: config.badDebtLiquidationBonusBps, [UpdateConfigMode.UpdateMinLiquidationBonusBps.kind]: config.minLiquidationBonusBps, [UpdateConfigMode.UpdateDeleveragingMarginCallPeriod.kind]: config.deleveragingMarginCallPeriodSecs, [UpdateConfigMode.UpdateBorrowFactor.kind]: config.borrowFactorPct, [UpdateConfigMode.DeprecatedUpdateAssetTier.kind]: [], [UpdateConfigMode.UpdateElevationGroup.kind]: config.elevationGroups, [UpdateConfigMode.UpdateDeleveragingThresholdDecreaseBpsPerDay.kind]: config.deleveragingThresholdDecreaseBpsPerDay, [UpdateConfigMode.DeprecatedUpdateMultiplierSideBoost.kind]: [], // deprecated [UpdateConfigMode.DeprecatedUpdateMultiplierTagBoost.kind]: [], // deprecated [UpdateConfigMode.UpdateReserveStatus.kind]: config.status, [UpdateConfigMode.UpdateFarmCollateral.kind]: [], // the farm fields live on the `Reserve` level... [UpdateConfigMode.UpdateFarmDebt.kind]: [], // ...so we are not concerned with them in the `ReserveConfig`'s field-by-field update tx [UpdateConfigMode.UpdateDisableUsageAsCollateralOutsideEmode.kind]: config.disableUsageAsCollOutsideEmode, [UpdateConfigMode.UpdateBlockBorrowingAboveUtilizationPct.kind]: config.utilizationLimitBlockBorrowingAbovePct, [UpdateConfigMode.UpdateBlockPriceUsage.kind]: config.tokenInfo.blockPriceUsage, [UpdateConfigMode.UpdateBorrowLimitOutsideElevationGroup.kind]: config.borrowLimitOutsideElevationGroup, [UpdateConfigMode.UpdateBorrowLimitsInElevationGroupAgainstThisReserve.kind]: config.borrowLimitAgainstThisCollateralInElevationGroup, [UpdateConfigMode.UpdateHostFixedInterestRateBps.kind]: config.hostFixedInterestRateBps, [UpdateConfigMode.UpdateAutodeleverageEnabled.kind]: config.autodeleverageEnabled, [UpdateConfigMode.UpdateDeleveragingBonusIncreaseBpsPerDay.kind]: config.deleveragingBonusIncreaseBpsPerDay, [UpdateConfigMode.UpdateProtocolOrderExecutionFee.kind]: config.protocolOrderExecutionFeePct, [UpdateConfigMode.UpdateProposerAuthorityLock.kind]: config.proposerAuthorityLocked, [UpdateConfigMode.UpdateMinDeleveragingBonusBps.kind]: config.minDeleveragingBonusBps, [UpdateConfigMode.UpdateBlockCTokenUsage.kind]: config.blockCtokenUsage, [UpdateConfigMode.UpdateDebtMaturityTimestamp.kind]: config.debtMaturityTimestamp, [UpdateConfigMode.UpdateDebtTermSeconds.kind]: config.debtTermSeconds, })); export const ENTIRE_RESERVE_CONFIG_UPDATER = new PriorityOrderedConfigUpdater(RESERVE_CONFIG_UPDATER); export const GLOBAL_ADMIN_ONLY_MODES = new Set([ UpdateConfigMode.UpdateProtocolTakeRate.discriminator, UpdateConfigMode.UpdateProtocolLiquidationFee.discriminator, UpdateConfigMode.UpdateHostFixedInterestRateBps.discriminator, UpdateConfigMode.UpdateProtocolOrderExecutionFee.discriminator, UpdateConfigMode.UpdateFeesOriginationFee.discriminator, UpdateConfigMode.UpdateFeesFlashLoanFee.discriminator, UpdateConfigMode.UpdateBlockCTokenUsage.discriminator, ]); export function isGlobalAdminOnly(mode: UpdateConfigModeKind): boolean { return GLOBAL_ADMIN_ONLY_MODES.has(mode.discriminator); } export type ReserveConfigUpdateIx = { ix: Instruction; requiresGlobalAdmin: boolean; }; export function parseForChangesReserveConfigAndGetIxs( marketWithAddress: MarketWithAddress, reserve: Reserve | undefined, reserveAddress: Address, reserveConfig: ReserveConfig, programId: Address, lendingMarketOwner: TransactionSigner = noopSigner(marketWithAddress.state.lendingMarketOwner), globalAdminSigner?: TransactionSigner ): Promise { const currentConfig = reserve?.config ?? defaultReserveConfig(); const encodedConfigUpdates = ENTIRE_RESERVE_CONFIG_UPDATER.encodeAllUpdates( currentConfig, reserveConfig, buildReserveConfigPriority(currentConfig, reserveConfig) ); const filteredUpdates = encodedConfigUpdates.filter((encodedConfigUpdate) => { if (isGlobalAdminOnly(encodedConfigUpdate.mode) && !globalAdminSigner) { console.warn( `WARN: Skipping ${encodedConfigUpdate.mode.kind}. Global admin must update this parameter separately.` ); return false; } return true; }); return Promise.all( filteredUpdates.map(async (encodedConfigUpdate) => { const requiresGlobalAdmin = isGlobalAdminOnly(encodedConfigUpdate.mode); const signer = requiresGlobalAdmin ? globalAdminSigner! : lendingMarketOwner; const ix = await updateReserveConfigIx( signer, marketWithAddress.address, reserveAddress, encodedConfigUpdate.mode, encodedConfigUpdate.value, programId, shouldSkipValidation(encodedConfigUpdate.mode, reserve) ); return { ix, requiresGlobalAdmin }; }) ); } export type ReserveWithAddress = { address: Address; state: Reserve; }; // Updating the deposit/borrow limit will automatically unblock usage and force validation inside the smart contract const VALIDATED_DISCRIMINATORS = [ UpdateConfigMode.UpdateDepositLimit.discriminator, UpdateConfigMode.UpdateBorrowLimit.discriminator, ]; export function shouldSkipValidation(mode: UpdateConfigModeKind, reserve: Reserve | undefined): boolean { if (VALIDATED_DISCRIMINATORS.includes(mode.discriminator)) { return false; } if (reserve == undefined) { return true; } const isUsed = reserve.liquidity.availableAmount.gtn(MIN_INITIAL_DEPOSIT) || reserve.liquidity.borrowedAmountSf.gtn(0) || reserve.collateral.mintTotalSupply.gtn(MIN_INITIAL_DEPOSIT); const isUsageBlocked = reserve.config.depositLimit.isZero() && reserve.config.borrowLimit.isZero(); return isUsageBlocked && !isUsed; } /** * Returns a ReserveConfig matching the on-chain defaults after init_reserve * (status = Hidden, everything else zeroed). * Used as the baseline for diffing when no existing reserve config is available * (reserve does not exist on-chain yet) */ function defaultReserveConfig(): ReserveConfig { const layout = ReserveConfig.layout(); const zeroed = ReserveConfig.fromDecoded(layout.decode(Buffer.alloc(layout.span))); return new ReserveConfig({ ...zeroed, status: ReserveStatusEnum.Hidden.discriminator }); } export function buildReserveConfigPriority(previous: ReserveConfig | undefined, changed: ReserveConfig) { const currentLiquidationThreshold = previous?.liquidationThresholdPct ?? 0; const liquidationThresholdIncreasing = changed.liquidationThresholdPct > currentLiquidationThreshold; const autodeleverageDisabling = (previous?.autodeleverageEnabled ?? 0) !== 0 && changed.autodeleverageEnabled === 0; return (mode: UpdateConfigModeKind) => priorityOf(mode, liquidationThresholdIncreasing, autodeleverageDisabling); } // Lowest priority gets updated first export function priorityOf( mode: UpdateConfigModeKind, liquidationThresholdIncreasing: boolean = false, autodeleverageDisabling: boolean = false ): number { switch (mode.discriminator) { case UpdateConfigMode.UpdateScopePriceFeed.discriminator: return 0; case UpdateConfigMode.UpdateTokenInfoScopeTwap.discriminator: case UpdateConfigMode.UpdateTokenInfoScopeChain.discriminator: case UpdateConfigMode.UpdateTokenInfoLowerHeuristic.discriminator: case UpdateConfigMode.UpdateTokenInfoUpperHeuristic.discriminator: case UpdateConfigMode.UpdateTokenInfoExpHeuristic.discriminator: case UpdateConfigMode.UpdateTokenInfoTwapDivergence.discriminator: case UpdateConfigMode.UpdateTokenInfoName.discriminator: case UpdateConfigMode.UpdateTokenInfoPriceMaxAge.discriminator: case UpdateConfigMode.UpdateTokenInfoTwapMaxAge.discriminator: case UpdateConfigMode.UpdatePythPrice.discriminator: case UpdateConfigMode.UpdateSwitchboardFeed.discriminator: case UpdateConfigMode.UpdateSwitchboardTwapFeed.discriminator: return 0; // When disabling autodeleverage, it must be disabled before params can be zeroed out; // when enabling, params must be set first (non-zero) before autodeleverage can be enabled case UpdateConfigMode.UpdateDeleveragingBonusIncreaseBpsPerDay.discriminator: case UpdateConfigMode.UpdateDeleveragingMarginCallPeriod.discriminator: case UpdateConfigMode.UpdateDeleveragingThresholdDecreaseBpsPerDay.discriminator: return priorityOf(new UpdateConfigMode.UpdateAutodeleverageEnabled()) + (autodeleverageDisabling ? 1 : -1); case UpdateConfigMode.UpdateAutodeleverageEnabled.discriminator: return 4; case UpdateConfigMode.UpdateBorrowFactor.discriminator: return 6; case UpdateConfigMode.UpdateLoanToValuePct.discriminator: return 8; // LiquidationThreshold >= LTV must always hold // If liquidation threshold is increasing, update it first // All other cases, we update LTV first case UpdateConfigMode.UpdateLiquidationThresholdPct.discriminator: return priorityOf(new UpdateConfigMode.UpdateLoanToValuePct()) + (liquidationThresholdIncreasing ? -1 : 1); // Always update last bc we cannot skip validation case UpdateConfigMode.UpdateElevationGroup.discriminator: case UpdateConfigMode.UpdateBorrowLimitsInElevationGroupAgainstThisReserve.discriminator: return 62; case UpdateConfigMode.UpdateDepositLimit.discriminator: return 63; case UpdateConfigMode.UpdateBorrowLimit.discriminator: return 63; default: return 10; } }


---

## Source: obligation.ts (premières 300 lignes)

/* eslint-disable max-classes-per-file */
import { Address, none, Option, Slot, some } from '@solana/kit';
import Decimal from 'decimal.js';
import { KaminoReserve } from './reserve';
import { Obligation } from '../@codegen/klend/accounts';
import { ElevationGroupDescription, KaminoMarket } from './market';
import BN from 'bn.js';
import { bfToDecimal, Fraction } from './fraction';
import {
  ObligationCollateral,
  ObligationCollateralFields,
  ObligationLiquidity,
  ObligationLiquidityFields,
} from '../@codegen/klend/types';
import { positiveOrZero, valueOrZero } from './utils';
import {
  DEFAULT_PUBLIC_KEY,
  getObligationPdaWithArgs,
  getObligationType,
  isNotNullPubkey,
  ObligationType,
  TOTAL_NUMBER_OF_IDS_TO_CHECK,
  U64_MAX,
} from '../utils';
import { ActionType } from './action';
import { KaminoObligationOrder } from './obligationOrder';

export type Position = {
  reserveAddress: Address;
  mintAddress: Address;
  mintFactor: Decimal;
  /**
   * Amount of tokens in lamports, including decimal places for interest accrued (no borrow factor weighting)
   */
  amount: Decimal;
  /**
   * Market value of the position in USD (no borrow factor weighting)
   */
  marketValueRefreshed: Decimal;
};

export type PositionChange = {
  reserveAddress: Address;
  amountChangeLamports: Decimal;
};

export type ObligationStats = {
  userTotalDeposit: Decimal;
  userTotalCollateralDeposit: Decimal;
  userTotalLiquidatableDeposit: Decimal;
  userTotalBorrow: Decimal;
  userTotalBorrowBorrowFactorAdjusted: Decimal;
  borrowLimit: Decimal;
  borrowLiquidationLimit: Decimal;
  borrowUtilization: Decimal;
  netAccountValue: Decimal;

  /**
   * The obligation's current LTV, *suitable for UI display*.
   *
   * Technically, this is a ratio:
   * - of a sum of all borrows' values multiplied by reserves' borrowFactor (i.e. `userTotalBorrowBorrowFactorAdjusted`)
   * - to a sum of values of all deposits having reserve's loanToValue > 0 (i.e. `userTotalCollateralDeposit`)
   *
   * Please note that this is different from the smart contract's definition of LTV (which divides by a sum of values
   * of strictly all deposits, i.e. `userTotalDeposit`). Some parts of the SDK (e.g. obligation orders) need to use the
   * smart contract's LTV definition.
   */
  loanToValue: Decimal;

  /**
   * The LTV at which the obligation becomes subject to liquidation, *suitable for UI display*.
   *
   * Technically, this is a ratio:
   * - of a sum of values of all deposits multiplied by reserves' liquidationLtv (i.e. `borrowLiquidationLimit`)
   * - to a sum of values of all deposits having reserve's liquidationLtv > 0 (i.e. `userTotalLiquidatableDeposit`)
   *
   * Please note that this is different from the smart contract's definition of liquidation LTV (which divides by a sum
   * of values of strictly all deposits, i.e. `userTotalDeposit`). Some parts of the SDK (e.g. obligation orders) need
   * to use the smart contract's LTV definition.
   */
  liquidationLtv: Decimal;

  leverage: Decimal;
  potentialElevationGroupUpdate: number;
};

interface BorrowStats {
  borrows: Map; userTotalBorrow: Decimal; userTotalBorrowBorrowFactorAdjusted: Decimal; positions: number; } interface DepositStats { deposits: Map; userTotalDeposit: Decimal; userTotalCollateralDeposit: Decimal; userTotalLiquidatableDeposit: Decimal; borrowLimit: Decimal; liquidationLtv: Decimal; borrowLiquidationLimit: Decimal; } export class KaminoObligation { obligationAddress: Address; state: Obligation; /** * Deposits stored in a map of reserve address to position */ deposits: Map; /** * Borrows stored in a map of reserve address to position */ borrows: Map; refreshedStats: ObligationStats; obligationTag: number; /** * Initialise a new Obligation from the deserialized state * @param market * @param obligationAddress * @param obligation * @param collateralExchangeRates - rates from the market by reserve address, will be calculated if not provided * @param cumulativeBorrowRates - rates from the market by reserve address, will be calculated if not provided */ constructor( market: KaminoMarket, obligationAddress: Address, obligation: Obligation, collateralExchangeRates: Map, cumulativeBorrowRates: Map ) { this.obligationAddress = obligationAddress; this.state = obligation; const { borrows, deposits, refreshedStats } = this.calculatePositions( market, obligation.deposits, obligation.borrows, obligation.elevationGroup, collateralExchangeRates, cumulativeBorrowRates ); this.deposits = deposits; this.borrows = borrows; this.refreshedStats = refreshedStats; this.obligationTag = obligation.tag.toNumber(); } async getObligationId( market: KaminoMarket, mintAddress1: Option = none(), mintAddress2: Option = none() ) { if (this.state.lendingMarket !== market.getAddress()) { throw new Error('Obligation does not belong to this market'); } let obligationId: number | undefined; const type = getObligationType(market, this.obligationTag, mintAddress1, mintAddress2); const baseArgs = type.toArgs(); for (let i = 0; i < TOTAL_NUMBER_OF_IDS_TO_CHECK; i++) { const pda = await getObligationPdaWithArgs( market.getAddress(), this.state.owner, { ...baseArgs, id: i, }, market.programId ); if (pda === this.obligationAddress) { obligationId = i; break; } } if (obligationId === undefined) { throw new Error(`obligation id not found for obligation ${this.obligationAddress.toString()}`); } return obligationId; } static async load(kaminoMarket: KaminoMarket, obligationAddress: Address): Promise { const res = await kaminoMarket.getRpc().getAccountInfo(obligationAddress, { encoding: 'base64' }).send(); if (!res.value) { return null; } const accInfo = res.value; if (accInfo.owner !== kaminoMarket.programId) { throw new Error("account doesn't belong to this program"); } const obligation = Obligation.decode(Buffer.from(accInfo.data[0], 'base64')); if (obligation === null) { return null; } const { collateralExchangeRates, cumulativeBorrowRates } = KaminoObligation.getRatesForObligation( kaminoMarket, obligation, res.context.slot ); return new KaminoObligation( kaminoMarket, obligationAddress, obligation, collateralExchangeRates, cumulativeBorrowRates ); } static async loadAll( kaminoMarket: KaminoMarket, obligationAddresses: Address[], slot?: Slot ): Promise<(KaminoObligation | null)[]> { let currentSlot = slot; let obligations: (Obligation | null)[]; if (!currentSlot) { [currentSlot, obligations] = await Promise.all([ kaminoMarket.getRpc().getSlot().send(), Obligation.fetchMultiple(kaminoMarket.getRpc(), obligationAddresses, kaminoMarket.programId), ]); } else { obligations = await Obligation.fetchMultiple(kaminoMarket.getRpc(), obligationAddresses, kaminoMarket.programId); } const cumulativeBorrowRates = new Map(); const collateralExchangeRates = new Map(); for (const obligation of obligations) { if (obligation !== null) { KaminoObligation.addRatesForObligation( kaminoMarket, obligation, collateralExchangeRates, cumulativeBorrowRates, currentSlot ); } } return obligations.map((obligation, i) => { if (obligation === null) { return null; } return new KaminoObligation( kaminoMarket, obligationAddresses[i], obligation, collateralExchangeRates, cumulativeBorrowRates ); }); } /** * @returns the obligation borrows as a list */ getBorrows(): Array { return [...this.borrows.values()]; } /** * @returns the obligation borrows as a list */ getDeposits(): Array { return [...this.deposits.values()]; } /** * Returns obligation orders (including the null ones, i.e. non-active positions in the orders' array). */ getOrders(): Array { return this.state.obligationOrders.map((order) => KaminoObligationOrder.fromState(order)); } /** * Returns active obligation orders (i.e. ones that *may* have their condition met). */ getActiveOrders(): Array { return this.getOrders().filter((order) => order !== null); } /** * @returns the total deposited value of the obligation (sum of all deposits) */ getDepositedValue(): Decimal { return new Fraction(this.state.depositedValueSf).toDecimal(); } /** * @returns the total borrowed value of the obligation (sum of all borrows -- no borrow factor) */ getBorrowedMarketValue(): Decimal { return new Fraction(this.state.borrowedAssetsMarketValueSf).toDecimal(); } /** * @returns the total borrowed value of the obligation (sum of all borrows -- with borrow factor weighting) */ getBorrowedMarketValueBFAdjusted(): Decimal { return new Fraction(this.state.borrowFactorAdjustedDebtValueSf).toDecimal(); } /** * @returns total borrow power of the obligation, relative to max LTV of each asset's reserve */ getMaxAllowedBorrowValue(): Decimal { return new Fraction(this.state.allowedBorrowValueSf).toDecimal(); } /** * @returns the borrow value at which the obligation gets liquidatable * (relative to the liquidation threshold of each asset's reserve) */ getUnhealthyBorrowValue(): Decimal { return new Fraction(this.state.unhealthyBorrowValueSf).toDecimal(); } /** * * @returns Market value of the deposit in the specified obligation collateral/deposit asset (USD) */ getDepositMarketValue(deposit: ObligationCollateral): Decimal { return new Fraction(deposit.marketValueSf).toDecimal(); } getBorrowByReserve(reserve: Address): Position | undefined { return this.borrows.get(reserve); } getDepositByReserve(reserve: Address): Position | undefined { return this.deposits.get(reserve); } getBorrowByMint(mint: Address): Position | undefined { for (const value of this.borrows.values()) { if (value.mintAddress === mint) { return value; } } return undefined; } getBorrowAmountByReserve(reserve: KaminoReserve): Decimal { const amountLamports = this.getBorrowByMint(reserve.getLiquidityMint())?.amount ?? new Decimal(0); return amountLamports.div(reserve.getMintFactor()); } getDepositByMint(mint: Address): Position | undefined { for (const value of this.deposits.values()) { if (value.mintAddress === mint) { return value; } } return undefined; } getDepositAmountByReserve(reserve: KaminoReserve): Decimal { const amountLamports = this.getDepositByMint(reserve.getLiquidityMint())?.amount ?? new Decimal(0); return amountLamports.div(reserve.getMintFactor()); } /** * * @returns Market value of the borrow in the specified obligation liquidity/borrow asset (USD) (no borrow factor weighting) */ getBorrowMarketValue(borrow: ObligationLiquidity): Decimal { return new Fraction(borrow.marketValueSf).toDecimal(); } /** * * @returns Market value of the borrow in the specified obligation liquidity/borrow asset (USD) (with borrow factor weighting) */ getBorrowMarketValueBFAdjusted(borrow: ObligationLiquidity): Decimal { return new Fraction(borrow.borrowFactorAdjustedMarketValueSf).toDecimal(); } /** * Calculates the current ratio of borrowed value to deposited value (taking *all* deposits into account). * * Please note that the denominator here is different from the one found in `refreshedStats`: * - the {@link ObligationStats#loanToValue} contains a value appropriate for display on the UI (i.e. taking into * account *only* the deposits having `reserve.loanToValue > 0`). * - the computation below follows the logic used by the KLend smart contract, and is appropriate e.g. for evaluating * LTV-based obligation orders. */ loanToValue(): Decimal { if (this.refreshedStats.userTotalDeposit.eq(0)) { return new Decimal(0); } return this.refreshedStats.userTotalBorrowBorrowFactorAdjusted.div(this.refreshedStats.userTotalDeposit); } /** * Calculates the ratio of borrowed value to deposited value (taking *all* deposits into account) at which the * obligation is subject to liquidation. * * Please note that the denominator here is different from the one found in `refreshedStats`: * - the {@link ObligationStats#liquidationLtv} contains a value appropriate for display on the UI (i.e. taking into * account *only* the deposits having `reserve.liquidationLtv > 0`). * - the computation below follows the logic used by the KLend smart contract, and is appropriate e.g. for evaluating * LTV-based obligation orders. */ liquidationLtv(): Decimal { if (this.refreshedStats.userTotalDeposit.eq(0)) { return new Decimal(0); } return this.refreshedStats.borrowLiquidationLimit.div(this.refreshedStats.userTotalDeposit); } /** * Calculate the current ratio of borrowed value to deposited value, disregarding the borrow factor. */ noBfLoanToValue(): Decimal { if (this.refreshedStats.userTotalDeposit.eq(0)) { return new Decimal(0); } return this.refreshedStats.userTotalBorrow.div(this.refreshedStats.userTotalDeposit); } /** * @returns the total number of positions (deposits + borrows) */ getNumberOfPositions(): number { return this.deposits.size + this.borrows.size; } getNetAccountValue(): Decimal { return this.refreshedStats.netAccountValue; } getReferrer(): Option { if (this.state.referrer === DEFAULT_PUBLIC_KEY) { return none(); } return some(this.state.referrer); } /** * Get the loan to value and liquidation loan to value for a collateral token reserve as ratios, accounting for the obligation elevation group if it is active */ public getLtvForReserve(market: KaminoMarket, reserveAddress: Address): { maxLtv: Decimal; liquidationLtv: Decimal } { return KaminoObligation.getLtvForReserve( market, market.getExistingReserveByAddress(reserveAddress), this.state.elevationGroup ); } /** * @returns the potential elevation groups the obligation qualifies for */ getElevationGroups(kaminoMarket: KaminoMarket): Array { const reserves = new Map(); for (const deposit of this.state.deposits.values()) { if (isNotNullPubkey(deposit.depositReserve) && !reserves.has(deposit.depositReserve)) { reserves.set(deposit.depositReserve, kaminoMarket.getReserveByAddress(deposit.depositReserve)!); } } for (const borrow of this.state.borrows.values()) { if (isNotNullPubkey(borrow.borrowReserve) && !reserves.has(borrow.borrowReserve)) { reserves.set(borrow.borrowReserve, kaminoMarket.getReserveByAddress(borrow.borrowReserve)!); } } return KaminoObligation.getElevationGroupsForReserves([...reserves.values()]); } static getElevationGroupsForReserves(reserves: Array): Array { const elevationGroupsCounts = new Map(); for (const reserve of reserves) { for (const elevationGroup of reserve.state.config.elevationGroups) { if (elevationGroup !== 0) { const count = elevationGroupsCounts.get(elevationGroup); if (count) { elevationGroupsCounts.set(elevationGroup, count + 1); } else { elevationGroupsCounts.set(elevationGroup, 1); } } } } const activeElevationGroups = new Array(); for (const [group, count] of elevationGroupsCounts.entries()) { if (count === reserves.length) { activeElevationGroups.push(group); } } return activeElevationGroups; } simulateDepositChange( obligationDeposits: ObligationCollateral[], depositChange: PositionChange, collateralExchangeRates: Map ): ObligationCollateral[] { const newDeposits: ObligationCollateral[] = []; const depositIndex = obligationDeposits.findIndex( (deposit) => deposit.depositReserve === depositChange.reserveAddress ); // Always copy the previous deposits and modify the changeReserve one if it exists for (let i = 0; i < obligationDeposits.length; i++) { if (obligationDeposits[i].depositReserve === depositChange.reserveAddress) { const coll: ObligationCollateralFields = { ...obligationDeposits[i] }; const exchangeRate = collateralExchangeRates.get(depositChange.reserveAddress)!; const changeInCollateral = new Decimal(depositChange.amountChangeLamports).mul(exchangeRate).toFixed(0); const updatedDeposit = new Decimal(obligationDeposits[i].depositedAmount.toNumber()).add(changeInCollateral); coll.depositedAmount = new BN(positiveOrZero(updatedDeposit).toString()); newDeposits.push(new ObligationCollateral(coll)); } else { newDeposits.push(obligationDeposits[i]); } } if (depositIndex === -1) { // If the reserve is not in the obligation, we add it const firstBorrowIndexAvailable = obligationDeposits.findIndex( (deposit) => deposit.depositReserve === DEFAULT_PUBLIC_KEY ); if (firstBorrowIndexAvailable === -1) { throw new Error('No available borrows to modify'); } const coll: ObligationCollateralFields = { ...obligationDeposits[firstBorrowIndexAvailable] }; const exchangeRate = collateralExchangeRates.get(depositChange.reserveAddress)!; const changeInCollateral = new Decimal(depositChange.amountChangeLamports).mul(exchangeRate).toFixed(0); coll.depositedAmount = new BN(positiveOrZero(new Decimal(changeInCollateral)).toString()); coll.depositReserve = depositChange.reserveAddress; newDeposits[firstBorrowIndexAvailable] = new ObligationCollateral(coll); } return newDeposits; } simulateBorrowChange( obligationBorrows: ObligationLiquidity[], borrowChange: PositionChange, cumulativeBorrowRate: Decimal ): ObligationLiquidity[] { const newBorrows: ObligationLiquidity[] = []; const borrowIndex = obligationBorrows.findIndex((borrow) => borrow.borrowReserve === borrowChange.reserveAddress); // Always copy the previous borrows and modify the changeReserve one if it exists for (let i = 0; i < obligationBorrows.length; i++) { if (obligationBorrows[i].borrowReserve === borrowChange.reserveAddress) { const borrow: ObligationLiquidityFields = { ...obligationBorrows[borrowIndex] }; const newBorrowedAmount: Decimal = new Fraction(borrow.borrowedAmountSf) .toDecimal() .add(borrowChange.amountChangeLamports); const newBorrowedAmountSf = Fraction.fromDecimal(positiveOrZero(newBorrowedAmount)).getValue(); borrow.borrowedAmountSf = newBorrowedAmountSf; newBorrows.push(new ObligationLiquidity(borrow)); } else { newBorrows.push(obligationBorrows[i]); } } if (borrowIndex === -1) { // If the reserve is not in the obligation, we add it const firstBorrowIndexAvailable = obligationBorrows.findIndex( (borrow) => borrow.borrowReserve === DEFAULT_PUBLIC_KEY ); if (firstBorrowIndexAvailable === -1) { throw new Error('No available borrows to modify'); } const borrow: ObligationLiquidityFields = { ...obligationBorrows[firstBorrowIndexAvailable] }; borrow.borrowedAmountSf = Fraction.fromDecimal(new Decimal(borrowChange.amountChangeLamports)).getValue(); borrow.borrowReserve = borrowChange.reserveAddress; borrow.cumulativeBorrowRateBsf = { padding: [], value: [Fraction.fromDecimal(cumulativeBorrowRate).getValue(), new BN(0), new BN(0), new BN(0)], }; newBorrows[firstBorrowIndexAvailable] = new ObligationLiquidity(borrow); } return newBorrows; } /** * Calculate the newly modified stats of the obligation */ // TODO: Shall we set up position limits? getSimulatedObligationStats(params: { amountCollateral?: Decimal; amountDebt?: Decimal; action: ActionType; mintCollateral?: Address; mintDebt?: Address; market: KaminoMarket; reserves: Map; slot: Slot; elevationGroupOverride?: number; }): { stats: ObligationStats; deposits: Map; borrows: Map; } { const { amountCollateral, amountDebt, action, mintCollateral, mintDebt, market } = params; let newStats = { ...this.refreshedStats }; const collateralReservePk = mintCollateral ? market.getReserveByMint(mintCollateral)!.address : undefined; const debtReservePk = mintDebt ? market.getReserveByMint(mintDebt)!.address : undefined; const additionalReserves: Address[] = []; if (collateralReservePk !== undefined) { additionalReserves.push(collateralReservePk); } if (debtReservePk !== undefined) { additionalReserves.push(debtReservePk); } const { collateralExchangeRates } = KaminoObligation.getRatesForObligation( market, this.state, params.slot, additionalReserves ); const elevationGroup = params.elevationGroupOverride ?? this.state.elevationGroup; let newDeposits: Map = new Map([...this.deposits.entries()]); let newBorrows: Map = new Map([...this.borrows.entries()]); // Any action can impact both deposit stats and borrow stats if elevation group is changed // so we have to recalculate the entire position, not just an updated deposit or borrow // as both LTVs and borrow factors can change, affecting all calcs const debtReserveCumulativeBorrowRate = mintDebt ? market.getReserveByMint(mintDebt)!.getCumulativeBorrowRate() : undefined; let newObligationDeposits = this.state.deposits; let newObligationBorrows = this.state.borrows; switch (action) { case 'deposit': { if (amountCollateral === undefined || mintCollateral === undefined) { throw Error('amountCollateral & mintCollateral are required for deposit action'); } newObligationDeposits = this.simulateDepositChange( this.state.deposits, { reserveAddress: collateralReservePk!, amountChangeLamports: amountCollateral, }, collateralExchangeRates ); break; } case 'borrow': { if (amountDebt === undefined || mintDebt === undefined) { throw Error('amountDebt & mintDebt are required for borrow action'); } newObligationBorrows = this.simulateBorrowChange( this.state.borrows, { reserveAddress: debtReservePk!, amountChangeLamports: amountDebt, }, debtReserveCumulativeBorrowRate! ); break; } case 'repay': { if (amountDebt === undefined || mintDebt === undefined) { throw Error('amountDebt & mintDebt are required for repay action'); } newObligationBorrows = this.simulateBorrowChange( this.state.borrows, { reserveAddress: debtReservePk!, amountChangeLamports: amountDebt.neg(), }, debtReserveCumulativeBorrowRate! ); break; } case 'withdraw': { if (amountCollateral === undefined || mintCollateral === undefined) { throw Error('amountCollateral & mintCollateral are required for withdraw action'); } newObligationDeposits = this.simulateDepositChange( this.state.deposits, { reserveAddress: collateralReservePk!, amountChangeLamports: amountCollateral.neg(), }, collateralExchangeRates ); break; } case 'depositAndBorrow': { if ( amountCollateral === undefined || amountDebt === undefined || mintCollateral === undefined || mintDebt === undefined ) { throw Error('amountColl & amountDebt & mintCollateral & mintDebt are required for depositAndBorrow action'); } newObligationDeposits = this.simulateDepositChange( this.state.deposits, { reserveAddress: collateralReservePk!, amountChangeLamports: amountCollateral, }, collateralExchangeRates ); newObligationBorrows = this.simulateBorrowChange( this.state.borrows, { reserveAddress: debtReservePk!, amountChangeLamports: amountDebt, }, debtReserveCumulativeBorrowRate! ); break; } case 'repayAndWithdraw': { if ( amountCollateral === undefined || amountDebt === undefined || mintCollateral === undefined || mintDebt === undefined ) { throw Error('amountColl & amountDebt & mintCollateral & mintDebt are required for repayAndWithdraw action'); } newObligationDeposits = this.simulateDepositChange( this.state.deposits, { reserveAddress: collateralReservePk!, amountChangeLamports: amountCollateral.neg(), }, collateralExchangeRates ); newObligationBorrows = this.simulateBorrowChange( this.state.borrows, { reserveAddress: debtReservePk!, amountChangeLamports: amountDebt.neg(), }, debtReserveCumulativeBorrowRate! ); break; } default: { throw Error(`Invalid action type ${action} for getSimulatedObligationStats`); } } const { borrows, deposits, refreshedStats } = this.calculatePositions( market, newObligationDeposits, newObligationBorrows, elevationGroup, collateralExchangeRates, null ); newStats = refreshedStats; newDeposits = deposits; newBorrows = borrows; newStats.netAccountValue = newStats.userTotalDeposit.minus(newStats.userTotalBorrow); newStats.loanToValue = valueOrZero( newStats.userTotalBorrowBorrowFactorAdjusted.dividedBy(newStats.userTotalCollateralDeposit) ); newStats.leverage = valueOrZero(newStats.userTotalDeposit.dividedBy(newStats.netAccountValue)); return { stats: newStats, deposits: newDeposits, borrows: newBorrows, }; } /** * Calculates the stats of the obligation after a hypothetical collateral swap. */ getPostSwapCollObligationStats(params: { withdrawAmountLamports: Decimal; withdrawReserveAddress: Address; depositAmountLamports: Decimal; depositReserveAddress: Address; newElevationGroup: number; market: KaminoMarket; slot: Slot; }): ObligationStats { const { withdrawAmountLamports, withdrawReserveAddress, depositAmountLamports, depositReserveAddress, newElevationGroup, market, slot, } = params; const additionalReserves = [withdrawReserveAddress, depositReserveAddress].filter( (reserveAddress) => !market.isReserveInObligation(this, reserveAddress) ); const { collateralExchangeRates } = KaminoObligation.getRatesForObligation( market, this.state, slot, additionalReserves ); let newObligationDeposits = this.state.deposits; newObligationDeposits = this.simulateDepositChange( newObligationDeposits, { reserveAddress: withdrawReserveAddress, amountChangeLamports: withdrawAmountLamports.neg(), }, collateralExchangeRates ); newObligationDeposits = this.simulateDepositChange( newObligationDeposits, { reserveAddress: depositReserveAddress, amountChangeLamports: depositAmountLamports, }, collateralExchangeRates ); const { refreshedStats } = this.calculatePositions( market, newObligationDeposits, this.state.borrows, newElevationGroup, collateralExchangeRates, null ); const newStats = refreshedStats; newStats.netAccountValue = newStats.userTotalDeposit.minus(newStats.userTotalBorrow); newStats.loanToValue = valueOrZero( newStats.userTotalBorrowBorrowFactorAdjusted.dividedBy(newStats.userTotalCollateralDeposit) ); newStats.leverage = valueOrZero(newStats.userTotalDeposit.dividedBy(newStats.netAccountValue)); return newStats; } estimateObligationInterestRate = ( market: KaminoMarket, reserve: KaminoReserve, borrow: ObligationLiquidity, currentSlot: Slot ): Decimal => { const newCumulativeBorrowRate = reserve.getEstimatedCumulativeBorrowRate(currentSlot, market.state.referralFeeBps); const formerCumulativeBorrowRate = KaminoObligation.getCumulativeBorrowRate(borrow); if (newCumulativeBorrowRate.gt(formerCumulativeBorrowRate)) { return newCumulativeBorrowRate.div(formerCumulativeBorrowRate); } return new Decimal(0); }; static getOraclePx = (reserve: KaminoReserve) => { return reserve.getOracleMarketPrice(); }; calculatePositions( market: KaminoMarket, obligationDeposits: ObligationCollateral[], obligationBorrows: ObligationLiquidity[], elevationGroup: number, collateralExchangeRates: Map, cumulativeBorrowRates: Map | null, getOraclePx: (reserve: KaminoReserve) => Decimal = KaminoObligation.getOraclePx ): { borrows: Map; deposits: Map; refreshedStats: ObligationStats; } { const depositStatsOraclePrice = KaminoObligation.calculateObligationDeposits( market, obligationDeposits, collateralExchangeRates, elevationGroup, getOraclePx ); const borrowStatsOraclePrice = KaminoObligation.calculateObligationBorrows( market, obligationBorrows, cumulativeBorrowRates, elevationGroup, getOraclePx ); const netAccountValueScopeRefreshed = depositStatsOraclePrice.userTotalDeposit.minus( borrowStatsOraclePrice.userTotalBorrow ); // TODO: Fix this? const potentialElevationGroupUpdate = 0; return { deposits: depositStatsOraclePrice.deposits, borrows: borrowStatsOraclePrice.borrows, refreshedStats: { borrowLimit: depositStatsOraclePrice.borrowLimit, borrowLiquidationLimit: depositStatsOraclePrice.borrowLiquidationLimit, userTotalBorrow: borrowStatsOraclePrice.userTotalBorrow, userTotalBorrowBorrowFactorAdjusted: borrowStatsOraclePrice.userTotalBorrowBorrowFactorAdjusted, userTotalDeposit: depositStatsOraclePrice.userTotalDeposit, userTotalCollateralDeposit: depositStatsOraclePrice.userTotalCollateralDeposit, userTotalLiquidatableDeposit: depositStatsOraclePrice.userTotalLiquidatableDeposit, liquidationLtv: depositStatsOraclePrice.liquidationLtv, borrowUtilization: borrowStatsOraclePrice.userTotalBorrowBorrowFactorAdjusted.dividedBy( depositStatsOraclePrice.borrowLimit ), netAccountValue: netAccountValueScopeRefreshed, leverage: depositStatsOraclePrice.userTotalDeposit.dividedBy(netAccountValueScopeRefreshed), loanToValue: borrowStatsOraclePrice.userTotalBorrowBorrowFactorAdjusted.dividedBy( depositStatsOraclePrice.userTotalCollateralDeposit ), potentialElevationGroupUpdate, }, }; } public static calculateObligationDeposits( market: KaminoMarket, obligationDeposits: ObligationCollateral[], collateralExchangeRates: Map | null, elevationGroup: number, getPx: (reserve: KaminoReserve) => Decimal ): DepositStats { let userTotalDeposit = new Decimal(0); let userTotalCollateralDeposit = new Decimal(0); let userTotalLiquidatableDeposit = new Decimal(0); let borrowLimit = new Decimal(0); let borrowLiquidationLimit = new Decimal(0); const deposits = new Map(); for (let i = 0; i < obligationDeposits.length; i++) { if (!isNotNullPubkey(obligationDeposits[i].depositReserve)) { continue; } const deposit = obligationDeposits[i]; const reserve = market.getReserveByAddress(deposit.depositReserve); if (!reserve) { throw new Error( `Obligation contains a deposit belonging to reserve: ${deposit.depositReserve} but the reserve was not found on the market. Deposit amount: ${deposit.depositedAmount}` ); } const { maxLtv, liquidationLtv } = KaminoObligation.getLtvForReserve(market, reserve, elevationGroup); let exchangeRate: Decimal; if (collateralExchangeRates !== null) { exchangeRate = collateralExchangeRates.get(reserve.address)!; } else { exchangeRate = reserve.getCollateralExchangeRate(); } const supplyAmount = new Decimal(deposit.depositedAmount.toString()).div(exchangeRate); const depositValueUsd = supplyAmount.mul(getPx(reserve)).div(reserve.getMintFactor()); userTotalDeposit = userTotalDeposit.add(depositValueUsd); if (!maxLtv.eq('0')) { userTotalCollateralDeposit = userTotalCollateralDeposit.add(depositValueUsd); } if (!liquidationLtv.eq('0')) { userTotalLiquidatableDeposit = userTotalLiquidatableDeposit.add(depositValueUsd); } borrowLimit = borrowLimit.add(depositValueUsd.mul(maxLtv)); borrowLiquidationLimit = borrowLiquidationLimit.add(depositValueUsd.mul(liquidationLtv)); const position: Position = { reserveAddress: reserve.address, mintAddress: reserve.getLiquidityMint(), mintFactor: reserve.getMintFactor(), amount: supplyAmount, marketValueRefreshed: depositValueUsd, }; deposits.set(reserve.address, position); } return { deposits, userTotalDeposit, userTotalCollateralDeposit, userTotalLiquidatableDeposit, borrowLimit, liquidationLtv: valueOrZero(borrowLiquidationLimit.div(userTotalLiquidatableDeposit)), borrowLiquidationLimit, }; } public static calculateObligationBorrows( market: KaminoMarket, obligationBorrows: ObligationLiquidity[], cumulativeBorrowRates: Map | null, elevationGroup: number, getPx: (reserve: KaminoReserve) => Decimal ): BorrowStats { let userTotalBorrow = new Decimal(0); let userTotalBorrowBorrowFactorAdjusted = new Decimal(0); let positions = 0; const borrows = new Map(); for (let i = 0; i < obligationBorrows.length; i++) { if (!isNotNullPubkey(obligationBorrows[i].borrowReserve)) { continue; } const borrow = obligationBorrows[i]; const reserve = market.getReserveByAddress(borrow.borrowReserve); if (!reserve) { throw new Error( `Obligation contains a borrow belonging to reserve: ${ borrow.borrowReserve } but the reserve was not found on the market. Borrow amount: ${KaminoObligation.getBorrowAmount(borrow)}` ); } const obligationCumulativeBorrowRate = KaminoObligation.getCumulativeBorrowRate(borrow); let cumulativeBorrowRate; if (cumulativeBorrowRates !== null) { cumulativeBorrowRate = cumulativeBorrowRates.get(reserve.address)!; } else { cumulativeBorrowRate = reserve.getCumulativeBorrowRate(); } const borrowAmount = KaminoObligation.getBorrowAmount(borrow) .mul(cumulativeBorrowRate) .dividedBy(obligationCumulativeBorrowRate); const borrowValueUsd = borrowAmount.mul(getPx(reserve)).dividedBy(reserve.getMintFactor()); const borrowFactor = KaminoObligation.getBorrowFactorForReserve(reserve, elevationGroup); const borrowValueBorrowFactorAdjustedUsd = borrowValueUsd.mul(borrowFactor); if (!borrowAmount.eq(new Decimal('0'))) { positions += 1; } userTotalBorrow = userTotalBorrow.plus(borrowValueUsd); userTotalBorrowBorrowFactorAdjusted = userTotalBorrowBorrowFactorAdjusted.plus( borrowValueBorrowFactorAdjustedUsd ); const position: Position = { reserveAddress: reserve.address, mintAddress: reserve.getLiquidityMint(), mintFactor: reserve.getMintFactor(), amount: borrowAmount, marketValueRefreshed: borrowValueUsd, }; borrows.set(reserve.address, position); } return { borrows, userTotalBorrow, userTotalBorrowBorrowFactorAdjusted, positions, }; } getMaxLoanLtvAndLiquidationLtvGivenElevationGroup( market: KaminoMarket, elevationGroup: number, slot: Slot ): { maxLtv: Decimal; liquidationLtv: Decimal } { const getOraclePx = (reserve: KaminoReserve) => reserve.getOracleMarketPrice(); const { collateralExchangeRates } = KaminoObligation.getRatesForObligation(market, this.state, slot); const { borrowLimit, userTotalCollateralDeposit, borrowLiquidationLimit } = KaminoObligation.calculateObligationDeposits( market, this.state.deposits, collateralExchangeRates, elevationGroup, getOraclePx ); if (userTotalCollateralDeposit.eq(0)) { return { maxLtv: new Decimal(0), liquidationLtv: new Decimal(0) }; } return { maxLtv: borrowLimit.div(userTotalCollateralDeposit), liquidationLtv: borrowLiquidationLimit.div(userTotalCollateralDeposit), }; } /** * Creates a new KaminoObligation with simulated position changes applied. * This allows you to model what the obligation would look like with deposits/borrows * without actually executing those transactions. * * @param market - The KaminoMarket instance * @param slot - The slot number for rate calculations * @param depositChanges - Optional array of deposit changes to apply * @param borrowChanges - Optional array of borrow changes to apply * @returns A new KaminoObligation instance with the changes applied */ withPositionChanges( market: KaminoMarket, slot: Slot, depositChanges?: PositionChange[], borrowChanges?: PositionChange[] ): KaminoObligation { const reservesToRefresh: Address[] = []; if (depositChanges) { reservesToRefresh.push(...depositChanges.map((change) => change.reserveAddress)); } if (borrowChanges) { reservesToRefresh.push(...borrowChanges.map((change) => change.reserveAddress)); } const { collateralExchangeRates, cumulativeBorrowRates } = KaminoObligation.getRatesForObligation( market, this.state, slot, reservesToRefresh ); let newDeposits: ObligationCollateral[] = this.state.deposits; if (depositChanges) { for (const depositChange of depositChanges) { newDeposits = this.simulateDepositChange(newDeposits, depositChange, collateralExchangeRates); } } let newBorrows: ObligationLiquidity[] = this.state.borrows; if (borrowChanges) { for (const borrowChange of borrowChanges) { const reserve = market.getReserveByAddress(borrowChange.reserveAddress); if (!reserve) { throw new Error(`Reserve not found: ${borrowChange.reserveAddress}`); } newBorrows = this.simulateBorrowChange(newBorrows, borrowChange, reserve.getCumulativeBorrowRate()); } } // Create a deep copy of the obligation state and override deposits/borrows const newObligationState = new Obligation({ ...this.state, deposits: newDeposits, borrows: newBorrows, }); return new KaminoObligation( market, this.obligationAddress, newObligationState, collateralExchangeRates, cumulativeBorrowRates ); } /* How much of a given token can a user borrow extra given an elevation group, regardless of caps and liquidity or assuming infinite liquidity and infinite caps, until it hits max LTV. This is purely a function about the borrow power of an obligation, not a reserve-specific, caps-specific, liquidity-specific function. * @param market - The KaminoMarket instance. * @param liquidityMint - The liquidity mint Address. * @param slot - The slot number. * @param elevationGroup - The elevation group number (default: this.state.elevationGroup). * @returns The borrow power as a Decimal. * @throws Error if the reserve is not found. */ getBorrowPower( market: KaminoMarket, liquidityMint: Address, slot: Slot, elevationGroup: number = this.state.elevationGroup ): Decimal { const reserve = market.getReserveByMint(liquidityMint); if (!reserve) { throw new Error('Reserve not found'); } const elevationGroupActivated = reserve.state.config.elevationGroups.includes(elevationGroup) && elevationGroup !== 0; const borrowFactor = KaminoObligation.getBorrowFactorForReserve(reserve, elevationGroup); const getOraclePx = (reserve: KaminoReserve) => reserve.getOracleMarketPrice(); const { collateralExchangeRates, cumulativeBorrowRates } = KaminoObligation.getRatesForObligation( market, this.state, slot ); const { borrowLimit } = KaminoObligation.calculateObligationDeposits( market, this.state.deposits, collateralExchangeRates, elevationGroup, getOraclePx ); const { userTotalBorrowBorrowFactorAdjusted } = KaminoObligation.calculateObligationBorrows( market, this.state.borrows, cumulativeBorrowRates, elevationGroup, getOraclePx ); const maxObligationBorrowPower = borrowLimit // adjusted available amount .minus(userTotalBorrowBorrowFactorAdjusted) .div(borrowFactor) .div(reserve.getOracleMarketPrice()) .mul(reserve.getMintFactor()); // If it has any collateral outside emode, then return 0 for (const [_, value] of this.deposits.entries()) { const depositReserve = market.getReserveByAddress(value.reserveAddress); if (!depositReserve) { throw new Error('Reserve not found'); } if (depositReserve.state.config.disableUsageAsCollOutsideEmode && !elevationGroupActivated) { return new Decimal(0); } } // This is not amazing because it assumes max borrow, which is not true let originationFeeRate = reserve.getBorrowFee(); // Inclusive fee rate originationFeeRate = originationFeeRate.div(originationFeeRate.add(new Decimal(1))); const borrowFee = maxObligationBorrowPower.mul(originationFeeRate); const maxBorrowAmount = maxObligationBorrowPower.sub(borrowFee); return Decimal.max(new Decimal(0), maxBorrowAmount); } /* How much of a given token can a user borrow extra given an elevation group, and a specific reserve, until it hits max LTV and given available liquidity and caps. * @param market - The KaminoMarket instance. * @param liquidityMint - The liquidity mint Address. * @param slot - The slot number. * @param elevationGroup - The elevation group number (default: this.state.elevationGroup). * @returns The maximum borrow amount as a Decimal. * @throws Error if the reserve is not found. */ getMaxBorrowAmountV2( market: KaminoMarket, liquidityMint: Address, slot: Slot, elevationGroup: number = this.state.elevationGroup ): Decimal { const reserve = market.getReserveByMint(liquidityMint); if (!reserve) { throw new Error('Reserve not found'); } const liquidityAvailable = reserve.getLiquidityAvailableForDebtReserveGivenCaps( market, [elevationGroup], Array.from(this.deposits.keys()) )[0]; const maxBorrowAmount = this.getBorrowPower(market, liquidityMint, slot, elevationGroup); if (elevationGroup === this.state.elevationGroup) { return Decimal.min(maxBorrowAmount, liquidityAvailable); } else { // TODO: this is wrong, most liquidity caps are global, we should add up only the ones that are specific to this mode const { amount: debtThisReserve } = this.borrows.get(reserve.address) || { amount: new Decimal(0) }; const liquidityAvailablePostMigration = Decimal.max(0, liquidityAvailable.minus(debtThisReserve)); return Decimal.min(maxBorrowAmount, liquidityAvailablePostMigration); } } /* Same as getMaxBorrowAmountV2 but assumes a deposit is made first, calculating the new borrow power after the deposit, without overriding the obligation itself. * @param market - The KaminoMarket instance. * @param liquidityMint - The liquidity mint Address. * @param slot - The slot number. * @param elevationGroup - The elevation group number (default: this.state.elevationGroup). * @returns The maximum borrow amount as a Decimal. * @throws Error if the reserve is not found. */ getMaxBorrowAmountV2WithDeposit( market: KaminoMarket, liquidityMint: Address, slot: Slot, elevationGroup: number = this.state.elevationGroup, depositAmountLamports: Decimal, depositReserveAddress: Address ): Decimal { const depositChanges = [ { reserveAddress: depositReserveAddress, amountChangeLamports: depositAmountLamports, }, ]; const obligationWithDeposit = this.withPositionChanges(market, slot, depositChanges); return obligationWithDeposit.getMaxBorrowAmountV2(market, liquidityMint, slot, elevationGroup); } /* Returns true if the loan is eligible for the elevation group, including for the default one. * @param market - The KaminoMarket object representing the market. * @param slot - The slot number of the loan. * @param elevationGroup - The elevation group number. * @returns A boolean indicating whether the loan is eligible for elevation. */ isLoanEligibleForElevationGroup(market: KaminoMarket, slot: Slot, elevationGroup: number): boolean { // - isLoanEligibleForEmode(obligation, emode: 0 | number):  // - essentially checks if a loan can be migrated or not // - [x] due to collateral / debt reserves combination // - [x] due to LTV, etc const reserveDeposits: Address[] = Array.from(this.deposits.keys()); const reserveBorrows: Address[] = Array.from(this.borrows.keys()); if (reserveBorrows.length > 1) { return false; } if (elevationGroup > 0) { // Elevation group 0 doesn't need to do reserve checks, as all are included by default const allElevationGroups = market.getMarketElevationGroupDescriptions(); const elevationGroupDescription = allElevationGroups[elevationGroup - 1]; // Has to be a subset const allCollsIncluded = reserveDeposits.every((reserve) => elevationGroupDescription.collateralReserves.has(reserve) ); const allDebtsIncluded = reserveBorrows.length === 0 || (reserveBorrows.length === 1 && elevationGroupDescription.debtReserve === reserveBorrows[0]); if (!allCollsIncluded || !allDebtsIncluded) { return false; } } // Check if the loan can be migrated based on LTV const getOraclePx = (reserve: KaminoReserve) => reserve.getOracleMarketPrice(); const { collateralExchangeRates } = KaminoObligation.getRatesForObligation(market, this.state, slot); const { borrowLimit } = KaminoObligation.calculateObligationDeposits( market, this.state.deposits, collateralExchangeRates, elevationGroup, getOraclePx ); const isEligibleBasedOnLtv = this.refreshedStats.userTotalBorrowBorrowFactorAdjusted.lte(borrowLimit); return isEligibleBasedOnLtv; } /* Returns all elevation groups for a given obligation, except the default one * @param market - The KaminoMarket instance. * @returns An array of ElevationGroupDescription objects representing the elevation groups for the obligation. */ getElevationGroupsForObligation(market: KaminoMarket): ElevationGroupDescription[] { if (this.borrows.size > 1) { return []; } const collReserves = Array.from(this.deposits.keys()); if (this.borrows.size === 0) { return market.getElevationGroupsForReservesCombination(collReserves); } else { const debtReserve = Array.from(this.borrows.keys())[0]; return market.getElevationGroupsForReservesCombination(collReserves, debtReserve); } } /* Deprecated function, also broken */ getMaxBorrowAmount( market: KaminoMarket, liquidityMint: Address, slot: Slot, requestElevationGroup: boolean ): Decimal { const reserve = market.getReserveByMint(liquidityMint); if (!reserve) { throw new Error('Reserve not found'); } const groups = market.state.elevationGroups; const emodeGroupsDebtReserve = reserve.state.config.elevationGroups; let commonElevationGroups = [...emodeGroupsDebtReserve].filter( (item) => item !== 0 && groups[item - 1].debtReserve === reserve.address ); for (const [_, value] of this.deposits.entries()) { const depositReserve = market.getExistingReserveByAddress(value.reserveAddress); const depositReserveEmodeGroups = depositReserve.state.config.elevationGroups; commonElevationGroups = commonElevationGroups.filter((item) => depositReserveEmodeGroups.includes(item)); } let elevationGroup = this.state.elevationGroup; if (commonElevationGroups.length != 0) { const eModeGroupWithMaxLtvAndDebtReserve = commonElevationGroups.reduce((prev, curr) => { const prevGroup = groups.find((group) => group.id === prev); const currGroup = groups.find((group) => group.id === curr); return prevGroup!.ltvPct > currGroup!.ltvPct ? prev : curr; }); if (requestElevationGroup) { elevationGroup = eModeGroupWithMaxLtvAndDebtReserve; } } const elevationGroupActivated = reserve.state.config.elevationGroups.includes(elevationGroup) && elevationGroup !== 0; const borrowFactor = KaminoObligation.getBorrowFactorForReserve(reserve, elevationGroup); const maxObligationBorrowPower = this.refreshedStats.borrowLimit // adjusted available amount .minus(this.refreshedStats.userTotalBorrowBorrowFactorAdjusted) .div(borrowFactor) .div(reserve.getOracleMarketPrice()) .mul(reserve.getMintFactor()); const reserveAvailableAmount = reserve.getLiquidityAvailableAmount(); let reserveBorrowCapRemained = reserve.stats.reserveBorrowLimit.sub(reserve.getBorrowedAmount()); this.deposits.forEach((deposit) => { const depositReserve = market.getReserveByAddress(deposit.reserveAddress); if (!depositReserve) { throw new Error('Reserve not found'); } if (depositReserve.state.config.disableUsageAsCollOutsideEmode && !elevationGroupActivated) { reserveBorrowCapRemained = new Decimal(0); } }); let maxBorrowAmount = Decimal.min(maxObligationBorrowPower, reserveAvailableAmount, reserveBorrowCapRemained); const currentUnixTimestamp = Math.floor(Date.now() / 1000); const debtWithdrawalCap = reserve .getDebtWithdrawalCapCapacity() .sub(reserve.getDebtWithdrawalCapCurrent(currentUnixTimestamp)); maxBorrowAmount = reserve.getDebtWithdrawalCapCapacity().gt(0) ? Decimal.min(maxBorrowAmount, debtWithdrawalCap) : maxBorrowAmount; let originationFeeRate = reserve.getBorrowFee(); // Inclusive fee rate originationFeeRate = originationFeeRate.div(originationFeeRate.add(new Decimal(1))); const borrowFee = maxBorrowAmount.mul(originationFeeRate); maxBorrowAmount = maxBorrowAmount.sub(borrowFee); const utilizationRatioLimit = reserve.state.config.utilizationLimitBlockBorrowingAbovePct / 100; const currentUtilizationRatio = reserve.calculateUtilizationRatio(); if (utilizationRatioLimit > 0 && currentUtilizationRatio > utilizationRatioLimit) { return new Decimal(0); } else if (utilizationRatioLimit > 0 && currentUtilizationRatio < utilizationRatioLimit) { const maxBorrowBasedOnUtilization = new Decimal(utilizationRatioLimit - currentUtilizationRatio).mul( reserve.getTotalSupply() ); maxBorrowAmount = Decimal.min(maxBorrowAmount, maxBorrowBasedOnUtilization); } let borrowLimitDependentOnElevationGroup = new Decimal(U64_MAX); if (!elevationGroupActivated) { borrowLimitDependentOnElevationGroup = reserve .getBorrowLimitOutsideElevationGroup() .sub(reserve.getBorrowedAmountOutsideElevationGroup()); } else { let maxDebtTakenAgainstCollaterals = new Decimal(U64_MAX); for (const [_, value] of this.deposits.entries()) { const depositReserve = market.getReserveByAddress(value.reserveAddress); if (!depositReserve) { throw new Error('Reserve not found'); } const maxDebtAllowedAgainstCollateral = depositReserve .getBorrowLimitAgainstCollateralInElevationGroup(elevationGroup - 1) .sub(depositReserve.getBorrowedAmountAgainstCollateralInElevationGroup(elevationGroup - 1)); maxDebtTakenAgainstCollaterals = Decimal.max( new Decimal(0), Decimal.min(maxDebtAllowedAgainstCollateral, maxDebtTakenAgainstCollaterals) ); } borrowLimitDependentOnElevationGroup = maxDebtTakenAgainstCollaterals; } maxBorrowAmount = Decimal.min(maxBorrowAmount, borrowLimitDependentOnElevationGroup); return Decimal.max(new Decimal(0), maxBorrowAmount); } getMaxWithdrawAmount(market: KaminoMarket, tokenMint: Address, _slot: Slot): Decimal { const depositReserve = market.getReserveByMint(tokenMint); if (!depositReserve) { throw new Error('Reserve not found'); } const reserveAvailableLiquidity = depositReserve.getLiquidityAvailableAmount(); const currentUnixTimestamp = Math.floor(Date.now() / 1000); const depositWithdrawalCap = depositReserve .getDepositWithdrawalCapCapacity() .sub(depositReserve.getDepositWithdrawalCapCurrent(currentUnixTimestamp)); const reserveWithdrawalLimit = depositReserve.getDepositWithdrawalCapCapacity().gt(0) ? Decimal.min(depositWithdrawalCap, reserveAvailableLiquidity) : reserveAvailableLiquidity; const userDepositPosition = this.getDepositByReserve(depositReserve.address); if (!userDepositPosition) { throw new Error('Deposit reserve not found'); } const userDepositPositionAmount = userDepositPosition.amount; if (this.refreshedStats.userTotalBorrowBorrowFactorAdjusted.equals(new Decimal(0))) { return Decimal.max(0, Decimal.min(userDepositPositionAmount, reserveWithdrawalLimit)); } const { maxLtv: reserveMaxLtv } = KaminoObligation.getLtvForReserve( market, depositReserve, this.state.elevationGroup ); // bf adjusted debt value > allowed_borrow_value if (this.refreshedStats.userTotalBorrowBorrowFactorAdjusted.gte(this.refreshedStats.borrowLimit)) { return new Decimal(0); } let maxWithdrawValue: Decimal; if (reserveMaxLtv.eq(0)) { maxWithdrawValue = userDepositPositionAmount; } else { // borrowLimit / userTotalDeposit = maxLtv // maxWithdrawValue = userTotalDeposit - userTotalBorrow / maxLtv maxWithdrawValue = this.refreshedStats.borrowLimit .sub(this.refreshedStats.userTotalBorrowBorrowFactorAdjusted) .div(reserveMaxLtv) .mul(0.999); // remove 0.1% to prevent going over max ltv } const maxWithdrawAmount = maxWithdrawValue .div(depositReserve.getOracleMarketPrice()) .mul(depositReserve.getMintFactor()); return Decimal.max(0, Decimal.min(userDepositPositionAmount, maxWithdrawAmount, reserveWithdrawalLimit)); } /** * Same as getMaxWithdrawAmount but assumes a repay is made first, calculating * the new withdraw power after the repay, without overriding the obligation itself. * * @param market - The KaminoMarket instance. * @param tokenMint - The liquidity mint Address. * @param slot - The slot number. * @param repayAmountLamports - The amount to repay in lamports (use U64_MAX for full repay). * @param repayReserveAddress - The reserve address of the borrow being repaid. * @returns The maximum withdraw amount as a Decimal. * @throws Error if the reserve is not found. */ getMaxWithdrawAmountWithRepay( market: KaminoMarket, tokenMint: Address, slot: Slot, repayAmountLamports: Decimal, repayReserveAddress: Address ): Decimal { const repayReserve = market.getReserveByAddress(repayReserveAddress); if (!repayReserve) { throw new Error('Reserve not found'); } const repayAmount = repayAmountLamports.equals(U64_MAX) ? this.getBorrowAmountByReserve(repayReserve) : repayAmountLamports; const borrowChanges = [ { reserveAddress: repayReserveAddress, amountChangeLamports: repayAmount.neg(), // as it's a repay }, ]; const obligationWithRepay = this.withPositionChanges(market, slot, undefined, borrowChanges); return obligationWithRepay.getMaxWithdrawAmount(market, tokenMint, slot); } getObligationLiquidityByReserve(reserveAddress: Address): ObligationLiquidity { const obligationLiquidity = this.state.borrows.find((borrow) => borrow.borrowReserve === reserveAddress); if (!obligationLiquidity) { throw new Error(`Obligation liquidity not found given reserve ${reserveAddress}`); } return obligationLiquidity; } /** * * @returns Total borrowed amount for the specified obligation liquidity/borrow asset */ static getBorrowAmount(borrow: ObligationLiquidity): Decimal { return new Fraction(borrow.borrowedAmountSf).toDecimal(); } /** * * @returns Cumulative borrow rate for the specified obligation liquidity/borrow asset */ static getCumulativeBorrowRate(borrow: ObligationLiquidity): Decimal { return bfToDecimal(borrow.cumulativeBorrowRateBsf); } public static getRatesForObligation( kaminoMarket: KaminoMarket, obligation: Obligation, slot: Slot, additionalReserves: Address[] = [] ): { collateralExchangeRates: Map; cumulativeBorrowRates: Map; } { const collateralExchangeRates = KaminoObligation.getCollateralExchangeRatesForObligation( kaminoMarket, obligation, slot, additionalReserves ); const cumulativeBorrowRates = KaminoObligation.getCumulativeBorrowRatesForObligation( kaminoMarket, obligation, slot, additionalReserves ); return { collateralExchangeRates, cumulativeBorrowRates, }; } public static addRatesForObligation( kaminoMarket: KaminoMarket, obligation: Obligation, collateralExchangeRates: Map, cumulativeBorrowRates: Map, slot: Slot ): void { KaminoObligation.addCollateralExchangeRatesForObligation(kaminoMarket, collateralExchangeRates, obligation, slot); KaminoObligation.addCumulativeBorrowRatesForObligation(kaminoMarket, cumulativeBorrowRates, obligation, slot); } static getCollateralExchangeRatesForObligation( kaminoMarket: KaminoMarket, obligation: Obligation, slot: Slot, additionalReserves: Address[] ): Map { const collateralExchangeRates = new Map(); // Create a set of all reserves coming from deposit plus additional reserves const allReserves = new Set(); for (let i = 0; i < obligation.deposits.length; i++) { const deposit = obligation.deposits[i]; if (isNotNullPubkey(deposit.depositReserve)) { allReserves.add(deposit.depositReserve); } } for (let i = 0; i < additionalReserves.length; i++) { if (isNotNullPubkey(additionalReserves[i])) { allReserves.add(additionalReserves[i]); } } // Run through all reserves and get the exchange rate for (const reserve of allReserves) { const reserveInstance = kaminoMarket.getReserveByAddress(reserve)!; const collateralExchangeRate = reserveInstance.getEstimatedCollateralExchangeRate( slot, kaminoMarket.state.referralFeeBps ); collateralExchangeRates.set(reserve, collateralExchangeRate); } return collateralExchangeRates; } static addCollateralExchangeRatesForObligation( kaminoMarket: KaminoMarket, collateralExchangeRates: Map, obligation: Obligation, slot: Slot ) { for (let i = 0; i < obligation.deposits.length; i++) { const deposit = obligation.deposits[i]; if (isNotNullPubkey(deposit.depositReserve) && !collateralExchangeRates.has(deposit.depositReserve)) { const reserve = kaminoMarket.getReserveByAddress(deposit.depositReserve)!; const collateralExchangeRate = reserve.getEstimatedCollateralExchangeRate( slot, kaminoMarket.state.referralFeeBps ); collateralExchangeRates.set(reserve.address, collateralExchangeRate); } } } static getCumulativeBorrowRatesForObligation( kaminoMarket: KaminoMarket, obligation: Obligation, slot: Slot, additionalReserves: Address[] = [] ): Map { const allReserves = new Set(); for (let i = 0; i < obligation.borrows.length; i++) { const borrow = obligation.borrows[i]; if (isNotNullPubkey(borrow.borrowReserve)) { allReserves.add(borrow.borrowReserve); } } // Add additional reserves for (let i = 0; i < additionalReserves.length; i++) { if (isNotNullPubkey(additionalReserves[i])) { allReserves.add(additionalReserves[i]); } } const cumulativeBorrowRates = new Map(); // Run through all reserves and get the cumulative borrow rate for (const reserve of allReserves) { const reserveInstance = kaminoMarket.getReserveByAddress(reserve)!; const cumulativeBorrowRate = reserveInstance.getEstimatedCumulativeBorrowRate( slot, kaminoMarket.state.referralFeeBps ); cumulativeBorrowRates.set(reserve, cumulativeBorrowRate); } return cumulativeBorrowRates; } static addCumulativeBorrowRatesForObligation( kaminoMarket: KaminoMarket, cumulativeBorrowRates: Map, obligation: Obligation, slot: Slot ) { for (let i = 0; i < obligation.borrows.length; i++) { const borrow = obligation.borrows[i]; if (isNotNullPubkey(borrow.borrowReserve) && !cumulativeBorrowRates.has(borrow.borrowReserve)) { const reserve = kaminoMarket.getReserveByAddress(borrow.borrowReserve)!; const cumulativeBorrowRate = reserve.getEstimatedCumulativeBorrowRate(slot, kaminoMarket.state.referralFeeBps); cumulativeBorrowRates.set(reserve.address, cumulativeBorrowRate); } } } /** * Get the borrow factor for a borrow reserve, accounting for the obligation elevation group if it is active * @param reserve * @param elevationGroup */ public static getBorrowFactorForReserve(reserve: KaminoReserve, elevationGroup: number): Decimal { const elevationGroupActivated = reserve.state.config.elevationGroups.includes(elevationGroup) && elevationGroup !== 0; if (elevationGroupActivated) { return new Decimal('1'); } return new Decimal(reserve.stats.borrowFactor).div('100'); } /** * Get the loan to value and liquidation loan to value for a collateral reserve as ratios, accounting for the obligation elevation group if it is active * @param market * @param reserve * @param elevationGroup */ public static getLtvForReserve( market: KaminoMarket, reserve: KaminoReserve, elevationGroup: number ): { maxLtv: Decimal; liquidationLtv: Decimal } { const elevationGroupActivated = elevationGroup !== 0 && reserve.state.config.elevationGroups.includes(elevationGroup); if (elevationGroupActivated) { const { ltvPct, liquidationThresholdPct } = market.getElevationGroup(elevationGroup); return { maxLtv: new Decimal(ltvPct).div('100'), liquidationLtv: new Decimal(liquidationThresholdPct).div('100'), }; } else { const { loanToValue, liquidationThreshold } = reserve.stats; return { maxLtv: new Decimal(loanToValue), liquidationLtv: new Decimal(liquidationThreshold), }; } } } // Create a function that checks if an obligation is of type obligation or obligationType export function isKaminoObligation(obligation: KaminoObligation | ObligationType): obligation is KaminoObligation { return 'obligationAddress' in obligation; }


---
*Documentation Kamino Flash Loan — API Jina Reader*
