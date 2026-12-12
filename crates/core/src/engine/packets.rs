use super::*;

impl<T: Transport> ServerEngine<T> {
    pub(super) fn handle_game_batch(&mut self, addr: SocketAddr, payload: &[u8]) -> io::Result<()> {
        if payload.is_empty() || payload[0] != GAME_PACKET_WRAPPER_ID {
            return Ok(());
        }

        let plaintext_wire: Vec<u8> =
            if let Some(cipher) = self.players.get_mut(&addr).and_then(|p| p.cipher.as_mut()) {
                match cipher.decrypt_packet(&payload[1..]) {
                    Ok(dec) => {
                        let mut out = Vec::with_capacity(dec.len() + 1);
                        out.push(GAME_PACKET_WRAPPER_ID);
                        out.extend_from_slice(&dec);
                        out
                    }
                    Err(_) => {
                        self.players.remove(&addr);
                        return Ok(());
                    }
                }
            } else {
                payload.to_vec()
            };

        let has_compression = self
            .players
            .get(&addr)
            .is_some_and(|p| p.compression.is_some());
        let cfg = BatchConfig::default();
        let batch = match PacketBatch::decode(&plaintext_wire, has_compression, cfg) {
            Ok(b) => b,
            Err(e) => {
                if self.verbose {
                    eprintln!(
                        "[bedrust-core][err] batch decode failed from {} (comp={}, len={}): {}",
                        addr,
                        has_compression,
                        plaintext_wire.len(),
                        e
                    );
                }
                return Ok(());
            }
        };

        for sub in batch.packets {
            // Zero-overhead fast path when no plugins are registered.
            // When plugins are loaded and player is InGame, dispatch `RawPacketReceived`
            // so plugins can intercept or handle ANY Bedrock packet (even unregistered ones).
            if !self.plugins.is_empty() {
                let in_game_name = self.players.get(&addr).and_then(|s| {
                    if s.state == ProtocolState::InGame {
                        s.identity.as_ref().map(|i| i.display_name.clone())
                    } else {
                        None
                    }
                });
                if let Some(player_name) = in_game_name {
                    let mut hdr_reader = bedrust_protocol::codec::ProtoReader::new(&sub);
                    if let Ok(raw_hdr) =
                        bedrust_protocol::header::PacketHeader::decode(&mut hdr_reader)
                    {
                        let body = hdr_reader.remaining_slice().to_vec();
                        if self
                            .plugins
                            .dispatch(&ServerLifecycleEvent::RawPacketReceived {
                                player_name,
                                packet_id: raw_hdr.packet_id,
                                payload: body,
                            })
                            == EventOutcome::Cancel
                        {
                            continue;
                        }
                    }
                }
            }

            let (hdr, pkt) = match BedrockPacket::decode(&sub) {
                Ok(p) => p,
                Err(e) => {
                    if self.verbose {
                        eprintln!(
                            "[bedrust-core][warn] packet decode skipped from {} (len={}, first_bytes={:02x?}): {}",
                            addr,
                            sub.len(),
                            &sub[..sub.len().min(6)],
                            e
                        );
                    }
                    continue;
                }
            };
            let current_state = match self.players.get(&addr) {
                Some(p) => p.state,
                None => continue,
            };
            let Ok(next_state) = current_state.on_client_packet(hdr.packet_id) else {
                let comp = self.players.get(&addr).and_then(|p| p.compression);
                self.send_packets(
                    addr,
                    vec![BedrockPacket::Disconnect(DisconnectPacket {
                        reason: 0,
                        hide_disconnect_screen: false,
                        message: Some("Invalid protocol state transition".to_string()),
                    })],
                    comp,
                )?;
                self.players.remove(&addr);
                return Ok(());
            };

            match pkt {
                BedrockPacket::RequestNetworkSettings(req) => {
                    if self.verbose {
                        eprintln!(
                            "[bedrust-core][proto] RequestNetworkSettings from {} (client_proto={}, server_proto={})",
                            addr, req.client_protocol_version, self.config.protocol_version
                        );
                    }
                    self.send_packets(
                        addr,
                        vec![BedrockPacket::NetworkSettings(NetworkSettingsPacket {
                            compression_threshold: 256,
                            compression_algorithm: 1, // Snappy (32x faster than Zlib)
                            client_throttle_enabled: false,
                            client_throttle_threshold: 0,
                            client_throttle_scalar: 0.0,
                        })],
                        None,
                    )?;
                    if let Some(p) = self.players.get_mut(&addr) {
                        p.state = next_state;
                        p.compression = Some(CompressionAlgorithm::Snappy);
                    }
                }
                BedrockPacket::Login(login) => {
                    if self.verbose {
                        eprintln!(
                            "[bedrust-core][proto] Login from {} (client_proto={}, chain_bytes={}, jwt_bytes={})",
                            addr,
                            login.client_protocol_version,
                            login.chain_data_json.len(),
                            login.client_data_jwt.len()
                        );
                    }
                    let (comp, is_nethernet) = self
                        .players
                        .get(&addr)
                        .map_or((None, false), |p| (p.compression, p.is_nethernet));
                    match authenticate_login_with_root(
                        &login.chain_data_json,
                        &login.client_data_jwt,
                        self.auth_mode,
                        &self.trusted_root_key_b64,
                    ) {
                        Ok(identity) => {
                            if self.admin.is_banned(&identity.display_name) {
                                crate::logger::warn(&format!(
                                    "Blocked banned player '{}' from {}",
                                    identity.display_name, addr
                                ));
                                self.send_packets(
                                    addr,
                                    vec![BedrockPacket::Disconnect(DisconnectPacket {
                                        reason: 0,
                                        hide_disconnect_screen: false,
                                        message: Some(
                                            "You are banned from this server.".to_string(),
                                        ),
                                    })],
                                    comp,
                                )?;
                                self.players.remove(&addr);
                                return Ok(());
                            }
                            if !self.admin.is_allowed_by_whitelist(&identity.display_name) {
                                crate::logger::warn(&format!(
                                    "Blocked non-whitelisted player '{}' from {}",
                                    identity.display_name, addr
                                ));
                                self.send_packets(
                                    addr,
                                    vec![BedrockPacket::Disconnect(DisconnectPacket {
                                        reason: 0,
                                        hide_disconnect_screen: false,
                                        message: Some(
                                            "You are not whitelisted on this server.".to_string(),
                                        ),
                                    })],
                                    comp,
                                )?;
                                self.players.remove(&addr);
                                return Ok(());
                            }
                            // Over NetherNet WebRTC, DTLS encrypts the SCTP DataChannel and Bedrock
                            // disables application-layer AES-256-CTR packet encryption (`DisableEncryption() == true`).
                            if self.auth_mode == AuthMode::XboxLiveVerified && !is_nethernet {
                                if let Some(client_pub) = identity.identity_public_key.as_deref() {
                                    if let Ok(hs) = start_server_encryption_handshake(client_pub) {
                                        if let Some(p) = self.players.get_mut(&addr) {
                                            p.identity = Some(identity);
                                            p.state = ProtocolState::EncryptionHandshake;
                                        }
                                        self.send_packets(
                                            addr,
                                            vec![BedrockPacket::ServerToClientHandshake(
                                                ServerToClientHandshakePacket {
                                                    jwt: hs.server_to_client_jwt,
                                                },
                                            )],
                                            comp,
                                        )?;
                                        if let Some(p) = self.players.get_mut(&addr) {
                                            p.cipher = Some(hs.cipher);
                                        }
                                        continue;
                                    }
                                }
                            }

                            if let Some(p) = self.players.get_mut(&addr) {
                                p.identity = Some(identity);
                                p.state = next_state;
                            }
                            self.send_packets(
                                addr,
                                vec![
                                    BedrockPacket::PlayStatus(PlayStatusPacket {
                                        status: PlayStatus::LoginSuccess,
                                    }),
                                    BedrockPacket::ResourcePacksInfo(ResourcePacksInfoPacket {
                                        must_accept: !self.resource_packs.is_empty(),
                                        has_addons: false,
                                        has_scripts: false,
                                        packs: self.resource_packs.info_entries(),
                                    }),
                                ],
                                comp,
                            )?;
                        }
                        Err(e) => {
                            crate::logger::warn(&format!("Login rejected from {}: {}", addr, e));
                            self.send_packets(
                                addr,
                                vec![BedrockPacket::Disconnect(DisconnectPacket {
                                    reason: 0,
                                    hide_disconnect_screen: false,
                                    message: Some(format!("Authentication failed: {}", e)),
                                })],
                                comp,
                            )?;
                            self.players.remove(&addr);
                            return Ok(());
                        }
                    }
                }
                BedrockPacket::ClientToServerHandshake(_) => {
                    let comp = self.players.get(&addr).and_then(|p| p.compression);
                    if let Some(p) = self.players.get_mut(&addr) {
                        p.state = ProtocolState::ResourcePacks;
                    }
                    self.send_packets(
                        addr,
                        vec![
                            BedrockPacket::PlayStatus(PlayStatusPacket {
                                status: PlayStatus::LoginSuccess,
                            }),
                            BedrockPacket::ResourcePacksInfo(ResourcePacksInfoPacket {
                                must_accept: !self.resource_packs.is_empty(),
                                has_addons: false,
                                has_scripts: false,
                                packs: self.resource_packs.info_entries(),
                            }),
                        ],
                        comp,
                    )?;
                }
                BedrockPacket::ResourcePackClientResponse(resp) => {
                    let comp = self.players.get(&addr).and_then(|p| p.compression);
                    match resp.status {
                        ResourcePackResponseStatus::HaveAllPacks => {
                            self.send_packets(
                                addr,
                                vec![BedrockPacket::ResourcePackStack(ResourcePackStackPacket {
                                    must_accept: !self.resource_packs.is_empty(),
                                    base_game_version: self.config.game_version.clone(),
                                    pack_ids: self.resource_packs.stack_entries(),
                                })],
                                comp,
                            )?;
                        }
                        ResourcePackResponseStatus::Completed => {
                            let (entity_id, identity_opt) = match self.players.get(&addr) {
                                Some(s) => (s.entity_id, s.identity.clone()),
                                None => continue,
                            };

                            let default_y = 6.5f32;
                            let mut spawn_pos = PlayerVec3::new(0.0, default_y, 0.0);
                            let mut restored_gm =
                                match self.config.gamemode.trim().to_ascii_lowercase().as_str() {
                                    "creative" => GameMode::Creative,
                                    "adventure" => GameMode::Adventure,
                                    "spectator" => GameMode::Spectator,
                                    _ => GameMode::Survival,
                                };
                            let saved_data = match (&identity_opt, &self.player_store) {
                                (Some(id), Some(pstore)) => {
                                    pstore.load_player(&id.uuid).ok().flatten()
                                }
                                _ => None,
                            };
                            if let Some(saved) = &saved_data {
                                if saved.position.iter().all(|c| c.is_finite()) {
                                    spawn_pos = PlayerVec3::new(
                                        saved.position[0],
                                        saved.position[1],
                                        saved.position[2],
                                    );
                                }
                                restored_gm = match saved.gamemode {
                                    1 => GameMode::Creative,
                                    2 => GameMode::Adventure,
                                    6 => GameMode::Spectator,
                                    _ => GameMode::Survival,
                                };
                            }
                            let spawn_chunk_pos = ChunkPos {
                                x: (spawn_pos.x.floor() as i32).div_euclid(16),
                                z: (spawn_pos.z.floor() as i32).div_euclid(16),
                            };
                            if let Some(id) = identity_opt.clone() {
                                if self.verbose {
                                    crate::logger::info(&format!(
                                        "+ {} joined the game ({})",
                                        id.display_name, addr
                                    ));
                                } else {
                                    crate::logger::info(&format!(
                                        "+ {} joined the game",
                                        id.display_name
                                    ));
                                }
                                let mut player = Player::new(entity_id, id, spawn_pos, restored_gm);
                                player.spawn_point = PlayerVec3::new(0.0, default_y, 0.0);
                                if let Some(saved) = saved_data {
                                    player.health = saved.health;
                                    player.hunger = saved.hunger;
                                    player.pitch = saved.rotation[0];
                                    player.yaw = saved.rotation[1];
                                    for (slot, item_id, count, meta) in saved.inventory {
                                        let mut st = ItemStack::new(item_id, count);
                                        st.metadata = meta;
                                        let _ = player.inventory.set_slot(slot as usize, Some(st));
                                    }
                                    player.profile.rank = saved.rank;
                                    player.profile.coins = saved.coins;
                                    player.profile.level = saved.level.max(1);
                                    player.profile.xp = saved.xp;
                                    player.profile.kills = saved.kills;
                                    player.profile.deaths = saved.deaths;
                                    player.profile.playtime_secs = saved.playtime_secs;
                                    if saved.first_join_unix != 0 {
                                        player.profile.first_join_unix = saved.first_join_unix;
                                    }
                                    player.profile.last_seen_unix = bedrust_player::now_unix_secs();
                                    player.profile.custom_data = saved.custom_data;
                                }
                                // Immediately persist initial/updated profile so players/<uuid>.rmcp+.json exist.
                                self.save_player_state(&player);
                                let is_op = self.admin.is_op(&player.identity.display_name);
                                if let Some(s) = self.players.get_mut(&addr) {
                                    s.player = Some(player);
                                    s.permissions = if is_op {
                                        PermissionSet::operator()
                                    } else {
                                        PermissionSet::default_player()
                                    };
                                    s.state = ProtocolState::InGame;
                                    s.last_chunk = spawn_chunk_pos;
                                    s.sent_chunks.insert(spawn_chunk_pos);
                                }
                            } else if let Some(s) = self.players.get_mut(&addr) {
                                s.state = ProtocolState::InGame;
                                s.last_chunk = spawn_chunk_pos;
                                s.sent_chunks.insert(spawn_chunk_pos);
                            }

                            let spawn_chunk = self.load_or_generate_chunk(spawn_chunk_pos);
                            let (sub_chunk_count, chunk_payload) =
                                spawn_chunk.encode_network_payload();

                            let jigsaw_nbt = NbtTag::Compound(vec![
                                ("processors".to_string(), NbtTag::List(vec![])),
                                ("template_pools".to_string(), NbtTag::List(vec![])),
                                ("jigsaws".to_string(), NbtTag::List(vec![])),
                                ("structure_sets".to_string(), NbtTag::List(vec![])),
                            ])
                            .encode_root_network("", 256)
                            .unwrap_or_default();

                            if self.verbose {
                                eprintln!(
                                    "[bedrust-core][proto] Sending Jigsaw+VoxelShapes+StartGame+ItemRegistry+LevelChunk(0,0)+PlayerSpawn to {}",
                                    addr
                                );
                            }

                            let world_gamemode_id: i32 =
                                match self.config.gamemode.trim().to_ascii_lowercase().as_str() {
                                    "creative" => 1,
                                    "adventure" => 2,
                                    _ => 0,
                                };
                            let player_gamemode_id: i32 = match restored_gm {
                                GameMode::Creative => 1,
                                GameMode::Adventure => 2,
                                GameMode::Spectator => 6,
                                GameMode::Survival => 0,
                            };
                            let (spawn_pitch, spawn_yaw) = self
                                .players
                                .get(&addr)
                                .and_then(|s| s.player.as_ref())
                                .map(|p| (p.pitch, p.yaw))
                                .unwrap_or((0.0, 0.0));

                            let actor_ids_nbt = NbtTag::Compound(vec![(
                                "idlist".to_string(),
                                NbtTag::List(vec![]),
                            )])
                            .encode_root_network("", 256)
                            .unwrap_or_default();

                            let mut initial_packets = vec![
                                BedrockPacket::VoxelShapes(VoxelShapesPacket),
                                BedrockPacket::JigsawStructureData(JigsawStructureDataPacket {
                                    nbt_payload: jigsaw_nbt,
                                }),
                                BedrockPacket::StartGame(StartGamePacket {
                                    entity_unique_id: entity_id as i64,
                                    entity_runtime_id: entity_id,
                                    player_gamemode: player_gamemode_id,
                                    spawn_position: [spawn_pos.x, spawn_pos.y, spawn_pos.z],
                                    pitch: spawn_pitch,
                                    yaw: spawn_yaw,
                                    seed: 0,
                                    dimension: 0,
                                    generator: 1, // Infinite Overworld sky + Vanilla 3D clouds
                                    world_gamemode: world_gamemode_id,
                                    level_id: "bedrust-main".to_string(),
                                    world_name: self.config.world_name.clone(),
                                    game_version: self.config.game_version.clone(),
                                }),
                                BedrockPacket::ItemRegistry(ItemRegistryPacket {
                                    items: {
                                        let mut items =
                                            bedrust_protocol::vanilla_item_registry_entries();
                                        if let Ok(reg) = self.custom_content.lock() {
                                            for blk in reg.blocks() {
                                                items.push(ItemRegistryEntry {
                                                    name: blk.identifier.clone(),
                                                    runtime_id: blk.runtime_id as i16,
                                                    component_based: false,
                                                    version: 2,
                                                });
                                            }
                                            for itm in reg.items() {
                                                items.push(ItemRegistryEntry {
                                                    name: itm.identifier.clone(),
                                                    runtime_id: itm.item_id as i16,
                                                    component_based: true,
                                                    version: 1,
                                                });
                                            }
                                        }
                                        items
                                    },
                                }),
                                BedrockPacket::AvailableActorIdentifiers(
                                    AvailableActorIdentifiersPacket {
                                        nbt_payload: actor_ids_nbt,
                                    },
                                ),
                                BedrockPacket::SetTime(SetTimePacket {
                                    time: self.world_time,
                                }),
                                BedrockPacket::NetworkChunkPublisherUpdate(
                                    NetworkChunkPublisherUpdatePacket {
                                        x: spawn_chunk_pos.x * 16,
                                        y: spawn_pos.y.floor() as i32,
                                        z: spawn_chunk_pos.z * 16,
                                        radius: 128,
                                    },
                                ),
                                BedrockPacket::LevelChunk(LevelChunkPacket {
                                    chunk_x: spawn_chunk_pos.x,
                                    chunk_z: spawn_chunk_pos.z,
                                    dimension: 0,
                                    sub_chunk_count,
                                    cache_enabled: false,
                                    payload: chunk_payload,
                                }),
                            ];

                            // Send existing players to the newly joined player
                            for (&other_addr, other) in &self.players {
                                if other_addr != addr && other.state == ProtocolState::InGame {
                                    if let Some(op) = &other.player {
                                        initial_packets.push(BedrockPacket::AddPlayer(
                                            AddPlayerPacket {
                                                uuid: op.identity.uuid.clone(),
                                                username: op.identity.display_name.clone(),
                                                runtime_entity_id: op.entity_id,
                                                position: [
                                                    op.position.x,
                                                    op.position.y,
                                                    op.position.z,
                                                ],
                                                velocity: [0.0, 0.0, 0.0],
                                                pitch: op.pitch,
                                                yaw: op.yaw,
                                                head_yaw: op.yaw,
                                            },
                                        ));
                                    }
                                }
                            }

                            // Sync active world weather if raining/thundering
                            if self.weather != WeatherKind::Clear {
                                initial_packets.extend(ui::weather_packets(self.weather));
                            }

                            self.send_packets(addr, initial_packets, comp)?;

                            // Announce the newly joined player to all existing InGame players
                            if let Some(id) = identity_opt {
                                self.broadcast_to_others(
                                    addr,
                                    BedrockPacket::AddPlayer(AddPlayerPacket {
                                        uuid: id.uuid,
                                        username: id.display_name,
                                        runtime_entity_id: entity_id,
                                        position: [spawn_pos.x, spawn_pos.y, spawn_pos.z],
                                        velocity: [0.0, 0.0, 0.0],
                                        pitch: 0.0,
                                        yaw: 0.0,
                                        head_yaw: 0.0,
                                    }),
                                )?;
                            }
                        }
                        ResourcePackResponseStatus::Refused => {
                            self.players.remove(&addr);
                        }
                        ResourcePackResponseStatus::SendPacks => {
                            let mut info_pkts = Vec::new();
                            for req_id in &resp.pack_ids {
                                if let Some(pack) = self.resource_packs.find_by_id(req_id) {
                                    info_pkts.push(BedrockPacket::ResourcePackDataInfo(
                                        pack.data_info_packet(),
                                    ));
                                }
                            }
                            if !info_pkts.is_empty() {
                                self.send_packets(addr, info_pkts, comp)?;
                            }
                        }
                    }
                }
                BedrockPacket::ResourcePackChunkRequest(req) => {
                    let comp = self.players.get(&addr).and_then(|p| p.compression);
                    if let Some(chunk_pkt) = self
                        .resource_packs
                        .find_by_id(&req.pack_id)
                        .and_then(|pack| pack.chunk_data_packet(req.chunk_index))
                    {
                        self.send_packets(
                            addr,
                            vec![BedrockPacket::ResourcePackChunkData(chunk_pkt)],
                            comp,
                        )?;
                    }
                }
                BedrockPacket::Ui(ui_pkt) => match ui_pkt {
                    bedrust_protocol::UiPacket::Respawn(resp) => {
                        self.handle_respawn(addr, resp)?;
                    }
                    bedrust_protocol::UiPacket::ModalFormResponse(resp) => {
                        self.handle_form_response(addr, resp);
                    }
                    _ => {}
                },
                BedrockPacket::Text(text) => {
                    let (sender_name, sender_xuid) = self
                        .players
                        .get(&addr)
                        .and_then(|s| s.identity.as_ref())
                        .map(|i| (i.display_name.clone(), i.xuid.clone()))
                        .unwrap_or_else(|| (text.source_name.clone(), text.xuid.clone()));
                    if self.plugins.dispatch(&ServerLifecycleEvent::PlayerChat {
                        player_name: sender_name.clone(),
                        message: text.message.clone(),
                    }) == EventOutcome::Allow
                    {
                        self.broadcast_to_all(BedrockPacket::Text(TextPacket {
                            text_type: TextType::Chat,
                            needs_translation: false,
                            source_name: sender_name,
                            message: text.message,
                            xuid: sender_xuid,
                        }))?;
                    }
                }
                BedrockPacket::MovePlayer(mv) => {
                    let valid = if let Some(player) =
                        self.players.get_mut(&addr).and_then(|s| s.player.as_mut())
                    {
                        player
                            .try_move(
                                PlayerVec3::new(mv.position[0], mv.position[1], mv.position[2]),
                                mv.pitch,
                                mv.yaw,
                                10.0,
                            )
                            .is_ok()
                    } else {
                        false
                    };
                    if valid {
                        self.broadcast_to_others(addr, BedrockPacket::MovePlayer(mv))?;
                    }
                }
                BedrockPacket::PlayerAuthInput(inp) => {
                    let moved_info = if let Some(session) = self.players.get_mut(&addr) {
                        let eid = session.entity_id;
                        let sprinting = session.sprinting;
                        let swimming = session.swimming;
                        if let Some(player) = session.player.as_mut() {
                            let prev = player.position;
                            if player
                                .try_move(
                                    PlayerVec3::new(
                                        inp.position[0],
                                        inp.position[1],
                                        inp.position[2],
                                    ),
                                    inp.pitch,
                                    inp.yaw,
                                    20.0,
                                )
                                .is_ok()
                            {
                                let dx = inp.position[0] - prev.x;
                                let dz = inp.position[2] - prev.z;
                                let dy = inp.position[1] - prev.y;
                                let horiz = (dx * dx + dz * dz).sqrt();
                                let mut exh = 0.0f32;
                                if sprinting {
                                    exh += horiz * 0.1;
                                } else if swimming {
                                    exh += horiz * 0.01;
                                }
                                if dy > 0.25 {
                                    exh += if sprinting { 0.2 } else { 0.05 };
                                }
                                Some((eid, exh))
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some((eid, exh)) = moved_info {
                        if !self.plugins.is_empty() {
                            if let Some(pname) = self
                                .players
                                .get(&addr)
                                .and_then(|s| s.identity.as_ref())
                                .map(|i| i.display_name.clone())
                            {
                                let _ = self.plugins.dispatch(&ServerLifecycleEvent::PlayerMove {
                                    player_name: pname,
                                    x_cm: (inp.position[0] * 100.0).round() as i32,
                                    y_cm: (inp.position[1] * 100.0).round() as i32,
                                    z_cm: (inp.position[2] * 100.0).round() as i32,
                                    yaw_deg: inp.yaw.round() as i16,
                                    pitch_deg: inp.pitch.round() as i16,
                                });
                            }
                        }
                        if exh > 0.0 {
                            let _ = self.add_player_exhaustion(addr, exh);
                        }
                        self.broadcast_to_others(
                            addr,
                            BedrockPacket::MovePlayer(MovePlayerPacket {
                                runtime_entity_id: eid,
                                position: inp.position,
                                pitch: inp.pitch,
                                yaw: inp.yaw,
                                head_yaw: inp.head_yaw,
                                mode: 0,
                                on_ground: true,
                                tick: 0,
                            }),
                        )?;
                        let cur_chunk = ChunkPos {
                            x: (inp.position[0].floor() as i32).div_euclid(16),
                            z: (inp.position[2].floor() as i32).div_euclid(16),
                        };
                        let crossed = self
                            .players
                            .get(&addr)
                            .is_some_and(|s| s.last_chunk != cur_chunk);
                        if crossed {
                            self.stream_chunks_around(addr, cur_chunk)?;
                        }
                    }

                    if self.verbose && !inp.item_use_raw.is_empty() {
                        eprintln!(
                            "[bedrust-core][proto] PlayerAuthInput item_use from {}: decoded={:?} raw={:02x?}",
                            addr, inp.item_use, inp.item_use_raw
                        );
                    }
                    if let Some(InventoryTransactionKind::UseItemClickBlock {
                        x,
                        y,
                        z,
                        face,
                        hotbar_slot,
                    }) = inp.item_use
                    {
                        self.place_block_from_held(addr, x, y, z, face, hotbar_slot)?;
                    }
                    if !inp.block_actions.is_empty() {
                        self.handle_block_actions(addr, inp.block_actions)?;
                    }
                    if !inp.input_flags.is_empty() {
                        let meta_pkt = if let Some(s) = self.players.get_mut(&addr) {
                            let prev = (s.sneaking, s.sprinting, s.swimming);
                            for &flag in &inp.input_flags {
                                match flag {
                                    11 => s.sneaking = true,
                                    12 => s.sneaking = false,
                                    25 => s.sprinting = true,
                                    26 => s.sprinting = false,
                                    27 => s.swimming = true,
                                    28 => s.swimming = false,
                                    _ => {}
                                }
                            }
                            if (s.sneaking, s.sprinting, s.swimming) != prev {
                                Some(BedrockPacket::SetActorData(SetActorDataPacket {
                                    entity_runtime_id: s.entity_id,
                                    has_gravity: true,
                                    breathing: !s.underwater,
                                    sneaking: s.sneaking,
                                    sprinting: s.sprinting,
                                    swimming: s.swimming,
                                    air_supply: s.air_supply.max(0),
                                    max_air_supply: 300,
                                    scale: 1.0,
                                    width: 0.6,
                                    height: if s.sneaking { 1.5 } else { 1.8 },
                                    tick: self.scheduler.tick_count,
                                }))
                            } else {
                                None
                            }
                        } else {
                            None
                        };
                        if let Some(pkt) = meta_pkt {
                            if !self.plugins.is_empty() {
                                if let Some((pname, sneaking, sprinting)) =
                                    self.players.get(&addr).and_then(|s| {
                                        s.identity.as_ref().map(|i| {
                                            (i.display_name.clone(), s.sneaking, s.sprinting)
                                        })
                                    })
                                {
                                    for &flag in &inp.input_flags {
                                        if flag == 11 || flag == 12 {
                                            self.plugins.dispatch(
                                                &ServerLifecycleEvent::PlayerToggleSneak {
                                                    player_name: pname.clone(),
                                                    sneaking,
                                                },
                                            );
                                        } else if flag == 25 || flag == 26 {
                                            self.plugins.dispatch(
                                                &ServerLifecycleEvent::PlayerToggleSprint {
                                                    player_name: pname.clone(),
                                                    sprinting,
                                                },
                                            );
                                        }
                                    }
                                }
                            }
                            self.broadcast_to_others(addr, pkt)?;
                        }
                    }
                }
                BedrockPacket::UpdateBlock(ub) => {
                    let pname = self
                        .players
                        .get(&addr)
                        .and_then(|s| s.identity.as_ref())
                        .map(|i| i.display_name.clone())
                        .unwrap_or_default();
                    let ev = if ub.block_runtime_id == 0 {
                        ServerLifecycleEvent::BlockBreak {
                            player_name: pname,
                            x: ub.x,
                            y: ub.y as i32,
                            z: ub.z,
                        }
                    } else {
                        ServerLifecycleEvent::BlockPlace {
                            player_name: pname,
                            x: ub.x,
                            y: ub.y as i32,
                            z: ub.z,
                        }
                    };
                    if self.plugins.dispatch(&ev) == EventOutcome::Allow {
                        self.world_set_block(ub.x, ub.y as i32, ub.z, ub.block_runtime_id);
                        if let Some(store) = &self.storage {
                            let cpos = ChunkPos {
                                x: ub.x.div_euclid(16),
                                z: ub.z.div_euclid(16),
                            };
                            let chunk = self.world.get_or_generate_chunk(cpos);
                            store.save_chunk_async(chunk);
                        }
                        self.broadcast_to_all(BedrockPacket::UpdateBlock(ub))?;
                    }
                }
                BedrockPacket::MobEquipment(me) => {
                    self.handle_mob_equipment(addr, me)?;
                }
                BedrockPacket::InventoryTransaction(tx) => {
                    self.handle_inventory_transaction(addr, tx)?;
                }
                BedrockPacket::ItemStackRequest(req) => {
                    self.handle_item_stack_request(addr, req)?;
                }
                BedrockPacket::RequestChunkRadius(req) => {
                    if self.verbose {
                        eprintln!(
                            "[bedrust-core][proto] RequestChunkRadius({}) from {}",
                            req.chunk_radius, addr
                        );
                    }
                    let (comp, center, player_y, first_spawn) = match self.players.get_mut(&addr) {
                        Some(p) => {
                            let granted = req.chunk_radius.clamp(4, 12);
                            p.chunk_radius = granted;
                            let first = !p.has_spawned;
                            p.has_spawned = true;
                            let py = p
                                .player
                                .as_ref()
                                .map(|pl| pl.position.y.floor() as i32)
                                .unwrap_or(68);
                            (p.compression, p.last_chunk, py, first)
                        }
                        None => continue,
                    };
                    let granted = req.chunk_radius.clamp(4, 12);
                    let mut resp_pkts = vec![BedrockPacket::ChunkRadiusUpdated(
                        ChunkRadiusUpdatedPacket {
                            chunk_radius: granted,
                        },
                    )];
                    if first_spawn {
                        resp_pkts.push(BedrockPacket::BiomeDefinitionList(
                            vanilla_biome_definition_list(),
                        ));
                        resp_pkts.push(BedrockPacket::CraftingData(CraftingDataPacket));
                        resp_pkts.push(BedrockPacket::CreativeContent(
                            self.cached_creative_packet.clone(),
                        ));
                        if let Some((eid, gm, is_op, health, hunger)) =
                            self.players.get(&addr).map(|s| {
                                let (gm, h, f) = s
                                    .player
                                    .as_ref()
                                    .map(|pl| (pl.gamemode, pl.health, pl.hunger))
                                    .unwrap_or((GameMode::Survival, 20.0, 20));
                                let op = s
                                    .identity
                                    .as_ref()
                                    .is_some_and(|i| self.admin.is_op(&i.display_name));
                                (s.entity_id, gm, op, h, f)
                            })
                        {
                            resp_pkts.push(BedrockPacket::SetActorData(SetActorDataPacket {
                                entity_runtime_id: eid,
                                has_gravity: true,
                                breathing: true,
                                sneaking: false,
                                sprinting: false,
                                swimming: false,
                                air_supply: 300,
                                max_air_supply: 300,
                                scale: 1.0,
                                width: 0.6,
                                height: 1.8,
                                tick: 0,
                            }));
                            resp_pkts.push(BedrockPacket::UpdateAbilities(UpdateAbilitiesPacket {
                                entity_unique_id: eid as i64,
                                player_permissions: if is_op { 2 } else { 1 },
                                command_permissions: if is_op { 1 } else { 0 },
                                may_fly: matches!(gm, GameMode::Creative | GameMode::Spectator),
                                flying: gm == GameMode::Spectator,
                                instabuild: gm == GameMode::Creative,
                                invulnerable: matches!(
                                    gm,
                                    GameMode::Creative | GameMode::Spectator
                                ),
                                walk_speed: 0.1,
                                fly_speed: 0.05,
                            }));
                            resp_pkts.push(BedrockPacket::UpdateAttributes(
                                UpdateAttributesPacket {
                                    entity_runtime_id: eid,
                                    attributes: vec![
                                        EntityAttribute {
                                            name: "minecraft:health".to_string(),
                                            min: 0.0,
                                            max: 20.0,
                                            value: health,
                                            default_min: 0.0,
                                            default_max: 20.0,
                                            default_value: 20.0,
                                        },
                                        EntityAttribute {
                                            name: "minecraft:player.hunger".to_string(),
                                            min: 0.0,
                                            max: 20.0,
                                            value: hunger as f32,
                                            default_min: 0.0,
                                            default_max: 20.0,
                                            default_value: 20.0,
                                        },
                                        EntityAttribute {
                                            name: "minecraft:movement".to_string(),
                                            min: 0.0,
                                            max: 3.402_823_5e38,
                                            value: 0.1,
                                            default_min: 0.0,
                                            default_max: 3.402_823_5e38,
                                            default_value: 0.1,
                                        },
                                    ],
                                    tick: 0,
                                },
                            ));
                        }
                    }
                    resp_pkts.push(BedrockPacket::NetworkChunkPublisherUpdate(
                        NetworkChunkPublisherUpdatePacket {
                            x: center.x * 16,
                            y: player_y,
                            z: center.z * 16,
                            radius: ((granted as u32) * 16).max(192),
                        },
                    ));
                    self.send_packets(addr, resp_pkts, comp)?;
                    let mut to_send = Vec::new();
                    if let Some(p) = self.players.get_mut(&addr) {
                        // Resend chunks after BiomeDefinitionList so client applies Plains tint
                        // across the entire view radius including spawn chunk (0, 0).
                        p.sent_chunks.clear();
                        for cx in (center.x - granted)..=(center.x + granted) {
                            for cz in (center.z - granted)..=(center.z + granted) {
                                let cpos = ChunkPos { x: cx, z: cz };
                                if p.sent_chunks.insert(cpos) {
                                    to_send.push(cpos);
                                }
                            }
                        }
                    }
                    let encoded = self.encode_chunks_cached(&to_send);
                    for chunk_batch in encoded.chunks(4) {
                        let mut pkts = Vec::with_capacity(chunk_batch.len());
                        for (cpos, sub_chunk_count, payload) in chunk_batch {
                            pkts.push(BedrockPacket::LevelChunk(LevelChunkPacket {
                                chunk_x: cpos.x,
                                chunk_z: cpos.z,
                                dimension: 0,
                                sub_chunk_count: *sub_chunk_count,
                                cache_enabled: false,
                                payload: payload.clone(),
                            }));
                        }
                        self.send_packets(addr, pkts, comp)?;
                    }
                    if first_spawn {
                        let mut spawn_pkts = vec![
                            BedrockPacket::PlayStatus(PlayStatusPacket {
                                status: PlayStatus::PlayerSpawn,
                            }),
                            BedrockPacket::SetTime(SetTimePacket {
                                time: self.world_time,
                            }),
                        ];
                        if let Some(inv_pkt) = self
                            .players
                            .get(&addr)
                            .and_then(|s| s.player.as_ref())
                            .map(build_player_inventory_packet)
                        {
                            spawn_pkts.push(BedrockPacket::InventoryContent(inv_pkt));
                        } else {
                            spawn_pkts.push(BedrockPacket::InventoryContent(
                                InventoryContentPacket::empty(0, 36),
                            ));
                        }
                        spawn_pkts.push(BedrockPacket::InventoryContent(
                            InventoryContentPacket::empty(119, 1),
                        ));
                        spawn_pkts.push(BedrockPacket::InventoryContent(
                            InventoryContentPacket::empty(120, 4),
                        ));
                        self.send_packets(addr, spawn_pkts, comp)?;
                    }
                }
                BedrockPacket::CommandRequest(cmd) => {
                    let (comp, perms, pname) = match self.players.get(&addr) {
                        Some(s) => (
                            s.compression,
                            s.permissions.clone(),
                            s.identity
                                .as_ref()
                                .map(|i| i.display_name.clone())
                                .unwrap_or_default(),
                        ),
                        None => continue,
                    };
                    let trimmed_cmd = cmd.command.trim().trim_start_matches('/');
                    let cmd_root = trimmed_cmd.split_whitespace().next().unwrap_or("");
                    let custom_cmd_perm: Option<String> = self
                        .custom_content
                        .lock()
                        .ok()
                        .and_then(|r| r.find_command(cmd_root).map(|c| c.permission.clone()));
                    if let Some(req_perm) = custom_cmd_perm {
                        if !req_perm.is_empty() && req_perm != "any" && !perms.has(&req_perm) {
                            self.send_packets(
                                addr,
                                vec![BedrockPacket::Text(TextPacket {
                                    text_type: TextType::System,
                                    needs_translation: false,
                                    source_name: String::new(),
                                    message: format!(
                                        "§cError: permission denied for '/{}' (requires '{}')",
                                        cmd_root, req_perm
                                    ),
                                    xuid: String::new(),
                                })],
                                comp,
                            )?;
                        } else {
                            self.plugins
                                .dispatch(&ServerLifecycleEvent::CommandExecuted {
                                    player_name: pname,
                                    command: cmd.command.clone(),
                                });
                        }
                        continue;
                    }
                    let outcome = self
                        .plugins
                        .dispatch(&ServerLifecycleEvent::CommandExecuted {
                            player_name: pname,
                            command: cmd.command.clone(),
                        });
                    if outcome == EventOutcome::Cancel {
                        continue;
                    }
                    let reply_msg = if matches!(trimmed_cmd, "plugins" | "pl") {
                        if !perms.has("bedrust.cmd.plugins") {
                            format!(
                                "§cError: permission denied for '/{}' (requires 'bedrust.cmd.plugins')",
                                trimmed_cmd
                            )
                        } else {
                            let list = self.plugins.plugin_list();
                            if list.is_empty() {
                                "§aPlugins (0): §7none".to_string()
                            } else {
                                let names: Vec<String> = list
                                    .into_iter()
                                    .map(|(n, v)| {
                                        if v.is_empty() {
                                            format!("§a{}", n)
                                        } else {
                                            format!("§a{} §7v{}", n, v)
                                        }
                                    })
                                    .collect();
                                format!("§fPlugins (§a{}§f): {}", names.len(), names.join("§f, "))
                            }
                        }
                    } else if trimmed_cmd == "help" {
                        let allowed: Vec<String> = self
                            .commands
                            .commands_for(&perms)
                            .into_iter()
                            .map(|(name, _)| format!("/{}", name))
                            .collect();
                        format!("§2--- Showing help ---§r\n§e{}", allowed.join("§f, §e"))
                    } else if trimmed_cmd == "list" {
                        let names: Vec<String> = self
                            .players
                            .values()
                            .filter(|s| s.state == ProtocolState::InGame)
                            .filter_map(|s| s.identity.as_ref().map(|i| i.display_name.clone()))
                            .collect();
                        if names.is_empty() {
                            format!(
                                "§fThere are §a0§f/{} players online",
                                self.config.max_players
                            )
                        } else {
                            format!(
                                "§fThere are §a{}§f/{} players online: §e{}",
                                names.len(),
                                self.config.max_players,
                                names.join("§f, §e")
                            )
                        }
                    } else {
                        match self.commands.dispatch(&cmd.command, &perms) {
                            Ok(mut msg) => {
                                // Execute live world/player side effects for supported commands
                                let parts: Vec<&str> = cmd
                                    .command
                                    .trim()
                                    .trim_start_matches('/')
                                    .split_whitespace()
                                    .collect();
                                match parts.as_slice() {
                                    ["time", "query"] | ["time", "query", "daytime"] => {
                                        msg = format!("§fThe time is §a{}", self.world_time);
                                    }
                                    ["time", "set", val] | ["time", val] => {
                                        let new_t = match val.to_ascii_lowercase().as_str() {
                                            "day" => Some(1000),
                                            "noon" => Some(6000),
                                            "sunset" => Some(12000),
                                            "night" => Some(13000),
                                            "midnight" => Some(18000),
                                            "sunrise" => Some(23000),
                                            other => other.parse::<i32>().ok(),
                                        };
                                        if let Some(t) = new_t {
                                            self.world_time = t;
                                            let _ = self.broadcast_to_all(BedrockPacket::SetTime(
                                                SetTimePacket { time: t },
                                            ));
                                        }
                                    }
                                    ["time", "add", val] => {
                                        if let Ok(delta) = val.parse::<i32>() {
                                            self.world_time = self.world_time.wrapping_add(delta);
                                            let _ = self.broadcast_to_all(BedrockPacket::SetTime(
                                                SetTimePacket {
                                                    time: self.world_time,
                                                },
                                            ));
                                        }
                                    }
                                    ["say", rest @ ..] if !rest.is_empty() => {
                                        let text = format!("§d[Server] §f{}", rest.join(" "));
                                        let _ = self.broadcast_to_all(BedrockPacket::Text(
                                            TextPacket {
                                                text_type: TextType::System,
                                                needs_translation: false,
                                                source_name: String::new(),
                                                message: text,
                                                xuid: String::new(),
                                            },
                                        ));
                                        msg = String::new();
                                    }
                                    ["kick", target, reason @ ..] => {
                                        let reason_str = if reason.is_empty() {
                                            "Kicked by administrator".to_string()
                                        } else {
                                            reason.join(" ")
                                        };
                                        if self.kick_player_by_name(target, &reason_str) {
                                            msg = format!("§eKicked {} §7({})", target, reason_str);
                                        } else {
                                            msg =
                                                format!("§cError: Player '{}' not found.", target);
                                        }
                                    }
                                    ["tp" | "teleport", rest @ ..] => {
                                        let parse_coord = |tok: &str, base: f32| -> Option<f32> {
                                            if tok == "~" {
                                                Some(base)
                                            } else if let Some(offset) = tok.strip_prefix('~') {
                                                offset.parse::<f32>().ok().map(|d| base + d)
                                            } else {
                                                tok.parse::<f32>().ok()
                                            }
                                        };
                                        let sender_pos = self
                                            .players
                                            .get(&addr)
                                            .and_then(|s| s.player.as_ref())
                                            .map(|p| p.position)
                                            .unwrap_or(PlayerVec3::new(0.0, 6.5, 0.0));

                                        let resolve_targets =
                                            |selector: &str,
                                             players: &HashMap<SocketAddr, PlayerSession>,
                                             self_addr: SocketAddr|
                                             -> Vec<SocketAddr> {
                                                match selector {
                                                    "@s" | "@p" => vec![self_addr],
                                                    "@a" => players
                                                        .iter()
                                                        .filter(|(_, s)| {
                                                            s.state == ProtocolState::InGame
                                                        })
                                                        .map(|(&a, _)| a)
                                                        .collect(),
                                                    name => players
                                                        .iter()
                                                        .find(|(_, s)| {
                                                            s.state == ProtocolState::InGame
                                                                && s.identity.as_ref().is_some_and(
                                                                    |i| {
                                                                        i.display_name
                                                                            .eq_ignore_ascii_case(
                                                                                name,
                                                                            )
                                                                    },
                                                                )
                                                        })
                                                        .map(|(&a, _)| vec![a])
                                                        .unwrap_or_default(),
                                                }
                                            };

                                        let tp_result: Result<(Vec<SocketAddr>, [f32; 3]), String> =
                                            match rest {
                                                [dest_name] => {
                                                    let dest = resolve_targets(
                                                        dest_name,
                                                        &self.players,
                                                        addr,
                                                    );
                                                    if let Some(&dest_addr) = dest.first() {
                                                        if let Some(p) = self
                                                            .players
                                                            .get(&dest_addr)
                                                            .and_then(|s| s.player.as_ref())
                                                        {
                                                            Ok((
                                                                vec![addr],
                                                                [
                                                                    p.position.x,
                                                                    p.position.y,
                                                                    p.position.z,
                                                                ],
                                                            ))
                                                        } else {
                                                            Err(format!(
                                                                "Player '{}' not found.",
                                                                dest_name
                                                            ))
                                                        }
                                                    } else {
                                                        Err(format!(
                                                            "Player '{}' not found.",
                                                            dest_name
                                                        ))
                                                    }
                                                }
                                                [target_sel, dest_name] => {
                                                    let targets = resolve_targets(
                                                        target_sel,
                                                        &self.players,
                                                        addr,
                                                    );
                                                    let dest = resolve_targets(
                                                        dest_name,
                                                        &self.players,
                                                        addr,
                                                    );
                                                    if targets.is_empty() {
                                                        Err(format!(
                                                            "Player '{}' not found.",
                                                            target_sel
                                                        ))
                                                    } else if let Some(&dest_addr) = dest.first() {
                                                        if let Some(p) = self
                                                            .players
                                                            .get(&dest_addr)
                                                            .and_then(|s| s.player.as_ref())
                                                        {
                                                            Ok((
                                                                targets,
                                                                [
                                                                    p.position.x,
                                                                    p.position.y,
                                                                    p.position.z,
                                                                ],
                                                            ))
                                                        } else {
                                                            Err(format!(
                                                                "Player '{}' not found.",
                                                                dest_name
                                                            ))
                                                        }
                                                    } else {
                                                        Err(format!(
                                                            "Player '{}' not found.",
                                                            dest_name
                                                        ))
                                                    }
                                                }
                                                [sx, sy, sz] => {
                                                    if let (Some(x), Some(y), Some(z)) = (
                                                        parse_coord(sx, sender_pos.x),
                                                        parse_coord(sy, sender_pos.y),
                                                        parse_coord(sz, sender_pos.z),
                                                    ) {
                                                        Ok((vec![addr], [x, y, z]))
                                                    } else {
                                                        Err("Invalid coordinates.".to_string())
                                                    }
                                                }
                                                [target_sel, sx, sy, sz] => {
                                                    let targets = resolve_targets(
                                                        target_sel,
                                                        &self.players,
                                                        addr,
                                                    );
                                                    if targets.is_empty() {
                                                        Err(format!(
                                                            "Player '{}' not found.",
                                                            target_sel
                                                        ))
                                                    } else if let (Some(x), Some(y), Some(z)) = (
                                                        parse_coord(sx, sender_pos.x),
                                                        parse_coord(sy, sender_pos.y),
                                                        parse_coord(sz, sender_pos.z),
                                                    ) {
                                                        Ok((targets, [x, y, z]))
                                                    } else {
                                                        Err("Invalid coordinates.".to_string())
                                                    }
                                                }
                                                _ => Err("Invalid /tp syntax.".to_string()),
                                            };

                                        match tp_result {
                                            Ok((targets, [x, y, z])) => {
                                                let mut moved_names = Vec::new();
                                                for target_addr in targets {
                                                    let target_comp = self
                                                        .players
                                                        .get(&target_addr)
                                                        .and_then(|s| s.compression);
                                                    if let Some(s) =
                                                        self.players.get_mut(&target_addr)
                                                    {
                                                        let eid = s.entity_id;
                                                        let (pitch, yaw) = s
                                                            .player
                                                            .as_ref()
                                                            .map(|p| (p.pitch, p.yaw))
                                                            .unwrap_or((0.0, 0.0));
                                                        if let Some(p) = s.player.as_mut() {
                                                            p.position = PlayerVec3::new(x, y, z);
                                                            moved_names.push(
                                                                p.identity.display_name.clone(),
                                                            );
                                                        }
                                                        s.fall_start_y = None;
                                                        let _ = self.send_packets(
                                                            target_addr,
                                                            vec![BedrockPacket::MovePlayer(
                                                                MovePlayerPacket {
                                                                    runtime_entity_id: eid,
                                                                    position: [x, y, z],
                                                                    pitch,
                                                                    yaw,
                                                                    head_yaw: yaw,
                                                                    mode: 2, // Teleport
                                                                    on_ground: false,
                                                                    tick: 0,
                                                                },
                                                            )],
                                                            target_comp,
                                                        );
                                                        let cpos = ChunkPos {
                                                            x: (x.floor() as i32).div_euclid(16),
                                                            z: (z.floor() as i32).div_euclid(16),
                                                        };
                                                        let _ = self.stream_chunks_around(
                                                            target_addr,
                                                            cpos,
                                                        );
                                                    }
                                                }
                                                msg = format!(
                                                    "§fTeleported §e{}§f to §a{:.1}, {:.1}, {:.1}",
                                                    moved_names.join(", "),
                                                    x,
                                                    y,
                                                    z
                                                );
                                            }
                                            Err(err_msg) => {
                                                msg = format!("§cError: {}", err_msg);
                                            }
                                        }
                                    }
                                    ["weather", kind] => {
                                        let w = match kind.to_ascii_lowercase().as_str() {
                                            "rain" => Some(WeatherKind::Rain),
                                            "thunder" => Some(WeatherKind::Thunder),
                                            "clear" => Some(WeatherKind::Clear),
                                            _ => None,
                                        };
                                        if let Some(w) = w {
                                            let _ = self.set_weather(w);
                                        }
                                    }
                                    ["kill"] => {
                                        let _ = self.apply_player_damage_with_cause(
                                            addr,
                                            1000.0,
                                            combat::DamageCause::CommandKill,
                                            None,
                                            None,
                                        );
                                    }
                                    ["kill", target] => {
                                        let targets: Vec<SocketAddr> = match *target {
                                            "@s" | "@p" => vec![addr],
                                            "@a" => self
                                                .players
                                                .iter()
                                                .filter(|(_, s)| s.state == ProtocolState::InGame)
                                                .map(|(&a, _)| a)
                                                .collect(),
                                            name => self
                                                .players
                                                .iter()
                                                .find(|(_, s)| {
                                                    s.state == ProtocolState::InGame
                                                        && s.identity.as_ref().is_some_and(|i| {
                                                            i.display_name
                                                                .eq_ignore_ascii_case(name)
                                                        })
                                                })
                                                .map(|(&a, _)| vec![a])
                                                .unwrap_or_default(),
                                        };
                                        if targets.is_empty() {
                                            msg =
                                                format!("§cError: Player '{}' not found.", target);
                                        } else {
                                            for t in targets {
                                                let _ = self.apply_player_damage_with_cause(
                                                    t,
                                                    1000.0,
                                                    combat::DamageCause::CommandKill,
                                                    None,
                                                    None,
                                                );
                                            }
                                        }
                                    }
                                    ["save"] => {
                                        self.save_world_and_all_players();
                                    }
                                    _ => {}
                                }
                                msg
                            }
                            Err(e) => format!("§cError: {}", e),
                        }
                    };
                    if !reply_msg.is_empty() {
                        self.send_packets(
                            addr,
                            vec![BedrockPacket::Text(TextPacket {
                                text_type: TextType::System,
                                needs_translation: false,
                                source_name: String::new(),
                                message: reply_msg,
                                xuid: String::new(),
                            })],
                            comp,
                        )?;
                    }
                }
                BedrockPacket::Interact(inter) => {
                    if self.verbose {
                        eprintln!(
                            "[bedrust-core][proto] Interact(action={}, target={}) from {}",
                            inter.action_type, inter.target_entity_runtime_id, addr
                        );
                    }
                    // Action 6 = InteractActionOpenInventory -> reply with ContainerOpen(FIRST=1, Inventory=-1)
                    if inter.action_type == 6 {
                        let (comp, eid) = match self.players.get(&addr) {
                            Some(s) => (s.compression, s.entity_id),
                            None => continue,
                        };
                        self.send_packets(
                            addr,
                            vec![BedrockPacket::ContainerOpen(ContainerOpenPacket {
                                window_id: 1,         // ContainerID::FIRST
                                container_type: 0xFF, // ContainerType::Inventory (-1)
                                x: 0,
                                y: 0,
                                z: 0,
                                container_entity_unique_id: eid as i64,
                            })],
                            comp,
                        )?;
                    } else if inter.action_type != 4 && !self.plugins.is_empty() {
                        if let Some(pname) = self
                            .players
                            .get(&addr)
                            .and_then(|s| s.identity.as_ref())
                            .map(|i| i.display_name.clone())
                        {
                            self.plugins
                                .dispatch(&ServerLifecycleEvent::PlayerInteractEntity {
                                    player_name: pname,
                                    target_entity_id: inter.target_entity_runtime_id,
                                });
                        }
                    }
                }
                BedrockPacket::ContainerClose(cc) => {
                    let (comp, returned_inv) = if let Some(sess) = self.players.get_mut(&addr) {
                        let comp = sess.compression;
                        let inv = if let Some(cursor) = sess.cursor_item.take() {
                            if let Some(p) = sess.player.as_mut() {
                                let _ = p.inventory.add_item(cursor);
                                Some(build_player_inventory_packet(p))
                            } else {
                                None
                            }
                        } else {
                            None
                        };
                        (comp, inv)
                    } else {
                        (None, None)
                    };
                    let mut pkts = vec![BedrockPacket::ContainerClose(ContainerClosePacket {
                        window_id: cc.window_id,
                        container_type: cc.container_type,
                        server_side: false,
                    })];
                    if let Some(inv_pkt) = returned_inv {
                        pkts.push(BedrockPacket::InventoryContent(inv_pkt));
                    }
                    self.send_packets(addr, pkts, comp)?;
                }
                BedrockPacket::Animate(anim) => {
                    self.broadcast_to_others(addr, BedrockPacket::Animate(anim))?;
                }
                BedrockPacket::BlockPickRequest(pick) => {
                    let Some((world_name, comp, eid)) = self
                        .players
                        .get(&addr)
                        .map(|s| (s.world_name.clone(), s.compression, s.entity_id))
                    else {
                        continue;
                    };
                    let block_id = self.world_get_block_in(&world_name, pick.x, pick.y, pick.z);
                    if block_id == BLOCK_AIR || block_id == BLOCK_WATER {
                        continue;
                    }
                    let mut inv_update: Option<InventoryContentPacket> = None;
                    let mut equip_update: Option<MobEquipmentPacket> = None;
                    if let Some(p) = self.players.get_mut(&addr).and_then(|s| s.player.as_mut()) {
                        let is_creative = p.gamemode == GameMode::Creative;
                        let existing_hotbar = (0..9).find(|&i| {
                            p.inventory
                                .get(i)
                                .is_some_and(|st| st.runtime_id == block_id)
                        });
                        let target_slot = if let Some(slot) = existing_hotbar {
                            Some(slot)
                        } else if !is_creative {
                            // Survival: swap matching block from main inventory (9..36) into hotbar.
                            if let Some(inv_slot) = (9..36).find(|&i| {
                                p.inventory
                                    .get(i)
                                    .is_some_and(|st| st.runtime_id == block_id)
                            }) {
                                let dst = (0..9)
                                    .find(|&i| p.inventory.get(i).is_none())
                                    .unwrap_or((pick.hotbar_slot as usize).min(8));
                                let picked = p.inventory.get(inv_slot).cloned();
                                let prev = p.inventory.get(dst).cloned();
                                let _ = p.inventory.set_slot(dst, picked);
                                let _ = p.inventory.set_slot(inv_slot, prev);
                                inv_update = Some(build_player_inventory_packet(p));
                                Some(dst)
                            } else {
                                None
                            }
                        } else {
                            // Creative: place picked block in an empty hotbar slot (or requested slot).
                            let dst = (0..9)
                                .find(|&i| p.inventory.get(i).is_none())
                                .unwrap_or((pick.hotbar_slot as usize).min(8));
                            let _ = p.inventory.set_slot(dst, Some(ItemStack::new(block_id, 1)));
                            inv_update = Some(build_player_inventory_packet(p));
                            Some(dst)
                        };

                        if let Some(slot) = target_slot {
                            let _ = p.inventory.select_hotbar_slot(slot);
                            let item = p.inventory.get(slot).map(|st| InventorySlotItem {
                                network_id: st.runtime_id as i16,
                                count: st.count as u16,
                                block_runtime_id: to_bedrock_network_hash(st.runtime_id) as u32,
                                stack_net_id: (slot as i32) + 1,
                            });
                            equip_update = Some(MobEquipmentPacket {
                                entity_runtime_id: eid,
                                item,
                                slot: slot as u8,
                                selected_slot: slot as u8,
                                window_id: 0,
                            });
                        }
                    }
                    let mut pkts = Vec::new();
                    if let Some(inv_pkt) = inv_update {
                        pkts.push(BedrockPacket::InventoryContent(inv_pkt));
                    }
                    if let Some(eq_pkt) = equip_update {
                        pkts.push(BedrockPacket::MobEquipment(eq_pkt.clone()));
                        let _ = self.broadcast_to_others(addr, BedrockPacket::MobEquipment(eq_pkt));
                    }
                    if !pkts.is_empty() {
                        self.send_packets(addr, pkts, comp)?;
                    }
                }
                BedrockPacket::SetLocalPlayerAsInitialized(init) => {
                    if self.verbose {
                        eprintln!(
                            "[bedrust-core][proto] Player SPAWNED & INITIALIZED! (eid={}) from {}",
                            init.runtime_entity_id, addr
                        );
                    }
                    let _ = self.send_available_commands(addr);
                    if let Some((player_name, world_name)) = self.players.get(&addr).and_then(|s| {
                        s.identity
                            .as_ref()
                            .map(|i| (i.display_name.clone(), s.world_name.clone()))
                    }) {
                        let _ = self.send_world_entities_to(addr, &world_name);
                        self.sync_wasm_snapshot();
                        self.plugins
                            .dispatch(&ServerLifecycleEvent::PlayerJoin { player_name });
                    }
                }
                BedrockPacket::PacketViolationWarning(vw) => {
                    crate::logger::warn(&format!(
                        "Client violation from {}: type={} severity={} packet=0x{:x} ({}) ctx='{}'",
                        addr,
                        vw.violation_type,
                        vw.severity,
                        vw.packet_id,
                        vw.packet_id,
                        vw.context
                    ));
                }
                _ => {}
            }
        }

        Ok(())
    }

    /// Sends an `AvailableCommandsPacket` filtered strictly to the commands `addr` has permission for.
    pub(super) fn send_available_commands(&mut self, addr: SocketAddr) -> io::Result<()> {
        let (comp, perms) = match self.players.get(&addr) {
            Some(s) => (s.compression, s.permissions.clone()),
            None => return Ok(()),
        };
        let mut enum_values: Vec<String> = Vec::new();
        let mut enum_data: Vec<bedrust_protocol::CommandEnumData> = Vec::new();
        let mut add_enum = |ename: &str, vals: &[&str]| -> u32 {
            let mut idxs = Vec::with_capacity(vals.len());
            for &v in vals {
                let idx = if let Some(pos) = enum_values.iter().position(|x| x == v) {
                    pos as u32
                } else {
                    enum_values.push(v.to_string());
                    (enum_values.len() - 1) as u32
                };
                idxs.push(idx);
            }
            enum_data.push(bedrust_protocol::CommandEnumData {
                name: ename.to_string(),
                value_indices: idxs,
            });
            bedrust_protocol::CMD_ARG_FLAG_VALID
                | bedrust_protocol::CMD_ARG_FLAG_ENUM
                | ((enum_data.len() - 1) as u32)
        };

        let sym_target =
            bedrust_protocol::CMD_ARG_FLAG_VALID | bedrust_protocol::CMD_ARG_TYPE_TARGET;
        let sym_pos =
            bedrust_protocol::CMD_ARG_FLAG_VALID | bedrust_protocol::CMD_ARG_TYPE_POSITION;
        let sym_int = bedrust_protocol::CMD_ARG_FLAG_VALID | bedrust_protocol::CMD_ARG_TYPE_INT;
        let sym_msg = bedrust_protocol::CMD_ARG_FLAG_VALID | bedrust_protocol::CMD_ARG_TYPE_MESSAGE;
        let sym_str = bedrust_protocol::CMD_ARG_FLAG_VALID | bedrust_protocol::CMD_ARG_TYPE_STRING;

        let sym_time_set = add_enum("TimeSet", &["set"]);
        let sym_time_add = add_enum("TimeAdd", &["add"]);
        let sym_time_query = add_enum("TimeQuery", &["query"]);
        let sym_time_spec = add_enum(
            "TimeSpec",
            &["day", "noon", "sunset", "night", "midnight", "sunrise"],
        );
        let sym_weather = add_enum("WeatherType", &["clear", "rain", "thunder"]);

        let param = |name: &str, sym: u32, opt: bool| bedrust_protocol::CommandParam {
            name: name.to_string(),
            parse_symbol: sym,
            is_optional: opt,
        };

        let mut cmds: Vec<bedrust_protocol::AvailableCommandEntry> = self
            .commands
            .commands_for(&perms)
            .into_iter()
            .map(|(name, desc)| {
                let overloads = match name {
                    "tp" | "teleport" => vec![
                        vec![param("destination", sym_pos, false)],
                        vec![param("destination", sym_target, false)],
                        vec![
                            param("victim", sym_target, false),
                            param("destination", sym_pos, false),
                        ],
                        vec![
                            param("victim", sym_target, false),
                            param("destination", sym_target, false),
                        ],
                    ],
                    "time" => vec![
                        vec![
                            param("set", sym_time_set, false),
                            param("time", sym_time_spec, false),
                        ],
                        vec![
                            param("set", sym_time_set, false),
                            param("amount", sym_int, false),
                        ],
                        vec![
                            param("add", sym_time_add, false),
                            param("amount", sym_int, false),
                        ],
                        vec![param("query", sym_time_query, false)],
                    ],
                    "weather" => vec![vec![param("type", sym_weather, false)]],
                    "kill" => vec![vec![param("target", sym_target, true)]],
                    "kick" => vec![vec![
                        param("name", sym_target, false),
                        param("reason", sym_msg, true),
                    ]],
                    "say" => vec![vec![param("message", sym_msg, false)]],
                    "help" | "list" | "plugins" | "pl" | "tps" | "status" | "save" => {
                        vec![vec![]]
                    }
                    _ => vec![vec![param("args", sym_str, true)]],
                };
                bedrust_protocol::AvailableCommandEntry {
                    name: name.to_string(),
                    description: desc.to_string(),
                    permission_level: "any".to_string(),
                    overloads,
                }
            })
            .collect();

        let available_plugins = self.collect_available_plugin_names();
        if let Ok(reg) = self.custom_content.lock() {
            let sym_raw =
                bedrust_protocol::CMD_ARG_FLAG_VALID | bedrust_protocol::CMD_ARG_TYPE_RAWTEXT;
            for c in reg.commands() {
                if c.permission.is_empty() || c.permission == "any" || perms.has(&c.permission) {
                    let sym_cmd_target = if c.targets.is_empty() {
                        None
                    } else if c.targets.len() == 1 && c.targets[0].eq_ignore_ascii_case("@players")
                    {
                        Some(sym_target)
                    } else if c.targets.len() == 1 && c.targets[0].eq_ignore_ascii_case("@plugins")
                    {
                        if available_plugins.is_empty() {
                            Some(sym_str)
                        } else {
                            let refs: Vec<&str> =
                                available_plugins.iter().map(String::as_str).collect();
                            Some(add_enum(&format!("{}Target", c.name), &refs))
                        }
                    } else {
                        let refs: Vec<&str> = c.targets.iter().map(String::as_str).collect();
                        Some(add_enum(&format!("{}Target", c.name), &refs))
                    };

                    let overloads = if c.subcommands.is_empty() {
                        if let Some(sym_t) = sym_cmd_target {
                            vec![vec![param("target", sym_t, true)]]
                        } else {
                            vec![vec![param("args", sym_raw, true)]]
                        }
                    } else {
                        let sub_refs: Vec<&str> =
                            c.subcommands.iter().map(String::as_str).collect();
                        let sym_sub = add_enum(&format!("{}Sub", c.name), &sub_refs);
                        let target_sym = sym_cmd_target.unwrap_or(sym_str);
                        vec![vec![
                            param("action", sym_sub, false),
                            param("target", target_sym, true),
                        ]]
                    };
                    cmds.push(bedrust_protocol::AvailableCommandEntry {
                        name: c.name.clone(),
                        description: c.description.clone(),
                        permission_level: "any".to_string(),
                        overloads,
                    });
                }
            }
        }

        self.send_packets(
            addr,
            vec![BedrockPacket::Ui(
                bedrust_protocol::UiPacket::AvailableCommands(
                    bedrust_protocol::AvailableCommandsPacket {
                        enum_values,
                        enum_data,
                        commands: cmds,
                    },
                ),
            )],
            comp,
        )
    }

    fn collect_available_plugin_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .plugins
            .plugin_list()
            .into_iter()
            .map(|(n, _)| n.to_string())
            .collect();
        if let Ok(entries) = std::fs::read_dir(std::path::Path::new("plugins")) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() && path.extension().is_some_and(|e| e == "wasm") {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        names.push(stem.to_string());
                    }
                } else if path.is_dir() && path.join("Cargo.toml").is_file() {
                    if let Some(dir_name) = path.file_name().and_then(|s| s.to_str()) {
                        names.push(dir_name.to_string());
                    }
                }
            }
        }
        names.sort_unstable();
        names.dedup();
        names
    }
}

