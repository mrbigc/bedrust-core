use super::*;
use bedrust_protocol::{
    BossEventPacket, MobEffectPacket, ModalFormRequestPacket, ModalFormResponsePacket,
    RemoveObjectivePacket, ScoreEntry, SetDisplayObjectivePacket, SetScorePacket, SetTitlePacket,
    UiPacket,
};

impl<T: Transport> ServerEngine<T> {
    /// Sends a Bedrock Form JSON (MenuForm, ModalForm, or CustomForm) to `addr`.
    #[allow(dead_code)]
    pub fn send_form(
        &mut self,
        addr: SocketAddr,
        form_id: u32,
        form_json: String,
    ) -> io::Result<()> {
        let comp = self.players.get(&addr).and_then(|s| s.compression);
        self.send_packets(
            addr,
            vec![BedrockPacket::Ui(UiPacket::ModalFormRequest(
                ModalFormRequestPacket {
                    form_id,
                    form_data: form_json,
                },
            ))],
            comp,
        )
    }

    /// Sends a Title and optional Subtitle to `addr`.
    #[allow(dead_code)]
    pub fn send_title(
        &mut self,
        addr: SocketAddr,
        title: String,
        subtitle: Option<String>,
    ) -> io::Result<()> {
        let comp = self.players.get(&addr).and_then(|s| s.compression);
        let mut pkts = Vec::with_capacity(2);
        if let Some(sub) = subtitle {
            pkts.push(BedrockPacket::Ui(UiPacket::SetTitle(SetTitlePacket {
                action_type: 3, // SetSubtitle
                text: sub,
                fade_in_duration: 10,
                remain_duration: 60,
                fade_out_duration: 10,
                xuid: String::new(),
                platform_online_id: String::new(),
            })));
        }
        pkts.push(BedrockPacket::Ui(UiPacket::SetTitle(SetTitlePacket {
            action_type: 2, // SetTitle
            text: title,
            fade_in_duration: 10,
            remain_duration: 60,
            fade_out_duration: 10,
            xuid: String::new(),
            platform_online_id: String::new(),
        })));
        self.send_packets(addr, pkts, comp)
    }

    /// Sends an ActionBar message above the hotbar.
    #[allow(dead_code)]
    pub fn send_actionbar(&mut self, addr: SocketAddr, text: String) -> io::Result<()> {
        let comp = self.players.get(&addr).and_then(|s| s.compression);
        self.send_packets(
            addr,
            vec![BedrockPacket::Ui(UiPacket::SetTitle(SetTitlePacket {
                action_type: 4, // SetActionBar
                text,
                fade_in_duration: 5,
                remain_duration: 40,
                fade_out_duration: 5,
                xuid: String::new(),
                platform_online_id: String::new(),
            }))],
            comp,
        )
    }

    /// Sends a sidebar Scoreboard to `addr`.
    #[allow(dead_code)]
    pub fn send_scoreboard(
        &mut self,
        addr: SocketAddr,
        objective: &str,
        display_name: &str,
        lines: &[String],
    ) -> io::Result<()> {
        let comp = self.players.get(&addr).and_then(|s| s.compression);
        let entries: Vec<ScoreEntry> = lines
            .iter()
            .take(15)
            .enumerate()
            .map(|(i, line)| ScoreEntry {
                entry_id: (i as i64) + 1,
                objective_name: objective.to_string(),
                score: i as i32,
                display_name: line.clone(),
            })
            .collect();
        self.send_packets(
            addr,
            vec![
                BedrockPacket::Ui(UiPacket::RemoveObjective(RemoveObjectivePacket {
                    objective_name: objective.to_string(),
                })),
                BedrockPacket::Ui(UiPacket::SetDisplayObjective(SetDisplayObjectivePacket {
                    display_slot: "sidebar".to_string(),
                    objective_name: objective.to_string(),
                    display_name: display_name.to_string(),
                    criteria_name: "dummy".to_string(),
                    sort_order: 0,
                })),
                BedrockPacket::Ui(UiPacket::SetScore(SetScorePacket {
                    action_type: 0, // Modify
                    entries,
                })),
            ],
            comp,
        )
    }

    /// Clears a sidebar Scoreboard from `addr`.
    #[allow(dead_code)]
    pub fn clear_scoreboard(&mut self, addr: SocketAddr, objective: &str) -> io::Result<()> {
        let comp = self.players.get(&addr).and_then(|s| s.compression);
        self.send_packets(
            addr,
            vec![BedrockPacket::Ui(UiPacket::RemoveObjective(
                RemoveObjectivePacket {
                    objective_name: objective.to_string(),
                },
            ))],
            comp,
        )
    }

    /// Displays or updates a BossBar for `addr`.
    #[allow(dead_code)]
    pub fn send_bossbar(
        &mut self,
        addr: SocketAddr,
        title: String,
        health_percentage: f32,
    ) -> io::Result<()> {
        let (comp, eid) = match self.players.get(&addr) {
            Some(s) => (s.compression, s.entity_id as i64),
            None => return Ok(()),
        };
        self.send_packets(
            addr,
            vec![BedrockPacket::Ui(UiPacket::BossEvent(BossEventPacket {
                boss_entity_unique_id: eid,
                event_type: 0, // Show
                title,
                health_percentage: health_percentage.clamp(0.0, 1.0),
                color: 5, // Purple
                overlay: 0,
            }))],
            comp,
        )
    }

