pub mod ai;
pub mod pathfinding;

use std::collections::HashMap;
use std::fmt;

pub use ai::{AiDecision, AiGoal, MobBrain};
pub use pathfinding::{find_path, GridPos};

pub type EntityId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityKind {
    Zombie,
    Skeleton,
    Cow,
    Arrow,
    ItemDrop,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    pub fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    pub fn distance_sq(self, other: Self) -> f32 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        let dz = self.z - other.z;
        dx * dx + dy * dy + dz * dz
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub half_width: f32,
    pub height: f32,
}

impl Aabb {
    pub fn intersects(&self, pos_a: Vec3, other: &Aabb, pos_b: Vec3) -> bool {
        (pos_a.x - pos_b.x).abs() <= (self.half_width + other.half_width)
            && (pos_a.z - pos_b.z).abs() <= (self.half_width + other.half_width)
            && pos_a.y <= pos_b.y + other.height
            && pos_b.y <= pos_a.y + self.height
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntityError {
    WorldEntityLimitReached { max: usize },
}

impl fmt::Display for EntityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WorldEntityLimitReached { max } => {
                write!(f, "entity world capacity reached (max={})", max)
            }
        }
    }
}

impl std::error::Error for EntityError {}

#[derive(Debug, Clone)]
pub struct Entity {
    pub id: EntityId,
    pub kind: EntityKind,
    pub position: Vec3,
    pub velocity: Vec3,
    pub bounds: Aabb,
    pub health: f32,
    pub max_health: f32,
    pub age_ticks: u64,
    pub max_age_ticks: Option<u64>,
    pub on_ground: bool,
}

impl Entity {
    pub fn apply_damage(&mut self, amount: f32, knockback: Vec3) -> bool {
        if amount <= 0.0 || !amount.is_finite() {
            return false;
        }
        self.health = (self.health - amount).max(0.0);
        self.velocity.x += knockback.x;
        self.velocity.y += knockback.y;
        self.velocity.z += knockback.z;
        self.health == 0.0
    }
}

/// Bounded entity registry, physics, projectile, and basic AI manager.
pub struct EntityWorld {
    entities: HashMap<EntityId, Entity>,
    next_id: EntityId,
    max_entities: usize,
    ground_y: f32,
}

impl EntityWorld {
    pub fn new(max_entities: usize, ground_y: f32) -> Self {
        assert!(max_entities > 0, "max_entities must be > 0");
        Self {
            entities: HashMap::new(),
            next_id: 1,
            max_entities,
            ground_y,
        }
    }

    pub fn spawn(&mut self, kind: EntityKind, position: Vec3) -> Result<EntityId, EntityError> {
        if self.entities.len() >= self.max_entities {
            return Err(EntityError::WorldEntityLimitReached {
                max: self.max_entities,
            });
        }
        let id = self.next_id;
        self.next_id += 1;
        let (max_health, bounds, max_age_ticks) = match kind {
            EntityKind::Zombie | EntityKind::Skeleton => (
                20.0,
                Aabb {
                    half_width: 0.3,
                    height: 1.95,
                },
                None,
            ),
            EntityKind::Cow => (
                10.0,
                Aabb {
                    half_width: 0.45,
                    height: 1.4,
                },
                None,
            ),
            EntityKind::Arrow => (
                1.0,
                Aabb {
                    half_width: 0.25,
                    height: 0.25,
                },
                Some(1200),
            ),
            EntityKind::ItemDrop => (
                5.0,
                Aabb {
                    half_width: 0.125,
                    height: 0.25,
                },
                Some(6000),
            ),
        };
        self.entities.insert(
            id,
            Entity {
                id,
                kind,
                position,
                velocity: Vec3::ZERO,
                bounds,
                health: max_health,
                max_health,
                age_ticks: 0,
                max_age_ticks,
                on_ground: position.y <= self.ground_y,
            },
        );
        Ok(id)
    }

    pub fn get(&self, id: EntityId) -> Option<&Entity> {
        self.entities.get(&id)
    }

    pub fn get_mut(&mut self, id: EntityId) -> Option<&mut Entity> {
        self.entities.get_mut(&id)
    }

    pub fn despawn(&mut self, id: EntityId) -> bool {
        self.entities.remove(&id).is_some()
    }

    pub fn count(&self) -> usize {
        self.entities.len()
    }

