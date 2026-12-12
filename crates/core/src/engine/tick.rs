use super::*;

impl<T: Transport> ServerEngine<T> {
    pub fn tick_once(&mut self) -> io::Result<bool> {
        if self.scheduler.poll_tick(Instant::now()) {
            self.world_time = self.world_time.wrapping_add(1);
            let sync_sky_time = self.scheduler.tick_count.is_multiple_of(200);

            // Sync live player/world snapshot, drain completed HTTP callbacks, and tick plugins.
            if !self.plugins.is_empty() {
                let completed_http = self.http_worker.drain_completed();
                for resp in completed_http {
                    self.plugins.dispatch(&ServerLifecycleEvent::HttpResponse {
                        plugin_name: resp.plugin_name,
                        request_id: resp.request_id,
                        status: resp.status,
                        body: resp.body,
                    });
                }
                self.sync_wasm_snapshot();
                self.plugins.tick_all(self.scheduler.tick_count);
            }

            // 20 TPS dropped item physics, player pickup, and despawn timer.
            // Zero-allocation fast-path when no dropped items are active in the world.
            if !self.dropped_items.is_empty() {
                // `PlayerAuthInput` reports eye height (`feet + 1.62`), so subtract 1.62
                // to compare against dropped item feet positions for pickup reach.
                let player_positions: Vec<(SocketAddr, u64, [f32; 3])> = self
                    .players
                    .iter()
                    .filter_map(|(&a, s)| {
                        if s.state == ProtocolState::InGame {
                            s.player.as_ref().map(|p| {
                                (
                                    a,
                                    s.entity_id,
                                    [p.position.x, p.position.y - 1.62, p.position.z],
                                )
                            })
                        } else {
                            None
                        }
                    })
                    .collect();
                let world_ref = &mut self.world;
                let storage_ref = self.storage.as_ref();
                let item_events = self.dropped_items.tick(&player_positions, |bx, by, bz| {
                    let cpos = ChunkPos {
                        x: bx.div_euclid(16),
                        z: bz.div_euclid(16),
                    };
                    if !world_ref.is_chunk_loaded(cpos) {
                        if let Some(store) = storage_ref {
                            if let Ok(Some(saved)) = store.load_chunk(cpos) {
                                world_ref.insert_loaded_chunk(saved);
                            }
                        }
                    }
                    let b = world_ref.get_block(bx, by, bz);
                    b != BLOCK_AIR && b != BLOCK_WATER
                });
                let mut item_broadcasts: Vec<BedrockPacket> = Vec::with_capacity(item_events.len());
                for ev in item_events {
                    match ev {
                        DroppedItemEvent::Moved {
                            entity_id,
                            pos,
                            vel,
                            on_ground,
                        } => {
                            item_broadcasts.push(BedrockPacket::MoveActorAbsolute(
                                MoveActorAbsolutePacket {
                                    runtime_entity_id: entity_id,
                                    // Bit 0 = on_ground only; avoid teleport (0x02) or
                                    // force-move (0x04) flags on regular physics ticks.
                                    flags: if on_ground { 0x01 } else { 0x00 },
                                    position: pos,
                                    pitch: 0.0,
                                    yaw: 0.0,
                                    head_yaw: 0.0,
                                },
                            ));
                            // Once the item settles on the ground, zero out client-side motion
                            // prediction once so it never visually slides like on ice.
                            if on_ground && vel == [0.0, 0.0, 0.0] {
                                item_broadcasts.push(BedrockPacket::SetActorMotion(
                                    bedrust_protocol::SetActorMotionPacket {
                                        entity_runtime_id: entity_id,
                                        velocity: [0.0, 0.0, 0.0],
                                        tick: self.scheduler.tick_count,
                                    },
                                ));
                            }
                        }
                        DroppedItemEvent::Merged {
                            removed_entity_id,
                            kept_entity_id,
                            item_id,
                            new_count,
                            pos,
                            vel,
                        } => {
                            item_broadcasts.push(BedrockPacket::RemoveEntity(RemoveEntityPacket {
                                entity_unique_id: removed_entity_id as i64,
                            }));
                            item_broadcasts.push(BedrockPacket::RemoveEntity(RemoveEntityPacket {
                                entity_unique_id: kept_entity_id as i64,
                            }));
                            item_broadcasts.push(BedrockPacket::AddItemActor(AddItemActorPacket {
                                entity_unique_id: kept_entity_id as i64,
                                entity_runtime_id: kept_entity_id,
                                item: InventorySlotItem {
                                    network_id: item_id as i16,
                                    count: new_count as u16,
                                    block_runtime_id: to_bedrock_network_hash(item_id) as u32,
                                    stack_net_id: 0,
                                },
                                position: pos,
                                velocity: vel,
                                from_fishing: false,
                            }));
                        }
                        DroppedItemEvent::Despawned { entity_id } => {
                            item_broadcasts.push(BedrockPacket::RemoveEntity(RemoveEntityPacket {
                                entity_unique_id: entity_id as i64,
                            }));
                        }
                        DroppedItemEvent::PickedUp {
                            entity_id,
                            taker_addr,
                            taker_entity_id,
                            item_id,
                            count,
                        } => {
                            if !self.plugins.is_empty() {
                                if let Some(pname) = self
                                    .players
                                    .get(&taker_addr)
                                    .and_then(|s| s.identity.as_ref())
                                    .map(|i| i.display_name.clone())
                                {
                                    let _ =
                                        self.plugins.dispatch(&ServerLifecycleEvent::ItemPickup {
                                            player_name: pname,
                                            item_id,
                                            count,
                                        });
                                }
                            }
                            item_broadcasts.push(BedrockPacket::TakeItemActor(
                                TakeItemActorPacket {
                                    item_entity_runtime_id: entity_id,
                                    taker_entity_runtime_id: taker_entity_id,
                                },
                            ));
                            item_broadcasts.push(BedrockPacket::RemoveEntity(RemoveEntityPacket {
                                entity_unique_id: entity_id as i64,
                            }));
                            let mut overflow_drop: Option<(u32, u8, [f32; 3])> = None;
                            let inv_pkt = if let Some(sess) = self.players.get_mut(&taker_addr) {
                                if let Some(player) = sess.player.as_mut() {
                                    if let Some(leftover) =
                                        player.inventory.add_item(ItemStack::new(item_id, count))
                                    {
                                        overflow_drop = Some((
                                            leftover.runtime_id,
                                            leftover.count,
                                            [
                                                player.position.x,
                                                player.position.y - 1.0,
                                                player.position.z,
                                            ],
                                        ));
                                    }
                                    Some((sess.compression, build_player_inventory_packet(player)))
                                } else {
                                    None
                                }
                            } else {
                                None
                            };
                            if let Some((comp, pkt)) = inv_pkt {
                                let _ = self.send_packets(
                                    taker_addr,
                                    vec![BedrockPacket::InventoryContent(pkt)],
                                    comp,
                                );
                            }
                            if let Some((oid, oc, opos)) = overflow_drop {
                                let new_eid = self.next_entity_id;
                                self.next_entity_id += 1;
                                let (evicted, spawned) = self.dropped_items.spawn_with_delay(
                                    new_eid,
                                    oid,
                                    oc,
                                    opos,
                                    [0.0, 0.1, 0.0],
                                    THROWN_PICKUP_DELAY_TICKS,
                                );
                                let net_pos = spawned.network_pos();
                                if let Some(old_eid) = evicted {
                                    item_broadcasts.push(BedrockPacket::RemoveEntity(
                                        RemoveEntityPacket {
                                            entity_unique_id: old_eid as i64,
                                        },
                                    ));
                                }
                                item_broadcasts.push(BedrockPacket::AddItemActor(
                                    AddItemActorPacket {
                                        entity_unique_id: new_eid as i64,
                                        entity_runtime_id: new_eid,
                                        item: InventorySlotItem {
                                            network_id: oid as i16,
                                            count: oc as u16,
                                            block_runtime_id: to_bedrock_network_hash(oid) as u32,
                                            stack_net_id: 0,
                                        },
                                        position: net_pos,
                                        velocity: [0.0, 0.1, 0.0],
                                        from_fishing: false,
                                    },
                                ));
                            }
                        }
                    }
                }
                if !item_broadcasts.is_empty() {
                    let _ = self.broadcast_batch_to_all(item_broadcasts);
                }
            }

            if sync_sky_time && !self.players.is_empty() {
                let _ = self.broadcast_to_all(BedrockPacket::SetTime(SetTimePacket {
                    time: self.world_time,
                }));
            }

            // Track player playtime (1s intervals) and auto-save all players every 60s
            if self.scheduler.tick_count.is_multiple_of(20) {
                for sess in self.players.values_mut() {
                    if sess.state == ProtocolState::InGame {
                        if let Some(p) = sess.player.as_mut() {
                            p.profile.playtime_secs = p.profile.playtime_secs.saturating_add(1);
                        }
                    }
                }
            }
            if self.scheduler.tick_count.is_multiple_of(1200) && !self.players.is_empty() {
                self.save_world_and_all_players();
            }

            // 20 TPS player breathing / underwater drowning simulation
            if !self.players.is_empty() {
                let in_game_addrs: Vec<SocketAddr> = self
                    .players
                    .iter()
                    .filter(|(_, s)| s.state == ProtocolState::InGame && s.player.is_some())
                    .map(|(&a, _)| a)
                    .collect();
                for addr in in_game_addrs {
                    let _ = self.tick_fall_and_void_damage(addr);
                    let _ = self.tick_natural_regen(addr);
                    let eye_pos = match self.players.get(&addr).and_then(|s| s.player.as_ref()) {
                        Some(p) => (
                            p.position.x.floor() as i32,
                            (p.position.y + 1.62).floor() as i32,
                            p.position.z.floor() as i32,
                        ),
                        None => continue,
                    };
                    let in_water =
                        self.world_get_block(eye_pos.0, eye_pos.1, eye_pos.2) == BLOCK_WATER;
                    let mut pkts_to_send = Vec::new();
                    let mut comp_opt = None;

                    if let Some(s) = self.players.get_mut(&addr) {
                        comp_opt = s.compression;
                        let was_underwater = s.underwater;
                        s.underwater = in_water;
                        let mut sync_meta = was_underwater != in_water;

                        let mut drown_damage = false;
                        if in_water {
                            if s.air_supply > -20 {
                                s.air_supply -= 1;
                            }
                            s.drown_tick = s.drown_tick.wrapping_add(1);
                            if s.drown_tick % 10 == 0 {
                                sync_meta = true;
                            }
                            if s.air_supply <= 0 && s.drown_tick % 20 == 0 {
                                drown_damage = true;
                            }
                        } else {
                            s.drown_tick = 0;
                            if s.air_supply < 300 {
                                s.air_supply = (s.air_supply + 4).min(300);
                                sync_meta = true;
                            }
                        }

                        if sync_meta {
                            pkts_to_send.push(BedrockPacket::SetActorData(SetActorDataPacket {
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
                                height: 1.8,
                                tick: 0,
                            }));
                        }
                        if drown_damage {
                            if !pkts_to_send.is_empty() {
                                let _ = self.send_packets(addr, pkts_to_send, comp_opt);
                            }
                            let _ = self.apply_player_damage_with_cause(
                                addr,
                                2.0,
                                combat::DamageCause::Drowning,
                                None,
                                None,
                            );
                            continue;
                        }
                    }

                    if !pkts_to_send.is_empty() {
                        let _ = self.send_packets(addr, pkts_to_send, comp_opt);
                    }
                }
            }
        }

        let mut had_io = false;
        if matches!(
            self.config.transport_mode,
            TransportMode::RakNet | TransportMode::Dual
        ) {
            had_io |= self.net.poll_once()?;
            while let Some(ev) = self.net.pop_event() {
                self.process_server_event(ev, false)?;
            }
        }

        let online_count = self
            .players
            .values()
            .filter(|s| s.state == ProtocolState::InGame)
            .count() as u32;
        let mut nn_events = Vec::new();
        if let Some(nn) = &mut self.nethernet {
            had_io |= nn.poll_once(online_count)?;
            while let Some(ev) = nn.pop_event() {
                nn_events.push(ev);
            }
        }
        for ev in nn_events {
            self.process_server_event(ev, true)?;
        }

        if self.drain_pending_plugin_actions() {
            had_io = true;
        }

        Ok(had_io)
    }

