# Substreams — Référence Solana Complète

> Sources: substreams.streamingfast.io · GitHub streamingfast · docs.substreams.dev

> Date: 22 Avril 2026

---



---

## sf:solana-intro

# on Solana | Substreams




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

Was this helpful?

[Edit](https://github.com/streamingfast/substreams/blob/develop/docs/how-to-guides/develop-your-own-substreams/solana/solana.md)

On this page

1.   [How-To Guides](https://substreams.streamingfast.io/how-to-guides)
2.   [Developing Substreams](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams)

# on Solana

In the following sections, you will find several Solana how-to guides showcasing how you can index data using Substreams.

![Image 5](https://docs.substreams.dev/~gitbook/image?url=https%3A%2F%2F2510971185-files.gitbook.io%2F%7E%2Ffiles%2Fv0%2Fb%2Fgitbook-x-prod.appspot.com%2Fo%2Fspaces%252FerQrzMtqELZRGAdugCR2%252Fuploads%252Fgit-blob-01722a4b44c25046168c16ebf2174675b5ca2f36%252Fsolana-learn.png%3Falt%3Dmedia&width=768&dpr=3&quality=100&sign=dded561a&sv=2)

[Previous Foundry](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/on-evm/local-development/foundry)[Next Explore Solana](https://substreams.streamingfast.io/how-to-guides/develop-your-own-substreams/solana/explore-solana)

Last updated 1 year ago

Was this helpful?

This site uses cookies to deliver its service and to analyze traffic. By browsing this site, you accept the [privacy policy](https://policies.gitbook.com/privacy/cookies).

Accept Reject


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

## gh:substreams-solana

# GitHub - streamingfast/substreams-solana · GitHub

[Skip to content](https://github.com/streamingfast/substreams-solana#start-of-content)
## Navigation Menu

Toggle navigation

[](https://github.com/)

[Sign in](https://github.com/login?return_to=https%3A%2F%2Fgithub.com%2Fstreamingfast%2Fsubstreams-solana)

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

[Sign in](https://github.com/login?return_to=https%3A%2F%2Fgithub.com%2Fstreamingfast%2Fsubstreams-solana)

[Sign up](https://github.com/signup?ref_cta=Sign+up&ref_loc=header+logged+out&ref_page=%2F%3Cuser-name%3E%2F%3Crepo-name%3E&source=header-repo&source_repo=streamingfast%2Fsubstreams-solana)

Appearance settings

Resetting focus

You signed in with another tab or window. [Reload](https://github.com/streamingfast/substreams-solana) to refresh your session.You signed out in another tab or window. [Reload](https://github.com/streamingfast/substreams-solana) to refresh your session.You switched accounts on another tab or window. [Reload](https://github.com/streamingfast/substreams-solana) to refresh your session.Dismiss alert

{{ message }}

[streamingfast](https://github.com/streamingfast)/**[substreams-solana](https://github.com/streamingfast/substreams-solana)**Public

*   [Notifications](https://github.com/login?return_to=%2Fstreamingfast%2Fsubstreams-solana)You must be signed in to change notification settings
*   [Fork 4](https://github.com/login?return_to=%2Fstreamingfast%2Fsubstreams-solana)
*   [Star 16](https://github.com/login?return_to=%2Fstreamingfast%2Fsubstreams-solana) 

*   [Code](https://github.com/streamingfast/substreams-solana)
*   [Issues 0](https://github.com/streamingfast/substreams-solana/issues)
*   [Pull requests 0](https://github.com/streamingfast/substreams-solana/pulls)
*   [Actions](https://github.com/streamingfast/substreams-solana/actions)
*   [Projects](https://github.com/streamingfast/substreams-solana/projects)
*   [Security and quality 0](https://github.com/streamingfast/substreams-solana/security)
*   [Insights](https://github.com/streamingfast/substreams-solana/pulse)

Additional navigation options

*   [Code](https://github.com/streamingfast/substreams-solana)
*   [Issues](https://github.com/streamingfast/substreams-solana/issues)
*   [Pull requests](https://github.com/streamingfast/substreams-solana/pulls)
*   [Actions](https://github.com/streamingfast/substreams-solana/actions)
*   [Projects](https://github.com/streamingfast/substreams-solana/projects)
*   [Security and quality](https://github.com/streamingfast/substreams-solana/security)
*   [Insights](https://github.com/streamingfast/substreams-solana/pulse)

[](https://github.com/streamingfast/substreams-solana)

# streamingfast/substreams-solana

master

[**5**Branches](https://github.com/streamingfast/substreams-solana/branches)[**12**Tags](https://github.com/streamingfast/substreams-solana/tags)

[](https://github.com/streamingfast/substreams-solana/branches)[](https://github.com/streamingfast/substreams-solana/tags)

Go to file

Code

Open more actions menu

## Folders and files

| Name | Name | Last commit message | Last commit date |
| --- | --- | --- | --- |
| ## Latest commit [sduchesneau](https://github.com/streamingfast/substreams-solana/commits?author=sduchesneau) [Preparing release of 0.14.3](https://github.com/streamingfast/substreams-solana/commit/ac1eef908ed744b55e484c496951756cfc5b3453) Jan 30, 2026 [ac1eef9](https://github.com/streamingfast/substreams-solana/commit/ac1eef908ed744b55e484c496951756cfc5b3453)·Jan 30, 2026 ## History [55 Commits](https://github.com/streamingfast/substreams-solana/commits/master/) Open commit details [](https://github.com/streamingfast/substreams-solana/commits/master/)55 Commits |
| [core](https://github.com/streamingfast/substreams-solana/tree/master/core "core") | [core](https://github.com/streamingfast/substreams-solana/tree/master/core "core") | [add cost_units, prep 0.14.3](https://github.com/streamingfast/substreams-solana/commit/5b830dbe6d5fb767ab509cb34757c0b8c9df7a73 "add cost_units, prep 0.14.3") | Jan 30, 2026 |
| [macro](https://github.com/streamingfast/substreams-solana/tree/master/macro "macro") | [macro](https://github.com/streamingfast/substreams-solana/tree/master/macro "macro") | [Proper usage of Cargo workspace feature](https://github.com/streamingfast/substreams-solana/commit/bac58eedaa31f3746f0d65ef989ff95c0254ba28 "Proper usage of Cargo workspace feature") | Aug 23, 2024 |
| [substreams-solana](https://github.com/streamingfast/substreams-solana/tree/master/substreams-solana "substreams-solana") | [substreams-solana](https://github.com/streamingfast/substreams-solana/tree/master/substreams-solana "substreams-solana") | [bump substreams, prost, prep release](https://github.com/streamingfast/substreams-solana/commit/4c8913695bfb348926444594a48b80f154426811 "bump substreams, prost, prep release") | Oct 16, 2024 |
| [.gitignore](https://github.com/streamingfast/substreams-solana/blob/master/.gitignore ".gitignore") | [.gitignore](https://github.com/streamingfast/substreams-solana/blob/master/.gitignore ".gitignore") | [preparing for release 0.10.1 and adding sfreleaser](https://github.com/streamingfast/substreams-solana/commit/02e4b193374c337cac8feeeac438d4cb79d5eb9b "preparing for release 0.10.1 and adding sfreleaser") | Jul 7, 2023 |
| [.sfreleaser](https://github.com/streamingfast/substreams-solana/blob/master/.sfreleaser ".sfreleaser") | [.sfreleaser](https://github.com/streamingfast/substreams-solana/blob/master/.sfreleaser ".sfreleaser") | [Added pre-release script for publishing](https://github.com/streamingfast/substreams-solana/commit/c019e977d442a9bc033dc74fa8f1ae3352ef7dfd "Added pre-release script for publishing") | Aug 28, 2025 |
| [.sfreleaser.pre-release.sh](https://github.com/streamingfast/substreams-solana/blob/master/.sfreleaser.pre-release.sh ".sfreleaser.pre-release.sh") | [.sfreleaser.pre-release.sh](https://github.com/streamingfast/substreams-solana/blob/master/.sfreleaser.pre-release.sh ".sfreleaser.pre-release.sh") | [Added pre-release script for publishing](https://github.com/streamingfast/substreams-solana/commit/c019e977d442a9bc033dc74fa8f1ae3352ef7dfd "Added pre-release script for publishing") | Aug 28, 2025 |
| [CHANGELOG.md](https://github.com/streamingfast/substreams-solana/blob/master/CHANGELOG.md "CHANGELOG.md") | [CHANGELOG.md](https://github.com/streamingfast/substreams-solana/blob/master/CHANGELOG.md "CHANGELOG.md") | [add cost_units, prep 0.14.3](https://github.com/streamingfast/substreams-solana/commit/5b830dbe6d5fb767ab509cb34757c0b8c9df7a73 "add cost_units, prep 0.14.3") | Jan 30, 2026 |
| [Cargo.toml](https://github.com/streamingfast/substreams-solana/blob/master/Cargo.toml "Cargo.toml") | [Cargo.toml](https://github.com/streamingfast/substreams-solana/blob/master/Cargo.toml "Cargo.toml") | [Preparing release of 0.14.3](https://github.com/streamingfast/substreams-solana/commit/ac1eef908ed744b55e484c496951756cfc5b3453 "Preparing release of 0.14.3") | Jan 30, 2026 |
| [LICENSE](https://github.com/streamingfast/substreams-solana/blob/master/LICENSE "LICENSE") | [LICENSE](https://github.com/streamingfast/substreams-solana/blob/master/LICENSE "LICENSE") | [Inital Commit](https://github.com/streamingfast/substreams-solana/commit/7940b319c64d75b21baec6558aaeaaab5ab443b5 "Inital Commit") | Jun 4, 2022 |
| [README.md](https://github.com/streamingfast/substreams-solana/blob/master/README.md "README.md") | [README.md](https://github.com/streamingfast/substreams-solana/blob/master/README.md "README.md") | [Update README.md](https://github.com/streamingfast/substreams-solana/commit/0d3d087d90a927d17435653b3a7fc4ef6e2758a6 "Update README.md") | Sep 4, 2024 |
| [RELEASE.md](https://github.com/streamingfast/substreams-solana/blob/master/RELEASE.md "RELEASE.md") | [RELEASE.md](https://github.com/streamingfast/substreams-solana/blob/master/RELEASE.md "RELEASE.md") | [Preparing release of 0.12.0](https://github.com/streamingfast/substreams-solana/commit/251b842c209db12c7e2b1c761cdaece301443362 "Preparing release of 0.12.0") | Aug 23, 2024 |
| [buf.gen.yaml](https://github.com/streamingfast/substreams-solana/blob/master/buf.gen.yaml "buf.gen.yaml") | [buf.gen.yaml](https://github.com/streamingfast/substreams-solana/blob/master/buf.gen.yaml "buf.gen.yaml") | [bump spkg and add pbs](https://github.com/streamingfast/substreams-solana/commit/158770fc17c3326258915d14130af0d4eaad8a6b "bump spkg and add pbs") | Aug 28, 2025 |
| [gen.sh](https://github.com/streamingfast/substreams-solana/blob/master/gen.sh "gen.sh") | [gen.sh](https://github.com/streamingfast/substreams-solana/blob/master/gen.sh "gen.sh") | [add cost_units, prep 0.14.3](https://github.com/streamingfast/substreams-solana/commit/5b830dbe6d5fb767ab509cb34757c0b8c9df7a73 "add cost_units, prep 0.14.3") | Jan 30, 2026 |
| [rust-toolchain.toml](https://github.com/streamingfast/substreams-solana/blob/master/rust-toolchain.toml "rust-toolchain.toml") | [rust-toolchain.toml](https://github.com/streamingfast/substreams-solana/blob/master/rust-toolchain.toml "rust-toolchain.toml") | [Preparing release of 0.14.3](https://github.com/streamingfast/substreams-solana/commit/ac1eef908ed744b55e484c496951756cfc5b3453 "Preparing release of 0.14.3") | Jan 30, 2026 |
| View all files |

## Repository files navigation

*   [README](https://github.com/streamingfast/substreams-solana#)
*   [Apache-2.0 license](https://github.com/streamingfast/substreams-solana#)

# Substreams Solana

[](https://github.com/streamingfast/substreams-solana#substreams-solana)

Substreams development kit for Solana chains, contains Rust Firehose Block model and helpers

## Usage

[](https://github.com/streamingfast/substreams-solana#usage)

*   `Cargo.toml`:

undefinedtoml
[package]
name = "my-package"
version = "0.1.0"

[lib]
crate-type = ["cdylib"]

[dependencies]
substreams-solana = "0.13"
undefined

### Protobuf Extern paths

[](https://github.com/streamingfast/substreams-solana#protobuf-extern-paths)

If you have other protobuf objects that refer to the `sf.solana.type.v1` types, like the [Solana Substreams Foundational Modules](https://github.com/streamingfast/substreams-foundational-modules/tree/develop/solana-common) you must inform the Protobuf code generator to generate `subtreams_solana::pb::sf::solana::type::v1` for messages pointing to `sf.solana.type.v1`.

Add or modify the `buf.gen.yaml` file so that it has an `extern_path=...` option defined like this:

undefinedyaml
version: v1
plugins:
- plugin: buf.build/community/neoeinstein-prost:v0.2.2 # check compatibility with your 'prost' crate
  out: ./src/pb
  opt:
    - file_descriptor_set=false
    - extern_path=.sf.solana.type.v1=::substreams_solana::pb::sf::solana::type::v1

- plugin: buf.build/community/neoeinstein-prost-crate:v0.3.1 # check compatibility with your 'prost' crate
  out: ./src/pb
  opt:
    - no_features
undefined

When you run `substreams protogen` or `buf generate proto`, it will generate links to `substreams-solana` library enabling you to leverage all helpers added by the library to Solana types.

## Development

[](https://github.com/streamingfast/substreams-solana#development)

We manually keep in sync the rendered Rust Firehose Block models with the actual Protocol Buffer definitions file found in [sf-solana](https://github.com/streamingfast/sf-solana/tree/develop/proto) and we commit them to Git.

This means changes to Protobuf files must be manually re-generated and commit, see below for how to do it.

### Regenerate Rust Firehose Block from Protobuf

[](https://github.com/streamingfast/substreams-solana#regenerate-rust-firehose-block-from-protobuf)

```
./gen.sh
```

## Community

[](https://github.com/streamingfast/substreams-solana#community)

Need any help? Reach out!

*   [StreamingFast Discord](https://discord.gg/jZwqxJAvRs)
*   [The Graph Discord](https://discord.gg/vtvv7FP)

## License

[](https://github.com/streamingfast/substreams-solana#license)

[Apache 2.0](https://github.com/streamingfast/substreams-solana/blob/master/LICENSE)

## About

 No description, website, or topics provided. 

### Resources

[Readme](https://github.com/streamingfast/substreams-solana#readme-ov-file)

### License

[Apache-2.0 license](https://github.com/streamingfast/substreams-solana#Apache-2.0-1-ov-file)

### Uh oh!

There was an error while loading. [Please reload this page](https://github.com/streamingfast/substreams-solana).

[Activity](https://github.com/streamingfast/substreams-solana/activity)

[Custom properties](https://github.com/streamingfast/substreams-solana/custom-properties)

### Stars

[**16** stars](https://github.com/streamingfast/substreams-solana/stargazers)

### Watchers

[**1** watching](https://github.com/streamingfast/substreams-solana/watchers)

### Forks

[**4** forks](https://github.com/streamingfast/substreams-solana/forks)

[Report repository](https://github.com/contact/report-content?content_url=https%3A%2F%2Fgithub.com%2Fstreamingfast%2Fsubstreams-solana&report=streamingfast+%28user%29)

## [Releases 12](https://github.com/streamingfast/substreams-solana/releases)

[v0.14.3 Latest Jan 30, 2026](https://github.com/streamingfast/substreams-solana/releases/tag/v0.14.3)

[+ 11 releases](https://github.com/streamingfast/substreams-solana/releases)

## [Packages 0](https://github.com/orgs/streamingfast/packages?repo_name=substreams-solana)

 No packages published 

## [Used by 115](https://github.com/streamingfast/substreams-solana/network/dependents)

[* ![Image 2: @YaroShkvorets](https://avatars.githubusercontent.com/u/29608734?s=64&v=4) * ![Image 3: @fschoell](https://avatars.githubusercontent.com/u/9249371?s=64&v=4) * ![Image 4: @pinax-network](https://avatars.githubusercontent.com/u/101574642?s=64&v=4) * ![Image 5: @streamingfast](https://avatars.githubusercontent.com/u/77980295?s=64&v=4) * ![Image 6: @alialobidm](https://avatars.githubusercontent.com/u/154094431?s=64&v=4) * ![Image 7: @Web3-Agora](https://avatars.githubusercontent.com/u/244190891?s=64&v=4) * ![Image 8: @RoverInc](https://avatars.githubusercontent.com/u/207302178?s=64&v=4) * ![Image 9: @pinax-network](https://avatars.githubusercontent.com/u/101574642?s=64&v=4) + 107](https://github.com/streamingfast/substreams-solana/network/dependents)

## [Contributors 7](https://github.com/streamingfast/substreams-solana/graphs/contributors)

*   
*   
*   
*   
*   
*   
*   

## Languages

*   [Rust 94.9%](https://github.com/streamingfast/substreams-solana/search?l=rust)
*   [Shell 5.1%](https://github.com/streamingfast/substreams-solana/search?l=shell)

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

## gh:substreams-solana-readme

# Substreams Solana

Substreams development kit for Solana chains, contains Rust Firehose Block model and helpers

## Usage

* `Cargo.toml`:

```toml
[package]
name = "my-package"
version = "0.1.0"

[lib]
crate-type = ["cdylib"]

[dependencies]
substreams-solana = "0.13"
```

### Protobuf Extern paths

If you have other protobuf objects that refer to the `sf.solana.type.v1` types, like the [Solana Substreams Foundational Modules](https://github.com/streamingfast/substreams-foundational-modules/tree/develop/solana-common) you must inform the Protobuf code generator to generate `subtreams_solana::pb::sf::solana::type::v1` for messages pointing to `sf.solana.type.v1`.

Add or modify the `buf.gen.yaml` file so that it has an `extern_path=...` option defined like this:

```yaml
version: v1
plugins:
- plugin: buf.build/community/neoeinstein-prost:v0.2.2 # check compatibility with your 'prost' crate
  out: ./src/pb
  opt:
    - file_descriptor_set=false
    - extern_path=.sf.solana.type.v1=::substreams_solana::pb::sf::solana::type::v1

- plugin: buf.build/community/neoeinstein-prost-crate:v0.3.1 # check compatibility with your 'prost' crate
  out: ./src/pb
  opt:
    - no_features
```

When you run `substreams protogen` or `buf generate proto`, it will generate links to `substreams-solana` library enabling you to leverage all helpers added by the library to Solana types.

## Development

We manually keep in sync the rendered Rust Firehose Block models with the actual Protocol Buffer definitions file found in [sf-solana](https://github.com/streamingfast/sf-solana/tree/develop/proto) and we commit them to Git.

This means changes to Protobuf files must be manually re-generated and commit, see below for how to do it.

### Regenerate Rust Firehose Block from Protobuf

```
./gen.sh
```

## Community

Need any help? Reach out!

* [StreamingFast Discord](https://discord.gg/jZwqxJAvRs)
* [The Graph Discord](https://discord.gg/vtvv7FP)

## License

[Apache 2.0](LICENSE)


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

## gh:firehose-solana

# GitHub - streamingfast/firehose-solana · GitHub

[Skip to content](https://github.com/streamingfast/firehose-solana#start-of-content)
## Navigation Menu

Toggle navigation

[](https://github.com/)

[Sign in](https://github.com/login?return_to=https%3A%2F%2Fgithub.com%2Fstreamingfast%2Ffirehose-solana)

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

[Sign in](https://github.com/login?return_to=https%3A%2F%2Fgithub.com%2Fstreamingfast%2Ffirehose-solana)

[Sign up](https://github.com/signup?ref_cta=Sign+up&ref_loc=header+logged+out&ref_page=%2F%3Cuser-name%3E%2F%3Crepo-name%3E&source=header-repo&source_repo=streamingfast%2Ffirehose-solana)

Appearance settings

Resetting focus

You signed in with another tab or window. [Reload](https://github.com/streamingfast/firehose-solana) to refresh your session.You signed out in another tab or window. [Reload](https://github.com/streamingfast/firehose-solana) to refresh your session.You switched accounts on another tab or window. [Reload](https://github.com/streamingfast/firehose-solana) to refresh your session.Dismiss alert

{{ message }}

[streamingfast](https://github.com/streamingfast)/**[firehose-solana](https://github.com/streamingfast/firehose-solana)**Public

*   [Notifications](https://github.com/login?return_to=%2Fstreamingfast%2Ffirehose-solana)You must be signed in to change notification settings
*   [Fork 6](https://github.com/login?return_to=%2Fstreamingfast%2Ffirehose-solana)
*   [Star 24](https://github.com/login?return_to=%2Fstreamingfast%2Ffirehose-solana) 

*   [Code](https://github.com/streamingfast/firehose-solana)
*   [Issues 1](https://github.com/streamingfast/firehose-solana/issues)
*   [Pull requests 0](https://github.com/streamingfast/firehose-solana/pulls)
*   [Actions](https://github.com/streamingfast/firehose-solana/actions)
*   [Projects](https://github.com/streamingfast/firehose-solana/projects)
*   [Security and quality 0](https://github.com/streamingfast/firehose-solana/security)
*   [Insights](https://github.com/streamingfast/firehose-solana/pulse)

Additional navigation options

*   [Code](https://github.com/streamingfast/firehose-solana)
*   [Issues](https://github.com/streamingfast/firehose-solana/issues)
*   [Pull requests](https://github.com/streamingfast/firehose-solana/pulls)
*   [Actions](https://github.com/streamingfast/firehose-solana/actions)
*   [Projects](https://github.com/streamingfast/firehose-solana/projects)
*   [Security and quality](https://github.com/streamingfast/firehose-solana/security)
*   [Insights](https://github.com/streamingfast/firehose-solana/pulse)

[](https://github.com/streamingfast/firehose-solana)

# streamingfast/firehose-solana

develop

[**16**Branches](https://github.com/streamingfast/firehose-solana/branches)[**22**Tags](https://github.com/streamingfast/firehose-solana/tags)

[](https://github.com/streamingfast/firehose-solana/branches)[](https://github.com/streamingfast/firehose-solana/tags)

Go to file

Code

Open more actions menu

## Folders and files

| Name | Name | Last commit message | Last commit date |
| --- | --- | --- | --- |
| ## Latest commit [billettc](https://github.com/streamingfast/firehose-solana/commits?author=billettc) [fix parent slot mapping to account for specific cases](https://github.com/streamingfast/firehose-solana/commit/a46c62642f08e2c42beb7185bd74c08aad4c4493) success Apr 14, 2026 [a46c626](https://github.com/streamingfast/firehose-solana/commit/a46c62642f08e2c42beb7185bd74c08aad4c4493)·Apr 14, 2026 ## History [945 Commits](https://github.com/streamingfast/firehose-solana/commits/develop/) Open commit details [](https://github.com/streamingfast/firehose-solana/commits/develop/)945 Commits |
| [.github/workflows](https://github.com/streamingfast/firehose-solana/tree/develop/.github/workflows "This path skips through empty directories") | [.github/workflows](https://github.com/streamingfast/firehose-solana/tree/develop/.github/workflows "This path skips through empty directories") | [Update docker.yml](https://github.com/streamingfast/firehose-solana/commit/d70261da70d47e671b8a949c47c9d152feb83576 "Update docker.yml") | May 30, 2025 |
| [block/fetcher](https://github.com/streamingfast/firehose-solana/tree/develop/block/fetcher "This path skips through empty directories") | [block/fetcher](https://github.com/streamingfast/firehose-solana/tree/develop/block/fetcher "This path skips through empty directories") | [fix parent slot mapping to account for specific cases](https://github.com/streamingfast/firehose-solana/commit/a46c62642f08e2c42beb7185bd74c08aad4c4493 "fix parent slot mapping to account for specific cases") | Apr 14, 2026 |
| [cmd/firesol](https://github.com/streamingfast/firehose-solana/tree/develop/cmd/firesol "This path skips through empty directories") | [cmd/firesol](https://github.com/streamingfast/firehose-solana/tree/develop/cmd/firesol "This path skips through empty directories") | [fix too verbose](https://github.com/streamingfast/firehose-solana/commit/2ca7a82fbd8bfa6ec7e6decc8111c166407c4165 "fix too verbose") | Feb 9, 2026 |
| [devel](https://github.com/streamingfast/firehose-solana/tree/develop/devel "devel") | [devel](https://github.com/streamingfast/firehose-solana/tree/develop/devel "devel") | [New block fetcher (](https://github.com/streamingfast/firehose-solana/commit/1ba253e20f113974586e7337998dc3921992a9a2 "New block fetcher (#70) New block fetcher")[#70](https://github.com/streamingfast/firehose-solana/pull/70)[)](https://github.com/streamingfast/firehose-solana/commit/1ba253e20f113974586e7337998dc3921992a9a2 "New block fetcher (#70) New block fetcher") | Feb 7, 2024 |
| [pb](https://github.com/streamingfast/firehose-solana/tree/develop/pb "pb") | [pb](https://github.com/streamingfast/firehose-solana/tree/develop/pb "pb") | [add cost_units to transactionStatusMeta](https://github.com/streamingfast/firehose-solana/commit/665a24ec2172a398ae4fdff16de7520ca938d43c "add cost_units to transactionStatusMeta") | Jan 30, 2026 |
| [proto](https://github.com/streamingfast/firehose-solana/tree/develop/proto "proto") | [proto](https://github.com/streamingfast/firehose-solana/tree/develop/proto "proto") | [add cost_units to transactionStatusMeta](https://github.com/streamingfast/firehose-solana/commit/665a24ec2172a398ae4fdff16de7520ca938d43c "add cost_units to transactionStatusMeta") | Jan 30, 2026 |
| [tools/docker](https://github.com/streamingfast/firehose-solana/tree/develop/tools/docker "This path skips through empty directories") | [tools/docker](https://github.com/streamingfast/firehose-solana/tree/develop/tools/docker "This path skips through empty directories") | [Migrate to firehose-core](https://github.com/streamingfast/firehose-solana/commit/8dd3b72fc9aef0409f15d1d6f2dcc314c01e86c9 "Migrate to firehose-core firehose-solana has been migrated to use firehose-core (https://github.com/streamingfast/firehose-core)") | Aug 1, 2023 |
| [.gitignore](https://github.com/streamingfast/firehose-solana/blob/develop/.gitignore ".gitignore") | [.gitignore](https://github.com/streamingfast/firehose-solana/blob/develop/.gitignore ".gitignore") | [fix too verbose](https://github.com/streamingfast/firehose-solana/commit/2ca7a82fbd8bfa6ec7e6decc8111c166407c4165 "fix too verbose") | Feb 9, 2026 |
| [.sfreleaser](https://github.com/streamingfast/firehose-solana/blob/develop/.sfreleaser ".sfreleaser") | [.sfreleaser](https://github.com/streamingfast/firehose-solana/blob/develop/.sfreleaser ".sfreleaser") | [Streamlining some release files](https://github.com/streamingfast/firehose-solana/commit/489d1abf4085515f4673766bfd8305b1f40d675a "Streamlining some release files") | Jan 7, 2026 |
| [CHANGELOG.md](https://github.com/streamingfast/firehose-solana/blob/develop/CHANGELOG.md "CHANGELOG.md") | [CHANGELOG.md](https://github.com/streamingfast/firehose-solana/blob/develop/CHANGELOG.md "CHANGELOG.md") | [bump changelog](https://github.com/streamingfast/firehose-solana/commit/2eeb06a8d7cd86ec6dedb4cd1dbb81911d566e2f "bump changelog") | Feb 2, 2026 |
| [Dockerfile](https://github.com/streamingfast/firehose-solana/blob/develop/Dockerfile "Dockerfile") | [Dockerfile](https://github.com/streamingfast/firehose-solana/blob/develop/Dockerfile "Dockerfile") | [Preparing release v1.2.0](https://github.com/streamingfast/firehose-solana/commit/207df8062c0d25e7de1372f3d7c3e8f5c40a408f "Preparing release v1.2.0") | Jan 7, 2026 |
| [LICENSE](https://github.com/streamingfast/firehose-solana/blob/develop/LICENSE "LICENSE") | [LICENSE](https://github.com/streamingfast/firehose-solana/blob/develop/LICENSE "LICENSE") | [Migrated to StreamingFast](https://github.com/streamingfast/firehose-solana/commit/5af3de315b073ec0ed5a75540ed30d8e7a3cb37b "Migrated to StreamingFast") | Aug 11, 2021 |
| [README.md](https://github.com/streamingfast/firehose-solana/blob/develop/README.md "README.md") | [README.md](https://github.com/streamingfast/firehose-solana/blob/develop/README.md "README.md") | [Fix header image path](https://github.com/streamingfast/firehose-solana/commit/1d777d672b2a7d76af0d7ae41fd30fcc198a5dfa "Fix header image path Image was broken") | Nov 2, 2022 |
| [go.mod](https://github.com/streamingfast/firehose-solana/blob/develop/go.mod "go.mod") | [go.mod](https://github.com/streamingfast/firehose-solana/blob/develop/go.mod "go.mod") | [add cost_units to transactionStatusMeta](https://github.com/streamingfast/firehose-solana/commit/665a24ec2172a398ae4fdff16de7520ca938d43c "add cost_units to transactionStatusMeta") | Jan 30, 2026 |
| [go.sum](https://github.com/streamingfast/firehose-solana/blob/develop/go.sum "go.sum") | [go.sum](https://github.com/streamingfast/firehose-solana/blob/develop/go.sum "go.sum") | [add cost_units to transactionStatusMeta](https://github.com/streamingfast/firehose-solana/commit/665a24ec2172a398ae4fdff16de7520ca938d43c "add cost_units to transactionStatusMeta") | Jan 30, 2026 |
| [substreams.yaml](https://github.com/streamingfast/firehose-solana/blob/develop/substreams.yaml "substreams.yaml") | [substreams.yaml](https://github.com/streamingfast/firehose-solana/blob/develop/substreams.yaml "substreams.yaml") | [bump substreams.yaml version to produce solana-v0.1.5.spkg in last re…](https://github.com/streamingfast/firehose-solana/commit/8f068114e85a2d6002687034e7ba64814cf09079 "bump substreams.yaml version to produce solana-v0.1.5.spkg in last release") | Jan 30, 2026 |
| View all files |

## Repository files navigation

*   [README](https://github.com/streamingfast/firehose-solana#)
*   [Apache-2.0 license](https://github.com/streamingfast/firehose-solana#)



# Firehose for Solana

[](https://github.com/streamingfast/firehose-solana#firehose-for-solana)



# Usage

[](https://github.com/streamingfast/firehose-solana#usage)

## Contributing

[](https://github.com/streamingfast/firehose-solana#contributing)

**Issues and PR in this repo related strictly to the Solana on StreamingFast.**

Report any protocol-specific issues in their [respective repositories](https://github.com/streamingfast/streamingfast#protocols)

**Please first refer to the general [StreamingFast contribution guide](https://github.com/streamingfast/streamingfast/blob/master/CONTRIBUTING.md)**, if you wish to contribute to this code base.

This codebase uses unit tests extensively, please write and run tests.

## License

[](https://github.com/streamingfast/firehose-solana#license)

[Apache 2.0](https://github.com/streamingfast/firehose-solana/blob/develop/LICENSE)

## About

 No description, website, or topics provided. 

### Resources

[Readme](https://github.com/streamingfast/firehose-solana#readme-ov-file)

### License

[Apache-2.0 license](https://github.com/streamingfast/firehose-solana#Apache-2.0-1-ov-file)

### Uh oh!

There was an error while loading. [Please reload this page](https://github.com/streamingfast/firehose-solana).

[Activity](https://github.com/streamingfast/firehose-solana/activity)

[Custom properties](https://github.com/streamingfast/firehose-solana/custom-properties)

### Stars

[**24** stars](https://github.com/streamingfast/firehose-solana/stargazers)

### Watchers

[**4** watching](https://github.com/streamingfast/firehose-solana/watchers)

### Forks

[**6** forks](https://github.com/streamingfast/firehose-solana/forks)

[Report repository](https://github.com/contact/report-content?content_url=https%3A%2F%2Fgithub.com%2Fstreamingfast%2Ffirehose-solana&report=streamingfast+%28user%29)

## [Releases 22](https://github.com/streamingfast/firehose-solana/releases)

[v1.3.1 Latest Feb 2, 2026](https://github.com/streamingfast/firehose-solana/releases/tag/v1.3.1)

[+ 21 releases](https://github.com/streamingfast/firehose-solana/releases)

## [Packages 1](https://github.com/orgs/streamingfast/packages?repo_name=firehose-solana)

*   [firehose-solana](https://github.com/orgs/streamingfast/packages/container/package/firehose-solana)

## [Contributors 12](https://github.com/streamingfast/firehose-solana/graphs/contributors)

*   
*   
*   
*   
*   
*   
*   
*   
*   
*   
*   
*   

## Languages

*   [Go 85.6%](https://github.com/streamingfast/firehose-solana/search?l=go)
*   [Shell 12.7%](https://github.com/streamingfast/firehose-solana/search?l=shell)
*   [Dockerfile 1.2%](https://github.com/streamingfast/firehose-solana/search?l=dockerfile)
*   [jq 0.5%](https://github.com/streamingfast/firehose-solana/search?l=jq)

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

## gh:firehose-solana-proto

syntax = "proto3";

package sf.solana.type.v1;

import "google/protobuf/timestamp.proto";

option go_package = "github.com/streamingfast/firehose-solana/pb/sf/solana/type/v1;pbsol";

// This Block is backwards compatible with solana.storage.ConfirmedBlock.ConfirmedBlock from
// the Solana Labs repositories.
message Block {
  string previous_blockhash = 1;
  string blockhash = 2;
  uint64 parent_slot = 3;
  repeated ConfirmedTransaction transactions = 4;
  repeated Reward rewards = 5;
  UnixTimestamp block_time = 6;
  BlockHeight block_height = 7;

  // StreamingFast additions
  uint64 slot = 20;
}

message ConfirmedTransaction {
  Transaction transaction = 1;
  TransactionStatusMeta meta = 2;
}

message Transaction {
  repeated bytes signatures = 1;
  Message message = 2;
}

message Message {
  MessageHeader header = 1;
  repeated bytes account_keys = 2;
  bytes recent_blockhash = 3;
  // Top-level instructions
  // T instructions (?)
  repeated CompiledInstruction instructions = 4;
  bool versioned = 5;
  repeated MessageAddressTableLookup address_table_lookups = 6;
}

message MessageHeader {
  uint32 num_required_signatures = 1;
  uint32 num_readonly_signed_accounts = 2;
  uint32 num_readonly_unsigned_accounts = 3;
}

message MessageAddressTableLookup {
  bytes account_key = 1;
  bytes writable_indexes = 2;
  bytes readonly_indexes = 3;
}

message TransactionStatusMeta {
  TransactionError err = 1;
  uint64 fee = 2;
  repeated uint64 pre_balances = 3;
  repeated uint64 post_balances = 4;
  // InnerInstructions are instructions made to external programs as part of the transaction.
  //
  // Count == len(I)
  repeated InnerInstructions inner_instructions = 5;
  //    bool inner_instructions_none = 10;
  repeated string log_messages = 6;
  //    bool log_messages_none = 11;
  repeated TokenBalance pre_token_balances = 7;
  repeated TokenBalance post_token_balances = 8;
  repeated Reward rewards = 9;
  repeated bytes loaded_writable_addresses = 12;
  repeated bytes loaded_readonly_addresses = 13;
  ReturnData return_data = 14;
  //    bool return_data_none = 15;

  // Sum of compute units consumed by all instructions.
  // Available since Solana v1.10.35 / v1.11.6.
  // Set to `None` for txs executed on earlier versions.
  optional uint64 compute_units_consumed = 16;
  optional uint64 cost_units = 17;
}

message TransactionError {
  bytes err = 1;
}

message InnerInstructions {
  uint32 index = 1;
  repeated InnerInstruction instructions = 2;
}

message InnerInstruction {
  uint32 program_id_index = 1;
  bytes accounts = 2;
  bytes data = 3;

  // Invocation stack height of an inner instruction.
  // Available since Solana v1.14.6
  // Set to `None` for txs executed on earlier versions.
  optional uint32 stack_height = 4;
}

message CompiledInstruction {
  uint32 program_id_index = 1;
  bytes accounts = 2;
  bytes data = 3;
}

message TokenBalance {
  uint32 account_index = 1;
  string mint = 2;
  UiTokenAmount ui_token_amount = 3;
  string owner = 4;
  string program_id = 5;
}

message UiTokenAmount {
  double ui_amount = 1;
  uint32 decimals = 2;
  string amount = 3;
  string ui_amount_string = 4;
}

message ReturnData {
  bytes program_id = 1;
  bytes data = 2;
}

enum RewardType {
  Unspecified = 0;
  Fee = 1;
  Rent = 2;
  Staking = 3;
  Voting = 4;
}

message Reward {
  string pubkey = 1;
  int64 lamports = 2;
  uint64 post_balance = 3;
  RewardType reward_type = 4;
  string commission = 5;
}

message Rewards {
  repeated Reward rewards = 1;
}

message UnixTimestamp {
  int64 timestamp = 1;
}

message BlockHeight {
  uint64 block_height = 1;
}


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

## sf:chains-full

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

## sf:solana-endpoints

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

## buf:solana-proto

# Docs · streamingfast/firehose-solana

[](https://buf.build/explore)

⌘ + K

[Contact us](https://buf.build/contact-us)[Sign in](https://buf.build/login?original_uri=%2Fstreamingfast%2Ffirehose-solana%2Fdocs%2Fmain%3Asf.solana.type.v1)[Sign up](https://buf.build/pricing)

Login options

[buf.build](https://buf.build/explore)/[streamingfast](https://buf.build/streamingfast)/[firehose-solana](https://buf.build/streamingfast/firehose-solana)

Copy buf.build/streamingfast/firehose-solana to clipboard

Current reference

 

main

[Docs](https://buf.build/streamingfast/firehose-solana/docs)[Code](https://buf.build/streamingfast/firehose-solana/tree)[SDKs](https://buf.build/streamingfast/firehose-solana/sdks)[Commits](https://buf.build/streamingfast/firehose-solana/commits)[Deps](https://buf.build/streamingfast/firehose-solana/deps)

[Docs](https://buf.build/streamingfast/firehose-solana/docs)[Code](https://buf.build/streamingfast/firehose-solana/tree)[SDKs](https://buf.build/streamingfast/firehose-solana/sdks)[Commits](https://buf.build/streamingfast/firehose-solana/commits)[Deps](https://buf.build/streamingfast/firehose-solana/deps)More options

Jan 30, 2026

# [firehose-solana](https://buf.build/streamingfast/firehose-solana/docs/main) / sf.solana.type.v1

[How to add package documentation](https://buf.build/docs/bsr/documentation/create-docs#package-documentation)

## Index

Messages and enums

    1.   [Account](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Account) 

    1.   [AccountBlock](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.AccountBlock) 

    1.   [Block](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Block) 

    1.   [BlockHeight](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.BlockHeight) 

    1.   [CompiledInstruction](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.CompiledInstruction) 

    1.   [ConfirmedTransaction](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.ConfirmedTransaction) 

    1.   [InnerInstruction](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.InnerInstruction) 

    1.   [InnerInstructions](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.InnerInstructions) 

    1.   [Message](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Message) 

    1.   [MessageAddressTableLookup](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.MessageAddressTableLookup) 

    1.   [MessageHeader](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.MessageHeader) 

    1.   [ReturnData](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.ReturnData) 

    1.   [Reward](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Reward) 

    1.   [Rewards](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Rewards) 

    1.   [RewardType](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.RewardType) 

    1.   [TokenBalance](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.TokenBalance) 

    1.   [Transaction](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Transaction) 

    1.   [TransactionError](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.TransactionError) 

    1.   [TransactionStatusMeta](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.TransactionStatusMeta) 

    1.   [UiTokenAmount](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.UiTokenAmount) 

    1.   [UnixTimestamp](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.UnixTimestamp) 

## Index

Messages and enums

    1.   [Account](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Account) 

    1.   [AccountBlock](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.AccountBlock) 

    1.   [Block](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Block) 

    1.   [BlockHeight](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.BlockHeight) 

    1.   [CompiledInstruction](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.CompiledInstruction) 

    1.   [ConfirmedTransaction](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.ConfirmedTransaction) 

    1.   [InnerInstruction](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.InnerInstruction) 

    1.   [InnerInstructions](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.InnerInstructions) 

    1.   [Message](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Message) 

    1.   [MessageAddressTableLookup](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.MessageAddressTableLookup) 

    1.   [MessageHeader](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.MessageHeader) 

    1.   [ReturnData](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.ReturnData) 

    1.   [Reward](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Reward) 

    1.   [Rewards](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Rewards) 

    1.   [RewardType](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.RewardType) 

    1.   [TokenBalance](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.TokenBalance) 

    1.   [Transaction](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Transaction) 

    1.   [TransactionError](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.TransactionError) 

    1.   [TransactionStatusMeta](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.TransactionStatusMeta) 

    1.   [UiTokenAmount](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.UiTokenAmount) 

    1.   [UnixTimestamp](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.UnixTimestamp) 

## Messages and enums

## Account

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Account)

[sf/solana/type/v1/account.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/account.proto#L18)Copy to clipboard

`message Account {`
`bytes address = 1;`
`bytes owner = 2;`
`bytes data = 3;`
`bool deleted = 7;`
`}`

## AccountBlock

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.AccountBlock)

[sf/solana/type/v1/account.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/account.proto#L9)Copy to clipboard

`message AccountBlock {`
`uint64 slot = 1;`
`string hash = 2;`
`uint64 parent_slot = 3;`
`string parent_hash = 4;`
`google.protobuf.Timestamp timestamp = 6;`
`repeated Account accounts = 7;`
`}`

## Block

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Block)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L11)Copy to clipboard

This Block is backwards compatible with solana.storage.ConfirmedBlock.ConfirmedBlock from the Solana Labs repositories.

`message Block {`
`string previous_blockhash = 1;`
`string blockhash = 2;`
`uint64 parent_slot = 3;`
`repeated ConfirmedTransaction transactions = 4;`
`repeated Reward rewards = 5;`
`UnixTimestamp block_time = 6;`
`BlockHeight block_height = 7;`
`// StreamingFast additions`
`uint64 slot = 20;`
`}`

## BlockHeight

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.BlockHeight)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L154)Copy to clipboard

`message BlockHeight {`
`uint64 block_height = 1;`
`}`

## CompiledInstruction

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.CompiledInstruction)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L104)Copy to clipboard

`message CompiledInstruction {`
`uint32 program_id_index = 1;`
`bytes accounts = 2;`
`bytes data = 3;`
`}`

## ConfirmedTransaction

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.ConfirmedTransaction)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L24)Copy to clipboard

`message ConfirmedTransaction {`
`Transaction transaction = 1;`
`TransactionStatusMeta meta = 2;`
`}`

## InnerInstruction

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.InnerInstruction)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L93)Copy to clipboard

`message InnerInstruction {`
`uint32 program_id_index = 1;`
`bytes accounts = 2;`
`bytes data = 3;`
`// Invocation stack height of an inner instruction.`
`// Available since Solana v1.14.6`
`// Set to `None` for txs executed on earlier versions.`
`optional uint32 stack_height = 4;`
`}`

## InnerInstructions

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.InnerInstructions)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L88)Copy to clipboard

`message InnerInstructions {`
`uint32 index = 1;`
`repeated InnerInstruction instructions = 2;`
`}`

## Message

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Message)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L34)Copy to clipboard

`message Message {`
`MessageHeader header = 1;`
`repeated bytes account_keys = 2;`
`bytes recent_blockhash = 3;`
`// Top-level instructions`
`// T instructions (?)`
`repeated CompiledInstruction instructions = 4;`
`bool versioned = 5;`
`repeated MessageAddressTableLookup address_table_lookups = 6;`
`}`

## MessageAddressTableLookup

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.MessageAddressTableLookup)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L51)Copy to clipboard

`message MessageAddressTableLookup {`
`bytes account_key = 1;`
`bytes writable_indexes = 2;`
`bytes readonly_indexes = 3;`
`}`

## MessageHeader

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.MessageHeader)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L45)Copy to clipboard

`message MessageHeader {`
`uint32 num_required_signatures = 1;`
`uint32 num_readonly_signed_accounts = 2;`
`uint32 num_readonly_unsigned_accounts = 3;`
`}`

## ReturnData

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.ReturnData)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L125)Copy to clipboard

`message ReturnData {`
`bytes program_id = 1;`
`bytes data = 2;`
`}`

## Reward

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Reward)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L138)Copy to clipboard

`message Reward {`
`string pubkey = 1;`
`int64 lamports = 2;`
`uint64 post_balance = 3;`
`RewardType reward_type = 4;`
`string commission = 5;`
`}`

## Rewards

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Rewards)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L146)Copy to clipboard

`message Rewards {`
`repeated Reward rewards = 1;`
`}`

## RewardType

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.RewardType)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L130)Copy to clipboard

`enum RewardType {`
`Unspecified = 0;`
`Fee = 1;`
`Rent = 2;`
`Staking = 3;`
`Voting = 4;`
`}`

## TokenBalance

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.TokenBalance)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L110)Copy to clipboard

`message TokenBalance {`
`uint32 account_index = 1;`
`string mint = 2;`
`UiTokenAmount ui_token_amount = 3;`
`string owner = 4;`
`string program_id = 5;`
`}`

## Transaction

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.Transaction)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L29)Copy to clipboard

`message Transaction {`
`repeated bytes signatures = 1;`
`Message message = 2;`
`}`

## TransactionError

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.TransactionError)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L84)Copy to clipboard

`message TransactionError {`
`bytes err = 1;`
`}`

## TransactionStatusMeta

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.TransactionStatusMeta)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L57)Copy to clipboard

`message TransactionStatusMeta {`
`TransactionError err = 1;`
`uint64 fee = 2;`
`repeated uint64 pre_balances = 3;`
`repeated uint64 post_balances = 4;`
`// InnerInstructions are instructions made to external programs as part of the transaction.`
`//`
`// Count == len(I)`
`repeated InnerInstructions inner_instructions = 5;`
`// bool inner_instructions_none = 10;`
`repeated string log_messages = 6;`
`// bool log_messages_none = 11;`
`repeated TokenBalance pre_token_balances = 7;`
`repeated TokenBalance post_token_balances = 8;`
`repeated Reward rewards = 9;`
`repeated bytes loaded_writable_addresses = 12;`
`repeated bytes loaded_readonly_addresses = 13;`
`ReturnData return_data = 14;`
`// Sum of compute units consumed by all instructions.`
`// Available since Solana v1.10.35 / v1.11.6.`
`// Set to `None` for txs executed on earlier versions.`
`optional uint64 compute_units_consumed = 16;`
`optional uint64 cost_units = 17;`
`}`

## UiTokenAmount

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.UiTokenAmount)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L118)Copy to clipboard

`message UiTokenAmount {`
`double ui_amount = 1;`
`uint32 decimals = 2;`
`string amount = 3;`
`string ui_amount_string = 4;`
`}`

## UnixTimestamp

[Copy URL](https://buf.build/streamingfast/firehose-solana/docs/main%3Asf.solana.type.v1#sf.solana.type.v1.UnixTimestamp)

[sf/solana/type/v1/type.proto](https://buf.build/streamingfast/firehose-solana/file/main%3Asf/solana/type/v1/type.proto#L150)Copy to clipboard

`message UnixTimestamp {`
`int64 timestamp = 1;`
`}`

[Blog](https://buf.build/blog)[Docs](https://buf.build/docs/)[Pricing](https://buf.build/pricing)[GitHub](https://github.com/bufbuild)[Careers](https://buf.build/careers)[Community](https://buf.build/b/slack)[Contact](https://buf.build/docs/contact)[Terms of Use](https://buf.build/resources/terms-of-use)[Privacy Policy](https://buf.build/resources/privacy-policy)

© 2026 Buf Technologies, Inc.

auto


---

## crates:substreams-solana

# substreams_solana - Rust

[Docs.rs](https://docs.rs/)
*   [substreams-solana-0.14.3](https://docs.rs/substreams-solana/latest/substreams_solana/# "Substreams development kit for Solana chains, contains Block model and helpers.")

    *    substreams-solana 0.14.3 
    *   [Permalink](https://docs.rs/substreams-solana/0.14.3/substreams_solana/ "Get a link to this specific version")
    *   [Docs.rs crate page](https://docs.rs/crate/substreams-solana/latest "See substreams-solana in docs.rs")
    *   [Apache-2.0](https://spdx.org/licenses/Apache-2.0)

    *   Links
    *   [Homepage](https://substreams.streamingfast.io/)
    *   [Repository](https://github.com/streamingfast/substreams-solana/tree/develop/substreams-solana)
    *   [crates.io](https://crates.io/crates/substreams-solana "See substreams-solana in crates.io")
    *   [Source](https://docs.rs/crate/substreams-solana/latest/source/ "Browse source of substreams-solana-0.14.3")

    *   Owners
    *   [sduchesneau](https://crates.io/users/sduchesneau)
    *   [maoueh](https://crates.io/users/maoueh)
    *   [jubeless](https://crates.io/users/jubeless)
    *   [Eduard-Voiculescu](https://crates.io/users/Eduard-Voiculescu)
    *   [billettc](https://crates.io/users/billettc)
    *   [ArnaudBger](https://crates.io/users/ArnaudBger)

    *   Dependencies
    *   
        *   [anyhow ^1.0.72 _normal_](https://docs.rs/anyhow/%5E1.0.72/)
        *   [num_enum ^0.7.0 _normal_](https://docs.rs/num_enum/%5E0.7.0/)
        *   [substreams ^0.6 _normal_](https://docs.rs/substreams/%5E0.6/)
        *   [substreams-solana-core ^0.14.3 _normal_](https://docs.rs/substreams-solana-core/%5E0.14.3/)
        *   [substreams-solana-macro ^0.14.3 _normal_](https://docs.rs/substreams-solana-macro/%5E0.14.3/)

    *   Versions
    *    

    *   [**100%** of the crate is documented](https://docs.rs/crate/substreams-solana/latest)

*   [Platform](https://docs.rs/substreams-solana/latest/substreams_solana/#)
    *   [aarch64-apple-darwin](https://docs.rs/crate/substreams-solana/latest/target-redirect/aarch64-apple-darwin/substreams_solana/)
    *   [aarch64-unknown-linux-gnu](https://docs.rs/crate/substreams-solana/latest/target-redirect/aarch64-unknown-linux-gnu/substreams_solana/)
    *   [i686-pc-windows-msvc](https://docs.rs/crate/substreams-solana/latest/target-redirect/i686-pc-windows-msvc/substreams_solana/)
    *   [x86_64-pc-windows-msvc](https://docs.rs/crate/substreams-solana/latest/target-redirect/x86_64-pc-windows-msvc/substreams_solana/)
    *   [x86_64-unknown-linux-gnu](https://docs.rs/crate/substreams-solana/latest/target-redirect/substreams_solana/)

*   [Feature flags](https://docs.rs/crate/substreams-solana/latest/features "Browse available feature flags of substreams-solana-0.14.3")

*   [docs.rs](https://docs.rs/substreams-solana/latest/substreams_solana/#)
    *   [About docs.rs](https://docs.rs/about)
    *   [Badges](https://docs.rs/about/badges)
    *   [Builds](https://docs.rs/about/builds)
    *   [Metadata](https://docs.rs/about/metadata)
    *   [Shorthand URLs](https://docs.rs/about/redirections)
    *   [Download](https://docs.rs/about/download)
    *   [Rustdoc JSON](https://docs.rs/about/rustdoc-json)
    *   [Build queue](https://docs.rs/releases/queue)
    *   [Privacy policy](https://foundation.rust-lang.org/policies/privacy-policy/#docs.rs)

*   [Rust](https://docs.rs/substreams-solana/latest/substreams_solana/#)
    *   [Rust website](https://www.rust-lang.org/)
    *   [The Book](https://doc.rust-lang.org/book/)
    *   [Standard Library API Reference](https://doc.rust-lang.org/std/)
    *   [Rust by Example](https://doc.rust-lang.org/rust-by-example/)
    *   [The Cargo Guide](https://doc.rust-lang.org/cargo/guide/)
    *   [Clippy Documentation](https://doc.rust-lang.org/nightly/clippy)

[Skip to main content](https://docs.rs/substreams-solana/latest/substreams_solana/#main-content)

[Settings](https://docs.rs/substreams-solana/latest/settings.html)

[Help](https://docs.rs/substreams-solana/latest/help.html)

## [Crate substreams_solana](https://docs.rs/substreams-solana/latest/substreams_solana/#)

## [substreams_ solana](https://docs.rs/substreams-solana/latest/substreams_solana/index.html)0.14.3

*   [All Items](https://docs.rs/substreams-solana/latest/substreams_solana/all.html)

### [Sections](https://docs.rs/substreams-solana/latest/substreams_solana/#)

*   [Substreams Solana Library](https://docs.rs/substreams-solana/latest/substreams_solana/#substreams-solana-library "Substreams Solana Library")
    *   [Block, Transaction and Instruction Views & Helpers](https://docs.rs/substreams-solana/latest/substreams_solana/#block-transaction-and-instruction-views--helpers "Block, Transaction and Instruction Views & Helpers")

### [Crate Items](https://docs.rs/substreams-solana/latest/substreams_solana/#modules)

*   [Modules](https://docs.rs/substreams-solana/latest/substreams_solana/#modules "Modules")
*   [Macros](https://docs.rs/substreams-solana/latest/substreams_solana/#macros "Macros")
*   [Structs](https://docs.rs/substreams-solana/latest/substreams_solana/#structs "Structs")
*   [Traits](https://docs.rs/substreams-solana/latest/substreams_solana/#traits "Traits")

### Crates

*   [substreams_solana](https://docs.rs/substreams-solana/latest/substreams_solana/index.html)

[](https://docs.rs/substreams-solana/latest/substreams_solana/all.html "show sidebar")

# Crate substreams_ solana Copy item path

[Source](https://docs.rs/substreams-solana/latest/src/substreams_solana/lib.rs.html#1-38)

[Search](https://docs.rs/substreams-solana/latest/substreams_solana/?search=)

[Settings](https://docs.rs/substreams-solana/latest/settings.html)

[Help](https://docs.rs/substreams-solana/latest/help.html)

Summary

Expand description

## [§](https://docs.rs/substreams-solana/latest/substreams_solana/#substreams-solana-library)Substreams Solana Library

This library provides the Substreams Solana generated Protobuf bindings. As well as a bunch of helpers that exists to make it easier to work with the generated Protobuf bindings.

Below you will find information about the most important types, helpers and traits that are provided by this library.

#### [§](https://docs.rs/substreams-solana/latest/substreams_solana/#block-transaction-and-instruction-views--helpers)Block, Transaction and Instruction Views & Helpers

We provide the following helpers to deal with Solana block and transaction:

*   [Block::transactions](https://docs.rs/substreams-solana/latest/substreams_solana/pb/sf/solana/type/v1/struct.Block.html#method.transactions "method substreams_solana::pb::sf::solana::type::v1::Block::transactions") returns an iterator over successful transactions of a block. The iterator element is a reference to [ConfirmedTransaction](https://docs.rs/substreams-solana/latest/substreams_solana/pb/sf/solana/type/v1/struct.ConfirmedTransaction.html "struct substreams_solana::pb::sf::solana::type::v1::ConfirmedTransaction").

*   [Block::transactions_owned](https://docs.rs/substreams-solana/latest/substreams_solana/pb/sf/solana/type/v1/struct.Block.html#method.transactions_owned "method substreams_solana::pb::sf::solana::type::v1::Block::transactions_owned") returns an owned iterator over successful transactions of a block. The iterator element is a owned [ConfirmedTransaction](https://docs.rs/substreams-solana/latest/substreams_solana/pb/sf/solana/type/v1/struct.ConfirmedTransaction.html "struct substreams_solana::pb::sf::solana::type::v1::ConfirmedTransaction").

*   [Transaction::id](https://docs.rs/substreams-solana/latest/substreams_solana/pb/sf/solana/type/v1/struct.Transaction.html#method.id "method substreams_solana::pb::sf::solana::type::v1::Transaction::id") returns the transaction’s id (first signature) as a base58 encoded string.

*   [Transaction::hash](https://docs.rs/substreams-solana/latest/substreams_solana/pb/sf/solana/type/v1/struct.Transaction.html#method.hash "method substreams_solana::pb::sf::solana::type::v1::Transaction::hash") returns the transaction’s hash (first signature) as byte array.

*   [ConfirmedTransaction::id](https://docs.rs/substreams-solana/latest/substreams_solana/pb/sf/solana/type/v1/struct.ConfirmedTransaction.html#method.id "method substreams_solana::pb::sf::solana::type::v1::ConfirmedTransaction::id") returns the transaction’s id (first signature) as a base58 encoded string.

*   [ConfirmedTransaction::hash](https://docs.rs/substreams-solana/latest/substreams_solana/pb/sf/solana/type/v1/struct.ConfirmedTransaction.html#method.hash "method substreams_solana::pb::sf::solana::type::v1::ConfirmedTransaction::hash") returns the transaction’s hash (first signature) as byte array.

*   [ConfirmedTransaction::walk_instructions](https://docs.rs/substreams-solana/latest/substreams_solana/pb/sf/solana/type/v1/struct.ConfirmedTransaction.html#method.walk_instructions "method substreams_solana::pb::sf::solana::type::v1::ConfirmedTransaction::walk_instructions") returns an iterator over all instructions, including inner instructions, of a transaction. The iterator element is a view over the instruction, has resolved accounts and provides access to the transaction, compiled instruction of the transaction. It make it much easier to walk the whole instruction tree of a transaction. Refer to the method documentation for more information about it.

## Modules[§](https://docs.rs/substreams-solana/latest/substreams_solana/#modules)

[base58](https://docs.rs/substreams-solana/latest/substreams_solana/base58/index.html "mod substreams_solana::base58")Helpers to deal with base58 encoding and decoding.[block_ view](https://docs.rs/substreams-solana/latest/substreams_solana/block_view/index.html "mod substreams_solana::block_view")Helpers to deal with block sources.[pb](https://docs.rs/substreams-solana/latest/substreams_solana/pb/index.html "mod substreams_solana::pb")
## Macros[§](https://docs.rs/substreams-solana/latest/substreams_solana/#macros)

[b58](https://docs.rs/substreams-solana/latest/substreams_solana/macro.b58.html "macro substreams_solana::b58")Macro for converting sequence of string literals containing base58 encoded data into an array of bytes.
## Structs[§](https://docs.rs/substreams-solana/latest/substreams_solana/#structs)

[Address](https://docs.rs/substreams-solana/latest/substreams_solana/struct.Address.html "struct substreams_solana::Address")A wrapper around a byte array that represents a Solana address. It provides a way to convert the address to a base58 encoded string.
## Traits[§](https://docs.rs/substreams-solana/latest/substreams_solana/#traits)

[Instruction](https://docs.rs/substreams-solana/latest/substreams_solana/trait.Instruction.html "trait substreams_solana::Instruction")Instruction trait to be implemented by all instructions. The trait enables you to work on a generic instruction type instead of working with either [CompiledInstruction](https://docs.rs/substreams-solana/latest/substreams_solana/pb/sf/solana/type/v1/struct.CompiledInstruction.html "struct substreams_solana::pb::sf::solana::type::v1::CompiledInstruction") or [InnerInstruction](https://docs.rs/substreams-solana/latest/substreams_solana/pb/sf/solana/type/v1/struct.InnerInstruction.html "struct substreams_solana::pb::sf::solana::type::v1::InnerInstruction") model.
