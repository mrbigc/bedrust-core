/// Bedrock status effect (potion effect) numeric IDs and semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EffectType {
    Speed = 1,
    Slowness = 2,
    Haste = 3,
    MiningFatigue = 4,
    Strength = 5,
    InstantHealth = 6,
    InstantDamage = 7,
    JumpBoost = 8,
    Regeneration = 10,
    Resistance = 11,
    FireResistance = 12,
    WaterBreathing = 13,
    Invisibility = 14,
    NightVision = 16,
    Hunger = 17,
    Weakness = 18,
    Poison = 19,
    Wither = 20,
    Absorption = 22,
}

impl EffectType {
    pub fn id(self) -> i32 {
        self as i32
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "speed" => Some(Self::Speed),
            "slowness" => Some(Self::Slowness),
            "haste" => Some(Self::Haste),
            "mining_fatigue" => Some(Self::MiningFatigue),
            "strength" => Some(Self::Strength),
            "instant_health" => Some(Self::InstantHealth),
            "instant_damage" => Some(Self::InstantDamage),
            "jump_boost" => Some(Self::JumpBoost),
            "regeneration" => Some(Self::Regeneration),
            "resistance" => Some(Self::Resistance),
            "fire_resistance" => Some(Self::FireResistance),
            "water_breathing" => Some(Self::WaterBreathing),
            "invisibility" => Some(Self::Invisibility),
            "night_vision" => Some(Self::NightVision),
            "hunger" => Some(Self::Hunger),
            "weakness" => Some(Self::Weakness),
            "poison" => Some(Self::Poison),
            "wither" => Some(Self::Wither),
            "absorption" => Some(Self::Absorption),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusEffect {
    pub kind: EffectType,
    pub amplifier: u8,
    pub remaining_ticks: u32,
    pub show_particles: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectTickDelta {
    Heal(u8),
    PoisonDamage(u8),
    WitherDamage(u8),
    Expired(EffectType),
}

/// Bounded active status-effect tracker for a player or mob.
#[derive(Debug, Default, Clone)]
pub struct EffectTracker {
    active: Vec<StatusEffect>,
}

impl EffectTracker {
    pub const MAX_ACTIVE_EFFECTS: usize = 32;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, effect: StatusEffect) -> bool {
        if effect.remaining_ticks == 0 {
            return false;
        }
        if let Some(existing) = self.active.iter_mut().find(|e| e.kind == effect.kind) {
            if effect.amplifier >= existing.amplifier {
                *existing = effect;
            }
            return true;
        }
        if self.active.len() >= Self::MAX_ACTIVE_EFFECTS {
            return false;
        }
        self.active.push(effect);
        true
    }

    pub fn remove(&mut self, kind: EffectType) -> bool {
        let before = self.active.len();
        self.active.retain(|e| e.kind != kind);
        self.active.len() < before
    }

    pub fn clear(&mut self) {
        self.active.clear();
    }

    pub fn get(&self, kind: EffectType) -> Option<&StatusEffect> {
        self.active.iter().find(|e| e.kind == kind)
    }

    pub fn has(&self, kind: EffectType) -> bool {
        self.get(kind).is_some()
    }

    /// Movement speed multiplier combining Speed (+20%/lvl) and Slowness (-15%/lvl).
    pub fn movement_speed_multiplier(&self) -> f32 {
        let mut mul = 1.0f32;
        if let Some(s) = self.get(EffectType::Speed) {
            mul *= 1.0 + 0.2 * (s.amplifier as f32 + 1.0);
        }
        if let Some(s) = self.get(EffectType::Slowness) {
            mul *= (1.0 - 0.15 * (s.amplifier as f32 + 1.0)).max(0.1);
        }
        mul
    }

    /// Advances all active effects by one 20 TPS tick and returns periodic heal/damage/expiry events.
    pub fn tick(&mut self) -> Vec<EffectTickDelta> {
        let mut deltas = Vec::new();
        let mut expired = Vec::new();

        for eff in &mut self.active {
            match eff.kind {
                EffectType::Regeneration if eff.remaining_ticks.is_multiple_of(50) => {
                    deltas.push(EffectTickDelta::Heal(1));
                }
                EffectType::Poison if eff.remaining_ticks.is_multiple_of(25) => {
                    deltas.push(EffectTickDelta::PoisonDamage(1));
                }
                EffectType::Wither if eff.remaining_ticks.is_multiple_of(40) => {
                    deltas.push(EffectTickDelta::WitherDamage(1));
                }
                _ => {}
            }
            eff.remaining_ticks = eff.remaining_ticks.saturating_sub(1);
            if eff.remaining_ticks == 0 {
                expired.push(eff.kind);
            }
        }

        if !expired.is_empty() {
            self.active.retain(|e| e.remaining_ticks > 0);
            for kind in expired {
                deltas.push(EffectTickDelta::Expired(kind));
            }
        }
        deltas
    }

    pub fn active(&self) -> &[StatusEffect] {
        &self.active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_effects_speed_modifiers_and_expiry() {
        let mut tracker = EffectTracker::new();
        assert!(tracker.add(StatusEffect {
            kind: EffectType::Speed,
            amplifier: 1,
            remaining_ticks: 2,
            show_particles: true,
        }));
        assert!((tracker.movement_speed_multiplier() - 1.4).abs() < 0.001);

        assert!(tracker.tick().is_empty());
        let d2 = tracker.tick();
        assert_eq!(d2, vec![EffectTickDelta::Expired(EffectType::Speed)]);
        assert!(!tracker.has(EffectType::Speed));
        assert_eq!(
            EffectType::parse("water_breathing"),
            Some(EffectType::WaterBreathing)
        );
    }
}
