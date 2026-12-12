#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EnchantmentType {
    Protection,
    FireProtection,
    FeatherFalling,
    Sharpness,
    Knockback,
    FireAspect,
    Efficiency,
    SilkTouch,
    Unbreaking,
    Fortune,
    Power,
    Punch,
    Flame,
    Mending,
}

impl EnchantmentType {
    pub fn bedrock_id(self) -> u16 {
        match self {
            Self::Protection => 0,
            Self::FireProtection => 1,
            Self::FeatherFalling => 2,
            Self::Sharpness => 9,
            Self::Knockback => 12,
            Self::FireAspect => 13,
            Self::Efficiency => 15,
            Self::SilkTouch => 16,
            Self::Unbreaking => 17,
            Self::Fortune => 18,
            Self::Power => 19,
            Self::Punch => 20,
            Self::Flame => 21,
            Self::Mending => 26,
        }
    }

    pub fn max_level(self) -> u16 {
        match self {
            Self::SilkTouch | Self::Flame | Self::Mending => 1,
            Self::Knockback | Self::FireAspect | Self::Punch => 2,
            Self::Unbreaking | Self::Fortune => 3,
            Self::Protection | Self::FireProtection | Self::FeatherFalling => 4,
            Self::Sharpness | Self::Efficiency | Self::Power => 5,
        }
    }

    pub fn conflicts_with(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::SilkTouch, Self::Fortune)
                | (Self::Fortune, Self::SilkTouch)
                | (Self::Protection, Self::FireProtection)
                | (Self::FireProtection, Self::Protection)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Enchantment {
    pub kind: EnchantmentType,
    pub level: u16,
}

/// Bounded set of enchantments attached to an item stack.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EnchantmentSet {
    entries: Vec<Enchantment>,
}

impl EnchantmentSet {
    pub const MAX_ENCHANTMENTS: usize = 16;

    pub fn new() -> Self {
        Self::default()
    }

    /// Adds or upgrades an enchantment if compatible and within bounds.
    pub fn apply(&mut self, kind: EnchantmentType, level: u16) -> bool {
        let clamped = level.clamp(1, kind.max_level());
        if self.entries.iter().any(|e| e.kind.conflicts_with(kind)) {
            return false;
        }
        if let Some(existing) = self.entries.iter_mut().find(|e| e.kind == kind) {
            existing.level = clamped;
            return true;
        }
        if self.entries.len() >= Self::MAX_ENCHANTMENTS {
            return false;
        }
        self.entries.push(Enchantment {
            kind,
            level: clamped,
        });
        true
    }

    pub fn level(&self, kind: EnchantmentType) -> u16 {
        self.entries
            .iter()
            .find(|e| e.kind == kind)
            .map_or(0, |e| e.level)
    }

    /// Bonus melee damage from Sharpness (Bedrock formula: `level * 1.25`).
    pub fn melee_damage_bonus(&self) -> f32 {
        self.level(EnchantmentType::Sharpness) as f32 * 1.25
    }

    /// Bonus mining speed from Efficiency (`level^2 + 1` when level > 0).
    pub fn mining_speed_bonus(&self) -> f32 {
        let lvl = self.level(EnchantmentType::Efficiency) as f32;
        if lvl > 0.0 {
            lvl * lvl + 1.0
        } else {
            0.0
        }
    }

    /// Probability `(0.0..=1.0]` that a tool use consumes 1 durability point under Unbreaking.
    pub fn durability_consume_chance(&self) -> f32 {
        let lvl = self.level(EnchantmentType::Unbreaking) as f32;
        1.0 / (lvl + 1.0)
    }

    pub fn entries(&self) -> &[Enchantment] {
        &self.entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_conflicts_clamps_levels_and_computes_modifiers() {
        let mut set = EnchantmentSet::new();
        assert!(set.apply(EnchantmentType::Sharpness, 10));
        assert_eq!(set.level(EnchantmentType::Sharpness), 5);
        assert_eq!(set.melee_damage_bonus(), 6.25);

        assert!(set.apply(EnchantmentType::Efficiency, 3));
        assert_eq!(set.mining_speed_bonus(), 10.0);

        assert!(set.apply(EnchantmentType::SilkTouch, 1));
        assert!(!set.apply(EnchantmentType::Fortune, 3)); // conflicts with SilkTouch

        assert!(set.apply(EnchantmentType::Unbreaking, 3));
        assert_eq!(set.durability_consume_chance(), 0.25);
    }
}
