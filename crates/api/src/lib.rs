//! # Bedrust Plugin API (`bedrust-api`)
//!
//! Safe Rust API for building custom Bedrust server plugins.
//!
//! ## Quick Start
//! ```rust
//! use bedrust_api::prelude::*;
//!
//! struct WelcomePlugin;
//!
//! impl PlayerHandler for WelcomePlugin {
//!     fn handle_chat(&mut self, _player: &str, message: &str) -> EventOutcome {
//!         if message.contains("forbidden") {
//!             EventOutcome::Cancel
//!         } else {
//!             EventOutcome::Allow
//!         }
//!     }
//! }
//! ```

pub mod toml_config;

use std::collections::VecDeque;

pub use crate::toml_config::{TomlConfig, TomlValue};

/// Current Bedrust Plugin API semantic version.
pub const API_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Supported Minecraft Bedrock Edition game version.
pub const BEDROCK_VERSION: &str = "1.26.70";
/// Supported Minecraft Bedrock Edition protocol version.
pub const PROTOCOL_VERSION: i32 = 2259;

/// Core block types, runtime IDs, and hardness/drop properties.
pub mod block {
    pub use bedrust_block::{
        bedrock_network_block_hash, block_properties, lookup_block, lookup_block_by_name,
        to_bedrock_network_hash, BlockDefinition, BlockProperties, BlockRuntimeId, BlockStateVal,
        ToolKind, BLOCK_AIR, BLOCK_BEDROCK, BLOCK_BOOKSHELF, BLOCK_BRICK_BLOCK, BLOCK_COAL_BLOCK,
        BLOCK_COBBLESTONE, BLOCK_DIAMOND_BLOCK, BLOCK_DIRT, BLOCK_EMERALD_BLOCK, BLOCK_GLASS,
        BLOCK_GLOWSTONE, BLOCK_GOLD_BLOCK, BLOCK_GRASS, BLOCK_GRAVEL, BLOCK_ICE, BLOCK_IRON_BLOCK,
        BLOCK_NETHERRACK, BLOCK_OAK_LEAVES, BLOCK_OAK_LOG, BLOCK_OAK_PLANKS, BLOCK_OBSIDIAN,
        BLOCK_SAND, BLOCK_SNOW, BLOCK_STONE, BLOCK_STONE_BRICKS, BLOCK_WATER, BLOCK_WHITE_CONCRETE,
        BLOCK_WHITE_WOOL, CORE_BLOCKS,
    };
}

/// Chunk coordinates and subchunk primitives.
pub mod chunk {
    pub use bedrust_chunk::{Chunk, ChunkPos, OVERWORLD_MIN_Y, SUBCHUNK_DIM};
}

/// Custom world generation traits and default generators.
pub mod world {
    pub use bedrust_world::{ChunkGenerator, Dimension, FlatWorldGenerator, WeatherKind};
}

/// Player state, profiles, forms UI, and HUD primitives.
pub mod player {
    pub use bedrust_player::{
        now_unix_secs, BossBar, CustomForm, FormElement, GameMode, MenuForm, ModalForm, Player,
        PlayerProfile, Scoreboard, TitleMessage, Vec3,
    };
}

/// Inventory, creative catalog, and item stack types.
pub mod item {
    pub use bedrust_item::{
        CreativeCatalog, CreativeCatalogError, CreativeCategory, CreativeGroup, CreativeIcon,
        CreativeItem, Inventory, ItemStack, ITEM_BONE_MEAL,
    };
}

/// Commands and permission sets.
pub mod command {
    pub use bedrust_command::{CommandError, CommandRegistry};
    pub use bedrust_permission::PermissionSet;
}

/// Plugin traits, per-hook `PlayerHandler`, and lifecycle events.
pub mod plugin {
    pub use bedrust_plugin::{
        EventOutcome, HandlerPlugin, PlayerHandler, Plugin, PluginManager, ServerLifecycleEvent,
    };
}

/// Storage backend traits for custom world/player persistence adapters.
pub mod storage {
    pub use bedrust_storage::{
        ChunkStore, PlayerDataBackend, SavedPlayerData, StorageError, WorldMetadata,
    };
}

/// Full Bedrock `1.26.70` (protocol `2259`) packet codecs, NBT, and raw binary reader/writer.
/// Plugins can construct, encode, or intercept **any** Bedrock packet using these primitives.
pub mod protocol {
    pub use bedrust_protocol::codec::{ProtoError, ProtoReader, ProtoWriter};
    pub use bedrust_protocol::header::PacketHeader;
    pub use bedrust_protocol::{
        BatchConfig, BedrockPacket, CompressionAlgorithm, NbtTag, PacketBatch, UiPacket,
    };

