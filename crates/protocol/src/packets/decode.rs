use super::*;
use crate::codec::{ProtoError, ProtoReader};
use crate::header::PacketHeader;
use crate::ui_packets::{
    LevelEventPacket, UiPacket, ID_BOSS_EVENT, ID_LEVEL_EVENT, ID_MOB_EFFECT,
    ID_MODAL_FORM_REQUEST, ID_MODAL_FORM_RESPONSE, ID_REMOVE_OBJECTIVE, ID_RESPAWN,
    ID_SET_DISPLAY_OBJECTIVE, ID_SET_SCORE, ID_SET_TITLE,
};

pub(super) fn decode_packet(raw: &[u8]) -> Result<(PacketHeader, BedrockPacket), ProtoError> {
    let mut r = ProtoReader::new(raw);
    let header = PacketHeader::decode(&mut r)?;
    let packet = match header.packet_id {
        ID_LOGIN => {
            let client_protocol_version = r.read_i32_be()?;
            let conn_req = r.read_byte_array(512 * 1024)?;
            let mut cr = ProtoReader::new(&conn_req);
            let chain_len = cr.read_u32_le()? as usize;
            let chain_bytes = cr.read_bytes(chain_len)?;
            let chain_data_json =
                String::from_utf8(chain_bytes.to_vec()).map_err(|_| ProtoError::InvalidUtf8)?;
            let client_len = cr.read_u32_le()? as usize;
            let client_bytes = cr.read_bytes(client_len)?;
            let client_data_jwt =
                String::from_utf8(client_bytes.to_vec()).map_err(|_| ProtoError::InvalidUtf8)?;
            BedrockPacket::Login(LoginPacket {
                client_protocol_version,
                chain_data_json,
                client_data_jwt,
            })
        }
        ID_REQUEST_NETWORK_SETTINGS => {
            let client_protocol_version = r.read_i32_be()?;
            BedrockPacket::RequestNetworkSettings(RequestNetworkSettingsPacket {
                client_protocol_version,
            })
        }
        ID_NETWORK_SETTINGS => {
            let compression_threshold = r.read_u16_le()?;
            let compression_algorithm = r.read_u16_le()?;
            let client_throttle_enabled = r.read_bool()?;
            let client_throttle_threshold = r.read_u8()?;
            let client_throttle_scalar = r.read_f32_le()?;
            let _sctp_recovery_profile = r.read_u8()?;
            BedrockPacket::NetworkSettings(NetworkSettingsPacket {
                compression_threshold,
                compression_algorithm,
                client_throttle_enabled,
                client_throttle_threshold,
                client_throttle_scalar,
            })
        }
        ID_PLAY_STATUS => {
            let status = PlayStatus::from_i32(r.read_i32_be()?)?;
            BedrockPacket::PlayStatus(PlayStatusPacket { status })
        }
        ID_SERVER_TO_CLIENT_HANDSHAKE => {
            let jwt = r.read_string(16384)?;
            BedrockPacket::ServerToClientHandshake(ServerToClientHandshakePacket { jwt })
        }
        ID_CLIENT_TO_SERVER_HANDSHAKE => {
            BedrockPacket::ClientToServerHandshake(ClientToServerHandshakePacket)
        }
        ID_DISCONNECT => {
            let reason = r.read_var_i32()?;
            let hide_disconnect_screen = r.read_bool()?;
            let message = if hide_disconnect_screen {
                None
            } else {
                Some(r.read_string(4096)?)
            };
            BedrockPacket::Disconnect(DisconnectPacket {
                reason,
                hide_disconnect_screen,
                message,
            })
        }
        ID_RESOURCE_PACKS_INFO => {
            let must_accept = r.read_bool()?;
            let has_addons = r.read_bool()?;
            let has_scripts = r.read_bool()?;
            let _force_disable_vibrant = r.read_bool()?;
            let _world_template_uuid = r.read_bytes(16)?;
            let _world_template_version = r.read_string(64)?;
            let _pack_count = r.read_var_u32()?;
            BedrockPacket::ResourcePacksInfo(ResourcePacksInfoPacket {
                must_accept,
                has_addons,
                has_scripts,
                packs: Vec::new(),
            })
        }
        ID_RESOURCE_PACK_STACK => {
            let must_accept = r.read_bool()?;
            let _texture_count = r.read_var_u32()?;
            let base_game_version = r.read_string(64)?;
            let _experiments_count = r.read_u32_le()?;
            let _experiments_prev_toggled = r.read_bool()?;
            let _editor_pack_types = r.read_u8()?;
            BedrockPacket::ResourcePackStack(ResourcePackStackPacket {
                must_accept,
                base_game_version,
                pack_ids: Vec::new(),
            })
        }
        ID_RESOURCE_PACK_CLIENT_RESPONSE => {
            // Bedrock 1.26.70 (protocol 2259): VarUInt32 status + status name String + optional PacksToDownload slice
            let status = ResourcePackResponseStatus::from_u32(r.read_var_u32()?)?;
            let _status_name = r.read_string(64)?;
            let mut pack_ids = Vec::new();
            if status == ResourcePackResponseStatus::SendPacks {
                let count = r.read_var_u32()? as usize;
                if count > 128 {
                    return Err(ProtoError::CapacityExceeded {
                        needed: count,
                        max: 128,
                    });
                }
                pack_ids.reserve(count);
                for _ in 0..count {
                    pack_ids.push(r.read_string(128)?);
                }
            }
            BedrockPacket::ResourcePackClientResponse(ResourcePackClientResponsePacket {
                status,
                pack_ids,
            })
        }
        ID_TEXT => {
            // Bedrock 1.21.130+ / 1.26.70 (protocol 2259) TextPacket layout
            let needs_translation = r.read_bool()?;
            let category = r.read_u8()?;
            let raw_type = r.read_u8()?;
            let text_type = TextType::from_u8(raw_type).unwrap_or(TextType::Raw);
            let source_name = if category == 1 {
                r.read_string(128)?
            } else {
                String::new()
            };
            let message = r.read_string(4096)?;
            if category == 2 {
                let param_count = r.read_var_u32()?.min(32);
                for _ in 0..param_count {
                    let _ = r.read_string(512)?;
                }
            }
            let xuid = r.read_string(64)?;
            let _platform_chat_id = if r.remaining() > 0 {
                r.read_string(128).unwrap_or_default()
            } else {
                String::new()
            };
            if r.remaining() > 0 && r.read_bool().unwrap_or(false) {
                let _ = r.read_string(4096);
            }
            BedrockPacket::Text(TextPacket {
                text_type,
                needs_translation,
                source_name,
                message,
                xuid,
            })
        }
        ID_SET_TIME => {
            let time = r.read_var_i32()?;
            BedrockPacket::SetTime(SetTimePacket { time })
        }
        ID_START_GAME => {
            let entity_unique_id = r.read_var_i64()?;
            let entity_runtime_id = r.read_var_u64()?;
            let player_gamemode = r.read_var_i32()?;
            let spawn_position = [r.read_f32_le()?, r.read_f32_le()?, r.read_f32_le()?];
            let pitch = r.read_f32_le()?;
            let yaw = r.read_f32_le()?;
            let seed = r.read_u64_le()?;
            let _spawn_biome_type = r.read_u16_le()?;
            let _user_biome_name = r.read_string(128)?;
            let dimension = r.read_var_i32()?;
            let generator = r.read_var_i32()?;
            let world_gamemode = r.read_var_i32()?;
            let _hardcore = r.read_bool()?;
            let _difficulty = r.read_var_i32()?;
            let _spawn_x = r.read_var_i32()?;
            let _spawn_y = r.read_var_i32()?;
            let _spawn_z = r.read_var_i32()?;
            let _achievements_disabled = r.read_bool()?;
            let _editor_world_type = r.read_var_i32()?;
            let _created_in_editor = r.read_bool()?;
            let _exported_from_editor = r.read_bool()?;
            let _editor_migration_ver = r.read_u8()?;
            let _day_cycle_lock_time = r.read_var_i32()?;
            let _edu_offer = r.read_var_u32()?;
            let _edu_features = r.read_bool()?;
            let _edu_product_id = r.read_string(128)?;
            let _rain_level = r.read_f32_le()?;
            let _lightning_level = r.read_f32_le()?;
            let _confirmed_platform_locked = r.read_bool()?;
            let _multiplayer_game = r.read_bool()?;
            let _lan_broadcast = r.read_bool()?;
            let _xbl_broadcast_mode = r.read_var_i32()?;
            let _platform_broadcast_mode = r.read_var_i32()?;
            let _commands_enabled = r.read_bool()?;
            let _texture_pack_required = r.read_bool()?;
            let gamerules_len = (r.read_var_u32()? as usize).min(128);
            for _ in 0..gamerules_len {
                let _rule_name = r.read_string(128)?;
                let _editable = r.read_bool()?;
                let rule_type = r.read_var_u32()?;
                match rule_type {
                    1 => {
                        let _ = r.read_bool()?;
                    }
                    2 => {
                        let _ = r.read_var_i32()?;
                    }
                    3 => {
                        let _ = r.read_f32_le()?;
                    }
                    _ => {}
                }
            }
            let _experiments_len = r.read_u32_le()?;
            let _experiments_prev = r.read_bool()?;
            let _bonus_chest = r.read_bool()?;
            let _start_with_map = r.read_bool()?;
            let _player_perms = r.read_u8()?;
            let _chunk_tick_radius = r.read_u32_le()?;
            let _has_locked_bp = r.read_bool()?;
            let _has_locked_tp = r.read_bool()?;
            let _from_locked_wt = r.read_bool()?;
            let _msa_only = r.read_bool()?;
            let _from_wt = r.read_bool()?;
            let _wt_settings_locked = r.read_bool()?;
            let _only_v1_villagers = r.read_bool()?;
            let _persona_disabled = r.read_bool()?;
            let _custom_skins_disabled = r.read_bool()?;
            let _emote_chat_muted = r.read_bool()?;
            let _base_game_version = r.read_string(64)?;
            let _limited_w = r.read_u32_le()?;
            let _limited_d = r.read_u32_le()?;
            let _new_nether = r.read_bool()?;
            let _edu_btn = r.read_string(128)?;
            let _edu_uri = r.read_string(128)?;
            let has_force_exp = r.read_bool()?;
            if has_force_exp {
                let _ = r.read_bool()?;
            }
            let _chat_restriction = r.read_u8()?;
            let _disable_interactions = r.read_bool()?;
            let _editor_conn_policy = r.read_var_i32()?;
            let _allow_anon_drops = r.read_bool()?;
            let level_id = r.read_string(128)?;
            let world_name = r.read_string(128)?;
            let _template_identity = r.read_string(128)?;
            let _trial = r.read_bool()?;
            let _rewind_history = r.read_var_i32()?;
            let _server_auth_block_break = r.read_bool()?;
            let _time = r.read_u64_le()?;
            let _enchantment_seed = r.read_var_i32()?;
            let _blocks_len = r.read_var_u32()?;
            let _multiplayer_corr_id = r.read_string(128)?;
            let _server_auth_inv = r.read_bool()?;
            let game_version = r.read_string(64)?;
            // PropertyData empty NBT compound: 0x0a 0x00 0x00
            let _prop_nbt = r.read_bytes(3)?;
            let _block_state_checksum = r.read_u64_le()?;
            let _world_template_id = r.read_bytes(16)?;
            let _client_side_gen = r.read_bool()?;
            let _use_block_net_hashes = r.read_bool()?;
            let _server_auth_sound = r.read_bool()?;
            let _has_server_join_info = r.read_bool()?;
            let _server_id = r.read_string(128)?;
            let _scenario_id = r.read_string(128)?;
            let _world_id = r.read_string(128)?;
            let _owner_id = r.read_string(128)?;
            BedrockPacket::StartGame(StartGamePacket {
                entity_unique_id,
                entity_runtime_id,
                player_gamemode,
                spawn_position,
                pitch,
                yaw,
                seed,
                dimension,
                generator,
                world_gamemode,
                level_id,
                world_name,
                game_version,
            })
        }
        ID_ADD_PLAYER => {
            let uuid = r.read_string(64)?;
            let username = r.read_string(128)?;
            let runtime_entity_id = r.read_var_u64()?;
            let position = [r.read_f32_le()?, r.read_f32_le()?, r.read_f32_le()?];
            let velocity = [r.read_f32_le()?, r.read_f32_le()?, r.read_f32_le()?];
            let pitch = r.read_f32_le()?;
            let yaw = r.read_f32_le()?;
            let head_yaw = r.read_f32_le()?;
            BedrockPacket::AddPlayer(AddPlayerPacket {
                uuid,
                username,
                runtime_entity_id,
                position,
                velocity,
                pitch,
                yaw,
                head_yaw,
            })
        }
        ID_ADD_ACTOR => {
            let entity_unique_id = r.read_var_i64()?;
            let entity_runtime_id = r.read_var_u64()?;
            let entity_type = r.read_string(128)?;
            let position = [r.read_f32_le()?, r.read_f32_le()?, r.read_f32_le()?];
            let velocity = [r.read_f32_le()?, r.read_f32_le()?, r.read_f32_le()?];
            let pitch = r.read_f32_le()?;
            let yaw = r.read_f32_le()?;
            let head_yaw = r.read_f32_le()?;
            BedrockPacket::AddActor(AddActorPacket {
                entity_unique_id,
                entity_runtime_id,
                entity_type,
                position,
                velocity,
                pitch,
                yaw,
                head_yaw,
                name_tag: String::new(),
                invisible: false,
            })
        }
        ID_REMOVE_ENTITY => {
            let entity_unique_id = r.read_var_i64()?;
            BedrockPacket::RemoveEntity(RemoveEntityPacket { entity_unique_id })
        }
        ID_MOVE_ACTOR_ABSOLUTE => {
            let runtime_entity_id = r.read_var_u64()?;
            let flags = r.read_u8()?;
            let position = [r.read_f32_le()?, r.read_f32_le()?, r.read_f32_le()?];
            let scale = 360.0f32 / 256.0f32;
            let pitch = (r.read_u8()? as f32) * scale;
            let yaw = (r.read_u8()? as f32) * scale;
            let head_yaw = (r.read_u8()? as f32) * scale;
            BedrockPacket::MoveActorAbsolute(MoveActorAbsolutePacket {
                runtime_entity_id,
                flags,
                position,
                pitch,
                yaw,
                head_yaw,
            })
        }
        ID_MOVE_PLAYER => {
            let runtime_entity_id = r.read_var_u64()?;
            let position = [r.read_f32_le()?, r.read_f32_le()?, r.read_f32_le()?];
            let pitch = r.read_f32_le()?;
            let yaw = r.read_f32_le()?;
            let head_yaw = r.read_f32_le()?;
            let mode = r.read_u8()?;
            let on_ground = r.read_bool()?;
            let _ridden_runtime_entity_id = r.read_var_u64()?;
            if r.read_bool()? {
                let _teleport_cause = r.read_u32_le()?;
                let _source_entity_type = r.read_u32_le()?;
            }
            let tick = r.read_var_u64()?;
            BedrockPacket::MovePlayer(MovePlayerPacket {
                runtime_entity_id,
                position,
                pitch,
                yaw,
                head_yaw,
                mode,
                on_ground,
                tick,
            })
        }
        ID_UPDATE_BLOCK => {
            let x = r.read_var_i32()?;
            let y = r.read_var_u32()?;
            let z = r.read_var_i32()?;
            let block_runtime_id = r.read_var_u32()?;
            let flags = r.read_var_u32()?;
            let layer = r.read_var_u32()?;
            BedrockPacket::UpdateBlock(UpdateBlockPacket {
                x,
                y,
                z,
                block_runtime_id,
                flags,
                layer,
            })
        }
        ID_PLAYER_ACTION => {
            let runtime_entity_id = r.read_var_u64()?;
            let action = r.read_var_i32()?;
            let x = r.read_var_i32()?;
            let y = r.read_var_u32()?;
            let z = r.read_var_i32()?;
            let face = r.read_var_i32()?;
            BedrockPacket::PlayerAction(PlayerActionPacket {
                runtime_entity_id,
                action,
                x,
                y,
                z,
                face,
            })
        }
        ID_LEVEL_CHUNK => {
            let chunk_x = r.read_var_i32()?;
            let chunk_z = r.read_var_i32()?;
            let dimension = r.read_var_i32()?;
            let sub_chunk_count = r.read_var_u32()?;
            let has_limit = r.read_bool()?;
            if has_limit {
                let _ = r.read_var_i32()?;
            }
            let cache_enabled = r.read_bool()?;
            let blob_count = r.read_var_u32()? as usize;
            for _ in 0..blob_count {
                let _ = r.read_u64_le()?;
            }
            let payload = r.read_byte_array(1024 * 1024)?;
            let _client_biome_update = r.read_bool()?;
            BedrockPacket::LevelChunk(LevelChunkPacket {
                chunk_x,
                chunk_z,
                dimension,
                sub_chunk_count,
                cache_enabled,
                payload,
            })
        }
        ID_COMMAND_REQUEST => {
            let command = r.read_string(512)?;
            let request_id = r.read_string(64)?;
            let is_internal = r.read_bool()?;
            BedrockPacket::CommandRequest(CommandRequestPacket {
                command,
                request_id,
                is_internal,
            })
        }
        ID_NETWORK_CHUNK_PUBLISHER_UPDATE => {
            let x = r.read_var_i32()?;
            let y = r.read_var_i32()?;
            let z = r.read_var_i32()?;
            let radius = r.read_var_u32()?;
            let saved_count = r.read_u32_le()? as usize;
            for _ in 0..saved_count.min(9216) {
                let _ = r.read_var_i32()?;
                let _ = r.read_var_i32()?;
            }
            BedrockPacket::NetworkChunkPublisherUpdate(NetworkChunkPublisherUpdatePacket {
                x,
                y,
                z,
                radius,
            })
        }
        ID_SET_LOCAL_PLAYER_AS_INITIALIZED => {
            let runtime_entity_id = r.read_var_u64()?;
            BedrockPacket::SetLocalPlayerAsInitialized(SetLocalPlayerAsInitializedPacket {
                runtime_entity_id,
            })
        }
        ID_REQUEST_CHUNK_RADIUS => {
            let chunk_radius = r.read_var_i32()?;
            let max_radius = r.read_u8()?;
            BedrockPacket::RequestChunkRadius(RequestChunkRadiusPacket {
                chunk_radius,
                max_radius,
            })
        }
        ID_CHUNK_RADIUS_UPDATED => {
            let chunk_radius = r.read_var_i32()?;
            BedrockPacket::ChunkRadiusUpdated(ChunkRadiusUpdatedPacket { chunk_radius })
        }
        ID_AVAILABLE_ACTOR_IDENTIFIERS => {
            let nbt_payload = r.read_bytes(r.remaining())?.to_vec();
            BedrockPacket::AvailableActorIdentifiers(AvailableActorIdentifiersPacket {
                nbt_payload,
            })
        }
        ID_BIOME_DEFINITION_LIST => {
            let nbt_payload = r.read_bytes(r.remaining())?.to_vec();
            BedrockPacket::BiomeDefinitionList(BiomeDefinitionListPacket { nbt_payload })
        }
        ID_CRAFTING_DATA => BedrockPacket::CraftingData(CraftingDataPacket),
        ID_CREATIVE_CONTENT => {
            let group_count = r.read_var_u32()? as usize;
            let mut groups = Vec::with_capacity(group_count.min(256));
            for _ in 0..group_count.min(256) {
                let category = r.read_u8()?;
                let name = r.read_string(128)?;
                let icon_network_id = r.read_var_i32()?;
                let _icon_stack_size = r.read_u16_le()?;
                let _icon_aux = r.read_var_u32()?;
                let icon_block_runtime_id = r.read_var_i32()?;
                let _icon_user_data = r.read_byte_array(4096)?;
                groups.push(CreativeGroupEntry {
                    category,
                    name,
                    icon_network_id,
                    icon_block_runtime_id,
                });
            }
            let item_count = r.read_var_u32()? as usize;
            let mut items = Vec::with_capacity(item_count.min(4096));
            for _ in 0..item_count.min(4096) {
                let creative_net_id = r.read_var_u32()?;
                let network_id = r.read_var_i32()?;
                let _stack_size = r.read_u16_le()?;
                let _aux = r.read_var_u32()?;
                let block_runtime_id = r.read_var_i32()?;
                let _user_data = r.read_byte_array(4096)?;
                let group_index = r.read_var_u32()?;
                items.push(CreativeItemEntry {
                    creative_net_id,
                    network_id,
                    block_runtime_id,
                    group_index,
                });
            }
            BedrockPacket::CreativeContent(CreativeContentPacket { groups, items })
        }
        ID_ITEM_STACK_REQUEST => {
            let req_count = (r.read_var_u32()? as usize).min(64);
            let mut requests = Vec::with_capacity(req_count);
            for _ in 0..req_count {
                let client_request_id = r.read_var_i32()?;
                let action_count = (r.read_var_u32()? as usize).min(64);
                let mut actions = Vec::with_capacity(action_count);
                let mut parse_ok = true;
                for _ in 0..action_count {
                    let type_id = r.read_var_u32()?;
                    let _legacy_type_id = r.read_u8()?;
                    match type_id {
                        0 => {
                            let amount = r.read_u8()? as i8;
                            let source = read_item_stack_slot_info(&mut r)?;
                            let destination = read_item_stack_slot_info(&mut r)?;
                            actions.push(ItemStackRequestAction::Take {
                                amount,
                                source,
                                destination,
                            });
                        }
                        1 => {
                            let amount = r.read_u8()? as i8;
                            let source = read_item_stack_slot_info(&mut r)?;
                            let destination = read_item_stack_slot_info(&mut r)?;
                            actions.push(ItemStackRequestAction::Place {
                                amount,
                                source,
                                destination,
                            });
                        }
                        2 => {
                            let source = read_item_stack_slot_info(&mut r)?;
                            let destination = read_item_stack_slot_info(&mut r)?;
                            actions.push(ItemStackRequestAction::Swap {
                                source,
                                destination,
                            });
                        }
                        3 => {
                            let amount = r.read_u8()? as i8;
                            let source = read_item_stack_slot_info(&mut r)?;
                            let randomly = r.read_bool()?;
                            actions.push(ItemStackRequestAction::Drop {
                                amount,
                                source,
                                randomly,
                            });
                        }
                        4 => {
                            let amount = r.read_u8()? as i8;
                            let source = read_item_stack_slot_info(&mut r)?;
                            actions.push(ItemStackRequestAction::Destroy { amount, source });
                        }
                        5 => {
                            let amount = r.read_u8()? as i8;
                            let source = read_item_stack_slot_info(&mut r)?;
                            actions.push(ItemStackRequestAction::Consume { amount, source });
                        }
                        6 => {
                            let slot = r.read_u8()? as i8;
                            actions.push(ItemStackRequestAction::Create { slot });
                        }
                        12 => {
                            let creative_item_network_id = r.read_var_u32()?;
                            let number_of_requested_crafts = r.read_u8()? as i8;
                            actions.push(ItemStackRequestAction::CraftCreative {
                                creative_item_network_id,
                                number_of_requested_crafts,
                            });
                        }
                        18 => {
                            // Bedrock v2168+/v2259 StackRequestItem descriptor format
                            let result_count = (r.read_var_u32()? as usize).min(64);
                            for _ in 0..result_count {
                                let variant = r.read_var_u32()?;
                                let _legacy_variant = r.read_u8()?;
                                if variant != 0 {
                                    let _identifier = r.read_string(256)?;
                                    let _aux = r.read_var_i32()?;
                                }
                                let _count = r.read_u16_le()?;
                                let _block_rid = r.read_var_u32()?;
                                let _user_data = r.read_byte_array(4096)?;
                            }
                            let _times_crafted = r.read_u8()?;
                            actions.push(ItemStackRequestAction::CraftResultsDeprecated);
                        }
                        _ => {
                            parse_ok = false;
                            break;
                        }
                    }
                }
                if !parse_ok {
                    requests.push(ItemStackRequestEntry {
                        client_request_id,
                        actions: Vec::new(),
                    });
                    break;
                }
                let str_count = (r.read_var_u32()? as usize).min(64);
                for _ in 0..str_count {
                    let _ = r.read_string(256)?;
                }
                let _origin = r.read_u32_le()?;
                requests.push(ItemStackRequestEntry {
                    client_request_id,
                    actions,
                });
            }
            BedrockPacket::ItemStackRequest(ItemStackRequestPacket { requests })
        }
        ID_ITEM_STACK_RESPONSE => {
            let resp_count = (r.read_var_u32()? as usize).min(64);
            let mut responses = Vec::with_capacity(resp_count);
            for _ in 0..resp_count {
                let result = r.read_u8()? as i8;
                let client_request_id = r.read_var_i32()?;
                let has_containers = r.read_bool()?;
                let containers = if has_containers {
                    let c_count = (r.read_var_u32()? as usize).min(64);
                    let mut list = Vec::with_capacity(c_count);
                    for _ in 0..c_count {
                        let container = r.read_u8()? as i8;
                        let dynamic_id = if r.read_bool()? {
                            Some(r.read_u32_le()? as i32)
                        } else {
                            None
                        };
                        let s_count = (r.read_var_u32()? as usize).min(64);
                        let mut slots = Vec::with_capacity(s_count);
                        for _ in 0..s_count {
                            let requested_slot = r.read_u8()? as i8;
                            let slot = r.read_u8()? as i8;
                            let amount = r.read_u8()? as i8;
                            let item_stack_net_id = if r.read_bool()? {
                                Some(r.read_var_i32()?)
                            } else {
                                None
                            };
                            let _unredacted = r.read_string(256)?;
                            if r.read_bool()? {
                                let _redacted = r.read_string(256)?;
                            }
                            let _durability = r.read_var_i32()?;
                            slots.push(ItemStackResponseSlot {
                                requested_slot,
                                slot,
                                amount,
                                item_stack_net_id,
                            });
                        }
                        list.push(ItemStackResponseContainer {
                            container,
                            dynamic_id,
                            slots,
                        });
                    }
                    Some(list)
                } else {
                    None
                };
                responses.push(ItemStackResponseEntry {
                    result,
                    client_request_id,
                    containers,
                });
            }
            BedrockPacket::ItemStackResponse(ItemStackResponsePacket { responses })
        }
        ID_ITEM_REGISTRY => {
            let count = r.read_var_u32()? as usize;
            if count > 4096 {
                return Err(ProtoError::CapacityExceeded {
                    needed: count,
                    max: 4096,
                });
            }
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                let name = r.read_string(128)?;
                let runtime_id = r.read_u16_le()? as i16;
                let component_based = r.read_bool()?;
                let version = r.read_var_i32()?;
                let _nbt_tag = r.read_u8()?;
                let _nbt_name_len = r.read_var_u32()?;
                let _nbt_end = r.read_u8()?;
                items.push(ItemRegistryEntry {
                    name,
                    runtime_id,
                    component_based,
                    version,
                });
            }
            BedrockPacket::ItemRegistry(ItemRegistryPacket { items })
        }
        ID_JIGSAW_STRUCTURE_DATA => {
            let nbt_payload = r.read_bytes(r.remaining())?.to_vec();
            BedrockPacket::JigsawStructureData(JigsawStructureDataPacket { nbt_payload })
        }
        ID_VOXEL_SHAPES => {
            let _shapes = r.read_var_u32()?;
            let _names = r.read_var_u32()?;
            let _custom = r.read_u16_le()?;
            BedrockPacket::VoxelShapes(VoxelShapesPacket)
        }
        ID_PLAYER_AUTH_INPUT => {
            let pitch = r.read_f32_le()?;
            let yaw = r.read_f32_le()?;
            let position = [r.read_f32_le()?, r.read_f32_le()?, r.read_f32_le()?];
            let _move_x = r.read_f32_le()?;
            let _move_z = r.read_f32_le()?;
            let head_yaw = r.read_f32_le()?;

            // Optional tail parsing for Bedrock 1.26.70 InputFlagList + ItemUse + BlockActions
            let mut input_flags = Vec::new();
            let mut block_actions = Vec::new();
            let mut item_use = None;
            let mut item_use_raw = Vec::new();
            if r.remaining() > 0 {
                if let Ok(flag_count) = r.read_var_u32() {
                    let mut ok = flag_count <= 128;
                    for _ in 0..flag_count.min(128) {
                        if let Ok(flag) = r.read_var_i32() {
                            input_flags.push(flag);
                        } else {
                            ok = false;
                            break;
                        }
                    }
                    if ok
                            && r.read_var_u32().is_ok() // InputMode
                            && r.read_var_u32().is_ok() // PlayMode
                            && r.read_var_i32().is_ok() // InteractionModel
                            && r.read_f32_le().is_ok() // InteractPitch
                            && r.read_f32_le().is_ok() // InteractYaw
                            && r.read_var_u64().is_ok() // Tick
                            && r.read_f32_le().is_ok() // Delta.x
                            && r.read_f32_le().is_ok() // Delta.y
                            && r.read_f32_le().is_ok()
                    // Delta.z
                    {
                        let has_item_inter = r.read_bool().unwrap_or(false);
                        if has_item_inter {
                            let tail = r.remaining_slice();
                            item_use_raw = tail[..tail.len().min(96)].to_vec();
                            if let Ok(tx) = decode_auth_input_item_use(tail, position) {
                                item_use = Some(tx);
                            }
                        } else {
                            let has_stack_req = r.read_bool().unwrap_or(true);
                            if !has_stack_req && r.read_bool().unwrap_or(false) {
                                if let Ok(cnt) = r.read_var_u32() {
                                    for _ in 0..cnt.min(64) {
                                        if let (Ok(action), Ok(x), Ok(y), Ok(z), Ok(face)) = (
                                            r.read_var_i32(),
                                            r.read_var_i32(),
                                            r.read_var_i32(),
                                            r.read_var_i32(),
                                            r.read_var_i32(),
                                        ) {
                                            block_actions.push(PlayerBlockAction {
                                                action,
                                                x,
                                                y,
                                                z,
                                                face,
                                            });
                                        } else {
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            BedrockPacket::PlayerAuthInput(PlayerAuthInputPacket {
                pitch,
                yaw,
                position,
                head_yaw,
                input_flags,
                block_actions,
                item_use,
                item_use_raw,
            })
        }
        ID_UPDATE_ATTRIBUTES => {
            let entity_runtime_id = r.read_var_u64()?;
            let count = r.read_var_u32()? as usize;
            if count > 64 {
                return Err(ProtoError::CapacityExceeded {
                    needed: count,
                    max: 64,
                });
            }
            let mut attributes = Vec::with_capacity(count);
            for _ in 0..count {
                let min = r.read_f32_le()?;
                let max = r.read_f32_le()?;
                let value = r.read_f32_le()?;
                let default_min = r.read_f32_le()?;
                let default_max = r.read_f32_le()?;
                let default_value = r.read_f32_le()?;
                let name = r.read_string(128)?;
                let _mod_count = r.read_var_u32()?;
                attributes.push(EntityAttribute {
                    name,
                    min,
                    max,
                    value,
                    default_min,
                    default_max,
                    default_value,
                });
            }
            let tick = r.read_var_u64()?;
            BedrockPacket::UpdateAttributes(UpdateAttributesPacket {
                entity_runtime_id,
                attributes,
                tick,
            })
        }
        ID_SET_PLAYER_GAME_TYPE => {
            let gamemode = r.read_var_i32()?;
            BedrockPacket::SetPlayerGameType(SetPlayerGameTypePacket { gamemode })
        }
        ID_SET_ACTOR_DATA => {
            let entity_runtime_id = r.read_var_u64()?;
            let count = r.read_var_u32()? as usize;
            let mut has_gravity = false;
            let mut breathing = false;
            let mut air_supply = 300i16;
            let mut max_air_supply = 300i16;
            let mut scale = 1.0f32;
            let mut width = 0.6f32;
            let mut height = 1.8f32;
            let mut sneaking = false;
            let mut sprinting = false;
            let mut swimming = false;
            for _ in 0..count.min(64) {
                let key = r.read_var_u32()?;
                let dtype = r.read_var_u32()?;
                let _legacy_dtype = r.read_u8()?;
                match dtype {
                    0 => {
                        let _ = r.read_u8()?;
                    }
                    1 => {
                        let v = r.read_u16_le()? as i16;
                        if key == 7 {
                            air_supply = v;
                        } else if key == 42 {
                            max_air_supply = v;
                        }
                    }
                    2 => {
                        let _ = r.read_var_i32()?;
                    }
                    3 => {
                        let v = r.read_f32_le()?;
                        if key == 38 {
                            scale = v;
                        } else if key == 53 {
                            width = v;
                        } else if key == 54 {
                            height = v;
                        }
                    }
                    4 => {
                        let _ = r.read_string(256)?;
                    }
                    7 => {
                        let v = r.read_var_i64()?;
                        if key == 0 {
                            sneaking = (v & (1i64 << 1)) != 0;
                            sprinting = (v & (1i64 << 3)) != 0;
                            breathing = (v & (1i64 << 35)) != 0;
                            has_gravity = (v & (1i64 << 49)) != 0;
                            swimming = (v & (1i64 << 56)) != 0;
                        }
                    }
                    _ => break,
                }
            }
            let _int_props = r.read_var_u32()?;
            let _flt_props = r.read_var_u32()?;
            let tick = r.read_var_u64()?;
            BedrockPacket::SetActorData(SetActorDataPacket {
                entity_runtime_id,
                has_gravity,
                breathing,
                sneaking,
                sprinting,
                swimming,
                air_supply,
                max_air_supply,
                scale,
                width,
                height,
                tick,
            })
        }
        ID_UPDATE_ABILITIES => {
            let entity_unique_id = r.read_u64_le()? as i64;
            let player_permissions = r.read_u8()?;
            let command_permissions = r.read_u8()?;
            let layers = r.read_u8()? as u32;
            let mut may_fly = false;
            let mut flying = false;
            let mut instabuild = false;
            let mut invulnerable = false;
            let mut walk_speed = 0.1f32;
            let mut fly_speed = 0.05f32;
            for i in 0..layers.min(8) {
                let _ltype = r.read_u16_le()?;
                let _abilities = r.read_u32_le()?;
                let values = r.read_u32_le()?;
                let fs = r.read_f32_le()?;
                let _vfs = r.read_f32_le()?;
                let ws = r.read_f32_le()?;
                if i == 0 {
                    invulnerable = (values & (1 << 8)) != 0;
                    flying = (values & (1 << 9)) != 0;
                    may_fly = (values & (1 << 10)) != 0;
                    instabuild = (values & (1 << 11)) != 0;
                    fly_speed = fs;
                    walk_speed = ws;
                }
            }
            BedrockPacket::UpdateAbilities(UpdateAbilitiesPacket {
                entity_unique_id,
                player_permissions,
                command_permissions,
                may_fly,
                flying,
                instabuild,
                invulnerable,
                walk_speed,
                fly_speed,
            })
        }
        ID_INVENTORY_CONTENT => {
            let window_id = r.read_var_u32()?;
            let slot_count = r.read_var_u32()? as usize;
            BedrockPacket::InventoryContent(InventoryContentPacket::empty(window_id, slot_count))
        }
        ID_TAKE_ITEM_ACTOR => BedrockPacket::TakeItemActor(TakeItemActorPacket {
            item_entity_runtime_id: r.read_var_u64()?,
            taker_entity_runtime_id: r.read_var_u64()?,
        }),
        ID_SET_ACTOR_MOTION => BedrockPacket::SetActorMotion(SetActorMotionPacket {
            entity_runtime_id: r.read_var_u64()?,
            velocity: [r.read_f32_le()?, r.read_f32_le()?, r.read_f32_le()?],
            tick: r.read_var_u64()?,
        }),
        ID_LEVEL_EVENT => BedrockPacket::LevelEvent(LevelEventPacket {
            event_type: r.read_var_i32()?,
            position: [r.read_f32_le()?, r.read_f32_le()?, r.read_f32_le()?],
            event_data: r.read_var_i32()?,
        }),
        ID_MOB_EQUIPMENT => {
            let entity_runtime_id = r.read_var_u64()?;
            let item = read_network_item_stack(&mut r)?;
            let slot = r.read_u8()?;
            let selected_slot = r.read_u8()?;
            let window_id = r.read_u8()?;
            BedrockPacket::MobEquipment(MobEquipmentPacket {
                entity_runtime_id,
                item,
                slot,
                selected_slot,
                window_id,
            })
        }
        ID_BLOCK_PICK_REQUEST => {
            let x = r.read_var_i32()?;
            let y = r.read_var_i32()?;
            let z = r.read_var_i32()?;
            let add_user_data = r.read_bool()?;
            let hotbar_slot = r.read_u8()?;
            BedrockPacket::BlockPickRequest(BlockPickRequestPacket {
                x,
                y,
                z,
                add_user_data,
                hotbar_slot,
            })
        }
        ID_INVENTORY_TRANSACTION => {
            let tail = r.remaining_slice();
            let raw_hex = tail[..tail.len().min(96)].to_vec();
            let kind = decode_inventory_transaction(&mut r)?;
            BedrockPacket::InventoryTransaction(InventoryTransactionPacket { kind, raw_hex })
        }
        ID_INTERACT => {
            let action_type = r.read_u8()?;
            let target_entity_runtime_id = r.read_var_u64()?;
            let has_pos = r.read_bool()?;
            let position = if has_pos {
                Some([r.read_f32_le()?, r.read_f32_le()?, r.read_f32_le()?])
            } else {
                None
            };
            BedrockPacket::Interact(InteractPacket {
                action_type,
                target_entity_runtime_id,
                position,
            })
        }
        ID_CONTAINER_OPEN => {
            let window_id = r.read_u8()?;
            let container_type = r.read_u8()?;
            let x = r.read_var_i32()?;
            let y = r.read_var_i32()?;
            let z = r.read_var_i32()?;
            let container_entity_unique_id = r.read_var_i64()?;
            BedrockPacket::ContainerOpen(ContainerOpenPacket {
                window_id,
                container_type,
                x,
                y,
                z,
                container_entity_unique_id,
            })
        }
        ID_CONTAINER_CLOSE => {
            let window_id = r.read_u8()?;
            let container_type = r.read_u8()?;
            let server_side = r.read_bool()?;
            BedrockPacket::ContainerClose(ContainerClosePacket {
                window_id,
                container_type,
                server_side,
            })
        }
        ID_ANIMATE => {
            let action_type = r.read_u8()?;
            let entity_runtime_id = r.read_var_u64()?;
            BedrockPacket::Animate(AnimatePacket {
                action_type,
                entity_runtime_id,
            })
        }
        ID_ACTOR_EVENT => {
            let entity_runtime_id = r.read_var_u64()?;
            let event_id = r.read_u8()?;
            let data = r.read_var_i32()?;
            if r.remaining() > 0 && r.read_bool()? {
                let _ = (r.read_f32_le()?, r.read_f32_le()?, r.read_f32_le()?);
            }
            BedrockPacket::ActorEvent(ActorEventPacket {
                entity_runtime_id,
                event_id,
                data,
            })
        }
        ID_RESOURCE_PACK_DATA_INFO => {
            let pack_id = r.read_string(256)?;
            let max_chunk_size = r.read_u32_le()?;
            let chunk_count = r.read_u32_le()?;
            let compressed_pack_size = r.read_u64_le()?;
            let sha256 = r.read_byte_array(64)?;
            let is_premium = r.read_bool()?;
            let pack_type = r.read_u8()?;
            BedrockPacket::ResourcePackDataInfo(ResourcePackDataInfoPacket {
                pack_id,
                max_chunk_size,
                chunk_count,
                compressed_pack_size,
                sha256,
                is_premium,
                pack_type,
            })
        }
        ID_RESOURCE_PACK_CHUNK_DATA => {
            let pack_id = r.read_string(256)?;
            let chunk_index = r.read_u32_le()?;
            let progress = r.read_u64_le()?;
            let payload = r.read_byte_array(512 * 1024)?;
            BedrockPacket::ResourcePackChunkData(ResourcePackChunkDataPacket {
                pack_id,
                chunk_index,
                progress,
                payload,
            })
        }
        ID_RESOURCE_PACK_CHUNK_REQUEST => {
            let pack_id = r.read_string(256)?;
            let chunk_index = r.read_u32_le()?;
            BedrockPacket::ResourcePackChunkRequest(ResourcePackChunkRequestPacket {
                pack_id,
                chunk_index,
            })
        }
        ID_MOB_EFFECT
        | ID_RESPAWN
        | ID_BOSS_EVENT
        | ID_SET_TITLE
        | ID_MODAL_FORM_REQUEST
        | ID_MODAL_FORM_RESPONSE
        | ID_REMOVE_OBJECTIVE
        | ID_SET_DISPLAY_OBJECTIVE
        | ID_SET_SCORE => BedrockPacket::Ui(UiPacket::decode(raw)?),
        ID_PACKET_VIOLATION_WARNING => {
            let violation_type = r.read_var_i32()?;
            let severity = r.read_var_i32()?;
            let packet_id = r.read_var_i32()?;
            let context = r.read_string(4096)?;
            BedrockPacket::PacketViolationWarning(PacketViolationWarningPacket {
                violation_type,
                severity,
                packet_id,
                context,
            })
        }
        other => {
            return Err(ProtoError::InvalidPacket(format!(
                "unregistered Bedrock packet id 0x{:03x}",
                other
            )))
        }
    };
    Ok((header, packet))
}

/// Reads a Bedrock `1.26.70` (`v2168+`) `NetworkItemStackDescriptor` (always fixed field layout,
/// even for empty `network_id == 0` slots).
fn read_network_item_stack(
    r: &mut ProtoReader<'_>,
) -> Result<Option<InventorySlotItem>, ProtoError> {
    let network_id = r.read_u16_le()? as i16;
    let count = r.read_u16_le()?;
    let _aux_value = r.read_var_u32()?;
    let has_net_id = r.read_bool()?;
    let stack_net_id = if has_net_id { r.read_var_i32()? } else { 0 };
    let block_runtime_id = r.read_var_u32()?;
    let user_data_len = r.read_var_u32()? as usize;
    if user_data_len > 65_536 {
        return Err(ProtoError::CapacityExceeded {
            needed: user_data_len,
            max: 65_536,
        });
    }
    let _ = r.read_bytes(user_data_len)?;
    if network_id == 0 || count == 0 {
        Ok(None)
    } else {
        Ok(Some(InventorySlotItem {
            network_id,
            count,
            block_runtime_id,
            stack_net_id,
        }))
    }
}

/// Decodes Bedrock `1.26.70` (`v2193`) embedded `ItemUseTransaction` inside `PlayerAuthInput` (`0x90`).
/// Validates decoded coordinates against `player_pos` so misaligned trailing bytes can never
/// fabricate a phantom block placement.
fn decode_auth_input_item_use(
    tail: &[u8],
    player_pos: [f32; 3],
) -> Result<InventoryTransactionKind, ProtoError> {
    // Try Bedrock v2193 PackedItemUseLegacyInventoryTransaction variants in priority order:
    // (conditional_legacy_slots, has_hand_field)
    const VARIANTS: [(bool, bool); 4] =
        [(true, false), (false, false), (true, true), (false, true)];
    for (conditional_slots, has_hand) in VARIANTS {
        if let Ok(tx) =
            try_decode_auth_input_item_use(tail, player_pos, conditional_slots, has_hand)
        {
            return Ok(tx);
        }
    }
    Ok(InventoryTransactionKind::Other)
}

fn try_decode_auth_input_item_use(
    tail: &[u8],
    player_pos: [f32; 3],
    conditional_slots: bool,
    has_hand: bool,
) -> Result<InventoryTransactionKind, ProtoError> {
    let mut r = ProtoReader::new(tail);
    let legacy_request_id = r.read_var_i32()?;
    if !conditional_slots || legacy_request_id != 0 {
        let legacy_count = r.read_var_u32()? as usize;
        if legacy_count > 64 {
            return Err(ProtoError::CapacityExceeded {
                needed: legacy_count,
                max: 64,
            });
        }
        for _ in 0..legacy_count {
            let _container_id = r.read_u8()?;
            let slot_count = r.read_var_u32()? as usize;
            if slot_count > 256 {
                return Err(ProtoError::CapacityExceeded {
                    needed: slot_count,
                    max: 256,
                });
            }
            let _ = r.read_bytes(slot_count)?;
        }
    }
    let action_count = r.read_var_u32()? as usize;
    if action_count > 64 {
        return Err(ProtoError::CapacityExceeded {
            needed: action_count,
            max: 64,
        });
    }
    for _ in 0..action_count {
        let _source_type = r.read_var_u32()?;
        if r.read_bool()? {
            let _window_id = r.read_var_i32()?;
        }
        if r.read_bool()? {
            let _source_flags = r.read_var_u32()?;
        }
        let _slot = r.read_var_u32()?;
        let _old_item = read_network_item_stack(&mut r)?;
        let _new_item = read_network_item_stack(&mut r)?;
    }
    let action_type = r.read_var_u32()?;
    if action_type > 2 {
        return Err(ProtoError::InvalidPacket(format!(
            "invalid ItemUse action_type {action_type}"
        )));
    }
    let trigger_type = r.read_var_u32()?;
    if trigger_type > 2 {
        return Err(ProtoError::InvalidPacket(format!(
            "invalid ItemUse trigger_type {trigger_type}"
        )));
    }
    let x = r.read_var_i32()?;
    let y = r.read_var_i32()?;
    let z = r.read_var_i32()?;
    let face = r.read_var_u32()? as i32;
    let hotbar_slot = r.read_var_i32()?;
    if has_hand {
        let hand = r.read_var_i32()?;
        if !(0..=1).contains(&hand) {
            return Err(ProtoError::InvalidPacket(format!(
                "invalid ItemUse hand {hand}"
            )));
        }
    }
    let _held_item = read_network_item_stack(&mut r)?;
    if action_type != 0 {
        return Ok(InventoryTransactionKind::Other);
    }
    if !(0..=5).contains(&face) || !(0..=8).contains(&hotbar_slot) || !(-64..=320).contains(&y) {
        return Err(ProtoError::InvalidPacket(
            "out-of-range UseItemClickBlock fields".to_string(),
        ));
    }
    // Sanity-check that the clicked block is within reach of the player's current position.
    let dx = (x as f32 + 0.5) - player_pos[0];
    let dy = (y as f32 + 0.5) - player_pos[1];
    let dz = (z as f32 + 0.5) - player_pos[2];
    if dx * dx + dy * dy + dz * dz > 256.0 {
        return Err(ProtoError::InvalidPacket(
            "UseItemClickBlock position out of reach".to_string(),
        ));
    }
    Ok(InventoryTransactionKind::UseItemClickBlock {
        x,
        y,
        z,
        face,
        hotbar_slot,
    })
}

/// Decodes Bedrock `1.26.70` `InventoryTransaction` (`0x1E`) for block placement (`UseItem::ClickBlock`)
/// and world item drops (`Normal` with `SourceType::WorldInteraction`).
fn decode_inventory_transaction(
    r: &mut ProtoReader<'_>,
) -> Result<InventoryTransactionKind, ProtoError> {
    let _legacy_request_id = r.read_var_i32()?;
    // Bedrock 1.26.70 (v2193): legacy_set_item_slots is Option<Vec<LegacySetItemSlot>>
    // prefixed by a bool (false when legacy_request_id == 0, true + VarU32 count when non-zero).
    if r.read_bool()? {
        let legacy_count = (r.read_var_u32()? as usize).min(64);
        for _ in 0..legacy_count {
            let _container_id = r.read_u8()?;
            let slot_count = (r.read_var_u32()? as usize).min(256);
            let _ = r.read_bytes(slot_count)?;
        }
    }
    let transaction_type = r.read_var_u32()?;
    let action_count = (r.read_var_u32()? as usize).min(64);

    let mut dropped_item: Option<(u32, u8)> = None;
    let mut changes: Vec<InventorySlotChange> = Vec::new();
    for _ in 0..action_count {
        // Bedrock 1.26.70 (v2193) unified InventorySource:
        // source_type: VarU32, container_id: Option<VarI32>, flags: Option<VarU32>
        let source_type = r.read_var_u32()?;
        let window_id = if r.read_bool()? {
            r.read_var_i32()?
        } else {
            -1
        };
        if r.read_bool()? {
            let _source_flags = r.read_var_u32()?;
        }
        let inventory_slot = r.read_var_u32()?;
        let old_item = read_network_item_stack(r)?;
        let new_item = read_network_item_stack(r)?;
        if source_type == 0 {
            changes.push(InventorySlotChange {
                window_id,
                slot: inventory_slot,
                old_item,
                new_item,
            });
        } else if source_type == 2 {
            if let Some(item) = new_item {
                let c = item.count.min(64) as u8;
                dropped_item = Some(match dropped_item {
                    Some((id, prev)) => (id, prev.saturating_add(c)),
                    None => (item.network_id as u32, c),
                });
            }
        }
    }

    match transaction_type {
        0 if !changes.is_empty() => Ok(InventoryTransactionKind::ContainerActions {
            changes,
            dropped: dropped_item,
        }),
        0 if dropped_item.is_some() => Ok(InventoryTransactionKind::DropHeldItem {
            count: dropped_item.map_or(1, |(_, c)| c),
        }),
        2 => {
            // ItemUseTransactionData (Bedrock 1.26.70 / v2193):
            // block_position is signed (VarI32, VarI32, VarI32), block_face is unsigned VarU32.
            let action_type = r.read_var_u32()?;
            let _trigger_type = r.read_var_u32()?;
            let x = r.read_var_i32()?;
            let y = r.read_var_i32()?;
            let z = r.read_var_i32()?;
            let face = r.read_var_u32()? as i32;
            let hotbar_slot = r.read_var_i32()?;
            let _hand = r.read_var_i32()?;
            let held_item = read_network_item_stack(r)?;
            if action_type == 0 && held_item.is_some() {
                Ok(InventoryTransactionKind::UseItemClickBlock {
                    x,
                    y,
                    z,
                    face,
                    hotbar_slot,
                })
            } else {
                Ok(InventoryTransactionKind::Other)
            }
        }
        3 => {
            // ItemUseOnEntityTransactionData (0 = Interact, 1 = Attack)
            let target_entity_runtime_id = r.read_var_u64()?;
            let action_type = r.read_var_u32()?;
            Ok(InventoryTransactionKind::UseItemOnEntity {
                target_entity_runtime_id,
                action_type,
            })
        }
        _ => Ok(InventoryTransactionKind::Other),
    }
}

fn read_item_stack_slot_info(r: &mut ProtoReader<'_>) -> Result<ItemStackSlotInfo, ProtoError> {
    let container = r.read_u8()? as i8;
    let dynamic_id = if r.read_bool()? {
        Some(r.read_u32_le()? as i32)
    } else {
        None
    };
    let slot = r.read_u8()? as i8;
    // Bedrock 1.26.70 (v2259) StackRequestSlotInfo.StackNetworkID is fixed 4-byte LE Int32.
    let stack_net_id = r.read_u32_le()? as i32;
    Ok(ItemStackSlotInfo {
        container,
        dynamic_id,
        slot,
        stack_net_id,
    })
}
