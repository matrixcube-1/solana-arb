# Substreams — gRPC, Real-Time Streaming & Authentification

> Focus: endpoints, tokens, protocole gRPC, sinks, fiabilité

> Date: 22 Avril 2026

---



---

## docs:intro

# Introduction | Substreams




[Package Registry](https://substreams.dev/)[The Graph](https://thegraph.com/)

More



*   [Introduction](https://docs.substreams.dev/)
*   [Getting Started](https://docs.substreams.dev/getting-started)
*    Tutorials 

    *   [Generate Your First Substreams](https://docs.substreams.dev/tutorials/intro-to-tutorials)
    *   [Consuming a Foundational Store](https://docs.substreams.dev/tutorials/consuming-foundational-store)

*    How-To Guides 

    *   [Install Substreams CLI](https://docs.substreams.dev/how-to-guides/installing-the-cli)
    *   [Developing Substreams](https://docs.substreams.dev/how-to-guides/develop-your-own-substreams)
    *   [Composing Substreams](https://docs.substreams.dev/how-to-guides/composing-substreams)
    *   [Consuming Substreams](https://docs.substreams.dev/how-to-guides/sinks)
    *   [Publishing a Substreams Package](https://docs.substreams.dev/how-to-guides/publish-package)

*    Reference Material 

    *   [CLI Reference](https://docs.substreams.dev/reference-material/command-line-interface)
    *   [Core Concepts](https://docs.substreams.dev/reference-material/core-concepts)
    *   [Manifest & Components](https://docs.substreams.dev/reference-material/manifest-and-components)
    *   [Chain Support](https://docs.substreams.dev/reference-material/chain-support)
    *   [Sinks Reference](https://docs.substreams.dev/reference-material/sql)
    *   [Operators](https://docs.substreams.dev/reference-material/operators)
    *   [Development Tools](https://docs.substreams.dev/reference-material/development-tools)
    *   [Change log](https://docs.substreams.dev/reference-material/change-log)

*    Decentralized Indexing 

    *   [What is The Graph?](https://thegraph.com/docs/en/about/)

[Powered by GitBook](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)[](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)

![Image 5: Page cover](https://docs.substreams.dev/~gitbook/image?url=https%3A%2F%2Fstaging.substreams.dev%2Fstatic%2Fimages%2Fthumbnail.png&width=1248&dpr=3&quality=100&sign=46a7ff14&sv=2)

On this page

Was this helpful?

[Edit](https://github.com/streamingfast/substreams/blob/develop/docs/README.md)

On this page

# Introduction

Substreams is a powerful indexing technology, which allows you to:

*     Extract data from several blockchains (Solana, Ethereum, Polygon, BNB...). 
*     Apply custom transformations to the data. 
*     Send the data to a place of your choice (for example, a Postgres database or a file). 

![Image 6](https://docs.substreams.dev/~gitbook/image?url=https%3A%2F%2F2510971185-files.gitbook.io%2F%7E%2Ffiles%2Fv0%2Fb%2Fgitbook-x-prod.appspot.com%2Fo%2Fspaces%252FerQrzMtqELZRGAdugCR2%252Fuploads%252Fgit-blob-4ae1522c7a03abbb8b59d8b5d5b0bbfa722e4de1%252Fsupported-chains.png%3Falt%3Dmedia&width=768&dpr=3&quality=100&sign=67054399&sv=2)

**You can use Substreams packages to define which specific data you want to extract from the blockchain**. For example, consider that you want to retrieve data from the Uniswap v3 smart contract. You can simply use the [Uniswap v3 Substreams Package](https://substreams.dev/packages/uniswap-v3/v0.2.10) and send that data wherever you want!

### [](https://docs.substreams.dev/#how-does-it-work)

How Does It Work?

Watch the following video and visit the [Getting Started](https://docs.substreams.dev/getting-started) to learn more about how Substreams works.

Get an overview of Substreams

[Next Getting Started](https://docs.substreams.dev/getting-started)

Last updated 3 months ago

Was this helpful?

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


---

## docs:getting-started

# Getting Started | Substreams




[Package Registry](https://substreams.dev/)[The Graph](https://thegraph.com/)

More



*   [Introduction](https://docs.substreams.dev/)
*   [Getting Started](https://docs.substreams.dev/getting-started)
*    Tutorials 

    *   [Generate Your First Substreams](https://docs.substreams.dev/tutorials/intro-to-tutorials)
    *   [Consuming a Foundational Store](https://docs.substreams.dev/tutorials/consuming-foundational-store)

*    How-To Guides 

    *   [Install Substreams CLI](https://docs.substreams.dev/how-to-guides/installing-the-cli)
    *   [Developing Substreams](https://docs.substreams.dev/how-to-guides/develop-your-own-substreams)
    *   [Composing Substreams](https://docs.substreams.dev/how-to-guides/composing-substreams)
    *   [Consuming Substreams](https://docs.substreams.dev/how-to-guides/sinks)
    *   [Publishing a Substreams Package](https://docs.substreams.dev/how-to-guides/publish-package)

*    Reference Material 

    *   [CLI Reference](https://docs.substreams.dev/reference-material/command-line-interface)
    *   [Core Concepts](https://docs.substreams.dev/reference-material/core-concepts)
    *   [Manifest & Components](https://docs.substreams.dev/reference-material/manifest-and-components)
    *   [Chain Support](https://docs.substreams.dev/reference-material/chain-support)
    *   [Sinks Reference](https://docs.substreams.dev/reference-material/sql)
    *   [Operators](https://docs.substreams.dev/reference-material/operators)
    *   [Development Tools](https://docs.substreams.dev/reference-material/development-tools)
    *   [Change log](https://docs.substreams.dev/reference-material/change-log)

*    Decentralized Indexing 

    *   [What is The Graph?](https://thegraph.com/docs/en/about/)

[Powered by GitBook](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)[](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)

On this page

*   [Build](https://docs.substreams.dev/getting-started#build)
*   [Explore Available Substreams Packages](https://docs.substreams.dev/getting-started#explore-available-substreams-packages)
*   [Optionally Develop Your Own Substreams](https://docs.substreams.dev/getting-started#optionally-develop-your-own-substreams)
*   [Learn](https://docs.substreams.dev/getting-started#learn)

Was this helpful?

[Edit](https://github.com/streamingfast/substreams/blob/develop/docs/getting-started.md)

On this page

# Getting Started

Integrating Substreams can be quick and easy. This guide will help you get started with consuming ready-made Substreams packages or developing your own. Substreams are permissionless. Grab a key [here](https://thegraph.market/), no personal information required, and start streaming on-chain data.

## [](https://docs.substreams.dev/getting-started#build)

Build

### [](https://docs.substreams.dev/getting-started#explore-available-substreams-packages)

Explore Available Substreams Packages

There are many ready-to-use Substreams packages available. You can explore these packages using the [**Substreams Registry**](https://substreams.dev/). The registry lets you search for and find packages that meet your needs.

Once you find a package that fits your needs, you can choose how you want to consume the data:

*     [**SQL Database**](https://docs.substreams.dev/how-to-guides/sinks/sql): Send the data to a database. 
*     [**Direct Streaming**](https://docs.substreams.dev/how-to-guides/sinks/stream): Stream data directly to your application. 
*     [**PubSub**](https://docs.substreams.dev/how-to-guides/sinks/pubsub): Send data to a PubSub topic. 

![Image 5](https://docs.substreams.dev/~gitbook/image?url=https%3A%2F%2F2510971185-files.gitbook.io%2F%7E%2Ffiles%2Fv0%2Fb%2Fgitbook-x-prod.appspot.com%2Fo%2Fspaces%252FerQrzMtqELZRGAdugCR2%252Fuploads%252Fgit-blob-485bafc126c632414b625f7bdab47a52acb77e58%252Fconsume-flow.png%3Falt%3Dmedia%26token%3D754af1af-83f7-409d-aa19-680f27928d0f&width=768&dpr=3&quality=100&sign=e047c00&sv=2)

### [](https://docs.substreams.dev/getting-started#optionally-develop-your-own-substreams)

Optionally Develop Your Own Substreams

If you can't find a Substreams package that meets your specific needs, you can develop your own. Substreams are built with Rust, so you’ll write functions that extract and filter the data you need from the blockchain. The easiest way to get started is by referring to the [tutorial](https://docs.substreams.dev/tutorials/intro-to-tutorials) section, enabling you to quickly filter data:

*     [EVM](https://docs.substreams.dev/tutorials/intro-to-tutorials/evm) 
*     [Solana](https://docs.substreams.dev/tutorials/intro-to-tutorials/on-solana/solana) 
*     [Starknet](https://docs.substreams.dev/tutorials/intro-to-tutorials/starknet) 
*     [Injective](https://docs.substreams.dev/tutorials/intro-to-tutorials/injective) 
*     [MANTRA](https://docs.substreams.dev/tutorials/intro-to-tutorials/mantra) 

To build and optimize your Substreams from zero, use the minimal path within the [Dev Container](https://docs.substreams.dev/reference-material/development-tools/devcontainer-ref) to setup your environment and follow the [How-To Guides](https://docs.substreams.dev/how-to-guides/develop-your-own-substreams).

### [](https://docs.substreams.dev/getting-started#learn)

Learn

*     **Substreams Reliability Guarantees**: With a simple reconnection policy, Substreams guarantees you'll [Never Miss Data](https://docs.substreams.dev/reference-material/core-concepts/reliability-guarantees). 
*     **Substreams Architecture**: For a deeper understanding of how Substreams works, explore the [architectural overview](https://docs.substreams.dev/reference-material/core-concepts/architecture) of the data service. 
*     **Supported Networks**: Check-out which endpoints are supported [here](https://docs.substreams.dev/reference-material/chain-support/chains-and-endpoints). 

[Previous Introduction](https://docs.substreams.dev/)[Next Generate Your First Substreams](https://docs.substreams.dev/tutorials/intro-to-tutorials)

Last updated 3 months ago

Was this helpful?

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


---

## docs:chains-endpoints

# Chains & Endpoints | Substreams




[Package Registry](https://substreams.dev/)[The Graph](https://thegraph.com/)

More



*   [Introduction](https://docs.substreams.dev/)
*   [Getting Started](https://docs.substreams.dev/getting-started)
*    Tutorials 

    *   [Generate Your First Substreams](https://docs.substreams.dev/tutorials/intro-to-tutorials)
    *   [Consuming a Foundational Store](https://docs.substreams.dev/tutorials/consuming-foundational-store)

*    How-To Guides 

    *   [Install Substreams CLI](https://docs.substreams.dev/how-to-guides/installing-the-cli)
    *   [Developing Substreams](https://docs.substreams.dev/how-to-guides/develop-your-own-substreams)
    *   [Composing Substreams](https://docs.substreams.dev/how-to-guides/composing-substreams)
    *   [Consuming Substreams](https://docs.substreams.dev/how-to-guides/sinks)
    *   [Publishing a Substreams Package](https://docs.substreams.dev/how-to-guides/publish-package)

*    Reference Material 

    *   [CLI Reference](https://docs.substreams.dev/reference-material/command-line-interface)
    *   [Core Concepts](https://docs.substreams.dev/reference-material/core-concepts)
    *   [Manifest & Components](https://docs.substreams.dev/reference-material/manifest-and-components)
    *   [Chain Support](https://docs.substreams.dev/reference-material/chain-support)

        *   [Chains & Endpoints](https://docs.substreams.dev/reference-material/chain-support/chains-and-endpoints)
        *   [Ethereum Data Model](https://docs.substreams.dev/reference-material/chain-support/ethereum-data-model)
        *   [Flashblocks support](https://docs.substreams.dev/reference-material/chain-support/flashblocks)

    *   [Sinks Reference](https://docs.substreams.dev/reference-material/sql)
    *   [Operators](https://docs.substreams.dev/reference-material/operators)
    *   [Development Tools](https://docs.substreams.dev/reference-material/development-tools)
    *   [Change log](https://docs.substreams.dev/reference-material/change-log)

*    Decentralized Indexing 

    *   [What is The Graph?](https://thegraph.com/docs/en/about/)

[Powered by GitBook](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)[](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)

On this page

*   [Chains and endpoints overview](https://docs.substreams.dev/reference-material/chains-and-endpoints#chains-and-endpoints-overview)
*   [Supported blockchains and Protobuf models](https://docs.substreams.dev/reference-material/chains-and-endpoints#supported-blockchains-and-protobuf-models)
*   [EVM Extended vs Base Block Model](https://docs.substreams.dev/reference-material/chains-and-endpoints#evm-extended-vs-base-block-model)
*   [Up-to-date Reference for all substreams endpoints](https://docs.substreams.dev/reference-material/chains-and-endpoints#up-to-date-reference-for-all-substreams-endpoints)
*   [Streamingfast Endpoints](https://docs.substreams.dev/reference-material/chains-and-endpoints#streamingfast-endpoints)
*   [Community Endpoints](https://docs.substreams.dev/reference-material/chains-and-endpoints#community-endpoints)
*   [Pinax Endpoints](https://docs.substreams.dev/reference-material/chains-and-endpoints#pinax-endpoints)

Was this helpful?

[Edit](https://github.com/streamingfast/substreams/blob/develop/docs/references/chains-and-endpoints.md)

On this page

1.   [Reference Material](https://docs.substreams.dev/reference-material)
2.   [Chain Support](https://docs.substreams.dev/reference-material/chain-support)

# Chains & Endpoints

StreamingFast Substreams chains and endpoints

## [](https://docs.substreams.dev/reference-material/chains-and-endpoints#chains-and-endpoints-overview)

Chains and endpoints overview

The different blockchains have separate endpoints that Substreams uses. You will use the endpoint that matches the blockchain you've selected for your development initiative.

### [](https://docs.substreams.dev/reference-material/chains-and-endpoints#supported-blockchains-and-protobuf-models)

Supported blockchains and Protobuf models

There are different Substreams providers that you can use. StreamingFast and Pinax are the largest providers currently.

Protobuf definitions and public endpoints are provided for the supported protocols and chains.

**Tip**: All of the endpoints listed in the documentation require [authentication](https://docs.substreams.dev/how-to-guides/installing-the-cli/authentication) before use.

**Important**_:_ Endpoints serve protobuf models specific to the underlying blockchain protocol and must match the `source:` field for the module.

**Streaming a**`sf.near.type.v1.Block`**from an Ethereum endpoint does not work!**

Protocol

Proto model

Latest package

Ethereum

[`sf.ethereum.type.v2.Block`](https://github.com/streamingfast/firehose-ethereum/blob/develop/proto/sf/ethereum/type/v2/type.proto)

[ethereum-v0.10.4.spkg](https://github.com/streamingfast/sf-ethereum/releases/download/v0.10.2/ethereum-v0.10.4.spkg)

Monad

[`sf.ethereum.type.v2.Block`](https://github.com/streamingfast/firehose-ethereum/blob/develop/proto/sf/ethereum/type/v2/type.proto)

NEAR

[`sf.near.type.v1.Block`](https://github.com/streamingfast/firehose-near/blob/develop/proto/sf/near/type/v1/type.proto)

Solana

[`sf.solana.type.v1.Block`](https://github.com/streamingfast/firehose-solana/blob/develop/proto/sf/solana/type/v1/type.proto)

[solana-v0.1.0.spkg](https://github.com/streamingfast/sf-solana/releases/download/v0.1.0/solana-v0.1.0.spkg)

Cosmos

[`sf.cosmos.type.v2.Block`](https://github.com/streamingfast/firehose-cosmos/blob/develop/cosmos/proto/sf/cosmos/type/v2/block.proto#L10)

Antelope

[`sf.antelope.type.v1.Block`](https://buf.build/pinax/firehose-antelope/docs/main:sf.antelope.type.v1#sf.antelope.type.v1.Block)

Starknet

[`sf.starknet.type.v1.Block`](https://github.com/streamingfast/firehose-starknet/blob/main/proto/sf/starknet/type/v1/block.proto#L8)

Stellar

[`sf.stellar.type.v1.Block`](https://github.com/streamingfast/firehose-stellar/blob/main/proto/sf/stellar/type/v1/block.proto#L7)

### [](https://docs.substreams.dev/reference-material/chains-and-endpoints#evm-extended-vs-base-block-model)

EVM Extended vs Base Block Model

For EVM chains, there are two different types of `Block` models: _Extended_ and _Base_:

*     An **Extended Block** is produced by a full node instrumentation integration, thus containing a rich data model (balance changes, internal calls, storage changes...). 
*     A **Base Block** is produced by a _RPC Poller_ integration, which essentially means that only the data exposed by an RPC endpoint can be included in the data model. 

The following table summarizes the different data contained in each type of `Block`.

![Image 5](https://docs.substreams.dev/~gitbook/image?url=https%3A%2F%2F2510971185-files.gitbook.io%2F%7E%2Ffiles%2Fv0%2Fb%2Fgitbook-x-prod.appspot.com%2Fo%2Fspaces%252FerQrzMtqELZRGAdugCR2%252Fuploads%252Fgit-blob-fb5f5b212b720e7fbad66b2ffc29caff0ec6c745%252Fbase-extended-block.png%3Falt%3Dmedia&width=768&dpr=3&quality=100&sign=73fd3069&sv=2)

Base vs. Extended Block Data Available

The data missing in the Base Block makes the corresponding Protobuf field empty. For example, if you try to read _internal call_ on a Base Block, the list will be empty.

## [](https://docs.substreams.dev/reference-material/chains-and-endpoints#up-to-date-reference-for-all-substreams-endpoints)

Up-to-date Reference for all substreams endpoints

*     See [TheGraphNetworkRegistryApp](https://graph-networks-app.vercel.app/) for a complete list of networks and endpoints. 
*     See [TheGraphNetworkRegistry.json](https://networks-registry.thegraph.com/TheGraphNetworksRegistry.json) for the raw data behind this list (including information like "extended blocks" vs "base blocks"). 

## [](https://docs.substreams.dev/reference-material/chains-and-endpoints#streamingfast-endpoints)

Streamingfast Endpoints

*     **Ethereum Mainnet**: `mainnet.eth.streamingfast.io:443` 
*     **Ethereum Sepolia**: `sepolia.eth.streamingfast.io:443` 
*     **Polygon****Mainnet**: `polygon.streamingfast.io:443` 
*     **Arbitrum One**: `arb-one.streamingfast.io:443` 
*     **BNB**: `bnb.streamingfast.io:443` 
*     **Optimism**: `mainnet.optimism.streamingfast.io:443` 
*     **Avalanche C-Chain Mainnet**: `avalanche-mainnet.streamingfast.io:443` 
*     **NEAR Mainnet**: `mainnet.near.streamingfast.io:443` 
*     **NEAR Testnet**: `testnet.near.streamingfast.io:443` 
*     **Solana Mainnet-Beta**: `mainnet.sol.streamingfast.io:443` 
*     **Solana Devnet**: `devnet.sol.streamingfast.io:443` 
*     **Solana Accounts**: `accounts.mainnet.sol.streamingfast.io:443` 
*     **TRON Native**: `mainnet.tron.streamingfast.io:443` 
*     **TRON EVM**: `mainnet-evm.tron.streamingfast.io:443` 
*     **Injective EVM Testnet**: `testnet.injective-evm.streamingfast.io:443` 
*     **Injective Mainnet**: `mainnet.injective.streamingfast.io:443` 
*     **Injective Testnet**: `testnet.injective.streamingfast.io:443` 
*     **Sei EVM Mainnet**: `evm-mainnet.sei.streamingfast.io:443` 
*     **Starknet Mainnet**: `mainnet.starknet.streamingfast.io:443` 
*     **Starknet Testnet**: `testnet.starknet.streamingfast.io:443` 
*     **Base Mainnet**: `base-mainnet.streamingfast.io:443` 
*     **Monad Mainnet**: `mainnet-base.monad.streamingfast.io:443` 
*     **Stellar Mainnet**: `mainnet.stellar.streamingfast.io:443` 
*     **Stellar Testnet**: `testnet.stellar.streamingfast.io:443` 
*     **Unichain Mainnet**: `mainnet.unichain.streamingfast.io:443` 
*     **World Chain Mainnet**: `mainnet.worldchain.streamingfast.io:443` 
*     **Katana Mainnet**: `katana.streamingfast.io:443` 

## [](https://docs.substreams.dev/reference-material/chains-and-endpoints#community-endpoints)

Community Endpoints

### [](https://docs.substreams.dev/reference-material/chains-and-endpoints#pinax-endpoints)

Pinax Endpoints

*     **Arbitrum One (Mainnet)**: `arbone.substreams.pinax.network:443` 
*     **Arbitrum Sepolia (Testnet)**: `arbsepolia.substreams.pinax.network:443` 
*     **Arweave (Mainnet)**: `arweave.substreams.pinax.network:443` 
*     **Base (Mainnet)**: `base.substreams.pinax.network:443` 
*     **BNB (Mainnet)**: `bsc.substreams.pinax.network:443` 
*     **BNB Chapel (Testnet)**: `bsc.substreams.pinax.network:443` 
*     **Bitcoin (Mainnet)**: `bitcoin.substreams.pinax.network:443` 
*     **EOS (Mainnet)**: `eos.substreams.pinax.network:443` 
*     **EOS (Mainnet) EVM**: `eosevm.substreams.pinax.network:443` 
*     **EOS Jungle4 (Testnet)**: `jungle4.substreams.pinax.network:443` 
*     **EOS Kylin (Testnet)**: `kylin.substreams.pinax.network:443` 
*     **Ethereum (Mainnet)**: `eth.substreams.pinax.network:443` 
*     **Ethereum (Mainnet) Consensus Layer**: `eth-cl.substreams.pinax.network:443` 
*     **Ethereum Holesky (Testnet)**: `holesky.substreams.pinax.network:443` 
*     **Ethereum Holesky (Testnet) Consensus Layer**: `holesky-cl.substreams.pinax.network:443` 
*     **Ethereum Sepolia (Testnet)**: `sepolia.substreams.pinax.network:443` 
*     **Ethereum Sepolia (Testnet) Consensus Layer**: `sepolia-cl.substreams.pinax.network:443` 
*     **Gnosis (Mainnet) Consensus Layer**: `gnosis-cl.substreams.pinax.network:443` 
*     **Gnosis Chiado (Testnet) Consensus Layer**: `chiado-cl.substreams.pinax.network:443` 
*     **Mode Network (Mainnet)**: `mode.substreams.pinax.network:443` 
*     **NEAR (Mainnet)**: `near.substreams.pinax.network:443` 
*     **NEAR (Testnet)**: `neartest.substreams.pinax.network:443` 
*     **Polygon (Mainnet)**: `polygon.substreams.pinax.network:443` 
*     **Polygon Amoy (Testnet)**: `amoy.substreams.pinax.network:443` 
*     **Telos (Mainnet)**: `telos.substreams.pinax.network:443` 
*     **Telos (Testnet)**: `telostest.substreams.pinax.network:443` 
*     **Cosmos Theta (Testnet)**: `theta.substreams.pinax.network:443` 
*     **WAX (Mainnet)**: `wax.substreams.pinax.network:443` 
*     **WAX (Testnet)**: `waxtest.substreams.pinax.network:443` 

You can support other blockchains for Substreams through Firehose instrumentation. Learn more in the [official Firehose documentation](https://firehose.streamingfast.io/).

[Previous Chain Support](https://docs.substreams.dev/reference-material/chain-support)[Next Ethereum Data Model](https://docs.substreams.dev/reference-material/chain-support/ethereum-data-model)

Last updated 2 months ago

Was this helpful?

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


---

## docs:core-concepts

# Core Concepts | Substreams




[Package Registry](https://substreams.dev/)[The Graph](https://thegraph.com/)

More



*   [Introduction](https://docs.substreams.dev/)
*   [Getting Started](https://docs.substreams.dev/getting-started)
*    Tutorials 

    *   [Generate Your First Substreams](https://docs.substreams.dev/tutorials/intro-to-tutorials)
    *   [Consuming a Foundational Store](https://docs.substreams.dev/tutorials/consuming-foundational-store)

*    How-To Guides 

    *   [Install Substreams CLI](https://docs.substreams.dev/how-to-guides/installing-the-cli)
    *   [Developing Substreams](https://docs.substreams.dev/how-to-guides/develop-your-own-substreams)
    *   [Composing Substreams](https://docs.substreams.dev/how-to-guides/composing-substreams)
    *   [Consuming Substreams](https://docs.substreams.dev/how-to-guides/sinks)
    *   [Publishing a Substreams Package](https://docs.substreams.dev/how-to-guides/publish-package)

*    Reference Material 

    *   [CLI Reference](https://docs.substreams.dev/reference-material/command-line-interface)
    *   [Core Concepts](https://docs.substreams.dev/reference-material/core-concepts)

        *   [Architecture & Parallel Execution](https://docs.substreams.dev/reference-material/core-concepts/architecture)
        *   [RPC Protocol](https://docs.substreams.dev/reference-material/core-concepts/rpc-protocol)
        *   [Foundational Stores](https://docs.substreams.dev/reference-material/core-concepts/foundational-store-reference)
        *   [Module Concepts](https://docs.substreams.dev/reference-material/core-concepts/modules)
        *   [Module Caching](https://docs.substreams.dev/reference-material/core-concepts/module-caching)
        *   [Reliability Guarantees](https://docs.substreams.dev/reference-material/core-concepts/reliability-guarantees)
        *   [FAQ](https://docs.substreams.dev/reference-material/core-concepts/faq)

    *   [Manifest & Components](https://docs.substreams.dev/reference-material/manifest-and-components)
    *   [Chain Support](https://docs.substreams.dev/reference-material/chain-support)
    *   [Sinks Reference](https://docs.substreams.dev/reference-material/sql)
    *   [Operators](https://docs.substreams.dev/reference-material/operators)
    *   [Development Tools](https://docs.substreams.dev/reference-material/development-tools)
    *   [Change log](https://docs.substreams.dev/reference-material/change-log)

*    Decentralized Indexing 

    *   [What is The Graph?](https://thegraph.com/docs/en/about/)

[Powered by GitBook](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)[](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)

On this page

Was this helpful?

Copy

On this page

1.   [Reference Material](https://docs.substreams.dev/reference-material)

# Core Concepts

[Architecture & Parallel Execution](https://docs.substreams.dev/reference-material/core-concepts/architecture)[RPC Protocol](https://docs.substreams.dev/reference-material/core-concepts/rpc-protocol)[Foundational Stores](https://docs.substreams.dev/reference-material/core-concepts/foundational-store-reference)[Module Concepts](https://docs.substreams.dev/reference-material/core-concepts/modules)[Module Caching](https://docs.substreams.dev/reference-material/core-concepts/module-caching)[Reliability Guarantees](https://docs.substreams.dev/reference-material/core-concepts/reliability-guarantees)[FAQ](https://docs.substreams.dev/reference-material/core-concepts/faq)

[Previous CLI Reference](https://docs.substreams.dev/reference-material/command-line-interface)[Next Architecture & Parallel Execution](https://docs.substreams.dev/reference-material/core-concepts/architecture)

Last updated 3 months ago

Was this helpful?

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


---

## docs:operators

# Operators | Substreams




[Package Registry](https://substreams.dev/)[The Graph](https://thegraph.com/)

More



*   [Introduction](https://docs.substreams.dev/)
*   [Getting Started](https://docs.substreams.dev/getting-started)
*    Tutorials 

    *   [Generate Your First Substreams](https://docs.substreams.dev/tutorials/intro-to-tutorials)
    *   [Consuming a Foundational Store](https://docs.substreams.dev/tutorials/consuming-foundational-store)

*    How-To Guides 

    *   [Install Substreams CLI](https://docs.substreams.dev/how-to-guides/installing-the-cli)
    *   [Developing Substreams](https://docs.substreams.dev/how-to-guides/develop-your-own-substreams)
    *   [Composing Substreams](https://docs.substreams.dev/how-to-guides/composing-substreams)
    *   [Consuming Substreams](https://docs.substreams.dev/how-to-guides/sinks)
    *   [Publishing a Substreams Package](https://docs.substreams.dev/how-to-guides/publish-package)

*    Reference Material 

    *   [CLI Reference](https://docs.substreams.dev/reference-material/command-line-interface)
    *   [Core Concepts](https://docs.substreams.dev/reference-material/core-concepts)
    *   [Manifest & Components](https://docs.substreams.dev/reference-material/manifest-and-components)
    *   [Chain Support](https://docs.substreams.dev/reference-material/chain-support)
    *   [Sinks Reference](https://docs.substreams.dev/reference-material/sql)
    *   [Operators](https://docs.substreams.dev/reference-material/operators)

        *   [Hosting Foundational Stores](https://docs.substreams.dev/reference-material/operators/hosting-foundational-stores)

    *   [Development Tools](https://docs.substreams.dev/reference-material/development-tools)
    *   [Change log](https://docs.substreams.dev/reference-material/change-log)

*    Decentralized Indexing 

    *   [What is The Graph?](https://thegraph.com/docs/en/about/)

[Powered by GitBook](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)[](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)

On this page

Was this helpful?

Copy

On this page

1.   [Reference Material](https://docs.substreams.dev/reference-material)

# Operators

[Hosting Foundational Stores](https://docs.substreams.dev/reference-material/operators/hosting-foundational-stores)

[Previous Reorg Handling](https://docs.substreams.dev/reference-material/sql/sql/reorg-handling)[Next Hosting Foundational Stores](https://docs.substreams.dev/reference-material/operators/hosting-foundational-stores)

Last updated 3 months ago

Was this helpful?

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


---

## sf:authentication

# Substreams




[Package Registry](https://substreams.dev/)[The Graph](https://thegraph.com/)

More



*   [Introduction](https://substreams.streamingfast.io/)
*   [Getting Started](https://substreams.streamingfast.io/getting-started)
*    Tutorials 

    *   [Generate Your First Substreams](https://substreams.streamingfast.io/tutorials/intro-to-tutorials)
    *   [Consuming a Foundational Store](https://substreams.streamingfast.io/tutorials/consuming-foundational-store)

*    How-To Guides 

    *   [Install Substreams CLI](https://substreams.streamingfast.io/how-to-guides/installing-the-cli)
    *   [Developing Substreams](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams)
    *   [Composing Substreams](https://substreams.streamingfast.io/how-to-guides/composing-substreams)
    *   [Consuming Substreams](https://substreams.streamingfast.io/how-to-guides/sinks)
    *   [Publishing a Substreams Package](https://substreams.streamingfast.io/how-to-guides/publish-package)

*    Reference Material 

    *   [CLI Reference](https://substreams.streamingfast.io/reference-material/command-line-interface)
    *   [Core Concepts](https://substreams.streamingfast.io/reference-material/core-concepts)
    *   [Manifest & Components](https://substreams.streamingfast.io/reference-material/manifest-and-components)
    *   [Chain Support](https://substreams.streamingfast.io/reference-material/chain-support)
    *   [Sinks Reference](https://substreams.streamingfast.io/reference-material/sql)
    *   [Operators](https://substreams.streamingfast.io/reference-material/operators)
    *   [Development Tools](https://substreams.streamingfast.io/reference-material/development-tools)
    *   [Change log](https://substreams.streamingfast.io/reference-material/change-log)

*    Decentralized Indexing 

    *   [What is The Graph?](https://thegraph.com/docs/en/about/)

[Powered by GitBook](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)[](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)

## Page not found

The page you are looking for doesn't exist.

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


---

## sf:chains-endpoints

# Chains & Endpoints | Substreams




[Package Registry](https://substreams.dev/)[The Graph](https://thegraph.com/)

More



*   [Introduction](https://substreams.streamingfast.io/)
*   [Getting Started](https://substreams.streamingfast.io/getting-started)
*    Tutorials 

    *   [Generate Your First Substreams](https://substreams.streamingfast.io/tutorials/intro-to-tutorials)
    *   [Consuming a Foundational Store](https://substreams.streamingfast.io/tutorials/consuming-foundational-store)

*    How-To Guides 

    *   [Install Substreams CLI](https://substreams.streamingfast.io/how-to-guides/installing-the-cli)
    *   [Developing Substreams](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams)
    *   [Composing Substreams](https://substreams.streamingfast.io/how-to-guides/composing-substreams)
    *   [Consuming Substreams](https://substreams.streamingfast.io/how-to-guides/sinks)
    *   [Publishing a Substreams Package](https://substreams.streamingfast.io/how-to-guides/publish-package)

*    Reference Material 

    *   [CLI Reference](https://substreams.streamingfast.io/reference-material/command-line-interface)
    *   [Core Concepts](https://substreams.streamingfast.io/reference-material/core-concepts)
    *   [Manifest & Components](https://substreams.streamingfast.io/reference-material/manifest-and-components)
    *   [Chain Support](https://substreams.streamingfast.io/reference-material/chain-support)

        *   [Chains & Endpoints](https://substreams.streamingfast.io/reference-material/chain-support/chains-and-endpoints)
        *   [Ethereum Data Model](https://substreams.streamingfast.io/reference-material/chain-support/ethereum-data-model)
        *   [Flashblocks support](https://substreams.streamingfast.io/reference-material/chain-support/flashblocks)

    *   [Sinks Reference](https://substreams.streamingfast.io/reference-material/sql)
    *   [Operators](https://substreams.streamingfast.io/reference-material/operators)
    *   [Development Tools](https://substreams.streamingfast.io/reference-material/development-tools)
    *   [Change log](https://substreams.streamingfast.io/reference-material/change-log)

*    Decentralized Indexing 

    *   [What is The Graph?](https://thegraph.com/docs/en/about/)

[Powered by GitBook](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)[](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)

On this page

*   [Chains and endpoints overview](https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints#chains-and-endpoints-overview)
*   [Supported blockchains and Protobuf models](https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints#supported-blockchains-and-protobuf-models)
*   [EVM Extended vs Base Block Model](https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints#evm-extended-vs-base-block-model)
*   [Up-to-date Reference for all substreams endpoints](https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints#up-to-date-reference-for-all-substreams-endpoints)
*   [Streamingfast Endpoints](https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints#streamingfast-endpoints)
*   [Community Endpoints](https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints#community-endpoints)
*   [Pinax Endpoints](https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints#pinax-endpoints)

Was this helpful?

[Edit](https://github.com/streamingfast/substreams/blob/develop/docs/references/chains-and-endpoints.md)

On this page

1.   [Reference Material](https://substreams.streamingfast.io/reference-material)
2.   [Chain Support](https://substreams.streamingfast.io/reference-material/chain-support)

# Chains & Endpoints

StreamingFast Substreams chains and endpoints

## [](https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints#chains-and-endpoints-overview)

Chains and endpoints overview

The different blockchains have separate endpoints that Substreams uses. You will use the endpoint that matches the blockchain you've selected for your development initiative.

### [](https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints#supported-blockchains-and-protobuf-models)

Supported blockchains and Protobuf models

There are different Substreams providers that you can use. StreamingFast and Pinax are the largest providers currently.

Protobuf definitions and public endpoints are provided for the supported protocols and chains.

**Tip**: All of the endpoints listed in the documentation require [authentication](https://substreams.streamingfast.io/how-to-guides/installing-the-cli/authentication) before use.

**Important**_:_ Endpoints serve protobuf models specific to the underlying blockchain protocol and must match the `source:` field for the module.

**Streaming a**`sf.near.type.v1.Block`**from an Ethereum endpoint does not work!**

Protocol

Proto model

Latest package

Ethereum

[`sf.ethereum.type.v2.Block`](https://github.com/streamingfast/firehose-ethereum/blob/develop/proto/sf/ethereum/type/v2/type.proto)

[ethereum-v0.10.4.spkg](https://github.com/streamingfast/sf-ethereum/releases/download/v0.10.2/ethereum-v0.10.4.spkg)

Monad

[`sf.ethereum.type.v2.Block`](https://github.com/streamingfast/firehose-ethereum/blob/develop/proto/sf/ethereum/type/v2/type.proto)

NEAR

[`sf.near.type.v1.Block`](https://github.com/streamingfast/firehose-near/blob/develop/proto/sf/near/type/v1/type.proto)

Solana

[`sf.solana.type.v1.Block`](https://github.com/streamingfast/firehose-solana/blob/develop/proto/sf/solana/type/v1/type.proto)

[solana-v0.1.0.spkg](https://github.com/streamingfast/sf-solana/releases/download/v0.1.0/solana-v0.1.0.spkg)

Cosmos

[`sf.cosmos.type.v2.Block`](https://github.com/streamingfast/firehose-cosmos/blob/develop/cosmos/proto/sf/cosmos/type/v2/block.proto#L10)

Antelope

[`sf.antelope.type.v1.Block`](https://buf.build/pinax/firehose-antelope/docs/main:sf.antelope.type.v1#sf.antelope.type.v1.Block)

Starknet

[`sf.starknet.type.v1.Block`](https://github.com/streamingfast/firehose-starknet/blob/main/proto/sf/starknet/type/v1/block.proto#L8)

Stellar

[`sf.stellar.type.v1.Block`](https://github.com/streamingfast/firehose-stellar/blob/main/proto/sf/stellar/type/v1/block.proto#L7)

### [](https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints#evm-extended-vs-base-block-model)

EVM Extended vs Base Block Model

For EVM chains, there are two different types of `Block` models: _Extended_ and _Base_:

*     An **Extended Block** is produced by a full node instrumentation integration, thus containing a rich data model (balance changes, internal calls, storage changes...). 
*     A **Base Block** is produced by a _RPC Poller_ integration, which essentially means that only the data exposed by an RPC endpoint can be included in the data model. 

The following table summarizes the different data contained in each type of `Block`.

![Image 5](https://docs.substreams.dev/~gitbook/image?url=https%3A%2F%2F2510971185-files.gitbook.io%2F%7E%2Ffiles%2Fv0%2Fb%2Fgitbook-x-prod.appspot.com%2Fo%2Fspaces%252FerQrzMtqELZRGAdugCR2%252Fuploads%252Fgit-blob-fb5f5b212b720e7fbad66b2ffc29caff0ec6c745%252Fbase-extended-block.png%3Falt%3Dmedia&width=768&dpr=3&quality=100&sign=73fd3069&sv=2)

Base vs. Extended Block Data Available

The data missing in the Base Block makes the corresponding Protobuf field empty. For example, if you try to read _internal call_ on a Base Block, the list will be empty.

## [](https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints#up-to-date-reference-for-all-substreams-endpoints)

Up-to-date Reference for all substreams endpoints

*     See [TheGraphNetworkRegistryApp](https://graph-networks-app.vercel.app/) for a complete list of networks and endpoints. 
*     See [TheGraphNetworkRegistry.json](https://networks-registry.thegraph.com/TheGraphNetworksRegistry.json) for the raw data behind this list (including information like "extended blocks" vs "base blocks"). 

## [](https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints#streamingfast-endpoints)

Streamingfast Endpoints

*     **Ethereum Mainnet**: `mainnet.eth.streamingfast.io:443` 
*     **Ethereum Sepolia**: `sepolia.eth.streamingfast.io:443` 
*     **Polygon****Mainnet**: `polygon.streamingfast.io:443` 
*     **Arbitrum One**: `arb-one.streamingfast.io:443` 
*     **BNB**: `bnb.streamingfast.io:443` 
*     **Optimism**: `mainnet.optimism.streamingfast.io:443` 
*     **Avalanche C-Chain Mainnet**: `avalanche-mainnet.streamingfast.io:443` 
*     **NEAR Mainnet**: `mainnet.near.streamingfast.io:443` 
*     **NEAR Testnet**: `testnet.near.streamingfast.io:443` 
*     **Solana Mainnet-Beta**: `mainnet.sol.streamingfast.io:443` 
*     **Solana Devnet**: `devnet.sol.streamingfast.io:443` 
*     **Solana Accounts**: `accounts.mainnet.sol.streamingfast.io:443` 
*     **TRON Native**: `mainnet.tron.streamingfast.io:443` 
*     **TRON EVM**: `mainnet-evm.tron.streamingfast.io:443` 
*     **Injective EVM Testnet**: `testnet.injective-evm.streamingfast.io:443` 
*     **Injective Mainnet**: `mainnet.injective.streamingfast.io:443` 
*     **Injective Testnet**: `testnet.injective.streamingfast.io:443` 
*     **Sei EVM Mainnet**: `evm-mainnet.sei.streamingfast.io:443` 
*     **Starknet Mainnet**: `mainnet.starknet.streamingfast.io:443` 
*     **Starknet Testnet**: `testnet.starknet.streamingfast.io:443` 
*     **Base Mainnet**: `base-mainnet.streamingfast.io:443` 
*     **Monad Mainnet**: `mainnet-base.monad.streamingfast.io:443` 
*     **Stellar Mainnet**: `mainnet.stellar.streamingfast.io:443` 
*     **Stellar Testnet**: `testnet.stellar.streamingfast.io:443` 
*     **Unichain Mainnet**: `mainnet.unichain.streamingfast.io:443` 
*     **World Chain Mainnet**: `mainnet.worldchain.streamingfast.io:443` 
*     **Katana Mainnet**: `katana.streamingfast.io:443` 

## [](https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints#community-endpoints)

Community Endpoints

### [](https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints#pinax-endpoints)

Pinax Endpoints

*     **Arbitrum One (Mainnet)**: `arbone.substreams.pinax.network:443` 
*     **Arbitrum Sepolia (Testnet)**: `arbsepolia.substreams.pinax.network:443` 
*     **Arweave (Mainnet)**: `arweave.substreams.pinax.network:443` 
*     **Base (Mainnet)**: `base.substreams.pinax.network:443` 
*     **BNB (Mainnet)**: `bsc.substreams.pinax.network:443` 
*     **BNB Chapel (Testnet)**: `bsc.substreams.pinax.network:443` 
*     **Bitcoin (Mainnet)**: `bitcoin.substreams.pinax.network:443` 
*     **EOS (Mainnet)**: `eos.substreams.pinax.network:443` 
*     **EOS (Mainnet) EVM**: `eosevm.substreams.pinax.network:443` 
*     **EOS Jungle4 (Testnet)**: `jungle4.substreams.pinax.network:443` 
*     **EOS Kylin (Testnet)**: `kylin.substreams.pinax.network:443` 
*     **Ethereum (Mainnet)**: `eth.substreams.pinax.network:443` 
*     **Ethereum (Mainnet) Consensus Layer**: `eth-cl.substreams.pinax.network:443` 
*     **Ethereum Holesky (Testnet)**: `holesky.substreams.pinax.network:443` 
*     **Ethereum Holesky (Testnet) Consensus Layer**: `holesky-cl.substreams.pinax.network:443` 
*     **Ethereum Sepolia (Testnet)**: `sepolia.substreams.pinax.network:443` 
*     **Ethereum Sepolia (Testnet) Consensus Layer**: `sepolia-cl.substreams.pinax.network:443` 
*     **Gnosis (Mainnet) Consensus Layer**: `gnosis-cl.substreams.pinax.network:443` 
*     **Gnosis Chiado (Testnet) Consensus Layer**: `chiado-cl.substreams.pinax.network:443` 
*     **Mode Network (Mainnet)**: `mode.substreams.pinax.network:443` 
*     **NEAR (Mainnet)**: `near.substreams.pinax.network:443` 
*     **NEAR (Testnet)**: `neartest.substreams.pinax.network:443` 
*     **Polygon (Mainnet)**: `polygon.substreams.pinax.network:443` 
*     **Polygon Amoy (Testnet)**: `amoy.substreams.pinax.network:443` 
*     **Telos (Mainnet)**: `telos.substreams.pinax.network:443` 
*     **Telos (Testnet)**: `telostest.substreams.pinax.network:443` 
*     **Cosmos Theta (Testnet)**: `theta.substreams.pinax.network:443` 
*     **WAX (Mainnet)**: `wax.substreams.pinax.network:443` 
*     **WAX (Testnet)**: `waxtest.substreams.pinax.network:443` 

You can support other blockchains for Substreams through Firehose instrumentation. Learn more in the [official Firehose documentation](https://firehose.streamingfast.io/).

[Previous Chain Support](https://substreams.streamingfast.io/reference-material/chain-support)[Next Ethereum Data Model](https://substreams.streamingfast.io/reference-material/chain-support/ethereum-data-model)

Last updated 2 months ago

Was this helpful?

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


---

## sf:reliability-guarantees

# Substreams




[Package Registry](https://substreams.dev/)[The Graph](https://thegraph.com/)

More



*   [Introduction](https://substreams.streamingfast.io/)
*   [Getting Started](https://substreams.streamingfast.io/getting-started)
*    Tutorials 

    *   [Generate Your First Substreams](https://substreams.streamingfast.io/tutorials/intro-to-tutorials)
    *   [Consuming a Foundational Store](https://substreams.streamingfast.io/tutorials/consuming-foundational-store)

*    How-To Guides 

    *   [Install Substreams CLI](https://substreams.streamingfast.io/how-to-guides/installing-the-cli)
    *   [Developing Substreams](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams)
    *   [Composing Substreams](https://substreams.streamingfast.io/how-to-guides/composing-substreams)
    *   [Consuming Substreams](https://substreams.streamingfast.io/how-to-guides/sinks)
    *   [Publishing a Substreams Package](https://substreams.streamingfast.io/how-to-guides/publish-package)

*    Reference Material 

    *   [CLI Reference](https://substreams.streamingfast.io/reference-material/command-line-interface)
    *   [Core Concepts](https://substreams.streamingfast.io/reference-material/core-concepts)
    *   [Manifest & Components](https://substreams.streamingfast.io/reference-material/manifest-and-components)
    *   [Chain Support](https://substreams.streamingfast.io/reference-material/chain-support)
    *   [Sinks Reference](https://substreams.streamingfast.io/reference-material/sql)
    *   [Operators](https://substreams.streamingfast.io/reference-material/operators)
    *   [Development Tools](https://substreams.streamingfast.io/reference-material/development-tools)
    *   [Change log](https://substreams.streamingfast.io/reference-material/change-log)

*    Decentralized Indexing 

    *   [What is The Graph?](https://thegraph.com/docs/en/about/)

[Powered by GitBook](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)[](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)

## Page not found

The page you are looking for doesn't exist.

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


---

## sf:faq

# FAQ | Substreams




[Package Registry](https://substreams.dev/)[The Graph](https://thegraph.com/)

More



*   [Introduction](https://substreams.streamingfast.io/)
*   [Getting Started](https://substreams.streamingfast.io/getting-started)
*    Tutorials 

    *   [Generate Your First Substreams](https://substreams.streamingfast.io/tutorials/intro-to-tutorials)
    *   [Consuming a Foundational Store](https://substreams.streamingfast.io/tutorials/consuming-foundational-store)

*    How-To Guides 

    *   [Install Substreams CLI](https://substreams.streamingfast.io/how-to-guides/installing-the-cli)
    *   [Developing Substreams](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams)
    *   [Composing Substreams](https://substreams.streamingfast.io/how-to-guides/composing-substreams)
    *   [Consuming Substreams](https://substreams.streamingfast.io/how-to-guides/sinks)
    *   [Publishing a Substreams Package](https://substreams.streamingfast.io/how-to-guides/publish-package)

*    Reference Material 

    *   [CLI Reference](https://substreams.streamingfast.io/reference-material/command-line-interface)
    *   [Core Concepts](https://substreams.streamingfast.io/reference-material/core-concepts)

        *   [Architecture & Parallel Execution](https://substreams.streamingfast.io/reference-material/core-concepts/architecture)
        *   [RPC Protocol](https://substreams.streamingfast.io/reference-material/core-concepts/rpc-protocol)
        *   [Foundational Stores](https://substreams.streamingfast.io/reference-material/core-concepts/foundational-store-reference)
        *   [Module Concepts](https://substreams.streamingfast.io/reference-material/core-concepts/modules)
        *   [Module Caching](https://substreams.streamingfast.io/reference-material/core-concepts/module-caching)
        *   [Reliability Guarantees](https://substreams.streamingfast.io/reference-material/core-concepts/reliability-guarantees)
        *   [FAQ](https://substreams.streamingfast.io/reference-material/core-concepts/faq)

    *   [Manifest & Components](https://substreams.streamingfast.io/reference-material/manifest-and-components)
    *   [Chain Support](https://substreams.streamingfast.io/reference-material/chain-support)
    *   [Sinks Reference](https://substreams.streamingfast.io/reference-material/sql)
    *   [Operators](https://substreams.streamingfast.io/reference-material/operators)
    *   [Development Tools](https://substreams.streamingfast.io/reference-material/development-tools)
    *   [Change log](https://substreams.streamingfast.io/reference-material/change-log)

*    Decentralized Indexing 

    *   [What is The Graph?](https://thegraph.com/docs/en/about/)

[Powered by GitBook](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)[](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)

On this page

*   [Substreams FAQ overview](https://substreams.streamingfast.io/reference-and-specs/faq#substreams-faq-overview)
*   [What is Substreams?](https://substreams.streamingfast.io/reference-and-specs/faq#what-is-substreams)
*   [Do I need Firehose to use Substreams?](https://substreams.streamingfast.io/reference-and-specs/faq#do-i-need-firehose-to-use-substreams)
*   [Is it possible to use Substreams in my subgraph?](https://substreams.streamingfast.io/reference-and-specs/faq#is-it-possible-to-use-substreams-in-my-subgraph)
*   [Is it possible to use Substreams for production deployments?](https://substreams.streamingfast.io/reference-and-specs/faq#is-it-possible-to-use-substreams-for-production-deployments)
*   [What's in the Substreams name?](https://substreams.streamingfast.io/reference-and-specs/faq#whats-in-the-substreams-name)
*   [What is the substreams CLI?](https://substreams.streamingfast.io/reference-and-specs/faq#what-is-the-substreams-cli)
*   [How do I get a Substreams authentication token?](https://substreams.streamingfast.io/reference-and-specs/faq#how-do-i-get-a-substreams-authentication-token)
*   [My Substreams authentication token isn’t working, what do I do?](https://substreams.streamingfast.io/reference-and-specs/faq#my-substreams-authentication-token-isnt-working-what-do-i-do)
*   [How do I create a Substreams module?](https://substreams.streamingfast.io/reference-and-specs/faq#how-do-i-create-a-substreams-module)
*   [What is Substreams used for?](https://substreams.streamingfast.io/reference-and-specs/faq#what-is-substreams-used-for)
*   [Is Substreams free?](https://substreams.streamingfast.io/reference-and-specs/faq#is-substreams-free)
*   [How does a developer reach the information returned from a call to Substreams from a web-based UI?](https://substreams.streamingfast.io/reference-and-specs/faq#how-does-a-developer-reach-the-information-returned-from-a-call-to-substreams-from-a-web-based-ui)
*   [Is it possible to listen for new blocks?](https://substreams.streamingfast.io/reference-and-specs/faq#is-it-possible-to-listen-for-new-blocks)
*   [Does StreamingFast have a Discord?](https://substreams.streamingfast.io/reference-and-specs/faq#does-streamingfast-have-a-discord)
*   [Is StreamingFast on Twitter?](https://substreams.streamingfast.io/reference-and-specs/faq#is-streamingfast-on-twitter)
*   [Is StreamingFast on YouTube?](https://substreams.streamingfast.io/reference-and-specs/faq#is-streamingfast-on-youtube)
*   [Who is dfuse?](https://substreams.streamingfast.io/reference-and-specs/faq#who-is-dfuse)
*   [What is Sparkle?](https://substreams.streamingfast.io/reference-and-specs/faq#what-is-sparkle)
*   [Who is StreamingFast?](https://substreams.streamingfast.io/reference-and-specs/faq#who-is-streamingfast)
*   [Why the wasm32-unknown-unknown target?](https://substreams.streamingfast.io/reference-and-specs/faq#why-the-wasm32-unknown-unknown-target)
*   [Why does the output show "@unknown" instead of "@type" and the decoding failed only showing "@str" and "@bytes"](https://substreams.streamingfast.io/reference-and-specs/faq#why-does-the-output-show-unknown-instead-of-type-and-the-decoding-failed-only-showing-str-and-bytes)
*   [Can I retrieve Mempool data with Substreams?](https://substreams.streamingfast.io/reference-and-specs/faq#can-i-retrieve-mempool-data-with-substreams)

Was this helpful?

[Edit](https://github.com/streamingfast/substreams/blob/develop/docs/references/faq.md)

On this page

1.   [Reference Material](https://substreams.streamingfast.io/reference-material)
2.   [Core Concepts](https://substreams.streamingfast.io/reference-material/core-concepts)

# FAQ

StreamingFast Substreams frequently asked questions

## [](https://substreams.streamingfast.io/reference-and-specs/faq#substreams-faq-overview)

**Substreams FAQ overview**

You can find answers to common Substreams questions in the FAQ documentation. If the answer you're looking for is not included, [contact the StreamingFast team](https://discord.gg/mYPcRAzeVN) through Discord to get help.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#what-is-substreams)

**What is Substreams?**

Substreams is an exceptionally powerful processing engine capable of consuming streams of rich blockchain data. Substreams refines and shapes the data for painless digestion by end-user applications, such as decentralized exchanges.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#do-i-need-firehose-to-use-substreams)

**Do I need Firehose to use Substreams?**

Developers do not need a dedicated installation of Firehose to use Substreams. StreamingFast provides a public Firehose endpoint made available to developers.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#is-it-possible-to-use-substreams-in-my-subgraph)

**Is it possible to use Substreams in my subgraph?**

Not anymore.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#is-it-possible-to-use-substreams-for-production-deployments)

**Is it possible to use Substreams for production deployments?**

Yes. Substreams is [generally available](https://streamingfastio.medium.com/substreams-reach-general-availability-48272f6e942e) and used in production at multiple outlets.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#whats-in-the-substreams-name)

**What's in the Substreams name?**

Substreams is the name of the engine, and of the product. It is to be capitalized and kept plural. One can speak of an individual _module_ or individual _stream_ but in general, when speaking about the engine, you would use the word "_Substreams"_.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#what-is-the-substreams-cli)

**What is the**`substreams`**CLI?**

The [`substreams` command line interface (CLI)](https://substreams.streamingfast.io/reference-material/command-line-interface) is the main tool developers use to use the Substreams engine. The [`substreams` CLI](https://substreams.streamingfast.io/reference-material/command-line-interface) provides a range of features, commands, and flags. Additional information for the [`substreams` CLI](https://substreams.streamingfast.io/reference-material/command-line-interface) is available in the Substreams documentation.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#how-do-i-get-a-substreams-authentication-token)

**How do I get a Substreams authentication token?**

Authentication tokens are required to use Substreams and connect to the public Firehose endpoint. Full [instructions for obtaining a StreamingFast authentication token](https://substreams.streamingfast.io/how-to-guides/installing-the-cli/authentication) are available in the Substreams documentation.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#my-substreams-authentication-token-isnt-working-what-do-i-do)

**My Substreams authentication token isn’t working, what do I do?**

The StreamingFast team is [available on Discord to resolve problems](https://discord.gg/jZwqxJAvRs) related to obtaining or using authentication tokens.

The Substreams documentation also [provides general instructions surrounding authentication](https://substreams.streamingfast.io/how-to-guides/installing-the-cli/authentication) tokens.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#how-do-i-create-a-substreams-module)

**How do I create a Substreams module?**

Developers create their own Substreams implementations in a variety of ways. Check out one of [tutorial](https://substreams.streamingfast.io/tutorials/intro-to-tutorials) to start from some pre-made building blocks.

The Substreams documentation [provides a Developer's guide](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams) to assist you to understand and use Substreams.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#what-is-substreams-used-for)

**What is Substreams used for?**

Substreams and Firehose work together to index and process blockchain data. Substreams is used for transforming rich blockchain data and exposing it to the needs of application developers.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#is-substreams-free)

**Is Substreams free?**

Yes, Substreams is an open-source project and there are free (albeit rate-limited) endpoints available.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#how-does-a-developer-reach-the-information-returned-from-a-call-to-substreams-from-a-web-based-ui)

**How does a developer reach the information returned from a call to Substreams from a web-based UI?**

Substreams is not meant to be piped to a web UI, it’s a data transformation layer. Some sinks might expose APIs for web browsers, however, it's not the responsibility of Substreams.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#is-it-possible-to-listen-for-new-blocks)

Is it possible to listen for new blocks?

Specifying a stop block value of zero (0), the default enables transparent handoff from historical to real-time blocks.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#does-streamingfast-have-a-discord)

**Does StreamingFast have a Discord?**

Yes, [join the StreamingFast Discord](https://discord.gg/jZwqxJAvRs).

### [](https://substreams.streamingfast.io/reference-and-specs/faq#is-streamingfast-on-twitter)

**Is StreamingFast on Twitter?**

Yes, [find StreamingFast on their official Twitter account](https://twitter.com/streamingfastio).

### [](https://substreams.streamingfast.io/reference-and-specs/faq#is-streamingfast-on-youtube)

**Is StreamingFast on YouTube?**

Yes, [find StreamingFast on their official YouTube account](https://www.youtube.com/c/streamingfast).

### [](https://substreams.streamingfast.io/reference-and-specs/faq#who-is-dfuse)

**Who is dfuse?**

StreamingFast was originally called dfuse. The company changed its name and is in the process of rebranding.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#what-is-sparkle)

What is Sparkle?

Substreams is the successor of [StreamingFast Sparkle](https://github.com/streamingfast/sparkle). Substreams enables greater composability, and provides similar parallelization capabilities. Sparkle is deprecated.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#who-is-streamingfast)

**Who is StreamingFast?**

StreamingFast is a protocol infrastructure company providing a massively scalable architecture for streaming blockchain data. StreamingFast is one of the core developers working alongside The Graph Foundation.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#why-the-wasm32-unknown-unknown-target)

Why the `wasm32-unknown-unknown` target?

The first unknown is the system you are compiling on, and the second is the system you are targeting.

“Compile on almost any machine, run on almost any machine.”

Additional information [is available in the Github issue for WASM-bindgen](https://github.com/rustwasm/wasm-bindgen/issues/979).

### [](https://substreams.streamingfast.io/reference-and-specs/faq#why-does-the-output-show-unknown-instead-of-type-and-the-decoding-failed-only-showing-str-and-bytes)

Why does the output show "@unknown" instead of "@type" and the decoding failed only showing "@str" and "@bytes"

Check to make sure the module's output type matches the protobuf definition. In some cases, the renamed protobuf package isn't updated in the `substreams.yaml` manifest file's `module.output.type` field, creating an incompatibility.

### [](https://substreams.streamingfast.io/reference-and-specs/faq#can-i-retrieve-mempool-data-with-substreams)

Can I retrieve Mempool data with Substreams?

No, it is currently NOT possible to retrieve Mempool data with Substreams.

[Previous Reliability Guarantees](https://substreams.streamingfast.io/reference-material/core-concepts/reliability-guarantees)[Next Manifest & Components](https://substreams.streamingfast.io/reference-material/manifest-and-components)

Last updated 3 months ago

Was this helpful?

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


---

## sf:packages

# Substreams




[Package Registry](https://substreams.dev/)[The Graph](https://thegraph.com/)

More



*   [Introduction](https://substreams.streamingfast.io/)
*   [Getting Started](https://substreams.streamingfast.io/getting-started)
*    Tutorials 

    *   [Generate Your First Substreams](https://substreams.streamingfast.io/tutorials/intro-to-tutorials)
    *   [Consuming a Foundational Store](https://substreams.streamingfast.io/tutorials/consuming-foundational-store)

*    How-To Guides 

    *   [Install Substreams CLI](https://substreams.streamingfast.io/how-to-guides/installing-the-cli)
    *   [Developing Substreams](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams)
    *   [Composing Substreams](https://substreams.streamingfast.io/how-to-guides/composing-substreams)
    *   [Consuming Substreams](https://substreams.streamingfast.io/how-to-guides/sinks)
    *   [Publishing a Substreams Package](https://substreams.streamingfast.io/how-to-guides/publish-package)

*    Reference Material 

    *   [CLI Reference](https://substreams.streamingfast.io/reference-material/command-line-interface)
    *   [Core Concepts](https://substreams.streamingfast.io/reference-material/core-concepts)
    *   [Manifest & Components](https://substreams.streamingfast.io/reference-material/manifest-and-components)
    *   [Chain Support](https://substreams.streamingfast.io/reference-material/chain-support)
    *   [Sinks Reference](https://substreams.streamingfast.io/reference-material/sql)
    *   [Operators](https://substreams.streamingfast.io/reference-material/operators)
    *   [Development Tools](https://substreams.streamingfast.io/reference-material/development-tools)
    *   [Change log](https://substreams.streamingfast.io/reference-material/change-log)

*    Decentralized Indexing 

    *   [What is The Graph?](https://thegraph.com/docs/en/about/)

[Powered by GitBook](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)[](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)

## Page not found

The page you are looking for doesn't exist.

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


---

## sf:manifests

# Substreams




[Package Registry](https://substreams.dev/)[The Graph](https://thegraph.com/)

More



*   [Introduction](https://substreams.streamingfast.io/)
*   [Getting Started](https://substreams.streamingfast.io/getting-started)
*    Tutorials 

    *   [Generate Your First Substreams](https://substreams.streamingfast.io/tutorials/intro-to-tutorials)
    *   [Consuming a Foundational Store](https://substreams.streamingfast.io/tutorials/consuming-foundational-store)

*    How-To Guides 

    *   [Install Substreams CLI](https://substreams.streamingfast.io/how-to-guides/installing-the-cli)
    *   [Developing Substreams](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams)
    *   [Composing Substreams](https://substreams.streamingfast.io/how-to-guides/composing-substreams)
    *   [Consuming Substreams](https://substreams.streamingfast.io/how-to-guides/sinks)
    *   [Publishing a Substreams Package](https://substreams.streamingfast.io/how-to-guides/publish-package)

*    Reference Material 

    *   [CLI Reference](https://substreams.streamingfast.io/reference-material/command-line-interface)
    *   [Core Concepts](https://substreams.streamingfast.io/reference-material/core-concepts)
    *   [Manifest & Components](https://substreams.streamingfast.io/reference-material/manifest-and-components)
    *   [Chain Support](https://substreams.streamingfast.io/reference-material/chain-support)
    *   [Sinks Reference](https://substreams.streamingfast.io/reference-material/sql)
    *   [Operators](https://substreams.streamingfast.io/reference-material/operators)
    *   [Development Tools](https://substreams.streamingfast.io/reference-material/development-tools)
    *   [Change log](https://substreams.streamingfast.io/reference-material/change-log)

*    Decentralized Indexing 

    *   [What is The Graph?](https://thegraph.com/docs/en/about/)

[Powered by GitBook](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)[](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)

## Page not found

The page you are looking for doesn't exist.

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


---

## docs:sink-subgraph

# Consuming Substreams | Substreams




[Package Registry](https://substreams.dev/)[The Graph](https://thegraph.com/)

More



*   [Introduction](https://docs.substreams.dev/)
*   [Getting Started](https://docs.substreams.dev/getting-started)
*    Tutorials 

    *   [Generate Your First Substreams](https://docs.substreams.dev/tutorials/intro-to-tutorials)
    *   [Consuming a Foundational Store](https://docs.substreams.dev/tutorials/consuming-foundational-store)

*    How-To Guides 

    *   [Install Substreams CLI](https://docs.substreams.dev/how-to-guides/installing-the-cli)
    *   [Developing Substreams](https://docs.substreams.dev/how-to-guides/develop-your-own-substreams)
    *   [Composing Substreams](https://docs.substreams.dev/how-to-guides/composing-substreams)
    *   [Consuming Substreams](https://docs.substreams.dev/how-to-guides/sinks)

        *   [Substreams:SQL](https://docs.substreams.dev/how-to-guides/sinks/sql)
        *   [Substreams:Stream](https://docs.substreams.dev/how-to-guides/sinks/stream)
        *   [Substreams:PubSub](https://docs.substreams.dev/how-to-guides/sinks/pubsub)
        *   [ProtoJSON](https://docs.substreams.dev/how-to-guides/sinks/protojson)
        *   [Files](https://docs.substreams.dev/how-to-guides/sinks/files)
        *   [[Community Sinks]](https://docs.substreams.dev/how-to-guides/sinks/community-sinks)

    *   [Publishing a Substreams Package](https://docs.substreams.dev/how-to-guides/publish-package)

*    Reference Material 

    *   [CLI Reference](https://docs.substreams.dev/reference-material/command-line-interface)
    *   [Core Concepts](https://docs.substreams.dev/reference-material/core-concepts)
    *   [Manifest & Components](https://docs.substreams.dev/reference-material/manifest-and-components)
    *   [Chain Support](https://docs.substreams.dev/reference-material/chain-support)
    *   [Sinks Reference](https://docs.substreams.dev/reference-material/sql)
    *   [Operators](https://docs.substreams.dev/reference-material/operators)
    *   [Development Tools](https://docs.substreams.dev/reference-material/development-tools)
    *   [Change log](https://docs.substreams.dev/reference-material/change-log)

*    Decentralized Indexing 

    *   [What is The Graph?](https://thegraph.com/docs/en/about/)

[Powered by GitBook](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)[](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)

On this page

Was this helpful?

[Edit](https://github.com/streamingfast/substreams/blob/develop/docs/how-to-guides/sinks/sinks.md)

On this page

1.   [How-To Guides](https://docs.substreams.dev/how-to-guides)

# Consuming Substreams

Once you find a package that fits your needs, you can choose how you want to consume the data. Sinks are integrations that allow you to send the extracted data to different destinations, such as a SQL database, or a file.

**Note**: Some of the sinks are officially supported by StreamingFast (i.e. active support is provided), but other sinks are community-driven and support can't be guaranteed.

ERROR[05-30|14:15:57.801] Low disk space. Gracefully shutting down Geth to prevent database corruption. available=834.20MiB path=/root/.ethereum/geth

*     [SQL Database](https://docs.substreams.dev/how-to-guides/sinks/sql): Send the data to a database. 
*     [Direct Streaming](https://docs.substreams.dev/how-to-guides/sinks/stream): Stream data directly from your application. 
*     [PubSub](https://docs.substreams.dev/how-to-guides/sinks/pubsub): Send data to a PubSub topic. 
*     [Community Sinks](https://github.com/streamingfast/substreams/blob/develop/docs/how-to-guides/sinks/community/README.md): Explore quality community maintained sinks. 

**Deployable Service**: If you’d like your sink (e.g., SQL or PubSub) to be hosted for you, reach out to the StreamingFast team [here](mailto:sales@streamingfast.io).

### [](https://docs.substreams.dev/how-to-guides/sinks#navigating-sink-repos)

Navigating Sink Repos

#### [](https://docs.substreams.dev/how-to-guides/sinks#official)

Official

Name

Support

Maintainer

Source Code

SQL

O

StreamingFast

[substreams-sink-sql](https://github.com/streamingfast/substreams-sink-sql)

Go SDK

O

StreamingFast

[substreams-sink](https://github.com/streamingfast/substreams-sink)

Rust SDK

O

StreamingFast

[substreams-sink-rust](https://github.com/streamingfast/substreams-sink-rust)

JS SDK

O

StreamingFast

[substreams-js](https://github.com/substreams-js/substreams-js)

KV Store

O

StreamingFast

[substreams-sink-kv](https://github.com/streamingfast/substreams-sink-kv)

PubSub

O

StreamingFast

[substreams-sink-pubsub](https://github.com/streamingfast/substreams-sink-pubsub)

ProtoJSON

O

StreamingFast

[substreams-sink-protojson](https://github.com/streamingfast/substreams/tree/develop/sink/protojson)

Webhook

O

StreamingFast

[substreams-sink-webhook](https://github.com/streamingfast/substreams/tree/develop/sink/webhook)

Noop

O

StreamingFast

[substreams-sink-noop](https://github.com/streamingfast/substreams/tree/develop/sink/noop)

Prometheus

O

Pinax

[substreams-sink-prometheus](https://github.com/pinax-network/substreams-sink-prometheus)

Webhook(JS)

O

Pinax

[substreams-sink-webhook](https://github.com/pinax-network/substreams-sink-webhook)

CSV

O

Pinax

[substreams-sink-csv](https://github.com/pinax-network/substreams-sink-csv)

#### [](https://docs.substreams.dev/how-to-guides/sinks#community)

Community

Name

Support

Maintainer

Source Code

MongoDB

C

Community

[substreams-sink-mongodb](https://github.com/streamingfast/substreams-sink-mongodb)

Files

C

Community

[substreams-sink-files](https://github.com/streamingfast/substreams-sink-files)

KV Store

C

Community

[substreams-sink-kv](https://github.com/streamingfast/substreams-sink-kv)

Prometheus

C

Community

[substreams-sink-Prometheus](https://github.com/pinax-network/substreams-sink-prometheus)

*     O = Official Support (by one of the main Substreams providers) 
*     C = Community Support 

[Previous Published Packages](https://docs.substreams.dev/how-to-guides/composing-substreams/published-packages)[Next Substreams:SQL](https://docs.substreams.dev/how-to-guides/sinks/sql)

Last updated 3 months ago

Was this helpful?

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


---

## docs:composing

# Composing Substreams | Substreams




[Package Registry](https://substreams.dev/)[The Graph](https://thegraph.com/)

More



*   [Introduction](https://docs.substreams.dev/)
*   [Getting Started](https://docs.substreams.dev/getting-started)
*    Tutorials 

    *   [Generate Your First Substreams](https://docs.substreams.dev/tutorials/intro-to-tutorials)
    *   [Consuming a Foundational Store](https://docs.substreams.dev/tutorials/consuming-foundational-store)

*    How-To Guides 

    *   [Install Substreams CLI](https://docs.substreams.dev/how-to-guides/installing-the-cli)
    *   [Developing Substreams](https://docs.substreams.dev/how-to-guides/develop-your-own-substreams)
    *   [Composing Substreams](https://docs.substreams.dev/how-to-guides/composing-substreams)

        *   [Foundational Modules](https://docs.substreams.dev/how-to-guides/composing-substreams/foundational-modules)
        *   [Foundational Stores](https://docs.substreams.dev/how-to-guides/composing-substreams/foundational-stores)
        *   [Published Packages](https://docs.substreams.dev/how-to-guides/composing-substreams/published-packages)

    *   [Consuming Substreams](https://docs.substreams.dev/how-to-guides/sinks)
    *   [Publishing a Substreams Package](https://docs.substreams.dev/how-to-guides/publish-package)

*    Reference Material 

    *   [CLI Reference](https://docs.substreams.dev/reference-material/command-line-interface)
    *   [Core Concepts](https://docs.substreams.dev/reference-material/core-concepts)
    *   [Manifest & Components](https://docs.substreams.dev/reference-material/manifest-and-components)
    *   [Chain Support](https://docs.substreams.dev/reference-material/chain-support)
    *   [Sinks Reference](https://docs.substreams.dev/reference-material/sql)
    *   [Operators](https://docs.substreams.dev/reference-material/operators)
    *   [Development Tools](https://docs.substreams.dev/reference-material/development-tools)
    *   [Change log](https://docs.substreams.dev/reference-material/change-log)

*    Decentralized Indexing 

    *   [What is The Graph?](https://thegraph.com/docs/en/about/)

[Powered by GitBook](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)[](https://www.gitbook.com/?utm_source=content&utm_medium=trademark&utm_campaign=erQrzMtqELZRGAdugCR2&utm_content=site_RiHqJ)

On this page

*   [Understanding Substreams Composability](https://docs.substreams.dev/how-to-guides/composing-substreams#understanding-substreams-composability)
*   [How Composition Can Be Leveraged](https://docs.substreams.dev/how-to-guides/composing-substreams#how-composition-can-be-leveraged)
*   [Three Main Sources for Composition](https://docs.substreams.dev/how-to-guides/composing-substreams#three-main-sources-for-composition)
*   [1. Foundational Modules](https://docs.substreams.dev/how-to-guides/composing-substreams#id-1.-foundational-modules)
*   [2. Foundational Stores](https://docs.substreams.dev/how-to-guides/composing-substreams#id-2.-foundational-stores)
*   [3. Published Packages](https://docs.substreams.dev/how-to-guides/composing-substreams#id-3.-published-packages)
*   [Getting Started with Composition](https://docs.substreams.dev/how-to-guides/composing-substreams#getting-started-with-composition)

Was this helpful?

[Edit](https://github.com/streamingfast/substreams/blob/develop/docs/how-to-guides/composing-substreams/composing-substreams.md)

On this page

1.   [How-To Guides](https://docs.substreams.dev/how-to-guides)

# Composing Substreams

Substreams are designed with composability at their core, allowing developers to build upon existing modules and data sources to create powerful, interconnected data processing pipelines. This composability enables you to leverage pre-built components, reducing development time and ensuring consistency across your blockchain data infrastructure.

## [](https://docs.substreams.dev/how-to-guides/composing-substreams#understanding-substreams-composability)

Understanding Substreams Composability

Composability in Substreams means that you can:

*     **Reuse existing modules**: Build upon proven, tested modules rather than starting from scratch 
*     **Chain data transformations**: Connect outputs from one module as inputs to another 
*     **Share common functionality**: Leverage shared libraries and utilities across different projects 
*     **Create modular architectures**: Design systems where components can be easily swapped or upgraded 

## [](https://docs.substreams.dev/how-to-guides/composing-substreams#how-composition-can-be-leveraged)

How Composition Can Be Leveraged

Substreams composition allows you to:

1.     **Accelerate Development**: Start with foundational modules that handle common blockchain data patterns 
2.     **Ensure Data Consistency**: Use standardized modules that provide consistent data formats across different use cases 
3.     **Reduce Maintenance Overhead**: Benefit from community-maintained modules that are regularly updated and optimized 
4.     **Focus on Business Logic**: Spend more time on your unique value proposition rather than basic data extraction 

## [](https://docs.substreams.dev/how-to-guides/composing-substreams#three-main-sources-for-composition)

Three Main Sources for Composition

Substreams offers three primary sources for composable modules and data:

### [](https://docs.substreams.dev/how-to-guides/composing-substreams#id-1.-foundational-modules)

1. Foundational Modules

Pre-built modules that provide common blockchain data transformations and extractions. These modules handle standard patterns like event filtering, transaction parsing, and data normalization across different blockchain networks.

**Key Benefits:**

*     Pre-transformed blockchain models 
*     Standardized data formats 
*     Optimized performance 
*     Multi-chain support 

### [](https://docs.substreams.dev/how-to-guides/composing-substreams#id-2.-foundational-stores)

2. Foundational Stores

Stateful, pre-made datasets that provide historical blockchain data in an easily queryable format. These stores are particularly useful when you need to access large amounts of historical data or when store size limits become a constraint.

**Key Benefits:**

*     Pre-computed historical data 
*     Efficient data access patterns 
*     Alternative when store limits are reached 
*     Reduced computational overhead 

### [](https://docs.substreams.dev/how-to-guides/composing-substreams#id-3.-published-packages)

3. Published Packages

A growing ecosystem of community-contributed Substreams packages available through the Substreams registry. These packages cover a wide range of use cases, from DeFi protocols to NFT marketplaces.

**Key Benefits:**

*     Community-driven development 
*     Diverse use case coverage 
*     Easy discovery and integration 
*     Collaborative improvement 

## [](https://docs.substreams.dev/how-to-guides/composing-substreams#getting-started-with-composition)

Getting Started with Composition

To begin composing Substreams:

1.     **Identify Your Data Needs**: Determine what blockchain data you need to process 
2.     **Explore Available Components**: Check foundational modules, stores, and published packages 
3.     **Design Your Pipeline**: Plan how to connect different components to achieve your goals 
4.     **Implement and Test**: Build your composed Substreams and validate the results 
5.     **Contribute Back**: Consider publishing your own modules for the community 

The following sections will dive deeper into each composition source, providing practical examples and implementation guidance.

[Previous Foundational Modules](https://docs.substreams.dev/how-to-guides/develop-your-own-substreams/on-cosmos/injective/foundational)[Next Foundational Modules](https://docs.substreams.dev/how-to-guides/composing-substreams/foundational-modules)

Last updated 4 months ago

Was this helpful?

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


---

## qs:yellowstone-grpc

# Yellowstone gRPC - Solana Geyser Streaming | Quicknode Docs

This website stores cookies on your computer to collect information about how you interact with our website to improve and customize your browsing experience. To learn more, see our [Privacy Policy](https://www.quicknode.com/privacy "Privacy Policy").

If you decline, your information won’t be tracked when you visit this website. A single cookie will be used in your browser to remember your preference not to be tracked.

Cookies settings

Accept Decline

[Skip to main content](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#__docusaurus_skipToContent_fallback)

🔥 **Streams now supports multiple destinations** · One stream, no duplicate pipelines, no extra cost. [**Learn more ›**](https://blog.quicknode.com/multiple-destinations-now-available-in-quicknode-streams/?utm_source=docs&utm_medium=banner)



[GUIDES](https://www.quicknode.com/guides)[// API DOCUMENTATION](https://www.quicknode.com/docs/welcome)[COURSES](https://www.quicknode.com/courses)[SAMPLE APPS](https://www.quicknode.com/sample-app-library)[CHANGELOG](https://www.quicknode.com/docs/changelog)[VIDEO TUTORIALS](https://www.youtube.com/@Quicknode)

Search Ctrl K

[Sign in](https://www.quicknode.com/login)[Try free](https://www.quicknode.com/signup?utm_source=internal&utm_campaign=docs&utm_content=solana)

*   [All Documentation](https://www.quicknode.com/docs/welcome)
*    Solana   
*   // GETTING STARTED 
*   [Solana Overview](https://www.quicknode.com/docs/solana)
*   // MAKING API REQUESTS 
*   [QuickStart](https://www.quicknode.com/docs/solana/quickstart)
*   [Endpoints](https://www.quicknode.com/docs/solana/endpoints)
*   [Security](https://www.quicknode.com/docs/solana/endpoint-security)
*   [Transaction Optimization](https://www.quicknode.com/docs/solana/transactions)
*   [getBlock Optimization](https://www.quicknode.com/docs/solana/efficient-getBlock-query)
*   [Data Subscriptions](https://www.quicknode.com/docs/solana/subscriptions)
*   [Error Codes](https://www.quicknode.com/docs/solana/error-references)
*   // API REFERENCE 
*   [API Overview](https://www.quicknode.com/docs/solana/api-overview)

*   [Solana JSON-RPC API](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#) 
    

    *   [HTTP Methods](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#) 

    

    *   [Websocket Methods](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#) 

    

    *   [Deprecated Methods](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#) 

*   // MARKETPLACE 
*   [Supported Add-Ons](https://www.quicknode.com/docs/solana/marketplace-addons)

*   [Lil JIT - JITO Bundles and transactions](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#) 

*   [Metaplex DAS (Digital Asset Standard) API](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#) 

*   [Priority Fee API](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#) 

*   [Metis - Trading API](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#) 

*   [Yellowstone Geyser gRPC](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#) 
    *   [Overview](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview)
    

    *   [Setup & Configuration](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#) 

    *   [subscribe](https://www.quicknode.com/docs/solana/yellowstone-grpc/subscribe)
    *   [subscribeReplayInfo](https://www.quicknode.com/docs/solana/yellowstone-grpc/subscribeReplayInfo)
    *   [getBlockHeight](https://www.quicknode.com/docs/solana/yellowstone-grpc/getBlockHeight)
    *   [getLatestBlockhash](https://www.quicknode.com/docs/solana/yellowstone-grpc/getLatestBlockhash)
    *   [getSlot](https://www.quicknode.com/docs/solana/yellowstone-grpc/getSlot)
    *   [getVersion](https://www.quicknode.com/docs/solana/yellowstone-grpc/getVersion)
    *   [isBlockhashValid](https://www.quicknode.com/docs/solana/yellowstone-grpc/isBlockhashValid)
    *   [ping](https://www.quicknode.com/docs/solana/yellowstone-grpc/ping)

*   // PRODUCTS 
*   [Streams](https://www.quicknode.com/docs/streams/getting-started)
*   [Webhooks](https://www.quicknode.com/docs/webhooks/getting-started)
*   [Solana Staking](https://www.quicknode.com/docs/solana/staking)
*   // DEVELOPER RESOURCES 
*   [Faucet](https://faucet.quicknode.com/drip)
*   [Guides](https://www.quicknode.com/guides/tags/solana)
*   [Sample Apps](https://www.quicknode.com/sample-app-library)
*   [Courses](https://www.quicknode.com/courses)

# Yellowstone gRPC - Solana Geyser Streaming

Copy page

Updated on

Nov 12, 2025

On this page

## Overview[​](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#overview "Direct link to Overview")

Yellowstone gRPC is a high-performance Solana [Geyser plugin](https://docs.solanalabs.com/validator/geyser) that enables real-time blockchain data streaming through gRPC interfaces. It serves as a powerful tool for developers who need to:

*   Stream blockchain data in real-time
*   Monitor on-chain activities (token mints, program interactions, state changes)
*   Query account states efficiently
*   Track transactions with minimal latency

The plugin extends Solana's Geyser infrastructure by supporting both gRPC and JSON-RPC protocols, offering offering enterprise-grade reliability with granular control.

## Access[​](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#access "Direct link to Access")

To access Yellowstone gRPC, you need to have the [Yellowstone Geyser gRPC add-on](https://marketplace.quicknode.com/add-on/yellowstone-grpc-geyser-plugin) enabled on your Quicknode endpoint.

### Endpoint and Token Configuration[​](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#endpoint-and-token-configuration "Direct link to Endpoint and Token Configuration")

Yellowstone gRPC operates on port 10000. This is a dedicated secure port for gRPC communication and is separate from the standard Solana RPC endpoint. When connecting to the service the port must be specified in the URL:

*   **Endpoint**: The name of your gRPC-enabled endpoint (by default, this is three randomly generated words) followed by `.solana-mainnet.quiknode.pro` and the port number `10000` (e.g., `https://example-guide-demo.solana-mainnet.quiknode.pro:10000`)
*   **Token**: The alphanumeric string that follows the endpoint name in the URL (additional tokens can be generated from the [Quicknode Dashboard](https://dashboard.quicknode.com/)) Endpoint Security tab.

Given the following example HTTP Provider URL: `https://example-guide-demo.solana-mainnet.quiknode.pro/123456789/`, your authentication your credentials would be:

*   Endpoint: `https://example-guide-demo.solana-mainnet.quiknode.pro:10000`
*   Token: `123456789`

Here is a sample for using this endpoint to connect with TypeScript:

`import { Client } from '@rpcpool/yellowstone-grpc';// For HTTP Provider URL: https://example-guide-demo.solana-mainnet.quiknode.pro/123456789/const ENDPOINT = 'https://example-guide-demo.solana-mainnet.quiknode.pro:10000';const TOKEN = '123456789';const client = new Client(ENDPOINT, TOKEN, {});`

### zstd Compression[​](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#zstd-compression "Direct link to zstd Compression")

The Yellowstone gRPC plugin supports zstd compression for faster gRPC requests. For information on how to enable zstd compression, refer to the [zstd Compression](https://grpc.io/docs/guides/compression/) documentation.

## Making Yellowstone gRPC Requests[​](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#making-yellowstone-grpc-requests "Direct link to Making Yellowstone gRPC Requests")

To make request to Yellowstone gRPC using different languages you check out below resources:

*   [Rust](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview/rust)
*   [Go](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview/go)
*   [TypeScript](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview/typescript)
*   [Python](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview/python)

## Resources[​](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#resources "Direct link to Resources")

*   [Guide: Monitor Solana Programs with Geyser's Yellowstone Plugin (Rust)](https://quicknode.com/guides/solana-development/tooling/geyser/yellowstone-rust/)
*   [Guide: Monitor Solana Programs with Geyser's Yellowstone Plugin (Go)](https://quicknode.com/guides/solana-development/tooling/geyser/yellowstone-go/)
*   [Guide: Monitor Solana Programs with Geyser's Yellowstone Plugin (TypeScript)](https://quicknode.com/guides/solana-development/tooling/geyser/yellowstone/)
*   [Solana Documentation: Solana Validator Geyser Plugins](https://docs.solanalabs.com/validator/geyser)
*   [GitHub: Yellowstone Geyser gRPC Plugin](https://github.com/rpcpool/yellowstone-grpc)
*   [GitHub: Geyser Park - Unofficial List of Geyser Plugins](https://github.com/rpcpool/solana-geyser-park)

## We ❤️ Feedback![​](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#we-%EF%B8%8F-feedback "Direct link to We ❤️ Feedback!")

If you have any feedback or questions about this documentation, [let us know](https://airtable.com/shrfIppvMmbdWxHgC). We'd love to hear from you!

Last updated on **Nov 12, 2025**

###### Share this doc

*   [](https://twitter.com/intent/tweet?url=https://www.quicknode.com/docs/solana/yellowstone-grpc/overview)
*   [](https://www.facebook.com/sharer/sharer.php?u=https://www.quicknode.com/docs/solana/yellowstone-grpc/overview)
*   [](mailto:?subject=Check%20out%20this%20guide%20on%20Quicknode:%20Yellowstone%20gRPC%20-%20Solana%20Geyser%20Streaming&body=https://www.quicknode.com/docs/solana/yellowstone-grpc/overview)
*   [](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview)

[Previous Commission Swap Webhook](https://www.quicknode.com/docs/solana/commission-swap-webhook)[Next Setting up Rust](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview/rust)

*   [Overview](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#overview)
*   [Access](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#access)
    *   [Endpoint and Token Configuration](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#endpoint-and-token-configuration)
    *   [zstd Compression](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#zstd-compression)

*   [Making Yellowstone gRPC Requests](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#making-yellowstone-grpc-requests)
*   [Resources](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#resources)
*   [We ❤️ Feedback!](https://www.quicknode.com/docs/solana/yellowstone-grpc/overview#we-%EF%B8%8F-feedback)

Ask AI

![Image 3](https://bat.bing.com/action/0?ti=27020876&Ver=2&mid=3a9129bf-89fc-4fe8-b04f-5dfb786675e4&bo=1&sid=c52b49703e3c11f1b32927a9421ce78f&vid=c52b68a03e3c11f18fe5eb77e9e6ea16&vids=1&msclkid=N&pi=918639831&lg=en-US&sw=800&sh=600&sc=24&tl=Yellowstone%20gRPC%20-%20Solana%20Geyser%20Streaming%20%7C%20Quicknode%20Docs&p=https%3A%2F%2Fwww.quicknode.com%2Fdocs%2Fsolana%2Fyellowstone-grpc%2Foverview&r=&lt=840&evt=pageLoad&sv=2&cdb=ARoR&rn=938607)![Image 4](https://bat.bing.com/action/0?ti=27020876&Ver=2&mid=3a9129bf-89fc-4fe8-b04f-5dfb786675e4&bo=3&sid=c52b49703e3c11f1b32927a9421ce78f&vid=c52b68a03e3c11f18fe5eb77e9e6ea16&vids=0&msclkid=N&ea=track&el=Article%20started&el2=Article%20started&p=https%3A%2F%2Fwww.quicknode.com%2Fdocs%2Fsolana%2Fyellowstone-grpc%2Foverview&sw=800&sh=600&sc=24&evt=custom&cdb=ARoR&rn=327553)


---

## qs:solana-grpc-latency

# Quicknode Docs

This website stores cookies on your computer to collect information about how you interact with our website to improve and customize your browsing experience. To learn more, see our [Privacy Policy](https://www.quicknode.com/privacy "Privacy Policy").

If you decline, your information won’t be tracked when you visit this website. A single cookie will be used in your browser to remember your preference not to be tracked.

Cookies settings

Accept Decline

[Skip to main content](https://www.quicknode.com/docs/solana/yellowstone-grpc/latency#__docusaurus_skipToContent_fallback)

🔥 **Streams now supports multiple destinations** · One stream, no duplicate pipelines, no extra cost. [**Learn more ›**](https://blog.quicknode.com/multiple-destinations-now-available-in-quicknode-streams/?utm_source=docs&utm_medium=banner)



[GUIDES](https://www.quicknode.com/guides)[// API DOCUMENTATION](https://www.quicknode.com/docs/welcome)[COURSES](https://www.quicknode.com/courses)[SAMPLE APPS](https://www.quicknode.com/sample-app-library)[CHANGELOG](https://www.quicknode.com/docs/changelog)[VIDEO TUTORIALS](https://www.youtube.com/@Quicknode)

Search Ctrl K

[Sign in](https://www.quicknode.com/login)[Try free](https://www.quicknode.com/signup?utm_source=internal&utm_campaign=docs&utm_content=404)

# Page Not Found

We could not find what you were looking for.

Please contact the owner of the site that linked you to the original URL and let them know their link is broken.

Ask AI

![Image 3](https://bat.bing.com/action/0?ti=27020876&Ver=2&mid=b86f4eb9-6015-47ba-9c38-2236d1ddb383&bo=1&sid=2bb89e103e3d11f1b4b15f1995dbd2f4&vid=2bb92f103e3d11f1a432c9fb21cb59b6&vids=1&msclkid=N&pi=918639831&lg=en-US&sw=800&sh=600&sc=24&tl=Quicknode%20Docs&p=https%3A%2F%2Fwww.quicknode.com%2Fdocs%2Fsolana%2Fyellowstone-grpc%2Flatency&r=&lt=1041&evt=pageLoad&sv=2&cdb=ARoR&rn=679880)


---

## npm:substreams

# SubstreamsJS

[](https://www.npmjs.com/package/@substreams/core#substreamsjs)

[![Image 2: CI](https://github.com/substreams-js/substreams-js/actions/workflows/on-push-to-main.yaml/badge.svg)](https://github.com/substreams-js/substreams-js/actions/workflows/on-push-to-main.yaml)[![Image 3: License: MIT](https://img.shields.io/github/license/substreams-js/substreams-js)](https://github.com/substreams-js/substreams-js/blob/HEAD/packages/core/LICENSE)

TypeScript library for consuming [Substreams](https://substreams.streamingfast.io/) suitable for web browsers, Node.js and alternative runtimes.

undefinedts
import { createGrpcTransport } from "@connectrpc/connect-node";
import {
  createAuthInterceptor,
  createRegistry,
  createRequest,
  fetchSubstream,
  isEmptyMessage,
  streamBlocks,
  unpackMapOutput,
} from "@substreams/core";

const SUBSTREAM = "https://github.com/streamingfast/substreams-uniswap-v3/releases/download/v0.2.7/substreams.spkg";
const MODULE = "map_pools_created";

const substream = await fetchSubstream(SUBSTREAM);
const registry = createRegistry(substream);
const transport = createGrpcTransport({
  baseUrl: "https://mainnet.eth.streamingfast.io",
  httpVersion: "2",
  interceptors: [createAuthInterceptor("<YOUR TOKEN>")],
  jsonOptions: {
    typeRegistry: registry,
  },
});

const request = createRequest({
  substreamPackage: substream,
  outputModule: MODULE,
  productionMode: true,
  stopBlockNum: "+10000",
});

for await (const response of streamBlocks(transport, request)) {
  const output = unpackMapOutput(response.response, registry);
  if (output !== undefined && !isEmptyMessage(output)) {
    console.dir(output.toJson({ typeRegistry: registry }));
  }
}
undefined

## Installation

[](https://www.npmjs.com/package/@substreams/core#installation)

> **Note** This library is pure [ESM](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Guide/Modules) and no longer provides CommonJS (CJS) exports. If your project uses CommonJS, you will have to [convert to ESM](https://gist.github.com/sindresorhus/a39789f98801d908bbc7ff3ecc99d99c) or use the [dynamic `import()`](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Operators/import) function. Please don't open issues for questions regarding CommonJS / ESM.

undefinedshell
# Using pnpm
pnpm add @substreams/core

# Using yarn
yarn add @substreams/core

# Using npm
npm install @substreams/core
undefined

## Packages

[](https://www.npmjs.com/package/@substreams/core#packages)

*   [@substreams/core](https://www.npmjs.com/package/@substreams/core): Provides all core functionality for interacting with substreams packages and consuming substream modules. ([source code](https://github.com/substreams-js/substreams-js/blob/HEAD/packages/core/packages/core)).
*   [@substreams/manifest](https://www.npmjs.com/package/@substreams/manifest): Parses and validates `substreams.yaml` manifests and bundles them into substream packages. ([source code](https://github.com/substreams-js/substreams-js/blob/HEAD/packages/core/packages/manifest)).
*   [@substreams/mermaid](https://www.npmjs.com/package/@substreams/mermaid): Generates mermaid graph visualizations of substream module graphs. ([source code](https://github.com/substreams-js/substreams-js/blob/HEAD/packages/core/packages/mermaid)).
*   [@substreams/react](https://www.npmjs.com/package/@substreams/react): Lightweight utilities for building React based user interfaces on top of substreams. ([source code](https://github.com/substreams-js/substreams-js/blob/HEAD/packages/core/packages/react)).

## Authors

[](https://www.npmjs.com/package/@substreams/core#authors)

*   [@fubhy](https://github.com/fubhy) (fubhy.eth, [Twitter](https://twitter.com/thefubhy))

## License

[](https://www.npmjs.com/package/@substreams/core#license)

[MIT](https://github.com/substreams-js/substreams-js/blob/HEAD/packages/core/LICENSE) License

## Readme

### Keywords

none

# Provenance

Built and signed on
## GitHub Actions

[View build summary](https://github.com/substreams-js/substreams-js/actions/runs/12355546722/attempts/2)

Source Commit

[github.com/substreams-js/substreams-js@186d703](https://github.com/substreams-js/substreams-js/tree/186d703bbb85fedc4db02a19baf74017da2dfe82)
Build File

[.github/workflows/on-push-to-main.yaml](https://github.com/substreams-js/substreams-js/actions/runs/12355546722/workflow)
Public Ledger

[Transparency log entry](https://search.sigstore.dev/?logIndex=155660751)

[Share feedback](https://github.com/npm/feedback)

## Package Sidebar

### Install

`npm i @substreams/core`

### Repository

[github.com/substreams-js/substreams-js](https://github.com/substreams-js/substreams-js)

### Homepage

[github.com/substreams-js/substreams-js#readme](https://github.com/substreams-js/substreams-js#readme)

### Weekly Downloads

4,644

### Version

0.17.0

### License

MIT

### Last publish

a year ago

### Collaborators

*   [![Image 4: deniscarriere](https://www.npmjs.com/npm-avatar/eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJhdmF0YXJVUkwiOiJodHRwczovL3MuZ3JhdmF0YXIuY29tL2F2YXRhci9lZTM4NWQ5ZTM1NTM4YjhmMDExMzcxZmQ2ZTNkYTI3ND9zaXplPTEwMCZkZWZhdWx0PXJldHJvIn0.TNoicOwruVFeELdI6p0OKa6axRmIdV1zXWyrQfxcMEk)](https://www.npmjs.com/~deniscarriere) deniscarriere 
*   [![Image 5: abourget](https://www.npmjs.com/npm-avatar/eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJhdmF0YXJVUkwiOiJodHRwczovL3MuZ3JhdmF0YXIuY29tL2F2YXRhci9hYjcxMWQ5NTEzODM5YTJlZmY4YjdjNTU3YmZjMDM0Mz9zaXplPTEwMCZkZWZhdWx0PXJldHJvIn0._k5NW2crbA1ukg2qujuwQgQMNwI17eN5vOQwmwnkpf4)](https://www.npmjs.com/~abourget) abourget 
*   [![Image 6: thefubhy](https://www.npmjs.com/npm-avatar/eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJhdmF0YXJVUkwiOiJodHRwczovL3MuZ3JhdmF0YXIuY29tL2F2YXRhci9lODA4YWQ2YmY2ODY1MjE3NmI4OWMxZTJiZTEyZTc4YT9zaXplPTEwMCZkZWZhdWx0PXJldHJvIn0.yCCb-owXF4lxkYDT96RKwv3yUY2Xl3U2dLCoD_SKnas)](https://www.npmjs.com/~thefubhy) thefubhy 

[**Analyze security** with Socket](https://socket.dev/npm/package/%40substreams%2Fcore)[**Check bundle size**](https://bundlephobia.com/package/%40substreams%2Fcore)[**View package health**](https://snyk.io/advisor/npm-package/%40substreams%2Fcore)[**Explore dependencies**](https://npmgraph.js.org/?q=%40substreams%2Fcore)

[**Report** malware](https://www.npmjs.com/support?inquire=security&security-inquire=malware&package=%40substreams%2Fcore&version=0.17.0)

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

Viewing @substreams/core version 0.17.0


---

## npm:substreams-sink

# SubstreamsJS

[](https://www.npmjs.com/package/@substreams/sink#substreamsjs)

[![Image 2: CI](https://github.com/substreams-js/substreams-js/actions/workflows/on-push-to-main.yaml/badge.svg)](https://github.com/substreams-js/substreams-js/actions/workflows/on-push-to-main.yaml)[![Image 3: License: MIT](https://camo.githubusercontent.com/d31a2dcee7e49daffe3f113dc714a7909abd21787bb58fbda0dac6a41275784d/68747470733a2f2f696d672e736869656c64732e696f2f6769746875622f6c6963656e73652f73756273747265616d732d6a732f73756273747265616d732d6a73)](https://github.com/substreams-js/substreams-js/blob/HEAD/packages/sink/LICENSE)

TypeScript library for consuming [Substreams](https://substreams.streamingfast.io/) suitable for web browsers, Node.js and alternative runtimes.

undefinedts
import { createGrpcTransport } from "@connectrpc/connect-node";
import {
  createAuthInterceptor,
  createRegistry,
  createRequest,
  fetchSubstream,
  isEmptyMessage,
  streamBlocks,
  unpackMapOutput,
} from "@substreams/core";

const SUBSTREAM = "https://github.com/streamingfast/substreams-uniswap-v3/releases/download/v0.2.7/substreams.spkg";
const MODULE = "map_pools_created";

const substream = await fetchSubstream(SUBSTREAM);
const registry = createRegistry(substream);
const transport = createGrpcTransport({
  baseUrl: "https://mainnet.eth.streamingfast.io",
  httpVersion: "2",
  interceptors: [createAuthInterceptor("<YOUR TOKEN>")],
  jsonOptions: {
    typeRegistry: registry,
  },
});

const request = createRequest({
  substreamPackage: substream,
  outputModule: MODULE,
  productionMode: true,
  stopBlockNum: "+10000",
});

for await (const response of streamBlocks(transport, request)) {
  const output = unpackMapOutput(response.response, registry);
  if (output !== undefined && !isEmptyMessage(output)) {
    console.dir(output.toJson({ typeRegistry: registry }));
  }
}
undefined

## Installation

[](https://www.npmjs.com/package/@substreams/sink#installation)

> **Note** This library is pure [ESM](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Guide/Modules) and no longer provides CommonJS (CJS) exports. If your project uses CommonJS, you will have to [convert to ESM](https://gist.github.com/sindresorhus/a39789f98801d908bbc7ff3ecc99d99c) or use the [dynamic `import()`](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Operators/import) function. Please don't open issues for questions regarding CommonJS / ESM.

undefinedshell
# Using pnpm
pnpm add @substreams/core

# Using yarn
yarn add @substreams/core

# Using npm
npm install @substreams/core
undefined

## Packages

[](https://www.npmjs.com/package/@substreams/sink#packages)

*   [@substreams/core](https://www.npmjs.com/package/@substreams/core): Provides all core functionality for interacting with substreams packages and consuming substream modules. ([source code](https://github.com/substreams-js/substreams-js/blob/HEAD/packages/sink/packages/core)).
*   [@substreams/manifest](https://www.npmjs.com/package/@substreams/manifest): Parses and validates `substreams.yaml` manifests and bundles them into substream packages. ([source code](https://github.com/substreams-js/substreams-js/blob/HEAD/packages/sink/packages/manifest)).
*   [@substreams/mermaid](https://www.npmjs.com/package/@substreams/mermaid): Generates mermaid graph visualizations of substream module graphs. ([source code](https://github.com/substreams-js/substreams-js/blob/HEAD/packages/sink/packages/mermaid)).
*   [@substreams/react](https://www.npmjs.com/package/@substreams/react): Lightweight utilities for building React based user interfaces on top of substreams. ([source code](https://github.com/substreams-js/substreams-js/blob/HEAD/packages/sink/packages/react)).

## Authors

[](https://www.npmjs.com/package/@substreams/sink#authors)

*   [@fubhy](https://github.com/fubhy) (fubhy.eth, [Twitter](https://twitter.com/thefubhy))

## License

[](https://www.npmjs.com/package/@substreams/sink#license)

[MIT](https://github.com/substreams-js/substreams-js/blob/HEAD/packages/sink/LICENSE) License

## Readme

### Keywords

none

# Provenance

Built and signed on
## GitHub Actions

[View build summary](https://github.com/substreams-js/substreams-js/actions/runs/12355546722/attempts/2)

Source Commit

[github.com/substreams-js/substreams-js@186d703](https://github.com/substreams-js/substreams-js/tree/186d703bbb85fedc4db02a19baf74017da2dfe82)
Build File

[.github/workflows/on-push-to-main.yaml](https://github.com/substreams-js/substreams-js/actions/runs/12355546722/workflow)
Public Ledger

[Transparency log entry](https://search.sigstore.dev/?logIndex=155660747)

[Share feedback](https://github.com/npm/feedback)

## Package Sidebar

### Install

`npm i @substreams/sink`

### Repository

[github.com/substreams-js/substreams-js](https://github.com/substreams-js/substreams-js)

### Homepage

[github.com/substreams-js/substreams-js#readme](https://github.com/substreams-js/substreams-js#readme)

### Weekly Downloads

0

### Version

0.14.1

### License

MIT

### Last publish

a year ago

### Collaborators

*   [![Image 4: deniscarriere](https://www.npmjs.com/npm-avatar/eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJhdmF0YXJVUkwiOiJodHRwczovL3MuZ3JhdmF0YXIuY29tL2F2YXRhci9lZTM4NWQ5ZTM1NTM4YjhmMDExMzcxZmQ2ZTNkYTI3ND9zaXplPTEwMCZkZWZhdWx0PXJldHJvIn0.TNoicOwruVFeELdI6p0OKa6axRmIdV1zXWyrQfxcMEk)](https://www.npmjs.com/~deniscarriere) deniscarriere 
*   [![Image 5: abourget](https://www.npmjs.com/npm-avatar/eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJhdmF0YXJVUkwiOiJodHRwczovL3MuZ3JhdmF0YXIuY29tL2F2YXRhci9hYjcxMWQ5NTEzODM5YTJlZmY4YjdjNTU3YmZjMDM0Mz9zaXplPTEwMCZkZWZhdWx0PXJldHJvIn0._k5NW2crbA1ukg2qujuwQgQMNwI17eN5vOQwmwnkpf4)](https://www.npmjs.com/~abourget) abourget 
*   [![Image 6: thefubhy](https://www.npmjs.com/npm-avatar/eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJhdmF0YXJVUkwiOiJodHRwczovL3MuZ3JhdmF0YXIuY29tL2F2YXRhci9lODA4YWQ2YmY2ODY1MjE3NmI4OWMxZTJiZTEyZTc4YT9zaXplPTEwMCZkZWZhdWx0PXJldHJvIn0.yCCb-owXF4lxkYDT96RKwv3yUY2Xl3U2dLCoD_SKnas)](https://www.npmjs.com/~thefubhy) thefubhy 

[**Analyze security** with Socket](https://socket.dev/npm/package/%40substreams%2Fsink)[**Check bundle size**](https://bundlephobia.com/package/%40substreams%2Fsink)[**View package health**](https://snyk.io/advisor/npm-package/%40substreams%2Fsink)[**Explore dependencies**](https://npmgraph.js.org/?q=%40substreams%2Fsink)

[**Report** malware](https://www.npmjs.com/support?inquire=security&security-inquire=malware&package=%40substreams%2Fsink&version=0.14.1)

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

Viewing @substreams/sink version 0.14.1


---

## buf:substreams-proto

# Docs · streamingfast/substreams

[](https://buf.build/explore)

⌘ + K

[Contact us](https://buf.build/contact-us)[Sign in](https://buf.build/login?original_uri=%2Fstreamingfast%2Fsubstreams%2Fdocs%2Fmain%3Asf.substreams.v1)[Sign up](https://buf.build/pricing)

Login options

[buf.build](https://buf.build/explore)/[streamingfast](https://buf.build/streamingfast)/[substreams](https://buf.build/streamingfast/substreams)

Copy buf.build/streamingfast/substreams to clipboard

Current reference

 

main

[Docs](https://buf.build/streamingfast/substreams/docs)[Code](https://buf.build/streamingfast/substreams/tree)[SDKs](https://buf.build/streamingfast/substreams/sdks)[Commits](https://buf.build/streamingfast/substreams/commits)[Deps](https://buf.build/streamingfast/substreams/deps)

[Docs](https://buf.build/streamingfast/substreams/docs)[Code](https://buf.build/streamingfast/substreams/tree)[SDKs](https://buf.build/streamingfast/substreams/sdks)[Commits](https://buf.build/streamingfast/substreams/commits)[Deps](https://buf.build/streamingfast/substreams/deps)More options

Apache License 2.0

Apr 3, 2026

# [substreams](https://buf.build/streamingfast/substreams/docs/main) / sf.substreams.v1

[How to add package documentation](https://buf.build/docs/bsr/documentation/create-docs#package-documentation)

## Index

Messages and enums

    1.   [Binary](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Binary) 

    1.   [BlockRef](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.BlockRef) 

    1.   [Clock](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Clock) 

    1.   [Module](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module) 

[BlockFilter](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.BlockFilter) [FoundationalStore](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.FoundationalStore) 
        1.   [Input](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input) 

[Map](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input.Map) [Params](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input.Params) [Source](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input.Source) 
            1.   [Store](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input.Store) [Mode](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input.Store.Mode)   

[KindBlockIndex](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.KindBlockIndex)

[KindMap](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.KindMap)

        1.   [KindStore](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.KindStore) [UpdatePolicy](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.KindStore.UpdatePolicy)   

[Output](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Output)

[QueryFromParams](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.QueryFromParams)

    1.   [ModuleMetadata](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.ModuleMetadata) 

    1.   [Modules](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Modules) 

    1.   [NetworkParams](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.NetworkParams) 

    1.   [Package](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Package) 

    1.   [PackageMetadata](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.PackageMetadata) 

    1.   [StoreDelta](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.StoreDelta) [Operation](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.StoreDelta.Operation)   

    1.   [StoreDeltas](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.StoreDeltas) 

## Index

Show All

Messages and enums

    1.   [Binary](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Binary) 

    1.   [BlockRef](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.BlockRef) 

    1.   [Clock](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Clock) 

    1.   [Module](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module) 

[BlockFilter](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.BlockFilter) [FoundationalStore](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.FoundationalStore) 
        1.   [Input](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input) 

[Map](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input.Map) [Params](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input.Params) [Source](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input.Source) 
            1.   [Store](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input.Store) [Mode](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input.Store.Mode)   

[KindBlockIndex](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.KindBlockIndex)

[KindMap](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.KindMap)

        1.   [KindStore](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.KindStore) [UpdatePolicy](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.KindStore.UpdatePolicy)   

[Output](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Output)

[QueryFromParams](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.QueryFromParams)

    1.   [ModuleMetadata](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.ModuleMetadata) 

    1.   [Modules](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Modules) 

    1.   [NetworkParams](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.NetworkParams) 

    1.   [Package](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Package) 

    1.   [PackageMetadata](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.PackageMetadata) 

    1.   [StoreDelta](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.StoreDelta) [Operation](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.StoreDelta.Operation)   

    1.   [StoreDeltas](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.StoreDeltas) 

## Messages and enums

## Binary

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Binary)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L13)Copy to clipboard

Binary represents some code compiled to its binary form.

`message Binary {`
`string type = 1;`
`bytes content = 2;`
`}`

## BlockRef

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.BlockRef)

[sf/substreams/v1/clock.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/clock.proto#L16)Copy to clipboard

BlockRef is a pointer to a block to which we don't know the timestamp

`message BlockRef {`
`string id = 1;`
`uint64 number = 2;`
`}`

## Clock

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Clock)

[sf/substreams/v1/clock.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/clock.proto#L9)Copy to clipboard

Clock is a pointer to a block with added timestamp

`message Clock {`
`string id = 1;`
`uint64 number = 2;`
`google.protobuf.Timestamp timestamp = 3;`
`}`

## Module

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L18)Copy to clipboard

`message Module {`
`string name = 1;`
`oneof kind {`
`Module.KindMap kind_map = 2;`
`Module.KindStore kind_store = 3;`
`Module.KindBlockIndex kind_block_index = 10;`
`};`
`uint32 binary_index = 4;`
`string binary_entrypoint = 5;`
`repeated Module.Input inputs = 6;`
`Module.Output output = 7;`
`uint64 initial_block = 8;`
`Module.BlockFilter block_filter = 9;`
`}`

## Module.BlockFilter

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.BlockFilter)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L36)Copy to clipboard

`message BlockFilter {`
`string module = 1;`
`oneof query {`
`string query_string = 2;`
`Module.QueryFromParams query_from_params = 3;`
`};`
`}`

## Module.FoundationalStore

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.FoundationalStore)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L89)Copy to clipboard

FoundationalStore represents a reference to an external foundational store that provides pre-computed data for substreams modules. The foundational store is resolved at runtime based on the identifier provided.

`message FoundationalStore {`
`// Package notation: "package-name@version"`
`string identifier = 1;`
`}`

## Module.Input

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L94)Copy to clipboard

`message Input {`
`oneof input {`
`Module.Input.Source source = 1;`
`Module.Input.Map map = 2;`
`Module.Input.Store store = 3;`
`Module.Input.Params params = 4;`
`Module.FoundationalStore foundational_store = 5;`
`};`
`}`

## Module.Input.Map

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input.Map)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L106)Copy to clipboard

`message Map {`
`string module_name = 1;`
`}`

## Module.Input.Params

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input.Params)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L119)Copy to clipboard

`message Params {`
`string value = 1;`
`}`

## Module.Input.Source

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input.Source)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L103)Copy to clipboard

`message Source {`
`string type = 1;`
`}`

## Module.Input.Store

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input.Store)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L109)Copy to clipboard

`message Store {`
`string module_name = 1;`
`Module.Input.Store.Mode mode = 2;`
`}`

## Module.Input.Store.Mode

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Input.Store.Mode)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L113)Copy to clipboard

`enum Mode {`
`UNSET = 0;`
`GET = 1;`
`DELTAS = 2;`
`}`

## Module.KindBlockIndex

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.KindBlockIndex)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L82)Copy to clipboard

`message KindBlockIndex {`
`string output_type = 1;`
`}`

## Module.KindMap

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.KindMap)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L47)Copy to clipboard

`message KindMap {`
`string output_type = 1;`
`}`

## Module.KindStore

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.KindStore)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L51)Copy to clipboard

`message KindStore {`
`// The `update_policy` determines the functions available to mutate the store`
`// (like `set()`, `set_if_not_exists()` or `sum()`, etc..) in`
`// order to ensure that parallel operations are possible and deterministic`
`//`
`// Say a store cumulates keys from block 0 to 1M, and a second store`
`// cumulates keys from block 1M to 2M. When we want to use this`
`// store as a dependency for a downstream module, we will merge the`
`// two stores according to this policy.`
`Module.KindStore.UpdatePolicy update_policy = 1;`
`string value_type = 2;`
`}`

## Module.KindStore.UpdatePolicy

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.KindStore.UpdatePolicy)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L63)Copy to clipboard

`enum UpdatePolicy {`
`UPDATE_POLICY_UNSET = 0;`
`// Provides a store where you can `set()` keys, and the latest key wins`
`UPDATE_POLICY_SET = 1;`
`// Provides a store where you can `set_if_not_exists()` keys, and the first key wins`
`UPDATE_POLICY_SET_IF_NOT_EXISTS = 2;`
`// Provides a store where you can `add_*()` keys, where two stores merge by summing its values.`
`UPDATE_POLICY_ADD = 3;`
`// Provides a store where you can `min_*()` keys, where two stores merge by leaving the minimum value.`
`UPDATE_POLICY_MIN = 4;`
`// Provides a store where you can `max_*()` keys, where two stores merge by leaving the maximum value.`
`UPDATE_POLICY_MAX = 5;`
`// Provides a store where you can `append()` keys, where two stores merge by concatenating the bytes in order.`
`UPDATE_POLICY_APPEND = 6;`
`// Provides a store with both `set()` and `sum()` functions.`
`UPDATE_POLICY_SET_SUM = 7;`
`}`

## Module.Output

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.Output)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L124)Copy to clipboard

`message Output {`
`string type = 1;`
`}`

## Module.QueryFromParams

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Module.QueryFromParams)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L45)Copy to clipboard

`message QueryFromParams {`
`// This message has no fields.`
`}`

## ModuleMetadata

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.ModuleMetadata)

[sf/substreams/v1/package.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/package.proto#L48)Copy to clipboard

`message ModuleMetadata {`
`// Corresponds to the index in `Package.metadata.package_meta``
`uint64 package_index = 1;`
`string doc = 2;`
`}`

## Modules

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Modules)

[sf/substreams/v1/modules.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/modules.proto#L7)Copy to clipboard

`message Modules {`
`repeated Module modules = 1;`
`repeated Binary binaries = 2;`
`}`

## NetworkParams

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.NetworkParams)

[sf/substreams/v1/package.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/package.proto#L35)Copy to clipboard

`message NetworkParams {`
`map<string, uint64> initialBlocks = 1;`
`map<string, string> params = 2;`
`}`

## Package

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.Package)

[sf/substreams/v1/package.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/package.proto#L11)Copy to clipboard

`message Package {`
`// Needs to be one so this file can be used _directly_ as a`
`// buf `Image` andor a ProtoSet for grpcurl and other tools`
`repeated google.protobuf.FileDescriptorProto proto_files = 1;`
`uint64 version = 5;`
`Modules modules = 6;`
`repeated ModuleMetadata module_meta = 7;`
`repeated PackageMetadata package_meta = 8;`
`// Source network for Substreams to fetch its data from.`
`string network = 9;`
`google.protobuf.Any sink_config = 10;`
`string sink_module = 11;`
`// image is the bytes to a JPEG, WebP or PNG file. Max size is 2 MiB`
`bytes image = 12;`
`map<string, NetworkParams> networks = 13;`
`map<string, string> block_filters = 14;`
`}`

## PackageMetadata

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.PackageMetadata)

[sf/substreams/v1/package.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/package.proto#L40)Copy to clipboard

`message PackageMetadata {`
`string version = 1;`
`string url = 2;`
`string name = 3;`
`string doc = 4;`
`string description = 5;`
`}`

## StoreDelta

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.StoreDelta)

[sf/substreams/v1/deltas.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/deltas.proto#L11)Copy to clipboard

`message StoreDelta {`
`StoreDelta.Operation operation = 1;`
`uint64 ordinal = 2;`
`string key = 3;`
`bytes old_value = 4;`
`bytes new_value = 5;`
`}`

## StoreDelta.Operation

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.StoreDelta.Operation)

[sf/substreams/v1/deltas.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/deltas.proto#L12)Copy to clipboard

`enum Operation {`
`UNSET = 0;`
`CREATE = 1;`
`UPDATE = 2;`
`DELETE = 3;`
`}`

## StoreDeltas

[Copy URL](https://buf.build/streamingfast/substreams/docs/main%3Asf.substreams.v1#sf.substreams.v1.StoreDeltas)

[sf/substreams/v1/deltas.proto](https://buf.build/streamingfast/substreams/file/main%3Asf/substreams/v1/deltas.proto#L7)Copy to clipboard

`message StoreDeltas {`
`repeated StoreDelta store_deltas = 1;`
`}`

[Blog](https://buf.build/blog)[Docs](https://buf.build/docs/)[Pricing](https://buf.build/pricing)[GitHub](https://github.com/bufbuild)[Careers](https://buf.build/careers)[Community](https://buf.build/b/slack)[Contact](https://buf.build/docs/contact)[Terms of Use](https://buf.build/resources/terms-of-use)[Privacy Policy](https://buf.build/resources/privacy-policy)

© 2026 Buf Technologies, Inc.

auto