    /// Encodes a raw Bedrock packet by prepending a `PacketHeader` for `packet_id` before `body`.
    pub fn encode_raw_packet(packet_id: u16, body: &[u8]) -> Result<Vec<u8>, ProtoError> {
        let mut w = ProtoWriter::with_max_capacity(body.len().saturating_add(16));
        PacketHeader::new(packet_id).encode(&mut w)?;
        w.write_bytes(body)?;
        Ok(w.into_bytes())
    }
}

/// Custom block definition registered by a plugin at runtime.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomBlockDef {
    pub runtime_id: u32,
    pub identifier: String,
    pub hardness: f32,
    pub solid: bool,
}

/// Custom item definition registered by a plugin at runtime.
#[derive(Debug, Clone, PartialEq)]
pub struct CustomItemDef {
    pub item_id: u32,
    pub identifier: String,
    pub display_name: String,
    pub max_stack: u8,
}

/// Custom command definition registered by a plugin (auto-synced to Tab-complete).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomCommandDef {
    pub owner: String,
    pub name: String,
    pub description: String,
    pub permission: String,
    pub subcommands: Vec<String>,
    pub targets: Vec<String>,
}

/// Bounded registry of plugin-defined custom blocks, custom items, and custom commands.
#[derive(Debug, Default)]
pub struct CustomContentRegistry {
    blocks: Vec<CustomBlockDef>,
    items: Vec<CustomItemDef>,
    commands: Vec<CustomCommandDef>,
}

impl CustomContentRegistry {
    const MAX_CUSTOM_ENTRIES: usize = 512;

    pub fn register_block(
        &mut self,
        identifier: String,
        hardness: f32,
        solid: bool,
    ) -> Option<u32> {
        if self.blocks.len() >= Self::MAX_CUSTOM_ENTRIES || identifier.trim().is_empty() {
            return None;
        }
        let runtime_id = 1000 + self.blocks.len() as u32;
        self.blocks.push(CustomBlockDef {
            runtime_id,
            identifier,
            hardness: hardness.max(0.0),
            solid,
        });
        Some(runtime_id)
    }

    pub fn register_item(
        &mut self,
        identifier: String,
        display_name: String,
        max_stack: u8,
    ) -> Option<u32> {
        if self.items.len() >= Self::MAX_CUSTOM_ENTRIES || identifier.trim().is_empty() {
            return None;
        }
        let item_id = 2000 + self.items.len() as u32;
        self.items.push(CustomItemDef {
            item_id,
            identifier,
            display_name,
            max_stack: max_stack.clamp(1, 64),
        });
        Some(item_id)
    }

    pub fn register_command(
        &mut self,
        name: String,
        description: String,
        permission: String,
    ) -> bool {
        self.register_command_owned(String::new(), name, description, permission)
    }

    pub fn register_command_owned(
        &mut self,
        owner: String,
        name: String,
        description: String,
        permission: String,
    ) -> bool {
        let clean = name.trim().trim_start_matches('/').to_ascii_lowercase();
        if clean.is_empty() || self.commands.len() >= Self::MAX_CUSTOM_ENTRIES {
            return false;
        }
        if let Some(existing) = self.commands.iter_mut().find(|c| c.name == clean) {
            if existing.owner == owner {
                existing.description = description;
                existing.permission = permission;
                return true;
            }
            return false;
        }
        self.commands.push(CustomCommandDef {
            owner,
            name: clean,
            description,
            permission,
            subcommands: Vec::new(),
            targets: Vec::new(),
        });
        true
    }

    pub fn unregister_owner(&mut self, owner: &str) {
        if owner.is_empty() {
            return;
        }
        self.commands
            .retain(|c| !c.owner.eq_ignore_ascii_case(owner));
    }

    pub fn set_command_subcommands(&mut self, name: &str, subcommands: Vec<String>) -> bool {
        let clean = name.trim().trim_start_matches('/').to_ascii_lowercase();
        if let Some(cmd) = self.commands.iter_mut().find(|c| c.name == clean) {
            cmd.subcommands = subcommands
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .take(32)
                .collect();
            true
        } else {
            false
        }
    }

    /// Sets Tab-completion targets for a custom command's second argument (`[target]`).
    /// Special tokens: `"@plugins"` (loaded + discovered plugins) and `"@players"` (online players).
    pub fn set_command_targets(&mut self, name: &str, targets: Vec<String>) -> bool {
        let clean = name.trim().trim_start_matches('/').to_ascii_lowercase();
        if let Some(cmd) = self.commands.iter_mut().find(|c| c.name == clean) {
            cmd.targets = targets
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .take(64)
                .collect();
            true
        } else {
            false
        }
    }

    pub fn blocks(&self) -> &[CustomBlockDef] {
        &self.blocks
    }

    pub fn items(&self) -> &[CustomItemDef] {
        &self.items
    }

    pub fn commands(&self) -> &[CustomCommandDef] {
        &self.commands
    }

