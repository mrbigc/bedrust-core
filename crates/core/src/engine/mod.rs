use std::collections::{HashMap, HashSet};
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bedrust_auth::{
    authenticate_login_with_root, start_server_encryption_handshake, AuthMode, BedrockCipher,
    PlayerIdentity, MOJANG_ROOT_PUBLIC_KEY_B64,
};
use bedrust_block::{
    block_properties, to_bedrock_network_hash, ToolKind, BLOCK_AIR, BLOCK_BEDROCK, BLOCK_DIRT,
    BLOCK_GRASS, BLOCK_WATER,
};
use bedrust_chunk::ChunkPos;
use bedrust_command::CommandRegistry;
use bedrust_config::{ServerConfig, TransportMode};
use bedrust_item::{CreativeCatalog, ItemStack};
use bedrust_net::{NetherNetServer, RakNetServer, ServerEvent, Transport};
use bedrust_permission::PermissionSet;
use bedrust_player::{GameMode, Player, Vec3 as PlayerVec3};
use bedrust_plugin::{EventOutcome, PluginManager, ServerLifecycleEvent};
use bedrust_protocol::batch::GAME_PACKET_WRAPPER_ID;
use bedrust_protocol::{
    vanilla_biome_definition_list, AddActorPacket, AddItemActorPacket, AddPlayerPacket,
    AvailableActorIdentifiersPacket, BatchConfig, BedrockPacket, ChunkRadiusUpdatedPacket,
    CompressionAlgorithm, ContainerClosePacket, ContainerOpenPacket, CraftingDataPacket,
    CreativeContentPacket, CreativeGroupEntry, CreativeItemEntry, DisconnectPacket,
    EntityAttribute, InventoryContentPacket, InventorySlotItem, InventoryTransactionKind,
    ItemRegistryEntry, ItemRegistryPacket, ItemStackRequestAction, ItemStackRequestPacket,
    ItemStackResponseContainer, ItemStackResponseEntry, ItemStackResponsePacket,
    ItemStackResponseSlot, ItemStackSlotInfo, JigsawStructureDataPacket, LevelChunkPacket,
    LevelEventPacket, LevelSoundEventPacket, MobEquipmentPacket, MoveActorAbsolutePacket,
    MovePlayerPacket, NbtTag, NetworkChunkPublisherUpdatePacket, NetworkSettingsPacket,
    PacketBatch, PlayStatus, PlayStatusPacket, ProtocolState, RemoveEntityPacket,
    ResourcePackResponseStatus, ResourcePackStackPacket, ResourcePacksInfoPacket,
    ServerToClientHandshakePacket, SetActorDataPacket, SetActorNameTagPacket,
    SetPlayerGameTypePacket, SetTimePacket, StartGamePacket, TakeItemActorPacket, TextPacket,
    TextType, UpdateAbilitiesPacket, UpdateAttributesPacket, UpdateBlockPacket, VoxelShapesPacket,
};
use bedrust_storage::{
    ChunkStore, FileChunkStore, PlayerAndWorldStore, SavedPlayerData, WorldMetadata,
};
use bedrust_world::{ChunkGenerator, FastChunkHasher, FlatWorldGenerator, WeatherKind, World};

use crate::admin::AdminStore;
use crate::dropped_items::{
    DroppedItemEvent, DroppedItemManager, DEFAULT_ITEM_DESPAWN_TICKS, THROWN_PICKUP_DELAY_TICKS,
};
use crate::http_worker::HttpClientWorker;
use crate::parallel::ParallelExecutor;
use crate::resource_packs::ResourcePackManager;
use crate::wasm_plugins::{WasmHostBridge, WasmPlayerSnapshot, WasmServerSnapshot};

/// 20 TPS (50ms) server tick scheduler.
mod blocks;
mod combat;
mod inventory;
mod network;
mod packets;
mod tick;
mod ui;

use inventory::build_player_inventory_packet;

pub struct TickScheduler {
    tick_interval: Duration,
    last_tick: Instant,
    tick_count: u64,
}

impl TickScheduler {
    pub fn new(tps: u64) -> Self {
        let interval_ms = (1000 / tps.max(1)).max(1);
        Self {
            tick_interval: Duration::from_millis(interval_ms),
            last_tick: Instant::now(),
            tick_count: 0,
        }
    }

