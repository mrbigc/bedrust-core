use std::net::SocketAddr;

/// Default item entity despawn time: 5 minutes at 20 TPS (6,000 ticks).
pub const DEFAULT_ITEM_DESPAWN_TICKS: u32 = 6000;
/// Short delay after dropping so the player sees the item pop and fall before picking it up.
pub const DEFAULT_PICKUP_DELAY_TICKS: u32 = 10;
/// Longer pickup delay for player-thrown items (2 seconds at 20 TPS).
pub const THROWN_PICKUP_DELAY_TICKS: u32 = 40;
/// Throw speed in blocks per tick.
pub const ITEM_THROW_SPEED: f32 = 0.3;
/// Maximum pickup radius in blocks.
pub const ITEM_PICKUP_RADIUS: f32 = 1.75;
/// Maximum merge radius for identical stacked item entities (2.5 blocks).
pub const ITEM_MERGE_RADIUS: f32 = 2.5;
/// Item entity AABB width in blocks.
pub const ITEM_WIDTH: f32 = 0.25;
/// Item entity AABB height in blocks.
pub const ITEM_HEIGHT: f32 = 0.25;
/// Vertical offset from feet (`pos[1]`) to the network entity center sent in Bedrock packets.
pub const ITEM_NETWORK_OFFSET_Y: f32 = ITEM_HEIGHT * 0.5;
/// Per-tick downward gravity acceleration.
pub const ITEM_GRAVITY: f32 = 0.04;
/// Per-tick air drag multiplier.
pub const ITEM_DRAG: f32 = 0.98;
/// Default block slipperiness factor.
pub const DEFAULT_BLOCK_FRICTION: f32 = 0.6;
/// Despawn threshold when an item falls into the void below the world.
pub const ITEM_VOID_DESPAWN_Y: f32 = -128.0;

#[derive(Debug, Clone, PartialEq)]
pub struct DroppedItem {
    pub entity_id: u64,
    pub item_id: u32,
    pub count: u8,
    /// Feet (bottom-center) position of the `0.25 x 0.25 x 0.25` item AABB.
    pub pos: [f32; 3],
    pub vel: [f32; 3],
    pub on_ground: bool,
    pub pickup_delay_ticks: u32,
    pub despawn_ticks: u32,
    last_sent: Option<([f32; 3], bool)>,
}

