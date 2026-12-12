use super::*;
use bedrust_protocol::{ActorEventPacket, RespawnPacket, SetActorMotionPacket, UiPacket};

/// Default invulnerability frames after taking damage (10 ticks = 0.5s, matching Vanilla Bedrock).
pub const HURT_COOLDOWN_TICKS: u64 = 10;
/// Base melee punch damage in HP (1.0 HP = half a heart).
pub const BASE_ATTACK_DAMAGE: f32 = 2.0;
/// Horizontal knockback impulse (blocks/tick).
pub const KNOCKBACK_HORIZONTAL: f32 = 0.4;
/// Vertical knockback pop (blocks/tick).
pub const KNOCKBACK_VERTICAL: f32 = 0.36;
/// Vanilla Bedrock natural health regeneration interval (80 ticks = 4.0 seconds at 20 TPS).
pub const VANILLA_REGEN_INTERVAL_TICKS: u32 = 80;
/// Vanilla Bedrock minimum hunger required for natural regeneration (18 = 9 drumsticks).
pub const VANILLA_REGEN_MIN_HUNGER: u8 = 18;
/// Vanilla Bedrock natural regeneration heal amount per cycle (1.0 HP = half a heart).
pub const VANILLA_REGEN_HEAL_AMOUNT: f32 = 1.0;
/// Vanilla Bedrock starvation interval when hunger reaches 0 (80 ticks = 4.0 seconds at 20 TPS).
pub const VANILLA_STARVE_INTERVAL_TICKS: u32 = 80;
/// Vanilla Bedrock exhaustion threshold before draining 1 saturation/hunger point.
pub const VANILLA_EXHAUSTION_THRESHOLD: f32 = 4.0;

/// Adds `amount` of exhaustion to a Survival/Adventure player.
/// Every 4.0 exhaustion drains 1.0 saturation first, then 1 hunger point.
/// Returns `true` when `player.hunger` decreased.
#[inline]
pub(super) fn step_exhaustion(player: &mut Player, exhaustion: &mut f32, amount: f32) -> bool {
    if amount <= 0.0
        || !amount.is_finite()
        || !player.is_alive()
        || !matches!(player.gamemode, GameMode::Survival | GameMode::Adventure)
    {
        return false;
    }
    *exhaustion = (*exhaustion + amount).min(40.0);
    let mut hunger_changed = false;
    while *exhaustion >= VANILLA_EXHAUSTION_THRESHOLD {
        *exhaustion -= VANILLA_EXHAUSTION_THRESHOLD;
        if player.saturation > 0.0 {
            player.saturation = (player.saturation - 1.0).max(0.0);
        } else if player.hunger > 0 {
            player.hunger -= 1;
            hunger_changed = true;
        }
    }
    hunger_changed
}

/// All supported Minecraft Bedrock damage causes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum DamageCause {
    EntityAttack,
    Fall,
    Void,
    Drowning,
    Suffocation,
    Lava,
    Fire,
    Starvation,
    CommandKill,
    Custom,
}

impl DamageCause {
    /// Whether this damage cause bypasses Creative/Spectator invulnerability (matching Vanilla).
    pub fn bypasses_invulnerable(self) -> bool {
        matches!(self, Self::Void | Self::CommandKill)
    }

    pub fn death_message(self, victim: &str, killer: Option<&str>) -> String {
        match (self, killer) {
            (Self::EntityAttack, Some(k)) => format!("{} was slain by {}", victim, k),
            (Self::Fall, _) => format!("{} fell from a high place", victim),
            (Self::Void, _) => format!("{} fell out of the world", victim),
            (Self::Drowning, _) => format!("{} drowned", victim),
            (Self::Suffocation, _) => format!("{} suffocated in a wall", victim),
            (Self::Lava, _) => format!("{} tried to swim in lava", victim),
            (Self::Fire, _) => format!("{} burned to death", victim),
            (Self::Starvation, _) => format!("{} starved to death", victim),
            _ => format!("{} died", victim),
        }
    }
}

/// Pure step helper for Vanilla Bedrock natural health regeneration.
/// Returns `true` when health was incremented.
#[inline]
pub(super) fn step_natural_regen(player: &mut Player, regen_ticks: &mut u32) -> bool {
    if !player.is_alive()
        || !matches!(player.gamemode, GameMode::Survival | GameMode::Adventure)
        || player.health >= player.max_health
        || player.hunger < VANILLA_REGEN_MIN_HUNGER
    {
        *regen_ticks = 0;
        return false;
    }
    *regen_ticks = regen_ticks.saturating_add(1);
    if *regen_ticks >= VANILLA_REGEN_INTERVAL_TICKS {
        *regen_ticks = 0;
        player.health = (player.health + VANILLA_REGEN_HEAL_AMOUNT).min(player.max_health);
        true
    } else {
        false
    }
}