    /// Advances entity physics, gravity, basic hostile AI pursuit toward `nearest_player`,
    /// and despawns dead/expired entities (1 server tick = 50ms).
    pub fn tick(&mut self, nearest_player: Option<Vec3>) -> Vec<EntityId> {
        const GRAVITY: f32 = 0.08;
        const DRAG: f32 = 0.91;

        for entity in self.entities.values_mut() {
            entity.age_ticks += 1;

            // Simple hostile AI steering toward nearest player within 16 blocks
            if matches!(entity.kind, EntityKind::Zombie | EntityKind::Skeleton) {
                if let Some(target) = nearest_player {
                    let dist_sq = entity.position.distance_sq(target);
                    if dist_sq > 1.0 && dist_sq <= 256.0 {
                        let dist = dist_sq.sqrt();
                        let speed = 0.12;
                        entity.velocity.x = ((target.x - entity.position.x) / dist) * speed;
                        entity.velocity.z = ((target.z - entity.position.z) / dist) * speed;
                    }
                }
            }

            if !entity.on_ground {
                entity.velocity.y -= GRAVITY;
            }

            entity.position.x += entity.velocity.x;
            entity.position.y += entity.velocity.y;
            entity.position.z += entity.velocity.z;

            if entity.position.y <= self.ground_y {
                entity.position.y = self.ground_y;
                entity.velocity.y = 0.0;
                entity.on_ground = true;
            } else {
                entity.on_ground = false;
            }

            entity.velocity.x *= DRAG;
            entity.velocity.z *= DRAG;
        }

        let mut removed = Vec::new();

        // Arrow projectile AABB hit detection against non-projectile living entities
        let arrows: Vec<(EntityId, Vec3, Aabb, Vec3)> = self
            .entities
            .values()
            .filter(|e| e.kind == EntityKind::Arrow && e.health > 0.0)
            .map(|e| (e.id, e.position, e.bounds, e.velocity))
            .collect();
        let mut hits: Vec<(EntityId, EntityId, Vec3)> = Vec::new();
        for (aid, apos, abounds, avel) in arrows {
            for target in self.entities.values() {
                if target.id != aid
                    && target.kind != EntityKind::Arrow
                    && target.kind != EntityKind::ItemDrop
                    && target.health > 0.0
                    && abounds.intersects(apos, &target.bounds, target.position)
                {
                    hits.push((aid, target.id, Vec3::new(avel.x * 0.4, 0.3, avel.z * 0.4)));
                    break;
                }
            }
        }
        for (aid, tid, kb) in hits {
            if let Some(arrow) = self.entities.get_mut(&aid) {
                arrow.health = 0.0;
            }
            if let Some(target) = self.entities.get_mut(&tid) {
                target.apply_damage(6.0, kb);
            }
        }

        self.entities.retain(|&id, e| {
            let expired = e.max_age_ticks.is_some_and(|max| e.age_ticks >= max);
            let alive = e.health > 0.0 && !expired;
            if !alive {
                removed.push(id);
            }
            alive
        });
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawns_simulates_gravity_ai_knockback_and_enforces_bounds() {
        let mut world = EntityWorld::new(2, 5.0);
        let z_id = world
            .spawn(EntityKind::Zombie, Vec3::new(0.0, 10.0, 0.0))
            .unwrap();
        let _c_id = world
            .spawn(EntityKind::Cow, Vec3::new(2.0, 5.0, 0.0))
            .unwrap();
        assert_eq!(
            world.spawn(EntityKind::Arrow, Vec3::new(0.0, 6.0, 0.0)),
            Err(EntityError::WorldEntityLimitReached { max: 2 })
        );

        // Tick 20 times with player at x=10 -> zombie falls to ground and moves toward player
        for _ in 0..20 {
            world.tick(Some(Vec3::new(10.0, 5.0, 0.0)));
        }
        let z = world.get(z_id).unwrap();
        assert_eq!(z.position.y, 5.0);
        assert!(z.on_ground);
        assert!(z.position.x > 0.5);

        // Fatal damage despawns entity on next tick
        assert!(world
            .get_mut(z_id)
            .unwrap()
            .apply_damage(25.0, Vec3::new(-0.5, 0.4, 0.0)));
        let removed = world.tick(None);
        assert_eq!(removed, vec![z_id]);
        assert_eq!(world.count(), 1);
    }

    #[test]
    fn arrow_projectile_hits_entity_applies_damage_and_despawns() {
        let mut world = EntityWorld::new(8, 5.0);
        let cow = world
            .spawn(EntityKind::Cow, Vec3::new(0.0, 5.0, 0.0))
            .unwrap();
        let arrow = world
            .spawn(EntityKind::Arrow, Vec3::new(-0.3, 5.2, 0.0))
            .unwrap();
        world.get_mut(arrow).unwrap().velocity = Vec3::new(0.5, 0.0, 0.0);

        let removed = world.tick(None);
        assert!(removed.contains(&arrow));
        assert_eq!(world.get(cow).unwrap().health, 4.0);
    }
}
