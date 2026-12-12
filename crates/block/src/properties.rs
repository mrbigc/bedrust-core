use crate::{
    BlockRuntimeId, BLOCK_AIR, BLOCK_BEDROCK, BLOCK_BOOKSHELF, BLOCK_BRICK_BLOCK, BLOCK_COAL_BLOCK,
    BLOCK_COBBLESTONE, BLOCK_DIAMOND_BLOCK, BLOCK_DIRT, BLOCK_EMERALD_BLOCK, BLOCK_GLASS,
    BLOCK_GLOWSTONE, BLOCK_GOLD_BLOCK, BLOCK_GRASS, BLOCK_GRAVEL, BLOCK_ICE, BLOCK_IRON_BLOCK,
    BLOCK_NETHERRACK, BLOCK_OAK_LEAVES, BLOCK_OAK_LOG, BLOCK_OAK_PLANKS, BLOCK_OBSIDIAN,
    BLOCK_SAND, BLOCK_SNOW, BLOCK_STONE, BLOCK_STONE_BRICKS, BLOCK_WATER, BLOCK_WHITE_CONCRETE,
    BLOCK_WHITE_WOOL,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    None,
    Pickaxe,
    Axe,
    Shovel,
    Shears,
}

/// Physical and gameplay properties for a block type.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockProperties {
    pub hardness: f32,
    pub blast_resistance: f32,
    pub light_emission: u8,
    pub flammable: bool,
    pub preferred_tool: ToolKind,
    pub requires_tool: bool,
    pub drop_block: Option<BlockRuntimeId>,
}

impl BlockProperties {
    /// Returns true if the block cannot be broken in Survival mode (negative hardness).
    pub fn is_indestructible(&self) -> bool {
        self.hardness < 0.0
    }

    /// Returns true if breaking this block with `tool` yields its Survival drop.
    pub fn can_harvest_with(&self, tool: ToolKind) -> bool {
        !self.requires_tool || self.preferred_tool == ToolKind::None || self.preferred_tool == tool
    }

    /// Computes Survival break duration in seconds using Bedrock's standard hardness formula.
    pub fn break_time_secs(&self, tool: ToolKind, tool_speed_multiplier: f32) -> Option<f32> {
        if self.is_indestructible() {
            return None;
        }
        if self.hardness == 0.0 {
            return Some(0.0);
        }
        let correct_tool = self.preferred_tool == ToolKind::None || self.preferred_tool == tool;
        let speed = if correct_tool {
            tool_speed_multiplier.max(1.0)
        } else {
            1.0
        };
        let factor = if !self.requires_tool || correct_tool {
            1.5
        } else {
            5.0
        };
        Some((self.hardness * factor) / speed)
    }
}

