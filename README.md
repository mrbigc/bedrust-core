<p align="center">
  <img src="assets/logo.png" alt="BEDRUST" width="132" />
</p>

<h1 align="center">BEDRUST</h1>

<p align="center">
  A Minecraft Bedrock Edition 1.26.70 server engine written in safe Rust.
</p>

<p align="center">
  <a href="https://github.com/mrbigc/bedrust-core/releases">
    <img src="https://img.shields.io/badge/release-v0.1.0-orange.svg" alt="Release v0.1.0" />
  </a>
  <img src="https://img.shields.io/badge/bedrust--api-v1.0.0-purple.svg" alt="bedrust-api v1.0.0" />
  <img src="https://img.shields.io/badge/bedrock-1.26.70%20(proto%202259)-green.svg" alt="Bedrock 1.26.70" />
  <img src="https://img.shields.io/badge/rust-1.80%2B-blue.svg" alt="Rust 1.80+" />
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/license-MIT%20%7C%20Apache--2.0-lightgrey.svg" alt="License" />
  </a>
</p>

Bedrust (`bedrust-core`) is a Minecraft Bedrock Edition `1.26.70` (protocol `2259`) server engine built for custom servers. It handles transport, chunk streaming, authentication, block and inventory state, and combat in core, while gamemodes, minigames and lobbies.

## Quick start

Download a build from [Releases](https://github.com/mrbigc/bedrust-core/releases) (`v0.1.0`), extract it, and start the binary.

| Platform | Archive |
| --- | --- |
| Windows (`x86_64`) | `bedrust-core-windows-x86_64.zip` |
| Linux (`x86_64`) | `bedrust-core-linux-x86_64.tar.gz` |
| Linux (`aarch64` / ARM64) | `bedrust-core-linux-aarch64.tar.gz` |
| macOS (Apple Silicon) | `bedrust-core-macos-aarch64.tar.gz` |
| macOS (Intel) | `bedrust-core-macos-x86_64.tar.gz` |

On Windows, run `bedrust-core.exe`. On Linux or macOS:

```bash
chmod +x bedrust-core
./bedrust-core
```

First launch creates `bedrust.conf`, `worlds/`, `plugins/`, and `resource_packs/`. Connect from Minecraft Bedrock `1.26.70` to `127.0.0.1:19132`, or open [TUTORIAL.html](TUTORIAL.html) for the offline guide.

### Docker or source build

```bash
# Docker
docker build -t bedrust .
docker run --rm -p 19132:19132/udp -p 19132:19132/tcp \
  -v "$(pwd)/worlds:/app/worlds" \
  -v "$(pwd)/plugins:/app/plugins" \
  bedrust

# From source (Rust 1.80+)
git clone https://github.com/mrbigc/bedrust-core.git
cd bedrust-core
cargo build --release -p bedrust-core
./target/release/bedrust-core
```

## Configuration

Edit `bedrust.conf` in the server directory:

```ini
server-name=bedrust-core Server
world-name=bedrust-core World
server-port=19132
gamemode=survival
max-players=20
transport-mode=dual
online-mode=false
verbose=false
```

Set `online-mode=true` on public servers to verify Xbox Live OpenID Connect tokens (RS256 via Mojang JWKS). Keep `online-mode=false` for local testing.

## Core engine

- Dual NetherNet (WebRTC ICE, DTLS 1.2, SCTP) and RakNet v11 UDP transport on port `19132`.
- Bedrock `1.26.70` (protocol `2259`) wire codecs with Snappy compression, single-pass broadcast batching, and bounded decompression.
- Compile-time FNV-1a block-state hashing (`const fn`) for all 28 core blocks, cached `CreativeContent` packets, multi-threaded chunk encoding, and async disk I/O for chunks and player profiles (`.rmck` / `.rmcp`).
- Creative inventory catalog (`CreativeCatalog`) with 25 vanilla blocks across Construction, Nature, and Items plus `minecraft:bone_meal`, backed by `ItemStackRequest` (`v2259` 4-byte LE `stack_net_id`) and `ItemStackResponse`.
- Survival block breaking with `requires_tool` drop checks, `StopDestroyBlock` handling, and `UpdateBlock` resync on indestructible blocks.
- Anti-duplication guards on `ItemStackRequest` and container transactions: exact Survival item-conservation checks across all 36 slots, cursor, and drops, strict `stack_net_id` validation, and bounded per-packet request/action limits.
- Base gameplay and admin tools: dropped item physics and merging, PvP knockback, fall and void damage, natural health regeneration, weather, status effects, resource pack streaming, and interactive console commands (`help`, `list`, `pl`, `say`, `time`, `weather`, `op`/`deop`, `ban`/`unban`, `whitelist`, `save`, `kick`, `version`, `stop`). Built-in `/gamemode` is intentionally omitted so plugins can define their own gamemode rules via `PluginAction::SetGameMode`.

## Plugin API (`bedrust-api` v1.0.0)

Bedrust supports both native Rust plugins (`bedrust-api`) and sandboxed WebAssembly (`.wasm`) plugins running inside a fuel-metered `wasmi` runtime. Drop `.wasm` files into `plugins/` and restart, or use a hot-reload plugin to load and rebuild live.

The plugin surface is modeled around event hooks and high-level actions similar to `@minecraft/server`:

- 21 lifecycle events (`ServerLifecycleEvent` / `PlayerHandler`): join, quit, chat, commands, block break and place, block and entity interaction, movement, sneak/sprint toggles, hotbar slot change, item drop and pickup, PvP attack, death, respawn, form responses, HTTP responses, inter-plugin messages (`PluginMessage`), and raw packet interception (`RawPacketReceived`).
- Inventory and creative actions: `GiveItem`, `SetInventorySlot`, `RemoveItem`, `ClearInventory`, and `RegisterCreativeItem` (adds items to the Creative catalog and broadcasts updates to online players).
- Player, world, and ability actions: `SetGameMode`, `SetAbility`, `Teleport`, `TeleportWorld`, `SetVelocity`, `SetHealth`, `SetHunger`, `DamagePlayer`, `AddEffect`, `SetBlock`, `SetBlockIn`, `CreateWorld`, `UnloadWorld`, `SetTime`, `SetWeather`, `SetPlayerTag`, `SetWorldProperty`, and `EmitPluginMessage`.
- UI, entities, and networking: chat, titles, action bars, boss bars, scoreboards, forms, sounds, particles, NPCs/holograms (`SpawnEntity`, `MoveEntity`, `SetEntityName`, `RemoveEntity`), non-blocking HTTP requests, per-plugin `config.toml`, and raw Bedrock `1.26.70` packet send/broadcast.

See [examples/welcome_plugin](examples/welcome_plugin/src/lib.rs) and [TUTORIAL.html](TUTORIAL.html) for working plugin code.

## Workspace and testing

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo test --workspace
cargo run --release -p bedrust-bench
```

## License

Dual-licensed under MIT or Apache-2.0. See [LICENSE](LICENSE).
