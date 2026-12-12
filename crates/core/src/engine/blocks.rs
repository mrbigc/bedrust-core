use super::*;

impl<T: Transport> ServerEngine<T> {
    pub(super) fn handle_block_actions(
        &mut self,
        addr: SocketAddr,
        block_actions: Vec<bedrust_protocol::PlayerBlockAction>,
    ) -> io::Result<()> {
        for ba in block_actions {
            if self.verbose {
                eprintln!(
                    "[bedrust-core][world] BlockAction(action={}, pos=({},{},{}), face={}) from {}",
                    ba.action, ba.x, ba.y, ba.z, ba.face, addr
                );
            }
            let is_creative = self
                .players
                .get(&addr)
                .and_then(|s| s.player.as_ref())
                .is_some_and(|p| p.gamemode == GameMode::Creative);
            let cur_blk = self.world_get_block(ba.x, ba.y, ba.z);
            let target_pos = [ba.x, ba.y, ba.z];

            let props = block_properties(cur_blk);

            // Action 0 = StartDestroyBlock, Action 27 = ContinueDestroyBlock
            if (ba.action == 0 || ba.action == 27) && !is_creative {
                let prev_pos = self.players.get(&addr).and_then(|s| s.breaking_pos);
                if let Some(prev) = prev_pos {
                    if prev != target_pos {
                        self.broadcast_to_all(BedrockPacket::LevelEvent(LevelEventPacket {
                            event_type: 3601, // LevelEventStopBlockCracking
                            position: [prev[0] as f32, prev[1] as f32, prev[2] as f32],
                            event_data: 0,
                        }))?;
                    }
                }
                if cur_blk != BLOCK_AIR && !props.is_indestructible() {
                    if prev_pos != Some(target_pos) {
                        if let Some(sess) = self.players.get_mut(&addr) {
                            sess.breaking_pos = Some(target_pos);
                        }
                        if let Some(secs) = props.break_time_secs(ToolKind::None, 1.0) {
                            let ticks = (secs * 20.0).max(1.0);
                            let speed = ((65535.0 / ticks).round() as i32).max(1);
                            self.broadcast_to_all(BedrockPacket::LevelEvent(LevelEventPacket {
                                event_type: 3600, // LevelEventStartBlockCracking
                                position: [ba.x as f32, ba.y as f32, ba.z as f32],
                                event_data: speed,
                            }))?;
                        }
                    }
                } else if let Some(sess) = self.players.get_mut(&addr) {
                    sess.breaking_pos = None;
                }
                continue;
            }

            // Action 1 = AbortDestroyBlock, Action 2 = StopDestroyBlock (mouse released; never breaks)
            if ba.action == 1 || ba.action == 2 {
                let prev_pos = self
                    .players
                    .get_mut(&addr)
                    .and_then(|s| s.breaking_pos.take());
                if let Some(prev) = prev_pos {
                    self.broadcast_to_all(BedrockPacket::LevelEvent(LevelEventPacket {
                        event_type: 3601, // LevelEventStopBlockCracking
                        position: [prev[0] as f32, prev[1] as f32, prev[2] as f32],
                        event_data: 0,
                    }))?;
                }
                if ba.action == 1 && prev_pos != Some(target_pos) {
                    self.broadcast_to_all(BedrockPacket::LevelEvent(LevelEventPacket {
                        event_type: 3601, // LevelEventStopBlockCracking
                        position: [ba.x as f32, ba.y as f32, ba.z as f32],
                        event_data: 0,
                    }))?;
                }
                continue;
            }

            // Action 26 = PredictDestroyBlock, 13 = CreativeDestroyBlock (and 0 in Creative)
            let should_break =
                ba.action == 26 || ba.action == 13 || (is_creative && ba.action == 0);
            if !should_break {
                continue;
            }
            if let Some(prev) = self
                .players
                .get_mut(&addr)
                .and_then(|s| s.breaking_pos.take())
            {
                if prev != target_pos {
                    self.broadcast_to_all(BedrockPacket::LevelEvent(LevelEventPacket {
                        event_type: 3601,
                        position: [prev[0] as f32, prev[1] as f32, prev[2] as f32],
                        event_data: 0,
                    }))?;
                }
            }
            if cur_blk == BLOCK_AIR {
                continue;
            }
            if !is_creative && props.is_indestructible() {
                if let Some(comp) = self.players.get(&addr).and_then(|s| s.compression) {
                    self.send_packets(
                        addr,
                        vec![BedrockPacket::UpdateBlock(UpdateBlockPacket {
                            x: ba.x,
                            y: ba.y as u32,
                            z: ba.z,
                            block_runtime_id: to_bedrock_network_hash(cur_blk) as u32,
                            flags: 0x0B,
                            layer: 0,
                        })],
                        Some(comp),
                    )?;
                }
                continue;
            }
            let pname = self
                .players
                .get(&addr)
                .and_then(|s| s.identity.as_ref())
                .map(|i| i.display_name.clone())
                .unwrap_or_default();
            if self.plugins.dispatch(&ServerLifecycleEvent::BlockBreak {
                player_name: pname.clone(),
                x: ba.x,
                y: ba.y,
                z: ba.z,
            }) == EventOutcome::Allow
            {
                self.world_set_block(ba.x, ba.y, ba.z, BLOCK_AIR);
                if let Some(store) = &self.storage {
                    let cpos = ChunkPos {
                        x: ba.x.div_euclid(16),
                        z: ba.z.div_euclid(16),
                    };
                    let chunk = self.world.get_or_generate_chunk(cpos);
                    store.save_chunk_async(chunk);
                }
                if self.verbose {
                    eprintln!(
                        "[bedrust-core][world] {} broke block {} at ({}, {}, {})",
                        pname, cur_blk, ba.x, ba.y, ba.z
                    );
                }
                let broken_hash = to_bedrock_network_hash(cur_blk);
                let air_hash = to_bedrock_network_hash(BLOCK_AIR) as u32;
                self.broadcast_to_all(BedrockPacket::LevelEvent(LevelEventPacket {
                    event_type: 3601, // LevelEventStopBlockCracking
                    position: [ba.x as f32, ba.y as f32, ba.z as f32],
                    event_data: 0,
                }))?;
                self.broadcast_to_all(BedrockPacket::LevelEvent(LevelEventPacket {
                    event_type: 2001, // LevelEventParticlesDestroyBlock
                    position: [ba.x as f32 + 0.5, ba.y as f32 + 0.5, ba.z as f32 + 0.5],
                    event_data: broken_hash,
                }))?;
                self.broadcast_to_all(BedrockPacket::UpdateBlock(UpdateBlockPacket {
                    x: ba.x,
                    y: ba.y as u32,
                    z: ba.z,
                    block_runtime_id: air_hash,
                    flags: 0x0B, // Neighbours | Network | Priority
                    layer: 0,
                }))?;

                // Spawn dropped item entity on the ground in Survival when harvested with a valid tool.
                if !is_creative && props.can_harvest_with(ToolKind::None) {
                    if let Some(drop_blk) = props.drop_block {
                        let item_eid = self.next_entity_id;
                        self.next_entity_id += 1;
                        let (spawn_pos, spawn_vel) =
                            self.dropped_items.next_block_drop_spawn(ba.x, ba.y, ba.z);
                        let (evicted, spawned) = self
                            .dropped_items
                            .spawn(item_eid, drop_blk, 1, spawn_pos, spawn_vel);
                        let net_pos = spawned.network_pos();
                        if let Some(old_eid) = evicted {
                            self.broadcast_to_all(BedrockPacket::RemoveEntity(
                                RemoveEntityPacket {
                                    entity_unique_id: old_eid as i64,
                                },
                            ))?;
                        }
                        self.broadcast_to_all(BedrockPacket::AddItemActor(AddItemActorPacket {
                            entity_unique_id: item_eid as i64,
                            entity_runtime_id: item_eid,
                            item: InventorySlotItem {
                                network_id: drop_blk as i16,
                                count: 1,
                                block_runtime_id: to_bedrock_network_hash(drop_blk) as u32,
                                stack_net_id: 0,
                            },
                            position: net_pos,
                            velocity: spawn_vel,
                            from_fishing: false,
                        }))?;
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn place_block_from_held(
        &mut self,
        addr: SocketAddr,
        x: i32,
        y: i32,
        z: i32,
        face: i32,
        hotbar_slot: i32,
    ) -> io::Result<()> {
        let (dx, dy, dz) = match face {
            0 => (0, -1, 0),
            1 => (0, 1, 0),
            2 => (0, 0, -1),
            3 => (0, 0, 1),
            4 => (-1, 0, 0),
            5 => (1, 0, 0),
            _ => return Ok(()),
        };
        let (tx_x, tx_y, tx_z) = (x + dx, y + dy, z + dz);
        if !(-64..320).contains(&tx_y) {
            return Ok(());
        }
        let existing = self.world_get_block(tx_x, tx_y, tx_z);
        if existing != BLOCK_AIR && existing != BLOCK_WATER {
            self.resync_rejected_placement(addr, tx_x, tx_y, tx_z, existing)?;
            return Ok(());
        }
        let placement = if let Some(sess) = self.players.get_mut(&addr) {
            let comp = sess.compression;
            let pname = sess
                .identity
                .as_ref()
                .map(|i| i.display_name.clone())
                .unwrap_or_default();
            if let Some(player) = sess.player.as_mut() {
                if (0..9).contains(&hotbar_slot) {
                    let _ = player.inventory.select_hotbar_slot(hotbar_slot as usize);
                }
                let feet_y = player.position.y - 1.62;
                let overlaps_player = player.position.x + 0.3 > tx_x as f32
                    && player.position.x - 0.3 < (tx_x + 1) as f32
                    && feet_y + 1.8 > tx_y as f32
                    && feet_y < (tx_y + 1) as f32
                    && player.position.z + 0.3 > tx_z as f32
                    && player.position.z - 0.3 < (tx_z + 1) as f32;
                let held_id = player
                    .inventory
                    .held_item()
                    .map(|s| s.runtime_id)
                    .unwrap_or(BLOCK_AIR);
                let is_creative = player.gamemode == GameMode::Creative;
                let valid_block = held_id != BLOCK_AIR
                    && held_id != BLOCK_WATER
                    && bedrust_block::lookup_block(held_id).is_some();
                if !overlaps_player && valid_block {
                    Some((held_id, is_creative, comp, pname))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        if let Some((blk_id, is_creative, comp, pname)) = placement {
            if !self.plugins.is_empty()
                && self
                    .plugins
                    .dispatch(&ServerLifecycleEvent::PlayerInteractBlock {
                        player_name: pname.clone(),
                        x,
                        y,
                        z,
                        face,
                        item_id: blk_id,
                    })
                    == EventOutcome::Cancel
            {
                self.resync_rejected_placement(addr, tx_x, tx_y, tx_z, existing)?;
                return Ok(());
            }
            if self.plugins.dispatch(&ServerLifecycleEvent::BlockPlace {
                player_name: pname.clone(),
                x: tx_x,
                y: tx_y,
                z: tx_z,
            }) == EventOutcome::Allow
            {
                self.world_set_block(tx_x, tx_y, tx_z, blk_id);
                if let Some(store) = &self.storage {
                    let cpos = ChunkPos {
                        x: tx_x.div_euclid(16),
                        z: tx_z.div_euclid(16),
                    };
                    let chunk = self.world.get_or_generate_chunk(cpos);
                    store.save_chunk_async(chunk);
                }
                if self.verbose {
                    eprintln!(
                        "[bedrust-core][world] {} placed block {} at ({}, {}, {})",
                        pname, blk_id, tx_x, tx_y, tx_z
                    );
                }
                let blk_hash = to_bedrock_network_hash(blk_id);
                self.broadcast_batch_to_all(vec![
                    BedrockPacket::UpdateBlock(UpdateBlockPacket {
                        x: tx_x,
                        y: tx_y as u32,
                        z: tx_z,
                        block_runtime_id: blk_hash as u32,
                        flags: 0x0B, // Neighbours | Network | Priority
                        layer: 0,
                    }),
                    BedrockPacket::LevelSoundEvent(LevelSoundEventPacket {
                        event_name: "place".to_string(),
                        position: [tx_x as f32 + 0.5, tx_y as f32 + 0.5, tx_z as f32 + 0.5],
                        data: blk_hash,
                        actor_identifier: ":".to_string(),
                        is_baby_mob: false,
                        is_global: false,
                    }),
                ])?;
                if !is_creative {
                    let inv_pkt = self.players.get_mut(&addr).and_then(|sess| {
                        sess.player.as_mut().map(|p| {
                            let _ = p.inventory.consume_held(1);
                            build_player_inventory_packet(p)
                        })
                    });
                    if let Some(pkt) = inv_pkt {
                        self.send_packets(addr, vec![BedrockPacket::InventoryContent(pkt)], comp)?;
                    }
                }
                return Ok(());
            }
        }
        self.resync_rejected_placement(addr, tx_x, tx_y, tx_z, existing)?;
        Ok(())
    }

    fn resync_rejected_placement(
        &mut self,
        addr: SocketAddr,
        x: i32,
        y: i32,
        z: i32,
        existing_block: u32,
    ) -> io::Result<()> {
        let resync = self.players.get(&addr).and_then(|sess| {
            sess.player
                .as_ref()
                .map(|p| (sess.compression, build_player_inventory_packet(p)))
        });
        if let Some((comp, inv_pkt)) = resync {
            let existing_hash = to_bedrock_network_hash(existing_block) as u32;
            self.send_packets(
                addr,
                vec![
                    BedrockPacket::UpdateBlock(UpdateBlockPacket {
                        x,
                        y: y as u32,
                        z,
                        block_runtime_id: existing_hash,
                        flags: 0x0B,
                        layer: 0,
                    }),
                    BedrockPacket::InventoryContent(inv_pkt),
                ],
                comp,
            )?;
        }
        Ok(())
    }
}