    pub fn find_command(&self, name: &str) -> Option<&CustomCommandDef> {
        self.commands
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(name))
    }
}

/// High-level actions that a plugin can enqueue for the server engine to execute.
#[derive(Debug, Clone, PartialEq)]
pub enum PluginAction {
    SendMessage {
        player_name: String,
        message: String,
    },
    Broadcast {
        message: String,
    },
    SendTitle {
        player_name: String,
        title: String,
        subtitle: Option<String>,
    },
    SendActionBar {
        player_name: String,
        text: String,
    },
    SendForm {
        player_name: String,
        form_id: u32,
        form_json: String,
    },
    SendScoreboard {
        player_name: String,
        objective: String,
        display_name: String,
        lines: Vec<String>,
    },
    ClearScoreboard {
        player_name: String,
        objective: String,
    },
    SendBossBar {
        player_name: String,
        title: String,
        health_percentage: f32,
    },
    SetBlock {
        x: i32,
        y: i32,
        z: i32,
        block_id: block::BlockRuntimeId,
    },
    SetWeather {
        weather: world::WeatherKind,
    },
    AddEffect {
        player_name: String,
        effect_id: i32,
        amplifier: i32,
        duration_ticks: i32,
        particles: bool,
    },
    Kick {
        player_name: String,
        reason: String,
    },
    Teleport {
        player_name: String,
        x: f32,
        y: f32,
        z: f32,
    },
    DamagePlayer {
        player_name: String,
        amount: f32,
    },
    SetGameMode {
        player_name: String,
        gamemode: player::GameMode,
    },
    SetHealth {
        player_name: String,
        health: f32,
    },
    SetHunger {
        player_name: String,
        hunger: u8,
    },
    SetTime {
        time: i32,
    },
    GiveItem {
        player_name: String,
        item_id: u32,
        count: u8,
    },
    ClearInventory {
        player_name: String,
    },
    PlaySound {
        player_name: Option<String>,
        sound: String,
        x: f32,
        y: f32,
        z: f32,
        volume: f32,
        pitch: f32,
    },
    SpawnParticle {
        player_name: Option<String>,
        particle: String,
        x: f32,
        y: f32,
        z: f32,
    },
    SpawnEntity {
        owner_plugin: String,
        world_name: String,
        entity_id: u64,
        entity_type: String,
        x: f32,
        y: f32,
        z: f32,
        yaw: f32,
        pitch: f32,
        nametag: String,
        invisible: bool,
    },
    MoveEntity {
        entity_id: u64,
        x: f32,
        y: f32,
        z: f32,
        yaw: f32,
        pitch: f32,
    },
    SetEntityName {
        entity_id: u64,
        nametag: String,
    },
    RemoveEntity {
        entity_id: u64,
    },
    HttpRequest {
        plugin_name: String,
        request_id: u32,
        method: String,
        url: String,
        body: String,
        content_type: String,
    },
    CreateWorld {
        name: String,
        generator: String,
    },
    UnloadWorld {
        name: String,
    },
    TeleportWorld {
        player_name: String,
        world_name: String,
        x: f32,
        y: f32,
        z: f32,
    },
    SetBlockIn {
        world_name: String,
        x: i32,
        y: i32,
        z: i32,
        runtime_id: u32,
    },
    SetPlayerTag {
        player_name: String,
        key: String,
        value: String,
    },
    LoadPlugin {
        requester: String,
        name: String,
    },
    UnloadPlugin {
        requester: String,
        name: String,
    },
    ReloadPlugin {
        requester: String,
        name: String,
    },
    SetVelocity {
        player_name: String,
        vx: f32,
        vy: f32,
        vz: f32,
    },
    SetOp {
        player_name: String,
        is_op: bool,
    },
    SendPacket {
        player_name: String,
        packet: Box<protocol::BedrockPacket>,
    },
    BroadcastPacket {
        packet: Box<protocol::BedrockPacket>,
    },
    SendRawPacket {
        player_name: String,
        packet_id: u16,
        payload: Vec<u8>,
    },
    BroadcastRawPacket {
        packet_id: u16,
        payload: Vec<u8>,
    },
    /// Directly sets or clears a player inventory slot (`0..36`), like `@minecraft/server` `Container.setItem`.
    SetInventorySlot {
        player_name: String,
        slot: u8,
        item_id: Option<u32>,
        count: u8,
    },
    /// Removes up to `count` of `item_id` from a player's inventory.
    RemoveItem {
        player_name: String,
        item_id: u32,
        count: u8,
    },
    /// Registers an item/block into the server's Creative catalog and syncs online players.
    RegisterCreativeItem {
        category: u8,
        item_id: u32,
        block_runtime_id: i32,
    },
    /// Sets a dynamic world property (`world.setDynamicProperty` equivalent).
    SetWorldProperty {
        key: String,
        value: String,
    },
    /// Broadcasts an inter-plugin message on `channel` (`system.sendScriptEvent` equivalent).
    EmitPluginMessage {
        channel: String,
        sender: String,
        payload: String,
    },
    /// Overrides a player's flight/instabuild/invulnerability/speed abilities directly.
    SetAbility {
        player_name: String,
        may_fly: bool,
        flying: bool,
        instabuild: bool,
        invulnerable: bool,
        walk_speed: f32,
        fly_speed: f32,
    },
}

