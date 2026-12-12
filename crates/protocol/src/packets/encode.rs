use super::*;
use crate::codec::{ProtoError, ProtoWriter};
use crate::header::PacketHeader;

pub(super) fn encode_packet(
    packet: &BedrockPacket,
    max_capacity: usize,
) -> Result<Vec<u8>, ProtoError> {
    let mut w = ProtoWriter::with_max_capacity(max_capacity);
    PacketHeader::new(packet.packet_id()).encode(&mut w)?;
    match packet {
        BedrockPacket::Login(p) => {
            w.write_i32_be(p.client_protocol_version)?;
            let mut conn_req = ProtoWriter::with_max_capacity(max_capacity);
            conn_req.write_u32_le(p.chain_data_json.len() as u32)?;
            conn_req.write_bytes(p.chain_data_json.as_bytes())?;
            conn_req.write_u32_le(p.client_data_jwt.len() as u32)?;
            conn_req.write_bytes(p.client_data_jwt.as_bytes())?;
            w.write_byte_array(&conn_req.into_bytes())?;
        }
        BedrockPacket::RequestNetworkSettings(p) => {
            w.write_i32_be(p.client_protocol_version)?;
        }
        BedrockPacket::NetworkSettings(p) => {
            w.write_u16_le(p.compression_threshold)?;
            w.write_u16_le(p.compression_algorithm)?;
            w.write_bool(p.client_throttle_enabled)?;
            w.write_u8(p.client_throttle_threshold)?;
            w.write_f32_le(p.client_throttle_scalar)?;
            w.write_u8(0)?; // SCTPRecoveryProfileDefault
        }
        BedrockPacket::PlayStatus(p) => {
            w.write_i32_be(p.status as i32)?;
        }
        BedrockPacket::ServerToClientHandshake(p) => {
            w.write_string(&p.jwt)?;
        }
        BedrockPacket::ClientToServerHandshake(_) => {}
        BedrockPacket::Disconnect(p) => {
            w.write_var_i32(p.reason)?;
            w.write_bool(p.hide_disconnect_screen)?;
            if !p.hide_disconnect_screen {
                w.write_string(p.message.as_deref().unwrap_or(""))?;
            }
        }
        BedrockPacket::ResourcePacksInfo(p) => {
            w.write_bool(p.must_accept)?;
            w.write_bool(p.has_addons)?;
            w.write_bool(p.has_scripts)?;
            w.write_bool(false)?; // ForceDisableVibrantVisuals
            w.write_bytes(&[0u8; 16])?; // WorldTemplateUUID
            w.write_string("")?; // WorldTemplateVersion
            w.write_var_u32(p.packs.len() as u32)?;
            for pk in &p.packs {
                w.write_bytes(&parse_uuid_bytes(&pk.uuid))?; // UUID bytes (16B in v766+)
                w.write_string(&pk.version)?;
                w.write_u64_le(pk.size_bytes)?;
                w.write_string(&pk.content_key)?;
                w.write_string(&pk.subpack_name)?;
                w.write_string(&pk.content_id)?;
                w.write_bool(pk.has_scripts)?;
                w.write_bool(false)?; // is_addon_pack
                w.write_bool(false)?; // rtx_enabled
                w.write_string("")?; // cdn_url
            }
        }
        BedrockPacket::ResourcePackStack(p) => {
            w.write_bool(p.must_accept)?;
            w.write_var_u32(p.pack_ids.len() as u32)?;
            for (uuid, version) in &p.pack_ids {
                w.write_string(uuid)?;
                w.write_string(version)?;
                w.write_string("")?; // subpack_name
            }
            w.write_string(&p.base_game_version)?;
            w.write_u32_le(0)?; // Experiments count (u32 LE)
            w.write_bool(false)?; // ExperimentsPreviouslyToggled
            w.write_u8(0)?; // EditorPackTypes
        }
        BedrockPacket::ResourcePackClientResponse(p) => {
            w.write_var_u32(p.status as u32)?;
            w.write_string(p.status.as_str())?;
            if p.status == ResourcePackResponseStatus::SendPacks {
                w.write_var_u32(p.pack_ids.len() as u32)?;
                for id in &p.pack_ids {
                    w.write_string(id)?;
                }
            }
        }
        BedrockPacket::Text(p) => {
            // Bedrock 1.21.130+ / 1.26.70 (protocol 2259) TextPacket layout
            w.write_bool(p.needs_translation)?;
            let category: u8 = if p.text_type == TextType::Chat { 1 } else { 0 };
            w.write_u8(category)?;
            w.write_u8(p.text_type as u8)?;
            if category == 1 {
                w.write_string(&p.source_name)?;
            }
            w.write_string(&p.message)?;
            w.write_string(&p.xuid)?;
            w.write_string("")?; // platform_chat_id
            w.write_bool(false)?; // filtered_message = None
        }
        BedrockPacket::SetTime(p) => {
            w.write_var_i32(p.time)?;
        }
        BedrockPacket::StartGame(p) => {
            // Exact Bedrock 1.26.70 (protocol 2259) StartGame wire layout
            w.write_var_i64(p.entity_unique_id)?;
            w.write_var_u64(p.entity_runtime_id)?;
            w.write_var_i32(p.player_gamemode)?;
            for coord in p.spawn_position {
                w.write_f32_le(coord)?;
            }
            w.write_f32_le(p.pitch)?;
            w.write_f32_le(p.yaw)?;
            w.write_u64_le(p.seed)?;
            w.write_u16_le(0)?; // SpawnBiomeType
            w.write_string("plains")?; // UserDefinedBiomeName
            w.write_var_i32(p.dimension)?;
            w.write_var_i32(p.generator)?;
            w.write_var_i32(p.world_gamemode)?;
            w.write_bool(false)?; // Hardcore
            w.write_var_i32(1)?; // Difficulty (Easy)
                                 // WorldSpawn NetworkBlockPosition (0, 6, 0) — y is unsigned VarU32
            w.write_var_i32(0)?;
            w.write_var_u32(6)?;
            w.write_var_i32(0)?;
            w.write_bool(true)?; // AchievementsDisabled
            w.write_var_i32(0)?; // EditorWorldType
            w.write_bool(false)?; // CreatedInEditor
            w.write_bool(false)?; // ExportedFromEditor
            w.write_u8(0)?; // EditorLevelMigrationVersion
            w.write_var_i32(-1)?; // DayCycleLockTime
            w.write_var_u32(0)?; // EducationEditionOffer
            w.write_bool(false)?; // EducationFeaturesEnabled
            w.write_string("")?; // EducationProductID
            w.write_f32_le(0.0)?; // RainLevel
            w.write_f32_le(0.0)?; // LightningLevel
            w.write_bool(false)?; // ConfirmedPlatformLockedContent
            w.write_bool(true)?; // MultiPlayerGame
            w.write_bool(true)?; // LANBroadcastEnabled
            w.write_var_i32(4)?; // XBLBroadcastMode (Public)
            w.write_var_i32(4)?; // PlatformBroadcastMode (Public)
            w.write_bool(true)?; // CommandsEnabled
            w.write_bool(false)?; // TexturePackRequired
            w.write_var_u32(2)?; // GameRules count (dodaylightcycle, doweathercycle)
            w.write_string("dodaylightcycle")?;
            w.write_bool(true)?; // editable
            w.write_var_u32(1)?; // type = Bool
            w.write_bool(true)?;
            w.write_string("doweathercycle")?;
            w.write_bool(true)?; // editable
            w.write_var_u32(1)?; // type = Bool
            w.write_bool(true)?;
            w.write_u32_le(0)?; // Experiments count (u32 LE)
            w.write_bool(false)?; // ExperimentsPreviouslyToggled
            w.write_bool(false)?; // BonusChestEnabled
            w.write_bool(false)?; // StartWithMapEnabled
            w.write_u8(1)?; // PlayerPermissions (Member)
            w.write_u32_le(4)?; // ServerChunkTickRadius
            w.write_bool(false)?; // HasLockedBehaviourPack
            w.write_bool(false)?; // HasLockedTexturePack
            w.write_bool(false)?; // FromLockedWorldTemplate
            w.write_bool(false)?; // MSAGamerTagsOnly
            w.write_bool(false)?; // FromWorldTemplate
            w.write_bool(false)?; // WorldTemplateSettingsLocked
            w.write_bool(false)?; // OnlySpawnV1Villagers
            w.write_bool(false)?; // PersonaDisabled
            w.write_bool(false)?; // CustomSkinsDisabled
            w.write_bool(false)?; // EmoteChatMuted
            w.write_string("*")?; // BaseGameVersion
            w.write_u32_le(0)?; // LimitedWorldWidth
            w.write_u32_le(0)?; // LimitedWorldDepth
            w.write_bool(true)?; // NewNether
            w.write_string("")?; // EducationSharedResourceURI.ButtonName
            w.write_string("")?; // EducationSharedResourceURI.LinkURI
            w.write_bool(false)?; // ForceExperimentalGameplay Optional (none)
            w.write_u8(0)?; // ChatRestrictionLevel
            w.write_bool(false)?; // DisablePlayerInteractions
            w.write_var_i32(0)?; // ServerEditorConnectionPolicy
            w.write_bool(false)?; // AllowAnonymousBlockDropsInEditorWorlds
            w.write_string(&p.level_id)?;
            w.write_string(&p.world_name)?;
            w.write_string("")?; // TemplateContentIdentity
            w.write_bool(false)?; // Trial
            w.write_var_i32(0)?; // PlayerMovementSettings.RewindHistorySize
            w.write_bool(true)?; // PlayerMovementSettings.ServerAuthoritativeBlockBreaking
            w.write_u64_le(6000)?; // Time
            w.write_var_i32(0)?; // EnchantmentSeed
            w.write_var_u32(0)?; // Custom Blocks count
            w.write_string("")?; // MultiPlayerCorrelationID
            w.write_bool(true)?; // ServerAuthoritativeInventory (ItemStackRequest / ItemStackResponse)
            w.write_string(&p.game_version)?;
            w.write_bytes(&[0x0a, 0x00, 0x00])?; // PropertyData empty NBT compound
            w.write_u64_le(0)?; // ServerBlockStateChecksum
            w.write_bytes(&[0u8; 16])?; // WorldTemplateID
            w.write_bool(false)?; // ClientSideGeneration
            w.write_bool(true)?; // UseBlockNetworkIDHashes (FNV-1a 32-bit NBT block-state hashes)
            w.write_bool(false)?; // ServerAuthoritativeSound
            w.write_bool(false)?; // ServerJoinInformation Optional (none)
            w.write_string("")?; // ServerID
            w.write_string("")?; // ScenarioID
            w.write_string("")?; // WorldID
            w.write_string("")?; // OwnerID
        }
        BedrockPacket::AddPlayer(p) => {
            w.write_string(&p.uuid)?;
            w.write_string(&p.username)?;
            w.write_var_u64(p.runtime_entity_id)?;
            for c in p.position {
                w.write_f32_le(c)?;
            }
            for c in p.velocity {
                w.write_f32_le(c)?;
            }
            w.write_f32_le(p.pitch)?;
            w.write_f32_le(p.yaw)?;
            w.write_f32_le(p.head_yaw)?;
        }
        BedrockPacket::AddActor(p) => {
            w.write_var_i64(p.entity_unique_id)?;
            w.write_var_u64(p.entity_runtime_id)?;
            w.write_string(&p.entity_type)?;
            for c in p.position {
                w.write_f32_le(c)?;
            }
            for c in p.velocity {
                w.write_f32_le(c)?;
            }
            w.write_f32_le(p.pitch)?;
            w.write_f32_le(p.yaw)?;
            w.write_f32_le(p.head_yaw)?;
            w.write_f32_le(p.yaw)?; // body_yaw
            w.write_var_u32(0)?; // attributes count
                                 // Entity metadata (Bedrock 1.26.70: key + VarU32 type + legacy u8 type + value)
            let mut flags: i64 = 1i64 << 15; // Immobile
            if p.invisible {
                flags |= 1i64 << 5; // Invisible
            }
            if !p.name_tag.is_empty() {
                flags |= 1i64 << 14; // AlwaysShowNameTag
            }
            let entry_count = if p.name_tag.is_empty() { 3 } else { 4 };
            w.write_var_u32(entry_count)?;
            // key 0: Flags (Int64 = 7)
            w.write_var_u32(0)?;
            w.write_var_u32(7)?;
            w.write_u8(7)?;
            w.write_var_i64(flags)?;
            if !p.name_tag.is_empty() {
                // key 4: NameTag (String = 4)
                w.write_var_u32(4)?;
                w.write_var_u32(4)?;
                w.write_u8(4)?;
                w.write_string(&p.name_tag)?;
            }
            // key 38: Scale (Float32 = 3)
            w.write_var_u32(38)?;
            w.write_var_u32(3)?;
            w.write_u8(3)?;
            w.write_f32_le(if p.invisible { 0.01 } else { 1.0 })?;
            // key 92: FlagsTwo (Int64 = 7)
            w.write_var_u32(92)?;
            w.write_var_u32(7)?;
            w.write_u8(7)?;
            w.write_var_i64(0)?;
            // EntityProperties (int count, float count) + EntityLinks count
            w.write_var_u32(0)?;
            w.write_var_u32(0)?;
            w.write_var_u32(0)?;
        }
        BedrockPacket::RemoveEntity(p) => {
            w.write_var_i64(p.entity_unique_id)?;
        }
        BedrockPacket::MoveActorAbsolute(p) => {
            w.write_var_u64(p.runtime_entity_id)?;
            w.write_u8(p.flags)?;
            for c in p.position {
                w.write_f32_le(c)?;
            }
            let inv_scale = 256.0f32 / 360.0f32;
            w.write_u8((p.pitch * inv_scale) as u8)?;
            w.write_u8((p.yaw * inv_scale) as u8)?;
            w.write_u8((p.head_yaw * inv_scale) as u8)?;
        }
        BedrockPacket::MovePlayer(p) => {
            w.write_var_u64(p.runtime_entity_id)?;
            for c in p.position {
                w.write_f32_le(c)?;
            }
            w.write_f32_le(p.pitch)?;
            w.write_f32_le(p.yaw)?;
            w.write_f32_le(p.head_yaw)?;
            w.write_u8(p.mode)?;
            w.write_bool(p.on_ground)?;
            w.write_var_u64(0)?; // ridden_runtime_entity_id (0 = not riding)
                                 // Bedrock 1.26.x (protocol 2168+): teleport_data is Option<MovePlayerTeleportData>
            if p.mode == 2 {
                w.write_bool(true)?;
                w.write_u32_le(0)?; // teleportation_cause (0 = Unknown / Command)
                w.write_u32_le(0)?; // source_actor_type
            } else {
                w.write_bool(false)?;
            }
            w.write_var_u64(p.tick)?;
        }
        BedrockPacket::UpdateBlock(p) => {
            w.write_var_i32(p.x)?;
            // Bedrock NetworkBlockPosition.y is unsigned VarU32 (no ZigZag).
            w.write_var_u32(p.y)?;
            w.write_var_i32(p.z)?;
            w.write_var_u32(p.block_runtime_id)?;
            w.write_var_u32(p.flags)?;
            w.write_var_u32(p.layer)?;
        }
        BedrockPacket::PlayerAction(p) => {
            w.write_var_u64(p.runtime_entity_id)?;
            w.write_var_i32(p.action)?;
            w.write_var_i32(p.x)?;
            w.write_var_u32(p.y)?;
            w.write_var_i32(p.z)?;
            w.write_var_i32(p.face)?;
        }
        BedrockPacket::LevelChunk(p) => {
            w.write_var_i32(p.chunk_x)?;
            w.write_var_i32(p.chunk_z)?;
            w.write_var_i32(p.dimension)?;
            w.write_var_u32(p.sub_chunk_count)?;
            w.write_bool(false)?; // SubChunkLimit Optional (none)
            w.write_bool(p.cache_enabled)?;
            w.write_var_u32(0)?; // BlobHashes count
            w.write_byte_array(&p.payload)?;
            w.write_bool(false)?; // ClientBiomeUpdate
        }
        BedrockPacket::CommandRequest(p) => {
            w.write_string(&p.command)?;
            w.write_string(&p.request_id)?;
            w.write_bool(p.is_internal)?;
        }
        BedrockPacket::NetworkChunkPublisherUpdate(p) => {
            w.write_var_i32(p.x)?;
            w.write_var_i32(p.y)?;
            w.write_var_i32(p.z)?;
            w.write_var_u32(p.radius)?;
            w.write_u32_le(0)?; // SavedChunks count
        }
        BedrockPacket::SetLocalPlayerAsInitialized(p) => {
            w.write_var_u64(p.runtime_entity_id)?;
        }
        BedrockPacket::RequestChunkRadius(p) => {
            w.write_var_i32(p.chunk_radius)?;
            w.write_u8(p.max_radius)?;
        }
        BedrockPacket::ChunkRadiusUpdated(p) => {
            w.write_var_i32(p.chunk_radius)?;
        }
        BedrockPacket::AvailableActorIdentifiers(p) => {
            w.write_bytes(&p.nbt_payload)?;
        }
        BedrockPacket::BiomeDefinitionList(p) => {
            if p.nbt_payload.is_empty() {
                w.write_var_u32(0)?; // BiomeDefinitions count
                w.write_var_u32(0)?; // StringList count
            } else {
                w.write_bytes(&p.nbt_payload)?;
            }
        }
        BedrockPacket::CraftingData(_) => {
            // 11 empty recipe/mix lists + clear_recipes = true (Bedrock v2168/v2259)
            for _ in 0..11 {
                w.write_var_u32(0)?;
            }
            w.write_bool(true)?;
        }
        BedrockPacket::CreativeContent(p) => {
            w.write_var_u32(p.groups.len() as u32)?;
            for g in &p.groups {
                w.write_u8(g.category)?;
                w.write_string(&g.name)?;
                // Bedrock 1.26.70 (v2259) NetworkItemInstanceDescriptor:
                // VarI32 id + u16_le count + VarU32 aux + VarI32 block_rid + itemUserData
                w.write_var_i32(g.icon_network_id)?;
                w.write_u16_le(if g.icon_network_id != 0 { 1 } else { 0 })?;
                w.write_var_u32(0)?;
                w.write_var_i32(g.icon_block_runtime_id)?;
                if g.icon_network_id != 0 {
                    // itemUserData: Int16(0) NBT len + u32(0) CanBePlacedOn + u32(0) CanBreak
                    w.write_var_u32(10)?;
                    w.write_bytes(&[0u8; 10])?;
                } else {
                    w.write_var_u32(0)?;
                }
            }
            w.write_var_u32(p.items.len() as u32)?;
            for it in &p.items {
                w.write_var_u32(it.creative_net_id)?;
                // Bedrock 1.26.70 (v2259) NetworkItemInstanceDescriptor
                w.write_var_i32(it.network_id)?;
                w.write_u16_le(if it.network_id != 0 { 1 } else { 0 })?;
                w.write_var_u32(0)?;
                w.write_var_i32(it.block_runtime_id)?;
                if it.network_id != 0 {
                    // itemUserData: Int16(0) NBT len + u32(0) CanBePlacedOn + u32(0) CanBreak
                    w.write_var_u32(10)?;
                    w.write_bytes(&[0u8; 10])?;
                } else {
                    w.write_var_u32(0)?;
                }
                w.write_var_u32(it.group_index)?;
            }
        }
        BedrockPacket::ItemStackRequest(p) => {
            w.write_var_u32(p.requests.len() as u32)?;
            for req in &p.requests {
                w.write_var_i32(req.client_request_id)?;
                w.write_var_u32(req.actions.len() as u32)?;
                for action in &req.actions {
                    match action {
                        ItemStackRequestAction::Take {
                            amount,
                            source,
                            destination,
                        } => {
                            w.write_var_u32(0)?;
                            w.write_u8(0)?;
                            w.write_u8(*amount as u8)?;
                            write_item_stack_slot_info(&mut w, source)?;
                            write_item_stack_slot_info(&mut w, destination)?;
                        }
                        ItemStackRequestAction::Place {
                            amount,
                            source,
                            destination,
                        } => {
                            w.write_var_u32(1)?;
                            w.write_u8(1)?;
                            w.write_u8(*amount as u8)?;
                            write_item_stack_slot_info(&mut w, source)?;
                            write_item_stack_slot_info(&mut w, destination)?;
                        }
                        ItemStackRequestAction::Swap {
                            source,
                            destination,
                        } => {
                            w.write_var_u32(2)?;
                            w.write_u8(2)?;
                            write_item_stack_slot_info(&mut w, source)?;
                            write_item_stack_slot_info(&mut w, destination)?;
                        }
                        ItemStackRequestAction::Drop {
                            amount,
                            source,
                            randomly,
                        } => {
                            w.write_var_u32(3)?;
                            w.write_u8(3)?;
                            w.write_u8(*amount as u8)?;
                            write_item_stack_slot_info(&mut w, source)?;
                            w.write_bool(*randomly)?;
                        }
                        ItemStackRequestAction::Destroy { amount, source } => {
                            w.write_var_u32(4)?;
                            w.write_u8(4)?;
                            w.write_u8(*amount as u8)?;
                            write_item_stack_slot_info(&mut w, source)?;
                        }
                        ItemStackRequestAction::Consume { amount, source } => {
                            w.write_var_u32(5)?;
                            w.write_u8(5)?;
                            w.write_u8(*amount as u8)?;
                            write_item_stack_slot_info(&mut w, source)?;
                        }
                        ItemStackRequestAction::Create { slot } => {
                            w.write_var_u32(6)?;
                            w.write_u8(6)?;
                            w.write_u8(*slot as u8)?;
                        }
                        ItemStackRequestAction::CraftCreative {
                            creative_item_network_id,
                            number_of_requested_crafts,
                        } => {
                            w.write_var_u32(12)?;
                            w.write_u8(14)?;
                            w.write_var_u32(*creative_item_network_id)?;
                            w.write_u8(*number_of_requested_crafts as u8)?;
                        }
                        ItemStackRequestAction::CraftResultsDeprecated => {
                            w.write_var_u32(18)?;
                            w.write_u8(20)?;
                            w.write_var_u32(0)?;
                            w.write_u8(1)?;
                        }
                    }
                }
                w.write_var_u32(0)?; // strings_to_filter
                w.write_u32_le((-1i32) as u32)?; // TextProcessingEventOrigin::Unknown
            }
        }
        BedrockPacket::ItemStackResponse(p) => {
            w.write_var_u32(p.responses.len() as u32)?;
            for resp in &p.responses {
                w.write_u8(resp.result as u8)?;
                w.write_var_i32(resp.client_request_id)?;
                if let Some(containers) = &resp.containers {
                    w.write_bool(true)?;
                    w.write_var_u32(containers.len() as u32)?;
                    for c in containers {
                        w.write_u8(c.container as u8)?;
                        if let Some(dyn_id) = c.dynamic_id {
                            w.write_bool(true)?;
                            w.write_u32_le(dyn_id as u32)?;
                        } else {
                            w.write_bool(false)?;
                        }
                        w.write_var_u32(c.slots.len() as u32)?;
                        for s in &c.slots {
                            w.write_u8(s.requested_slot as u8)?;
                            w.write_u8(s.slot as u8)?;
                            w.write_u8(s.amount as u8)?;
                            if let Some(net_id) = s.item_stack_net_id {
                                w.write_bool(true)?;
                                w.write_var_i32(net_id)?;
                            } else {
                                w.write_bool(false)?;
                            }
                            w.write_string("")?; // RedactableString.unredacted
                            w.write_bool(false)?; // RedactableString.redacted = None
                            w.write_var_i32(0)?; // durability_correction
                        }
                    }
                } else {
                    w.write_bool(false)?;
                }
            }
        }
        BedrockPacket::ItemRegistry(p) => {
            w.write_var_u32(p.items.len() as u32)?;
            for item in &p.items {
                w.write_string(&item.name)?;
                w.write_u16_le(item.runtime_id as u16)?;
                w.write_bool(item.component_based)?;
                w.write_var_i32(item.version)?;
                w.write_bytes(&[0x0A, 0x00, 0x00])?; // Empty NetworkLittleEndian NBT compound
            }
        }
        BedrockPacket::JigsawStructureData(p) => {
            w.write_bytes(&p.nbt_payload)?;
        }
        BedrockPacket::VoxelShapes(_) => {
            w.write_var_u32(0)?; // Shapes
            w.write_var_u32(0)?; // NameMap
            w.write_u16_le(0)?; // CustomShapeCount
        }
        BedrockPacket::PlayerAuthInput(p) => {
            w.write_f32_le(p.pitch)?;
            w.write_f32_le(p.yaw)?;
            for c in p.position {
                w.write_f32_le(c)?;
            }
            w.write_f32_le(0.0)?;
            w.write_f32_le(0.0)?;
            w.write_f32_le(p.head_yaw)?;
        }
        BedrockPacket::UpdateAttributes(p) => {
            w.write_var_u64(p.entity_runtime_id)?;
            w.write_var_u32(p.attributes.len() as u32)?;
            for attr in &p.attributes {
                w.write_f32_le(attr.min)?;
                w.write_f32_le(attr.max)?;
                w.write_f32_le(attr.value)?;
                w.write_f32_le(attr.default_min)?;
                w.write_f32_le(attr.default_max)?;
                w.write_f32_le(attr.default_value)?;
                w.write_string(&attr.name)?;
                w.write_var_u32(0)?; // Modifiers count
            }
            w.write_var_u64(p.tick)?;
        }
        BedrockPacket::SetPlayerGameType(p) => {
            w.write_var_i32(p.gamemode)?;
        }
        BedrockPacket::SetActorData(p) => {
            w.write_var_u64(p.entity_runtime_id)?;
            let mut flags: i64 = 0;
            if p.sneaking {
                flags |= 1i64 << 1; // EntityDataFlagSneaking
            }
            if p.sprinting {
                flags |= 1i64 << 3; // EntityDataFlagSprinting
            }
            if p.breathing {
                flags |= 1i64 << 35; // EntityDataFlagBreathing
            }
            if p.has_gravity {
                flags |= 1i64 << 49; // EntityDataFlagHasGravity
            }
            if p.swimming {
                flags |= 1i64 << 56; // EntityDataFlagSwimming
            }
            w.write_var_u32(7)?; // 7 metadata entries (Bedrock 1.26.70 writes VarUInt32 + legacy u8 type)
                                 // key 0: Flags (Int64 = type 7)
            w.write_var_u32(0)?;
            w.write_var_u32(7)?;
            w.write_u8(7)?;
            w.write_var_i64(flags)?;
            // key 7: AirSupply (Int16 = type 1)
            w.write_var_u32(7)?;
            w.write_var_u32(1)?;
            w.write_u8(1)?;
            w.write_u16_le(p.air_supply as u16)?;
            // key 38: Scale (Float32 = type 3)
            w.write_var_u32(38)?;
            w.write_var_u32(3)?;
            w.write_u8(3)?;
            w.write_f32_le(p.scale)?;
            // key 42: AirSupplyMax (Int16 = type 1)
            w.write_var_u32(42)?;
            w.write_var_u32(1)?;
            w.write_u8(1)?;
            w.write_u16_le(p.max_air_supply as u16)?;
            // key 53: Width (Float32 = type 3)
            w.write_var_u32(53)?;
            w.write_var_u32(3)?;
            w.write_u8(3)?;
            w.write_f32_le(p.width)?;
            // key 54: Height (Float32 = type 3)
            w.write_var_u32(54)?;
            w.write_var_u32(3)?;
            w.write_u8(3)?;
            w.write_f32_le(p.height)?;
            // key 92: FlagsTwo (Int64 = type 7)
            w.write_var_u32(92)?;
            w.write_var_u32(7)?;
            w.write_u8(7)?;
            w.write_var_i64(0)?;
            // EntityProperties (empty)
            w.write_var_u32(0)?;
            w.write_var_u32(0)?;
            w.write_var_u64(p.tick)?;
        }
        BedrockPacket::SetActorNameTag(p) => {
            w.write_var_u64(p.entity_runtime_id)?;
            let mut flags: i64 = 1i64 << 15; // Immobile
            if p.invisible {
                flags |= 1i64 << 5; // Invisible
            }
            if !p.name_tag.is_empty() {
                flags |= 1i64 << 14; // AlwaysShowNameTag
            }
            w.write_var_u32(3)?;
            // key 0: Flags (Int64 = 7)
            w.write_var_u32(0)?;
            w.write_var_u32(7)?;
            w.write_u8(7)?;
            w.write_var_i64(flags)?;
            // key 4: NameTag (String = 4)
            w.write_var_u32(4)?;
            w.write_var_u32(4)?;
            w.write_u8(4)?;
            w.write_string(&p.name_tag)?;
            // key 92: FlagsTwo (Int64 = 7)
            w.write_var_u32(92)?;
            w.write_var_u32(7)?;
            w.write_u8(7)?;
            w.write_var_i64(0)?;
            // EntityProperties (empty)
            w.write_var_u32(0)?;
            w.write_var_u32(0)?;
            w.write_var_u64(p.tick)?;
        }
        BedrockPacket::UpdateAbilities(p) => {
            w.write_u64_le(p.entity_unique_id as u64)?;
            w.write_u8(p.player_permissions)?;
            w.write_u8(p.command_permissions)?;
            w.write_u8(2)?; // 2 layers: Base + Commands
                            // Layer 1: AbilityLayerTypeBase (1)
            w.write_u16_le(1)?;
            let all_abilities: u32 = (1 << 20) - 1;
            let mut values: u32 = (1 << 0) // Build
                    | (1 << 1) // Mine
                    | (1 << 2) // DoorsAndSwitches
                    | (1 << 3) // OpenContainers
                    | (1 << 4) // AttackPlayers
                    | (1 << 5); // AttackMobs
            if p.invulnerable {
                values |= 1 << 8; // Invulnerable
            }
            if p.flying {
                values |= 1 << 9; // Flying
            }
            if p.may_fly {
                values |= 1 << 10; // MayFly
            }
            if p.instabuild {
                values |= 1 << 11; // Instabuild (Creative catalog + instant break)
            }
            w.write_u32_le(all_abilities)?;
            w.write_u32_le(values)?;
            w.write_f32_le(0.05)?; // Base FlySpeed
            w.write_f32_le(1.0)?; // Base VerticalFlySpeed
            w.write_f32_le(p.walk_speed)?;
            // Layer 2: AbilityLayerTypeCommands (3)
            w.write_u16_le(3)?;
            w.write_u32_le((1 << 13) | (1 << 19))?; // FlySpeed | VerticalFlySpeed
            w.write_u32_le(0)?;
            w.write_f32_le(p.fly_speed)?;
            w.write_f32_le(1.0)?;
            w.write_f32_le(p.walk_speed)?;
        }
        BedrockPacket::InventoryContent(p) => {
            w.write_var_u32(p.window_id)?;
            w.write_var_u32(p.slot_count as u32)?;
            for idx in 0..p.slot_count {
                if let Some(Some(slot)) = p.items.get(idx) {
                    // Bedrock 1.26.70 populated NetworkItemStackDescriptorV2
                    w.write_u16_le(slot.network_id as u16)?;
                    w.write_u16_le(slot.count)?;
                    w.write_var_u32(0)?; // aux_value
                    w.write_bool(slot.stack_net_id != 0)?;
                    if slot.stack_net_id != 0 {
                        w.write_var_i32(slot.stack_net_id)?;
                    }
                    w.write_var_u32(slot.block_runtime_id)?;
                    w.write_var_u32(0)?; // empty user_data_buffer
                } else {
                    // Bedrock 1.26.70 empty NetworkItemStackDescriptorV2
                    w.write_u16_le(0)?;
                    w.write_u16_le(0)?;
                    w.write_var_u32(0)?;
                    w.write_bool(false)?;
                    w.write_var_u32(0)?;
                    w.write_var_u32(0)?;
                }
            }
            // FullContainerName (exact Bedrock 1.26.70 / v2259 ContainerEnumName)
            let container_id: u8 = match p.window_id {
                0 => 12,   // CombinedHotbarAndInventoryContainer
                119 => 34, // OffhandContainer
                120 => 6,  // ArmorContainer
                _ => 12,
            };
            w.write_u8(container_id)?;
            w.write_bool(false)?;
            // StorageItem (empty NetworkItemStackDescriptorV2)
            w.write_u16_le(0)?;
            w.write_u16_le(0)?;
            w.write_var_u32(0)?;
            w.write_bool(false)?;
            w.write_var_u32(0)?;
            w.write_var_u32(0)?;
        }
        BedrockPacket::MobEquipment(p) => {
            w.write_var_u64(p.entity_runtime_id)?;
            write_network_item_stack(&mut w, p.item.as_ref())?;
            w.write_u8(p.slot)?;
            w.write_u8(p.selected_slot)?;
            w.write_u8(p.window_id)?;
        }
        BedrockPacket::BlockPickRequest(p) => {
            w.write_var_i32(p.x)?;
            w.write_var_i32(p.y)?;
            w.write_var_i32(p.z)?;
            w.write_bool(p.add_user_data)?;
            w.write_u8(p.hotbar_slot)?;
        }
        BedrockPacket::InventoryTransaction(_) => {
            // Server-bound transaction; minimal wire stub for completeness
            w.write_var_i32(0)?;
            w.write_var_u32(0)?;
            w.write_var_u32(0)?;
        }
        BedrockPacket::Interact(p) => {
            w.write_u8(p.action_type)?;
            w.write_var_u64(p.target_entity_runtime_id)?;
            if let Some(pos) = p.position {
                w.write_bool(true)?;
                for c in pos {
                    w.write_f32_le(c)?;
                }
            } else {
                w.write_bool(false)?;
            }
        }
        BedrockPacket::ContainerOpen(p) => {
            w.write_u8(p.window_id)?;
            w.write_u8(p.container_type)?;
            w.write_var_i32(p.x)?;
            w.write_var_u32(p.y as u32)?;
            w.write_var_i32(p.z)?;
            w.write_var_i64(p.container_entity_unique_id)?;
        }
        BedrockPacket::ContainerClose(p) => {
            w.write_u8(p.window_id)?;
            w.write_u8(p.container_type)?;
            w.write_bool(p.server_side)?;
        }
        BedrockPacket::Animate(p) => {
            w.write_u8(p.action_type)?;
            w.write_var_u64(p.entity_runtime_id)?;
        }
        BedrockPacket::AddItemActor(p) => {
            w.write_var_i64(p.entity_unique_id)?;
            w.write_var_u64(p.entity_runtime_id)?;
            // ItemInstance (Bedrock 1.26.70)
            w.write_u16_le(p.item.network_id as u16)?;
            w.write_u16_le(p.item.count)?;
            w.write_var_u32(0)?; // MetadataValue
            w.write_bool(p.item.stack_net_id != 0)?;
            if p.item.stack_net_id != 0 {
                w.write_var_i32(p.item.stack_net_id)?;
            }
            w.write_var_u32(p.item.block_runtime_id)?;
            if p.item.network_id != 0 {
                w.write_var_u32(10)?;
                w.write_bytes(&[0u8; 10])?;
            } else {
                w.write_var_u32(0)?;
            }
            for c in p.position {
                w.write_f32_le(c)?;
            }
            for c in p.velocity {
                w.write_f32_le(c)?;
            }
            w.write_var_u32(0)?; // Empty EntityMetadata map
            w.write_bool(p.from_fishing)?;
        }
        BedrockPacket::TakeItemActor(p) => {
            w.write_var_u64(p.item_entity_runtime_id)?;
            w.write_var_u64(p.taker_entity_runtime_id)?;
        }
        BedrockPacket::SetActorMotion(p) => {
            w.write_var_u64(p.entity_runtime_id)?;
            for c in p.velocity {
                w.write_f32_le(c)?;
            }
            w.write_var_u64(p.tick)?;
        }
        BedrockPacket::LevelEvent(p) => {
            w.write_var_i32(p.event_type)?;
            for c in p.position {
                w.write_f32_le(c)?;
            }
            w.write_var_i32(p.event_data)?;
        }
        BedrockPacket::LevelSoundEvent(p) => {
            // Bedrock 1.26.70 (v1001+) LevelSoundEventPacket wire layout
            w.write_string(&p.event_name)?;
            for c in p.position {
                w.write_f32_le(c)?;
            }
            w.write_var_i32(p.data)?;
            w.write_string(&p.actor_identifier)?;
            w.write_bool(p.is_baby_mob)?;
            w.write_bool(p.is_global)?;
            w.write_u64_le(u64::MAX)?; // entity_unique_id (-1)
            w.write_bool(false)?; // fire_at_position = None
        }
        BedrockPacket::ActorEvent(p) => {
            // Bedrock 1.26.70 (v2259) ActorEventPacket: runtime_id, event_id, data, optional fire_at_position
            w.write_var_u64(p.entity_runtime_id)?;
            w.write_u8(p.event_id)?;
            w.write_var_i32(p.data)?;
            w.write_bool(false)?; // fire_at_position = None
        }
        BedrockPacket::ResourcePackDataInfo(p) => {
            w.write_string(&p.pack_id)?;
            w.write_u32_le(p.max_chunk_size)?;
            w.write_u32_le(p.chunk_count)?;
            w.write_u64_le(p.compressed_pack_size)?;
            w.write_byte_array(&p.sha256)?;
            w.write_bool(p.is_premium)?;
            w.write_u8(p.pack_type)?;
        }
        BedrockPacket::ResourcePackChunkData(p) => {
            w.write_string(&p.pack_id)?;
            w.write_u32_le(p.chunk_index)?;
            w.write_u64_le(p.progress)?;
            w.write_byte_array(&p.payload)?;
        }
        BedrockPacket::ResourcePackChunkRequest(p) => {
            w.write_string(&p.pack_id)?;
            w.write_u32_le(p.chunk_index)?;
        }
        BedrockPacket::Ui(u) => {
            return u.encode();
        }
        BedrockPacket::PacketViolationWarning(p) => {
            w.write_var_i32(p.violation_type)?;
            w.write_var_i32(p.severity)?;
            w.write_var_i32(p.packet_id)?;
            w.write_string(&p.context)?;
        }
    }
    Ok(w.into_bytes())
}