impl DroppedItem {
    /// Returns the network position sent in `AddItemActor` / `MoveActorAbsolute` packets
    /// (`feet_y + ITEM_NETWORK_OFFSET_Y`).
    pub fn network_pos(&self) -> [f32; 3] {
        [
            self.pos[0],
            self.pos[1] + ITEM_NETWORK_OFFSET_Y,
            self.pos[2],
        ]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DroppedItemEvent {
    Moved {
        entity_id: u64,
        /// Network position (`feet_y + ITEM_NETWORK_OFFSET_Y`) ready for Bedrock movement packets.
        pos: [f32; 3],
        vel: [f32; 3],
        on_ground: bool,
    },
    Merged {
        removed_entity_id: u64,
        kept_entity_id: u64,
        item_id: u32,
        new_count: u8,
        /// Network position (`feet_y + ITEM_NETWORK_OFFSET_Y`) ready for `AddItemActor`.
        pos: [f32; 3],
        vel: [f32; 3],
    },
    PickedUp {
        entity_id: u64,
        taker_addr: SocketAddr,
        taker_entity_id: u64,
        item_id: u32,
        count: u8,
    },
    Despawned {
        entity_id: u64,
    },
}

/// Sweeps an axis-aligned bounding box `[min, max]` along `axis` (`0=X, 1=Y, 2=Z`) by `delta`
/// against all solid full-cube blocks in the swept range.
fn sweep_aabb(
    min: [f32; 3],
    max: [f32; 3],
    axis: usize,
    delta: f32,
    is_solid_fn: &mut impl FnMut(i32, i32, i32) -> bool,
) -> f32 {
    if delta == 0.0 {
        return 0.0;
    }
    let mut swept_min = min;
    let mut swept_max = max;
    if delta < 0.0 {
        swept_min[axis] += delta;
    } else {
        swept_max[axis] += delta;
    }

    let from_x = (swept_min[0] - 0.5).floor() as i32;
    let from_y = (swept_min[1] - 0.5).floor() as i32;
    let from_z = (swept_min[2] - 0.5).floor() as i32;
    let to_x = (swept_max[0] + 0.5).floor() as i32;
    let to_y = (swept_max[1] + 0.5).floor() as i32;
    let to_z = (swept_max[2] + 0.5).floor() as i32;

    let mut allowed = delta;
    for bx in from_x..=to_x {
        for by in from_y..=to_y {
            for bz in from_z..=to_z {
                if !is_solid_fn(bx, by, bz) {
                    continue;
                }
                let bmin = [bx as f32, by as f32, bz as f32];
                let bmax = [bmin[0] + 1.0, bmin[1] + 1.0, bmin[2] + 1.0];
                let overlaps = (0..3)
                    .filter(|&other| other != axis)
                    .all(|other| min[other] < bmax[other] && max[other] > bmin[other]);
                if !overlaps {
                    continue;
                }
                if delta > 0.0 && bmin[axis] >= max[axis] {
                    allowed = allowed.min(bmin[axis] - max[axis]);
                } else if delta < 0.0 && bmax[axis] <= min[axis] {
                    allowed = allowed.max(bmax[axis] - min[axis]);
                }
            }
        }
    }
    allowed
}

/// Checks whether any solid block directly supports the item's `0.25 x 0.25` footprint.
fn has_solid_support(pos: [f32; 3], is_solid_fn: &mut impl FnMut(i32, i32, i32) -> bool) -> bool {
    let half = ITEM_WIDTH * 0.5;
    let by = (pos[1] - 0.01).floor() as i32;
    let min_x = (pos[0] - half).floor() as i32;
    let max_x = (pos[0] + half - 1e-5).floor() as i32;
    let min_z = (pos[2] - half).floor() as i32;
    let max_z = (pos[2] + half - 1e-5).floor() as i32;
    for bx in min_x..=max_x {
        for bz in min_z..=max_z {
            if is_solid_fn(bx, by, bz) {
                return true;
            }
        }
    }
    false
}

/// Advances a single item's position and velocity by one 20 TPS tick using swept 3D AABB
/// collision (Y -> X -> Z), Vanilla Bedrock gravity (`0.04`), and crisp ground friction
/// (no artificial bounce, so items land solidly instead of sliding like on ice).
fn step_item_physics(
    pos: &mut [f32; 3],
    vel: &mut [f32; 3],
    is_solid_fn: &mut impl FnMut(i32, i32, i32) -> bool,
) -> bool {
    vel[1] = (vel[1] - ITEM_GRAVITY).max(-3.92);

    let half = ITEM_WIDTH * 0.5;
    let mut on_ground = false;
    for axis in [1usize, 0, 2] {
        let min = [pos[0] - half, pos[1], pos[2] - half];
        let max = [pos[0] + half, pos[1] + ITEM_HEIGHT, pos[2] + half];
        let moved = sweep_aabb(min, max, axis, vel[axis], is_solid_fn);
        if moved != vel[axis] {
            if axis == 1 && vel[axis] < 0.0 {
                on_ground = true;
            }
            vel[axis] = 0.0;
        }
        pos[axis] += moved;
    }

    if on_ground {
        // Vanilla Bedrock ground friction: 0.6 * 0.98 = 0.588 per tick -> crisp natural stop.
        let ground_friction = DEFAULT_BLOCK_FRICTION * ITEM_DRAG;
        vel[0] *= ground_friction;
        vel[2] *= ground_friction;
        if vel[0].abs() < 4e-3 {
            vel[0] = 0.0;
        }
        if vel[2].abs() < 4e-3 {
            vel[2] = 0.0;
        }
    } else {
        vel[0] *= ITEM_DRAG;
        vel[1] *= ITEM_DRAG;
        vel[2] *= ITEM_DRAG;
    }
    on_ground
}

/// Bounded manager for world item entities with swept 3D AABB physics, wall/floor/ceiling
/// collision, stack merging, pickup delay, and despawn timers.
pub struct DroppedItemManager {
    items: Vec<DroppedItem>,
    max_items: usize,
    despawn_ticks: u32,
    pop_seq: u64,
}

impl DroppedItemManager {
    pub fn new(max_items: usize, despawn_ticks: u32) -> Self {
        Self {
            items: Vec::new(),
            max_items: max_items.max(1),
            despawn_ticks: despawn_ticks.max(1),
            pop_seq: 0x9E37_79B9_7F4A_7C15,
        }
    }

    fn next_unit_f32(&mut self) -> f32 {
        self.pop_seq = self
            .pop_seq
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.pop_seq >> 32) & 0xFFFF) as f32 / 65535.0
    }

