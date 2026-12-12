/// Minecraft Bedrock dimension definitions and vertical build limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dimension {
    Overworld,
    Nether,
    End,
}

impl Dimension {
    pub fn id(self) -> i32 {
        match self {
            Self::Overworld => 0,
            Self::Nether => 1,
            Self::End => 2,
        }
    }

    pub fn from_id(id: i32) -> Option<Self> {
        match id {
            0 => Some(Self::Overworld),
            1 => Some(Self::Nether),
            2 => Some(Self::End),
            _ => None,
        }
    }

    pub fn min_y(self) -> i32 {
        match self {
            Self::Overworld => -64,
            Self::Nether | Self::End => 0,
        }
    }

    pub fn max_y(self) -> i32 {
        match self {
            Self::Overworld => 320,
            Self::Nether => 128,
            Self::End => 256,
        }
    }

    pub fn has_sky_light(self) -> bool {
        self == Self::Overworld
    }

    pub fn water_evaporates(self) -> bool {
        self == Self::Nether
    }

    pub fn contains_y(self, y: i32) -> bool {
        y >= self.min_y() && y < self.max_y()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimension_bounds_and_rules_match_bedrock() {
        assert_eq!(Dimension::from_id(0), Some(Dimension::Overworld));
        assert!(Dimension::Overworld.contains_y(-64));
        assert!(!Dimension::Overworld.contains_y(320));
        assert!(Dimension::Nether.water_evaporates());
        assert!(!Dimension::End.has_sky_light());
        assert_eq!(Dimension::from_id(99), None);
    }
}
