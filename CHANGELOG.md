# Changelog

## v0.1.0

Release `0.1.0` of Bedrust (`bedrust-core`) for Minecraft Bedrock Edition `1.26.70` (protocol `2259`), paired with `bedrust-api` `v1.0.0`.

### Creative inventory and vanilla blocks
- Rebuilt the Creative inventory system around a bounded `CreativeCatalog` (`bedrust-item`) with `CreativeCategory`, `CreativeGroup`, `CreativeIcon`, and `CreativeItem`.
- Aligned `CreativeContentPacket` (`0x91`), `ItemRegistryPacket` (`0xA2` with `version` and vanilla `1.26.70` entries), and `ItemStackSlotInfo` (`stack_net_id` encoded as fixed 4-byte little-endian `i32`) to Bedrock `1.26.70`.
- Added 20 vanilla blocks alongside Bedrock, Dirt, and Grass Block (Stone, Cobblestone, Oak Planks, Sand, Gravel, Oak Log, Oak Leaves, Glass, White Wool, Gold Block, Iron Block, Bricks, Bookshelf, Obsidian, Diamond Block, Ice, Snow, Netherrack, Glowstone, Stone Bricks, Emerald Block, Coal Block, and White Concrete) with their `1.26.70` FNV-1a block-state hashes, hardness, light emission, and drop rules.
- Organized the Creative catalog into Construction, Nature (including `minecraft:bone_meal`), and Items, excluding `minecraft:air` and `minecraft:water`.

### Survival block breaking and anti-duplication
- Fixed `StopDestroyBlock` (`action = 2`) so releasing mouse click stops cracking instead of breaking blocks early in Survival.
- Added `BlockProperties::can_harvest_with` so blocks with `requires_tool = true` do not drop items when broken by hand, and resynced indestructible blocks with `UpdateBlock` (flags `0x0B`).
- Added a Survival item-conservation check (`before_totals == after_totals + drops`) on `ItemStackRequest` using a stack-allocated 37-slot table, plus strict `stack_net_id` validation (`verify_slot_net_id`) and bounded request/action caps (64 per packet / 64 per request).
- Prevented non-block items from being placed into the world.

### Performance and core cleanup
- Converted `bedrock_network_block_hash` and `to_bedrock_network_hash` to streaming `const fn` with compile-time precomputed hashes for all 28 core blocks (zero heap allocations).
- Marked `block_properties` as `const fn`, derived `Copy` on `ItemStack`, and cached the built `CreativeContentPacket` on `ServerEngine`.
- Removed the built-in `/gamemode` command from `bedrust-command` and `bedrust-core` so servers implement gamemode commands through plugins using `PluginAction::SetGameMode`.

### Plugin API (`bedrust-api` v1.0.0)
- Added 9 new lifecycle events (`PlayerMove`, `PlayerInteractBlock`, `PlayerInteractEntity`, `PlayerToggleSneak`, `PlayerToggleSprint`, `ItemDrop`, `ItemPickup`, `PlayerHotbarChange`, and `PluginMessage`) alongside existing join, quit, chat, block, combat, form, command, HTTP, and raw packet hooks.
- Added high-level plugin actions: `SetInventorySlot`, `RemoveItem`, `RegisterCreativeItem`, `SetWorldProperty`, `EmitPluginMessage`, and `SetAbility`.
- Re-exported all 28 core block constants and `CreativeCatalog` types through `bedrust-api`.
- Includes dual NetherNet (WebRTC) and RakNet v11 transport, Snappy compression, Xbox Live OIDC + offline-dev auth, multi-world support, NPCs/holograms, non-blocking HTTP, sandboxed `.wasm` plugin runtime (`wasmi`), and offline [TUTORIAL.html](TUTORIAL.html).
