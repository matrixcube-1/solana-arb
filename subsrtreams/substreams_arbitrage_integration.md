# Substreams — Intégration Arbitrage Solana

> Guide pratique: DEX tracking, pool monitoring, intégration HFT Frankfurt

> Date: 22 Avril 2026

---


## Contexte: Pourquoi Substreams pour l'Arbitrage Solana


Substreams permet de recevoir les blocs Solana **avant** que le polling RPC classique ne les détecte.

Combiné avec Yellowstone gRPC pour les updates sub-slot, cela donne la stack optimale:


1. **Yellowstone gRPC** (Jito/AllenHark) → updates accounts/transactions en temps réel

2. **Substreams + Firehose** → analyse historique, backtesting, enrichissement données DEX

3. **Modules Rust Wasm** → filtrage ultra-rapide côté serveur


---



---

## blog:solana-substreams

# Firehose

[Firehose Benefits The full history of blockchains at unseen speeds.](https://www.streamingfast.io/#firehose)[Firehose Documentation Firehose Docs](https://firehose.streamingfast.io/)

#### Resources

[![Image 2: Man explaining Substreams by StreamingFast](https://cdn.prod.website-files.com/649aef4c9068091b737a9baf/649b2cb592111ca08bde825d_Introducing%20Substreams.png) Introducing Substreams Blockchain data transformation layer. Watch video](https://youtu.be/K-nhC2FCB5k?t=1)

[Visit StreamingFast YouTube Channel](https://www.youtube.com/@StreamingFast/videos)

[Pricing](https://thegraph.market/#pricing)[About Us](https://www.streamingfast.io/about-us)[Careers](https://www.streamingfast.io/careers)[Blog](https://www.streamingfast.io/blog)

[![Image 3](https://cdn.prod.website-files.com/649aef4c9068091b737a9baf/6707f303c42bf18fcf2bcb75_x-logo.svg)](https://x.com/streamingfastio)[![Image 4](https://cdn.prod.website-files.com/649aef4c9068091b737a9baf/6707f30eb3618b65bca7ab70_discord-logo.svg)](https://discord.gg/jZwqxJAvRs)[![Image 5](https://cdn.prod.website-files.com/649aef4c9068091b737a9baf/6707f31b2b89b8ffb2326e59_github-logo.svg)](https://github.com/streamingfast)

EN

[French](https://www.streamingfast.io/fr/accueil)

[All posts](https://www.streamingfast.io/blog)

# The Graph Now Supports Solana with Substreams

![Image 6: The Graph Foundation is excited to announce support for Solana with substreams. The Solana developer community can now begin using The…](https://cdn.prod.website-files.com/671a5c4f3b43d0eb07ad1d7f/671bc85c581c54c809e8e337_1*WunnJ0c1q-AZoHo2HckYUA.jpeg)

Published on

October 25, 2024

[](https://twitter.com/intent/post/?url=https%3A%2F%2Fwww.streamingfast.io%2Fblog%2Fthe-graph-now-supports-solana-with-substreams&text=StreamingFast%20%7C%20The%20Graph%20Now%20Supports%20Solana%20with%20Substreams)[](https://www.facebook.com/sharer/sharer.php?u=https%3A%2F%2Fwww.streamingfast.io%2Fblog%2Fthe-graph-now-supports-solana-with-substreams)[](https://www.linkedin.com/sharing/share-offsite/?url=https%3A%2F%2Fwww.streamingfast.io%2Fblog%2Fthe-graph-now-supports-solana-with-substreams)[](https://t.me/share/url?url=https%3A%2F%2Fwww.streamingfast.io%2Fblog%2Fthe-graph-now-supports-solana-with-substreams&text=StreamingFast%20%7C%20The%20Graph%20Now%20Supports%20Solana%20with%20Substreams)

### The Graph Now Supports Solana with Substreams

The Graph Foundation is excited to announce support for Solana with [substreams](https://thegraph.com/blog/substreams-parallel-processing/). The Solana developer community can now begin using The Graph to build lightning-fast dapps. By using the new substreams technology, developers can efficiently extract and interpret on-chain data from Solana’s mainnet-beta to feed their applications. Providing support with substreams is the first step in bringing subgraphs to Solana.

Substreams, which are fully open-source, empower Solana developers to build with on-chain data in brand new ways, thanks to their speed and efficiency. Developers can use substreams modules, coded in Rust, to build protocol-specific data streams or market-wide analytical datasets. They can also be used to power real-time notifications, and display long, time-series information. Breaking out of walled gardens, substreams devs can leverage streams created by others to save time, and can empower the whole web3 ecosystem by making their work openly available and composable. As a result, substreams give rise to new and innovative use cases throughout the Solana developer community.

Developed by [StreamingFast](https://thegraph.com/blog/core-dev-grant/), a core developer in The Graph ecosystem, substreams allow for extremely fast historical processing (in batch and in streaming). Substreams open the door to many benefits, including: feeding any data systems through technology-specific sinks, reusing your Solana program’s Rust code to read on-chain data, a laser-focused debugging experience, communal and composable refinement of data streams, and reliable reorg-aware streams.

A true industry-shifting technology, substreams are poised to unlock subgraph performance with parallel data processing to greatly increase syncing speeds. Through a horizontally scalable parallel engine, substreams are capable of multiplying historical indexing performance by more than 100x.

Developers can utilize substreams to generate new and exciting use cases, such as cross-chain bridges, large-scale analytics, refined intelligence for block explorers, trading engines, and any application in need of a rich, consistent data stream.

A free-to-use hosted service for this technology will be available until it is deployed on The Graph Network.

> _“Solana support on The Graph has been long-awaited and we’re thrilled to be providing an efficient way to get historical Solana data using substreams, a new cutting-edge architecture for data streaming.”_

- Eva Beylin, Director of The Graph Foundation

### How Do Substreams Work?

![Image 7](https://cdn.prod.website-files.com/671a5c4f3b43d0eb07ad1d7f/671bc85c581c54c809e8e32b_0*X4jT48Ra15ajFKcy.jpeg)

Substreams are new data sources on The Graph that more efficiently extract enriched data through modules built in Rust. While substreams can be used independently, there are ongoing efforts to integrate substreams to power subgraphs and be supported on The Graph Network.

The culmination of years of research and development, substreams were created by StreamingFast, a core dev that has worked across many chains to learn the needs for data-indexing architecture. Following the launch of [Firehose](https://firehose.streamingfast.io/), which revealed the potential efficiencies of extracting data to optimize indexing, substreams were created to unlock greater opportunities for dapp developers.

In an ETL (extract, transform, load) analogy, substreams are the transformation layer, whereas Firehose is the extraction layer. By contrast, subgraphs provide the full ETLQ experience, including the load and query layers.

RPC-based indexing technologies usually poll API from the native chain clients. [Firehose](https://docs.google.com/document/u/4/d/e/2PACX-1vTKLAH8iqWCjJSuvbGaL8L0xitlrFkfe17aMTZ3sA7DEBCtk89KBjNBUU3lse2ZZEjApqchnVop5ETi/pub) technology replaces those polling API calls with a stream of data utilizing a push model and sending data to the indexing node faster. This increases the speed of syncing and indexing, and does away with most needs for archive nodes.

Substreams, which are blockchain agnostic, take things even further by enabling massively parallelized streaming data. Substreams can be combined in powerful new ways to feed data into subgraphs or end-user applications in a fraction of the time. Early testing on some subgraphs saw sync speed increases of over 100x with substreams parallelization.

Because substreams support stateful modules, analytic use cases can aggregate computations across the history of the chain, even in parallel, enabling new powerful ad-hoc analysis to be performed.

Substreams can feed into many sinks, with Postgres and MongoDB already available, and graph-node integration on its way. Substreams can also easily be consumed by simple programs written in any language that supports gRPC (Python, Go, Rust, C/#/++, Java/Kotlin [and more](https://grpc.io/docs/languages/)), feeding into any system you may already have.

With any Solana programs being written in Rust, instructions can be decoded in substreams using the same code you use to validate transactions on-chain, targeting WebAssembly instead of BPF.

Being fully deterministic, substreams have excellent caching capabilities. They allow you to leverage the cached state of previously executed modules to jump in the middle of history to zero in on a bug without starting over from the beginning. Once dependencies of your module have been processed once, anyone can start building off of it, at any point in time in on-chain history. This massively impacts agility and speed of iteration.

Substreams also create new forms of in-flight composition. This means that modules taken from different authors can be combined together at the time of transformation, not at a later query time.

As an example, substreams make it possible to use a Serum price module developed by team A, combine it with a Metaplex sales module developed by team B, and then create a third, enriched and refined USD volume of trades, developed by yourself. Each stream would stay independently composable. So, if you need to access data on prices, you could just hook into the prices module; or if you need sales volumes, you could just hook into the sales volume module.

Lastly, reliability is baked into the substream technology in the form of a cursor, accompanying every streamed payload. This cursor can be sent back in the next request in case of disconnection — just like a web cookie — and guarantees that you will never miss any re-org signal, even if the event happened while you were disconnected.

**A full-fledged integration of substreams across chains as well as a subgraph-substreams integration to bring performance improvements to subgraphs is coming soon! When combining the speed and data composability of subgraphs and substreams with unpacked blockchain data from the Firehose, The Graph is unarguably the fastest and most efficient way to get data from blockchains.**

### How to Get Started Indexing Solana Data with The Graph

You can access Solana today from the hosted service, while we work to bring substreams as a native product of The Graph’s decentralized network economics. Here are some resources to help you get started:

*   Substreams [developer guide](https://substreams.streamingfast.io/developer-guide)
*   Substreams [documentation](https://substreams.streamingfast.io/)
*   Substreams Playground on [GitHub](https://github.com/streamingfast/substreams-playground)
*   Chains & Endpoints [documentation](https://substreams.streamingfast.io/reference-and-specs/chains-and-endpoints)
*   Devcon 2022: Introducing The Graph Substreams for High-Performance Indexing [video](https://www.youtube.com/watch?v=K-nhC2FCB5k)

— — —

### About The Graph

[The Graph](https://thegraph.com/) is the indexing and query layer of web3. Developers build and publish open APIs, called subgraphs, that applications can query using GraphQL. The Graph currently supports indexing data from over 39 different networks including Ethereum, NEAR, Arbitrum, Optimism, Polygon, Avalanche, Celo, Fantom, Moonbeam, IPFS, Cosmos Hub and PoA with more networks coming soon. To date, [63,000+ subgraphs](https://thegraph.com/explorer/) have been deployed on the hosted service. Tens of thousands of developers use The Graph for applications such as Uniswap, Synthetix, KnownOrigin, Art Blocks, Gnosis, Balancer, Livepeer, DAOstack, Audius, Decentraland, and many others.

The Graph Network’s self service experience for developers launched in July 2021; since then over 500 subgraphs have migrated to the Network, with 180+ Indexers serving subgraph queries, 9,300+ Delegators, and 2,400+ Curators to date. More than 4 million GRT has been signaled to date with an average of 15K GRT per subgraph.

If you are a developer building an application or web3 application, you can use subgraphs for indexing and querying data from blockchains. [The Graph](https://thegraph.com/) allows applications to efficiently and performantly present data in a UI and allows other developers to use your subgraph too! You can [deploy a subgraph](https://thegraph.com/docs/en/developer/quick-start/) to the network using the newly launched [Subgraph Studio](https://thegraph.com/studio/) or query existing subgraphs that are in the [Graph Explorer](https://thegraph.com/explorer/). The Graph would love to welcome you to be [Indexers](https://thegraph.com/blog/over-two-hundred-testnet-nodes/), [Curators](https://thegraph.com/blog/curator-program-launch/) and/or [Delegators](https://thegraph.com/docs/en/delegating/) on The Graph’s mainnet. Join The Graph community by introducing yourself in The Graph [Discord](https://discord.com/invite/vtvv7FP) for technical discussions, join The Graph’s [Telegram](https://t.me/GraphProtocol) chat, and follow The Graph on [Twitter](https://twitter.com/graphprotocol?s=20), [LinkedIn](https://www.linkedin.com/company/thegraph/), [Instagram](https://www.instagram.com/graphprotocol/?hl=en), [Facebook](https://www.facebook.com/TheGraphProtocol), [Reddit](https://www.reddit.com/r/thegraph/), and [Medium](https://medium.com/graphprotocol)! The Graph’s developers and members of the community are always eager to chat with you, and The Graph ecosystem has a growing community of developers who support each other.

[The Graph Foundation](https://thegraph.com/blog/announcing-the-graph-foundation/) oversees The Graph Network. The Graph Foundation is overseen by the [Technical Council](https://thegraph.com/blog/inaugurating-council-and-grants/). [Edge & Node](https://edgeandnode.com/), [StreamingFast](https://streamingfast.io/), [Figment](http://figment.io/), [Semiotic](https://www.semiotic.ai/), [The Guild](https://the-guild.dev/), [Messari](https://messari.io/) and [GraphOps](https://graphops.xyz/) are seven of the many organizations within The Graph ecosystem.

### About StreamingFast

[StreamingFast](https://www.streamingfast.io/) is a web3 builder and investor. As a core developer on The Graph, it excels at building massively scalable open-source software for processing and indexing blockchain data. Founded by a team of serial tech entrepreneurs, the company has deep expertise in large-scale data science. Its core innovations, the [Firehose](https://firehose.streamingfast.io/) and [Substreams](https://substreams.streamingfast.io/), is a files-based and streaming-first approach that enables high-performance indexing on high throughput chains.

You can follow StreamingFast on [Twitter](https://twitter.com/streamingfastio) and on [Discord](https://discord.gg/jZwqxJAvRs).

_Originally published at_[_https://thegraph.com_](https://thegraph.com/blog/indexing-solana-substreams/)_on November 3, 2022._

[![Image 8](https://cdn.prod.website-files.com/649aef4c9068091b737a9baf/64c3e6ca809ba2f4f2d76359_streamingfast.png)](https://www.streamingfast.io/)

[Products](https://www.streamingfast.io/)[About Us](https://www.streamingfast.io/about-us)[Careers](https://www.streamingfast.io/careers)[Blog](https://streamingfastio.medium.com/)

[![Image 9](https://cdn.prod.website-files.com/649aef4c9068091b737a9baf/675312f6adecf76296517b22_Badge%20Core%20Dev%20-%20Black.svg)](https://thegraph.com/)

[![Image 10](https://cdn.prod.website-files.com/649aef4c9068091b737a9baf/6707f303c42bf18fcf2bcb75_x-logo.svg)](https://x.com/streamingfastio)[![Image 11](https://cdn.prod.website-files.com/649aef4c9068091b737a9baf/6707f30eb3618b65bca7ab70_discord-logo.svg)](https://discord.gg/jZwqxJAvRs)[![Image 12](https://cdn.prod.website-files.com/649aef4c9068091b737a9baf/6707f31b2b89b8ffb2326e59_github-logo.svg)](https://github.com/streamingfast)

EN

[French](https://www.streamingfast.io/fr/accueil)

© StreamingFast

[Privacy Policy](https://www.streamingfast.io/privacy-policy)[Terms of Service](https://www.streamingfast.io/terms-of-service)


---

## sf:solana-token-tracker

# SPL Token Tracker | Substreams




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

        *   [General](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/general)
        *   [on EVM](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/on-evm)
        *   [on Solana](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/solana)

            *   [Explore Solana](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/solana/explore-solana)

                *   [Filter Instructions](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/solana/explore-solana/filter-instructions)
                *   [Filter Transactions](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/solana/explore-solana/filter-transactions)
                *   [SPL Token Tracker](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/solana/explore-solana/token-tracker)
                *   [NFT Trades](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/solana/explore-solana/nft-trades)
                *   [DEX Trades](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/solana/explore-solana/dex-trades)

            *   [Local Development](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/solana/local-development)
            *   [From Yellowstone to Substreams](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/solana/migrate-from-yellowstone)

        *   [on Cosmos](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/on-cosmos)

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

On this page

*   [Before You Begin](https://substreams.streamingfast.io/tutorials/solana/token-tracker#before-you-begin)
*   [Inspect the Project](https://substreams.streamingfast.io/tutorials/solana/token-tracker#inspect-the-project)
*   [Run the Substreams](https://substreams.streamingfast.io/tutorials/solana/token-tracker#run-the-substreams)
*   [Inspect the Code](https://substreams.streamingfast.io/tutorials/solana/token-tracker#inspect-the-code)

Was this helpful?

[Edit](https://github.com/streamingfast/substreams/blob/develop/docs/how-to-guides/develop-your-own-substreams/solana/explore-solana/token-tracker.md)

On this page

1.   [How-To Guides](https://substreams.streamingfast.io/how-to-guides)
2.   [Developing Substreams](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams)
3.   [on Solana](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/solana)
4.   [Explore Solana](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/solana/explore-solana)

# SPL Token Tracker

The Solana Token Tracker Substreams allows you to extract transfers from Solana Token Programs. You can simply provide the address of the token you want to track as an input to the Substreams.

### [](https://substreams.streamingfast.io/tutorials/solana/token-tracker#before-you-begin)

Before You Begin

The Solana Token Tracker Substreams requires medium to advanced Substreams knowledge. If this is the first time you are using Substreams, make sure you:

*     Read the [Develop Substreams](https://substreams.streamingfast.io/tutorials/intro-to-tutorials) section, which will teach you the basics of the developing Substreams modules. 
*     Complete the [Explore Solana](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/solana/explore-solana) tutorial, which will assist you in understanding the main pieces of the Solana Substreams. 

If you already have the required knowledge, clone the [Solana Token Tracker GitHub repository](https://github.com/streamingfast/solana-token-tracker). You will go through the code in the following steps.

### [](https://substreams.streamingfast.io/tutorials/solana/token-tracker#inspect-the-project)

Inspect the Project

The Substreams has only one module: `map_solana_token_events`, as you can check in the Substreams manifest (`substreams.yaml`):

Copy
```
modules:
  - name: map_solana_token_events 
    kind: map
    initialBlock: 158558168
    inputs:
      - params: string
      - source: sf.solana.type.v1.Block
    output:
      type: proto:solana_token_tracker.types.v1.Output
params:
  map_solana_token_events: "token_contract=EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v&token_decimals=6"
```

The module receives two inputs (defined in the `inputs` section of the YAML):

*     A string containing a couple of parameters: this parameter is defined in the `params` section of the YAML, and defines the token that you want to extract data from: `token_contract=EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v&token_decimals=6``token_contract=EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v` is the address of the USDC contract in Solana mainnet and `token_decimals=6` is the number of decimals used the USDC token. 
*     A raw Solana block. 

You can update the `token_contract` parameter to track any token of your choice. You can also use the `-p` option in the Substreams GUI to dynamically override the parameters of the Substreams.

### [](https://substreams.streamingfast.io/tutorials/solana/token-tracker#run-the-substreams)

Run the Substreams

You can run the Substreams by using the Substreams CLI. As specified in the manifest by default, the USDC data will be retrieved.

Copy`substreams gui ./substreams.yaml map_solana_token_events -e mainnet.sol.streamingfast.io:443  --start-block 158558168 --stop-block +1`

You can also override the parameters of the manifest by using the `-p` option of the CLI. For example, if you want to track the transfer of the USDT token (`Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB`):

Copy`substreams gui ./substreams.yaml map_solana_token_events -e mainnet.sol.streamingfast.io:443  --start-block 158558168 --stop-block +1 -p map_solana_token_events="token_contract=Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB&token_decimals=6"`

### [](https://substreams.streamingfast.io/tutorials/solana/token-tracker#inspect-the-code)

Inspect the Code

*     Open the `lib.rs` file, which contains the code for the `map_solana_token_events` module. The function receives two parameters: the raw Solana block object and the parameters provided in the Substreams manifest. 
*     The `parse_parameters` function converts the parameters string passed to the module and converts it into a `TokenParams` object. This object contains two fields: `token_contract` (representing the address of the token to track) and `token_decimals` (representing the number of decimals used in the token). 

Copy
```
pub fn map_solana_token_events(params: String, block: Block) -> Result<Output, Error> {
    let parameters = parse_parameters(params)?;

    // ...
}
```

*     Then, you iterate over all the transactions 

Copy
```
pub fn map_solana_token_events(params: String, block: Block) -> Result<Output, Error> {
    let parameters = parse_parameters(params)?;

    let mut output = Output::default(); // 1.
    let timestamp = block.block_time.as_ref().unwrap().timestamp;

    for confirmed_trx in block.transactions_owned() { // 2.
        let accounts = confirmed_trx.resolved_accounts_as_strings(); // 3.

        if let Some(trx) = confirmed_trx.transaction { // 4.
            let trx_hash = bs58::encode(&trx.signatures[0]).into_string();
            let msg = trx.message.unwrap(); // 5.
            let meta = confirmed_trx.meta.as_ref().unwrap(); // 6.

            for (i, compiled_instruction) in msg.instructions.iter().enumerate() { // 7.
                utils::process_compiled_instruction( // 8.
                    &mut output,
                    timestamp,
                    &trx_hash,
                    meta,
                    i as u32,
                    compiled_instruction,
                    &accounts,
                    &parameters
                );
            }
        }
    }

    Ok(output) // 9.
}
```

1.     Create an `Output` object, which is the container of all the events extracted. 
2.     Iterate over the confirmed transactions of the block. 
3.     Get the accounts of the transaction. The `resolved_accounts()` method contains also accounts stored in the [Address Lookup Tables](https://docs.solana.com/developing/lookup-tables). 
4.     _Unwrap_ the transaction if it is available. 
5.     _Unwrap_ the transaction message. 
6.     _Unwrap_ the transaction metadata. 
7.     Iterate over the instructions contained within the transaction. 
8.     For every instruction, call the `process_compiled_instruction(...)` function to process the instruction further. 

*     The `process_compiled_instruction(...)` function is defined in the `util.rs` file. 

Copy
```
pub fn process_compiled_instruction(
    output: &mut Output,
    timestamp: i64,
    trx_hash: &String,
    meta: &TransactionStatusMeta,
    inst_index: u32,
    inst: &CompiledInstruction,
    accounts: &Vec<String>,
    parameters: &TokenParams
) {
    let instruction_program_account = &accounts[inst.program_id_index as usize]; // 1.

    if instruction_program_account == constants::TOKEN_PROGRAM { // 2.
        match process_token_instruction(trx_hash, timestamp, &inst.data, &inst.accounts, meta, accounts, output, parameters) {
            Err(err) => {
                panic!(
                    "trx_hash {} top level transaction without inner instructions: {}",
                    trx_hash, err
                );
            }
            Ok(()) => {}
        }

    }

    process_inner_instructions(output, inst_index, meta, accounts, trx_hash, timestamp, parameters); // 3.
}
```

1.     The `instruction.program_id_index` indicates the position of the program account in the accounts array. For example, if `program_index_id = 5`, it means that the program account will be at position number 5 in the `accounts` array. 
2.     If the instruction account is the Token Program Account (i.e. `TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA`), this means that the instruction executed in the transaction has been produced by the Token Program. Therefore, you process the instruction further by calling the `process_token_instruction(...)` function to extract token-related information, such as transfers or mints. 
3.     Every top-level instruction holds inner instructions. If the top-level instruction is not from the Token Program, you check if any Inner Instruction is from the Token Program by calling the `process_inner_instructions(...)` function. 

*     A top-level instruction could hold a Token Program instruction within its inner instructions. The `process_inner_instructions(...)` checks if there are Token Program among the inner instructions of every top-level instruction. 

Copy
```
pub fn process_inner_instructions(
    output: &mut Output,
    instruction_index: u32,
    meta: &TransactionStatusMeta,
    accounts: &Vec<String>,
    trx_hash: &String,
    timestamp: i64,
    parameters: &TokenParams,
) {
    meta.inner_instructions // 1.
        .iter()
        .filter(|inst| inst.index == instruction_index) // 2.
        .for_each(|inst| { // 3.
            inst.instructions
                .iter() // 4.
                .filter(|&inner_instruction| { // 5.
                    let instruction_program_account = &accounts[inner_instruction.program_id_index as usize];
                    instruction_program_account == constants::TOKEN_PROGRAM
                })
                .for_each(|inner_instruction| {
                    match process_token_instruction( // 6.
                        trx_hash,
                        timestamp,
                        &inner_instruction.data,
                        &inner_instruction.accounts,
                        meta,
                        accounts,
                        output,
                        parameters
                    ) {
                        Err(err) => {
                            panic!("trx_hash {} filtering inner instructions: {}", trx_hash, err)
                        }
                        Ok(()) => {}
                    }
                })
        });
}
```

1.     The `TransactionStatusMeta` object holds an array with the inner instructions of the transaction (an array of `InnerTransactions` objects). 
2.     Because the inner instructions are at the transaction level (contained within the `TransactionStatusMeta`), you keep only the inner transactions belonging to the current top-level instruction. For this purpose, an index variable (`instruction_index`) is passed as a parameter. Essentially, you are matching every top-level instruction with its corresponding `InnerTransactions` object. The filtering should only keep **one**`InnerTransactions` object, as every top-level instruction should only have one `InnerTransactions` object. 
3.     The `InnerTransactions` object is a just wrapper for the array of inner transactions. For every `InnerTransactions` object filtered (which should be **only one**), you actually extract the inner instructions. 
4.     You iterate over the array of inner instructions. 
5.     You only keep Token Program inner instructions. 
6.     You process every Token Program inner instruction found further by calling the `process_token_instruction(...)`. 

Once you have identified all the Token Program instructions, the `process_token_instruction(...)` function extracts transfer or mint data from these instructions. To easily extract data from a Token Program instruction, the Substreams relies on the `substreams-solana-program-instructions` Rust crate, which provides useful helper functions.

Copy
```
fn process_token_instruction(
    trx_hash: &String,
    timestamp: i64,
    data: &Vec<u8>,
    inst_accounts: &Vec<u8>,
    meta: &TransactionStatusMeta,
    accounts: &Vec<String>,
    output: &mut Output,
    parameters: &TokenParams,
) -> Result<(),Error> {
    match TokenInstruction::unpack(&data) { // 1.
        Err(err) => { // 2.
            substreams::log::info!("unpacking token instruction {:?}", err);
            return Err(anyhow::anyhow!("unpacking token instruction: {}", err));
        }
        Ok(instruction) => match instruction { // 3.
            TokenInstruction::Transfer { amount: amt }  => { // 4.
                let authority = &accounts[inst_accounts[2] as usize];
                if is_token_transfer(&meta.pre_token_balances, &authority, &parameters.token_contract) { // 5.
                    let source = &accounts[inst_accounts[0] as usize];
                    let destination = &accounts[inst_accounts[1] as usize];
                    output.transfers.push(Transfer { // 6.
                        trx_hash: trx_hash.to_owned(),
                        timestamp,
                        from: source.to_owned(),
                        to: destination.to_owned(),
                        amount: amount_to_decimals(amt as f64, parameters.token_decimals as f64),
                    });
                    return Ok(());
                }
            }

            // ...code omitted...
        }
    }
}
```

1.     The `TokenInstruction::unpack(...)` function decodes the instruction and allows you to identify the action executed: `Transfer`, `TransferChecked`, `Mint`, or `Burn`. 
2.     Controlled way to handle errors from the `unpack(...)` function. 
3.     If there are no errors, then you can handle every action (`Transfer`, `Mint`...) differently. 
4.     Handle the `Transfer` instruction. 
5.     Call the `is_token_transfer(...)` to verify if the transfer is from the specified in the parameters of the Substreams module. Note that you pass `parameters.token_contract` as a parameter to the function. 
6.     Create a new `Transfer` object from the Protobuf with the corresponding data. This object is added to the `Output` object and will be emitted as the output of the Substreams. 

The code for other actions (`Mint`, `Burn`...) is analogous to the code of the `Transfer` instructions.

[Previous Filter Transactions](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/solana/explore-solana/filter-transactions)[Next NFT Trades](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/solana/explore-solana/nft-trades)

Last updated 1 year ago

Was this helpful?

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


---

## sf:solana-account

# Account Changes | Substreams




[Package Registry](https://substreams.dev/)[The Graph](https://thegraph.com/)

More



*   [Introduction](https://substreams.streamingfast.io/)
*   [Getting Started](https://substreams.streamingfast.io/getting-started)
*    Tutorials 

    *   [Generate Your First Substreams](https://substreams.streamingfast.io/tutorials/intro-to-tutorials)

        *   [on EVM](https://substreams.streamingfast.io/tutorials/intro-to-tutorials/evm)
        *   [on Solana](https://substreams.streamingfast.io/tutorials/intro-to-tutorials/on-solana)

            *   [Transactions & Instructions](https://substreams.streamingfast.io/tutorials/intro-to-tutorials/on-solana/solana)
            *   [Account Changes](https://substreams.streamingfast.io/tutorials/intro-to-tutorials/on-solana/account-changes)

        *   [on NEAR](https://substreams.streamingfast.io/tutorials/intro-to-tutorials/near)
        *   [on Monad](https://substreams.streamingfast.io/tutorials/intro-to-tutorials/monad)
        *   [on TRON](https://substreams.streamingfast.io/tutorials/intro-to-tutorials/tron)
        *   [on Injective](https://substreams.streamingfast.io/tutorials/intro-to-tutorials/injective)
        *   [on MANTRA](https://substreams.streamingfast.io/tutorials/intro-to-tutorials/mantra)
        *   [on Starknet](https://substreams.streamingfast.io/tutorials/intro-to-tutorials/starknet)
        *   [on Stellar](https://substreams.streamingfast.io/tutorials/intro-to-tutorials/stellar)
        *   [on World Chain](https://substreams.streamingfast.io/tutorials/intro-to-tutorials/world-chain)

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

On this page

*   [Introduction](https://substreams.streamingfast.io/tutorials/solana/account-changes#introduction)
*   [Prerequisites](https://substreams.streamingfast.io/tutorials/solana/account-changes#prerequisites)
*   [Step 1: Set Up a Connection to Solana Account Change Substreams](https://substreams.streamingfast.io/tutorials/solana/account-changes#step-1-set-up-a-connection-to-solana-account-change-substreams)
*   [Step 2: Sink the Substreams](https://substreams.streamingfast.io/tutorials/solana/account-changes#step-2-sink-the-substreams)
*   [Step 3: Setting up a Reconnection Policy](https://substreams.streamingfast.io/tutorials/solana/account-changes#step-3-setting-up-a-reconnection-policy)

Was this helpful?

[Edit](https://github.com/streamingfast/substreams/blob/develop/docs/tutorials/solana/account-changes.md)

On this page

1.   [Tutorials](https://substreams.streamingfast.io/tutorials)
2.   [Generate Your First Substreams](https://substreams.streamingfast.io/tutorials/intro-to-tutorials)
3.   [on Solana](https://substreams.streamingfast.io/tutorials/intro-to-tutorials/on-solana)

# Account Changes

## [](https://substreams.streamingfast.io/tutorials/solana/account-changes#introduction)

Introduction

In this tutorial, you will learn how to consume Solana account change data using Substreams. We will walk you through the process of setting up your environment, configuring your first Substreams stream, and consuming account changes efficiently.

By the end of this tutorial, you will have a working Substreams feed that allows you to track real-time account changes on the Solana blockchain, as well as historical account change data.

Data for Solana account changes is available on a rolling three-month window.

For each Solana Account block, only the latest update per account is recorded, see the [Protobuf Referece](https://buf.build/streamingfast/firehose-solana/file/main:sf/solana/type/v1/account.proto). If an account is deleted, a payload with `deleted == True` is provided. Additionally, events of low importance we're omitted, such as those with the special owner “Vote11111111…” account or changes that do not affect the account data (ex: lamport changes).

The Account Changes Substreams natively handles a change of ownership upon delete.

## [](https://substreams.streamingfast.io/tutorials/solana/account-changes#prerequisites)

Prerequisites

Before you begin, ensure that you have the following:

1.     [Substreams CLI](https://substreams.streamingfast.io/how-to-guides/installing-the-cli) installed. 
2.     A [Substreams key](https://substreams.streamingfast.io/how-to-guides/installing-the-cli/authentication) for access to the Solana Account Change data. 
3.     Basic knowledge of [how to use](https://substreams.streamingfast.io/reference-material/command-line-interface) the command line interface (CLI). 

## [](https://substreams.streamingfast.io/tutorials/solana/account-changes#step-1-set-up-a-connection-to-solana-account-change-substreams)

Step 1: Set Up a Connection to Solana Account Change Substreams

Now that you have Substreams CLI installed, we can set up a connection to the Solana Account Change Substreams feed.

Using the [Solana Accounts Foundational Module](https://substreams.dev/packages/solana-accounts-foundational/latest), you can choose to stream data directly or use the GUI for a more visual experience. The following `gui` example filters for Honey Token account data.

Copy`substreams gui  solana-accounts-foundational filtered_accounts -t +10 -p filtered_accounts="owner:TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA || account:4vMsoUT2BWatFweudnQM1xedRLfJgJ7hswhcpz4xgBTy"`

This command will benchmark the account change stream within your terminal.

Copy`substreams run solana-accounts-foundational filtered_accounts -s -1 -o clock`

The Foundational Module has support for filtering on specific accounts and/or owners. You can adjust the query based on your needs.

This tutorial will continue to guide you through filtering, sinking the data, and setting up reconnection policies.

## [](https://substreams.streamingfast.io/tutorials/solana/account-changes#step-2-sink-the-substreams)

Step 2: Sink the Substreams

Consume the account stream [directly in your applicaion](https://substreams.streamingfast.io/how-to-guides/sinks/stream) using a callback or make it queryable by using the [Substreams:SQL sink](https://substreams.streamingfast.io/how-to-guides/sinks/sql).

## [](https://substreams.streamingfast.io/tutorials/solana/account-changes#step-3-setting-up-a-reconnection-policy)

Step 3: Setting up a Reconnection Policy

[Cursor Management](https://substreams.streamingfast.io/reference-material/core-concepts/reliability-guarantees) ensures seamless continuity and retraceability by allowing you to resume from the last consumed block if the connection is interrupted, preventing data loss and maintaining a persistent stream.

The user's primary responsibility when creating or using a sink is to pass a BlockScopedDataHandler and a BlockUndoSignalHandler implementation(s) which has the following interface:

Copy
```
import (
	pbsubstreamsrpc "github.com/streamingfast/substreams/pb/sf/substreams/rpc/v2"
)

type BlockScopedDataHandler = func(ctx context.Context, cursor *Cursor, data *pbsubstreamsrpc.BlockScopedData) error
type BlockUndoSignalHandler = func(ctx context.Context, cursor *Cursor, undoSignal *pbsubstreamsrpc.BlockUndoSignal) error
```

[Previous Transactions & Instructions](https://substreams.streamingfast.io/tutorials/intro-to-tutorials/on-solana/solana)[Next on NEAR](https://substreams.streamingfast.io/tutorials/intro-to-tutorials/near)

Last updated 3 months ago

Was this helpful?

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


---

## gh:solana-devenv

# GitHub - streamingfast/substreams-solana-devenv: Showcasing a local Solana development environment for developing your Substreams · GitHub

[Skip to content](https://github.com/streamingfast/substreams-solana-devenv#start-of-content)
## Navigation Menu

Toggle navigation

[](https://github.com/)

[Sign in](https://github.com/login?return_to=https%3A%2F%2Fgithub.com%2Fstreamingfast%2Fsubstreams-solana-devenv)

Appearance settings

*   
Platform

    *   
AI CODE CREATION
        *   [GitHub Copilot Write better code with AI](https://github.com/features/copilot)
        *   [GitHub Spark Build and deploy intelligent apps](https://github.com/features/spark)
        *   [GitHub Models Manage and compare prompts](https://github.com/features/models)
        *   [MCP Registry New Integrate external tools](https://github.com/mcp)

    *   
DEVELOPER WORKFLOWS
        *   [Actions Automate any workflow](https://github.com/features/actions)
        *   [Codespaces Instant dev environments](https://github.com/features/codespaces)
        *   [Issues Plan and track work](https://github.com/features/issues)
        *   [Code Review Manage code changes](https://github.com/features/code-review)

    *   
APPLICATION SECURITY
        *   [GitHub Advanced Security Find and fix vulnerabilities](https://github.com/security/advanced-security)
        *   [Code security Secure your code as you build](https://github.com/security/advanced-security/code-security)
        *   [Secret protection Stop leaks before they start](https://github.com/security/advanced-security/secret-protection)

    *   
EXPLORE
        *   [Why GitHub](https://github.com/why-github)
        *   [Documentation](https://docs.github.com/)
        *   [Blog](https://github.blog/)
        *   [Changelog](https://github.blog/changelog)
        *   [Marketplace](https://github.com/marketplace)

[View all features](https://github.com/features)

*   
Solutions

    *   
BY COMPANY SIZE
        *   [Enterprises](https://github.com/enterprise)
        *   [Small and medium teams](https://github.com/team)
        *   [Startups](https://github.com/enterprise/startups)
        *   [Nonprofits](https://github.com/solutions/industry/nonprofits)

    *   
BY USE CASE
        *   [App Modernization](https://github.com/solutions/use-case/app-modernization)
        *   [DevSecOps](https://github.com/solutions/use-case/devsecops)
        *   [DevOps](https://github.com/solutions/use-case/devops)
        *   [CI/CD](https://github.com/solutions/use-case/ci-cd)
        *   [View all use cases](https://github.com/solutions/use-case)

    *   
BY INDUSTRY
        *   [Healthcare](https://github.com/solutions/industry/healthcare)
        *   [Financial services](https://github.com/solutions/industry/financial-services)
        *   [Manufacturing](https://github.com/solutions/industry/manufacturing)
        *   [Government](https://github.com/solutions/industry/government)
        *   [View all industries](https://github.com/solutions/industry)

[View all solutions](https://github.com/solutions)

*   
Resources

    *   
EXPLORE BY TOPIC
        *   [AI](https://github.com/resources/articles?topic=ai)
        *   [Software Development](https://github.com/resources/articles?topic=software-development)
        *   [DevOps](https://github.com/resources/articles?topic=devops)
        *   [Security](https://github.com/resources/articles?topic=security)
        *   [View all topics](https://github.com/resources/articles)

    *   
EXPLORE BY TYPE
        *   [Customer stories](https://github.com/customer-stories)
        *   [Events & webinars](https://github.com/resources/events)
        *   [Ebooks & reports](https://github.com/resources/whitepapers)
        *   [Business insights](https://github.com/solutions/executive-insights)
        *   [GitHub Skills](https://skills.github.com/)

    *   
SUPPORT & SERVICES
        *   [Documentation](https://docs.github.com/)
        *   [Customer support](https://support.github.com/)
        *   [Community forum](https://github.com/orgs/community/discussions)
        *   [Trust center](https://github.com/trust-center)
        *   [Partners](https://github.com/partners)

[View all resources](https://github.com/resources)

*   
Open Source

    *   
COMMUNITY
        *   [GitHub Sponsors Fund open source developers](https://github.com/sponsors)

    *   
PROGRAMS
        *   [Security Lab](https://securitylab.github.com/)
        *   [Maintainer Community](https://maintainers.github.com/)
        *   [Accelerator](https://github.com/accelerator)
        *   [GitHub Stars](https://stars.github.com/)
        *   [Archive Program](https://archiveprogram.github.com/)

    *   
REPOSITORIES
        *   [Topics](https://github.com/topics)
        *   [Trending](https://github.com/trending)
        *   [Collections](https://github.com/collections)

*   
Enterprise

    *   
ENTERPRISE SOLUTIONS
        *   [Enterprise platform AI-powered developer platform](https://github.com/enterprise)

    *   
AVAILABLE ADD-ONS
        *   [GitHub Advanced Security Enterprise-grade security features](https://github.com/security/advanced-security)
        *   [Copilot for Business Enterprise-grade AI features](https://github.com/features/copilot/copilot-business)
        *   [Premium Support Enterprise-grade 24/7 support](https://github.com/premium-support)

*   [Pricing](https://github.com/pricing)

Search or jump to...

# Search code, repositories, users, issues, pull requests...

 Search  

Clear

[Search syntax tips](https://docs.github.com/search-github/github-code-search/understanding-github-code-search-syntax)

# Provide feedback

We read every piece of feedback, and take your input very seriously.

- [x] Include my email address so I can be contacted 

 Cancel  Submit feedback 

# Saved searches

## Use saved searches to filter your results more quickly

Name 

Query 

To see all available qualifiers, see our [documentation](https://docs.github.com/search-github/github-code-search/understanding-github-code-search-syntax).

 Cancel  Create saved search 

[Sign in](https://github.com/login?return_to=https%3A%2F%2Fgithub.com%2Fstreamingfast%2Fsubstreams-solana-devenv)

[Sign up](https://github.com/signup?ref_cta=Sign+up&ref_loc=header+logged+out&ref_page=%2F%3Cuser-name%3E%2F%3Crepo-name%3E&source=header-repo&source_repo=streamingfast%2Fsubstreams-solana-devenv)

Appearance settings

Resetting focus

You signed in with another tab or window. [Reload](https://github.com/streamingfast/substreams-solana-devenv) to refresh your session.You signed out in another tab or window. [Reload](https://github.com/streamingfast/substreams-solana-devenv) to refresh your session.You switched accounts on another tab or window. [Reload](https://github.com/streamingfast/substreams-solana-devenv) to refresh your session.Dismiss alert

{{ message }}

[streamingfast](https://github.com/streamingfast)/**[substreams-solana-devenv](https://github.com/streamingfast/substreams-solana-devenv)**Public

*   [Notifications](https://github.com/login?return_to=%2Fstreamingfast%2Fsubstreams-solana-devenv)You must be signed in to change notification settings
*   [Fork 1](https://github.com/login?return_to=%2Fstreamingfast%2Fsubstreams-solana-devenv)
*   [Star 0](https://github.com/login?return_to=%2Fstreamingfast%2Fsubstreams-solana-devenv) 

*   [Code](https://github.com/streamingfast/substreams-solana-devenv)
*   [Issues 0](https://github.com/streamingfast/substreams-solana-devenv/issues)
*   [Pull requests 0](https://github.com/streamingfast/substreams-solana-devenv/pulls)
*   [Actions](https://github.com/streamingfast/substreams-solana-devenv/actions)
*   [Projects](https://github.com/streamingfast/substreams-solana-devenv/projects)
*   [Security and quality 0](https://github.com/streamingfast/substreams-solana-devenv/security)
*   [Insights](https://github.com/streamingfast/substreams-solana-devenv/pulse)

Additional navigation options

*   [Code](https://github.com/streamingfast/substreams-solana-devenv)
*   [Issues](https://github.com/streamingfast/substreams-solana-devenv/issues)
*   [Pull requests](https://github.com/streamingfast/substreams-solana-devenv/pulls)
*   [Actions](https://github.com/streamingfast/substreams-solana-devenv/actions)
*   [Projects](https://github.com/streamingfast/substreams-solana-devenv/projects)
*   [Security and quality](https://github.com/streamingfast/substreams-solana-devenv/security)
*   [Insights](https://github.com/streamingfast/substreams-solana-devenv/pulse)

[](https://github.com/streamingfast/substreams-solana-devenv)

# streamingfast/substreams-solana-devenv

master

[**1**Branch](https://github.com/streamingfast/substreams-solana-devenv/branches)[**0**Tags](https://github.com/streamingfast/substreams-solana-devenv/tags)

[](https://github.com/streamingfast/substreams-solana-devenv/branches)[](https://github.com/streamingfast/substreams-solana-devenv/tags)

Go to file

Code

Open more actions menu

## Folders and files

| Name | Name | Last commit message | Last commit date |
| --- | --- | --- | --- |
| ## Latest commit [maoueh](https://github.com/streamingfast/substreams-solana-devenv/commits?author=maoueh) [Updated Solana devenv to have everything up to date and reduce runnin…](https://github.com/streamingfast/substreams-solana-devenv/commit/88a0169c2c2fd3c22a2681933b860c951ecc8d93) Open commit details Oct 25, 2024 [88a0169](https://github.com/streamingfast/substreams-solana-devenv/commit/88a0169c2c2fd3c22a2681933b860c951ecc8d93)·Oct 25, 2024 ## History [6 Commits](https://github.com/streamingfast/substreams-solana-devenv/commits/master/) Open commit details [](https://github.com/streamingfast/substreams-solana-devenv/commits/master/)6 Commits |
| [.gitignore](https://github.com/streamingfast/substreams-solana-devenv/blob/master/.gitignore ".gitignore") | [.gitignore](https://github.com/streamingfast/substreams-solana-devenv/blob/master/.gitignore ".gitignore") | [Updated Solana devenv to have everything up to date and reduce runnin…](https://github.com/streamingfast/substreams-solana-devenv/commit/88a0169c2c2fd3c22a2681933b860c951ecc8d93 "Updated Solana devenv to have everything up to date and reduce running steps") | Oct 25, 2024 |
| [Dockerfile.solana-test-validator](https://github.com/streamingfast/substreams-solana-devenv/blob/master/Dockerfile.solana-test-validator "Dockerfile.solana-test-validator") | [Dockerfile.solana-test-validator](https://github.com/streamingfast/substreams-solana-devenv/blob/master/Dockerfile.solana-test-validator "Dockerfile.solana-test-validator") | [Updated Solana devenv to have everything up to date and reduce runnin…](https://github.com/streamingfast/substreams-solana-devenv/commit/88a0169c2c2fd3c22a2681933b860c951ecc8d93 "Updated Solana devenv to have everything up to date and reduce running steps") | Oct 25, 2024 |
| [README.md](https://github.com/streamingfast/substreams-solana-devenv/blob/master/README.md "README.md") | [README.md](https://github.com/streamingfast/substreams-solana-devenv/blob/master/README.md "README.md") | [Updated Solana devenv to have everything up to date and reduce runnin…](https://github.com/streamingfast/substreams-solana-devenv/commit/88a0169c2c2fd3c22a2681933b860c951ecc8d93 "Updated Solana devenv to have everything up to date and reduce running steps") | Oct 25, 2024 |
| [docker-compose.yml](https://github.com/streamingfast/substreams-solana-devenv/blob/master/docker-compose.yml "docker-compose.yml") | [docker-compose.yml](https://github.com/streamingfast/substreams-solana-devenv/blob/master/docker-compose.yml "docker-compose.yml") | [Updated Solana devenv to have everything up to date and reduce runnin…](https://github.com/streamingfast/substreams-solana-devenv/commit/88a0169c2c2fd3c22a2681933b860c951ecc8d93 "Updated Solana devenv to have everything up to date and reduce running steps") | Oct 25, 2024 |
| [firehose-solana.yaml](https://github.com/streamingfast/substreams-solana-devenv/blob/master/firehose-solana.yaml "firehose-solana.yaml") | [firehose-solana.yaml](https://github.com/streamingfast/substreams-solana-devenv/blob/master/firehose-solana.yaml "firehose-solana.yaml") | [Updated Solana devenv to have everything up to date and reduce runnin…](https://github.com/streamingfast/substreams-solana-devenv/commit/88a0169c2c2fd3c22a2681933b860c951ecc8d93 "Updated Solana devenv to have everything up to date and reduce running steps") | Oct 25, 2024 |
| View all files |

## Repository files navigation

*   [README](https://github.com/streamingfast/substreams-solana-devenv#)

## Substreams on Solana Development Environment

[](https://github.com/streamingfast/substreams-solana-devenv#substreams-on-solana-development-environment)

We are going to run the Firehose stack here to locally index a development Solana validator producing blocks. This will give you a full blown local Firehose instance on which you will be able to run your Substreams for development purposes.

Note

Everything can be done through `docker compose` so you don't need to install all the tools, follow [Docker Compose](https://github.com/streamingfast/substreams-solana-devenv#docker-compose) instructions to follow that path.

You will need:

*   [firecore](https://github.com/streamingfast/firehose-core/releases) binary available globally, with brew (Mac/Linux) do `brew install streamingfast/tap/firehose-core`.
*   [firesol](https://github.com/streamingfast/firehose-solana/releases) binary available globally, with brew (Mac/Linux) do `brew install streamingfast/tap/firehose-solana`.
*   [substreams](https://substreams.streamingfast.io/documentation/consume/installing-the-cli) CLI
*   [solana-test-validator](https://docs.solanalabs.com/cli/install) to run a local Solana chain

### Instructions

[](https://github.com/streamingfast/substreams-solana-devenv#instructions)

1.   Create a new folder that will hold the necessary files

undefinedshell
mkdir ./substreams-devenv
cd ./substreams-devenv
undefined

2.   Copy over the `firehose-core` sample config file `firehose-solana.yaml` in here:

undefinedshell
wget -O firehose-solana.yaml https://raw.githubusercontent.com/streamingfast/substreams-solana-devenv/master/firehose-solana.yaml
undefined

3.   Run the `solana-test-validator` in one terminal:

undefinedshell
solana-test-validator
undefined

4.   Run the `firehose-core` stack in another terminal:

undefinedshell
firecore -c ./firehose-solana.yaml start
undefined

5.   Reach out to your local instance:

undefinedshell
substreams run -e localhost:9000 --plaintext https://github.com/streamingfast/substreams-sink-noop/raw/develop/substreams-head-tracker/substreams-head-tracker-v1.0.0.spkg -s 1 map_blocks
undefined

> [!NOTE] It takes ~40 blocks before Firehose bootstraps correctly, if you hit `Error: call sf.substreams.rpc.v2.Stream/Blocks: rpc error: code = Unavailable desc = connection error: desc = "transport: Error while dialing: dial tcp [::1]:9000: connect: connection refused`, wait a bit an retry

### Docker Compose

[](https://github.com/streamingfast/substreams-solana-devenv#docker-compose)

Note

A `solana-test-validator` image is required to run inside Docker. Sadly, it's not easy to find one that work in all cases. The recommended approach is to locally compile a Docker image of `solana-test-validator` and use it. The Docker compose is configured to do that automatically for you, but the first run takes a bit of time, took ~10m on a Macbook M1 Pro to build the image `solana-test-validator` image.

You can "prepare" this step by doing `docker build -t solana-test-validator:v1.18.26 . -f Dockerfile.solana-test-validator`. Once it's built, starting the `docker compose` is pretty quick.

Simply run:

undefinedshell
docker compose up
undefined

This will launch both a `solana-test-validator` and a local Firehose instance that instruments this locally available Solana chain. You can then access the Docker Compose Substreams Tier1 with:

undefinedshell
substreams run -e localhost:9000 --plaintext https://github.com/streamingfast/substreams-sink-noop/raw/develop/substreams-head-tracker/substreams-head-tracker-v1.0.0.spkg -s 1 map_blocks
undefined

Note

It takes ~40 blocks before Firehose bootstraps correctly, if you hit `Error: call sf.substreams.rpc.v2.Stream/Blocks: rpc error: code = Unavailable desc = connection error: desc = "error reading server preface: read tcp [::1]:54885->[::1]:9000: read: connection reset by peer"`, wait a bit an retry

If you want to start from scratch again, do `docker compose down`

## About

Showcasing a local Solana development environment for developing your Substreams

### Resources

[Readme](https://github.com/streamingfast/substreams-solana-devenv#readme-ov-file)

### Uh oh!

There was an error while loading. [Please reload this page](https://github.com/streamingfast/substreams-solana-devenv).

[Activity](https://github.com/streamingfast/substreams-solana-devenv/activity)

[Custom properties](https://github.com/streamingfast/substreams-solana-devenv/custom-properties)

### Stars

[**0** stars](https://github.com/streamingfast/substreams-solana-devenv/stargazers)

### Watchers

[**2** watching](https://github.com/streamingfast/substreams-solana-devenv/watchers)

### Forks

[**1** fork](https://github.com/streamingfast/substreams-solana-devenv/forks)

[Report repository](https://github.com/contact/report-content?content_url=https%3A%2F%2Fgithub.com%2Fstreamingfast%2Fsubstreams-solana-devenv&report=streamingfast+%28user%29)

## [Releases](https://github.com/streamingfast/substreams-solana-devenv/releases)

No releases published

## [Packages 0](https://github.com/orgs/streamingfast/packages?repo_name=substreams-solana-devenv)

 No packages published 

## [Contributors 1](https://github.com/streamingfast/substreams-solana-devenv/graphs/contributors)

*   [**maoueh**Matthieu Vachon](https://github.com/maoueh)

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

## gh:spl-token

# GitHub - streamingfast/substreams-solana-spl-token: Substreams Solana SPL Token · GitHub

[Skip to content](https://github.com/streamingfast/substreams-solana-spl-token#start-of-content)
## Navigation Menu

Toggle navigation

[](https://github.com/)

[Sign in](https://github.com/login?return_to=https%3A%2F%2Fgithub.com%2Fstreamingfast%2Fsubstreams-solana-spl-token)

Appearance settings

*   
Platform

    *   
AI CODE CREATION
        *   [GitHub Copilot Write better code with AI](https://github.com/features/copilot)
        *   [GitHub Spark Build and deploy intelligent apps](https://github.com/features/spark)
        *   [GitHub Models Manage and compare prompts](https://github.com/features/models)
        *   [MCP Registry New Integrate external tools](https://github.com/mcp)

    *   
DEVELOPER WORKFLOWS
        *   [Actions Automate any workflow](https://github.com/features/actions)
        *   [Codespaces Instant dev environments](https://github.com/features/codespaces)
        *   [Issues Plan and track work](https://github.com/features/issues)
        *   [Code Review Manage code changes](https://github.com/features/code-review)

    *   
APPLICATION SECURITY
        *   [GitHub Advanced Security Find and fix vulnerabilities](https://github.com/security/advanced-security)
        *   [Code security Secure your code as you build](https://github.com/security/advanced-security/code-security)
        *   [Secret protection Stop leaks before they start](https://github.com/security/advanced-security/secret-protection)

    *   
EXPLORE
        *   [Why GitHub](https://github.com/why-github)
        *   [Documentation](https://docs.github.com/)
        *   [Blog](https://github.blog/)
        *   [Changelog](https://github.blog/changelog)
        *   [Marketplace](https://github.com/marketplace)

[View all features](https://github.com/features)

*   
Solutions

    *   
BY COMPANY SIZE
        *   [Enterprises](https://github.com/enterprise)
        *   [Small and medium teams](https://github.com/team)
        *   [Startups](https://github.com/enterprise/startups)
        *   [Nonprofits](https://github.com/solutions/industry/nonprofits)

    *   
BY USE CASE
        *   [App Modernization](https://github.com/solutions/use-case/app-modernization)
        *   [DevSecOps](https://github.com/solutions/use-case/devsecops)
        *   [DevOps](https://github.com/solutions/use-case/devops)
        *   [CI/CD](https://github.com/solutions/use-case/ci-cd)
        *   [View all use cases](https://github.com/solutions/use-case)

    *   
BY INDUSTRY
        *   [Healthcare](https://github.com/solutions/industry/healthcare)
        *   [Financial services](https://github.com/solutions/industry/financial-services)
        *   [Manufacturing](https://github.com/solutions/industry/manufacturing)
        *   [Government](https://github.com/solutions/industry/government)
        *   [View all industries](https://github.com/solutions/industry)

[View all solutions](https://github.com/solutions)

*   
Resources

    *   
EXPLORE BY TOPIC
        *   [AI](https://github.com/resources/articles?topic=ai)
        *   [Software Development](https://github.com/resources/articles?topic=software-development)
        *   [DevOps](https://github.com/resources/articles?topic=devops)
        *   [Security](https://github.com/resources/articles?topic=security)
        *   [View all topics](https://github.com/resources/articles)

    *   
EXPLORE BY TYPE
        *   [Customer stories](https://github.com/customer-stories)
        *   [Events & webinars](https://github.com/resources/events)
        *   [Ebooks & reports](https://github.com/resources/whitepapers)
        *   [Business insights](https://github.com/solutions/executive-insights)
        *   [GitHub Skills](https://skills.github.com/)

    *   
SUPPORT & SERVICES
        *   [Documentation](https://docs.github.com/)
        *   [Customer support](https://support.github.com/)
        *   [Community forum](https://github.com/orgs/community/discussions)
        *   [Trust center](https://github.com/trust-center)
        *   [Partners](https://github.com/partners)

[View all resources](https://github.com/resources)

*   
Open Source

    *   
COMMUNITY
        *   [GitHub Sponsors Fund open source developers](https://github.com/sponsors)

    *   
PROGRAMS
        *   [Security Lab](https://securitylab.github.com/)
        *   [Maintainer Community](https://maintainers.github.com/)
        *   [Accelerator](https://github.com/accelerator)
        *   [GitHub Stars](https://stars.github.com/)
        *   [Archive Program](https://archiveprogram.github.com/)

    *   
REPOSITORIES
        *   [Topics](https://github.com/topics)
        *   [Trending](https://github.com/trending)
        *   [Collections](https://github.com/collections)

*   
Enterprise

    *   
ENTERPRISE SOLUTIONS
        *   [Enterprise platform AI-powered developer platform](https://github.com/enterprise)

    *   
AVAILABLE ADD-ONS
        *   [GitHub Advanced Security Enterprise-grade security features](https://github.com/security/advanced-security)
        *   [Copilot for Business Enterprise-grade AI features](https://github.com/features/copilot/copilot-business)
        *   [Premium Support Enterprise-grade 24/7 support](https://github.com/premium-support)

*   [Pricing](https://github.com/pricing)

Search or jump to...

# Search code, repositories, users, issues, pull requests...

 Search  

Clear

[Search syntax tips](https://docs.github.com/search-github/github-code-search/understanding-github-code-search-syntax)

# Provide feedback

We read every piece of feedback, and take your input very seriously.

- [x] Include my email address so I can be contacted 

 Cancel  Submit feedback 

# Saved searches

## Use saved searches to filter your results more quickly

Name 

Query 

To see all available qualifiers, see our [documentation](https://docs.github.com/search-github/github-code-search/understanding-github-code-search-syntax).

 Cancel  Create saved search 

[Sign in](https://github.com/login?return_to=https%3A%2F%2Fgithub.com%2Fstreamingfast%2Fsubstreams-solana-spl-token)

[Sign up](https://github.com/signup?ref_cta=Sign+up&ref_loc=header+logged+out&ref_page=%2F%3Cuser-name%3E%2F%3Crepo-name%3E&source=header-repo&source_repo=streamingfast%2Fsubstreams-solana-spl-token)

Appearance settings

Resetting focus

You signed in with another tab or window. [Reload](https://github.com/streamingfast/substreams-solana-spl-token) to refresh your session.You signed out in another tab or window. [Reload](https://github.com/streamingfast/substreams-solana-spl-token) to refresh your session.You switched accounts on another tab or window. [Reload](https://github.com/streamingfast/substreams-solana-spl-token) to refresh your session.Dismiss alert

{{ message }}

[streamingfast](https://github.com/streamingfast)/**[substreams-solana-spl-token](https://github.com/streamingfast/substreams-solana-spl-token)**Public

*   [Notifications](https://github.com/login?return_to=%2Fstreamingfast%2Fsubstreams-solana-spl-token)You must be signed in to change notification settings
*   [Fork 1](https://github.com/login?return_to=%2Fstreamingfast%2Fsubstreams-solana-spl-token)
*   [Star 5](https://github.com/login?return_to=%2Fstreamingfast%2Fsubstreams-solana-spl-token) 

*   [Code](https://github.com/streamingfast/substreams-solana-spl-token)
*   [Issues 0](https://github.com/streamingfast/substreams-solana-spl-token/issues)
*   [Pull requests 0](https://github.com/streamingfast/substreams-solana-spl-token/pulls)
*   [Actions](https://github.com/streamingfast/substreams-solana-spl-token/actions)
*   [Projects](https://github.com/streamingfast/substreams-solana-spl-token/projects)
*   [Security and quality 0](https://github.com/streamingfast/substreams-solana-spl-token/security)
*   [Insights](https://github.com/streamingfast/substreams-solana-spl-token/pulse)

Additional navigation options

*   [Code](https://github.com/streamingfast/substreams-solana-spl-token)
*   [Issues](https://github.com/streamingfast/substreams-solana-spl-token/issues)
*   [Pull requests](https://github.com/streamingfast/substreams-solana-spl-token/pulls)
*   [Actions](https://github.com/streamingfast/substreams-solana-spl-token/actions)
*   [Projects](https://github.com/streamingfast/substreams-solana-spl-token/projects)
*   [Security and quality](https://github.com/streamingfast/substreams-solana-spl-token/security)
*   [Insights](https://github.com/streamingfast/substreams-solana-spl-token/pulse)

[](https://github.com/streamingfast/substreams-solana-spl-token)

# streamingfast/substreams-solana-spl-token

master

[**1**Branch](https://github.com/streamingfast/substreams-solana-spl-token/branches)[**0**Tags](https://github.com/streamingfast/substreams-solana-spl-token/tags)

[](https://github.com/streamingfast/substreams-solana-spl-token/branches)[](https://github.com/streamingfast/substreams-solana-spl-token/tags)

Go to file

Code

Open more actions menu

## Folders and files

| Name | Name | Last commit message | Last commit date |
| --- | --- | --- | --- |
| ## Latest commit [maoueh](https://github.com/streamingfast/substreams-solana-spl-token/commits?author=maoueh) [Added pre-built spkg](https://github.com/streamingfast/substreams-solana-spl-token/commit/75fe42b0072f0cf6a31c2e3d252d1ad34ec637cb) Sep 10, 2024 [75fe42b](https://github.com/streamingfast/substreams-solana-spl-token/commit/75fe42b0072f0cf6a31c2e3d252d1ad34ec637cb)·Sep 10, 2024 ## History [3 Commits](https://github.com/streamingfast/substreams-solana-spl-token/commits/master/) Open commit details [](https://github.com/streamingfast/substreams-solana-spl-token/commits/master/)3 Commits |
| [config/clickhouse](https://github.com/streamingfast/substreams-solana-spl-token/tree/master/config/clickhouse "This path skips through empty directories") | [config/clickhouse](https://github.com/streamingfast/substreams-solana-spl-token/tree/master/config/clickhouse "This path skips through empty directories") | [First full fledge example](https://github.com/streamingfast/substreams-solana-spl-token/commit/e5d8e360a0ccd1bf2053142b185f5cf0fc94a976 "First full fledge example") | Sep 10, 2024 |
| [sink](https://github.com/streamingfast/substreams-solana-spl-token/tree/master/sink "sink") | [sink](https://github.com/streamingfast/substreams-solana-spl-token/tree/master/sink "sink") | [First full fledge example](https://github.com/streamingfast/substreams-solana-spl-token/commit/e5d8e360a0ccd1bf2053142b185f5cf0fc94a976 "First full fledge example") | Sep 10, 2024 |
| [tokens](https://github.com/streamingfast/substreams-solana-spl-token/tree/master/tokens "tokens") | [tokens](https://github.com/streamingfast/substreams-solana-spl-token/tree/master/tokens "tokens") | [Added pre-built spkg](https://github.com/streamingfast/substreams-solana-spl-token/commit/75fe42b0072f0cf6a31c2e3d252d1ad34ec637cb "Added pre-built spkg") | Sep 10, 2024 |
| [.gitignore](https://github.com/streamingfast/substreams-solana-spl-token/blob/master/.gitignore ".gitignore") | [.gitignore](https://github.com/streamingfast/substreams-solana-spl-token/blob/master/.gitignore ".gitignore") | [First full fledge example](https://github.com/streamingfast/substreams-solana-spl-token/commit/e5d8e360a0ccd1bf2053142b185f5cf0fc94a976 "First full fledge example") | Sep 10, 2024 |
| [Cargo.toml](https://github.com/streamingfast/substreams-solana-spl-token/blob/master/Cargo.toml "Cargo.toml") | [Cargo.toml](https://github.com/streamingfast/substreams-solana-spl-token/blob/master/Cargo.toml "Cargo.toml") | [First full fledge example](https://github.com/streamingfast/substreams-solana-spl-token/commit/e5d8e360a0ccd1bf2053142b185f5cf0fc94a976 "First full fledge example") | Sep 10, 2024 |
| [Makefile](https://github.com/streamingfast/substreams-solana-spl-token/blob/master/Makefile "Makefile") | [Makefile](https://github.com/streamingfast/substreams-solana-spl-token/blob/master/Makefile "Makefile") | [Added pre-built spkg](https://github.com/streamingfast/substreams-solana-spl-token/commit/75fe42b0072f0cf6a31c2e3d252d1ad34ec637cb "Added pre-built spkg") | Sep 10, 2024 |
| [README.md](https://github.com/streamingfast/substreams-solana-spl-token/blob/master/README.md "README.md") | [README.md](https://github.com/streamingfast/substreams-solana-spl-token/blob/master/README.md "README.md") | [First full fledge example](https://github.com/streamingfast/substreams-solana-spl-token/commit/e5d8e360a0ccd1bf2053142b185f5cf0fc94a976 "First full fledge example") | Sep 10, 2024 |
| [docker-compose.yaml](https://github.com/streamingfast/substreams-solana-spl-token/blob/master/docker-compose.yaml "docker-compose.yaml") | [docker-compose.yaml](https://github.com/streamingfast/substreams-solana-spl-token/blob/master/docker-compose.yaml "docker-compose.yaml") | [First full fledge example](https://github.com/streamingfast/substreams-solana-spl-token/commit/e5d8e360a0ccd1bf2053142b185f5cf0fc94a976 "First full fledge example") | Sep 10, 2024 |
| [rust-toolchain.toml](https://github.com/streamingfast/substreams-solana-spl-token/blob/master/rust-toolchain.toml "rust-toolchain.toml") | [rust-toolchain.toml](https://github.com/streamingfast/substreams-solana-spl-token/blob/master/rust-toolchain.toml "rust-toolchain.toml") | [First full fledge example](https://github.com/streamingfast/substreams-solana-spl-token/commit/e5d8e360a0ccd1bf2053142b185f5cf0fc94a976 "First full fledge example") | Sep 10, 2024 |
| View all files |

## Repository files navigation

*   [README](https://github.com/streamingfast/substreams-solana-spl-token#)

## Substreams Solana SPL Token

[](https://github.com/streamingfast/substreams-solana-spl-token#substreams-solana-spl-token)

This Substreams extracts SPL Token instructions and accounts. Can be consumed directly or output directly to database format via `db_out`.

### Development

[](https://github.com/streamingfast/substreams-solana-spl-token#development)

First ensure you have Docker Compose environment up and running:

undefinedshell
docker compose up
undefined

And then:

undefinedshell
export DSN="clickhouse://default:@localhost:9000/default"

substreams-sink-sql setup "$DSN" ./tokens/solana-tokens-v0.1.0.spkg
substreams-sink-sql run --undo-buffer-size 12 "$DSN" ./tokens/solana-tokens-v0.1.0.spkg "200_000_000:201_000_000"
undefined

### From Source

[](https://github.com/streamingfast/substreams-solana-spl-token#from-source)

undefinedshell
cargo build --target wasm32-unknown-unknown --release

export DSN="clickhouse://default:@localhost:9000/default"

substreams-sink-sql setup "$DSN" ./tokens/substreams.yaml
substreams-sink-sql run --undo-buffer-size 12 "$DSN" ./tokens/substreams.yaml "200_000_000:201_000_000"
undefined

## About

Substreams Solana SPL Token

### Resources

[Readme](https://github.com/streamingfast/substreams-solana-spl-token#readme-ov-file)

### Uh oh!

There was an error while loading. [Please reload this page](https://github.com/streamingfast/substreams-solana-spl-token).

[Activity](https://github.com/streamingfast/substreams-solana-spl-token/activity)

[Custom properties](https://github.com/streamingfast/substreams-solana-spl-token/custom-properties)

### Stars

[**5** stars](https://github.com/streamingfast/substreams-solana-spl-token/stargazers)

### Watchers

[**2** watching](https://github.com/streamingfast/substreams-solana-spl-token/watchers)

### Forks

[**1** fork](https://github.com/streamingfast/substreams-solana-spl-token/forks)

[Report repository](https://github.com/contact/report-content?content_url=https%3A%2F%2Fgithub.com%2Fstreamingfast%2Fsubstreams-solana-spl-token&report=streamingfast+%28user%29)

## [Releases](https://github.com/streamingfast/substreams-solana-spl-token/releases)

No releases published

## [Packages 0](https://github.com/orgs/streamingfast/packages?repo_name=substreams-solana-spl-token)

 No packages published 

### Uh oh!

There was an error while loading. [Please reload this page](https://github.com/streamingfast/substreams-solana-spl-token).

## [Contributors 1](https://github.com/streamingfast/substreams-solana-spl-token/graphs/contributors)

*   [**maoueh**Matthieu Vachon](https://github.com/maoueh)

## Languages

*   [Rust 96.0%](https://github.com/streamingfast/substreams-solana-spl-token/search?l=rust)
*   [TypeScript 2.9%](https://github.com/streamingfast/substreams-solana-spl-token/search?l=typescript)
*   [Makefile 1.1%](https://github.com/streamingfast/substreams-solana-spl-token/search?l=makefile)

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

## sf:sql-sink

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

## sf:graph-node-sink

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

## sf:key-value-sink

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