    pub fn poll_tick(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.last_tick);
        if elapsed >= self.tick_interval {
            // Fixed-timestep advance prevents Windows 15.6ms timer granularity from
            // drifting 20 TPS (50ms) down to ~16 TPS (62.5ms).
            if elapsed >= self.tick_interval * 5 {
                self.last_tick = now;
            } else {
                self.last_tick += self.tick_interval;
            }
            self.tick_count = self.tick_count.saturating_add(1);
            true
        } else {
            false
        }
    }

    #[cfg(test)]
    pub fn tick_count(&self) -> u64 {
        self.tick_count
    }
}

/// Void chunk generator for plugin-created SkyWars/Lobby/BedWars worlds.
pub(super) struct VoidWorldGenerator;

impl ChunkGenerator for VoidWorldGenerator {
    fn generate(&self, pos: ChunkPos) -> bedrust_chunk::Chunk {
        bedrust_chunk::Chunk::new(pos)
    }
}

/// Plugin-managed custom entity or hologram tracked per world and per owning plugin.
#[derive(Debug, Clone)]
pub(super) struct PluginEntity {
    pub owner_plugin: String,
    pub world_name: String,
    pub entity_id: u64,
    pub entity_type: String,
    pub name_tag: String,
    pub pos: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub invisible: bool,
}

struct PlayerSession {
    state: ProtocolState,
    is_nethernet: bool,
    compression: Option<CompressionAlgorithm>,
    cipher: Option<BedrockCipher>,
    identity: Option<PlayerIdentity>,
    player: Option<Player>,
    permissions: PermissionSet,
    entity_id: u64,
    world_name: String,
    has_spawned: bool,
    chunk_radius: i32,
    last_chunk: ChunkPos,
    sent_chunks: HashSet<ChunkPos>,
    air_supply: i16,
    underwater: bool,
    drown_tick: u32,
    breaking_pos: Option<[i32; 3]>,
    cursor_item: Option<ItemStack>,
    cursor_net_id: i32,
    slot_net_ids: [i32; 36],
    next_stack_net_id: i32,
    sneaking: bool,
    sprinting: bool,
    swimming: bool,
    fall_start_y: Option<f32>,
    invulnerable_until_tick: u64,
    regen_ticks: u32,
    fire_ticks: u32,
    starve_ticks: u32,
    exhaustion: f32,
}

pub struct ServerEngine<T: Transport> {
    net: RakNetServer<T>,
    nethernet: Option<NetherNetServer>,
    config: ServerConfig,
    auth_mode: AuthMode,
    trusted_root_key_b64: String,
    world: World<Box<dyn ChunkGenerator + Send>>,
    extra_worlds: HashMap<String, World<Box<dyn ChunkGenerator + Send>>>,
    custom_entities: HashMap<u64, PluginEntity>,
    http_worker: HttpClientWorker,
    wasm_http_ids: Arc<AtomicU32>,
    encoded_chunk_cache: HashMap<ChunkPos, (u32, Vec<u8>), FastChunkHasher>,
    world_time: i32,
    weather: WeatherKind,
    world_properties: HashMap<String, String>,
    storage: Option<FileChunkStore>,
    player_store: Option<PlayerAndWorldStore>,
    admin: AdminStore,
    dropped_items: DroppedItemManager,
    parallel: ParallelExecutor,
    commands: CommandRegistry,
    creative_catalog: CreativeCatalog,
    cached_creative_packet: CreativeContentPacket,
    plugins: PluginManager,
    plugin_actions: Arc<Mutex<bedrust_api::ActionQueue>>,
    plugin_actions_pending: Arc<AtomicBool>,
    custom_content: Arc<Mutex<bedrust_api::CustomContentRegistry>>,
    wasm_entity_ids: Arc<AtomicU64>,
    wasm_snapshot: Arc<Mutex<WasmServerSnapshot>>,
    resource_packs: ResourcePackManager,
    players: HashMap<SocketAddr, PlayerSession>,
    scheduler: TickScheduler,
    next_entity_id: u64,
    verbose: bool,
}

impl<T: Transport> ServerEngine<T> {
    pub fn new(transport: T, config: ServerConfig, auth_mode: AuthMode) -> io::Result<Self> {
        Self::with_root_key(
            transport,
            config,
            auth_mode,
            MOJANG_ROOT_PUBLIC_KEY_B64.to_string(),
        )
    }