/// Looks up gameplay properties for a core block runtime ID.
#[inline]
pub const fn block_properties(id: BlockRuntimeId) -> BlockProperties {
    match id {
        BLOCK_AIR | BLOCK_WATER => BlockProperties {
            hardness: 0.0,
            blast_resistance: 0.0,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::None,
            requires_tool: false,
            drop_block: None,
        },
        BLOCK_BEDROCK => BlockProperties {
            hardness: -1.0,
            blast_resistance: 3_600_000.0,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::None,
            requires_tool: true,
            drop_block: None,
        },
        BLOCK_DIRT => BlockProperties {
            hardness: 0.5,
            blast_resistance: 0.5,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::Shovel,
            requires_tool: false,
            drop_block: Some(BLOCK_DIRT),
        },
        BLOCK_GRASS => BlockProperties {
            hardness: 0.6,
            blast_resistance: 0.6,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::Shovel,
            requires_tool: false,
            drop_block: Some(BLOCK_DIRT),
        },
        BLOCK_STONE => BlockProperties {
            hardness: 1.5,
            blast_resistance: 6.0,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::Pickaxe,
            requires_tool: true,
            drop_block: Some(BLOCK_COBBLESTONE),
        },
        BLOCK_COBBLESTONE | BLOCK_BRICK_BLOCK => BlockProperties {
            hardness: 2.0,
            blast_resistance: 6.0,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::Pickaxe,
            requires_tool: true,
            drop_block: Some(id),
        },
        BLOCK_STONE_BRICKS => BlockProperties {
            hardness: 1.5,
            blast_resistance: 6.0,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::Pickaxe,
            requires_tool: true,
            drop_block: Some(BLOCK_STONE_BRICKS),
        },
        BLOCK_OAK_PLANKS | BLOCK_OAK_LOG => BlockProperties {
            hardness: 2.0,
            blast_resistance: 3.0,
            light_emission: 0,
            flammable: true,
            preferred_tool: ToolKind::Axe,
            requires_tool: false,
            drop_block: Some(id),
        },
        BLOCK_OAK_LEAVES => BlockProperties {
            hardness: 0.2,
            blast_resistance: 0.2,
            light_emission: 0,
            flammable: true,
            preferred_tool: ToolKind::Shears,
            requires_tool: false,
            drop_block: None,
        },
        BLOCK_SAND => BlockProperties {
            hardness: 0.5,
            blast_resistance: 0.5,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::Shovel,
            requires_tool: false,
            drop_block: Some(BLOCK_SAND),
        },
        BLOCK_GRAVEL => BlockProperties {
            hardness: 0.6,
            blast_resistance: 0.6,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::Shovel,
            requires_tool: false,
            drop_block: Some(BLOCK_GRAVEL),
        },
        BLOCK_GLASS => BlockProperties {
            hardness: 0.3,
            blast_resistance: 0.3,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::None,
            requires_tool: false,
            drop_block: None,
        },
        BLOCK_WHITE_WOOL => BlockProperties {
            hardness: 0.8,
            blast_resistance: 0.8,
            light_emission: 0,
            flammable: true,
            preferred_tool: ToolKind::Shears,
            requires_tool: false,
            drop_block: Some(BLOCK_WHITE_WOOL),
        },
        BLOCK_BOOKSHELF => BlockProperties {
            hardness: 1.5,
            blast_resistance: 1.5,
            light_emission: 0,
            flammable: true,
            preferred_tool: ToolKind::Axe,
            requires_tool: false,
            drop_block: Some(BLOCK_BOOKSHELF),
        },
        BLOCK_GOLD_BLOCK => BlockProperties {
            hardness: 3.0,
            blast_resistance: 6.0,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::Pickaxe,
            requires_tool: true,
            drop_block: Some(BLOCK_GOLD_BLOCK),
        },
        BLOCK_IRON_BLOCK | BLOCK_DIAMOND_BLOCK | BLOCK_EMERALD_BLOCK | BLOCK_COAL_BLOCK => {
            BlockProperties {
                hardness: 5.0,
                blast_resistance: 6.0,
                light_emission: 0,
                flammable: false,
                preferred_tool: ToolKind::Pickaxe,
                requires_tool: true,
                drop_block: Some(id),
            }
        }
        BLOCK_OBSIDIAN => BlockProperties {
            hardness: 35.0,
            blast_resistance: 1_200.0,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::Pickaxe,
            requires_tool: true,
            drop_block: Some(BLOCK_OBSIDIAN),
        },
        BLOCK_ICE => BlockProperties {
            hardness: 0.5,
            blast_resistance: 0.5,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::Pickaxe,
            requires_tool: false,
            drop_block: None,
        },
        BLOCK_SNOW => BlockProperties {
            hardness: 0.2,
            blast_resistance: 0.2,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::Shovel,
            requires_tool: true,
            drop_block: Some(BLOCK_SNOW),
        },
        BLOCK_NETHERRACK => BlockProperties {
            hardness: 0.4,
            blast_resistance: 0.4,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::Pickaxe,
            requires_tool: true,
            drop_block: Some(BLOCK_NETHERRACK),
        },
        BLOCK_GLOWSTONE => BlockProperties {
            hardness: 0.3,
            blast_resistance: 0.3,
            light_emission: 15,
            flammable: false,
            preferred_tool: ToolKind::None,
            requires_tool: false,
            drop_block: Some(BLOCK_GLOWSTONE),
        },
        BLOCK_WHITE_CONCRETE => BlockProperties {
            hardness: 1.8,
            blast_resistance: 1.8,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::Pickaxe,
            requires_tool: true,
            drop_block: Some(BLOCK_WHITE_CONCRETE),
        },
        _ => BlockProperties {
            hardness: 1.0,
            blast_resistance: 1.0,
            light_emission: 0,
            flammable: false,
            preferred_tool: ToolKind::None,
            requires_tool: false,
            drop_block: Some(id),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bedrock_is_indestructible_and_grass_drops_dirt() {
        let bedrock = block_properties(BLOCK_BEDROCK);
        assert!(bedrock.is_indestructible());
        assert_eq!(bedrock.break_time_secs(ToolKind::Pickaxe, 8.0), None);

        let grass = block_properties(BLOCK_GRASS);
        assert_eq!(grass.drop_block, Some(BLOCK_DIRT));
        let by_hand = grass.break_time_secs(ToolKind::None, 1.0).unwrap();
        let by_shovel = grass.break_time_secs(ToolKind::Shovel, 6.0).unwrap();
        assert!(by_shovel < by_hand);
        assert!(grass.can_harvest_with(ToolKind::None));

        let stone = block_properties(BLOCK_STONE);
        assert_eq!(stone.drop_block, Some(BLOCK_COBBLESTONE));
        assert!(!stone.can_harvest_with(ToolKind::None));
        assert!(stone.can_harvest_with(ToolKind::Pickaxe));

        let glass = block_properties(BLOCK_GLASS);
        assert_eq!(glass.drop_block, None);
    }
}
