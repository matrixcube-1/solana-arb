# Substreams Package Registry — Solana Packages

> Source: https://substreams.dev/

> Packages: solana-common v0.4.0 · solana-explorer v0.2.0 · solana-accounts-foundational v0.1.1

> Date: 22 Avril 2026

---



---

# solana-common v0.4.0

**Source**: https://substreams.dev/packages/solana-common/v0.4.0

# Substreams | Package solana-common v0.4.0 by StreamingFast

- [x] 

*   [Home](https://substreams.dev/)
*   [Packages](https://substreams.dev/packages)
*   [Pricing](https://thegraph.market/)
*   [Docs](https://docs.substreams.dev/)



*   [Home](https://substreams.dev/)
*   [Packages](https://substreams.dev/packages)
*   [Pricing](https://thegraph.market/)
*   [Docs](https://docs.substreams.dev/)

[Sign in](https://substreams.dev/auth/login)

![Image 2: The Graph logo](https://substreams.dev/static/images/TheGraph_logo.svg)Apps 
*   [![Image 3: Subgraph Studio logo](https://substreams.dev/static/images/subgraph.svg) Subgraph Studio](https://thegraph.com/studio/)
*   [![Image 4: Graph Explorer logo](https://substreams.dev/static/images/graph-explorer.svg) Graph Explorer](https://thegraph.com/explorer)
*   [![Image 5: Substreams logo](https://substreams.dev/static/images/substreams.svg) Substreams.dev](https://substreams.dev/)
*   [![Image 6: The Graph Market logo](https://substreams.dev/static/images/thegraph-market.svg) The Graph Market](https://thegraph.market/)

### How to publish

To publish a new package to the registry, install `substreams` on your computer and run:

`substreams publish`

![Image 7: Package Logo](https://substreams.dev/dynimages/038d7ad8aee938b8ca00abc10bc911a22681e52a.png)

solana_common

solana_common@v0.4.0 Copied!Copied!

v0.4.0 (Latest) 

*   [v0.4.0 (Latest)](https://substreams.dev/packages/solana-common/v0.4.0 "v0.4.0")
*   [v0.3.3](https://substreams.dev/packages/solana-common/v0.3.3 "v0.3.3")
*   [v0.3.2](https://substreams.dev/packages/solana-common/v0.3.2 "v0.3.2")
*   [v0.3.1](https://substreams.dev/packages/solana-common/v0.3.1 "v0.3.1")
*   [v0.3.0](https://substreams.dev/packages/solana-common/v0.3.0 "v0.3.0")
*   [v0.2.0](https://substreams.dev/packages/solana-common/v0.2.0 "v0.2.0")

###### ![Image 8: Github's logo](https://substreams.dev/static/images/github.svg) Repository

[streamingfast/substreams-foundational-modules/solana/common](https://github.com/streamingfast/substreams-foundational-modules/solana/common "streamingfast/substreams-foundational-modules/solana/common")

###### Total Downloads

3666731

###### Published

2 months ago

###### Network

[![Image 9: solana](https://substreams.dev/static/images/chains/solana.png)solana](https://substreams.dev/packages?network=solana "solana")

###### Publisher

[StreamingFast](https://substreams.dev/packages?organization=StreamingFast "StreamingFast")

###### ![Image 10: Github's logo](https://substreams.dev/static/images/github.svg) Repository

[streamingfast/substreams-foundational-modules/solana/common](https://github.com/streamingfast/substreams-foundational-modules/solana/common "streamingfast/substreams-foundational-modules/solana/common")

###### Total Downloads

3666731

###### Published

2 months ago

###### Network

[![Image 11: solana](https://substreams.dev/static/images/chains/solana.png)solana](https://substreams.dev/packages?network=solana "solana")

###### Publisher

[StreamingFast](https://substreams.dev/packages?organization=StreamingFast "StreamingFast")

 Docs

[README](https://substreams.dev/packages/solana-common/v0.4.0#README "README")

[Documentation](https://substreams.dev/packages/solana-common/v0.4.0#Documentation "Documentation")

[Summary](https://substreams.dev/packages/solana-common/v0.4.0#Summary "Go to Summary section")

[![Image 12: Maps icon](https://substreams.dev/static/icons/map.svg) Maps](https://substreams.dev/packages/solana-common/v0.4.0#maps "Go to Maps section")

[blocks_without_votes](https://substreams.dev/packages/solana-common/v0.4.0#blocks_without_votes "blocks_without_votes")

[transactions_by_programid_without_votes](https://substreams.dev/packages/solana-common/v0.4.0#transactions_by_programid_without_votes "transactions_by_programid_without_votes")

[transactions_by_programid_and_account_without_votes](https://substreams.dev/packages/solana-common/v0.4.0#transactions_by_programid_and_account_without_votes "transactions_by_programid_and_account_without_votes")

[![Image 13: Block Indexes icon](https://substreams.dev/static/icons/blockindex.svg) Block Indexes](https://substreams.dev/packages/solana-common/v0.4.0#blockIndexs "Go to Block Indexes section")

[program_ids_without_votes](https://substreams.dev/packages/solana-common/v0.4.0#program_ids_without_votes "program_ids_without_votes")

[program_ids_and_accounts_without_votes](https://substreams.dev/packages/solana-common/v0.4.0#program_ids_and_accounts_without_votes "program_ids_and_accounts_without_votes")

#### Readme

# Solana Common Modules

The **Solana Common Modules** Substreams contains a set of modules that allow you to easily retrieve basic information from the Solana blockchain, such as transactions or instructions.

The `substreams.yaml` file defines all the different modules available, and also provides you with documentation about the usage of every module.

# What's new ?

## v0.4.0

*   Added the new field 'costUnits' under transactionsStatusMeta, added a bit after block `363312000`
*   Requires reprocessing all blocks to get this new field (no 'use:' field in this release)
*   Minor performance improvements (~5%)

# Using this module to speed up a substreams

## Using the full "solana block" object (simplest if changing an existing substreams)

In your substreams.yaml,

1.   Import this .spkg:

```
imports:
  sol: https://spkg.io/streamingfast/solana-common-v0.4.0.spkg
```

1.   Replace any `source: sf.solana.type.v1.Block` input with `map: sol:blocks_without_votes` (you will be getting the same protobuf object, but with some vote-related transactions already pruned)

2.   Add block filtering to your "entry modules" (any module reading blocks or transactions before emitting your custom types):

If you know the instruction `program ID` of all transactions that you want, use the `program_ids_without_votes` index like this:

```
blockFilter:
      module: sol:program_ids_without_votes
      query:
        string: "program:4vMsoUT2BWatFweudnQM1xedRLfJgJ7hswhcpz4xgBTy || program:Gnt27xtC473ZT2Mw5u8wZ68Z3gULkSTb5DuxJy7eJotD"
```

If you also need to get transactions based on the instruction's `accounts`, use the (bigger) index like this:

```
blockFilter:
      module: sol:program_ids_and_accounts_without_votes
      query:
        string: "program:4vMsoUT2BWatFweudnQM1xedRLfJgJ7hswhcpz4xgBTy || account:Gnt27xtC473ZT2Mw5u8wZ68Z3gULkSTb5DuxJy7eJotD"
```

## Using the new 'transactions' object (simplest if writing a new substreams)

In your substreams.yaml,

1.   Import this .spkg:

```
imports:
  sol: https://spkg.io/streamingfast/solana-common-v0.4.0.spkg
```

1.   Set one of `transactions_by_programid_without_votes` or `transactions_by_programid_and_account_without_votes` (along with `source: sf.substreams.v1.Clock` if you need slot number/ID/timestamp) as your module input, ex:

```
- name: my_cool_module
    kind: map
    inputs:
      - source: sf.substreams.v1.Clock
      - map: sol:transactions_by_programid_without_votes
```

1.   Set the "block filter string" on the `sol:transactions_by_programid_without_votes` or `transactions_by_programid_and_account_without_votes` module to match the data that you want to be fed to your module:

```
params:
  sol:transactions_by_programid_without_votes: "program:4vMsoUT2BWatFweudnQM1xedRLfJgJ7hswhcpz4xgBTy"
  sol:transactions_by_programid_and_account_without_votes: "program:4vMsoUT2BWatFweudnQM1xedRLfJgJ7hswhcpz4xgBTy || (account:Gnt27xtC473ZT2Mw5u8wZ68Z3gULkSTb5DuxJy7eJotD && program:FsJ3A3u2vn5cTVofAjvy6y5kwABJAqYWpe4975bi2epH)"
```

1.   Run `substreams protogen` against your substreams.yaml to create the rust bindings of the protobuf definition inside the substreams. (If you are using the `substreams-solana` rust crate, follow the instructions to write a `buf.gen.yaml` that will bind things correctly: [https://github.com/streamingfast/substreams-solana](https://github.com/streamingfast/substreams-solana), )

## Modules

### `blocks_without_votes` (map)

*   This module is a mapper that provides drop-in replacement of the raw solana blocks, but uses 25% of its storage by pruning all the "Vote Transactions" (i.e. transactions containg `Vote111111111111111111111111111111111111111` instructions) from the 'transactions' array.

### `program_ids_without_votes` (index)

*   This module is an index that allows you to efficiently retrieve instructions based on the program ID. Example keys: `program:TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA`, `program:4vMsoUT2BWatFweudnQM1xedRLfJgJ7hswhcpz4xgBTy`

Use it to only get blocks that contain instructions matching the programID/accounts that you need, ex:

```
- name: my_module
    ...
    blockFilter:
      module: program_ids_without_votes
      query:
        string: (program:4vMsoUT2BWatFweudnQM1xedRLfJgJ7hswhcpz4xgBTy || program:TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA)
```

### `program_ids_and_accounts_without_votes` (index)

*   This module is an index that allows you to efficiently retrieve instructions based on the program ID and/or accounts. Example keys: `account:Gnt27xtC473ZT2Mw5u8wZ68Z3gULkSTb5DuxJy7eJotD`, `program:TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA`

Use it to only get blocks that contain instructions matching the programID/accounts that you need, ex:

```
- name: my_module
    ...
    blockFilter:
      module: program_ids_and_accounts_without_votes
      query:
        string: (account:Gnt27xtC473ZT2Mw5u8wZ68Z3gULkSTb5DuxJy7eJotD && program:TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA)
```

### `transactions_by_programid_without_votes` (map)

*   This modules uses the `program_ids_without_votes` index to only process blocks that contain matching instructions.
*   Furthermore, it filters out all the transactions that do not contain a matching instruction, so your module can be run only on data that is meaningful to you.
*   Set the query string by using params (ref: [https://substreams.streamingfast.io/documentation/develop/parameterized-modules](https://substreams.streamingfast.io/documentation/develop/parameterized-modules))

### `transactions_by_programid_and_account_without_votes` (map)

*   This modules uses the `program_ids_and_accounts_without_votes` index to only process blocks that contain matching instructions.
*   Furthermore, it filters out all the transactions that do not contain a matching instruction, so your module can be run only on data that is meaningful to you.
*   Set the query string by using params (ref: [https://substreams.streamingfast.io/documentation/develop/parameterized-modules](https://substreams.streamingfast.io/documentation/develop/parameterized-modules))

#### Documentation

[map blocks_without_votes](https://substreams.dev/packages/solana-common/v0.4.0#blocks_without_votes "map blocks_without_votes")

[map transactions_by_programid_without_votes](https://substreams.dev/packages/solana-common/v0.4.0#transactions_by_programid_without_votes "map transactions_by_programid_without_votes")

[map transactions_by_programid_and_account_without_votes](https://substreams.dev/packages/solana-common/v0.4.0#transactions_by_programid_and_account_without_votes "map transactions_by_programid_and_account_without_votes")

[blockIndex program_ids_without_votes](https://substreams.dev/packages/solana-common/v0.4.0#program_ids_without_votes "blockIndex program_ids_without_votes")

[blockIndex program_ids_and_accounts_without_votes](https://substreams.dev/packages/solana-common/v0.4.0#program_ids_and_accounts_without_votes "blockIndex program_ids_and_accounts_without_votes")

#### Modules

![Image 14: Maps icon](https://substreams.dev/static/icons/map.svg)

Maps

### map

blocks_without_votes

21d352415dfa0a192ed065d22b71fbe72881408b

map blocks_without_votes (

block[sf.solana.type.v1.Block](https://substreams.dev/packages/solana-common/v0.4.0# "sf.solana.type.v1.Block")

) ->[sf.solana.type.v1.Block](https://substreams.dev/packages/solana-common/v0.4.0# "sf.solana.type.v1.Block")

`blocks_without_votes` allows you to consume a full Solana Block without Vote instructions (`Vote111111111111111111111111111111111111111`). If you consume it on HISTORICAL data (+1000 blocks from HEAD), you will be reading from the StreamingFast cache, thus saving costs on the amount of TB read.

`substreams gui solana-common@v0.4.0 blocks_without_votes`Copied!

### map

transactions_by_programid_without_votes

c3f64266c7b1f57503d45031fd1482720558d2e7

map transactions_by_programid_without_votes (

paramsstring

[blocks_without_votes](https://substreams.dev/packages/solana-common/v0.4.0#blocks_without_votes "blocks_without_votes")[sf.solana.type.v1.Block](https://substreams.dev/packages/solana-common/v0.4.0# "sf.solana.type.v1.Block")

) ->[sf.substreams.solana.v1.Transactions](https://substreams.dev/packages/solana-common/v0.4.0# "sf.substreams.solana.v1.Transactions")

**Default param :**program:4vMsoUT2BWatFweudnQM1xedRLfJgJ7hswhcpz4xgBTy

`substreams gui solana-common@v0.4.0 transactions_by_programid_without_votes`Copied!

### map

transactions_by_programid_and_account_without_votes

261149f3cc3af4f04bca6aab6d7289d642f32ce7

map transactions_by_programid_and_account_without_votes (

paramsstring

[blocks_without_votes](https://substreams.dev/packages/solana-common/v0.4.0#blocks_without_votes "blocks_without_votes")[sf.solana.type.v1.Block](https://substreams.dev/packages/solana-common/v0.4.0# "sf.solana.type.v1.Block")

) ->[sf.substreams.solana.v1.Transactions](https://substreams.dev/packages/solana-common/v0.4.0# "sf.substreams.solana.v1.Transactions")

**Default param :**program:4vMsoUT2BWatFweudnQM1xedRLfJgJ7hswhcpz4xgBTy || (account:Gnt27xtC473ZT2Mw5u8wZ68Z3gULkSTb5DuxJy7eJotD && program:FsJ3A3u2vn5cTVofAjvy6y5kwABJAqYWpe4975bi2epH)

`substreams gui solana-common@v0.4.0 transactions_by_programid_and_account_without_votes`Copied!

![Image 15: Block Indexes icon](https://substreams.dev/static/icons/blockindex.svg)

Block Indexes

### blockIndex

program_ids_without_votes

f91d7a44eb2f917bc64ef33277a5aba1da8b8a80

blockIndex program_ids_without_votes (

[blocks_without_votes](https://substreams.dev/packages/solana-common/v0.4.0#blocks_without_votes "blocks_without_votes")[sf.solana.type.v1.Block](https://substreams.dev/packages/solana-common/v0.4.0# "sf.solana.type.v1.Block")

) ->[sf.substreams.index.v1.Keys](https://substreams.dev/packages/solana-common/v0.4.0# "sf.substreams.index.v1.Keys")

`program_ids_without_votes` creates a _cache_ to efficiently retrieve instructions based on the program ID. For example, the following sets keys for the Token program:

*   program:TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA

`substreams gui solana-common@v0.4.0 program_ids_without_votes`Copied!

### blockIndex

program_ids_and_accounts_without_votes

e3ecf716484626dcbd582c87e553e5db39c85466

blockIndex program_ids_and_accounts_without_votes (

[blocks_without_votes](https://substreams.dev/packages/solana-common/v0.4.0#blocks_without_votes "blocks_without_votes")[sf.solana.type.v1.Block](https://substreams.dev/packages/solana-common/v0.4.0# "sf.solana.type.v1.Block")

) ->[sf.substreams.index.v1.Keys](https://substreams.dev/packages/solana-common/v0.4.0# "sf.substreams.index.v1.Keys")

`substreams gui solana-common@v0.4.0 program_ids_and_accounts_without_votes`Copied!

- [x] 

![Image 16: Protobuf](https://substreams.dev/static/images/protobuf_icon.png)
## Protobuf Docs Explorer

sf.solana.type.v1

Show all

google.protobuf

sf.substreams

sf.substreams.v1

sf.substreams.index.v1

sf.substreams.rpc.v2

sf.substreams.sink.service.v1

sf.substreams.solana.v1

[Back to package list](https://substreams.dev/packages/solana-common/v0.4.0#)

google.protobuf

message

FileDescriptorSet

message

FileDescriptorProto

message

DescriptorProto

message

ExtensionRangeOptions

message

FieldDescriptorProto

message

OneofDescriptorProto

message

EnumDescriptorProto

message

EnumValueDescriptorProto

message

ServiceDescriptorProto

message

MethodDescriptorProto

message

FileOptions

message

MessageOptions

message

FieldOptions

message

OneofOptions

message

EnumOptions

message

EnumValueOptions

message

ServiceOptions

message

MethodOptions

message

UninterpretedOption

message

SourceCodeInfo

message

GeneratedCodeInfo

message

Any

message

Timestamp

[Back to package list](https://substreams.dev/packages/solana-common/v0.4.0#)

sf.substreams

message

FieldOptions

[Back to package list](https://substreams.dev/packages/solana-common/v0.4.0#)

sf.substreams.v1

message

Modules

message

Binary

message

Module

message

Package

message

NetworkParams

message

PackageMetadata

message

ModuleMetadata

message

Clock

message

BlockRef

[Back to package list](https://substreams.dev/packages/solana-common/v0.4.0#)

sf.substreams.index.v1

message

Keys

[Back to package list](https://substreams.dev/packages/solana-common/v0.4.0#)

sf.substreams.rpc.v2

message

Request

message

Response

message

BlockUndoSignal

message

BlockScopedData

message

SessionInit

message

InitialSnapshotComplete

message

InitialSnapshotData

message

MapModuleOutput

message

StoreModuleOutput

message

OutputDebugInfo

message

ModulesProgress

message

ProcessedBytes

message

Error

message

Job

message

Stage

message

ModuleStats

message

ExternalCallMetric

message

StoreDelta

message

BlockRange

[Back to package list](https://substreams.dev/packages/solana-common/v0.4.0#)

sf.substreams.sink.service.v1

message

DeployRequest

message

Parameter

message

DeployResponse

message

UpdateRequest

message

UpdateResponse

message

InfoRequest

message

InfoResponse

message

SinkProgress

message

PackageInfo

message

ListRequest

message

ListResponse

message

DeploymentWithStatus

message

RemoveRequest

message

RemoveResponse

message

PauseRequest

message

PauseResponse

message

StopRequest

message

StopResponse

message

ResumeRequest

message

ResumeResponse

enum

DeploymentStatus

[Back to package list](https://substreams.dev/packages/solana-common/v0.4.0#)

sf.solana.type.v1

message

AccountBlock

message

Account

message

Block

message

ConfirmedTransaction

message

Transaction

message

Message

message

MessageHeader

message

MessageAddressTableLookup

message

TransactionStatusMeta

message

TransactionError

message

InnerInstructions

message

InnerInstruction

message

CompiledInstruction

message

TokenBalance

message

UiTokenAmount

message

ReturnData

message

Reward

message

Rewards

message

UnixTimestamp

message

BlockHeight

enum

RewardType

[Back to package list](https://substreams.dev/packages/solana-common/v0.4.0#)

sf.substreams.solana.v1

message

Transactions

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

message Request{

optional int64

start_block_num

= 1;

optional string

start_cursor

= 2;

optional uint64

stop_block_num

= 3;

optional bool

final_blocks_only

= 4;

optional bool

production_mode

= 5;

optional string

output_module

= 6;

optional.sf.substreams.v1.Modules

modules

= 7;

repeated string

debug_initial_store_snapshot_for_modules

= 10;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// Encapsulates information about the original source file from which a FileDescriptorProto was generated. 

message SourceCodeInfo{

repeated SourceCodeInfo.Location

location

= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Modules{

repeated Module

modules

= 1;

repeated Binary

binaries

= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message ResumeRequest{

optional string

deployment_id

= 1;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message ConfirmedTransaction{

optional Transaction

transaction

= 1;

optional TransactionStatusMeta

meta

= 2;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Transaction{

repeated bytes

signatures

= 1;

optional Message

message

= 2;

}

[Back to sf.substreams.solana.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Transactions{

repeated.sf.solana.type.v1.ConfirmedTransaction

transactions

= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// Describes a value within an enum. 

message EnumValueDescriptorProto{

optional string

name

= 1;

optional int32

number

= 2;

optional EnumValueOptions

options

= 3;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

// StoreModuleOutput are produced for store modules in development mode. It is not possible to retrieve store models in production, with parallelization enabled. If you need the deltas directly, write a pass through mapper module that will get them down to you. 

message StoreModuleOutput{

optional string

name

= 1;

repeated StoreDelta

debug_store_deltas

= 2;

optional OutputDebugInfo

debug_info

= 10;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

message BlockRange{

optional uint64

start_block

= 2;

optional uint64

end_block

= 3;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Account{

optional bytes

address

= 1;

optional bytes

owner

= 2;

optional bytes

data

= 3;

optional bool

deleted

= 7;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message PauseRequest{

optional string

deployment_id

= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Input{

oneof input{

optional Module.Input.Source

source

= 1;

optional Module.Input.Map

map

= 2;

optional Module.Input.Store

store

= 3;

optional Module.Input.Params

params

= 4;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message TransactionStatusMeta{

optional TransactionError

err

= 1;

optional uint64

fee

= 2;

repeated uint64

pre_balances

= 3;

repeated uint64

post_balances

= 4;

repeated InnerInstructions

inner_instructions

= 5;

repeated string

log_messages

= 6;

repeated TokenBalance

pre_token_balances

= 7;

repeated TokenBalance

post_token_balances

= 8;

repeated Reward

rewards

= 9;

repeated bytes

loaded_writable_addresses

= 12;

repeated bytes loaded_readonly_addresses= 13;

optional ReturnData return_data= 14;

oneof _compute_units_consumed{

optional uint64 compute_units_consumed= 16;

}

oneof _cost_units{

optional uint64 cost_units= 17;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message CompiledInstruction{

optional uint32

program_id_index

= 1;

optional bytes

accounts

= 2;

optional bytes

data

= 3;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message UnixTimestamp{

optional int64

timestamp

= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Params{

optional string

value

= 1;

}

[Back to sf.substreams.index.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Keys{

repeated string

keys

= 1;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message ServicesEntry{

optional string key= 1;

optional string value= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message ListResponse{

repeated DeploymentWithStatus

deployments

= 1;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message ResumeResponse{

optional DeploymentStatus

previous_status

= 1;

optional DeploymentStatus

new_status

= 2;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message AccountBlock{

optional uint64

slot

= 1;

optional string

hash

= 2;

optional uint64

parent_slot

= 3;

optional string

parent_hash

= 4;

optional.google.protobuf.Timestamp

timestamp

= 6;

repeated Account

accounts

= 7;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// Describes an enum type. 

message EnumDescriptorProto{

optional string

name

= 1;

repeated EnumValueDescriptorProto

value

= 2;

optional EnumOptions

options

= 3;

repeated EnumDescriptorProto.EnumReservedRange

reserved_range

= 4;

repeated string

reserved_name

= 5;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message ReturnData{

optional bytes

program_id

= 1;

optional bytes

data

= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

message EnumValueOptions{

optional bool

deprecated

= 1;

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// A message representing a option the parser does not recognize. This only appears in options protos created by the compiler::Parser class. DescriptorPool resolves these when building Descriptor objects. Therefore, options protos in descriptor objects (e.g. returned by Descriptor::options(), or produced by Descriptor::CopyTo()) will never have UninterpretedOptions in them. 

message UninterpretedOption{

repeated UninterpretedOption.NamePart

name

= 2;

optional string

identifier_value

= 3;

optional uint64

positive_int_value

= 4;

optional int64

negative_int_value

= 5;

optional double

double_value

= 6;

optional bytes

string_value

= 7;

optional string

aggregate_value

= 8;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message SinkProgress{

optional uint64

last_processed_block

= 1;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message RemoveResponse{

optional DeploymentStatus

previous_status

= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// Describes a message type. 

message DescriptorProto{

optional string

name

= 1;

repeated FieldDescriptorProto

field

= 2;

repeated FieldDescriptorProto

extension

= 6;

repeated DescriptorProto

nested_type

= 3;

repeated EnumDescriptorProto

enum_type

= 4;

repeated DescriptorProto.ExtensionRange

extension_range

= 5;

repeated OneofDescriptorProto

oneof_decl

= 8;

optional MessageOptions

options

= 7;

repeated DescriptorProto.ReservedRange

reserved_range

= 9;

repeated string

reserved_name

= 10;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message ServicesEntry{

optional string key= 1;

optional string value= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message InfoRequest{

optional string

deployment_id

= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

message ExtensionRangeOptions{

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Map{

optional string

module_name

= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// Describes a field within a message. 

message FieldDescriptorProto{

optional string

name

= 1;

optional int32

number

= 3;

optional FieldDescriptorProto.Label

label

= 4;

optional FieldDescriptorProto.Type

type

= 5;

optional string

type_name

= 6;

optional string

extendee

= 2;

optional string

default_value

= 7;

optional int32

oneof_index

= 9;

optional string

json_name

= 10;

optional FieldOptions

options

= 8;

optional bool proto3_optional= 17;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// Describes a service. 

message ServiceDescriptorProto{

optional string

name

= 1;

repeated MethodDescriptorProto

method

= 2;

optional ServiceOptions

options

= 3;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message BlockFilter{

optional string

module

= 1;

oneof query{

optional string

query_string

= 2;

optional Module.QueryFromParams

query_from_params

= 3;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message ListRequest{

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// `Any` contains an arbitrary serialized protocol buffer message along with a URL that describes the type of the serialized message. Protobuf library provides support to pack/unpack Any values in the form of utility functions or additional generated methods of the Any type. Example 1: Pack and unpack a message in C++. Foo foo = ...; Any any; any.PackFrom(foo); ... if (any.UnpackTo(&foo)) { ... } Example 2: Pack and unpack a message in Java. Foo foo = ...; Any any = Any.pack(foo); ... if (any.is(Foo.class)) { foo = any.unpack(Foo.class); } Example 3: Pack and unpack a message in Python. foo = Foo(...) any = Any() any.Pack(foo) ... if any.Is(Foo.DESCRIPTOR): any.Unpack(foo) ... Example 4: Pack and unpack a message in Go foo := &pb.Foo{...} any, err := anypb.New(foo) if err != nil { ... } ... foo := &pb.Foo{} if err := any.UnmarshalTo(foo); err != nil { ... } The pack methods provided by protobuf library will by default use 'type.googleapis.com/full.type.name' as the type URL and the unpack methods only use the fully qualified type name after the last '/' in the type URL, for example "foo.bar.com/x/y.z" will yield type name "y.z". JSON The JSON representation of an `Any` value uses the regular representation of the deserialized, embedded message, with an additional field `@type` which contains the type URL. Example: package google.profile; message Person { string first_name = 1; string last_name = 2; } { "@type": "type.googleapis.com/google.profile.Person", "firstName": <string>, "lastName": <string> } If the embedded message type is well-known and has a custom JSON representation, that representation will be embedded adding a field `value` which holds the custom JSON in addition to the `@type` field. Example (for message [google.protobuf.Duration][]): { "@type": "type.googleapis.com/google.protobuf.Duration", "value": "1.212s" } 

message Any{

optional string

type_url

= 1;

optional bytes

value

= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

message Stage{

repeated string

modules

= 1;

repeated BlockRange

completed_ranges

= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message ServicesEntry{

optional string key= 1;

optional string value= 2;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message TransactionError{

optional bytes

err

= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

// Clock is a pointer to a block with added timestamp 

message Clock{

optional string

id

= 1;

optional uint64

number

= 2;

optional.google.protobuf.Timestamp

timestamp

= 3;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

message MessageOptions{

optional bool

message_set_wire_format

= 1;

optional bool

no_standard_descriptor_accessor

= 2;

optional bool

deprecated

= 3;

optional bool

map_entry

= 7;

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to sf.substreams](https://substreams.dev/packages/solana-common/v0.4.0#)

message FieldOptions{

optional bool

load_from_file

= 1;

optional bool

zip_from_folder

= 2;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Source{

optional string

type

= 1;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

// BlockUndoSignal informs you that every bit of data with a block number above 'last_valid_block' has been reverted on-chain. Delete that data and restart from 'last_valid_cursor' 

message BlockUndoSignal{

optional.sf.substreams.v1.BlockRef

last_valid_block

= 1;

optional string

last_valid_cursor

= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

message FileOptions{

optional string

java_package

= 1;

optional string

java_outer_classname

= 8;

optional bool

java_multiple_files

= 10;

optional bool

java_generate_equals_and_hash

= 20;

optional bool

java_string_check_utf8

= 27;

optional FileOptions.OptimizeMode

optimize_for

= 9;

optional string

go_package

= 11;

optional bool

cc_generic_services

= 16;

optional bool

java_generic_services

= 17;

optional bool

py_generic_services

= 18;

optional bool php_generic_services= 42;

optional bool deprecated= 23;

optional bool cc_enable_arenas= 31;

optional string objc_class_prefix= 36;

optional string csharp_namespace= 37;

optional string swift_prefix= 39;

optional string php_class_prefix= 40;

optional string php_namespace= 41;

optional string php_metadata_namespace= 44;

optional string ruby_package= 45;

repeated UninterpretedOption uninterpreted_option= 999;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

message Response{

oneof message{

optional SessionInit

session

= 1;

optional ModulesProgress

progress

= 2;

optional BlockScopedData

block_scoped_data

= 3;

optional BlockUndoSignal

block_undo_signal

= 4;

optional Error

fatal_error

= 5;

optional InitialSnapshotData

debug_snapshot_data

= 10;

optional InitialSnapshotComplete

debug_snapshot_complete

= 11;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

// ModuleStats gathers metrics and statistics from each module, running on tier1 or tier2 All the 'count' and 'time_ms' values may include duplicate for each stage going over that module 

message ModuleStats{

optional string

name

= 1;

optional uint64

total_processed_block_count

= 2;

optional uint64

total_processing_time_ms

= 3;

repeated ExternalCallMetric

external_call_metrics

= 4;

optional uint64

total_store_operation_time_ms

= 5;

optional uint64

total_store_read_count

= 6;

optional uint64

total_store_write_count

= 10;

optional uint64

total_store_deleteprefix_count

= 11;

optional uint64

store_size_bytes

= 12;

optional uint64

total_store_merging_time_ms

= 13;

optional bool store_currently_merging= 14;

optional uint64 highest_contiguous_block= 15;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

message StoreDelta{

optional StoreDelta.Operation

operation

= 1;

optional uint64

ordinal

= 2;

optional string

key

= 3;

optional bytes

old_value

= 4;

optional bytes

new_value

= 5;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message DeployResponse{

optional DeploymentStatus

status

= 1;

optional string

deployment_id

= 2;

repeated DeployResponse.ServicesEntry

services

= 3;

optional string

reason

= 4;

optional string

motd

= 5;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message UpdateRequest{

optional.sf.substreams.v1.Package

substreams_package

= 1;

optional string

deployment_id

= 2;

optional bool

reset

= 3;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message BlockHeight{

optional uint64

block_height

= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// Describes a oneof. 

message OneofDescriptorProto{

optional string

name

= 1;

optional OneofOptions

options

= 2;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message PackageMetadata{

optional string

version

= 1;

optional string

url

= 2;

optional string

name

= 3;

optional string

doc

= 4;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message PackageInfo{

optional string

name

= 1;

optional string

version

= 2;

optional string

output_module_name

= 3;

optional string

output_module_hash

= 4;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message StopResponse{

optional DeploymentStatus

previous_status

= 1;

optional DeploymentStatus

new_status

= 2;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message TokenBalance{

optional uint32

account_index

= 1;

optional string

mint

= 2;

optional UiTokenAmount

ui_token_amount

= 3;

optional string

owner

= 4;

optional string

program_id

= 5;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// Describes a complete .proto file. 

message FileDescriptorProto{

optional string

name

= 1;

optional string

package

= 2;

repeated string

dependency

= 3;

repeated int32

public_dependency

= 10;

repeated int32

weak_dependency

= 11;

repeated DescriptorProto

message_type

= 4;

repeated EnumDescriptorProto

enum_type

= 5;

repeated ServiceDescriptorProto

service

= 6;

repeated FieldDescriptorProto

extension

= 7;

optional FileOptions

options

= 8;

optional SourceCodeInfo source_code_info= 9;

optional string syntax= 12;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// Range of reserved numeric values. Reserved values may not be used by entries in the same enum. Reserved ranges may not overlap. Note that this is distinct from DescriptorProto.ReservedRange in that it is inclusive such that it can appropriately represent the entire int32 domain. 

message EnumReservedRange{

optional int32

start

= 1;

optional int32

end

= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

message Annotation{

repeated int32

path

= 1;

optional string

source_file

= 2;

optional int32

begin

= 3;

optional int32

end

= 4;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message NetworksEntry{

optional string key= 1;

optional NetworkParams value= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

message Error{

optional string

module

= 1;

optional string

reason

= 2;

repeated string

logs

= 3;

optional bool

logs_truncated

= 4;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Parameter{

optional string

key

= 1;

optional string

value

= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// The name of the uninterpreted option. Each string represents a segment in a dot-separated name. is_extension is true iff a segment represents an extension (denoted with parentheses in options specs in .proto files). E.g.,{ ["foo", false], ["bar.baz", true], ["moo", false] } represents "foo.(bar.baz).moo". 

message NamePart{

required string

name_part

= 1;

required bool

is_extension

= 2;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Package{

repeated.google.protobuf.FileDescriptorProto

proto_files

= 1;

optional uint64

version

= 5;

optional Modules

modules

= 6;

repeated ModuleMetadata

module_meta

= 7;

repeated PackageMetadata

package_meta

= 8;

optional string

network

= 9;

optional.google.protobuf.Any

sink_config

= 10;

optional string

sink_module

= 11;

optional bytes

image

= 12;

repeated Package.NetworksEntry

networks

= 13;

repeated Package.BlockFiltersEntry block_filters= 14;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message ParamsEntry{

optional string key= 1;

optional string value= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message DeployRequest{

optional.sf.substreams.v1.Package

substreams_package

= 1;

optional bool

development_mode

= 2;

repeated Parameter

parameters

= 3;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message UpdateResponse{

optional DeploymentStatus

status

= 1;

repeated UpdateResponse.ServicesEntry

services

= 2;

optional string

reason

= 3;

optional string

motd

= 4;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message MessageHeader{

optional uint32

num_required_signatures

= 1;

optional uint32

num_readonly_signed_accounts

= 2;

optional uint32

num_readonly_unsigned_accounts

= 3;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Rewards{

repeated Reward

rewards

= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message BlockFiltersEntry{

optional string key= 1;

optional string value= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message RemoveRequest{

optional string

deployment_id

= 1;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message UiTokenAmount{

optional double

ui_amount

= 1;

optional uint32

decimals

= 2;

optional string

amount

= 3;

optional string

ui_amount_string

= 4;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

// BlockRef is a pointer to a block to which we don't know the timestamp 

message BlockRef{

optional string

id

= 1;

optional uint64

number

= 2;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Store{

optional string

module_name

= 1;

optional Module.Input.Store.Mode

mode

= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

message OutputDebugInfo{

repeated string

logs

= 1;

optional bool

logs_truncated

= 2;

optional bool

cached

= 3;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

message ProcessedBytes{

optional uint64

total_bytes_read

= 1;

optional uint64

total_bytes_written

= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

message ExternalCallMetric{

optional string

name

= 1;

optional uint64

count

= 2;

optional uint64

time_ms

= 3;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

message EnumOptions{

optional bool

allow_alias

= 2;

optional bool

deprecated

= 3;

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message InfoResponse{

optional DeploymentStatus

status

= 1;

repeated InfoResponse.ServicesEntry

services

= 2;

optional string

reason

= 3;

optional PackageInfo

package_info

= 4;

optional SinkProgress

progress

= 5;

optional string

motd

= 6;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message StopRequest{

optional string

deployment_id

= 1;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Message{

optional MessageHeader

header

= 1;

repeated bytes

account_keys

= 2;

optional bytes

recent_blockhash

= 3;

repeated CompiledInstruction

instructions

= 4;

optional bool

versioned

= 5;

repeated MessageAddressTableLookup

address_table_lookups

= 6;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message InnerInstruction{

optional uint32

program_id_index

= 1;

optional bytes

accounts

= 2;

optional bytes

data

= 3;

oneof _stack_height{

optional uint32

stack_height

= 4;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// The protocol compiler can output a FileDescriptorSet containing the .proto files it parses. 

message FileDescriptorSet{

repeated FileDescriptorProto

file

= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message QueryFromParams{

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message InitialBlocksEntry{

optional string key= 1;

optional uint64 value= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

// ModulesProgress is a message that is sent every 500ms 

message ModulesProgress{

repeated Job

running_jobs

= 2;

repeated ModuleStats

modules_stats

= 3;

repeated Stage

stages

= 4;

optional ProcessedBytes

processed_bytes

= 5;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// Range of reserved tag numbers. Reserved tag numbers may not be used by fields or extension ranges in the same message. Reserved ranges may not overlap. 

message ReservedRange{

optional int32

start

= 1;

optional int32

end

= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

message OneofOptions{

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message MessageAddressTableLookup{

optional bytes

account_key

= 1;

optional bytes

writable_indexes

= 2;

optional bytes

readonly_indexes

= 3;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// Describes a method of a service. 

message MethodDescriptorProto{

optional string

name

= 1;

optional string

input_type

= 2;

optional string

output_type

= 3;

optional MethodOptions

options

= 4;

optional bool

client_streaming

= 5;

optional bool

server_streaming

= 6;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

message Job{

optional uint32

stage

= 1;

optional uint64

start_block

= 2;

optional uint64

stop_block

= 3;

optional uint64

processed_blocks

= 4;

optional uint64

duration_ms

= 5;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Module{

optional string

name

= 1;

oneof kind{

optional Module.KindMap

kind_map

= 2;

optional Module.KindStore

kind_store

= 3;

optional Module.KindBlockIndex

kind_block_index

= 10;

}

optional uint32

binary_index

= 4;

optional string

binary_entrypoint

= 5;

repeated Module.Input

inputs

= 6;

optional Module.Output

output

= 7;

optional uint64

initial_block

= 8;

optional Module.BlockFilter

block_filter

= 9;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Output{

optional string

type

= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message NetworkParams{

repeated NetworkParams.InitialBlocksEntry

initialBlocks

= 1;

repeated NetworkParams.ParamsEntry

params

= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

message SessionInit{

optional string

trace_id

= 1;

optional uint64

resolved_start_block

= 2;

optional uint64

linear_handoff_block

= 3;

optional uint64

max_parallel_workers

= 4;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// Describes the relationship between generated code and its original source file. A GeneratedCodeInfo message is associated with only one generated source file, but may contain references to different source .proto files. 

message GeneratedCodeInfo{

repeated GeneratedCodeInfo.Annotation

annotation

= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message KindMap{

optional string

output_type

= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message KindBlockIndex{

optional string

output_type

= 1;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

message MapModuleOutput{

optional string

name

= 1;

optional.google.protobuf.Any

map_output

= 2;

optional OutputDebugInfo

debug_info

= 10;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

message InitialSnapshotComplete{

optional string

cursor

= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

message MethodOptions{

optional bool

deprecated

= 33;

optional MethodOptions.IdempotencyLevel

idempotency_level

= 34;

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

message InitialSnapshotData{

optional string

module_name

= 1;

repeated StoreDelta

deltas

= 2;

optional uint64

sent_keys

= 4;

optional uint64

total_keys

= 3;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message InnerInstructions{

optional uint32

index

= 1;

repeated InnerInstruction

instructions

= 2;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message Reward{

optional string

pubkey

= 1;

optional int64

lamports

= 2;

optional uint64

post_balance

= 3;

optional RewardType

reward_type

= 4;

optional string

commission

= 5;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message KindStore{

optional Module.KindStore.UpdatePolicy

update_policy

= 1;

optional string

value_type

= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message DeploymentWithStatus{

optional string

id

= 1;

optional DeploymentStatus

status

= 2;

optional string

reason

= 3;

optional PackageInfo

package_info

= 4;

optional SinkProgress

progress

= 5;

optional string

motd

= 6;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message PauseResponse{

optional DeploymentStatus

previous_status

= 1;

optional DeploymentStatus

new_status

= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

message FieldOptions{

optional FieldOptions.CType

ctype

= 1;

optional bool

packed

= 2;

optional FieldOptions.JSType

jstype

= 6;

optional bool

lazy

= 5;

optional bool

unverified_lazy

= 15;

optional bool

deprecated

= 3;

optional bool

weak

= 10;

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

message ServiceOptions{

optional bool

deprecated

= 33;

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

// A Timestamp represents a point in time independent of any time zone or local calendar, encoded as a count of seconds and fractions of seconds at nanosecond resolution. The count is relative to an epoch at UTC midnight on January 1, 1970, in the proleptic Gregorian calendar which extends the Gregorian calendar backwards to year one. All minutes are 60 seconds long. Leap seconds are "smeared" so that no leap second table is needed for interpretation, using a [24-hour linear smear](https://developers.google.com/time/smear). The range is from 0001-01-01T00:00:00Z to 9999-12-31T23:59:59.999999999Z. By restricting to that range, we ensure that we can convert to and from [RFC 3339](https://www.ietf.org/rfc/rfc3339.txt) date strings. # Examples Example 1: Compute Timestamp from POSIX `time()`. Timestamp timestamp; timestamp.set_seconds(time(NULL)); timestamp.set_nanos(0); Example 2: Compute Timestamp from POSIX `gettimeofday()`. struct timeval tv; gettimeofday(&tv, NULL); Timestamp timestamp; timestamp.set_seconds(tv.tv_sec); timestamp.set_nanos(tv.tv_usec * 1000); Example 3: Compute Timestamp from Win32 `GetSystemTimeAsFileTime()`. FILETIME ft; GetSystemTimeAsFileTime(&ft); UINT64 ticks = (((UINT64)ft.dwHighDateTime) << 32) | ft.dwLowDateTime; // A Windows tick is 100 nanoseconds. Windows epoch 1601-01-01T00:00:00Z // is 11644473600 seconds before Unix epoch 1970-01-01T00:00:00Z. Timestamp timestamp; timestamp.set_seconds((INT64) ((ticks / 10000000) - 11644473600LL)); timestamp.set_nanos((INT32) ((ticks % 10000000) * 100)); Example 4: Compute Timestamp from Java `System.currentTimeMillis()`. long millis = System.currentTimeMillis(); Timestamp timestamp = Timestamp.newBuilder().setSeconds(millis / 1000) .setNanos((int) ((millis % 1000) * 1000000)).build(); Example 5: Compute Timestamp from Java `Instant.now()`. Instant now = Instant.now(); Timestamp timestamp = Timestamp.newBuilder().setSeconds(now.getEpochSecond()) .setNanos(now.getNano()).build(); Example 6: Compute Timestamp from current time in Python. timestamp = Timestamp() timestamp.GetCurrentTime() # JSON Mapping In JSON format, the Timestamp type is encoded as a string in the [RFC 3339](https://www.ietf.org/rfc/rfc3339.txt) format. That is, the format is "{year}-{month}-{day}T{hour}:{min}:{sec}[.{frac_sec}]Z" where {year} is always expressed using four digits while {month}, {day}, {hour}, {min}, and {sec} are zero-padded to two digits each. The fractional seconds, which can go up to 9 digits (i.e. up to 1 nanosecond resolution), are optional. The "Z" suffix indicates the timezone ("UTC"); the timezone is required. A proto3 JSON serializer should always use UTC (as indicated by "Z") when printing the Timestamp type and a proto3 JSON parser should be able to accept both UTC and other timezones (as indicated by an offset). For example, "2017-01-15T01:30:15.01Z" encodes 15.01 seconds past 01:30 UTC on January 15, 2017. In JavaScript, one can convert a Date object to this format using the standard [toISOString()](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Date/toISOString) method. In Python, a standard `datetime.datetime` object can be converted to this format using [`strftime`](https://docs.python.org/2/library/time.html#time.strftime) with the time format spec '%Y-%m-%dT%H:%M:%S.%fZ'. Likewise, in Java, one can use the Joda Time's [`ISODateTimeFormat.dateTime()`]( http://www.joda.org/joda-time/apidocs/org/joda/time/format/ISODateTimeFormat.html#dateTime%2D%2D ) to obtain a formatter capable of generating timestamps in this format. 

message Timestamp{

optional int64

seconds

= 1;

optional int32

nanos

= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

message BlockScopedData{

optional MapModuleOutput

output

= 1;

optional.sf.substreams.v1.Clock

clock

= 2;

optional string

cursor

= 3;

optional uint64

final_block_height

= 4;

repeated MapModuleOutput

debug_map_outputs

= 10;

repeated StoreModuleOutput

debug_store_outputs

= 11;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

// This Block is backwards compatible with solana.storage.ConfirmedBlock.ConfirmedBlock from the Solana Labs repositories. 

message Block{

optional string

previous_blockhash

= 1;

optional string

blockhash

= 2;

optional uint64

parent_slot

= 3;

repeated ConfirmedTransaction

transactions

= 4;

repeated Reward

rewards

= 5;

optional UnixTimestamp

block_time

= 6;

optional BlockHeight

block_height

= 7;

optional uint64

slot

= 20;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

message ExtensionRange{

optional int32

start

= 1;

optional int32

end

= 2;

optional ExtensionRangeOptions

options

= 3;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

message Location{

repeated int32

path

= 1;

repeated int32

span

= 2;

optional string

leading_comments

= 3;

optional string

trailing_comments

= 4;

repeated string

leading_detached_comments

= 6;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

// Binary represents some code compiled to its binary form. 

message Binary{

optional string

type

= 1;

optional bytes

content

= 2;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

message ModuleMetadata{

optional uint64

package_index

= 1;

optional string

doc

= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

enum

Label

LABEL_OPTIONAL= 1;

LABEL_REQUIRED= 2;

LABEL_REPEATED= 3;

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

enum

OptimizeMode

 Generated classes can be optimized for speed or code size. 

SPEED= 1;

CODE_SIZE= 2;

LITE_RUNTIME= 3;

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-common/v0.4.0#)

enum

Operation

UNSET= 0;

CREATE= 1;

UPDATE= 2;

DELETE= 3;

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

enum

RewardType

Unspecified= 0;

Fee= 1;

Rent= 2;

Staking= 3;

Voting= 4;

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

enum

CType

STRING= 0;

CORD= 1;

STRING_PIECE= 2;

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

enum

JSType

JS_NORMAL= 0;

JS_STRING= 1;

JS_NUMBER= 2;

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

enum

IdempotencyLevel

 Is this method side-effect-free (or safe in HTTP parlance), or idempotent, or neither? HTTP based RPC implementation may choose GET verb for safe methods, and PUT verb for idempotent methods instead of the default POST. 

IDEMPOTENCY_UNKNOWN= 0;

NO_SIDE_EFFECTS= 1;

IDEMPOTENT= 2;

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

enum

UpdatePolicy

UPDATE_POLICY_UNSET= 0;

UPDATE_POLICY_SET= 1;

UPDATE_POLICY_SET_IF_NOT_EXISTS= 2;

UPDATE_POLICY_ADD= 3;

UPDATE_POLICY_MIN= 4;

UPDATE_POLICY_MAX= 5;

UPDATE_POLICY_APPEND= 6;

UPDATE_POLICY_SET_SUM= 7;

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

enum

Mode

UNSET= 0;

GET= 1;

DELTAS= 2;

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-common/v0.4.0#)

enum

DeploymentStatus

UNKNOWN= 0;

RUNNING= 1;

FAILING= 2;

PAUSED= 3;

STOPPED= 4;

STARTING= 5;

PAUSING= 6;

STOPPING= 7;

REMOVING= 8;

RESUMING= 9;

[Back to google.protobuf](https://substreams.dev/packages/solana-common/v0.4.0#)

enum

Type

TYPE_DOUBLE= 1;

TYPE_FLOAT= 2;

TYPE_INT64= 3;

TYPE_UINT64= 4;

TYPE_INT32= 5;

TYPE_FIXED64= 6;

TYPE_FIXED32= 7;

TYPE_BOOL= 8;

TYPE_STRING= 9;

TYPE_GROUP= 10;

TYPE_MESSAGE= 11;

TYPE_BYTES= 12;

TYPE_UINT32= 13;

TYPE_ENUM= 14;

TYPE_SFIXED32= 15;

TYPE_SFIXED64= 16;

TYPE_SINT32= 17;

TYPE_SINT64= 18;

![Image 17: Protobuf](https://substreams.dev/static/images/protobuf_icon.png)

Protobuf Docs Explorer

 





[Home](https://substreams.dev/)[Packages](https://substreams.dev/packages)[Docs](https://docs.substreams.dev/)

© 2026 StreamingFast Platform Inc. All rights reserved.

[Privacy Policy](https://www.streamingfast.io/privacy-policy)[Terms of Service](https://www.streamingfast.io/terms-of-service)


---

# solana-explorer v0.2.0

**Source**: https://substreams.dev/packages/solana-explorer/v0.2.0

# Substreams | Package solana-explorer v0.2.0 by StreamingFast

- [x] 

*   [Home](https://substreams.dev/)
*   [Packages](https://substreams.dev/packages)
*   [Pricing](https://thegraph.market/)
*   [Docs](https://docs.substreams.dev/)



*   [Home](https://substreams.dev/)
*   [Packages](https://substreams.dev/packages)
*   [Pricing](https://thegraph.market/)
*   [Docs](https://docs.substreams.dev/)

[Sign in](https://substreams.dev/auth/login)

![Image 2: The Graph logo](https://substreams.dev/static/images/TheGraph_logo.svg)Apps 
*   [![Image 3: Subgraph Studio logo](https://substreams.dev/static/images/subgraph.svg) Subgraph Studio](https://thegraph.com/studio/)
*   [![Image 4: Graph Explorer logo](https://substreams.dev/static/images/graph-explorer.svg) Graph Explorer](https://thegraph.com/explorer)
*   [![Image 5: Substreams logo](https://substreams.dev/static/images/substreams.svg) Substreams.dev](https://substreams.dev/)
*   [![Image 6: The Graph Market logo](https://substreams.dev/static/images/thegraph-market.svg) The Graph Market](https://thegraph.market/)

### How to publish

To publish a new package to the registry, install `substreams` on your computer and run:

`substreams publish`

![Image 7: Package Logo](https://substreams.dev/dynimages/9328c83fd4530a556fb39035c158882cba3a02f0.png)

solana_explorer

solana_explorer@v0.2.0 Copied!Copied!

v0.2.0 (Latest) 

*   [v0.2.0 (Latest)](https://substreams.dev/packages/solana-explorer/v0.2.0 "v0.2.0")
*   [v0.1.0](https://substreams.dev/packages/solana-explorer/v0.1.0 "v0.1.0")

###### ![Image 8: Github's logo](https://substreams.dev/static/images/github.svg) Repository

[streamingfast/substreams-explorers/](https://github.com/streamingfast/substreams-explorers/ "streamingfast/substreams-explorers/")

###### Total Downloads

159405

###### Published

2 years ago

###### Network

[![Image 9: solana](https://substreams.dev/static/images/chains/solana.png)solana](https://substreams.dev/packages?network=solana "solana")

###### Publisher

[StreamingFast](https://substreams.dev/packages?organization=StreamingFast "StreamingFast")

###### ![Image 10: Github's logo](https://substreams.dev/static/images/github.svg) Repository

[streamingfast/substreams-explorers/](https://github.com/streamingfast/substreams-explorers/ "streamingfast/substreams-explorers/")

###### Total Downloads

159405

###### Published

2 years ago

###### Network

[![Image 11: solana](https://substreams.dev/static/images/chains/solana.png)solana](https://substreams.dev/packages?network=solana "solana")

###### Publisher

[StreamingFast](https://substreams.dev/packages?organization=StreamingFast "StreamingFast")

 Docs

[README](https://substreams.dev/packages/solana-explorer/v0.2.0#README "README")

[Documentation](https://substreams.dev/packages/solana-explorer/v0.2.0#Documentation "Documentation")

[Summary](https://substreams.dev/packages/solana-explorer/v0.2.0#Summary "Go to Summary section")

[![Image 12: Maps icon](https://substreams.dev/static/icons/map.svg) Maps](https://substreams.dev/packages/solana-explorer/v0.2.0#maps "Go to Maps section")

[map_block_full](https://substreams.dev/packages/solana-explorer/v0.2.0#map_block_full "map_block_full")

[map_block_without_votes](https://substreams.dev/packages/solana-explorer/v0.2.0#map_block_without_votes "map_block_without_votes")

[map_block_meta](https://substreams.dev/packages/solana-explorer/v0.2.0#map_block_meta "map_block_meta")

[map_filter_instructions](https://substreams.dev/packages/solana-explorer/v0.2.0#map_filter_instructions "map_filter_instructions")

[map_filter_transactions](https://substreams.dev/packages/solana-explorer/v0.2.0#map_filter_transactions "map_filter_transactions")

#### Readme

This packages holds simple modules to allow you to explore the Solana data model.

#### Documentation

[map map_block_full](https://substreams.dev/packages/solana-explorer/v0.2.0#map_block_full "map map_block_full")

[map map_block_without_votes](https://substreams.dev/packages/solana-explorer/v0.2.0#map_block_without_votes "map map_block_without_votes")

[map map_block_meta](https://substreams.dev/packages/solana-explorer/v0.2.0#map_block_meta "map map_block_meta")

[map map_filter_instructions](https://substreams.dev/packages/solana-explorer/v0.2.0#map_filter_instructions "map map_filter_instructions")

[map map_filter_transactions](https://substreams.dev/packages/solana-explorer/v0.2.0#map_filter_transactions "map map_filter_transactions")

#### Modules

![Image 13: Maps icon](https://substreams.dev/static/icons/map.svg)

Maps

### map

map_block_full

f8d6fd2dd51631bc81f8bebba34f17305556d890

map map_block_full (

block[sf.solana.type.v1.Block](https://substreams.dev/packages/solana-explorer/v0.2.0# "sf.solana.type.v1.Block")

) ->[sf.solana.type.v1.Block](https://substreams.dev/packages/solana-explorer/v0.2.0# "sf.solana.type.v1.Block")

`map_block_full` allows you to view a complete block, as received by a Substreams module

`substreams gui solana-explorer@v0.2.0 map_block_full`Copied!

### map

map_block_without_votes

589175ddad2653397b6bc382195d26082e4bfa35

map map_block_without_votes (

block[sf.solana.type.v1.Block](https://substreams.dev/packages/solana-explorer/v0.2.0# "sf.solana.type.v1.Block")

) ->[sf.solana.type.v1.Block](https://substreams.dev/packages/solana-explorer/v0.2.0# "sf.solana.type.v1.Block")

`substreams gui solana-explorer@v0.2.0 map_block_without_votes`Copied!

### map

map_block_meta

cd4112d2722c7ae307a95a722a812add57279380

map map_block_meta (

block[sf.solana.type.v1.Block](https://substreams.dev/packages/solana-explorer/v0.2.0# "sf.solana.type.v1.Block")

) ->[sol.block.v1.BlockMeta](https://substreams.dev/packages/solana-explorer/v0.2.0# "sol.block.v1.BlockMeta")

`map_block_meta` allows you to view a basic information about a block

`substreams gui solana-explorer@v0.2.0 map_block_meta`Copied!

### map

map_filter_instructions

272823cedd4409ee91a155e97cf5c302ce239fd4

map map_filter_instructions (

paramsstring

block[sf.solana.type.v1.Block](https://substreams.dev/packages/solana-explorer/v0.2.0# "sf.solana.type.v1.Block")

) ->[sol.transactions.v1.Instructions](https://substreams.dev/packages/solana-explorer/v0.2.0# "sol.transactions.v1.Instructions")

**Default param :**program_id=Stake11111111111111111111111111111111111111

`map_filter_instructions` allows you to get instructions executed by a certain `program_id`, and returns the raw Instruction data model.

`substreams gui solana-explorer@v0.2.0 map_filter_instructions`Copied!

### map

map_filter_transactions

b122b8cc651815bb7cf22ed5e95d4cf6210ed390

map map_filter_transactions (

paramsstring

block[sf.solana.type.v1.Block](https://substreams.dev/packages/solana-explorer/v0.2.0# "sf.solana.type.v1.Block")

) ->[sol.transactions.v1.Transactions](https://substreams.dev/packages/solana-explorer/v0.2.0# "sol.transactions.v1.Transactions")

**Default param :**signature=21ED2HBGuLUwgbaBb77cGwFR8MkVQfjR9KszzCb7jZkeSysJkHAVew6RaaBh3r1zTefpdq9Kf5geFp19P3nUXB3t

`map_filter_transaction` allows you to find a transaction by hash. You need to scope your search to the blocks you know you are going to find that transaction. Check with your preferred block explorer first.

`substreams gui solana-explorer@v0.2.0 map_filter_transactions`Copied!

- [x] 

![Image 14: Protobuf](https://substreams.dev/static/images/protobuf_icon.png)
## Protobuf Docs Explorer

sol.transactions.v1

sf.solana.type.v1

sol.block.v1

Show all

sf.substreams.rpc.v2

sf.substreams.sink.service.v1

google.protobuf

sf.substreams

sf.substreams.v1

[Back to package list](https://substreams.dev/packages/solana-explorer/v0.2.0#)

sf.substreams.v1

message

Modules

message

Binary

message

Module

message

Package

message

PackageMetadata

message

ModuleMetadata

message

Clock

message

BlockRef

[Back to package list](https://substreams.dev/packages/solana-explorer/v0.2.0#)

sf.substreams.rpc.v2

message

Request

message

Response

message

BlockUndoSignal

message

BlockScopedData

message

SessionInit

message

InitialSnapshotComplete

message

InitialSnapshotData

message

MapModuleOutput

message

StoreModuleOutput

message

OutputDebugInfo

message

ModulesProgress

message

ProcessedBytes

message

Error

message

Job

message

Stage

message

ModuleStats

message

ExternalCallMetric

message

StoreDelta

message

BlockRange

[Back to package list](https://substreams.dev/packages/solana-explorer/v0.2.0#)

sf.substreams.sink.service.v1

message

DeployRequest

message

DeployResponse

message

UpdateRequest

message

UpdateResponse

message

InfoRequest

message

InfoResponse

message

SinkProgress

message

PackageInfo

message

ListRequest

message

ListResponse

message

DeploymentWithStatus

message

RemoveRequest

message

RemoveResponse

message

PauseRequest

message

PauseResponse

message

StopRequest

message

StopResponse

message

ResumeRequest

message

ResumeResponse

enum

DeploymentStatus

[Back to package list](https://substreams.dev/packages/solana-explorer/v0.2.0#)

sol.block.v1

message

BlockMeta

[Back to package list](https://substreams.dev/packages/solana-explorer/v0.2.0#)

sol.transactions.v1

message

Instructions

message

Instruction

message

Transactions

message

Transaction

[Back to package list](https://substreams.dev/packages/solana-explorer/v0.2.0#)

sf.solana.type.v1

message

Block

message

ConfirmedTransaction

message

Transaction

message

Message

message

MessageHeader

message

MessageAddressTableLookup

message

TransactionStatusMeta

message

TransactionError

message

InnerInstructions

message

InnerInstruction

message

CompiledInstruction

message

TokenBalance

message

UiTokenAmount

message

ReturnData

message

Reward

message

Rewards

message

UnixTimestamp

message

BlockHeight

enum

RewardType

[Back to package list](https://substreams.dev/packages/solana-explorer/v0.2.0#)

google.protobuf

message

FileDescriptorSet

message

FileDescriptorProto

message

DescriptorProto

message

ExtensionRangeOptions

message

FieldDescriptorProto

message

OneofDescriptorProto

message

EnumDescriptorProto

message

EnumValueDescriptorProto

message

ServiceDescriptorProto

message

MethodDescriptorProto

message

FileOptions

message

MessageOptions

message

FieldOptions

message

OneofOptions

message

EnumOptions

message

EnumValueOptions

message

ServiceOptions

message

MethodOptions

message

UninterpretedOption

message

SourceCodeInfo

message

GeneratedCodeInfo

message

Any

message

Timestamp

[Back to package list](https://substreams.dev/packages/solana-explorer/v0.2.0#)

sf.substreams

message

FieldOptions

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Response{

oneof message{

optional SessionInit

session

= 1;

optional ModulesProgress

progress

= 2;

optional BlockScopedData

block_scoped_data

= 3;

optional BlockUndoSignal

block_undo_signal

= 4;

optional Error

fatal_error

= 5;

optional InitialSnapshotData

debug_snapshot_data

= 10;

optional InitialSnapshotComplete

debug_snapshot_complete

= 11;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message MapModuleOutput{

optional string

name

= 1;

optional.google.protobuf.Any

map_output

= 2;

optional OutputDebugInfo

debug_info

= 10;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message RemoveRequest{

optional string

deployment_id

= 1;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message UiTokenAmount{

optional double

ui_amount

= 1;

optional uint32

decimals

= 2;

optional string

amount

= 3;

optional string

ui_amount_string

= 4;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// Describes a field within a message. 

message FieldDescriptorProto{

optional string

name

= 1;

optional int32

number

= 3;

optional FieldDescriptorProto.Label

label

= 4;

optional FieldDescriptorProto.Type

type

= 5;

optional string

type_name

= 6;

optional string

extendee

= 2;

optional string

default_value

= 7;

optional int32

oneof_index

= 9;

optional string

json_name

= 10;

optional FieldOptions

options

= 8;

optional bool proto3_optional= 17;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message ModuleMetadata{

optional uint64

package_index

= 1;

optional string

doc

= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message ServicesEntry{

optional string key= 1;

optional string value= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message RemoveResponse{

optional DeploymentStatus

previous_status

= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// Describes a message type. 

message DescriptorProto{

optional string

name

= 1;

repeated FieldDescriptorProto

field

= 2;

repeated FieldDescriptorProto

extension

= 6;

repeated DescriptorProto

nested_type

= 3;

repeated EnumDescriptorProto

enum_type

= 4;

repeated DescriptorProto.ExtensionRange

extension_range

= 5;

repeated OneofDescriptorProto

oneof_decl

= 8;

optional MessageOptions

options

= 7;

repeated DescriptorProto.ReservedRange

reserved_range

= 9;

repeated string

reserved_name

= 10;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message InfoResponse{

optional DeploymentStatus

status

= 1;

repeated InfoResponse.ServicesEntry

services

= 2;

optional string

reason

= 3;

optional PackageInfo

package_info

= 4;

optional SinkProgress

progress

= 5;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message StopRequest{

optional string

deployment_id

= 1;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message ReturnData{

optional bytes

program_id

= 1;

optional bytes

data

= 2;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Reward{

optional string

pubkey

= 1;

optional int64

lamports

= 2;

optional uint64

post_balance

= 3;

optional RewardType

reward_type

= 4;

optional string

commission

= 5;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message BlockHeight{

optional uint64

block_height

= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// Describes a complete .proto file. 

message FileDescriptorProto{

optional string

name

= 1;

optional string

package

= 2;

repeated string

dependency

= 3;

repeated int32

public_dependency

= 10;

repeated int32

weak_dependency

= 11;

repeated DescriptorProto

message_type

= 4;

repeated EnumDescriptorProto

enum_type

= 5;

repeated ServiceDescriptorProto

service

= 6;

repeated FieldDescriptorProto

extension

= 7;

optional FileOptions

options

= 8;

optional SourceCodeInfo source_code_info= 9;

optional string syntax= 12;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// Describes a oneof. 

message OneofDescriptorProto{

optional string

name

= 1;

optional OneofOptions

options

= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// Describes a value within an enum. 

message EnumValueDescriptorProto{

optional string

name

= 1;

optional int32

number

= 2;

optional EnumValueOptions

options

= 3;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// Describes the relationship between generated code and its original source file. A GeneratedCodeInfo message is associated with only one generated source file, but may contain references to different source .proto files. 

message GeneratedCodeInfo{

repeated GeneratedCodeInfo.Annotation

annotation

= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Map{

optional string

module_name

= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Store{

optional string

module_name

= 1;

optional Module.Input.Store.Mode

mode

= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message InfoRequest{

optional string

deployment_id

= 1;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message DeploymentWithStatus{

optional string

id

= 1;

optional DeploymentStatus

status

= 2;

optional string

reason

= 3;

optional PackageInfo

package_info

= 4;

optional SinkProgress

progress

= 5;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Location{

repeated int32

path

= 1;

repeated int32

span

= 2;

optional string

leading_comments

= 3;

optional string

trailing_comments

= 4;

repeated string

leading_detached_comments

= 6;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Job{

optional uint32

stage

= 1;

optional uint64

start_block

= 2;

optional uint64

stop_block

= 3;

optional uint64

processed_blocks

= 4;

optional uint64

duration_ms

= 5;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message PauseRequest{

optional string

deployment_id

= 1;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message StopResponse{

optional DeploymentStatus

previous_status

= 1;

optional DeploymentStatus

new_status

= 2;

}

[Back to sol.transactions.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Transaction{

repeated string

signatures

= 1;

repeated Instruction

instructions

= 2;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message ConfirmedTransaction{

optional Transaction

transaction

= 1;

optional TransactionStatusMeta

meta

= 2;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Transaction{

repeated bytes

signatures

= 1;

optional Message

message

= 2;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message TransactionStatusMeta{

optional TransactionError

err

= 1;

optional uint64

fee

= 2;

repeated uint64

pre_balances

= 3;

repeated uint64

post_balances

= 4;

repeated InnerInstructions

inner_instructions

= 5;

optional bool

inner_instructions_none

= 10;

repeated string

log_messages

= 6;

optional bool

log_messages_none

= 11;

repeated TokenBalance

pre_token_balances

= 7;

repeated TokenBalance

post_token_balances

= 8;

repeated Reward rewards= 9;

repeated bytes loaded_writable_addresses= 12;

repeated bytes loaded_readonly_addresses= 13;

optional ReturnData return_data= 14;

optional bool return_data_none= 15;

oneof _compute_units_consumed{

optional uint64 compute_units_consumed= 16;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message MethodOptions{

optional bool

deprecated

= 33;

optional MethodOptions.IdempotencyLevel

idempotency_level

= 34;

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// Binary represents some code compiled to its binary form. 

message Binary{

optional string

type

= 1;

optional bytes

content

= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message SessionInit{

optional string

trace_id

= 1;

optional uint64

resolved_start_block

= 2;

optional uint64

linear_handoff_block

= 3;

optional uint64

max_parallel_workers

= 4;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message StoreDelta{

optional StoreDelta.Operation

operation

= 1;

optional uint64

ordinal

= 2;

optional string

key

= 3;

optional bytes

old_value

= 4;

optional bytes

new_value

= 5;

}

[Back to sol.block.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message BlockMeta{

optional uint64

slot

= 1;

optional string

hash

= 2;

optional string

parent_hash

= 3;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message TransactionError{

optional bytes

err

= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message ExtensionRange{

optional int32

start

= 1;

optional int32

end

= 2;

optional ExtensionRangeOptions

options

= 3;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// Describes a method of a service. 

message MethodDescriptorProto{

optional string

name

= 1;

optional string

input_type

= 2;

optional string

output_type

= 3;

optional MethodOptions

options

= 4;

optional bool

client_streaming

= 5;

optional bool

server_streaming

= 6;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message ServiceOptions{

optional bool

deprecated

= 33;

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// ModuleStats gathers metrics and statistics from each module, running on tier1 or tier2 All the 'count' and 'time_ms' values may include duplicate for each stage going over that module 

message ModuleStats{

optional string

name

= 1;

optional uint64

total_processed_block_count

= 2;

optional uint64

total_processing_time_ms

= 3;

repeated ExternalCallMetric

external_call_metrics

= 4;

optional uint64

total_store_operation_time_ms

= 5;

optional uint64

total_store_read_count

= 6;

optional uint64

total_store_write_count

= 10;

optional uint64

total_store_deleteprefix_count

= 11;

optional uint64

store_size_bytes

= 12;

optional uint64

total_store_merging_time_ms

= 13;

optional bool store_currently_merging= 14;

optional uint64 highest_contiguous_block= 15;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message ServicesEntry{

optional string key= 1;

optional string value= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message ListResponse{

repeated DeploymentWithStatus

deployments

= 1;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message ResumeResponse{

optional DeploymentStatus

previous_status

= 1;

optional DeploymentStatus

new_status

= 2;

}

[Back to sol.transactions.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Transactions{

repeated Transaction

transactions

= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message FieldOptions{

optional FieldOptions.CType

ctype

= 1;

optional bool

packed

= 2;

optional FieldOptions.JSType

jstype

= 6;

optional bool

lazy

= 5;

optional bool

unverified_lazy

= 15;

optional bool

deprecated

= 3;

optional bool

weak

= 10;

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// Encapsulates information about the original source file from which a FileDescriptorProto was generated. 

message SourceCodeInfo{

repeated SourceCodeInfo.Location

location

= 1;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message BlockScopedData{

optional MapModuleOutput

output

= 1;

optional.sf.substreams.v1.Clock

clock

= 2;

optional string

cursor

= 3;

optional uint64

final_block_height

= 4;

repeated MapModuleOutput

debug_map_outputs

= 10;

repeated StoreModuleOutput

debug_store_outputs

= 11;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message InitialSnapshotData{

optional string

module_name

= 1;

repeated StoreDelta

deltas

= 2;

optional uint64

sent_keys

= 4;

optional uint64

total_keys

= 3;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message PauseResponse{

optional DeploymentStatus

previous_status

= 1;

optional DeploymentStatus

new_status

= 2;

}

[Back to sol.transactions.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Instruction{

optional string

program_id

= 1;

repeated string

accounts

= 2;

optional string

data

= 3;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// This Block is backwards compatible with solana.storage.ConfirmedBlock.ConfirmedBlock from the Solana Labs repositories. 

message Block{

optional string

previous_blockhash

= 1;

optional string

blockhash

= 2;

optional uint64

parent_slot

= 3;

repeated ConfirmedTransaction

transactions

= 4;

repeated Reward

rewards

= 5;

optional UnixTimestamp

block_time

= 6;

optional BlockHeight

block_height

= 7;

optional uint64

slot

= 20;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// The protocol compiler can output a FileDescriptorSet containing the .proto files it parses. 

message FileDescriptorSet{

repeated FileDescriptorProto

file

= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// Range of reserved tag numbers. Reserved tag numbers may not be used by fields or extension ranges in the same message. Reserved ranges may not overlap. 

message ReservedRange{

optional int32

start

= 1;

optional int32

end

= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message MessageOptions{

optional bool

message_set_wire_format

= 1;

optional bool

no_standard_descriptor_accessor

= 2;

optional bool

deprecated

= 3;

optional bool

map_entry

= 7;

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message KindStore{

optional Module.KindStore.UpdatePolicy

update_policy

= 1;

optional string

value_type

= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Request{

optional int64

start_block_num

= 1;

optional string

start_cursor

= 2;

optional uint64

stop_block_num

= 3;

optional bool

final_blocks_only

= 4;

optional bool

production_mode

= 5;

optional string

output_module

= 6;

optional.sf.substreams.v1.Modules

modules

= 7;

repeated string

debug_initial_store_snapshot_for_modules

= 10;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message ListRequest{

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message ResumeRequest{

optional string

deployment_id

= 1;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message UnixTimestamp{

optional int64

timestamp

= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// Range of reserved numeric values. Reserved values may not be used by entries in the same enum. Reserved ranges may not overlap. Note that this is distinct from DescriptorProto.ReservedRange in that it is inclusive such that it can appropriately represent the entire int32 domain. 

message EnumReservedRange{

optional int32

start

= 1;

optional int32

end

= 2;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message KindMap{

optional string

output_type

= 1;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// BlockUndoSignal informs you that every bit of data with a block number above 'last_valid_block' has been reverted on-chain. Delete that data and restart from 'last_valid_cursor' 

message BlockUndoSignal{

optional.sf.substreams.v1.BlockRef

last_valid_block

= 1;

optional string

last_valid_cursor

= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message ExternalCallMetric{

optional string

name

= 1;

optional uint64

count

= 2;

optional uint64

time_ms

= 3;

}

[Back to sol.transactions.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Instructions{

repeated Instruction

instructions

= 1;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message TokenBalance{

optional uint32

account_index

= 1;

optional string

mint

= 2;

optional UiTokenAmount

ui_token_amount

= 3;

optional string

owner

= 4;

optional string

program_id

= 5;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Params{

optional string

value

= 1;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// ModulesProgress is a message that is sent every 500ms 

message ModulesProgress{

repeated Job

running_jobs

= 2;

repeated ModuleStats

modules_stats

= 3;

repeated Stage

stages

= 4;

optional ProcessedBytes

processed_bytes

= 5;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message SinkProgress{

optional uint64

last_processed_block

= 1;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message MessageHeader{

optional uint32

num_required_signatures

= 1;

optional uint32

num_readonly_signed_accounts

= 2;

optional uint32

num_readonly_unsigned_accounts

= 3;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Rewards{

repeated Reward

rewards

= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// Describes an enum type. 

message EnumDescriptorProto{

optional string

name

= 1;

repeated EnumValueDescriptorProto

value

= 2;

optional EnumOptions

options

= 3;

repeated EnumDescriptorProto.EnumReservedRange

reserved_range

= 4;

repeated string

reserved_name

= 5;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Error{

optional string

module

= 1;

optional string

reason

= 2;

repeated string

logs

= 3;

optional bool

logs_truncated

= 4;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Stage{

repeated string

modules

= 1;

repeated BlockRange

completed_ranges

= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message ServicesEntry{

optional string key= 1;

optional string value= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message PackageInfo{

optional string

name

= 1;

optional string

version

= 2;

optional string

output_module_name

= 3;

optional string

output_module_hash

= 4;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message ExtensionRangeOptions{

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message EnumValueOptions{

optional bool

deprecated

= 1;

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to sf.substreams](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message FieldOptions{

optional bool

load_from_file

= 1;

optional bool

zip_from_folder

= 2;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Source{

optional string

type

= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// A Timestamp represents a point in time independent of any time zone or local calendar, encoded as a count of seconds and fractions of seconds at nanosecond resolution. The count is relative to an epoch at UTC midnight on January 1, 1970, in the proleptic Gregorian calendar which extends the Gregorian calendar backwards to year one. All minutes are 60 seconds long. Leap seconds are "smeared" so that no leap second table is needed for interpretation, using a [24-hour linear smear](https://developers.google.com/time/smear). The range is from 0001-01-01T00:00:00Z to 9999-12-31T23:59:59.999999999Z. By restricting to that range, we ensure that we can convert to and from [RFC 3339](https://www.ietf.org/rfc/rfc3339.txt) date strings. # Examples Example 1: Compute Timestamp from POSIX `time()`. Timestamp timestamp; timestamp.set_seconds(time(NULL)); timestamp.set_nanos(0); Example 2: Compute Timestamp from POSIX `gettimeofday()`. struct timeval tv; gettimeofday(&tv, NULL); Timestamp timestamp; timestamp.set_seconds(tv.tv_sec); timestamp.set_nanos(tv.tv_usec * 1000); Example 3: Compute Timestamp from Win32 `GetSystemTimeAsFileTime()`. FILETIME ft; GetSystemTimeAsFileTime(&ft); UINT64 ticks = (((UINT64)ft.dwHighDateTime) << 32) | ft.dwLowDateTime; // A Windows tick is 100 nanoseconds. Windows epoch 1601-01-01T00:00:00Z // is 11644473600 seconds before Unix epoch 1970-01-01T00:00:00Z. Timestamp timestamp; timestamp.set_seconds((INT64) ((ticks / 10000000) - 11644473600LL)); timestamp.set_nanos((INT32) ((ticks % 10000000) * 100)); Example 4: Compute Timestamp from Java `System.currentTimeMillis()`. long millis = System.currentTimeMillis(); Timestamp timestamp = Timestamp.newBuilder().setSeconds(millis / 1000) .setNanos((int) ((millis % 1000) * 1000000)).build(); Example 5: Compute Timestamp from Java `Instant.now()`. Instant now = Instant.now(); Timestamp timestamp = Timestamp.newBuilder().setSeconds(now.getEpochSecond()) .setNanos(now.getNano()).build(); Example 6: Compute Timestamp from current time in Python. timestamp = Timestamp() timestamp.GetCurrentTime() # JSON Mapping In JSON format, the Timestamp type is encoded as a string in the [RFC 3339](https://www.ietf.org/rfc/rfc3339.txt) format. That is, the format is "{year}-{month}-{day}T{hour}:{min}:{sec}[.{frac_sec}]Z" where {year} is always expressed using four digits while {month}, {day}, {hour}, {min}, and {sec} are zero-padded to two digits each. The fractional seconds, which can go up to 9 digits (i.e. up to 1 nanosecond resolution), are optional. The "Z" suffix indicates the timezone ("UTC"); the timezone is required. A proto3 JSON serializer should always use UTC (as indicated by "Z") when printing the Timestamp type and a proto3 JSON parser should be able to accept both UTC and other timezones (as indicated by an offset). For example, "2017-01-15T01:30:15.01Z" encodes 15.01 seconds past 01:30 UTC on January 15, 2017. In JavaScript, one can convert a Date object to this format using the standard [toISOString()](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Date/toISOString) method. In Python, a standard `datetime.datetime` object can be converted to this format using [`strftime`](https://docs.python.org/2/library/time.html#time.strftime) with the time format spec '%Y-%m-%dT%H:%M:%S.%fZ'. Likewise, in Java, one can use the Joda Time's [`ISODateTimeFormat.dateTime()`]( http://www.joda.org/joda-time/apidocs/org/joda/time/format/ISODateTimeFormat.html#dateTime%2D%2D ) to obtain a formatter capable of generating timestamps in this format. 

message Timestamp{

optional int64

seconds

= 1;

optional int32

nanos

= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message InitialSnapshotComplete{

optional string

cursor

= 1;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message InnerInstructions{

optional uint32

index

= 1;

repeated InnerInstruction

instructions

= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message FileOptions{

optional string

java_package

= 1;

optional string

java_outer_classname

= 8;

optional bool

java_multiple_files

= 10;

optional bool

java_generate_equals_and_hash

= 20;

optional bool

java_string_check_utf8

= 27;

optional FileOptions.OptimizeMode

optimize_for

= 9;

optional string

go_package

= 11;

optional bool

cc_generic_services

= 16;

optional bool

java_generic_services

= 17;

optional bool

py_generic_services

= 18;

optional bool php_generic_services= 42;

optional bool deprecated= 23;

optional bool cc_enable_arenas= 31;

optional string objc_class_prefix= 36;

optional string csharp_namespace= 37;

optional string swift_prefix= 39;

optional string php_class_prefix= 40;

optional string php_namespace= 41;

optional string php_metadata_namespace= 44;

optional string ruby_package= 45;

repeated UninterpretedOption uninterpreted_option= 999;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message EnumOptions{

optional bool

allow_alias

= 2;

optional bool

deprecated

= 3;

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// The name of the uninterpreted option. Each string represents a segment in a dot-separated name. is_extension is true iff a segment represents an extension (denoted with parentheses in options specs in .proto files). E.g.,{ ["foo", false], ["bar.baz", true], ["moo", false] } represents "foo.(bar.baz).moo". 

message NamePart{

required string

name_part

= 1;

required bool

is_extension

= 2;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Module{

optional string

name

= 1;

oneof kind{

optional Module.KindMap

kind_map

= 2;

optional Module.KindStore

kind_store

= 3;

}

optional uint32

binary_index

= 4;

optional string

binary_entrypoint

= 5;

repeated Module.Input

inputs

= 6;

optional Module.Output

output

= 7;

optional uint64

initial_block

= 8;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Output{

optional string

type

= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Package{

repeated.google.protobuf.FileDescriptorProto

proto_files

= 1;

optional uint64

version

= 5;

optional Modules

modules

= 6;

repeated ModuleMetadata

module_meta

= 7;

repeated PackageMetadata

package_meta

= 8;

optional string

network

= 9;

optional.google.protobuf.Any

sink_config

= 10;

optional string

sink_module

= 11;

optional bytes

image

= 12;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message PackageMetadata{

optional string

version

= 1;

optional string

url

= 2;

optional string

name

= 3;

optional string

doc

= 4;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// Clock is a pointer to a block with added timestamp 

message Clock{

optional string

id

= 1;

optional uint64

number

= 2;

optional.google.protobuf.Timestamp

timestamp

= 3;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// Describes a service. 

message ServiceDescriptorProto{

optional string

name

= 1;

repeated MethodDescriptorProto

method

= 2;

optional ServiceOptions

options

= 3;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// `Any` contains an arbitrary serialized protocol buffer message along with a URL that describes the type of the serialized message. Protobuf library provides support to pack/unpack Any values in the form of utility functions or additional generated methods of the Any type. Example 1: Pack and unpack a message in C++. Foo foo = ...; Any any; any.PackFrom(foo); ... if (any.UnpackTo(&foo)) { ... } Example 2: Pack and unpack a message in Java. Foo foo = ...; Any any = Any.pack(foo); ... if (any.is(Foo.class)) { foo = any.unpack(Foo.class); } Example 3: Pack and unpack a message in Python. foo = Foo(...) any = Any() any.Pack(foo) ... if any.Is(Foo.DESCRIPTOR): any.Unpack(foo) ... Example 4: Pack and unpack a message in Go foo := &pb.Foo{...} any, err := anypb.New(foo) if err != nil { ... } ... foo := &pb.Foo{} if err := any.UnmarshalTo(foo); err != nil { ... } The pack methods provided by protobuf library will by default use 'type.googleapis.com/full.type.name' as the type URL and the unpack methods only use the fully qualified type name after the last '/' in the type URL, for example "foo.bar.com/x/y.z" will yield type name "y.z". JSON The JSON representation of an `Any` value uses the regular representation of the deserialized, embedded message, with an additional field `@type` which contains the type URL. Example: package google.profile; message Person { string first_name = 1; string last_name = 2; } { "@type": "type.googleapis.com/google.profile.Person", "firstName": <string>, "lastName": <string> } If the embedded message type is well-known and has a custom JSON representation, that representation will be embedded adding a field `value` which holds the custom JSON in addition to the `@type` field. Example (for message [google.protobuf.Duration][]): { "@type": "type.googleapis.com/google.protobuf.Duration", "value": "1.212s" } 

message Any{

optional string

type_url

= 1;

optional bytes

value

= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message BlockRange{

optional uint64

start_block

= 2;

optional uint64

end_block

= 3;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message DeployResponse{

optional DeploymentStatus

status

= 1;

optional string

deployment_id

= 2;

repeated DeployResponse.ServicesEntry

services

= 3;

optional string

reason

= 4;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message UpdateRequest{

optional.sf.substreams.v1.Package

substreams_package

= 1;

optional string

deployment_id

= 2;

optional bool

reset

= 3;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message UpdateResponse{

optional DeploymentStatus

status

= 1;

repeated UpdateResponse.ServicesEntry

services

= 2;

optional string

reason

= 3;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Message{

optional MessageHeader

header

= 1;

repeated bytes

account_keys

= 2;

optional bytes

recent_blockhash

= 3;

repeated CompiledInstruction

instructions

= 4;

optional bool

versioned

= 5;

repeated MessageAddressTableLookup

address_table_lookups

= 6;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message MessageAddressTableLookup{

optional bytes

account_key

= 1;

optional bytes

writable_indexes

= 2;

optional bytes

readonly_indexes

= 3;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// A message representing a option the parser does not recognize. This only appears in options protos created by the compiler::Parser class. DescriptorPool resolves these when building Descriptor objects. Therefore, options protos in descriptor objects (e.g. returned by Descriptor::options(), or produced by Descriptor::CopyTo()) will never have UninterpretedOptions in them. 

message UninterpretedOption{

repeated UninterpretedOption.NamePart

name

= 2;

optional string

identifier_value

= 3;

optional uint64

positive_int_value

= 4;

optional int64

negative_int_value

= 5;

optional double

double_value

= 6;

optional bytes

string_value

= 7;

optional string

aggregate_value

= 8;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Input{

oneof input{

optional Module.Input.Source

source

= 1;

optional Module.Input.Map

map

= 2;

optional Module.Input.Store

store

= 3;

optional Module.Input.Params

params

= 4;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// StoreModuleOutput are produced for store modules in development mode. It is not possible to retrieve store models in production, with parallelization enabled. If you need the deltas directly, write a pass through mapper module that will get them down to you. 

message StoreModuleOutput{

optional string

name

= 1;

repeated StoreDelta

debug_store_deltas

= 2;

optional OutputDebugInfo

debug_info

= 10;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message OutputDebugInfo{

repeated string

logs

= 1;

optional bool

logs_truncated

= 2;

optional bool

cached

= 3;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message ProcessedBytes{

optional uint64

total_bytes_read

= 1;

optional uint64

total_bytes_written

= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message DeployRequest{

optional.sf.substreams.v1.Package

substreams_package

= 1;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message InnerInstruction{

optional uint32

program_id_index

= 1;

optional bytes

accounts

= 2;

optional bytes

data

= 3;

oneof _stack_height{

optional uint32

stack_height

= 4;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message CompiledInstruction{

optional uint32

program_id_index

= 1;

optional bytes

accounts

= 2;

optional bytes

data

= 3;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message OneofOptions{

repeated UninterpretedOption

uninterpreted_option

= 999;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Annotation{

repeated int32

path

= 1;

optional string

source_file

= 2;

optional int32

begin

= 3;

optional int32

end

= 4;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

message Modules{

repeated Module

modules

= 1;

repeated Binary

binaries

= 2;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

// BlockRef is a pointer to a block to which we don't know the timestamp 

message BlockRef{

optional string

id

= 1;

optional uint64

number

= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

enum

OptimizeMode

 Generated classes can be optimized for speed or code size. 

SPEED= 1;

CODE_SIZE= 2;

LITE_RUNTIME= 3;

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

enum

CType

STRING= 0;

CORD= 1;

STRING_PIECE= 2;

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

enum

JSType

JS_NORMAL= 0;

JS_STRING= 1;

JS_NUMBER= 2;

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

enum

IdempotencyLevel

 Is this method side-effect-free (or safe in HTTP parlance), or idempotent, or neither? HTTP based RPC implementation may choose GET verb for safe methods, and PUT verb for idempotent methods instead of the default POST. 

IDEMPOTENCY_UNKNOWN= 0;

NO_SIDE_EFFECTS= 1;

IDEMPOTENT= 2;

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

enum

UpdatePolicy

UPDATE_POLICY_UNSET= 0;

UPDATE_POLICY_SET= 1;

UPDATE_POLICY_SET_IF_NOT_EXISTS= 2;

UPDATE_POLICY_ADD= 3;

UPDATE_POLICY_MIN= 4;

UPDATE_POLICY_MAX= 5;

UPDATE_POLICY_APPEND= 6;

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

enum

Mode

UNSET= 0;

GET= 1;

DELTAS= 2;

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-explorer/v0.2.0#)

enum

Operation

UNSET= 0;

CREATE= 1;

UPDATE= 2;

DELETE= 3;

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

enum

DeploymentStatus

UNKNOWN= 0;

RUNNING= 1;

FAILING= 2;

PAUSED= 3;

STOPPED= 4;

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

enum

Type

TYPE_DOUBLE= 1;

TYPE_FLOAT= 2;

TYPE_INT64= 3;

TYPE_UINT64= 4;

TYPE_INT32= 5;

TYPE_FIXED64= 6;

TYPE_FIXED32= 7;

TYPE_BOOL= 8;

TYPE_STRING= 9;

TYPE_GROUP= 10;

TYPE_MESSAGE= 11;

TYPE_BYTES= 12;

TYPE_UINT32= 13;

TYPE_ENUM= 14;

TYPE_SFIXED32= 15;

TYPE_SFIXED64= 16;

TYPE_SINT32= 17;

TYPE_SINT64= 18;

[Back to google.protobuf](https://substreams.dev/packages/solana-explorer/v0.2.0#)

enum

Label

LABEL_OPTIONAL= 1;

LABEL_REQUIRED= 2;

LABEL_REPEATED= 3;

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-explorer/v0.2.0#)

enum

RewardType

Unspecified= 0;

Fee= 1;

Rent= 2;

Staking= 3;

Voting= 4;

![Image 15: Protobuf](https://substreams.dev/static/images/protobuf_icon.png)

Protobuf Docs Explorer

 





[Home](https://substreams.dev/)[Packages](https://substreams.dev/packages)[Docs](https://docs.substreams.dev/)

© 2026 StreamingFast Platform Inc. All rights reserved.

[Privacy Policy](https://www.streamingfast.io/privacy-policy)[Terms of Service](https://www.streamingfast.io/terms-of-service)


---

# solana-accounts-foundational v0.1.1

**Source**: https://substreams.dev/packages/solana-accounts-foundational/v0.1.1

# Substreams | Package solana-accounts-foundational v0.1.1 by StreamingFast

- [x] 

*   [Home](https://substreams.dev/)
*   [Packages](https://substreams.dev/packages)
*   [Pricing](https://thegraph.market/)
*   [Docs](https://docs.substreams.dev/)



*   [Home](https://substreams.dev/)
*   [Packages](https://substreams.dev/packages)
*   [Pricing](https://thegraph.market/)
*   [Docs](https://docs.substreams.dev/)

[Sign in](https://substreams.dev/auth/login)

![Image 2: The Graph logo](https://substreams.dev/static/images/TheGraph_logo.svg)Apps 
*   [![Image 3: Subgraph Studio logo](https://substreams.dev/static/images/subgraph.svg) Subgraph Studio](https://thegraph.com/studio/)
*   [![Image 4: Graph Explorer logo](https://substreams.dev/static/images/graph-explorer.svg) Graph Explorer](https://thegraph.com/explorer)
*   [![Image 5: Substreams logo](https://substreams.dev/static/images/substreams.svg) Substreams.dev](https://substreams.dev/)
*   [![Image 6: The Graph Market logo](https://substreams.dev/static/images/thegraph-market.svg) The Graph Market](https://thegraph.market/)

### How to publish

To publish a new package to the registry, install `substreams` on your computer and run:

`substreams publish`

![Image 7: Package Logo](https://substreams.dev/dynimages/de3f551dbd7316a9871eecb6e655c1b31d5199a5.png)

solana_accounts_foundational

solana_accounts_foundational@v0.1.1 Copied!Copied!

v0.1.1 (Latest) 

*   [v0.1.1 (Latest)](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1 "v0.1.1")
*   [v0.1.0](https://substreams.dev/packages/solana-accounts-foundational/v0.1.0 "v0.1.0")
*   [v0.0.4](https://substreams.dev/packages/solana-accounts-foundational/v0.0.4 "v0.0.4")
*   [v0.0.3](https://substreams.dev/packages/solana-accounts-foundational/v0.0.3 "v0.0.3")
*   [v0.0.2](https://substreams.dev/packages/solana-accounts-foundational/v0.0.2 "v0.0.2")
*   [v0.0.1](https://substreams.dev/packages/solana-accounts-foundational/v0.0.1 "v0.0.1")

###### ![Image 8: Github's logo](https://substreams.dev/static/images/github.svg) Repository

[streamingfast/substreams-foundational-modules](https://github.com/streamingfast/substreams-foundational-modules "streamingfast/substreams-foundational-modules")

###### Total Downloads

6536

###### Published

1 years ago

###### Network

[![Image 9: solana-accounts-mainnet](https://substreams.dev/static/images/chains/solana.png)solana-accounts-mainnet](https://substreams.dev/packages?network=solana-accounts-mainnet "solana-accounts-mainnet")

###### Publisher

[StreamingFast](https://substreams.dev/packages?organization=StreamingFast "StreamingFast")

###### ![Image 10: Github's logo](https://substreams.dev/static/images/github.svg) Repository

[streamingfast/substreams-foundational-modules](https://github.com/streamingfast/substreams-foundational-modules "streamingfast/substreams-foundational-modules")

###### Total Downloads

6536

###### Published

1 years ago

###### Network

[![Image 11: solana-accounts-mainnet](https://substreams.dev/static/images/chains/solana.png)solana-accounts-mainnet](https://substreams.dev/packages?network=solana-accounts-mainnet "solana-accounts-mainnet")

###### Publisher

[StreamingFast](https://substreams.dev/packages?organization=StreamingFast "StreamingFast")

 Docs

[README](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#README "README")

[Documentation](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#Documentation "Documentation")

[Summary](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#Summary "Go to Summary section")

[![Image 12: Maps icon](https://substreams.dev/static/icons/map.svg) Maps](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#maps "Go to Maps section")

[filtered_accounts](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#filtered_accounts "filtered_accounts")

[![Image 13: Block Indexes icon](https://substreams.dev/static/icons/blockindex.svg) Block Indexes](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#blockIndexs "Go to Block Indexes section")

[index_accounts](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#index_accounts "index_accounts")

#### Readme

# Solana Accounts Foundational module

This package allows filtered access to a stream of account changes based on the account or the owner of that account.

## Example query parameter

*   Only accounts owned by Tokenkeg: `owner:TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA`
*   Change to a list of accounts: `account:AwjomjhbNqkgEZN1ADvbEcTYsDfBuX4AKzNmxwgtKvxM || account:5Q544fKrFoe6tsEbD7S8EmxGTJYAKtTVhAW5Q5pge4j1`

## Example response:

note: the response is in bytes, we represented the address and owner in base54 and the data in hex for the sake of clarity.

```
[
      {
        "address": "HxGjvBoVFNX2gXzsJBA5Ttd61WH8RV8YXyA7yaVF8rnE",
        "owner": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
        "data": "069b8857feab8184fb687f634618c035dac439dc1aeb3b5598a0f000000000018d91334d84916c39"
      },
      {
        "address": "J4kiQKJXCQm4Khmw5mtKvjfW7noFiF48Ngvoekp64Jdy",
        "owner": "00000000000000000000000000000000000000000000000",
        "data": "",
        "deleted": true
      }
]
```

*   The slot number, hash and timestamp are not in the response object, as they are part of the Clock returned as part of any Substreams response..

## Restrictions

Note: These restrictions are on the Substreams wsolana-accounts" endpoint itself, not implemented in this package. They are listed for your convenience.

*   An individual account's changes are "rounded-up" to each block (for multiple changes to the same account within a block, you get a single event with the last value)
*   Changes that only affect the lamports are omitted (unless they cause the deletion of the account)
*   Accounts changes under the `Vote111111111111111111111111111111111111111` owner are all filtered out directly on the Substreams endpoint: they cannot be queried here.

#### Documentation

[map filtered_accounts](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#filtered_accounts "map filtered_accounts")

[blockIndex index_accounts](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#index_accounts "blockIndex index_accounts")

#### Modules

![Image 14: Maps icon](https://substreams.dev/static/icons/map.svg)

Maps

### map

filtered_accounts

e5ddeb2628988f2f0ffad3dff72c19bed38cb294

map filtered_accounts (

paramsstring

accountblock[sf.solana.type.v1.AccountBlock](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1# "sf.solana.type.v1.AccountBlock")

) ->[sf.substreams.solana.type.v1.FilteredAccounts](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1# "sf.substreams.solana.type.v1.FilteredAccounts")

**Default param :**owner:TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA

`substreams gui solana-accounts-foundational@v0.1.1 filtered_accounts`Copied!

![Image 15: Block Indexes icon](https://substreams.dev/static/icons/blockindex.svg)

Block Indexes

### blockIndex

index_accounts

026a4c3ce9c94e4e962c274b7eea6aedd785f813

blockIndex index_accounts (

accountblock[sf.solana.type.v1.AccountBlock](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1# "sf.solana.type.v1.AccountBlock")

) ->[sf.substreams.index.v1.Keys](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1# "sf.substreams.index.v1.Keys")

`index_accounts` will index the accounts by their address and owner as given in the account block ex: `account:AwjomjhbNqkgEZN1ADvbEcTYsDfBuX4AKzNmxwgtKvxM`, `owner:stk17KkSJ7amyTVpGBHgo3Kcz52GjkzKYXuDwsFSk95`

`substreams gui solana-accounts-foundational@v0.1.1 index_accounts`Copied!

- [x] 

![Image 16: Protobuf](https://substreams.dev/static/images/protobuf_icon.png)
## Protobuf Docs Explorer

sf.solana.type.v1

sf.solana.transforms.v1

sf.firehose.v2

Show all

sf.substreams.v1

sf.substreams

sf.substreams.internal.v2

sf.substreams.solana.type.v1

google.protobuf

sf.substreams.sink.service.v1

sf.substreams.rpc.v2

sf.substreams.index.v1

[Back to package list](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

sf.substreams.v1

message

Modules

message

Binary

message

Module

message

Package

message

NetworkParams

message

PackageMetadata

message

ModuleMetadata

message

Clock

message

BlockRef

message

StoreDeltas

message

StoreDelta

[Back to package list](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

sf.substreams

message

FieldOptions

[Back to package list](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

sf.substreams.internal.v2

message

ProcessRangeRequest

message

ProcessRangeResponse

message

Update

message

ModuleStats

message

ExternalCallMetric

message

Completed

message

Failed

message

BlockRange

enum

WASMModuleType

message

ModuleOutput

message

Operations

message

Operation

[Back to package list](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

sf.firehose.v2

message

SingleBlockRequest

message

SingleBlockResponse

message

Request

message

Response

message

BlockMetadata

message

InfoRequest

message

InfoResponse

enum

ForkStep

[Back to package list](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

sf.substreams.solana.type.v1

message

FilteredAccounts

[Back to package list](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

google.protobuf

message

Timestamp

message

Any

message

FileDescriptorSet

message

FileDescriptorProto

message

DescriptorProto

message

ExtensionRangeOptions

message

FieldDescriptorProto

message

OneofDescriptorProto

message

EnumDescriptorProto

message

EnumValueDescriptorProto

message

ServiceDescriptorProto

message

MethodDescriptorProto

message

FileOptions

message

MessageOptions

message

FieldOptions

message

OneofOptions

message

EnumOptions

message

EnumValueOptions

message

ServiceOptions

message

MethodOptions

message

UninterpretedOption

message

FeatureSet

message

FeatureSetDefaults

message

SourceCodeInfo

message

GeneratedCodeInfo

enum

Edition

[Back to package list](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

sf.solana.type.v1

message

AccountBlock

message

Account

message

Block

message

ConfirmedTransaction

message

Transaction

message

Message

message

MessageHeader

message

MessageAddressTableLookup

message

TransactionStatusMeta

message

TransactionError

message

InnerInstructions

message

InnerInstruction

message

CompiledInstruction

message

TokenBalance

message

UiTokenAmount

message

ReturnData

message

Reward

message

Rewards

message

UnixTimestamp

message

BlockHeight

enum

RewardType

[Back to package list](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

sf.substreams.sink.service.v1

message

DeployRequest

message

Parameter

message

DeployResponse

message

UpdateRequest

message

UpdateResponse

message

InfoRequest

message

InfoResponse

message

SinkProgress

message

PackageInfo

message

ListRequest

message

ListResponse

message

DeploymentWithStatus

message

RemoveRequest

message

RemoveResponse

message

PauseRequest

message

PauseResponse

message

StopRequest

message

StopResponse

message

ResumeRequest

message

ResumeResponse

enum

DeploymentStatus

[Back to package list](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

sf.substreams.rpc.v2

message

Request

message

Response

message

BlockUndoSignal

message

BlockScopedData

message

SessionInit

message

InitialSnapshotComplete

message

InitialSnapshotData

message

MapModuleOutput

message

StoreModuleOutput

message

OutputDebugInfo

message

ModulesProgress

message

ProcessedBytes

message

Error

message

Job

message

Stage

message

ModuleStats

message

ExternalCallMetric

message

StoreDelta

message

BlockRange

[Back to package list](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

sf.substreams.index.v1

message

Keys

[Back to package list](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

sf.solana.transforms.v1

message

ProgramFilter

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message InfoResponse{

optional DeploymentStatus status= 1;

repeated InfoResponse.ServicesEntry services= 2;

optional string reason= 3;

optional PackageInfo package_info= 4;

optional SinkProgress progress= 5;

optional string motd= 6;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message MessageAddressTableLookup{

optional bytes account_key= 1;

optional bytes writable_indexes= 2;

optional bytes readonly_indexes= 3;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Modules{

repeated Module modules= 1;

repeated Binary binaries= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Parameter{

optional string key= 1;

optional string value= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ListRequest{

}

[Back to sf.substreams.internal.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ExternalCallMetric{

optional string name= 1;

optional uint64 count= 2;

optional uint64 time_ms= 3;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message InnerInstruction{

optional uint32 program_id_index= 1;

optional bytes accounts= 2;

optional bytes data= 3;

oneof _stack_height{

optional uint32 stack_height= 4;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ReturnData{

optional bytes program_id= 1;

optional bytes data= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message EnumDescriptorProto{

optional string name= 1;

repeated EnumValueDescriptorProto value= 2;

optional EnumOptions options= 3;

repeated EnumDescriptorProto.EnumReservedRange reserved_range= 4;

repeated string reserved_name= 5;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ServiceDescriptorProto{

optional string name= 1;

repeated MethodDescriptorProto method= 2;

optional ServiceOptions options= 3;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ServicesEntry{

optional string key= 1;

optional string value= 2;

}

[Back to sf.firehose.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message SingleBlockResponse{

optional.google.protobuf.Any block= 1;

optional BlockMetadata metadata= 2;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Account{

optional bytes address= 1;

optional bytes owner= 2;

optional bytes data= 3;

optional bool deleted= 7;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message UninterpretedOption{

repeated UninterpretedOption.NamePart name= 2;

optional string identifier_value= 3;

optional uint64 positive_int_value= 4;

optional int64 negative_int_value= 5;

optional double double_value= 6;

optional bytes string_value= 7;

optional string aggregate_value= 8;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message KindMap{

optional string output_type= 1;

}

[Back to sf.firehose.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message BlockMetadata{

optional uint64 num= 1;

optional string id= 2;

optional uint64 parent_num= 3;

optional string parent_id= 4;

optional uint64 lib_num= 5;

optional.google.protobuf.Timestamp time= 6;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message AccountBlock{

optional uint64 slot= 1;

optional string hash= 2;

optional uint64 parent_slot= 3;

optional string parent_hash= 4;

optional.google.protobuf.Timestamp timestamp= 6;

repeated Account accounts= 7;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message InfoRequest{

optional string deployment_id= 1;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message BlockScopedData{

optional MapModuleOutput output= 1;

optional.sf.substreams.v1.Clock clock= 2;

optional string cursor= 3;

optional uint64 final_block_height= 4;

repeated MapModuleOutput debug_map_outputs= 10;

repeated StoreModuleOutput debug_store_outputs= 11;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Timestamp{

optional int64 seconds= 1;

optional int32 nanos= 2;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message TokenBalance{

optional uint32 account_index= 1;

optional string mint= 2;

optional UiTokenAmount ui_token_amount= 3;

optional string owner= 4;

optional string program_id= 5;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message SourceCodeInfo{

repeated SourceCodeInfo.Location location= 1;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message DeployRequest{

optional.sf.substreams.v1.Package substreams_package= 1;

optional bool development_mode= 2;

repeated Parameter parameters= 3;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message SinkProgress{

optional uint64 last_processed_block= 1;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Error{

optional string module= 1;

optional string reason= 2;

repeated string logs= 3;

optional bool logs_truncated= 4;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message TransactionStatusMeta{

optional TransactionError err= 1;

optional uint64 fee= 2;

repeated uint64 pre_balances= 3;

repeated uint64 post_balances= 4;

repeated InnerInstructions inner_instructions= 5;

repeated string log_messages= 6;

repeated TokenBalance pre_token_balances= 7;

repeated TokenBalance post_token_balances= 8;

repeated Reward rewards= 9;

repeated bytes loaded_writable_addresses= 12;

repeated bytes loaded_readonly_addresses= 13;

optional ReturnData return_data= 14;

oneof _compute_units_consumed{

optional uint64 compute_units_consumed= 16;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message NamePart{

required string name_part= 1;

required bool is_extension= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ExtensionRange{

optional int32 start= 1;

optional int32 end= 2;

optional ExtensionRangeOptions options= 3;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ReservedRange{

optional int32 start= 1;

optional int32 end= 2;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Input{

oneof input{

optional Module.Input.Source source= 1;

optional Module.Input.Map map= 2;

optional Module.Input.Store store= 3;

optional Module.Input.Params params= 4;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message UpdateRequest{

optional.sf.substreams.v1.Package substreams_package= 1;

optional string deployment_id= 2;

optional bool reset= 3;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ModulesProgress{

repeated Job running_jobs= 2;

repeated ModuleStats modules_stats= 3;

repeated Stage stages= 4;

optional ProcessedBytes processed_bytes= 5;

}

[Back to sf.substreams.internal.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Operation{

optional Operation.Type type= 1;

optional uint64 ord= 2;

optional string key= 3;

optional bytes value= 4;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message CompiledInstruction{

optional uint32 program_id_index= 1;

optional bytes accounts= 2;

optional bytes data= 3;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message UiTokenAmount{

optional double ui_amount= 1;

optional uint32 decimals= 2;

optional string amount= 3;

optional string ui_amount_string= 4;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ServiceOptions{

optional FeatureSet features= 34;

optional bool deprecated= 33;

repeated UninterpretedOption uninterpreted_option= 999;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message InnerInstructions{

optional uint32 index= 1;

repeated InnerInstruction instructions= 2;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Rewards{

repeated Reward rewards= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message QueryFromParams{

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ParamsEntry{

optional string key= 1;

optional string value= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message SessionInit{

optional string trace_id= 1;

optional uint64 resolved_start_block= 2;

optional uint64 linear_handoff_block= 3;

optional uint64 max_parallel_workers= 4;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Transaction{

repeated bytes signatures= 1;

optional Message message= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message DescriptorProto{

optional string name= 1;

repeated FieldDescriptorProto field= 2;

repeated FieldDescriptorProto extension= 6;

repeated DescriptorProto nested_type= 3;

repeated EnumDescriptorProto enum_type= 4;

repeated DescriptorProto.ExtensionRange extension_range= 5;

repeated OneofDescriptorProto oneof_decl= 8;

optional MessageOptions options= 7;

repeated DescriptorProto.ReservedRange reserved_range= 9;

repeated string reserved_name= 10;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message MethodDescriptorProto{

optional string name= 1;

optional string input_type= 2;

optional string output_type= 3;

optional MethodOptions options= 4;

optional bool client_streaming= 5;

optional bool server_streaming= 6;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message NetworkParams{

repeated NetworkParams.InitialBlocksEntry initialBlocks= 1;

repeated NetworkParams.ParamsEntry params= 2;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message InitialBlocksEntry{

optional string key= 1;

optional uint64 value= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message PackageInfo{

optional string name= 1;

optional string version= 2;

optional string output_module_name= 3;

optional string output_module_hash= 4;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ResumeRequest{

optional string deployment_id= 1;

}

[Back to sf.firehose.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message InfoRequest{

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message EnumReservedRange{

optional int32 start= 1;

optional int32 end= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ServicesEntry{

optional string key= 1;

optional string value= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message StopResponse{

optional DeploymentStatus previous_status= 1;

optional DeploymentStatus new_status= 2;

}

[Back to sf.solana.transforms.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ProgramFilter{

repeated string program_ids= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message NetworksEntry{

optional string key= 1;

optional NetworkParams value= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ResumeResponse{

optional DeploymentStatus previous_status= 1;

optional DeploymentStatus new_status= 2;

}

[Back to sf.firehose.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Request{

optional int64 start_block_num= 1;

optional string cursor= 2;

optional uint64 stop_block_num= 3;

optional bool final_blocks_only= 4;

repeated.google.protobuf.Any transforms= 10;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Job{

optional uint32 stage= 1;

optional uint64 start_block= 2;

optional uint64 stop_block= 3;

optional uint64 processed_blocks= 4;

optional uint64 duration_ms= 5;

}

[Back to sf.substreams.index.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Keys{

repeated string keys= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message EnumValueDescriptorProto{

optional string name= 1;

optional int32 number= 2;

optional EnumValueOptions options= 3;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message EditionDefault{

optional Edition edition= 3;

optional string value= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message FeatureSetEditionDefault{

optional Edition edition= 3;

optional FeatureSet overridable_features= 4;

optional FeatureSet fixed_features= 5;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Params{

optional string value= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ModuleMetadata{

optional uint64 package_index= 1;

optional string doc= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Response{

oneof message{

optional SessionInit session= 1;

optional ModulesProgress progress= 2;

optional BlockScopedData block_scoped_data= 3;

optional BlockUndoSignal block_undo_signal= 4;

optional Error fatal_error= 5;

optional InitialSnapshotData debug_snapshot_data= 10;

optional InitialSnapshotComplete debug_snapshot_complete= 11;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message InitialSnapshotData{

optional string module_name= 1;

repeated StoreDelta deltas= 2;

optional uint64 sent_keys= 4;

optional uint64 total_keys= 3;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message BlockRange{

optional uint64 start_block= 2;

optional uint64 end_block= 3;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message MessageOptions{

optional bool message_set_wire_format= 1;

optional bool no_standard_descriptor_accessor= 2;

optional bool deprecated= 3;

optional bool map_entry= 7;

optional bool deprecated_legacy_json_field_conflicts= 11;

optional FeatureSet features= 12;

repeated UninterpretedOption uninterpreted_option= 999;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message EnumValueOptions{

optional bool deprecated= 1;

optional FeatureSet features= 2;

optional bool debug_redact= 3;

optional FieldOptions.FeatureSupport feature_support= 4;

repeated UninterpretedOption uninterpreted_option= 999;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Location{

repeated int32 path= 1;

repeated int32 span= 2;

optional string leading_comments= 3;

optional string trailing_comments= 4;

repeated string leading_detached_comments= 6;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Binary{

optional string type= 1;

optional bytes content= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message PauseRequest{

optional string deployment_id= 1;

}

[Back to sf.firehose.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message SingleBlockRequest{

oneof reference{

optional SingleBlockRequest.BlockNumber block_number= 3;

optional SingleBlockRequest.BlockHashAndNumber block_hash_and_number= 4;

optional SingleBlockRequest.Cursor cursor= 5;

}

repeated.google.protobuf.Any transforms= 6;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ProcessedBytes{

optional uint64 total_bytes_read= 1;

optional uint64 total_bytes_written= 2;

}

[Back to sf.substreams.internal.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Operations{

repeated Operation operations= 1;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Message{

optional MessageHeader header= 1;

repeated bytes account_keys= 2;

optional bytes recent_blockhash= 3;

repeated CompiledInstruction instructions= 4;

optional bool versioned= 5;

repeated MessageAddressTableLookup address_table_lookups= 6;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Any{

optional string type_url= 1;

optional bytes value= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message GeneratedCodeInfo{

repeated GeneratedCodeInfo.Annotation annotation= 1;

}

[Back to sf.substreams.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message FilteredAccounts{

repeated.sf.solana.type.v1.Account

accounts

= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Annotation{

repeated int32 path= 1;

optional string source_file= 2;

optional int32 begin= 3;

optional int32 end= 4;

optional GeneratedCodeInfo.Annotation.Semantic semantic= 5;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Source{

optional string type= 1;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message PauseResponse{

optional DeploymentStatus previous_status= 1;

optional DeploymentStatus new_status= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ExternalCallMetric{

optional string name= 1;

optional uint64 count= 2;

optional uint64 time_ms= 3;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ConfirmedTransaction{

optional Transaction transaction= 1;

optional TransactionStatusMeta meta= 2;

}

[Back to sf.firehose.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Response{

optional.google.protobuf.Any block= 1;

optional ForkStep step= 6;

optional string cursor= 10;

optional BlockMetadata metadata= 12;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message BlockHeight{

optional uint64 block_height= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message EnumOptions{

optional bool allow_alias= 2;

optional bool deprecated= 3;

optional bool deprecated_legacy_json_field_conflicts= 6;

optional FeatureSet features= 7;

repeated UninterpretedOption uninterpreted_option= 999;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Store{

optional string module_name= 1;

optional Module.Input.Store.Mode mode= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message BlockUndoSignal{

optional.sf.substreams.v1.BlockRef last_valid_block= 1;

optional string last_valid_cursor= 2;

}

[Back to sf.substreams.internal.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ProcessRangeRequest{

optional uint64 stop_block_num= 2;

optional string output_module= 3;

optional.sf.substreams.v1.Modules modules= 4;

optional uint32 stage= 5;

optional string metering_config= 6;

optional uint64 first_streamable_block= 7;

repeated ProcessRangeRequest.WasmExtensionConfigsEntry wasm_extension_configs= 9;

optional string merged_blocks_store= 10;

optional string state_store= 11;

optional string state_store_default_tag= 12;

optional uint64 segment_size= 13;

optional string block_type= 14;

optional uint64 segment_number= 15;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message MessageHeader{

optional uint32 num_required_signatures= 1;

optional uint32 num_readonly_signed_accounts= 2;

optional uint32 num_readonly_unsigned_accounts= 3;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Map{

optional string module_name= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Output{

optional string type= 1;

}

[Back to sf.substreams.internal.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message BlockRange{

optional uint64 start_block= 2;

optional uint64 end_block= 3;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message BlockRef{

optional string id= 1;

optional uint64 number= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message OneofOptions{

optional FeatureSet features= 1;

repeated UninterpretedOption uninterpreted_option= 999;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message FeatureSetDefaults{

repeated FeatureSetDefaults.FeatureSetEditionDefault defaults= 1;

optional Edition minimum_edition= 4;

optional Edition maximum_edition= 5;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message KindStore{

optional Module.KindStore.UpdatePolicy update_policy= 1;

optional string value_type= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message StopRequest{

optional string deployment_id= 1;

}

[Back to sf.firehose.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message BlockNumber{

optional uint64 num= 1;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message StoreDeltas{

repeated StoreDelta store_deltas= 1;

}

[Back to sf.substreams.internal.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Completed{

repeated BlockRange all_processed_ranges= 1;

optional string trace_id= 2;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Clock{

optional string id= 1;

optional uint64 number= 2;

optional.google.protobuf.Timestamp timestamp= 3;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message FileDescriptorProto{

optional string name= 1;

optional string package= 2;

repeated string dependency= 3;

repeated int32 public_dependency= 10;

repeated int32 weak_dependency= 11;

repeated DescriptorProto message_type= 4;

repeated EnumDescriptorProto enum_type= 5;

repeated ServiceDescriptorProto service= 6;

repeated FieldDescriptorProto extension= 7;

optional FileOptions options= 8;

optional SourceCodeInfo source_code_info= 9;

optional string syntax= 12;

optional Edition edition= 14;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message FileOptions{

optional string java_package= 1;

optional string java_outer_classname= 8;

optional bool java_multiple_files= 10;

optional bool java_generate_equals_and_hash= 20;

optional bool java_string_check_utf8= 27;

optional FileOptions.OptimizeMode optimize_for= 9;

optional string go_package= 11;

optional bool cc_generic_services= 16;

optional bool java_generic_services= 17;

optional bool py_generic_services= 18;

optional bool deprecated= 23;

optional bool cc_enable_arenas= 31;

optional string objc_class_prefix= 36;

optional string csharp_namespace= 37;

optional string swift_prefix= 39;

optional string php_class_prefix= 40;

optional string php_namespace= 41;

optional string php_metadata_namespace= 44;

optional string ruby_package= 45;

optional FeatureSet features= 50;

repeated UninterpretedOption uninterpreted_option= 999;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message KindBlockIndex{

optional string output_type= 1;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message DeployResponse{

optional DeploymentStatus status= 1;

optional string deployment_id= 2;

repeated DeployResponse.ServicesEntry services= 3;

optional string reason= 4;

optional string motd= 5;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message UpdateResponse{

optional DeploymentStatus status= 1;

repeated UpdateResponse.ServicesEntry services= 2;

optional string reason= 3;

optional string motd= 4;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message RemoveRequest{

optional string deployment_id= 1;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Block{

optional string previous_blockhash= 1;

optional string blockhash= 2;

optional uint64 parent_slot= 3;

repeated ConfirmedTransaction transactions= 4;

repeated Reward rewards= 5;

optional UnixTimestamp block_time= 6;

optional BlockHeight block_height= 7;

optional uint64 slot= 20;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Reward{

optional string pubkey= 1;

optional int64 lamports= 2;

optional uint64 post_balance= 3;

optional RewardType reward_type= 4;

optional string commission= 5;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message OneofDescriptorProto{

optional string name= 1;

optional OneofOptions options= 2;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message FieldOptions{

optional FieldOptions.CType ctype= 1;

optional bool packed= 2;

optional FieldOptions.JSType jstype= 6;

optional bool lazy= 5;

optional bool unverified_lazy= 15;

optional bool deprecated= 3;

optional bool weak= 10;

optional bool debug_redact= 16;

optional FieldOptions.OptionRetention retention= 17;

repeated FieldOptions.OptionTargetType targets= 19;

repeated FieldOptions.EditionDefault edition_defaults= 20;

optional FeatureSet features= 21;

optional FieldOptions.FeatureSupport feature_support= 22;

repeated UninterpretedOption uninterpreted_option= 999;

}

[Back to sf.substreams.internal.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Failed{

optional string reason= 1;

repeated string logs= 2;

optional bool logs_truncated= 3;

}

[Back to sf.substreams.internal.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ProcessRangeResponse{

oneof type{

optional Failed failed= 4;

optional Completed completed= 5;

optional Update update= 6;

}

[Back to sf.firehose.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message InfoResponse{

optional string chain_name= 1;

repeated string chain_name_aliases= 2;

optional uint64 first_streamable_block_num= 3;

optional string first_streamable_block_id= 4;

optional InfoResponse.BlockIdEncoding block_id_encoding= 5;

repeated string block_features= 10;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message StoreModuleOutput{

optional string name= 1;

repeated StoreDelta debug_store_deltas= 2;

optional OutputDebugInfo debug_info= 10;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Module{

optional string name= 1;

oneof kind{

optional Module.KindMap kind_map= 2;

optional Module.KindStore kind_store= 3;

optional Module.KindBlockIndex kind_block_index= 10;

}

optional uint32 binary_index= 4;

optional string binary_entrypoint= 5;

repeated Module.Input inputs= 6;

optional Module.Output output= 7;

optional uint64 initial_block= 8;

optional Module.BlockFilter block_filter= 9;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message BlockFilter{

optional string module= 1;

oneof query{

optional string query_string= 2;

optional Module.QueryFromParams query_from_params= 3;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message InitialSnapshotComplete{

optional string cursor= 1;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ModuleStats{

optional string name= 1;

optional uint64 total_processed_block_count= 2;

optional uint64 total_processing_time_ms= 3;

repeated ExternalCallMetric external_call_metrics= 4;

optional uint64 total_store_operation_time_ms= 5;

optional uint64 total_store_read_count= 6;

optional uint64 total_store_write_count= 10;

optional uint64 total_store_deleteprefix_count= 11;

optional uint64 store_size_bytes= 12;

optional uint64 total_store_merging_time_ms= 13;

optional bool store_currently_merging= 14;

optional uint64 highest_contiguous_block= 15;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message StoreDelta{

optional StoreDelta.Operation operation= 1;

optional uint64 ordinal= 2;

optional string key= 3;

optional bytes old_value= 4;

optional bytes new_value= 5;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Package{

repeated.google.protobuf.FileDescriptorProto proto_files= 1;

optional uint64 version= 5;

optional Modules modules= 6;

repeated ModuleMetadata module_meta= 7;

repeated PackageMetadata package_meta= 8;

optional string network= 9;

optional.google.protobuf.Any sink_config= 10;

optional string sink_module= 11;

optional bytes image= 12;

repeated Package.NetworksEntry networks= 13;

repeated Package.BlockFiltersEntry block_filters= 14;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message RemoveResponse{

optional DeploymentStatus previous_status= 1;

}

[Back to sf.firehose.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Cursor{

optional string cursor= 1;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Request{

optional int64 start_block_num= 1;

optional string start_cursor= 2;

optional uint64 stop_block_num= 3;

optional bool final_blocks_only= 4;

optional bool production_mode= 5;

optional string output_module= 6;

optional.sf.substreams.v1.Modules modules= 7;

repeated string debug_initial_store_snapshot_for_modules= 10;

optional bool noop_mode= 11;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message StoreDelta{

optional StoreDelta.Operation operation= 1;

optional uint64 ordinal= 2;

optional string key= 3;

optional bytes old_value= 4;

optional bytes new_value= 5;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message FileDescriptorSet{

repeated FileDescriptorProto file= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ExtensionRangeOptions{

repeated UninterpretedOption uninterpreted_option= 999;

repeated ExtensionRangeOptions.Declaration declaration= 2;

optional FeatureSet features= 50;

optional ExtensionRangeOptions.VerificationState verification= 3;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message FeatureSupport{

optional Edition edition_introduced= 1;

optional Edition edition_deprecated= 2;

optional string deprecation_warning= 3;

optional Edition edition_removed= 4;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message FeatureSet{

optional FeatureSet.FieldPresence field_presence= 1;

optional FeatureSet.EnumType enum_type= 2;

optional FeatureSet.RepeatedFieldEncoding repeated_field_encoding= 3;

optional FeatureSet.Utf8Validation utf8_validation= 4;

optional FeatureSet.MessageEncoding message_encoding= 5;

optional FeatureSet.JsonFormat json_format= 6;

}

[Back to sf.substreams](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message FieldOptions{

optional bool load_from_file= 1;

optional bool zip_from_folder= 2;

}

[Back to sf.substreams.internal.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ModuleOutput{

optional string module_name= 1;

oneof data{

optional.google.protobuf.Any map_output= 2;

optional.sf.substreams.v1.StoreDeltas store_deltas= 3;

}

repeated string logs= 4;

optional bool debug_logs_truncated= 5;

optional bool cached= 6;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message TransactionError{

optional bytes err= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Declaration{

optional int32 number= 1;

optional string full_name= 2;

optional string type= 3;

optional bool reserved= 5;

optional bool repeated= 6;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ListResponse{

repeated DeploymentWithStatus deployments= 1;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message DeploymentWithStatus{

optional string id= 1;

optional DeploymentStatus status= 2;

optional string reason= 3;

optional PackageInfo package_info= 4;

optional SinkProgress progress= 5;

optional string motd= 6;

}

[Back to sf.substreams.internal.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ModuleStats{

optional string name= 1;

optional uint64 processing_time_ms= 2;

optional uint64 store_operation_time_ms= 3;

optional uint64 store_read_count= 4;

repeated ExternalCallMetric external_call_metrics= 5;

optional uint64 store_write_count= 10;

optional uint64 store_deleteprefix_count= 11;

optional uint64 store_size_bytes= 12;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Stage{

repeated string modules= 1;

repeated BlockRange completed_ranges= 2;

}

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message UnixTimestamp{

optional int64 timestamp= 1;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message FieldDescriptorProto{

optional string name= 1;

optional int32 number= 3;

optional FieldDescriptorProto.Label label= 4;

optional FieldDescriptorProto.Type type= 5;

optional string type_name= 6;

optional string extendee= 2;

optional string default_value= 7;

optional int32 oneof_index= 9;

optional string json_name= 10;

optional FieldOptions options= 8;

optional bool proto3_optional= 17;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message BlockFiltersEntry{

optional string key= 1;

optional string value= 2;

}

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message ServicesEntry{

optional string key= 1;

optional string value= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message OutputDebugInfo{

repeated string logs= 1;

optional bool logs_truncated= 2;

optional bool cached= 3;

}

[Back to sf.substreams.internal.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message WasmExtensionConfigsEntry{

optional string key= 1;

optional string value= 2;

}

[Back to sf.substreams.internal.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message Update{

optional uint64 duration_ms= 1;

optional uint64 processed_blocks= 2;

optional uint64 total_bytes_read= 3;

optional uint64 total_bytes_written= 4;

repeated ModuleStats modules_stats= 5;

}

[Back to sf.firehose.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message BlockHashAndNumber{

optional uint64 num= 1;

optional string hash= 2;

}

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message MapModuleOutput{

optional string name= 1;

optional.google.protobuf.Any map_output= 2;

optional OutputDebugInfo debug_info= 10;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message MethodOptions{

optional bool deprecated= 33;

optional MethodOptions.IdempotencyLevel idempotency_level= 34;

optional FeatureSet features= 35;

repeated UninterpretedOption uninterpreted_option= 999;

}

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

message PackageMetadata{

optional string version= 1;

optional string url= 2;

optional string name= 3;

optional string doc= 4;

optional string description= 5;

}

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

VerificationState

DECLARATION= 0;

UNVERIFIED= 1;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

OptimizeMode

SPEED= 1;

CODE_SIZE= 2;

LITE_RUNTIME= 3;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

OptionTargetType

TARGET_TYPE_UNKNOWN= 0;

TARGET_TYPE_FILE= 1;

TARGET_TYPE_EXTENSION_RANGE= 2;

TARGET_TYPE_MESSAGE= 3;

TARGET_TYPE_FIELD= 4;

TARGET_TYPE_ONEOF= 5;

TARGET_TYPE_ENUM= 6;

TARGET_TYPE_ENUM_ENTRY= 7;

TARGET_TYPE_SERVICE= 8;

TARGET_TYPE_METHOD= 9;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

Semantic

NONE= 0;

SET= 1;

ALIAS= 2;

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

Mode

UNSET= 0;

GET= 1;

DELTAS= 2;

[Back to sf.substreams.internal.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

WASMModuleType

WASM_MODULE_TYPE_UNSPECIFIED= 0;

WASM_MODULE_TYPE_RPC_CALL= 1;

[Back to sf.firehose.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

BlockIdEncoding

BLOCK_ID_ENCODING_UNSET= 0;

BLOCK_ID_ENCODING_HEX= 1;

BLOCK_ID_ENCODING_0X_HEX= 2;

BLOCK_ID_ENCODING_BASE58= 3;

BLOCK_ID_ENCODING_BASE64= 4;

BLOCK_ID_ENCODING_BASE64URL= 5;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

MessageEncoding

MESSAGE_ENCODING_UNKNOWN= 0;

LENGTH_PREFIXED= 1;

DELIMITED= 2;

[Back to sf.firehose.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

ForkStep

STEP_UNSET= 0;

STEP_NEW= 1;

STEP_UNDO= 2;

STEP_FINAL= 3;

[Back to sf.substreams.rpc.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

Operation

UNSET= 0;

CREATE= 1;

UPDATE= 2;

DELETE= 3;

[Back to sf.substreams.internal.v2](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

Type

SET= 0;

SET_BYTES= 1;

SET_IF_NOT_EXISTS= 2;

SET_BYTES_IF_NOT_EXISTS= 3;

APPEND= 4;

DELETE_PREFIX= 5;

SET_MAX_BIG_INT= 6;

SET_MAX_INT64= 7;

SET_MAX_FLOAT64= 8;

SET_MAX_BIG_DECIMAL= 9;

SET_MIN_BIG_INT= 10;

SET_MIN_INT64= 11;

SET_MIN_FLOAT64= 12;

SET_MIN_BIG_DECIMAL= 13;

SUM_BIG_INT= 14;

SUM_INT64= 15;

SUM_FLOAT64= 16;

SUM_BIG_DECIMAL= 17;

SET_SUM_INT64= 18;

SET_SUM_FLOAT64= 19;

SET_SUM_BIG_INT= 20;

SET_SUM_BIG_DECIMAL= 21;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

Label

LABEL_OPTIONAL= 1;

LABEL_REPEATED= 3;

LABEL_REQUIRED= 2;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

CType

STRING= 0;

CORD= 1;

STRING_PIECE= 2;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

FieldPresence

FIELD_PRESENCE_UNKNOWN= 0;

EXPLICIT= 1;

IMPLICIT= 2;

LEGACY_REQUIRED= 3;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

EnumType

ENUM_TYPE_UNKNOWN= 0;

OPEN= 1;

CLOSED= 2;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

Utf8Validation

UTF8_VALIDATION_UNKNOWN= 0;

VERIFY= 2;

NONE= 3;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

JsonFormat

JSON_FORMAT_UNKNOWN= 0;

ALLOW= 1;

LEGACY_BEST_EFFORT= 2;

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

UpdatePolicy

UPDATE_POLICY_UNSET= 0;

UPDATE_POLICY_SET= 1;

UPDATE_POLICY_SET_IF_NOT_EXISTS= 2;

UPDATE_POLICY_ADD= 3;

UPDATE_POLICY_MIN= 4;

UPDATE_POLICY_MAX= 5;

UPDATE_POLICY_APPEND= 6;

UPDATE_POLICY_SET_SUM= 7;

[Back to sf.substreams.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

Operation

UNSET= 0;

CREATE= 1;

UPDATE= 2;

DELETE= 3;

[Back to sf.solana.type.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

RewardType

Unspecified= 0;

Fee= 1;

Rent= 2;

Staking= 3;

Voting= 4;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

Type

TYPE_DOUBLE= 1;

TYPE_FLOAT= 2;

TYPE_INT64= 3;

TYPE_UINT64= 4;

TYPE_INT32= 5;

TYPE_FIXED64= 6;

TYPE_FIXED32= 7;

TYPE_BOOL= 8;

TYPE_STRING= 9;

TYPE_GROUP= 10;

TYPE_MESSAGE= 11;

TYPE_BYTES= 12;

TYPE_UINT32= 13;

TYPE_ENUM= 14;

TYPE_SFIXED32= 15;

TYPE_SFIXED64= 16;

TYPE_SINT32= 17;

TYPE_SINT64= 18;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

JSType

JS_NORMAL= 0;

JS_STRING= 1;

JS_NUMBER= 2;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

OptionRetention

RETENTION_UNKNOWN= 0;

RETENTION_RUNTIME= 1;

RETENTION_SOURCE= 2;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

IdempotencyLevel

IDEMPOTENCY_UNKNOWN= 0;

NO_SIDE_EFFECTS= 1;

IDEMPOTENT= 2;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

RepeatedFieldEncoding

REPEATED_FIELD_ENCODING_UNKNOWN= 0;

PACKED= 1;

EXPANDED= 2;

[Back to google.protobuf](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

Edition

EDITION_UNKNOWN= 0;

EDITION_LEGACY= 900;

EDITION_PROTO2= 998;

EDITION_PROTO3= 999;

EDITION_2023= 1000;

EDITION_2024= 1001;

EDITION_1_TEST_ONLY= 1;

EDITION_2_TEST_ONLY= 2;

EDITION_99997_TEST_ONLY= 99997;

EDITION_99998_TEST_ONLY= 99998;

EDITION_99999_TEST_ONLY= 99999;

EDITION_MAX= 2147483647;

[Back to sf.substreams.sink.service.v1](https://substreams.dev/packages/solana-accounts-foundational/v0.1.1#)

enum

DeploymentStatus

UNKNOWN= 0;

RUNNING= 1;

FAILING= 2;

PAUSED= 3;

STOPPED= 4;

STARTING= 5;

PAUSING= 6;

STOPPING= 7;

REMOVING= 8;

RESUMING= 9;

![Image 17: Protobuf](https://substreams.dev/static/images/protobuf_icon.png)

Protobuf Docs Explorer

 





[Home](https://substreams.dev/)[Packages](https://substreams.dev/packages)[Docs](https://docs.substreams.dev/)

© 2026 StreamingFast Platform Inc. All rights reserved.

[Privacy Policy](https://www.streamingfast.io/privacy-policy)[Terms of Service](https://www.streamingfast.io/terms-of-service)


---
*Extraction via API Jina Reader — 22 Avril 2026*