impl<T: Transport> ServerEngine<T> {
    /// Handles PvP melee attack (`UseItemOnEntity` with `action_type == 1`).
    pub(super) fn handle_entity_attack(
        &mut self,
        attacker_addr: SocketAddr,
        target_eid: u64,
    ) -> io::Result<()> {
        let target_addr = self
            .players
            .iter()
            .find(|(_, s)| s.entity_id == target_eid && s.state == ProtocolState::InGame)
            .map(|(&a, _)| a);
        let Some(target_addr) = target_addr else {
            return Ok(());
        };
        if target_addr == attacker_addr {
            return Ok(());
        }
        let (attacker_pos, attacker_name, is_sprinting) = match self.players.get(&attacker_addr) {
            Some(s) => match &s.player {
                Some(p) => (p.position, p.identity.display_name.clone(), s.sprinting),
                None => return Ok(()),
            },
            None => return Ok(()),
        };
        let target_pos = match self
            .players
            .get(&target_addr)
            .and_then(|s| s.player.as_ref())
        {
            Some(p) => p.position,
            None => return Ok(()),
        };
        // Reach check (6.0 blocks max to prevent reach hacks)
        if attacker_pos.distance_sq(target_pos) > 36.0 {
            return Ok(());
        }

        let dx = target_pos.x - attacker_pos.x;
        let dz = target_pos.z - attacker_pos.z;
        let horiz_len = (dx * dx + dz * dz).sqrt().max(0.001);
        let kb_scale = if is_sprinting {
            KNOCKBACK_HORIZONTAL * 1.45
        } else {
            KNOCKBACK_HORIZONTAL
        };
        let kb = [
            (dx / horiz_len) * kb_scale,
            KNOCKBACK_VERTICAL,
            (dz / horiz_len) * kb_scale,
        ];

        self.apply_player_damage_with_cause(
            target_addr,
            BASE_ATTACK_DAMAGE,
            DamageCause::EntityAttack,
            Some((attacker_addr, attacker_name)),
            Some(kb),
        )
    }