/// Parses a hyphenated or plain 32-hex-char UUID string into 16 raw bytes.
fn parse_uuid_bytes(uuid: &str) -> [u8; 16] {
    let mut out = [0u8; 16];
    let mut nibbles = [0u8; 32];
    let mut n = 0usize;
    for b in uuid.bytes() {
        let v = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => continue,
        };
        if n < 32 {
            nibbles[n] = v;
            n += 1;
        }
    }
    if n == 32 {
        for i in 0..16 {
            out[i] = (nibbles[i * 2] << 4) | nibbles[i * 2 + 1];
        }
    }
    out
}

/// Writes a Bedrock `1.26.70` (`v2168+`) `NetworkItemStackDescriptorV2`.
pub(super) fn write_network_item_stack(
    w: &mut ProtoWriter,
    item: Option<&InventorySlotItem>,
) -> Result<(), ProtoError> {
    if let Some(slot) = item {
        w.write_u16_le(slot.network_id as u16)?;
        w.write_u16_le(slot.count)?;
        w.write_var_u32(0)?;
        w.write_bool(slot.stack_net_id != 0)?;
        if slot.stack_net_id != 0 {
            w.write_var_i32(slot.stack_net_id)?;
        }
        w.write_var_u32(slot.block_runtime_id)?;
        w.write_var_u32(0)?;
    } else {
        w.write_u16_le(0)?;
        w.write_u16_le(0)?;
        w.write_var_u32(0)?;
        w.write_bool(false)?;
        w.write_var_u32(0)?;
        w.write_var_u32(0)?;
    }
    Ok(())
}

fn write_item_stack_slot_info(
    w: &mut ProtoWriter,
    slot: &ItemStackSlotInfo,
) -> Result<(), ProtoError> {
    w.write_u8(slot.container as u8)?;
    if let Some(dyn_id) = slot.dynamic_id {
        w.write_bool(true)?;
        w.write_u32_le(dyn_id as u32)?;
    } else {
        w.write_bool(false)?;
    }
    w.write_u8(slot.slot as u8)?;
    // Bedrock 1.26.70 (v2259) StackRequestSlotInfo.StackNetworkID is fixed 4-byte LE Int32.
    w.write_u32_le(slot.stack_net_id as u32)?;
    Ok(())
}
