use crate::codec::ProtoError;

pub const ID_LOGIN: u16 = 0x01;
pub const ID_PLAY_STATUS: u16 = 0x02;
pub const ID_SERVER_TO_CLIENT_HANDSHAKE: u16 = 0x03;
pub const ID_CLIENT_TO_SERVER_HANDSHAKE: u16 = 0x04;
pub const ID_DISCONNECT: u16 = 0x05;
pub const ID_RESOURCE_PACKS_INFO: u16 = 0x06;
pub const ID_RESOURCE_PACK_STACK: u16 = 0x07;
pub const ID_RESOURCE_PACK_CLIENT_RESPONSE: u16 = 0x08;
pub const ID_TEXT: u16 = 0x09;
pub const ID_SET_TIME: u16 = 0x0A;
pub const ID_START_GAME: u16 = 0x0B;
pub const ID_ADD_PLAYER: u16 = 0x0C;
pub const ID_ADD_ACTOR: u16 = 0x0D;
pub const ID_REMOVE_ENTITY: u16 = 0x0E;
pub const ID_ADD_ITEM_ACTOR: u16 = 0x0F;
pub const ID_TAKE_ITEM_ACTOR: u16 = 0x11;
pub const ID_MOVE_ACTOR_ABSOLUTE: u16 = 0x12;
pub const ID_MOVE_PLAYER: u16 = 0x13;
pub const ID_UPDATE_BLOCK: u16 = 0x15;
pub const ID_ACTOR_EVENT: u16 = 0x1B;
pub const ID_UPDATE_ATTRIBUTES: u16 = 0x1D;
pub const ID_INVENTORY_TRANSACTION: u16 = 0x1E;
pub const ID_MOB_EQUIPMENT: u16 = 0x1F;
pub const ID_BLOCK_PICK_REQUEST: u16 = 0x22;
pub const ID_INTERACT: u16 = 0x21;
pub const ID_PLAYER_ACTION: u16 = 0x24;
pub const ID_SET_ACTOR_DATA: u16 = 0x27;
pub const ID_SET_ACTOR_MOTION: u16 = 0x28;
pub const ID_ANIMATE: u16 = 0x2C;
pub const ID_CONTAINER_OPEN: u16 = 0x2E;
pub const ID_CONTAINER_CLOSE: u16 = 0x2F;
pub const ID_INVENTORY_CONTENT: u16 = 0x31;
pub const ID_LEVEL_CHUNK: u16 = 0x3A;
pub const ID_SET_PLAYER_GAME_TYPE: u16 = 0x3E;
pub const ID_REQUEST_CHUNK_RADIUS: u16 = 0x45;
pub const ID_CHUNK_RADIUS_UPDATED: u16 = 0x46;
pub const ID_COMMAND_REQUEST: u16 = 0x4D;
pub const ID_RESOURCE_PACK_DATA_INFO: u16 = 0x52;
pub const ID_RESOURCE_PACK_CHUNK_DATA: u16 = 0x53;
pub const ID_RESOURCE_PACK_CHUNK_REQUEST: u16 = 0x54;
pub const ID_SET_LOCAL_PLAYER_AS_INITIALIZED: u16 = 0x71;
pub const ID_AVAILABLE_ACTOR_IDENTIFIERS: u16 = 0x77;
pub const ID_NETWORK_CHUNK_PUBLISHER_UPDATE: u16 = 0x79;
pub const ID_BIOME_DEFINITION_LIST: u16 = 0x7A;
pub const ID_LEVEL_SOUND_EVENT: u16 = 0x7B;
pub const ID_NETWORK_SETTINGS: u16 = 0x8F;
pub const ID_PLAYER_AUTH_INPUT: u16 = 0x90;
pub const ID_CRAFTING_DATA: u16 = 0x34;
pub const ID_CREATIVE_CONTENT: u16 = 0x91;
pub const ID_ITEM_STACK_REQUEST: u16 = 0x93;
pub const ID_ITEM_STACK_RESPONSE: u16 = 0x94;
pub const ID_PACKET_VIOLATION_WARNING: u16 = 0x9C;
pub const ID_ITEM_REGISTRY: u16 = 0xA2;
pub const ID_UPDATE_ABILITIES: u16 = 0xBB;
pub const ID_REQUEST_NETWORK_SETTINGS: u16 = 0xC1;
pub const ID_JIGSAW_STRUCTURE_DATA: u16 = 0x139;
pub const ID_VOXEL_SHAPES: u16 = 0x151;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayStatus {
    LoginSuccess = 0,
    FailedClient = 1,
    FailedServer = 2,
    PlayerSpawn = 3,
    FailedInvalidTenant = 4,
    FailedVanillaEdu = 5,
    FailedEduVanilla = 6,
    FailedServerFull = 7,
}

