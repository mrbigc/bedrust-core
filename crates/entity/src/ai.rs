use crate::Vec3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiGoal {
    Idle,
    Wander,
    Chase,
    Flee,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AiDecision {
    pub goal: AiGoal,
    pub move_dir: Vec3,
    pub attack_target: bool,
}

/// Deterministic state-machine mob AI controller (Idle, Wander, Chase, Flee, attack cooldown).
#[derive(Debug, Clone)]
pub struct MobBrain {
    pub goal: AiGoal,
    pub hostile: bool,
    pub aggro_range: f32,
    pub attack_range: f32,
    pub attack_cooldown_ticks: u32,
    pub flee_ticks: u32,
    state_ticks: u32,
    wander_dir: Vec3,
    rng_state: u64,
}

impl MobBrain {
    pub fn new(hostile: bool, seed: u64) -> Self {
        Self {
            goal: AiGoal::Idle,
            hostile,
            aggro_range: 16.0,
            attack_range: 2.0,
            attack_cooldown_ticks: 0,
            flee_ticks: 0,
            state_ticks: 20,
            wander_dir: Vec3::ZERO,
            rng_state: seed ^ 0x9E37_79B9_7F4A_7C15,
        }
    }

    /// Triggers panic fleeing for passive mobs after taking damage.
    pub fn on_damaged(&mut self) {
        if !self.hostile {
            self.flee_ticks = 60;
            self.goal = AiGoal::Flee;
        }
    }

    fn next_rand_unit(&mut self) -> f32 {
        self.rng_state = self
            .rng_state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let bits = ((self.rng_state >> 32) & 0xFFFF) as f32 / 65535.0;
        bits * 2.0 - 1.0
    }

    /// Evaluates one 20 TPS AI decision given the mob position and optional nearest player.
    pub fn tick(&mut self, self_pos: Vec3, nearest_player: Option<Vec3>) -> AiDecision {
        if self.attack_cooldown_ticks > 0 {
            self.attack_cooldown_ticks -= 1;
        }

        if let Some(target) = nearest_player {
            let dx = target.x - self_pos.x;
            let dz = target.z - self_pos.z;
            let dist = (dx * dx + dz * dz).sqrt();

            if self.flee_ticks > 0 {
                self.flee_ticks -= 1;
                self.goal = AiGoal::Flee;
                let inv = if dist > 0.001 { 1.0 / dist } else { 0.0 };
                return AiDecision {
                    goal: AiGoal::Flee,
                    move_dir: Vec3::new(-dx * inv, 0.0, -dz * inv),
                    attack_target: false,
                };
            }

            if self.hostile && dist <= self.aggro_range {
                self.goal = AiGoal::Chase;
                let inv = if dist > 0.001 { 1.0 / dist } else { 0.0 };
                let can_attack = dist <= self.attack_range && self.attack_cooldown_ticks == 0;
                if can_attack {
                    self.attack_cooldown_ticks = 20;
                }
                return AiDecision {
                    goal: AiGoal::Chase,
                    move_dir: Vec3::new(dx * inv, 0.0, dz * inv),
                    attack_target: can_attack,
                };
            }
        }

        if self.state_ticks == 0 {
            if self.goal == AiGoal::Idle {
                self.goal = AiGoal::Wander;
                let rx = self.next_rand_unit();
                let rz = self.next_rand_unit();
                let len = (rx * rx + rz * rz).sqrt().max(0.001);
                self.wander_dir = Vec3::new(rx / len, 0.0, rz / len);
                self.state_ticks = 40;
            } else {
                self.goal = AiGoal::Idle;
                self.wander_dir = Vec3::ZERO;
                self.state_ticks = 30;
            }
        } else {
            self.state_ticks -= 1;
        }

        AiDecision {
            goal: self.goal,
            move_dir: self.wander_dir,
            attack_target: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_mob_chases_and_attacks_with_cooldown_while_passive_mob_flees() {
        let mut zombie = MobBrain::new(true, 42);
        let d1 = zombie.tick(Vec3::new(0.0, 5.0, 0.0), Some(Vec3::new(1.5, 5.0, 0.0)));
        assert_eq!(d1.goal, AiGoal::Chase);
        assert!(d1.attack_target);

        // Next tick is on attack cooldown
        let d2 = zombie.tick(Vec3::new(0.0, 5.0, 0.0), Some(Vec3::new(1.5, 5.0, 0.0)));
        assert!(!d2.attack_target);

        let mut cow = MobBrain::new(false, 99);
        cow.on_damaged();
        let flee = cow.tick(Vec3::new(0.0, 5.0, 0.0), Some(Vec3::new(4.0, 5.0, 0.0)));
        assert_eq!(flee.goal, AiGoal::Flee);
        assert!(flee.move_dir.x < 0.0); // flees away from player at +x
    }
}