    /// Generates a deterministic pop velocity `[vx, 0.2, vz]`.
    pub fn next_pop_velocity(&mut self) -> [f32; 3] {
        let vx = (self.next_unit_f32() - 0.5) * 0.2;
        let vz = (self.next_unit_f32() - 0.5) * 0.2;
        [vx, 0.2, vz]
    }

    /// Generates a deterministic feet spawn position and pop velocity for a broken block at
    /// `(bx, by, bz)`.
    pub fn next_block_drop_spawn(&mut self, bx: i32, by: i32, bz: i32) -> ([f32; 3], [f32; 3]) {
        let jx = (self.next_unit_f32() - 0.5) * 0.3;
        let jy = (self.next_unit_f32() - 0.5) * 0.2;
        let jz = (self.next_unit_f32() - 0.5) * 0.3;
        let pos = [
            bx as f32 + 0.5 + jx,
            by as f32 + 0.5 + jy - ITEM_NETWORK_OFFSET_Y,
            bz as f32 + 0.5 + jz,
        ];
        let vel = self.next_pop_velocity();
        (pos, vel)
    }

    /// Computes a forward throw velocity from player `(pitch_deg, yaw_deg)`.
    pub fn next_throw_velocity(&mut self, pitch_deg: f32, yaw_deg: f32) -> [f32; 3] {
        let pitch = pitch_deg.to_radians();
        let yaw = yaw_deg.to_radians();
        let angle = self.next_unit_f32() * std::f32::consts::TAU;
        let wobble = self.next_unit_f32() * 0.02;
        let dy_jitter = (self.next_unit_f32() - self.next_unit_f32()) * 0.1;
        [
            -yaw.sin() * pitch.cos() * ITEM_THROW_SPEED + angle.cos() * wobble,
            -pitch.sin() * ITEM_THROW_SPEED + 0.1 + dy_jitter,
            yaw.cos() * pitch.cos() * ITEM_THROW_SPEED + angle.sin() * wobble,
        ]
    }

    /// Spawns a dropped item entity using its feet position `pos`.
    /// If at capacity, evicts the oldest item first (returning its ID).
    pub fn spawn(
        &mut self,
        entity_id: u64,
        item_id: u32,
        count: u8,
        pos: [f32; 3],
        vel: [f32; 3],
    ) -> (Option<u64>, &DroppedItem) {
        self.spawn_with_delay(
            entity_id,
            item_id,
            count,
            pos,
            vel,
            DEFAULT_PICKUP_DELAY_TICKS,
        )
    }

