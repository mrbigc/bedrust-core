mod decode;
mod encode;
mod types;

pub use types::*;

use crate::codec::ProtoError;
use crate::header::PacketHeader;
use crate::ui_packets::{LevelEventPacket, UiPacket, ID_LEVEL_EVENT};

#[derive(Debug, Clone, PartialEq)]
pub enum BedrockPacket {
    Login(LoginPacket),
    RequestNetworkSettings(RequestNetworkSettingsPacket),
    NetworkSettings(NetworkSettingsPacket),
    PlayStatus(PlayStatusPacket),
    ServerToClientHandshake(ServerToClientHandshakePacket),
    ClientToServerHandshake(ClientToServerHandshakePacket),
    Disconnect(DisconnectPacket),
    ResourcePacksInfo(ResourcePacksInfoPacket),
    ResourcePackStack(ResourcePackStackPacket),
    ResourcePackClientResponse(ResourcePackClientResponsePacket),
    Text(TextPacket),
    SetTime(SetTimePacket),
    StartGame(StartGamePacket),
    AddPlayer(AddPlayerPacket),
    AddActor(AddActorPacket),
    RemoveEntity(RemoveEntityPacket),
    MoveActorAbsolute(MoveActorAbsolutePacket),
    MovePlayer(MovePlayerPacket),
    UpdateBlock(UpdateBlockPacket),
    PlayerAction(PlayerActionPacket),
    LevelChunk(LevelChunkPacket),
    RequestChunkRadius(RequestChunkRadiusPacket),
    ChunkRadiusUpdated(ChunkRadiusUpdatedPacket),
    CommandRequest(CommandRequestPacket),
    NetworkChunkPublisherUpdate(NetworkChunkPublisherUpdatePacket),
    SetLocalPlayerAsInitialized(SetLocalPlayerAsInitializedPacket),
    AvailableActorIdentifiers(AvailableActorIdentifiersPacket),
    BiomeDefinitionList(BiomeDefinitionListPacket),
    CraftingData(CraftingDataPacket),
    CreativeContent(CreativeContentPacket),
    ItemStackRequest(ItemStackRequestPacket),
    ItemStackResponse(ItemStackResponsePacket),
    ItemRegistry(ItemRegistryPacket),
    JigsawStructureData(JigsawStructureDataPacket),
    VoxelShapes(VoxelShapesPacket),
    PlayerAuthInput(PlayerAuthInputPacket),
    UpdateAttributes(UpdateAttributesPacket),
    SetPlayerGameType(SetPlayerGameTypePacket),
    SetActorData(SetActorDataPacket),
    SetActorNameTag(SetActorNameTagPacket),
    UpdateAbilities(UpdateAbilitiesPacket),
    InventoryContent(InventoryContentPacket),
    InventoryTransaction(InventoryTransactionPacket),
    MobEquipment(MobEquipmentPacket),
    BlockPickRequest(BlockPickRequestPacket),
    Interact(InteractPacket),
    ContainerOpen(ContainerOpenPacket),
    ContainerClose(ContainerClosePacket),
    Animate(AnimatePacket),
    AddItemActor(AddItemActorPacket),
    TakeItemActor(TakeItemActorPacket),
    SetActorMotion(SetActorMotionPacket),
    LevelEvent(LevelEventPacket),
    LevelSoundEvent(LevelSoundEventPacket),
    ActorEvent(ActorEventPacket),
    ResourcePackDataInfo(ResourcePackDataInfoPacket),
    ResourcePackChunkData(ResourcePackChunkDataPacket),
    ResourcePackChunkRequest(ResourcePackChunkRequestPacket),
    Ui(UiPacket),
    PacketViolationWarning(PacketViolationWarningPacket),
}

