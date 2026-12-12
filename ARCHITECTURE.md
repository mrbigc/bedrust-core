# BEDRUST CORE architecture

BEDRUST CORE is organized as an 18-crate Rust workspace under `crates/`. Short folder names (`crates/net`, `crates/protocol`, `crates/world`) map to `bedrust-core-*` Cargo packages.

## Architectural principles

1. Transport independence: Bedrock networking (`crates/net`) stays separate from gameplay (`crates/gameplay`, `crates/world`).
2. Protocol isolation: packet encoding and decoding (`crates/protocol`) stay separate from world logic and transport details.
3. No circular dependencies: crate dependencies form a strict directed acyclic graph (DAG).
4. Bounded resources: network queues, packet buffers, decompression outputs, and NBT parsers enforce explicit capacity limits.
5. Linux-first target: socket options, CI, and container packaging target Linux first, with Windows supported for local development and testing.

## Module map

| Directory | Crate | Responsibility |
|---|---|---|
| `crates/config` | `bedrust-config` | Server configuration parsing, validation, defaults |
| `crates/net` | `bedrust-net` | Transport trait, UDP, RakNet v11, NetherNet HTTP + WebRTC |
| `crates/protocol` | `bedrust-protocol` | Bedrock `1.26.70` packet codecs, VarInt/VarLong, batching, compression, NBT, state machine |
| `crates/auth` | `bedrust-auth` | Login flow, Xbox Live ES384 JWT verification, ECDH P-384, AES-256-CTR |
| `crates/core` | `bedrust-core` | Server lifecycle, 20 TPS tick scheduler, event wiring, runnable binary |
| `crates/block` | `bedrust-block` | Block definitions and canonical Bedrock FNV-1a 32-bit network hashes |
| `crates/item` | `bedrust-item` | Item definitions, 36-slot inventory, transactional crafting |
| `crates/chunk` | `bedrust-chunk` | Chunk coordinates, 16x16x16 subchunks, Bedrock v8 paletted network encoding |
| `crates/world` | `bedrust-world` | Bounded chunk cache, `FlatWorldGenerator`, pluggable `ChunkGenerator` trait |
| `crates/entity` | `bedrust-entity` | Entity registry, physics, projectiles, bounded A* pathfinding |
| `crates/player` | `bedrust-player` | Player state, movement validation, game modes |
| `crates/gameplay` | `bedrust-gameplay` | Survival rules, block break/place, damage, hunger, death, respawn |
| `crates/command` | `bedrust-command` | Command parser, dispatch, registry |
| `crates/permission` | `bedrust-permission` | Wildcard permission evaluation |
| `crates/storage` | `bedrust-storage` | Atomic checksum-verified world and player persistence |
| `crates/plugin` | `bedrust-plugin` | Plugin trait and cancellable lifecycle event bus |
| `crates/test` | `bedrust-test` | Cross-module integration tests and 5,000-iteration protocol fuzzer |
| `crates/bench` | `bedrust-bench` | Release-mode performance benchmarks |

## High-level layering (DAG)

```
bedrust-config
      │
      ├──► bedrust-net (Transport: UDP / RakNet v11 / NetherNet WebRTC)
      │         │
      │         ▼
      ├──► bedrust-protocol (Codecs, Batching, Compression, NBT, State Machine)
      │         │
      │         ▼
      ├──► bedrust-auth (Login, ES384 JWT, ECDH, AES-256-CTR)
      │
      ├──► bedrust-block ──► bedrust-chunk ──► bedrust-world ──► bedrust-storage
      │
      ├──► bedrust-item ──► bedrust-entity ──► bedrust-player ──► bedrust-gameplay
      │
      └──► bedrust-core (ServerEngine, 20 TPS Tick Loop, Commands, Permissions, Plugins)
```

`bedrust-test` and `bedrust-bench` depend on the crates under test. Production crates never depend on test or benchmark crates.
