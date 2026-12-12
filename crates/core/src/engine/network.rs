use super::*;

impl<T: Transport> ServerEngine<T> {
    pub(super) fn stream_chunks_around(
        &mut self,
        addr: SocketAddr,
        center: ChunkPos,
    ) -> io::Result<()> {
        let (comp, radius, player_y, world_name, to_send) = match self.players.get_mut(&addr) {
            Some(s) => {
                let r = s.chunk_radius.clamp(2, 4);
                let py = s
                    .player
                    .as_ref()
                    .map(|p| p.position.y.floor() as i32)
                    .unwrap_or(68);
                let mut missing = Vec::new();
                for cx in (center.x - r)..=(center.x + r) {
                    for cz in (center.z - r)..=(center.z + r) {
                        let cpos = ChunkPos { x: cx, z: cz };
                        if s.sent_chunks.insert(cpos) {
                            missing.push(cpos);
                        }
                    }
                }
                s.last_chunk = center;
                (s.compression, r, py, s.world_name.clone(), missing)
            }
            None => return Ok(()),
        };
        if to_send.is_empty() {
            return Ok(());
        }
        self.send_packets(
            addr,
            vec![BedrockPacket::NetworkChunkPublisherUpdate(
                NetworkChunkPublisherUpdatePacket {
                    x: center.x * 16,
                    y: player_y,
                    z: center.z * 16,
                    radius: ((radius as u32) * 16).max(128),
                },
            )],
            comp,
        )?;
        let encoded = self.encode_chunks_for_world(&world_name, &to_send);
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
        Ok(())
    }

    pub(super) fn load_or_generate_chunk(&mut self, pos: ChunkPos) -> &bedrust_chunk::Chunk {
        if !self.world.is_chunk_loaded(pos) {
            if let Some(store) = &self.storage {
                if let Ok(Some(saved)) = store.load_chunk(pos) {
                    self.world.insert_loaded_chunk(saved);
                }
            }
        }
        self.world.get_or_generate_chunk(pos)
    }

    pub(super) fn process_server_event(
        &mut self,
        ev: ServerEvent,
        is_nethernet: bool,
    ) -> io::Result<()> {
        match ev {
            ServerEvent::ClientConnected { addr, client_guid } => {
                if self.verbose {
                    let proto_label = if is_nethernet { "NetherNet" } else { "RakNet" };
                    eprintln!(
                        "[bedrust-core][net] {} client connected: {} (id={})",
                        proto_label, addr, client_guid
                    );
                }
                let entity_id = self.next_entity_id;
                self.next_entity_id += 1;
                self.players.insert(
                    addr,
                    PlayerSession {
                        state: ProtocolState::AwaitingNetworkSettings,
                        is_nethernet,
                        compression: None,
                        cipher: None,
                        identity: None,
                        player: None,
                        permissions: PermissionSet::default_player(),
                        entity_id,
                        world_name: "world".to_string(),
                        has_spawned: false,
                        chunk_radius: 2,
                        last_chunk: ChunkPos { x: 0, z: 0 },
                        sent_chunks: HashSet::new(),
                        air_supply: 300,
                        underwater: false,
                        drown_tick: 0,
                        breaking_pos: None,
                        cursor_item: None,
                        cursor_net_id: 0,
                        slot_net_ids: [0; 36],
                        next_stack_net_id: 37,
                        sneaking: false,
                        sprinting: false,
                        swimming: false,
                        fall_start_y: None,
                        invulnerable_until_tick: 0,
                        regen_ticks: 0,
                        fire_ticks: 0,
                        starve_ticks: 0,
                        exhaustion: 0.0,
                    },
                );
            }
            ServerEvent::GamePacketReceived { addr, payload } => {
                self.handle_game_batch(addr, &payload)?;
            }
            ServerEvent::SessionDisconnected { addr } | ServerEvent::SessionTimedOut { addr } => {
                if let Some(mut removed) = self.players.remove(&addr) {
                    if let Some(p) = removed.player.as_mut() {
                        // Return any item held on the UI cursor back to inventory before saving
                        // so players neither lose nor dupe items by disconnecting mid-drag.
                        if let Some(cursor) = removed.cursor_item.take() {
                            let _ = p.inventory.add_item(cursor);
                        }
                        self.save_player_state(p);
                    }
                    if let Some(id) = removed.identity {
                        crate::logger::info(&format!("- {} left the game", id.display_name));
                        self.plugins.dispatch(&ServerLifecycleEvent::PlayerQuit {
                            player_name: id.display_name,
                        });
                    }
                    self.broadcast_to_others(
                        addr,
                        BedrockPacket::RemoveEntity(RemoveEntityPacket {
                            entity_unique_id: removed.entity_id as i64,
                        }),
                    )?;
                }
            }
            ServerEvent::SessionOpened { .. } | ServerEvent::PayloadReceived { .. } => {}
        }
        Ok(())
    }