    pub fn with_root_key(
        transport: T,
        config: ServerConfig,
        auth_mode: AuthMode,
        trusted_root_key_b64: String,
    ) -> io::Result<Self> {
        let world: World<Box<dyn ChunkGenerator + Send>> = World::new(
            config.world_name.clone(),
            Box::new(FlatWorldGenerator),
            2048,
        );
        let net = RakNetServer::new(transport, config.clone())?;
        let nethernet = if matches!(
            config.transport_mode,
            TransportMode::NetherNet | TransportMode::Dual
        ) {
            if let Ok(udp_addr) = net.local_addr() {
                let ephemeral_requested = config.bind_address.trim().ends_with(":0");
                match NetherNetServer::bind(udp_addr, config.clone()) {
                    Ok(srv) => Some(srv),
                    Err(_) if ephemeral_requested => Some(NetherNetServer::bind(
                        SocketAddr::new(udp_addr.ip(), 0),
                        config.clone(),
                    )?),
                    Err(e) => return Err(e),
                }
            } else {
                None
            }
        } else {
            None
        };
        let creative_catalog = packets::build_core_creative_catalog();
        let cached_creative_packet = packets::creative_content_packet_from(&creative_catalog);
        Ok(Self {
            net,
            nethernet,
            config,
            auth_mode,
            trusted_root_key_b64,
            world,
            extra_worlds: HashMap::new(),
            custom_entities: HashMap::new(),
            http_worker: HttpClientWorker::new(),
            wasm_http_ids: Arc::new(AtomicU32::new(1)),
            encoded_chunk_cache: HashMap::with_capacity_and_hasher(256, FastChunkHasher),
            world_time: 6000,
            weather: WeatherKind::Clear,
            world_properties: HashMap::new(),
            storage: None,
            player_store: None,
            admin: AdminStore::open(std::path::Path::new(".")),
            dropped_items: DroppedItemManager::new(256, DEFAULT_ITEM_DESPAWN_TICKS),
            parallel: ParallelExecutor::auto_detect(),
            commands: CommandRegistry::with_defaults(),
            creative_catalog,
            cached_creative_packet,
            plugins: PluginManager::new(64),
            plugin_actions: Arc::new(Mutex::new(bedrust_api::ActionQueue::new(1024))),
            plugin_actions_pending: Arc::new(AtomicBool::new(false)),
            custom_content: Arc::new(Mutex::new(bedrust_api::CustomContentRegistry::default())),
            wasm_entity_ids: Arc::new(AtomicU64::new(100_000)),
            wasm_snapshot: Arc::new(Mutex::new(WasmServerSnapshot::default())),
            resource_packs: ResourcePackManager::new(),
            players: HashMap::new(),
            scheduler: TickScheduler::new(20),
            next_entity_id: 1,
            verbose: false,
        })
    }

    pub fn set_verbose(&mut self, verbose: bool) {
        self.verbose = verbose;
        self.net.set_verbose(verbose);
        if let Some(nn) = &mut self.nethernet {
            nn.set_verbose(verbose);
        }
    }

    /// Replaces the world's chunk generator (e.g. from a custom world-gen plugin).
    #[allow(dead_code)]
    pub fn set_chunk_generator(&mut self, generator: Box<dyn ChunkGenerator + Send>) {
        self.world.set_generator(generator);
    }

    pub fn set_worker_threads(&mut self, workers: usize) {
        self.parallel = ParallelExecutor::with_workers(workers);
    }

    pub fn worker_threads(&self) -> usize {
        self.parallel.worker_count()
    }

    pub fn set_storage(&mut self, store: FileChunkStore) {
        self.storage = Some(store);
    }

    pub fn set_resource_packs(&mut self, packs: ResourcePackManager) {
        self.resource_packs = packs;
    }

    pub fn set_admin_store(&mut self, admin: AdminStore) {
        self.admin = admin;
    }

    #[allow(dead_code)]
    pub fn world_property(&self, key: &str) -> Option<&str> {
        self.world_properties.get(key).map(String::as_str)
    }

    pub(super) fn format_plugins_summary(&self) -> String {
        let list = self.plugins.plugin_list();
        if list.is_empty() {
            "Plugins (0): none".to_string()
        } else {
            let names: Vec<String> = list
                .into_iter()
                .map(|(n, v)| {
                    if v.is_empty() {
                        n.to_string()
                    } else {
                        format!("{} v{}", n, v)
                    }
                })
                .collect();
            format!("Plugins ({}): {}", names.len(), names.join(", "))
        }
    }

    pub fn plugins_mut(&mut self) -> &mut PluginManager {
        &mut self.plugins
    }