    /// Applies damage of any `DamageCause` to a player, enforcing invulnerability ticks,
    /// cancellable `PlayerAttack` plugin events, hurt animation/sound, knockback, death broadcast,
    /// and respawn prompt.
    pub(super) fn apply_player_damage_with_cause(
        &mut self,
        target_addr: SocketAddr,
        damage: f32,
        cause: DamageCause,
        attacker: Option<(SocketAddr, String)>,
        knockback: Option<[f32; 3]>,
    ) -> io::Result<()> {
        if damage <= 0.0 || !damage.is_finite() {
            return Ok(());
        }
        let now_tick = self.scheduler.tick_count;
        let (target_eid, target_name, target_pos, comp) = match self.players.get(&target_addr) {
            Some(s) => {
                if !cause.bypasses_invulnerable() && now_tick < s.invulnerable_until_tick {
                    return Ok(());
                }
                let Some(p) = &s.player else {
                    return Ok(());
                };
                if !p.is_alive() {
                    return Ok(());
                }
                if !cause.bypasses_invulnerable()
                    && matches!(p.gamemode, GameMode::Creative | GameMode::Spectator)
                {
                    return Ok(());
                }
                (
                    s.entity_id,
                    p.identity.display_name.clone(),
                    p.position,
                    s.compression,
                )
            }
            None => return Ok(()),
        };

        if let Some((_, ref attacker_name)) = attacker {
            if self.plugins.dispatch(&ServerLifecycleEvent::PlayerAttack {
                attacker_name: attacker_name.clone(),
                target_name: target_name.clone(),
                damage_tenths: (damage * 10.0).round() as u32,
            }) == EventOutcome::Cancel
            {
                return Ok(());
            }
        }

        let (new_health, max_health, died) = match self.players.get_mut(&target_addr) {
            Some(s) => {
                s.invulnerable_until_tick = now_tick.saturating_add(HURT_COOLDOWN_TICKS);
                if let Some(p) = s.player.as_mut() {
                    p.health = (p.health - damage).max(0.0);
                    let died = p.health <= 0.0;
                    if died {
                        p.profile.deaths = p.profile.deaths.saturating_add(1);
                    }
                    (p.health, p.max_health, died)
                } else {
                    return Ok(());
                }
            }
            None => return Ok(()),
        };

        // Broadcast hurt animation + hurt sound to all players
        let mut broadcasts = vec![
            BedrockPacket::ActorEvent(ActorEventPacket {
                entity_runtime_id: target_eid,
                event_id: 2, // HurtAnimation
                data: 0,
            }),
            BedrockPacket::LevelSoundEvent(LevelSoundEventPacket {
                event_name: "hurt".to_string(),
                position: [target_pos.x, target_pos.y, target_pos.z],
                data: -1,
                actor_identifier: "minecraft:player".to_string(),
                is_baby_mob: false,
                is_global: false,
            }),
        ];
        if died {
            broadcasts.push(BedrockPacket::ActorEvent(ActorEventPacket {
                entity_runtime_id: target_eid,
                event_id: 3, // DeathAnimation
                data: 0,
            }));
        }
        self.broadcast_batch_to_all(broadcasts)?;

        // Send updated health + knockback + optional death/respawn screen to victim
        let mut victim_pkts = vec![BedrockPacket::UpdateAttributes(UpdateAttributesPacket {
            entity_runtime_id: target_eid,
            attributes: vec![EntityAttribute {
                name: "minecraft:health".to_string(),
                min: 0.0,
                max: max_health,
                value: new_health,
                default_min: 0.0,
                default_max: max_health,
                default_value: max_health,
            }],
            tick: now_tick,
        })];
        if let Some(vel) = knockback {
            victim_pkts.push(BedrockPacket::SetActorMotion(SetActorMotionPacket {
                entity_runtime_id: target_eid,
                velocity: vel,
                tick: now_tick,
            }));
        }
        if died {
            let spawn = self
                .players
                .get(&target_addr)
                .and_then(|s| s.player.as_ref())
                .map(|p| [p.spawn_point.x, p.spawn_point.y, p.spawn_point.z])
                .unwrap_or([0.0, 6.5, 0.0]);
            victim_pkts.push(BedrockPacket::Ui(UiPacket::Respawn(RespawnPacket {
                position: spawn,
                state: 0, // SearchingForSpawn -> prompts Respawn button
                entity_runtime_id: target_eid,
            })));
        }
        self.send_packets(target_addr, victim_pkts, comp)?;

        if died {
            // Drop all 36 inventory slots at death location unless keep-inventory=true
            if !self.config.keep_inventory {
                let mut dropped_stacks: Vec<ItemStack> = Vec::new();
                if let Some(p) = self
                    .players
                    .get_mut(&target_addr)
                    .and_then(|s| s.player.as_mut())
                {
                    for slot in 0..36 {
                        if let Some(st) = p.inventory.get(slot).cloned() {
                            if st.count > 0 && st.runtime_id != 0 {
                                dropped_stacks.push(st);
                                let _ = p.inventory.set_slot(slot, None);
                            }
                        }
                    }
                }
                if !dropped_stacks.is_empty() {
                    let mut drop_pkts = Vec::with_capacity(dropped_stacks.len());
                    let feet_pos = [target_pos.x, target_pos.y - 1.2, target_pos.z];
                    for st in dropped_stacks {
                        let eid = self.next_entity_id;
                        self.next_entity_id = self.next_entity_id.wrapping_add(1);
                        let vel = self.dropped_items.next_pop_velocity();
                        let (evicted, spawned) =
                            self.dropped_items
                                .spawn(eid, st.runtime_id, st.count, feet_pos, vel);
                        if let Some(old_eid) = evicted {
                            drop_pkts.push(BedrockPacket::RemoveEntity(RemoveEntityPacket {
                                entity_unique_id: old_eid as i64,
                            }));
                        }
                        drop_pkts.push(BedrockPacket::AddItemActor(AddItemActorPacket {
                            entity_unique_id: eid as i64,
                            entity_runtime_id: eid,
                            item: InventorySlotItem {
                                network_id: st.runtime_id as i16,
                                count: st.count as u16,
                                block_runtime_id: to_bedrock_network_hash(st.runtime_id) as u32,
                                stack_net_id: 0,
                            },
                            position: spawned.network_pos(),
                            velocity: vel,
                            from_fishing: false,
                        }));
                    }
                    if !drop_pkts.is_empty() {
                        let _ = self.broadcast_batch_to_all(drop_pkts);
                    }
                    let _ = self.send_packets(
                        target_addr,
                        vec![BedrockPacket::InventoryContent(
                            InventoryContentPacket::empty(0, 36),
                        )],
                        comp,
                    );
                }
            }
            let killer_name = if let Some((attacker_addr, name)) = attacker {
                if let Some(a) = self
                    .players
                    .get_mut(&attacker_addr)
                    .and_then(|s| s.player.as_mut())
                {
                    a.profile.kills = a.profile.kills.saturating_add(1);
                }
                Some(name)
            } else {
                None
            };
            let death_msg = cause.death_message(&target_name, killer_name.as_deref());
            let _ = self.broadcast_to_all(BedrockPacket::Text(TextPacket {
                text_type: TextType::System,
                needs_translation: false,
                source_name: String::new(),
                message: death_msg,
                xuid: String::new(),
            }));
            self.plugins.dispatch(&ServerLifecycleEvent::PlayerDeath {
                player_name: target_name,
                killer_name,
            });
        }
        Ok(())
    }