/// Encodes a [`CreativeCatalog`] into a Bedrock `1.26.70` `CreativeContentPacket`.
pub(super) fn creative_content_packet_from(catalog: &CreativeCatalog) -> CreativeContentPacket {
    CreativeContentPacket {
        groups: catalog
            .groups()
            .iter()
            .map(|g| CreativeGroupEntry {
                category: g.category as u8,
                name: g.name.clone(),
                icon_network_id: g.icon.network_id,
                icon_block_runtime_id: g.icon.block_runtime_id,
            })
            .collect(),
        items: catalog
            .items()
            .iter()
            .map(|it| CreativeItemEntry {
                creative_net_id: it.creative_net_id,
                network_id: it.item_id as i32,
                block_runtime_id: it.block_runtime_id,
                group_index: it.group_index,
            })
            .collect(),
    }
}

/// Builds the core Creative catalog organized by vanilla Bedrock `1.26.70` categories
/// (`Nature`, `Construction`, `Items`), modeled after Dragonfly's block registry.
pub(super) fn build_core_creative_catalog() -> CreativeCatalog {
    use bedrust_block::{
        BLOCK_BOOKSHELF, BLOCK_BRICK_BLOCK, BLOCK_COAL_BLOCK, BLOCK_COBBLESTONE,
        BLOCK_DIAMOND_BLOCK, BLOCK_EMERALD_BLOCK, BLOCK_GLASS, BLOCK_GLOWSTONE, BLOCK_GOLD_BLOCK,
        BLOCK_GRAVEL, BLOCK_ICE, BLOCK_IRON_BLOCK, BLOCK_NETHERRACK, BLOCK_OAK_LEAVES,
        BLOCK_OAK_LOG, BLOCK_OAK_PLANKS, BLOCK_OBSIDIAN, BLOCK_SAND, BLOCK_SNOW, BLOCK_STONE,
        BLOCK_STONE_BRICKS, BLOCK_WHITE_CONCRETE, BLOCK_WHITE_WOOL,
    };
    use bedrust_item::{CreativeCategory, CreativeGroup, ITEM_BONE_MEAL};

    let mut catalog = CreativeCatalog::new();
    let nature = catalog
        .add_group(CreativeGroup::anonymous(CreativeCategory::Nature))
        .expect("nature group fits within capacity");
    let construction = catalog
        .add_group(CreativeGroup::anonymous(CreativeCategory::Construction))
        .expect("construction group fits within capacity");
    let items = catalog
        .add_group(CreativeGroup::anonymous(CreativeCategory::Items))
        .expect("items group fits within capacity");

    // Nature (Category 2) — keep Bedrock(1), Dirt(2), Grass(3) first for stable creative IDs.
    for block_id in [
        BLOCK_BEDROCK,
        BLOCK_DIRT,
        BLOCK_GRASS,
        BLOCK_STONE,
        BLOCK_SAND,
        BLOCK_GRAVEL,
        BLOCK_OAK_LOG,
        BLOCK_OAK_LEAVES,
        BLOCK_OBSIDIAN,
        BLOCK_ICE,
        BLOCK_SNOW,
        BLOCK_NETHERRACK,
    ] {
        catalog
            .add_item(block_id, to_bedrock_network_hash(block_id), nature)
            .expect("nature block fits within capacity");
    }
    catalog
        .add_item(ITEM_BONE_MEAL, 0, nature)
        .expect("bone meal fits within capacity");

    // Construction (Category 1)
    for block_id in [
        BLOCK_COBBLESTONE,
        BLOCK_OAK_PLANKS,
        BLOCK_GLASS,
        BLOCK_WHITE_WOOL,
        BLOCK_GOLD_BLOCK,
        BLOCK_IRON_BLOCK,
        BLOCK_BRICK_BLOCK,
        BLOCK_DIAMOND_BLOCK,
        BLOCK_STONE_BRICKS,
        BLOCK_EMERALD_BLOCK,
        BLOCK_COAL_BLOCK,
        BLOCK_WHITE_CONCRETE,
    ] {
        catalog
            .add_item(block_id, to_bedrock_network_hash(block_id), construction)
            .expect("construction block fits within capacity");
    }

    // Items (Category 4)
    for block_id in [BLOCK_BOOKSHELF, BLOCK_GLOWSTONE] {
        catalog
            .add_item(block_id, to_bedrock_network_hash(block_id), items)
            .expect("items block fits within capacity");
    }

    catalog
}