    pub fn wasm_host_bridge(&self) -> WasmHostBridge {
        WasmHostBridge {
            actions: Arc::clone(&self.plugin_actions),
            actions_pending: Arc::clone(&self.plugin_actions_pending),
            snapshot: Arc::clone(&self.wasm_snapshot),
            registry: Arc::clone(&self.custom_content),
            next_entity_id: Arc::clone(&self.wasm_entity_ids),
            next_http_id: Arc::clone(&self.wasm_http_ids),
        }
    }

    pub fn set_player_store(&mut self, store: PlayerAndWorldStore) {
        if let Ok(Some(meta)) = store.load_world_meta() {
            self.world_time = meta.time as i32;
        }
        self.player_store = Some(store);
    }

    pub(super) fn save_player_state(&self, player: &Player) {
        if let Some(store) = &self.player_store {
            let gm_u8 = match player.gamemode {
                GameMode::Survival => 0,
                GameMode::Creative => 1,
                GameMode::Adventure => 2,
                GameMode::Spectator => 6,
            };
            let mut inv = Vec::new();
            for slot in 0..36u8 {
                if let Some(st) = player.inventory.get(slot as usize) {
                    if st.count > 0 && st.runtime_id != 0 {
                        inv.push((slot, st.runtime_id, st.count, st.metadata));
                    }
                }
            }
            let now = bedrust_player::now_unix_secs();
            let first_join = if player.profile.first_join_unix == 0 {
                now
            } else {
                player.profile.first_join_unix
            };
            store.save_player_async(SavedPlayerData {
                uuid: player.identity.uuid.clone(),
                xuid: player.identity.xuid.clone(),
                display_name: player.identity.display_name.clone(),
                position: [player.position.x, player.position.y, player.position.z],
                rotation: [player.pitch, player.yaw],
                health: player.health,
                hunger: player.hunger,
                gamemode: gm_u8,
                inventory: inv,
                rank: player.profile.rank.clone(),
                coins: player.profile.coins,
                level: player.profile.level,
                xp: player.profile.xp,
                kills: player.profile.kills,
                deaths: player.profile.deaths,
                playtime_secs: player.profile.playtime_secs,
                first_join_unix: first_join,
                last_seen_unix: now,
                custom_data: player.profile.custom_data.clone(),
            });
        }
    }

    pub fn save_world_and_all_players(&self) {
        if let Some(store) = &self.storage {
            store.flush();
        }
        if let Some(store) = &self.player_store {
            store.save_world_meta_async(WorldMetadata {
                name: self.config.world_name.clone(),
                seed: 0,
                spawn: [0.0, 7.0, 0.0],
                time: self.world_time as i64,
                default_gamemode: 0,
            });
            for s in self.players.values() {
                if let Some(p) = &s.player {
                    self.save_player_state(p);
                }
            }
        }
    }