    pub(super) fn drain_pending_plugin_actions(&mut self) -> bool {
        if !self.plugin_actions_pending.swap(false, Ordering::Acquire) {
            return false;
        }
        let pending_actions: Vec<bedrust_api::PluginAction> =
            if let Ok(mut q) = self.plugin_actions.lock() {
                let mut drained = Vec::with_capacity(q.len());
                while let Some(act) = q.pop() {
                    drained.push(act);
                }
                drained
            } else {
                Vec::new()
            };
        let mut ran = false;
        for act in pending_actions {
            let _ = self.execute_plugin_action(act);
            ran = true;
        }
        ran
    }

    pub fn sync_wasm_snapshot(&self) {
        if let Ok(mut snap) = self.wasm_snapshot.lock() {
            snap.world_time = self.world_time;
            snap.tick_count = self.scheduler.tick_count;
            snap.loaded_plugins = self
                .plugins
                .plugin_list()
                .into_iter()
                .map(|(n, v)| {
                    if v.is_empty() {
                        n.to_string()
                    } else {
                        format!("{} v{}", n, v)
                    }
                })
                .collect();
            let mut world_names = Vec::with_capacity(self.extra_worlds.len() + 1);
            world_names.push("world".to_string());
            for k in self.extra_worlds.keys() {
                world_names.push(k.clone());
            }
            world_names.sort_unstable();
            snap.worlds = world_names;
            snap.players.clear();
            for s in self.players.values() {
                if s.state == ProtocolState::InGame {
                    if let Some(p) = &s.player {
                        let gm_id = match p.gamemode {
                            GameMode::Creative => 1,
                            GameMode::Adventure => 2,
                            GameMode::Spectator => 6,
                            GameMode::Survival => 0,
                        };
                        snap.players.insert(
                            p.identity.display_name.to_ascii_lowercase(),
                            WasmPlayerSnapshot {
                                pos: [p.position.x, p.position.y, p.position.z],
                                health: p.health,
                                hunger: p.hunger,
                                gamemode: gm_id,
                                is_op: self.admin.is_op(&p.identity.display_name),
                                world_name: s.world_name.clone(),
                                tags: p.profile.custom_data.clone(),
                            },
                        );
                    }
                }
            }
        }
    }
}