    pub(super) fn send_packets(
        &mut self,
        addr: SocketAddr,
        packets: Vec<BedrockPacket>,
        compression: Option<CompressionAlgorithm>,
    ) -> io::Result<()> {
        let cfg = BatchConfig::default();
        let mut raw_pkts = Vec::with_capacity(packets.len());
        for pkt in packets {
            if let Ok(bytes) = pkt.encode(cfg.max_batch_bytes) {
                raw_pkts.push(bytes);
            }
        }
        let total_raw: usize = raw_pkts.iter().map(|b| b.len() + 2).sum();
        let effective_comp = match compression {
            Some(_) if total_raw < 256 => Some(CompressionAlgorithm::None),
            other => other,
        };
        let batch = PacketBatch { packets: raw_pkts };
        if let Ok(encoded) = batch.encode(effective_comp, cfg) {
            let is_nethernet = self.players.get(&addr).is_some_and(|p| p.is_nethernet);
            if is_nethernet {
                if let Some(nn) = &mut self.nethernet {
                    nn.send_reliable_payload(addr, encoded)?;
                }
            } else {
                let wire = if let Some(cipher) =
                    self.players.get_mut(&addr).and_then(|p| p.cipher.as_mut())
                {
                    let mut encrypted = Vec::with_capacity(encoded.len() + 8);
                    encrypted.push(GAME_PACKET_WRAPPER_ID);
                    encrypted.extend_from_slice(&cipher.encrypt_packet(&encoded[1..]));
                    encrypted
                } else {
                    encoded
                };
                self.net.send_reliable_payload(addr, wire)?;
            }
        }
        Ok(())
    }

    pub(super) fn broadcast_to_all(&mut self, pkt: BedrockPacket) -> io::Result<()> {
        self.broadcast_batch_to_all(vec![pkt])
    }

    /// Delivers an already-encoded (and compressed) `PacketBatch` buffer to `addr`,
    /// applying per-session AES-256-CTR encryption only when active.
    #[inline]
    fn send_encoded_batch(&mut self, addr: SocketAddr, encoded: &[u8]) -> io::Result<()> {
        let is_nethernet = self.players.get(&addr).is_some_and(|p| p.is_nethernet);
        if is_nethernet {
            if let Some(nn) = &mut self.nethernet {
                nn.send_reliable_payload(addr, encoded.to_vec())?;
            }
        } else {
            let wire =
                if let Some(cipher) = self.players.get_mut(&addr).and_then(|p| p.cipher.as_mut()) {
                    let mut encrypted = Vec::with_capacity(encoded.len() + 8);
                    encrypted.push(GAME_PACKET_WRAPPER_ID);
                    encrypted.extend_from_slice(&cipher.encrypt_packet(&encoded[1..]));
                    encrypted
                } else {
                    encoded.to_vec()
                };
            self.net.send_reliable_payload(addr, wire)?;
        }
        Ok(())
    }

    /// Broadcasts multiple packets to all `InGame` players, encoding & compressing the batch
    /// **once** per compression mode (`O(1)` Zlib work instead of `O(N)`).
    pub(super) fn broadcast_batch_to_all(&mut self, pkts: Vec<BedrockPacket>) -> io::Result<()> {
        if pkts.is_empty() {
            return Ok(());
        }
        let targets: Vec<(SocketAddr, Option<CompressionAlgorithm>)> = self
            .players
            .iter()
            .filter(|(_, s)| s.state == ProtocolState::InGame)
            .map(|(&a, s)| (a, s.compression))
            .collect();
        self.broadcast_encoded_to_targets(&pkts, &targets)
    }

    pub(super) fn broadcast_to_others(
        &mut self,
        sender: SocketAddr,
        pkt: BedrockPacket,
    ) -> io::Result<()> {
        let targets: Vec<(SocketAddr, Option<CompressionAlgorithm>)> = self
            .players
            .iter()
            .filter(|(&a, s)| a != sender && s.state == ProtocolState::InGame)
            .map(|(&a, s)| (a, s.compression))
            .collect();
        if targets.is_empty() {
            return Ok(());
        }
        self.broadcast_encoded_to_targets(&[pkt], &targets)
    }