    /// Executes an interactive server console command (e.g. `stop`, `list`, `say`, `save`, `time`, `kick`).
    /// Returns `true` when the server should shut down cleanly.
    pub fn execute_console_command(&mut self, raw: &str) -> bool {
        let trimmed = raw.trim().trim_start_matches('/');
        let mut parts = trimmed.split_whitespace();
        let Some(cmd) = parts.next() else {
            crate::logger::info("No command entered. Type help to see available commands.");
            return false;
        };
        match cmd.to_ascii_lowercase().as_str() {
            "stop" | "exit" | "quit" | "shutdown" => {
                crate::logger::info("Saving world and players...");
                self.save_world_and_all_players();
                let _ = self.broadcast_to_all(BedrockPacket::Disconnect(DisconnectPacket {
                    reason: 0,
                    hide_disconnect_screen: false,
                    message: Some("Server closed".to_string()),
                }));
                crate::logger::info("Server stopped.");
                return true;
            }
            "help" | "?" => {
                crate::logger::info("Commands:");
                crate::logger::info("  help                 Show this list");
                crate::logger::info("  list                 Show online players");
                crate::logger::info("  plugins (pl)         List loaded plugins");
                crate::logger::info("  say <message>        Send a chat message to everyone");
                crate::logger::info("  time set <name|N>    Set world time (or time add / query)");
                crate::logger::info("  weather <kind>       Set weather (clear, rain, thunder)");
                crate::logger::info("  op / deop <player>   Grant or revoke operator status");
                crate::logger::info("  ban / unban <player> Ban or unban a player");
                crate::logger::info(
                    "  whitelist <action>   Manage whitelist (on|off|add|remove|list)",
                );
                crate::logger::info("  save                 Save world and players now");
                crate::logger::info("  kick <player>        Kick a player");
                crate::logger::info("  version              Show server version");
                crate::logger::info("  stop                 Save and shut down");
            }
            "plugins" | "pl" => {
                crate::logger::info(&self.format_plugins_summary());
            }
            "list" | "players" => {
                let names: Vec<String> = self
                    .players
                    .values()
                    .filter(|s| s.state == ProtocolState::InGame)
                    .filter_map(|s| s.identity.as_ref().map(|i| i.display_name.clone()))
                    .collect();
                if names.is_empty() {
                    crate::logger::info(&format!("0/{} players online.", self.config.max_players));
                } else {
                    crate::logger::info(&format!(
                        "{}/{} players online: {}",
                        names.len(),
                        self.config.max_players,
                        names.join(", ")
                    ));
                }
            }
            "say" => {
                let msg: String = parts.collect::<Vec<_>>().join(" ");
                if msg.is_empty() {
                    crate::logger::warn("Usage: say <message>");
                } else {
                    let formatted = format!("[Server] {}", msg);
                    let _ = self.broadcast_to_all(BedrockPacket::Text(TextPacket {
                        text_type: TextType::System,
                        needs_translation: false,
                        source_name: String::new(),
                        message: formatted.clone(),
                        xuid: String::new(),
                    }));
                    crate::logger::info(&formatted);
                }
            }
            "save" | "save-all" => {
                self.save_world_and_all_players();
                crate::logger::info("World and players saved.");
            }
            "time" => {
                let args: Vec<&str> = parts.collect();
                let parse_time_val = |s: &str| -> Option<i32> {
                    match s.to_ascii_lowercase().as_str() {
                        "day" => Some(1000),
                        "noon" => Some(6000),
                        "sunset" => Some(12000),
                        "night" => Some(13000),
                        "midnight" => Some(18000),
                        "sunrise" => Some(23000),
                        other => other.parse::<i32>().ok(),
                    }
                };
                match args.as_slice() {
                    ["set", val] | [val] if parse_time_val(val).is_some() => {
                        let t = parse_time_val(val).unwrap();
                        self.world_time = t;
                        let _ = self
                            .broadcast_to_all(BedrockPacket::SetTime(SetTimePacket { time: t }));
                        crate::logger::info(&format!("Set the time to {}.", t));
                    }
                    ["add", val] if val.parse::<i32>().is_ok() => {
                        let delta = val.parse::<i32>().unwrap();
                        self.world_time = self.world_time.wrapping_add(delta);
                        let _ = self.broadcast_to_all(BedrockPacket::SetTime(SetTimePacket {
                            time: self.world_time,
                        }));
                        crate::logger::info(&format!(
                            "Added {} to the time (now {}).",
                            delta, self.world_time
                        ));
                    }
                    ["query"] | ["query", "daytime"] => {
                        crate::logger::info(&format!(
                            "World time is {} (daytime {}).",
                            self.world_time,
                            self.world_time.rem_euclid(24_000)
                        ));
                    }
                    _ => {
                        crate::logger::warn(
                            "Usage: time set <day|noon|sunset|night|midnight|sunrise|ticks> | time add <ticks> | time query",
                        );
                    }
                }
            }
            "kick" => {
                let target_name = parts.next().unwrap_or("");
                if target_name.is_empty() {
                    crate::logger::warn("Usage: kick <player>");
                } else {
                    let found = self
                        .players
                        .iter()
                        .find(|(_, s)| {
                            s.identity
                                .as_ref()
                                .is_some_and(|i| i.display_name.eq_ignore_ascii_case(target_name))
                        })
                        .map(|(&a, s)| (a, s.compression));
                    if let Some((addr, comp)) = found {
                        let _ = self.send_packets(
                            addr,
                            vec![BedrockPacket::Disconnect(DisconnectPacket {
                                reason: 0,
                                hide_disconnect_screen: false,
                                message: Some("Kicked by server console".to_string()),
                            })],
                            comp,
                        );
                        if let Some(removed) = self.players.remove(&addr) {
                            if let Some(p) = removed.player.as_ref() {
                                self.save_player_state(p);
                            }
                            let _ = self.broadcast_to_others(
                                addr,
                                BedrockPacket::RemoveEntity(RemoveEntityPacket {
                                    entity_unique_id: removed.entity_id as i64,
                                }),
                            );
                        }
                        crate::logger::info(&format!("Kicked {}.", target_name));
                    } else {
                        crate::logger::warn(&format!("Player \"{}\" is not online.", target_name));
                    }
                }
            }
            "weather" => {
                let kind = match parts.next().unwrap_or("").to_ascii_lowercase().as_str() {
                    "clear" => Some(WeatherKind::Clear),
                    "rain" => Some(WeatherKind::Rain),
                    "thunder" => Some(WeatherKind::Thunder),
                    _ => None,
                };
                if let Some(w) = kind {
                    let _ = self.set_weather(w);
                    crate::logger::info(&format!("Weather set to {:?}.", w));
                } else {
                    crate::logger::warn("Usage: weather <clear|rain|thunder>");
                }
            }
            "op" => {
                let name = parts.next().unwrap_or("");
                if name.is_empty() {
                    crate::logger::warn("Usage: op <player>");
                } else {
                    self.admin.add_op(name);
                    self.sync_player_op_status(name, true);
                    crate::logger::info(&format!("Made {} a server operator.", name));
                }
            }
            "deop" => {
                let name = parts.next().unwrap_or("");
                if name.is_empty() {
                    crate::logger::warn("Usage: deop <player>");
                } else if self.admin.remove_op(name) {
                    self.sync_player_op_status(name, false);
                    crate::logger::info(&format!("Removed operator status from {}.", name));
                } else {
                    crate::logger::warn(&format!("{} is not an operator.", name));
                }
            }
            "ban" => {
                let name = parts.next().unwrap_or("");
                if name.is_empty() {
                    crate::logger::warn("Usage: ban <player>");
                } else {
                    self.admin.ban(name);
                    self.kick_player_by_name(name, "You are banned from this server.");
                    crate::logger::info(&format!("Banned {}.", name));
                }
            }
            "unban" | "pardon" => {
                let name = parts.next().unwrap_or("");
                if name.is_empty() {
                    crate::logger::warn("Usage: unban <player>");
                } else if self.admin.unban(name) {
                    crate::logger::info(&format!("Unbanned {}.", name));
                } else {
                    crate::logger::warn(&format!("{} is not banned.", name));
                }
            }
            "whitelist" => {
                let sub = parts.next().unwrap_or("");
                match sub.to_ascii_lowercase().as_str() {
                    "on" => {
                        self.admin.set_whitelist_enabled(true);
                        crate::logger::info("Whitelist enabled.");
                    }
                    "off" => {
                        self.admin.set_whitelist_enabled(false);
                        crate::logger::info("Whitelist disabled.");
                    }
                    "add" => {
                        let name = parts.next().unwrap_or("");
                        if name.is_empty() {
                            crate::logger::warn("Usage: whitelist add <player>");
                        } else {
                            self.admin.add_whitelist(name);
                            crate::logger::info(&format!("Added {} to the whitelist.", name));
                        }
                    }
                    "remove" => {
                        let name = parts.next().unwrap_or("");
                        if name.is_empty() {
                            crate::logger::warn("Usage: whitelist remove <player>");
                        } else if self.admin.remove_whitelist(name) {
                            crate::logger::info(&format!("Removed {} from the whitelist.", name));
                        } else {
                            crate::logger::warn(&format!("{} is not on the whitelist.", name));
                        }
                    }
                    "list" => {
                        let list = self.admin.whitelist_entries();
                        let state = if self.admin.whitelist_enabled() {
                            "on"
                        } else {
                            "off"
                        };
                        if list.is_empty() {
                            crate::logger::info(&format!("Whitelist ({}): empty.", state));
                        } else {
                            crate::logger::info(&format!(
                                "Whitelist ({}): {}",
                                state,
                                list.join(", ")
                            ));
                        }
                    }
                    _ => {
                        crate::logger::warn("Usage: whitelist <on|off|add|remove|list>");
                    }
                }
            }
            "version" | "ver" => {
                crate::logger::info(&format!(
                    "Bedrust v{} (Bedrock {}, protocol {}, bedrust-api v{})",
                    env!("CARGO_PKG_VERSION"),
                    self.config.game_version,
                    self.config.protocol_version,
                    bedrust_api::API_VERSION
                ));
            }
            other => {
                let is_custom = self
                    .custom_content
                    .lock()
                    .ok()
                    .and_then(|r| r.find_command(other).map(|_| ()))
                    .is_some();
                if is_custom {
                    self.plugins
                        .dispatch(&ServerLifecycleEvent::CommandExecuted {
                            player_name: "CONSOLE".to_string(),
                            command: trimmed.to_string(),
                        });
                    self.drain_pending_plugin_actions();
                } else {
                    crate::logger::warn(&format!(
                        "Unknown command \"{}\". Type help for a list of commands.",
                        other
                    ));
                }
            }
        }
        false
    }