    /// Handles client-side Respawn button press (`state == 2`) by restoring health/hunger
    /// and teleporting the player back to their spawn point.
    pub(super) fn handle_respawn(
        &mut self,
        addr: SocketAddr,
        resp: RespawnPacket,
    ) -> io::Result<()> {
        if resp.state != 2 {
            return Ok(());
        }
        let now_tick = self.scheduler.tick_count;
        let (eid, spawn, comp, pname) = match self.players.get_mut(&addr) {
            Some(s) => {
                s.fall_start_y = None;
                s.air_supply = 300;
                s.underwater = false;
                s.drown_tick = 0;
                s.regen_ticks = 0;
                s.fire_ticks = 0;
                s.starve_ticks = 0;
                s.exhaustion = 0.0;
                s.invulnerable_until_tick = now_tick.saturating_add(40);
                if let Some(p) = s.player.as_mut() {
                    p.health = p.max_health;
                    p.hunger = 20;
                    p.saturation = 5.0;
                    p.position = p.spawn_point;
                    (
                        s.entity_id,
                        p.spawn_point,
                        s.compression,
                        p.identity.display_name.clone(),
                    )
                } else {
                    return Ok(());
                }
            }
            None => return Ok(()),
        };
        self.send_packets(
            addr,
            vec![
                BedrockPacket::Ui(UiPacket::Respawn(RespawnPacket {
                    position: [spawn.x, spawn.y, spawn.z],
                    state: 1, // ReadyToSpawn
                    entity_runtime_id: eid,
                })),
                BedrockPacket::MovePlayer(MovePlayerPacket {
                    runtime_entity_id: eid,
                    position: [spawn.x, spawn.y, spawn.z],
                    pitch: 0.0,
                    yaw: 0.0,
                    head_yaw: 0.0,
                    mode: 2, // Teleport
                    on_ground: false,
                    tick: now_tick,
                }),
                BedrockPacket::UpdateAttributes(UpdateAttributesPacket {
                    entity_runtime_id: eid,
                    attributes: vec![
                        EntityAttribute {
                            name: "minecraft:health".to_string(),
                            min: 0.0,
                            max: 20.0,
                            value: 20.0,
                            default_min: 0.0,
                            default_max: 20.0,
                            default_value: 20.0,
                        },
                        EntityAttribute {
                            name: "minecraft:player.hunger".to_string(),
                            min: 0.0,
                            max: 20.0,
                            value: 20.0,
                            default_min: 0.0,
                            default_max: 20.0,
                            default_value: 20.0,
                        },
                    ],
                    tick: now_tick,
                }),
            ],
            comp,
        )?;
        self.plugins
            .dispatch(&ServerLifecycleEvent::PlayerRespawn { player_name: pname });
        Ok(())
    }