    fn broadcast_encoded_to_targets(
        &mut self,
        pkts: &[BedrockPacket],
        targets: &[(SocketAddr, Option<CompressionAlgorithm>)],
    ) -> io::Result<()> {
        if targets.is_empty() || pkts.is_empty() {
            return Ok(());
        }
        let cfg = BatchConfig::default();
        let mut raw_pkts = Vec::with_capacity(pkts.len());
        for pkt in pkts {
            if let Ok(bytes) = pkt.encode(cfg.max_batch_bytes) {
                raw_pkts.push(bytes);
            }
        }
        if raw_pkts.is_empty() {
            return Ok(());
        }
        let total_raw: usize = raw_pkts.iter().map(|b| b.len() + 2).sum();
        let below_threshold = total_raw < 256;
        let batch = PacketBatch { packets: raw_pkts };
        let mut encoded_zlib: Option<Vec<u8>> = None;
        let mut encoded_snappy: Option<Vec<u8>> = None;
        let mut encoded_none_algo: Option<Vec<u8>> = None;
        let mut encoded_raw: Option<Vec<u8>> = None;

        for &(addr, comp) in targets {
            let eff_comp = match comp {
                Some(_) if below_threshold => Some(CompressionAlgorithm::None),
                other => other,
            };
            let wire_opt: Option<&[u8]> = match eff_comp {
                Some(CompressionAlgorithm::Zlib) => {
                    if encoded_zlib.is_none() {
                        encoded_zlib = batch.encode(eff_comp, cfg).ok();
                    }
                    encoded_zlib.as_deref()
                }
                Some(CompressionAlgorithm::Snappy) => {
                    if encoded_snappy.is_none() {
                        encoded_snappy = batch.encode(eff_comp, cfg).ok();
                    }
                    encoded_snappy.as_deref()
                }
                Some(CompressionAlgorithm::None) => {
                    if encoded_none_algo.is_none() {
                        encoded_none_algo = batch.encode(eff_comp, cfg).ok();
                    }
                    encoded_none_algo.as_deref()
                }
                None => {
                    if encoded_raw.is_none() {
                        encoded_raw = batch.encode(None, cfg).ok();
                    }
                    encoded_raw.as_deref()
                }
            };
            if let Some(encoded) = wire_opt {
                self.send_encoded_batch(addr, encoded)?;
            }
        }
        Ok(())
    }

    /// Sends any raw Bedrock packet (`packet_id` + pre-encoded `body` without header) to `addr`.
    #[allow(dead_code)]
    pub fn send_raw_packet(
        &mut self,
        addr: SocketAddr,
        packet_id: u16,
        body: &[u8],
    ) -> io::Result<()> {
        let Ok(raw_pkt) = bedrust_api::protocol::encode_raw_packet(packet_id, body) else {
            return Ok(());
        };
        let comp = self.players.get(&addr).and_then(|p| p.compression);
        let cfg = BatchConfig::default();
        let eff_comp = match comp {
            Some(_) if raw_pkt.len() + 2 < 256 => Some(CompressionAlgorithm::None),
            other => other,
        };
        let batch = PacketBatch {
            packets: vec![raw_pkt],
        };
        if let Ok(encoded) = batch.encode(eff_comp, cfg) {
            self.send_encoded_batch(addr, &encoded)?;
        }
        Ok(())
    }

    /// Broadcasts any raw Bedrock packet (`packet_id` + pre-encoded `body`) to all `InGame` players.
    #[allow(dead_code)]
    pub fn broadcast_raw_packet(&mut self, packet_id: u16, body: &[u8]) -> io::Result<()> {
        let Ok(raw_pkt) = bedrust_api::protocol::encode_raw_packet(packet_id, body) else {
            return Ok(());
        };
        let targets: Vec<(SocketAddr, Option<CompressionAlgorithm>)> = self
            .players
            .iter()
            .filter(|(_, s)| s.state == ProtocolState::InGame)
            .map(|(&a, s)| (a, s.compression))
            .collect();
        if targets.is_empty() {
            return Ok(());
        }
        let cfg = BatchConfig::default();
        let below_threshold = raw_pkt.len() + 2 < 256;
        let batch = PacketBatch {
            packets: vec![raw_pkt],
        };
        let mut encoded_zlib: Option<Vec<u8>> = None;
        let mut encoded_snappy: Option<Vec<u8>> = None;
        let mut encoded_none_algo: Option<Vec<u8>> = None;
        let mut encoded_raw: Option<Vec<u8>> = None;
        for (addr, comp) in targets {
            let eff_comp = match comp {
                Some(_) if below_threshold => Some(CompressionAlgorithm::None),
                other => other,
            };
            let wire_opt: Option<&[u8]> = match eff_comp {
                Some(CompressionAlgorithm::Zlib) => {
                    if encoded_zlib.is_none() {
                        encoded_zlib = batch.encode(eff_comp, cfg).ok();
                    }
                    encoded_zlib.as_deref()
                }
                Some(CompressionAlgorithm::Snappy) => {
                    if encoded_snappy.is_none() {
                        encoded_snappy = batch.encode(eff_comp, cfg).ok();
                    }
                    encoded_snappy.as_deref()
                }
                Some(CompressionAlgorithm::None) => {
                    if encoded_none_algo.is_none() {
                        encoded_none_algo = batch.encode(eff_comp, cfg).ok();
                    }
                    encoded_none_algo.as_deref()
                }
                None => {
                    if encoded_raw.is_none() {
                        encoded_raw = batch.encode(None, cfg).ok();
                    }
                    encoded_raw.as_deref()
                }
            };
            if let Some(encoded) = wire_opt {
                self.send_encoded_batch(addr, encoded)?;
            }
        }
        Ok(())
    }
}