    fn kick_player_by_name(&mut self, target_name: &str, reason: &str) -> bool {
        let found = self
            .players
            .iter()
            .find(|(_, s)| {
                s.identity
                    .as_ref()
                    .is_some_and(|i| i.display_name.eq_ignore_ascii_case(target_name))
            })
            .map(|(&a, s)| (a, s.compression));
        if let Some((addr, comp)) = found {
            let _ = self.send_packets(
                addr,
                vec![BedrockPacket::Disconnect(DisconnectPacket {
                    reason: 0,
                    hide_disconnect_screen: false,
                    message: Some(reason.to_string()),
                })],
                comp,
            );
            if let Some(removed) = self.players.remove(&addr) {
                if let Some(p) = removed.player.as_ref() {
                    self.save_player_state(p);
                }
                let _ = self.broadcast_to_others(
                    addr,
                    BedrockPacket::RemoveEntity(RemoveEntityPacket {
                        entity_unique_id: removed.entity_id as i64,
                    }),
                );
            }
            true
        } else {
            false
        }
    }

    fn sync_player_op_status(&mut self, target_name: &str, is_op: bool) {
        let target = self
            .players
            .iter_mut()
            .find(|(_, s)| {
                s.identity
                    .as_ref()
                    .is_some_and(|i| i.display_name.eq_ignore_ascii_case(target_name))
            })
            .map(|(&a, s)| {
                s.permissions = if is_op {
                    PermissionSet::operator()
                } else {
                    PermissionSet::default_player()
                };
                let gm = s
                    .player
                    .as_ref()
                    .map(|p| p.gamemode)
                    .unwrap_or(GameMode::Survival);
                (a, s.entity_id, s.compression, gm)
            });
        if let Some((addr, eid, comp, gm)) = target {
            let _ = self.send_packets(
                addr,
                vec![BedrockPacket::UpdateAbilities(UpdateAbilitiesPacket {
                    entity_unique_id: eid as i64,
                    player_permissions: if is_op { 2 } else { 1 },
                    command_permissions: if is_op { 1 } else { 0 },
                    may_fly: matches!(gm, GameMode::Creative | GameMode::Spectator),
                    flying: gm == GameMode::Spectator,
                    instabuild: gm == GameMode::Creative,
                    invulnerable: matches!(gm, GameMode::Creative | GameMode::Spectator),
                    walk_speed: 0.1,
                    fly_speed: 0.05,
                })],
                comp,
            );
            let _ = self.send_available_commands(addr);
        }
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.net.local_addr()
    }