    /// Spawns a dropped item entity with a custom pickup delay (e.g. `THROWN_PICKUP_DELAY_TICKS`).
    pub fn spawn_with_delay(
        &mut self,
        entity_id: u64,
        item_id: u32,
        count: u8,
        pos: [f32; 3],
        vel: [f32; 3],
        pickup_delay_ticks: u32,
    ) -> (Option<u64>, &DroppedItem) {
        let evicted = if self.items.len() >= self.max_items {
            Some(self.items.remove(0).entity_id)
        } else {
            None
        };
        let item = DroppedItem {
            entity_id,
            item_id,
            count: count.max(1),
            pos,
            vel,
            on_ground: false,
            pickup_delay_ticks,
            despawn_ticks: self.despawn_ticks,
            last_sent: None,
        };
        self.items.push(item);
        (evicted, self.items.last().expect("item just pushed"))
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Advances all dropped items by one 20 TPS tick:
    /// - Swept 3D AABB gravity (`-0.04`), air drag (`0.98`), ground friction (`0.588`), bounce
    /// - Wakes resting items immediately when supporting blocks are broken
    /// - Emits `Moved` events with network center positions (`feet_y + 0.125`)
    /// - Merges adjacent identical item stacks
    /// - Checks player pickups and despawn timers
    pub fn tick(
        &mut self,
        players: &[(SocketAddr, u64, [f32; 3])],
        mut is_solid_fn: impl FnMut(i32, i32, i32) -> bool,
    ) -> Vec<DroppedItemEvent> {
        let mut events = Vec::new();
        let mut idx = 0;
        let pickup_r2 = ITEM_PICKUP_RADIUS * ITEM_PICKUP_RADIUS;

        while idx < self.items.len() {
            let item = &mut self.items[idx];

            // Resting items stay asleep while supported; wake immediately if the floor breaks.
            let vel_sq =
                item.vel[0] * item.vel[0] + item.vel[1] * item.vel[1] + item.vel[2] * item.vel[2];
            let asleep =
                item.on_ground && vel_sq < 1e-6 && has_solid_support(item.pos, &mut is_solid_fn);
            if !asleep {
                item.on_ground = step_item_physics(&mut item.pos, &mut item.vel, &mut is_solid_fn);
            }

            if item.pickup_delay_ticks > 0 {
                item.pickup_delay_ticks -= 1;
            }

            // Despawn timer or void fall
            if item.despawn_ticks <= 1 || item.pos[1] < ITEM_VOID_DESPAWN_Y {
                let removed = self.items.remove(idx);
                events.push(DroppedItemEvent::Despawned {
                    entity_id: removed.entity_id,
                });
                continue;
            }
            item.despawn_ticks -= 1;

            // Player pickup check (feet-to-feet distance within pickup reach)
            if item.pickup_delay_ticks == 0 {
                let mut picked_by = None;
                for &(addr, eid, ppos) in players {
                    let dx = ppos[0] - item.pos[0];
                    let dy = ppos[1] - item.pos[1];
                    let dz = ppos[2] - item.pos[2];
                    if dx * dx + dy * dy + dz * dz <= pickup_r2 {
                        picked_by = Some((addr, eid));
                        break;
                    }
                }
                if let Some((taker_addr, taker_entity_id)) = picked_by {
                    let removed = self.items.remove(idx);
                    events.push(DroppedItemEvent::PickedUp {
                        entity_id: removed.entity_id,
                        taker_addr,
                        taker_entity_id,
                        item_id: removed.item_id,
                        count: removed.count,
                    });
                    continue;
                }
            }

            // Emit Moved whenever network position or on_ground changed since last sent update
            let net_pos = item.network_pos();
            let current = (net_pos, item.on_ground);
            let should_send = match item.last_sent {
                None => true,
                Some((prev_pos, prev_ground)) => {
                    let moved_sq = (net_pos[0] - prev_pos[0]).powi(2)
                        + (net_pos[1] - prev_pos[1]).powi(2)
                        + (net_pos[2] - prev_pos[2]).powi(2);
                    moved_sq > 1e-6 || item.on_ground != prev_ground
                }
            };
            if should_send {
                item.last_sent = Some(current);
                events.push(DroppedItemEvent::Moved {
                    entity_id: item.entity_id,
                    pos: net_pos,
                    vel: item.vel,
                    on_ground: item.on_ground,
                });
            }

            idx += 1;
        }

        // Merge nearby identical stacks: older items merge INTO the most recently spawned item
        // (keeps the newest dropped item's position and entity ID).
        let merge_r2 = ITEM_MERGE_RADIUS * ITEM_MERGE_RADIUS;
        let mut newest = self.items.len();
        while newest > 1 {
            newest -= 1;
            let mut older = 0;
            while older < newest {
                let same_type = self.items[newest].item_id == self.items[older].item_id;
                let space = 64u8.saturating_sub(self.items[newest].count);
                if same_type && space >= self.items[older].count {
                    let dx = self.items[newest].pos[0] - self.items[older].pos[0];
                    let dy = self.items[newest].pos[1] - self.items[older].pos[1];
                    let dz = self.items[newest].pos[2] - self.items[older].pos[2];
                    if dx * dx + dy * dy + dz * dz <= merge_r2 {
                        let removed = self.items.remove(older);
                        newest -= 1;
                        self.items[newest].last_sent = None;
                        self.items[newest].count =
                            self.items[newest].count.saturating_add(removed.count);
                        events.push(DroppedItemEvent::Merged {
                            removed_entity_id: removed.entity_id,
                            kept_entity_id: self.items[newest].entity_id,
                            item_id: self.items[newest].item_id,
                            new_count: self.items[newest].count,
                            pos: self.items[newest].network_pos(),
                            vel: self.items[newest].vel,
                        });
                        continue;
                    }
                }
                older += 1;
            }
        }

        events
    }

    #[cfg(test)]
    pub fn active_items(&self) -> &[DroppedItem] {
        &self.items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_item_falls_with_gravity_lands_and_is_collected() {
        let mut mgr = DroppedItemManager::new(32, 100);
        let addr: SocketAddr = "127.0.0.1:50000".parse().unwrap();
        let (evicted, _) = mgr.spawn(10, 3, 1, [0.5, 6.5, 0.5], [0.05, 0.2, 0.0]);
        assert_eq!(evicted, None);

        // Floor is solid at y <= 4 (Flat grass top = 5.0, network Y = 5.125)
        let mut saw_moved = false;
        for _ in 0..9 {
            let ev = mgr.tick(&[], |_, y, _| y <= 4);
            if ev
                .iter()
                .any(|e| matches!(e, DroppedItemEvent::Moved { .. }))
            {
                saw_moved = true;
            }
        }
        assert!(saw_moved);

        // Let it finish landing and pass pickup delay, then player collects it
        for _ in 0..40 {
            let _ = mgr.tick(&[], |_, y, _| y <= 4);
        }
        assert!(mgr.active_items()[0].on_ground);
        assert!((mgr.active_items()[0].pos[1] - 5.0).abs() < 1e-4);
        assert!((mgr.active_items()[0].network_pos()[1] - 5.125).abs() < 1e-4);

        let ev = mgr.tick(&[(addr, 1, [0.5, 5.0, 0.5])], |_, y, _| y <= 4);
        assert!(ev.iter().any(|e| matches!(
            e,
            DroppedItemEvent::PickedUp {
                entity_id: 10,
                item_id: 3,
                count: 1,
                ..
            }
        )));
        assert!(mgr.active_items().is_empty());
    }

    #[test]
    fn identical_nearby_items_merge_and_despawn_timer_works() {
        let mut mgr = DroppedItemManager::new(32, 3);
        mgr.spawn(20, 3, 1, [0.5, 5.0, 0.5], [0.0, 0.0, 0.0]);
        mgr.spawn(21, 3, 2, [0.6, 5.0, 0.5], [0.0, 0.0, 0.0]);

        let ev1 = mgr.tick(&[], |_, y, _| y <= 4);
        assert!(ev1.iter().any(|e| matches!(
            e,
            DroppedItemEvent::Merged {
                removed_entity_id: 20,
                kept_entity_id: 21,
                new_count: 3,
                ..
            }
        )));
        assert_eq!(mgr.active_items().len(), 1);
        assert_eq!(mgr.active_items()[0].count, 3);

        let _ = mgr.tick(&[], |_, y, _| y <= 4);
        let ev3 = mgr.tick(&[], |_, y, _| y <= 4);
        assert!(ev3
            .iter()
            .any(|e| matches!(e, DroppedItemEvent::Despawned { entity_id: 21 })));
        assert!(mgr.active_items().is_empty());
    }

    #[test]
    fn dropped_item_falls_through_air_when_floor_is_broken() {
        let mut mgr = DroppedItemManager::new(32, 200);
        mgr.spawn(30, 3, 1, [0.5, 5.0, 0.5], [0.0, 0.0, 0.0]);
        // Settle on y = 4 (top = 5.0)
        for _ in 0..5 {
            let _ = mgr.tick(&[], |_, y, _| y <= 4);
        }
        assert!(mgr.active_items()[0].on_ground);
        assert!((mgr.active_items()[0].pos[1] - 5.0).abs() < 1e-4);

        // Resting item should stay asleep and emit no Moved events while floor is intact
        let quiet = mgr.tick(&[], |_, y, _| y <= 4);
        assert!(quiet.is_empty());

        // Now dig blocks y = 4, 3, 2 so solid floor is only at y <= 1 (top = 2.0)
        let mut saw_fall_move = false;
        for _ in 0..60 {
            let ev = mgr.tick(&[], |_, y, _| y <= 1);
            if ev
                .iter()
                .any(|e| matches!(e, DroppedItemEvent::Moved { .. }))
            {
                saw_fall_move = true;
            }
        }
        assert!(saw_fall_move);
        assert!(mgr.active_items()[0].on_ground);
        assert!((mgr.active_items()[0].pos[1] - 2.0).abs() < 1e-4);
        assert!((mgr.active_items()[0].network_pos()[1] - 2.125).abs() < 1e-4);
    }

    #[test]
    fn fast_falling_item_does_not_tunnel_through_thin_floor() {
        let mut mgr = DroppedItemManager::new(32, 200);
        mgr.spawn(40, 3, 1, [0.5, 50.0, 0.5], [0.0, 0.0, 0.0]);
        // Single 1-block thick floor only at y == 4 (top = 5.0)
        for _ in 0..120 {
            let _ = mgr.tick(&[], |_, y, _| y == 4);
        }
        assert!(mgr.active_items()[0].on_ground);
        assert!((mgr.active_items()[0].pos[1] - 5.0).abs() < 1e-4);
    }

    #[test]
    fn item_falling_into_void_despawns() {
        let mut mgr = DroppedItemManager::new(32, 6000);
        mgr.spawn(50, 3, 1, [0.5, 4.0, 0.5], [0.0, 0.0, 0.0]);
        let mut despawned = false;
        for _ in 0..200 {
            let ev = mgr.tick(&[], |_, _, _| false);
            if ev
                .iter()
                .any(|e| matches!(e, DroppedItemEvent::Despawned { entity_id: 50 }))
            {
                despawned = true;
                break;
            }
        }
        assert!(despawned);
        assert!(mgr.active_items().is_empty());
    }

    #[test]
    fn merges_older_dropped_item_into_newest_item() {
        let mut mgr = DroppedItemManager::new(32, 6000);
        // Older item at x = 0.0, newer (latest mined) item at x = 1.0
        mgr.spawn(100, 3, 1, [0.0, 5.0, 0.5], [0.0, 0.0, 0.0]);
        mgr.spawn(101, 3, 1, [1.0, 5.0, 0.5], [0.0, 0.0, 0.0]);
        let ev = mgr.tick(&[], |_, y, _| y <= 4);
        assert!(ev.iter().any(|e| matches!(
            e,
            DroppedItemEvent::Merged {
                removed_entity_id: 100,
                kept_entity_id: 101,
                new_count: 2,
                ..
            }
        )));
        assert_eq!(mgr.active_items().len(), 1);
        assert_eq!(mgr.active_items()[0].entity_id, 101);
        assert_eq!(mgr.active_items()[0].count, 2);
        assert!((mgr.active_items()[0].pos[0] - 1.0).abs() < 1e-4);
    }
}