/// Bounded queue for plugin-emitted actions (prevents unbounded memory growth).
#[derive(Debug, Default)]
pub struct ActionQueue {
    queue: VecDeque<PluginAction>,
    max_len: usize,
}

impl ActionQueue {
    pub fn new(max_len: usize) -> Self {
        Self {
            queue: VecDeque::with_capacity(max_len.min(256)),
            max_len: max_len.max(1),
        }
    }

    pub fn push(&mut self, action: PluginAction) -> bool {
        if self.queue.len() >= self.max_len {
            return false;
        }
        self.queue.push_back(action);
        true
    }

    pub fn pop(&mut self) -> Option<PluginAction> {
        self.queue.pop_front()
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

/// Ergonomic prelude for Bedrust plugin authors (`use bedrust_api::prelude::*;`).
pub mod prelude {
    pub use crate::block::{
        block_properties, BlockRuntimeId, BLOCK_AIR, BLOCK_BEDROCK, BLOCK_DIRT, BLOCK_GRASS,
        BLOCK_WATER,
    };
    pub use crate::chunk::{Chunk, ChunkPos};
    pub use crate::command::{CommandRegistry, PermissionSet};
    pub use crate::item::{Inventory, ItemStack};
    pub use crate::player::{
        BossBar, CustomForm, FormElement, GameMode, MenuForm, ModalForm, Player, PlayerProfile,
        Scoreboard, TitleMessage, Vec3,
    };
    pub use crate::plugin::{
        EventOutcome, HandlerPlugin, PlayerHandler, Plugin, PluginManager, ServerLifecycleEvent,
    };
    pub use crate::protocol::{
        encode_raw_packet, BedrockPacket, NbtTag, PacketHeader, ProtoReader, ProtoWriter, UiPacket,
    };
    pub use crate::world::{ChunkGenerator, FlatWorldGenerator, WeatherKind};
    pub use crate::{
        ActionQueue, CustomBlockDef, CustomCommandDef, CustomContentRegistry, CustomItemDef,
        PluginAction, TomlConfig, TomlValue, API_VERSION, BEDROCK_VERSION, PROTOCOL_VERSION,
    };
}

#[cfg(test)]
mod tests {
    use super::prelude::*;

    struct GuardPlugin;

    impl PlayerHandler for GuardPlugin {
        fn handle_attack(
            &mut self,
            _attacker: &str,
            _target: &str,
            _damage_tenths: u32,
        ) -> EventOutcome {
            EventOutcome::Cancel
        }
    }

    #[test]
    fn api_handler_and_action_queue_work_cleanly() {
        assert_eq!(API_VERSION, "1.0.0");
        assert_eq!(BEDROCK_VERSION, "1.26.70");
        assert_eq!(PROTOCOL_VERSION, 2259);

        let mut mgr = PluginManager::new(16);
        assert!(mgr.register_handler("guard", "0.1.0", GuardPlugin));
        assert_eq!(
            mgr.dispatch(&ServerLifecycleEvent::PlayerAttack {
                attacker_name: "Alice".to_string(),
                target_name: "Bob".to_string(),
                damage_tenths: 20,
            }),
            EventOutcome::Cancel
        );

        let mut actions = ActionQueue::new(2);
        assert!(actions.push(PluginAction::Broadcast {
            message: "Hello Bedrust!".to_string(),
        }));
        assert!(actions.push(PluginAction::SendActionBar {
            player_name: "Alice".to_string(),
            text: "PvP Disabled".to_string(),
        }));
        // Bounded cap rejects overflow cleanly
        assert!(!actions.push(PluginAction::Broadcast {
            message: "Overflow".to_string(),
        }));
        assert_eq!(actions.len(), 2);
        assert!(actions.pop().is_some());

        // Raw packet encoding works for arbitrary Bedrock packet IDs (e.g. 0x138)
        let raw = encode_raw_packet(0x138, &[0x01, 0x02, 0x03]).expect("raw encode");
        let mut r = ProtoReader::new(&raw);
        let hdr = PacketHeader::decode(&mut r).expect("header decode");
        assert_eq!(hdr.packet_id, 0x138);
        assert_eq!(r.remaining_slice(), &[0x01, 0x02, 0x03]);
    }
}