    /// Handles incoming `ModalFormResponse` (`0x65`) and dispatches to `PlayerHandler` / `PluginManager`.
    pub(super) fn handle_form_response(&mut self, addr: SocketAddr, resp: ModalFormResponsePacket) {
        let player_name = self
            .players
            .get(&addr)
            .and_then(|s| s.identity.as_ref())
            .map(|i| i.display_name.clone())
            .unwrap_or_default();
        self.plugins.dispatch(&ServerLifecycleEvent::FormResponse {
            player_name,
            form_id: resp.form_id,
            response_json: resp.response_data,
        });
    }

    /// Sets world weather (`Clear`, `Rain`, `Thunder`) and broadcasts `LevelEvent` to all players.
    pub fn set_weather(&mut self, weather: WeatherKind) -> io::Result<()> {
        self.weather = weather;
        let pkts = weather_packets(weather);
        self.broadcast_batch_to_all(pkts)
    }

    /// Applies a status effect (`MobEffectPacket`) to `addr` (e.g. Speed=1, JumpBoost=8, Regen=10).
    #[allow(dead_code)]
    pub fn add_effect(
        &mut self,
        addr: SocketAddr,
        effect_id: i32,
        amplifier: i32,
        duration_ticks: i32,
        particles: bool,
    ) -> io::Result<()> {
        let (comp, eid) = match self.players.get(&addr) {
            Some(s) => (s.compression, s.entity_id),
            None => return Ok(()),
        };
        let tick = self.scheduler.tick_count;
        self.send_packets(
            addr,
            vec![BedrockPacket::Ui(UiPacket::MobEffect(MobEffectPacket {
                entity_runtime_id: eid,
                operation: 1, // Add
                effect_type: effect_id,
                amplifier,
                particles,
                duration: duration_ticks,
                tick,
            }))],
            comp,
        )
    }

    /// Removes an active status effect from `addr`.
    #[allow(dead_code)]
    pub fn remove_effect(&mut self, addr: SocketAddr, effect_id: i32) -> io::Result<()> {
        let (comp, eid) = match self.players.get(&addr) {
            Some(s) => (s.compression, s.entity_id),
            None => return Ok(()),
        };
        let tick = self.scheduler.tick_count;
        self.send_packets(
            addr,
            vec![BedrockPacket::Ui(UiPacket::MobEffect(MobEffectPacket {
                entity_runtime_id: eid,
                operation: 3, // Remove
                effect_type: effect_id,
                amplifier: 0,
                particles: false,
                duration: 0,
                tick,
            }))],
            comp,
        )
    }
}

pub(super) fn weather_packets(weather: WeatherKind) -> Vec<BedrockPacket> {
    match weather {
        WeatherKind::Clear => vec![
            BedrockPacket::LevelEvent(LevelEventPacket {
                event_type: 3003, // StopRain
                position: [0.0, 0.0, 0.0],
                event_data: 0,
            }),
            BedrockPacket::LevelEvent(LevelEventPacket {
                event_type: 3004, // StopThunder
                position: [0.0, 0.0, 0.0],
                event_data: 0,
            }),
        ],
        WeatherKind::Rain => vec![
            BedrockPacket::LevelEvent(LevelEventPacket {
                event_type: 3004, // StopThunder
                position: [0.0, 0.0, 0.0],
                event_data: 0,
            }),
            BedrockPacket::LevelEvent(LevelEventPacket {
                event_type: 3001, // StartRain
                position: [0.0, 0.0, 0.0],
                event_data: 65535,
            }),
        ],
        WeatherKind::Thunder => vec![
            BedrockPacket::LevelEvent(LevelEventPacket {
                event_type: 3001, // StartRain
                position: [0.0, 0.0, 0.0],
                event_data: 65535,
            }),
            BedrockPacket::LevelEvent(LevelEventPacket {
                event_type: 3002, // StartThunder
                position: [0.0, 0.0, 0.0],
                event_data: 65535,
            }),
        ],
    }
}

fn strip_mc_colors(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch == '§' {
            let _ = chars.next();
        } else {
            out.push(ch);
        }
    }
    out
}

impl<T: Transport> ServerEngine<T> {
    fn send_reply_to_sender(&mut self, target: &str, message: String) -> io::Result<()> {
        if target.eq_ignore_ascii_case("CONSOLE") {
            let clean = strip_mc_colors(&message);
            for line in clean.lines() {
                crate::logger::info(line);
            }
            return Ok(());
        }
        if let Some(addr) = self.find_player_addr(target) {
            let comp = self.players.get(&addr).and_then(|s| s.compression);
            self.send_packets(
                addr,
                vec![BedrockPacket::Text(TextPacket {
                    text_type: TextType::System,
                    needs_translation: false,
                    source_name: String::new(),
                    message,
                    xuid: String::new(),
                })],
                comp,
            )?;
        }
        Ok(())
    }

    fn find_player_addr(&self, name: &str) -> Option<SocketAddr> {
        self.players
            .iter()
            .find(|(_, s)| {
                s.state == ProtocolState::InGame
                    && s.identity
                        .as_ref()
                        .is_some_and(|i| i.display_name.eq_ignore_ascii_case(name))
            })
            .map(|(&a, _)| a)
    }