    pub fn nethernet_local_addr(&self) -> Option<SocketAddr> {
        self.nethernet.as_ref().and_then(|nn| nn.local_addr().ok())
    }

    #[cfg(test)]
    pub fn player_state(&self, addr: &SocketAddr) -> Option<ProtocolState> {
        self.players.get(addr).map(|p| p.state)
    }

    pub(super) fn world_get_block(&mut self, x: i32, y: i32, z: i32) -> u32 {
        let pos = ChunkPos {
            x: x.div_euclid(16),
            z: z.div_euclid(16),
        };
        let _ = self.load_or_generate_chunk(pos);
        self.world.get_block(x, y, z)
    }

    pub(super) fn world_get_block_in(&mut self, world_name: &str, x: i32, y: i32, z: i32) -> u32 {
        if world_name.is_empty() || world_name.eq_ignore_ascii_case("world") {
            return self.world_get_block(x, y, z);
        }
        if let Some(w) = self.extra_worlds.get_mut(&world_name.to_ascii_lowercase()) {
            let pos = ChunkPos {
                x: x.div_euclid(16),
                z: z.div_euclid(16),
            };
            let _ = w.get_or_generate_chunk(pos);
            w.get_block(x, y, z)
        } else {
            BLOCK_AIR
        }
    }

    pub(super) fn world_set_block(&mut self, x: i32, y: i32, z: i32, block: u32) {
        let pos = ChunkPos {
            x: x.div_euclid(16),
            z: z.div_euclid(16),
        };
        let _ = self.load_or_generate_chunk(pos);
        self.world.set_block(x, y, z, block);
        self.encoded_chunk_cache.remove(&pos);
    }