    /// Evaluates environmental damage for an online player:
    /// Void (`y < -64`), Fall (> 3.25 blocks), Suffocation (head in solid block),
    /// Fire/Burn (`fire_ticks`), and Starvation (`hunger == 0`).
    pub(super) fn tick_fall_and_void_damage(&mut self, addr: SocketAddr) -> io::Result<()> {
        let (pos, is_alive, is_survival, hunger) =
            match self.players.get(&addr).and_then(|s| s.player.as_ref()) {
                Some(p) => (
                    p.position,
                    p.is_alive(),
                    matches!(p.gamemode, GameMode::Survival | GameMode::Adventure),
                    p.hunger,
                ),
                None => return Ok(()),
            };
        if !is_alive {
            if let Some(s) = self.players.get_mut(&addr) {
                s.fall_start_y = None;
                s.fire_ticks = 0;
            }
            return Ok(());
        }

        // Void damage below Y = -64 (applies even in Creative, matching Vanilla)
        if pos.y < -64.0 {
            return self.apply_player_damage_with_cause(addr, 4.0, DamageCause::Void, None, None);
        }

        if !is_survival {
            if let Some(s) = self.players.get_mut(&addr) {
                s.fall_start_y = None;
                s.fire_ticks = 0;
                s.starve_ticks = 0;
            }
            return Ok(());
        }

        let feet_y = pos.y - 1.62;
        let by = (feet_y - 0.05).floor() as i32;
        let feet_by = feet_y.floor() as i32;
        let head_bx = pos.x.floor() as i32;
        let head_by = pos.y.floor() as i32;
        let head_bz = pos.z.floor() as i32;

        let mut on_solid = false;
        let mut in_water = false;
        for dx in [-0.29f32, 0.29f32] {
            for dz in [-0.29f32, 0.29f32] {
                let bx = (pos.x + dx).floor() as i32;
                let bz = (pos.z + dz).floor() as i32;
                let below = self.world_get_block(bx, by, bz);
                if below == BLOCK_WATER || self.world_get_block(bx, feet_by, bz) == BLOCK_WATER {
                    in_water = true;
                }
                if below != BLOCK_AIR && below != BLOCK_WATER {
                    on_solid = true;
                }
            }
        }

        // Suffocation check: head inside a solid opaque block (excluding air/water)
        let head_block = self.world_get_block(head_bx, head_by, head_bz);
        let suffocating = head_block != BLOCK_AIR && head_block != BLOCK_WATER;

        let mut fall_damage = 0.0f32;
        let mut fire_damage = 0.0f32;
        let mut starve_damage = 0.0f32;
        let is_raining = matches!(self.weather, WeatherKind::Rain | WeatherKind::Thunder);
        if let Some(s) = self.players.get_mut(&addr) {
            if in_water || is_raining {
                s.fire_ticks = 0;
            } else if s.fire_ticks > 0 {
                s.fire_ticks -= 1;
                if s.fire_ticks.is_multiple_of(20) {
                    fire_damage = 1.0;
                }
            }

            if hunger == 0 {
                s.starve_ticks = s.starve_ticks.saturating_add(1);
                if s.starve_ticks >= VANILLA_STARVE_INTERVAL_TICKS {
                    s.starve_ticks = 0;
                    starve_damage = 1.0;
                }
            } else {
                s.starve_ticks = 0;
            }

            if in_water {
                s.fall_start_y = None;
            } else if on_solid {
                if let Some(start_y) = s.fall_start_y.take() {
                    let dist = start_y - feet_y;
                    if dist > 3.25 {
                        fall_damage = (dist - 3.0).floor().max(1.0);
                    }
                }
            } else {
                match s.fall_start_y {
                    Some(prev) if feet_y > prev => s.fall_start_y = Some(feet_y),
                    None => s.fall_start_y = Some(feet_y),
                    _ => {}
                }
            }
        }
        if fall_damage > 0.0 {
            self.apply_player_damage_with_cause(addr, fall_damage, DamageCause::Fall, None, None)?;
        }
        if suffocating {
            self.apply_player_damage_with_cause(addr, 1.0, DamageCause::Suffocation, None, None)?;
        }
        if fire_damage > 0.0 {
            self.apply_player_damage_with_cause(addr, fire_damage, DamageCause::Fire, None, None)?;
        }
        if starve_damage > 0.0 {
            self.apply_player_damage_with_cause(
                addr,
                starve_damage,
                DamageCause::Starvation,
                None,
                None,
            )?;
        }
        Ok(())
    }