impl BedrockPacket {
    pub fn packet_id(&self) -> u16 {
        match self {
            Self::Login(_) => ID_LOGIN,
            Self::RequestNetworkSettings(_) => ID_REQUEST_NETWORK_SETTINGS,
            Self::NetworkSettings(_) => ID_NETWORK_SETTINGS,
            Self::PlayStatus(_) => ID_PLAY_STATUS,
            Self::ServerToClientHandshake(_) => ID_SERVER_TO_CLIENT_HANDSHAKE,
            Self::ClientToServerHandshake(_) => ID_CLIENT_TO_SERVER_HANDSHAKE,
            Self::Disconnect(_) => ID_DISCONNECT,
            Self::ResourcePacksInfo(_) => ID_RESOURCE_PACKS_INFO,
            Self::ResourcePackStack(_) => ID_RESOURCE_PACK_STACK,
            Self::ResourcePackClientResponse(_) => ID_RESOURCE_PACK_CLIENT_RESPONSE,
            Self::Text(_) => ID_TEXT,
            Self::SetTime(_) => ID_SET_TIME,
            Self::StartGame(_) => ID_START_GAME,
            Self::AddPlayer(_) => ID_ADD_PLAYER,
            Self::AddActor(_) => ID_ADD_ACTOR,
            Self::RemoveEntity(_) => ID_REMOVE_ENTITY,
            Self::MoveActorAbsolute(_) => ID_MOVE_ACTOR_ABSOLUTE,
            Self::MovePlayer(_) => ID_MOVE_PLAYER,
            Self::UpdateBlock(_) => ID_UPDATE_BLOCK,
            Self::PlayerAction(_) => ID_PLAYER_ACTION,
            Self::LevelChunk(_) => ID_LEVEL_CHUNK,
            Self::RequestChunkRadius(_) => ID_REQUEST_CHUNK_RADIUS,
            Self::ChunkRadiusUpdated(_) => ID_CHUNK_RADIUS_UPDATED,
            Self::CommandRequest(_) => ID_COMMAND_REQUEST,
            Self::NetworkChunkPublisherUpdate(_) => ID_NETWORK_CHUNK_PUBLISHER_UPDATE,
            Self::SetLocalPlayerAsInitialized(_) => ID_SET_LOCAL_PLAYER_AS_INITIALIZED,
            Self::AvailableActorIdentifiers(_) => ID_AVAILABLE_ACTOR_IDENTIFIERS,
            Self::BiomeDefinitionList(_) => ID_BIOME_DEFINITION_LIST,
            Self::CraftingData(_) => ID_CRAFTING_DATA,
            Self::CreativeContent(_) => ID_CREATIVE_CONTENT,
            Self::ItemStackRequest(_) => ID_ITEM_STACK_REQUEST,
            Self::ItemStackResponse(_) => ID_ITEM_STACK_RESPONSE,
            Self::ItemRegistry(_) => ID_ITEM_REGISTRY,
            Self::JigsawStructureData(_) => ID_JIGSAW_STRUCTURE_DATA,
            Self::VoxelShapes(_) => ID_VOXEL_SHAPES,
            Self::PlayerAuthInput(_) => ID_PLAYER_AUTH_INPUT,
            Self::UpdateAttributes(_) => ID_UPDATE_ATTRIBUTES,
            Self::SetPlayerGameType(_) => ID_SET_PLAYER_GAME_TYPE,
            Self::SetActorData(_) | Self::SetActorNameTag(_) => ID_SET_ACTOR_DATA,
            Self::UpdateAbilities(_) => ID_UPDATE_ABILITIES,
            Self::InventoryContent(_) => ID_INVENTORY_CONTENT,
            Self::InventoryTransaction(_) => ID_INVENTORY_TRANSACTION,
            Self::MobEquipment(_) => ID_MOB_EQUIPMENT,
            Self::BlockPickRequest(_) => ID_BLOCK_PICK_REQUEST,
            Self::Interact(_) => ID_INTERACT,
            Self::ContainerOpen(_) => ID_CONTAINER_OPEN,
            Self::ContainerClose(_) => ID_CONTAINER_CLOSE,
            Self::Animate(_) => ID_ANIMATE,
            Self::AddItemActor(_) => ID_ADD_ITEM_ACTOR,
            Self::TakeItemActor(_) => ID_TAKE_ITEM_ACTOR,
            Self::SetActorMotion(_) => ID_SET_ACTOR_MOTION,
            Self::LevelEvent(_) => ID_LEVEL_EVENT,
            Self::LevelSoundEvent(_) => ID_LEVEL_SOUND_EVENT,
            Self::ActorEvent(_) => ID_ACTOR_EVENT,
            Self::ResourcePackDataInfo(_) => ID_RESOURCE_PACK_DATA_INFO,
            Self::ResourcePackChunkData(_) => ID_RESOURCE_PACK_CHUNK_DATA,
            Self::ResourcePackChunkRequest(_) => ID_RESOURCE_PACK_CHUNK_REQUEST,
            Self::Ui(u) => u.id(),
            Self::PacketViolationWarning(_) => ID_PACKET_VIOLATION_WARNING,
        }
    }

    pub fn decode(raw: &[u8]) -> Result<(PacketHeader, Self), ProtoError> {
        decode::decode_packet(raw)
    }

    pub fn encode(&self, max_capacity: usize) -> Result<Vec<u8>, ProtoError> {
        encode::encode_packet(self, max_capacity)
    }
}

#[cfg(test)]
mod tests;