    pub(super) fn world_set_block_in(
        &mut self,
        world_name: &str,
        x: i32,
        y: i32,
        z: i32,
        block: u32,
    ) {
        if world_name.is_empty() || world_name.eq_ignore_ascii_case("world") {
            self.world_set_block(x, y, z, block);
            return;
        }
        if let Some(w) = self.extra_worlds.get_mut(&world_name.to_ascii_lowercase()) {
            let pos = ChunkPos {
                x: x.div_euclid(16),
                z: z.div_euclid(16),
            };
            let _ = w.get_or_generate_chunk(pos);
            w.set_block(x, y, z, block);
        }
    }

    pub(super) fn encode_chunks_for_world(
        &mut self,
        world_name: &str,
        positions: &[ChunkPos],
    ) -> Vec<(ChunkPos, u32, Vec<u8>)> {
        if world_name.is_empty() || world_name.eq_ignore_ascii_case("world") {
            return self.encode_chunks_cached(positions);
        }
        let key = world_name.to_ascii_lowercase();
        let Some(w) = self.extra_worlds.get_mut(&key) else {
            return self.encode_chunks_cached(positions);
        };
        let chunks: Vec<bedrust_chunk::Chunk> = positions
            .iter()
            .map(|&cpos| w.get_or_generate_chunk(cpos).clone())
            .collect();
        self.parallel.encode_chunks_parallel(&chunks)
    }

    pub(super) fn send_world_entities_to(
        &mut self,
        addr: SocketAddr,
        world_name: &str,
    ) -> io::Result<()> {
        let Some(comp) = self.players.get(&addr).and_then(|s| s.compression) else {
            return Ok(());
        };
        let pkts: Vec<BedrockPacket> = self
            .custom_entities
            .values()
            .filter(|e| e.world_name.eq_ignore_ascii_case(world_name))
            .map(|e| {
                BedrockPacket::AddActor(AddActorPacket {
                    entity_unique_id: e.entity_id as i64,
                    entity_runtime_id: e.entity_id,
                    entity_type: e.entity_type.clone(),
                    position: e.pos,
                    velocity: [0.0, 0.0, 0.0],
                    pitch: e.pitch,
                    yaw: e.yaw,
                    head_yaw: e.yaw,
                    name_tag: e.name_tag.clone(),
                    invisible: e.invisible,
                })
            })
            .collect();
        if !pkts.is_empty() {
            self.send_packets(addr, pkts, Some(comp))?;
        }
        Ok(())
    }

    pub(super) fn remove_plugin_entities(&mut self, owner_plugin: &str) {
        if owner_plugin.is_empty() {
            return;
        }
        let to_remove: Vec<u64> = self
            .custom_entities
            .values()
            .filter(|e| e.owner_plugin.eq_ignore_ascii_case(owner_plugin))
            .map(|e| e.entity_id)
            .collect();
        for eid in to_remove {
            self.custom_entities.remove(&eid);
            let _ = self.broadcast_to_all(BedrockPacket::RemoveEntity(RemoveEntityPacket {
                entity_unique_id: eid as i64,
            }));
        }
    }

    /// Returns encoded network chunk payloads using the bounded `O(1)` cache for hits
    /// and multi-core parallel encoding for misses.
    pub(super) fn encode_chunks_cached(
        &mut self,
        positions: &[ChunkPos],
    ) -> Vec<(ChunkPos, u32, Vec<u8>)> {
        let mut results = Vec::with_capacity(positions.len());
        let mut missing_chunks = Vec::new();
        for &cpos in positions {
            if let Some((sub_cnt, payload)) = self.encoded_chunk_cache.get(&cpos) {
                results.push((cpos, *sub_cnt, payload.clone()));
            } else {
                missing_chunks.push(self.load_or_generate_chunk(cpos).clone());
            }
        }
        if !missing_chunks.is_empty() {
            let encoded = self.parallel.encode_chunks_parallel(&missing_chunks);
            for (cpos, sub_cnt, payload) in encoded {
                if self.encoded_chunk_cache.len() >= 2048 {
                    self.encoded_chunk_cache.clear();
                }
                self.encoded_chunk_cache
                    .insert(cpos, (sub_cnt, payload.clone()));
                results.push((cpos, sub_cnt, payload));
            }
        }
        results
    }

    #[cfg(test)]
    pub fn world_block(&mut self, x: i32, y: i32, z: i32) -> u32 {
        self.world_get_block(x, y, z)
    }
}

impl<T: Transport> Drop for ServerEngine<T> {
    fn drop(&mut self) {
        self.save_world_and_all_players();
    }
}

#[cfg(test)]
mod tests;