    /// Applies exhaustion to an online player and syncs `minecraft:player.hunger` if changed.
    pub(super) fn add_player_exhaustion(
        &mut self,
        addr: SocketAddr,
        amount: f32,
    ) -> io::Result<()> {
        let now_tick = self.scheduler.tick_count;
        let synced = match self.players.get_mut(&addr) {
            Some(s) => {
                let comp = s.compression;
                let eid = s.entity_id;
                let exh = &mut s.exhaustion;
                if let Some(p) = s.player.as_mut() {
                    if step_exhaustion(p, exh, amount) {
                        Some((comp, eid, p.hunger as f32))
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            None => None,
        };
        if let Some((comp, eid, hunger)) = synced {
            self.send_packets(
                addr,
                vec![BedrockPacket::UpdateAttributes(UpdateAttributesPacket {
                    entity_runtime_id: eid,
                    attributes: vec![EntityAttribute {
                        name: "minecraft:player.hunger".to_string(),
                        min: 0.0,
                        max: 20.0,
                        value: hunger,
                        default_min: 0.0,
                        default_max: 20.0,
                        default_value: 20.0,
                    }],
                    tick: now_tick,
                })],
                comp,
            )?;
        }
        Ok(())
    }

    /// Ticks Vanilla Bedrock natural health regeneration (+1.0 HP every 80 ticks when hunger >= 18).
    pub(super) fn tick_natural_regen(&mut self, addr: SocketAddr) -> io::Result<()> {
        let now_tick = self.scheduler.tick_count;
        let healed_info = match self.players.get_mut(&addr) {
            Some(s) => {
                let comp = s.compression;
                let eid = s.entity_id;
                let ticks = &mut s.regen_ticks;
                let exh = &mut s.exhaustion;
                if let Some(p) = s.player.as_mut() {
                    if step_natural_regen(p, ticks) {
                        let hunger_changed = step_exhaustion(p, exh, 6.0);
                        Some((
                            comp,
                            eid,
                            p.health,
                            p.max_health,
                            hunger_changed,
                            p.hunger as f32,
                        ))
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            None => None,
        };
        if let Some((comp, eid, health, max_health, hunger_changed, hunger)) = healed_info {
            let mut attrs = vec![EntityAttribute {
                name: "minecraft:health".to_string(),
                min: 0.0,
                max: max_health,
                value: health,
                default_min: 0.0,
                default_max: max_health,
                default_value: max_health,
            }];
            if hunger_changed {
                attrs.push(EntityAttribute {
                    name: "minecraft:player.hunger".to_string(),
                    min: 0.0,
                    max: 20.0,
                    value: hunger,
                    default_min: 0.0,
                    default_max: 20.0,
                    default_value: 20.0,
                });
            }
            self.send_packets(
                addr,
                vec![BedrockPacket::UpdateAttributes(UpdateAttributesPacket {
                    entity_runtime_id: eid,
                    attributes: attrs,
                    tick: now_tick,
                })],
                comp,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_player(health: f32, hunger: u8) -> Player {
        let mut p = Player::new(
            1,
            PlayerIdentity {
                display_name: "RegenTester".to_string(),
                uuid: "00000000-0000-0000-0000-000000000002".to_string(),
                xuid: "12345".to_string(),
                identity_public_key: None,
            },
            PlayerVec3::new(0.0, 6.5, 0.0),
            GameMode::Survival,
        );
        p.health = health;
        p.hunger = hunger;
        p
    }

    #[test]
    fn vanilla_bedrock_regen_heals_half_heart_every_80_ticks_when_hunger_at_least_18() {
        let mut p = test_player(16.0, 18);
        let mut ticks = 0u32;

        for _ in 0..79 {
            assert!(!step_natural_regen(&mut p, &mut ticks));
        }
        assert_eq!(p.health, 16.0);
        assert!(step_natural_regen(&mut p, &mut ticks));
        assert_eq!(p.health, 17.0);
        assert_eq!(ticks, 0);

        // Low hunger (< 18) stops natural regeneration
        p.hunger = 17;
        for _ in 0..160 {
            assert!(!step_natural_regen(&mut p, &mut ticks));
        }
        assert_eq!(p.health, 17.0);

        // Dead player never regenerates
        p.hunger = 20;
        p.health = 0.0;
        for _ in 0..160 {
            assert!(!step_natural_regen(&mut p, &mut ticks));
        }
        assert_eq!(p.health, 0.0);
    }

    #[test]
    fn vanilla_exhaustion_drains_saturation_before_hunger() {
        let mut p = test_player(20.0, 20);
        p.saturation = 1.0;
        let mut exh = 0.0f32;

        // First 4.0 exhaustion drains saturation (1.0 -> 0.0), hunger unchanged
        assert!(!step_exhaustion(&mut p, &mut exh, 4.0));
        assert_eq!(p.saturation, 0.0);
        assert_eq!(p.hunger, 20);

        // Next 4.0 exhaustion drains hunger (20 -> 19)
        assert!(step_exhaustion(&mut p, &mut exh, 4.0));
        assert_eq!(p.hunger, 19);
    }
}