    /// Executes a single `bedrust_api::PluginAction` (including raw/typed Bedrock packets).
    #[allow(dead_code)]
    pub fn execute_plugin_action(&mut self, action: bedrust_api::PluginAction) -> io::Result<()> {
        use bedrust_api::PluginAction;
        match action {
            PluginAction::SendMessage {
                player_name,
                message,
            } => {
                self.send_reply_to_sender(&player_name, message)?;
            }
            PluginAction::Broadcast { message } => {
                self.broadcast_to_all(BedrockPacket::Text(TextPacket {
                    text_type: TextType::System,
                    needs_translation: false,
                    source_name: String::new(),
                    message,
                    xuid: String::new(),
                }))?;
            }
            PluginAction::SendTitle {
                player_name,
                title,
                subtitle,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    self.send_title(addr, title, subtitle)?;
                }
            }
            PluginAction::SendActionBar { player_name, text } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    self.send_actionbar(addr, text)?;
                }
            }
            PluginAction::SendForm {
                player_name,
                form_id,
                form_json,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    self.send_form(addr, form_id, form_json)?;
                }
            }
            PluginAction::SendScoreboard {
                player_name,
                objective,
                display_name,
                lines,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    self.send_scoreboard(addr, &objective, &display_name, &lines)?;
                }
            }
            PluginAction::ClearScoreboard {
                player_name,
                objective,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    self.clear_scoreboard(addr, &objective)?;
                }
            }
            PluginAction::SendBossBar {
                player_name,
                title,
                health_percentage,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    self.send_bossbar(addr, title, health_percentage)?;
                }
            }
            PluginAction::SetBlock { x, y, z, block_id } => {
                self.world_set_block(x, y, z, block_id);
                if let Some(store) = &self.storage {
                    let cpos = ChunkPos {
                        x: x.div_euclid(16),
                        z: z.div_euclid(16),
                    };
                    let chunk = self.world.get_or_generate_chunk(cpos);
                    store.save_chunk_async(chunk);
                }
                self.broadcast_to_all(BedrockPacket::UpdateBlock(UpdateBlockPacket {
                    x,
                    y: y as u32,
                    z,
                    block_runtime_id: to_bedrock_network_hash(block_id) as u32,
                    flags: 0x0B,
                    layer: 0,
                }))?;
            }
            PluginAction::SetWeather { weather } => {
                self.set_weather(weather)?;
            }
            PluginAction::AddEffect {
                player_name,
                effect_id,
                amplifier,
                duration_ticks,
                particles,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    self.add_effect(addr, effect_id, amplifier, duration_ticks, particles)?;
                }
            }
            PluginAction::Kick {
                player_name,
                reason,
            } => {
                self.kick_player_by_name(&player_name, &reason);
            }
            PluginAction::Teleport {
                player_name,
                x,
                y,
                z,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    let comp = self.players.get(&addr).and_then(|s| s.compression);
                    if let Some(s) = self.players.get_mut(&addr) {
                        let eid = s.entity_id;
                        let (pitch, yaw) = s
                            .player
                            .as_ref()
                            .map(|p| (p.pitch, p.yaw))
                            .unwrap_or((0.0, 0.0));
                        if let Some(p) = s.player.as_mut() {
                            p.position = PlayerVec3::new(x, y, z);
                        }
                        s.fall_start_y = None;
                        self.send_packets(
                            addr,
                            vec![BedrockPacket::MovePlayer(MovePlayerPacket {
                                runtime_entity_id: eid,
                                position: [x, y, z],
                                pitch,
                                yaw,
                                head_yaw: yaw,
                                mode: 2, // Teleport
                                on_ground: false,
                                tick: self.scheduler.tick_count,
                            })],
                            comp,
                        )?;
                        let cpos = ChunkPos {
                            x: (x.floor() as i32).div_euclid(16),
                            z: (z.floor() as i32).div_euclid(16),
                        };
                        let _ = self.stream_chunks_around(addr, cpos);
                    }
                }
            }
            PluginAction::DamagePlayer {
                player_name,
                amount,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    let _ = self.apply_player_damage_with_cause(
                        addr,
                        amount,
                        combat::DamageCause::Custom,
                        None,
                        None,
                    );
                }
            }
            PluginAction::SetGameMode {
                player_name,
                gamemode,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    let gm_id = match gamemode {
                        GameMode::Creative => 1,
                        GameMode::Adventure => 2,
                        GameMode::Spectator => 6,
                        GameMode::Survival => 0,
                    };
                    let comp = self.players.get(&addr).and_then(|s| s.compression);
                    if let Some(s) = self.players.get_mut(&addr) {
                        let eid = s.entity_id;
                        if let Some(p) = s.player.as_mut() {
                            p.gamemode = gamemode;
                        }
                        self.send_packets(
                            addr,
                            vec![
                                BedrockPacket::SetPlayerGameType(SetPlayerGameTypePacket {
                                    gamemode: gm_id,
                                }),
                                BedrockPacket::UpdateAbilities(UpdateAbilitiesPacket {
                                    entity_unique_id: eid as i64,
                                    player_permissions: if self.admin.is_op(&player_name) {
                                        2
                                    } else {
                                        1
                                    },
                                    command_permissions: if self.admin.is_op(&player_name) {
                                        1
                                    } else {
                                        0
                                    },
                                    may_fly: matches!(
                                        gamemode,
                                        GameMode::Creative | GameMode::Spectator
                                    ),
                                    flying: gamemode == GameMode::Spectator,
                                    instabuild: gamemode == GameMode::Creative,
                                    invulnerable: matches!(
                                        gamemode,
                                        GameMode::Creative | GameMode::Spectator
                                    ),
                                    walk_speed: 0.1,
                                    fly_speed: 0.05,
                                }),
                            ],
                            comp,
                        )?;
                    }
                }
            }
            PluginAction::SetHealth {
                player_name,
                health,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    let comp = self.players.get(&addr).and_then(|s| s.compression);
                    let now_tick = self.scheduler.tick_count;
                    if let Some(s) = self.players.get_mut(&addr) {
                        let eid = s.entity_id;
                        if let Some(p) = s.player.as_mut() {
                            p.health = health.clamp(0.0, p.max_health);
                            let h = p.health;
                            let mh = p.max_health;
                            self.send_packets(
                                addr,
                                vec![BedrockPacket::UpdateAttributes(UpdateAttributesPacket {
                                    entity_runtime_id: eid,
                                    attributes: vec![EntityAttribute {
                                        name: "minecraft:health".to_string(),
                                        min: 0.0,
                                        max: mh,
                                        value: h,
                                        default_min: 0.0,
                                        default_max: mh,
                                        default_value: mh,
                                    }],
                                    tick: now_tick,
                                })],
                                comp,
                            )?;
                        }
                    }
                }
            }
            PluginAction::SetHunger {
                player_name,
                hunger,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    let comp = self.players.get(&addr).and_then(|s| s.compression);
                    let now_tick = self.scheduler.tick_count;
                    if let Some(s) = self.players.get_mut(&addr) {
                        let eid = s.entity_id;
                        if let Some(p) = s.player.as_mut() {
                            p.hunger = hunger.min(20);
                            let h = p.hunger as f32;
                            self.send_packets(
                                addr,
                                vec![BedrockPacket::UpdateAttributes(UpdateAttributesPacket {
                                    entity_runtime_id: eid,
                                    attributes: vec![EntityAttribute {
                                        name: "minecraft:player.hunger".to_string(),
                                        min: 0.0,
                                        max: 20.0,
                                        value: h,
                                        default_min: 0.0,
                                        default_max: 20.0,
                                        default_value: 20.0,
                                    }],
                                    tick: now_tick,
                                })],
                                comp,
                            )?;
                        }
                    }
                }
            }
            PluginAction::SetTime { time } => {
                self.world_time = time;
                self.broadcast_to_all(BedrockPacket::SetTime(SetTimePacket { time }))?;
            }
            PluginAction::GiveItem {
                player_name,
                item_id,
                count,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    let comp = self.players.get(&addr).and_then(|s| s.compression);
                    let inv_pkt = if let Some(p) =
                        self.players.get_mut(&addr).and_then(|s| s.player.as_mut())
                    {
                        let _ = p.inventory.add_item(ItemStack::new(item_id, count.max(1)));
                        Some(BedrockPacket::InventoryContent(
                            build_player_inventory_packet(p),
                        ))
                    } else {
                        None
                    };
                    if let Some(pkt) = inv_pkt {
                        self.send_packets(addr, vec![pkt], comp)?;
                    }
                }
            }
            PluginAction::ClearInventory { player_name } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    let comp = self.players.get(&addr).and_then(|s| s.compression);
                    if let Some(p) = self.players.get_mut(&addr).and_then(|s| s.player.as_mut()) {
                        for slot in 0..36 {
                            let _ = p.inventory.set_slot(slot, None);
                        }
                    }
                    self.send_packets(
                        addr,
                        vec![BedrockPacket::InventoryContent(
                            InventoryContentPacket::empty(0, 36),
                        )],
                        comp,
                    )?;
                }
            }
            PluginAction::PlaySound {
                player_name,
                sound,
                x,
                y,
                z,
                volume,
                pitch,
            } => {
                let pkt =
                    BedrockPacket::Ui(UiPacket::PlaySound(bedrust_protocol::PlaySoundPacket {
                        sound_name: sound,
                        position: [x, y, z],
                        volume,
                        pitch,
                    }));
                if let Some(name) = player_name {
                    if let Some(addr) = self.find_player_addr(&name) {
                        let comp = self.players.get(&addr).and_then(|s| s.compression);
                        self.send_packets(addr, vec![pkt], comp)?;
                    }
                } else {
                    self.broadcast_to_all(pkt)?;
                }
            }
            PluginAction::SpawnParticle {
                player_name,
                particle,
                x,
                y,
                z,
            } => {
                let pkt = BedrockPacket::Ui(UiPacket::SpawnParticleEffect(
                    bedrust_protocol::SpawnParticleEffectPacket {
                        dimension_id: 0,
                        position: [x, y, z],
                        effect_name: particle,
                    },
                ));
                if let Some(name) = player_name {
                    if let Some(addr) = self.find_player_addr(&name) {
                        let comp = self.players.get(&addr).and_then(|s| s.compression);
                        self.send_packets(addr, vec![pkt], comp)?;
                    }
                } else {
                    self.broadcast_to_all(pkt)?;
                }
            }
            PluginAction::SpawnEntity {
                owner_plugin,
                world_name,
                entity_id,
                entity_type,
                x,
                y,
                z,
                yaw,
                pitch,
                nametag,
                invisible,
            } => {
                if self.custom_entities.len() < 512 {
                    let target_world = if world_name.trim().is_empty() {
                        "world".to_string()
                    } else {
                        world_name.trim().to_ascii_lowercase()
                    };
                    self.custom_entities.insert(
                        entity_id,
                        PluginEntity {
                            owner_plugin,
                            world_name: target_world.clone(),
                            entity_id,
                            entity_type: entity_type.clone(),
                            name_tag: nametag.clone(),
                            pos: [x, y, z],
                            yaw,
                            pitch,
                            invisible,
                        },
                    );
                    let pkt = BedrockPacket::AddActor(AddActorPacket {
                        entity_unique_id: entity_id as i64,
                        entity_runtime_id: entity_id,
                        entity_type,
                        position: [x, y, z],
                        velocity: [0.0, 0.0, 0.0],
                        pitch,
                        yaw,
                        head_yaw: yaw,
                        name_tag: nametag,
                        invisible,
                    });
                    let recipients: Vec<(SocketAddr, Option<CompressionAlgorithm>)> = self
                        .players
                        .iter()
                        .filter(|(_, s)| {
                            s.state == ProtocolState::InGame
                                && s.world_name.eq_ignore_ascii_case(&target_world)
                        })
                        .map(|(&a, s)| (a, s.compression))
                        .collect();
                    for (a, comp) in recipients {
                        let _ = self.send_packets(a, vec![pkt.clone()], comp);
                    }
                }
            }
            PluginAction::MoveEntity {
                entity_id,
                x,
                y,
                z,
                yaw,
                pitch,
            } => {
                let target_world = if let Some(ent) = self.custom_entities.get_mut(&entity_id) {
                    ent.pos = [x, y, z];
                    ent.yaw = yaw;
                    ent.pitch = pitch;
                    ent.world_name.clone()
                } else {
                    "world".to_string()
                };
                let pkt = BedrockPacket::MoveActorAbsolute(MoveActorAbsolutePacket {
                    runtime_entity_id: entity_id,
                    flags: 0x01,
                    position: [x, y, z],
                    pitch,
                    yaw,
                    head_yaw: yaw,
                });
                let recipients: Vec<(SocketAddr, Option<CompressionAlgorithm>)> = self
                    .players
                    .iter()
                    .filter(|(_, s)| {
                        s.state == ProtocolState::InGame
                            && s.world_name.eq_ignore_ascii_case(&target_world)
                    })
                    .map(|(&a, s)| (a, s.compression))
                    .collect();
                for (a, comp) in recipients {
                    let _ = self.send_packets(a, vec![pkt.clone()], comp);
                }
            }
            PluginAction::SetEntityName { entity_id, nametag } => {
                if let Some(ent) = self.custom_entities.get_mut(&entity_id) {
                    ent.name_tag = nametag.clone();
                    let target_world = ent.world_name.clone();
                    let invisible = ent.invisible;
                    let pkt = BedrockPacket::SetActorNameTag(SetActorNameTagPacket {
                        entity_runtime_id: entity_id,
                        name_tag: nametag,
                        invisible,
                        tick: self.scheduler.tick_count,
                    });
                    let recipients: Vec<(SocketAddr, Option<CompressionAlgorithm>)> = self
                        .players
                        .iter()
                        .filter(|(_, s)| {
                            s.state == ProtocolState::InGame
                                && s.world_name.eq_ignore_ascii_case(&target_world)
                        })
                        .map(|(&a, s)| (a, s.compression))
                        .collect();
                    for (a, comp) in recipients {
                        let _ = self.send_packets(a, vec![pkt.clone()], comp);
                    }
                }
            }
            PluginAction::RemoveEntity { entity_id } => {
                self.custom_entities.remove(&entity_id);
                self.broadcast_to_all(BedrockPacket::RemoveEntity(RemoveEntityPacket {
                    entity_unique_id: entity_id as i64,
                }))?;
            }
            PluginAction::HttpRequest {
                plugin_name,
                request_id,
                method,
                url,
                body,
                content_type,
            } => {
                self.http_worker.spawn_request(
                    plugin_name,
                    request_id,
                    method,
                    url,
                    body,
                    content_type,
                );
            }
            PluginAction::CreateWorld { name, generator } => {
                let clean = name.trim().to_ascii_lowercase();
                if !clean.is_empty()
                    && clean != "world"
                    && !self.extra_worlds.contains_key(&clean)
                    && self.extra_worlds.len() < 16
                {
                    let gen: Box<dyn ChunkGenerator + Send> =
                        if generator.trim().eq_ignore_ascii_case("void") {
                            Box::new(VoidWorldGenerator)
                        } else {
                            Box::new(FlatWorldGenerator)
                        };
                    let w = World::new(clean.clone(), gen, 512);
                    self.extra_worlds.insert(clean, w);
                    self.sync_wasm_snapshot();
                }
            }
            PluginAction::UnloadWorld { name } => {
                let clean = name.trim().to_ascii_lowercase();
                if !clean.is_empty()
                    && clean != "world"
                    && self.extra_worlds.remove(&clean).is_some()
                {
                    // Return any players currently in that world to the default world.
                    let stranded: Vec<String> = self
                        .players
                        .values()
                        .filter(|s| {
                            s.state == ProtocolState::InGame
                                && s.world_name.eq_ignore_ascii_case(&clean)
                        })
                        .filter_map(|s| s.identity.as_ref().map(|i| i.display_name.clone()))
                        .collect();
                    for pname in stranded {
                        let _ = self.execute_plugin_action(PluginAction::TeleportWorld {
                            player_name: pname,
                            world_name: "world".to_string(),
                            x: 0.0,
                            y: 7.0,
                            z: 0.0,
                        });
                    }
                    self.custom_entities
                        .retain(|_, e| !e.world_name.eq_ignore_ascii_case(&clean));
                    self.sync_wasm_snapshot();
                }
            }
            PluginAction::TeleportWorld {
                player_name,
                world_name,
                x,
                y,
                z,
            } => {
                let target_world = if world_name.trim().is_empty() {
                    "world".to_string()
                } else {
                    world_name.trim().to_ascii_lowercase()
                };
                if target_world != "world" && !self.extra_worlds.contains_key(&target_world) {
                    return Ok(());
                }
                if let Some(addr) = self.find_player_addr(&player_name) {
                    let old_world = self
                        .players
                        .get(&addr)
                        .map(|s| s.world_name.clone())
                        .unwrap_or_else(|| "world".to_string());
                    let Some((eid, comp)) = self
                        .players
                        .get(&addr)
                        .map(|s| (s.entity_id, s.compression))
                    else {
                        return Ok(());
                    };
                    // Despawn custom entities from old world for this player.
                    if !old_world.eq_ignore_ascii_case(&target_world) {
                        let remove_pkts: Vec<BedrockPacket> = self
                            .custom_entities
                            .values()
                            .filter(|e| e.world_name.eq_ignore_ascii_case(&old_world))
                            .map(|e| {
                                BedrockPacket::RemoveEntity(RemoveEntityPacket {
                                    entity_unique_id: e.entity_id as i64,
                                })
                            })
                            .collect();
                        if !remove_pkts.is_empty() {
                            let _ = self.send_packets(addr, remove_pkts, comp);
                        }
                    }
                    if let Some(s) = self.players.get_mut(&addr) {
                        s.world_name = target_world.clone();
                        s.sent_chunks.clear();
                        if let Some(p) = &mut s.player {
                            p.position = PlayerVec3::new(x, y, z);
                        }
                    }
                    let _ = self.send_packets(
                        addr,
                        vec![BedrockPacket::MovePlayer(MovePlayerPacket {
                            runtime_entity_id: eid,
                            position: [x, y, z],
                            pitch: 0.0,
                            yaw: 0.0,
                            head_yaw: 0.0,
                            mode: 2,
                            on_ground: false,
                            tick: self.scheduler.tick_count,
                        })],
                        comp,
                    );
                    let center = ChunkPos {
                        x: (x.floor() as i32).div_euclid(16),
                        z: (z.floor() as i32).div_euclid(16),
                    };
                    let _ = self.stream_chunks_around(addr, center);
                    let _ = self.send_world_entities_to(addr, &target_world);
                    self.sync_wasm_snapshot();
                }
            }
            PluginAction::SetBlockIn {
                world_name,
                x,
                y,
                z,
                runtime_id,
            } => {
                let target_world = if world_name.trim().is_empty() {
                    "world".to_string()
                } else {
                    world_name.trim().to_ascii_lowercase()
                };
                self.world_set_block_in(&target_world, x, y, z, runtime_id);
                let pkt = BedrockPacket::UpdateBlock(UpdateBlockPacket {
                    x,
                    y: y as u32,
                    z,
                    block_runtime_id: to_bedrock_network_hash(runtime_id) as u32,
                    flags: 0x03,
                    layer: 0,
                });
                let recipients: Vec<(SocketAddr, Option<CompressionAlgorithm>)> = self
                    .players
                    .iter()
                    .filter(|(_, s)| {
                        s.state == ProtocolState::InGame
                            && s.world_name.eq_ignore_ascii_case(&target_world)
                    })
                    .map(|(&a, s)| (a, s.compression))
                    .collect();
                for (a, comp) in recipients {
                    let _ = self.send_packets(a, vec![pkt.clone()], comp);
                }
            }
            PluginAction::SetPlayerTag {
                player_name,
                key,
                value,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    if let Some(p) = self.players.get_mut(&addr).and_then(|s| s.player.as_mut()) {
                        if value.is_empty() {
                            p.profile.custom_data.remove(&key);
                        } else {
                            p.profile.custom_data.insert(key, value);
                        }
                    }
                }
            }
            PluginAction::LoadPlugin { requester, name } => {
                let plugins_dir = std::path::Path::new("plugins");
                let bridge = self.wasm_host_bridge();
                let reply = if name == "*" {
                    let loaded = crate::wasm_plugins::load_all_folder_plugins(
                        plugins_dir,
                        &mut self.plugins,
                        bridge,
                    );
                    if loaded.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "§a[PlugLoad] Loaded {} folder plugin(s): §f{}",
                            loaded.len(),
                            loaded.join(", ")
                        )
                    }
                } else {
                    match crate::wasm_plugins::load_single_by_name(
                        plugins_dir,
                        &name,
                        &mut self.plugins,
                        bridge,
                    ) {
                        Ok(n) => format!("§a[PlugLoad] Loaded plugin '§f{}§a'", n),
                        Err(e) => format!("§c[PlugLoad] {}", e),
                    }
                };
                if !reply.is_empty() && !requester.is_empty() {
                    let _ = self.send_reply_to_sender(&requester, reply);
                }
                let addrs: Vec<SocketAddr> = self
                    .players
                    .iter()
                    .filter(|(_, s)| s.state == ProtocolState::InGame)
                    .map(|(&a, _)| a)
                    .collect();
                for a in addrs {
                    let _ = self.send_available_commands(a);
                }
                self.sync_wasm_snapshot();
            }
            PluginAction::UnloadPlugin { requester, name } => {
                let reply = if name.eq_ignore_ascii_case("plugload") {
                    "§c[PlugLoad] Cannot unload 'plugload' while running.".to_string()
                } else if self.plugins.unload(&name) {
                    if let Ok(mut reg) = self.custom_content.lock() {
                        reg.unregister_owner(&name);
                    }
                    self.remove_plugin_entities(&name);
                    crate::logger::info(&format!("Unloaded plugin '{}'", name));
                    format!("§e[PlugLoad] Unloaded plugin '§f{}§e'", name)
                } else {
                    format!("§c[PlugLoad] Plugin '{}' is not loaded.", name)
                };
                if !requester.is_empty() {
                    let _ = self.send_reply_to_sender(&requester, reply);
                }
                let addrs: Vec<SocketAddr> = self
                    .players
                    .iter()
                    .filter(|(_, s)| s.state == ProtocolState::InGame)
                    .map(|(&a, _)| a)
                    .collect();
                for a in addrs {
                    let _ = self.send_available_commands(a);
                }
                self.sync_wasm_snapshot();
            }
            PluginAction::ReloadPlugin { requester, name } => {
                let reply = if name.eq_ignore_ascii_case("plugload") {
                    "§c[PlugLoad] Cannot hot-reload 'plugload' itself.".to_string()
                } else {
                    let _ = self.plugins.unload(&name);
                    if let Ok(mut reg) = self.custom_content.lock() {
                        reg.unregister_owner(&name);
                    }
                    self.remove_plugin_entities(&name);
                    let plugins_dir = std::path::Path::new("plugins");
                    let bridge = self.wasm_host_bridge();
                    match crate::wasm_plugins::load_single_by_name(
                        plugins_dir,
                        &name,
                        &mut self.plugins,
                        bridge,
                    ) {
                        Ok(n) => format!("§a[PlugLoad] Reloaded plugin '§f{}§a'", n),
                        Err(e) => format!("§c[PlugLoad] Reload failed: {}", e),
                    }
                };
                if !requester.is_empty() {
                    let _ = self.send_reply_to_sender(&requester, reply);
                }
                let addrs: Vec<SocketAddr> = self
                    .players
                    .iter()
                    .filter(|(_, s)| s.state == ProtocolState::InGame)
                    .map(|(&a, _)| a)
                    .collect();
                for a in addrs {
                    let _ = self.send_available_commands(a);
                }
                self.sync_wasm_snapshot();
            }
            PluginAction::SetVelocity {
                player_name,
                vx,
                vy,
                vz,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    if let Some((eid, comp)) = self
                        .players
                        .get(&addr)
                        .map(|s| (s.entity_id, s.compression))
                    {
                        self.send_packets(
                            addr,
                            vec![BedrockPacket::SetActorMotion(
                                bedrust_protocol::SetActorMotionPacket {
                                    entity_runtime_id: eid,
                                    velocity: [vx, vy, vz],
                                    tick: self.scheduler.tick_count,
                                },
                            )],
                            comp,
                        )?;
                    }
                }
            }
            PluginAction::SetOp { player_name, is_op } => {
                if is_op {
                    self.admin.add_op(&player_name);
                } else {
                    self.admin.remove_op(&player_name);
                }
                self.sync_player_op_status(&player_name, is_op);
                self.sync_wasm_snapshot();
            }
            PluginAction::SendPacket {
                player_name,
                packet,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    let comp = self.players.get(&addr).and_then(|s| s.compression);
                    self.send_packets(addr, vec![*packet], comp)?;
                }
            }
            PluginAction::BroadcastPacket { packet } => {
                self.broadcast_to_all(*packet)?;
            }
            PluginAction::SendRawPacket {
                player_name,
                packet_id,
                payload,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    self.send_raw_packet(addr, packet_id, &payload)?;
                }
            }
            PluginAction::BroadcastRawPacket { packet_id, payload } => {
                self.broadcast_raw_packet(packet_id, &payload)?;
            }
            PluginAction::SetInventorySlot {
                player_name,
                slot,
                item_id,
                count,
            } => {
                if usize::from(slot) < 36 {
                    if let Some(addr) = self.find_player_addr(&player_name) {
                        let comp = self.players.get(&addr).and_then(|s| s.compression);
                        let inv_pkt = self
                            .players
                            .get_mut(&addr)
                            .and_then(|s| s.player.as_mut())
                            .map(|p| {
                                let stack = item_id
                                    .filter(|&id| id != 0 && count > 0)
                                    .map(|id| ItemStack::new(id, count.min(64)));
                                let _ = p.inventory.set_slot(usize::from(slot), stack);
                                build_player_inventory_packet(p)
                            });
                        if let Some(pkt) = inv_pkt {
                            self.send_packets(
                                addr,
                                vec![BedrockPacket::InventoryContent(pkt)],
                                comp,
                            )?;
                        }
                    }
                }
            }
            PluginAction::RemoveItem {
                player_name,
                item_id,
                count,
            } => {
                if item_id != 0 && count > 0 {
                    if let Some(addr) = self.find_player_addr(&player_name) {
                        let comp = self.players.get(&addr).and_then(|s| s.compression);
                        let inv_pkt = self
                            .players
                            .get_mut(&addr)
                            .and_then(|s| s.player.as_mut())
                            .map(|p| {
                                let mut remaining = count;
                                for idx in 0..36 {
                                    if remaining == 0 {
                                        break;
                                    }
                                    if let Some(st) = p.inventory.get(idx).copied() {
                                        if st.runtime_id == item_id {
                                            let take = st.count.min(remaining);
                                            remaining -= take;
                                            let next = if st.count == take {
                                                None
                                            } else {
                                                Some(ItemStack::new(item_id, st.count - take))
                                            };
                                            let _ = p.inventory.set_slot(idx, next);
                                        }
                                    }
                                }
                                build_player_inventory_packet(p)
                            });
                        if let Some(pkt) = inv_pkt {
                            self.send_packets(
                                addr,
                                vec![BedrockPacket::InventoryContent(pkt)],
                                comp,
                            )?;
                        }
                    }
                }
            }
            PluginAction::RegisterCreativeItem {
                category,
                item_id,
                block_runtime_id,
            } => {
                use bedrust_item::{CreativeCategory, CreativeGroup};
                let cat = match category {
                    1 => CreativeCategory::Construction,
                    2 => CreativeCategory::Nature,
                    3 => CreativeCategory::Equipment,
                    4 => CreativeCategory::Items,
                    5 => CreativeCategory::ItemCommandOnly,
                    _ => CreativeCategory::Undefined,
                };
                let group_idx = self
                    .creative_catalog
                    .groups()
                    .iter()
                    .position(|g| g.category == cat && g.name.is_empty())
                    .map(|i| i as u32)
                    .or_else(|| {
                        self.creative_catalog
                            .add_group(CreativeGroup::anonymous(cat))
                            .ok()
                    });
                if let Some(gi) = group_idx {
                    if self
                        .creative_catalog
                        .add_item(item_id, block_runtime_id, gi)
                        .is_ok()
                    {
                        self.cached_creative_packet =
                            packets::creative_content_packet_from(&self.creative_catalog);
                        let pkt =
                            BedrockPacket::CreativeContent(self.cached_creative_packet.clone());
                        let _ = self.broadcast_to_all(pkt);
                    }
                }
            }
            PluginAction::SetWorldProperty { key, value } => {
                if !key.is_empty()
                    && (self.world_properties.contains_key(&key)
                        || self.world_properties.len() < 512)
                {
                    self.world_properties.insert(key, value);
                }
            }
            PluginAction::EmitPluginMessage {
                channel,
                sender,
                payload,
            } => {
                if !channel.is_empty() {
                    self.plugins.dispatch(&ServerLifecycleEvent::PluginMessage {
                        channel,
                        sender,
                        payload,
                    });
                }
            }
            PluginAction::SetAbility {
                player_name,
                may_fly,
                flying,
                instabuild,
                invulnerable,
                walk_speed,
                fly_speed,
            } => {
                if let Some(addr) = self.find_player_addr(&player_name) {
                    if let Some((comp, eid, is_op)) = self.players.get(&addr).map(|s| {
                        let op = s
                            .identity
                            .as_ref()
                            .is_some_and(|i| self.admin.is_op(&i.display_name));
                        (s.compression, s.entity_id, op)
                    }) {
                        self.send_packets(
                            addr,
                            vec![BedrockPacket::UpdateAbilities(UpdateAbilitiesPacket {
                                entity_unique_id: eid as i64,
                                player_permissions: if is_op { 2 } else { 1 },
                                command_permissions: if is_op { 1 } else { 0 },
                                may_fly,
                                flying,
                                instabuild,
                                invulnerable,
                                walk_speed,
                                fly_speed,
                            })],
                            comp,
                        )?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Drains and executes all pending actions from a plugin `ActionQueue`.
    #[allow(dead_code)]
    pub fn drain_plugin_actions(
        &mut self,
        queue: &mut bedrust_api::ActionQueue,
    ) -> io::Result<usize> {
        let mut count = 0usize;
        while let Some(action) = queue.pop() {
            self.execute_plugin_action(action)?;
            count += 1;
        }
        Ok(count)
    }
}