impl PlayStatus {
    pub fn from_i32(v: i32) -> Result<Self, ProtoError> {
        match v {
            0 => Ok(Self::LoginSuccess),
            1 => Ok(Self::FailedClient),
            2 => Ok(Self::FailedServer),
            3 => Ok(Self::PlayerSpawn),
            4 => Ok(Self::FailedInvalidTenant),
            5 => Ok(Self::FailedVanillaEdu),
            6 => Ok(Self::FailedEduVanilla),
            7 => Ok(Self::FailedServerFull),
            other => Err(ProtoError::InvalidPacket(format!(
                "unknown PlayStatus value {}",
                other
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourcePackResponseStatus {
    Refused = 0,
    SendPacks = 1,
    HaveAllPacks = 2,
    Completed = 3,
}

impl ResourcePackResponseStatus {
    pub fn from_u32(v: u32) -> Result<Self, ProtoError> {
        match v {
            0 => Ok(Self::Refused),
            1 => Ok(Self::SendPacks),
            2 => Ok(Self::HaveAllPacks),
            3 => Ok(Self::Completed),
            other => Err(ProtoError::InvalidPacket(format!(
                "unknown ResourcePackResponseStatus {}",
                other
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Refused => "cancel",
            Self::SendPacks => "downloading",
            Self::HaveAllPacks => "downloadingfinished",
            Self::Completed => "resourcepackstackfinished",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextType {
    Raw = 0,
    Chat = 1,
    System = 6,
}

impl TextType {
    pub fn from_u8(v: u8) -> Result<Self, ProtoError> {
        match v {
            0 => Ok(Self::Raw),
            1 => Ok(Self::Chat),
            5 | 6 => Ok(Self::System),
            other => Err(ProtoError::InvalidPacket(format!(
                "unsupported TextType {}",
                other
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginPacket {
    pub client_protocol_version: i32,
    pub chain_data_json: String,
    pub client_data_jwt: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestNetworkSettingsPacket {
    pub client_protocol_version: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetworkSettingsPacket {
    pub compression_threshold: u16,
    pub compression_algorithm: u16,
    pub client_throttle_enabled: bool,
    pub client_throttle_threshold: u8,
    pub client_throttle_scalar: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayStatusPacket {
    pub status: PlayStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerToClientHandshakePacket {
    pub jwt: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientToServerHandshakePacket;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisconnectPacket {
    pub reason: i32,
    pub hide_disconnect_screen: bool,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourcePackInfoEntry {
    pub uuid: String,
    pub version: String,
    pub size_bytes: u64,
    pub content_key: String,
    pub subpack_name: String,
    pub content_id: String,
    pub has_scripts: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourcePacksInfoPacket {
    pub must_accept: bool,
    pub has_addons: bool,
    pub has_scripts: bool,
    pub packs: Vec<ResourcePackInfoEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourcePackStackPacket {
    pub must_accept: bool,
    pub base_game_version: String,
    pub pack_ids: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourcePackDataInfoPacket {
    pub pack_id: String,
    pub max_chunk_size: u32,
    pub chunk_count: u32,
    pub compressed_pack_size: u64,
    pub sha256: Vec<u8>,
    pub is_premium: bool,
    pub pack_type: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourcePackChunkDataPacket {
    pub pack_id: String,
    pub chunk_index: u32,
    pub progress: u64,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourcePackChunkRequestPacket {
    pub pack_id: String,
    pub chunk_index: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActorEventPacket {
    pub entity_runtime_id: u64,
    /// 2 = HurtAnimation, 3 = DeathAnimation
    pub event_id: u8,
    pub data: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourcePackClientResponsePacket {
    pub status: ResourcePackResponseStatus,
    pub pack_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextPacket {
    pub text_type: TextType,
    pub needs_translation: bool,
    pub source_name: String,
    pub message: String,
    pub xuid: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StartGamePacket {
    pub entity_unique_id: i64,
    pub entity_runtime_id: u64,
    pub player_gamemode: i32,
    pub spawn_position: [f32; 3],
    pub pitch: f32,
    pub yaw: f32,
    pub seed: u64,
    pub dimension: i32,
    pub generator: i32,
    pub world_gamemode: i32,
    pub level_id: String,
    pub world_name: String,
    pub game_version: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AddPlayerPacket {
    pub uuid: String,
    pub username: String,
    pub runtime_entity_id: u64,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub pitch: f32,
    pub yaw: f32,
    pub head_yaw: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AddActorPacket {
    pub entity_unique_id: i64,
    pub entity_runtime_id: u64,
    pub entity_type: String,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub pitch: f32,
    pub yaw: f32,
    pub head_yaw: f32,
    pub name_tag: String,
    pub invisible: bool,
}

/// Lightweight `SetActorData` (`0x27`) update for changing a custom entity/hologram nametag live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetActorNameTagPacket {
    pub entity_runtime_id: u64,
    pub name_tag: String,
    pub invisible: bool,
    pub tick: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveEntityPacket {
    pub entity_unique_id: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MoveActorAbsolutePacket {
    pub runtime_entity_id: u64,
    pub flags: u8,
    pub position: [f32; 3],
    pub pitch: f32,
    pub yaw: f32,
    pub head_yaw: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerActionPacket {
    pub runtime_entity_id: u64,
    pub action: i32,
    pub x: i32,
    pub y: u32,
    pub z: i32,
    pub face: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MovePlayerPacket {
    pub runtime_entity_id: u64,
    pub position: [f32; 3],
    pub pitch: f32,
    pub yaw: f32,
    pub head_yaw: f32,
    pub mode: u8,
    pub on_ground: bool,
    pub tick: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateBlockPacket {
    pub x: i32,
    pub y: u32,
    pub z: i32,
    pub block_runtime_id: u32,
    pub flags: u32,
    pub layer: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelChunkPacket {
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub dimension: i32,
    pub sub_chunk_count: u32,
    pub cache_enabled: bool,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRequestPacket {
    pub command: String,
    pub request_id: String,
    pub is_internal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkChunkPublisherUpdatePacket {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub radius: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetLocalPlayerAsInitializedPacket {
    pub runtime_entity_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetTimePacket {
    pub time: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestChunkRadiusPacket {
    pub chunk_radius: i32,
    pub max_radius: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkRadiusUpdatedPacket {
    pub chunk_radius: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BiomeDefinitionListPacket {
    pub nbt_payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableActorIdentifiersPacket {
    pub nbt_payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreativeItemEntry {
    pub creative_net_id: u32,
    pub network_id: i32,
    pub block_runtime_id: i32,
    pub group_index: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CraftingDataPacket;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreativeGroupEntry {
    pub category: u8,
    pub name: String,
    pub icon_network_id: i32,
    pub icon_block_runtime_id: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreativeContentPacket {
    pub groups: Vec<CreativeGroupEntry>,
    pub items: Vec<CreativeItemEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemRegistryEntry {
    pub name: String,
    pub runtime_id: i16,
    pub component_based: bool,
    pub version: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemRegistryPacket {
    pub items: Vec<ItemRegistryEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JigsawStructureDataPacket {
    pub nbt_payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoxelShapesPacket;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerBlockAction {
    pub action: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub face: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerAuthInputPacket {
    pub pitch: f32,
    pub yaw: f32,
    pub position: [f32; 3],
    pub head_yaw: f32,
    pub input_flags: Vec<i32>,
    pub block_actions: Vec<PlayerBlockAction>,
    pub item_use: Option<InventoryTransactionKind>,
    pub item_use_raw: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EntityAttribute {
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub value: f32,
    pub default_min: f32,
    pub default_max: f32,
    pub default_value: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UpdateAttributesPacket {
    pub entity_runtime_id: u64,
    pub attributes: Vec<EntityAttribute>,
    pub tick: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetPlayerGameTypePacket {
    pub gamemode: i32,
}

/// Bedrock 1.26.70 `SetActorData` (`0x27`) driving gravity (`1 << 49`), breathing (`1 << 35`),
/// air supply (`0..=300`), and player bounding box (`0.6 x 1.8`).
#[derive(Debug, Clone, PartialEq)]
pub struct SetActorDataPacket {
    pub entity_runtime_id: u64,
    pub has_gravity: bool,
    pub breathing: bool,
    pub sneaking: bool,
    pub sprinting: bool,
    pub swimming: bool,
    pub air_supply: i16,
    pub max_air_supply: i16,
    pub scale: f32,
    pub width: f32,
    pub height: f32,
    pub tick: u64,
}

/// Bedrock 1.26.70 `UpdateAbilities` (`0xBB`) enabling walking, mining, building, creative instabuild, and container access.
#[derive(Debug, Clone, PartialEq)]
pub struct UpdateAbilitiesPacket {
    pub entity_unique_id: i64,
    pub player_permissions: u8,
    pub command_permissions: u8,
    pub may_fly: bool,
    pub flying: bool,
    pub instabuild: bool,
    pub invulnerable: bool,
    pub walk_speed: f32,
    pub fly_speed: f32,
}

/// Non-empty item stack slot for `InventoryContent` (`0x31`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventorySlotItem {
    pub network_id: i16,
    pub count: u16,
    pub block_runtime_id: u32,
    pub stack_net_id: i32,
}

/// Bedrock 1.26.70 `InventoryContent` (`0x31`) initializing player inventory/offhand/armor windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryContentPacket {
    pub window_id: u32,
    pub slot_count: usize,
    pub items: Vec<Option<InventorySlotItem>>,
}

impl InventoryContentPacket {
    pub fn empty(window_id: u32, slot_count: usize) -> Self {
        Self {
            window_id,
            slot_count,
            items: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AddItemActorPacket {
    pub entity_unique_id: i64,
    pub entity_runtime_id: u64,
    pub item: InventorySlotItem,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub from_fishing: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SetActorMotionPacket {
    pub entity_runtime_id: u64,
    pub velocity: [f32; 3],
    pub tick: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TakeItemActorPacket {
    pub item_entity_runtime_id: u64,
    pub taker_entity_runtime_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobEquipmentPacket {
    pub entity_runtime_id: u64,
    pub item: Option<InventorySlotItem>,
    pub slot: u8,
    pub selected_slot: u8,
    pub window_id: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventorySlotChange {
    pub window_id: i32,
    pub slot: u32,
    pub old_item: Option<InventorySlotItem>,
    pub new_item: Option<InventorySlotItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InventoryTransactionKind {
    UseItemClickBlock {
        x: i32,
        y: i32,
        z: i32,
        face: i32,
        hotbar_slot: i32,
    },
    DropHeldItem {
        count: u8,
    },
    ContainerActions {
        changes: Vec<InventorySlotChange>,
        dropped: Option<(u32, u8)>,
    },
    UseItemOnEntity {
        target_entity_runtime_id: u64,
        /// 0 = Interact, 1 = Attack
        action_type: u32,
    },
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryTransactionPacket {
    pub kind: InventoryTransactionKind,
    pub raw_hex: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LevelSoundEventPacket {
    pub event_name: String,
    pub position: [f32; 3],
    pub data: i32,
    pub actor_identifier: String,
    pub is_baby_mob: bool,
    pub is_global: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockPickRequestPacket {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub add_user_data: bool,
    pub hotbar_slot: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InteractPacket {
    pub action_type: u8,
    pub target_entity_runtime_id: u64,
    pub position: Option<[f32; 3]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerOpenPacket {
    pub window_id: u8,
    pub container_type: u8,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub container_entity_unique_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerClosePacket {
    pub window_id: u8,
    pub container_type: u8,
    pub server_side: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimatePacket {
    pub action_type: u8,
    pub entity_runtime_id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemStackSlotInfo {
    /// Bedrock 1.26.70 `ContainerEnumName` (12=Combined, 28=Hotbar, 29=Inventory, 6=Armor, 34=Offhand, 59=Cursor, 60=CreatedOutput).
    pub container: i8,
    pub dynamic_id: Option<i32>,
    pub slot: i8,
    pub stack_net_id: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemStackRequestAction {
    Take {
        amount: i8,
        source: ItemStackSlotInfo,
        destination: ItemStackSlotInfo,
    },
    Place {
        amount: i8,
        source: ItemStackSlotInfo,
        destination: ItemStackSlotInfo,
    },
    Swap {
        source: ItemStackSlotInfo,
        destination: ItemStackSlotInfo,
    },
    Drop {
        amount: i8,
        source: ItemStackSlotInfo,
        randomly: bool,
    },
    Destroy {
        amount: i8,
        source: ItemStackSlotInfo,
    },
    Consume {
        amount: i8,
        source: ItemStackSlotInfo,
    },
    Create {
        slot: i8,
    },
    CraftCreative {
        creative_item_network_id: u32,
        number_of_requested_crafts: i8,
    },
    CraftResultsDeprecated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemStackRequestEntry {
    pub client_request_id: i32,
    pub actions: Vec<ItemStackRequestAction>,
}

/// Bedrock 1.26.70 `ItemStackRequest` (`0x93` = 147) for server-authoritative inventory & Creative spawning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemStackRequestPacket {
    pub requests: Vec<ItemStackRequestEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemStackResponseSlot {
    pub requested_slot: i8,
    pub slot: i8,
    pub amount: i8,
    pub item_stack_net_id: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemStackResponseContainer {
    pub container: i8,
    pub dynamic_id: Option<i32>,
    pub slots: Vec<ItemStackResponseSlot>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemStackResponseEntry {
    /// 0 = Success, 1 = Error
    pub result: i8,
    pub client_request_id: i32,
    pub containers: Option<Vec<ItemStackResponseContainer>>,
}

/// Bedrock 1.26.70 `ItemStackResponse` (`0x94` = 148) confirming or rejecting `ItemStackRequest` actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemStackResponsePacket {
    pub responses: Vec<ItemStackResponseEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PacketViolationWarningPacket {
    pub violation_type: i32,
    pub severity: i32,
    pub packet_id: i32,
    pub context: String,
}
