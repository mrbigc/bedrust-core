pub mod properties;

pub use properties::{block_properties, BlockProperties, ToolKind};

/// Numeric Bedrock block runtime identifier (compact internal ID).
pub type BlockRuntimeId = u32;

pub const BLOCK_AIR: BlockRuntimeId = 0;
// Internal block IDs intentionally equal the vanilla Bedrock item network IDs, because the
// client resolves held, dropped, and creative items by this numeric ID.
pub const BLOCK_STONE: BlockRuntimeId = 1;
pub const BLOCK_GRASS: BlockRuntimeId = 2;
pub const BLOCK_DIRT: BlockRuntimeId = 3;
pub const BLOCK_COBBLESTONE: BlockRuntimeId = 4;
pub const BLOCK_OAK_PLANKS: BlockRuntimeId = 5;
pub const BLOCK_BEDROCK: BlockRuntimeId = 7;
pub const BLOCK_WATER: BlockRuntimeId = 9;
pub const BLOCK_SAND: BlockRuntimeId = 12;
pub const BLOCK_GRAVEL: BlockRuntimeId = 13;
pub const BLOCK_OAK_LOG: BlockRuntimeId = 17;
pub const BLOCK_OAK_LEAVES: BlockRuntimeId = 18;
pub const BLOCK_GLASS: BlockRuntimeId = 20;
pub const BLOCK_WHITE_WOOL: BlockRuntimeId = 35;
pub const BLOCK_GOLD_BLOCK: BlockRuntimeId = 41;
pub const BLOCK_IRON_BLOCK: BlockRuntimeId = 42;
pub const BLOCK_BRICK_BLOCK: BlockRuntimeId = 45;
pub const BLOCK_BOOKSHELF: BlockRuntimeId = 47;
pub const BLOCK_OBSIDIAN: BlockRuntimeId = 49;
pub const BLOCK_DIAMOND_BLOCK: BlockRuntimeId = 57;
pub const BLOCK_ICE: BlockRuntimeId = 79;
pub const BLOCK_SNOW: BlockRuntimeId = 80;
pub const BLOCK_NETHERRACK: BlockRuntimeId = 87;
pub const BLOCK_GLOWSTONE: BlockRuntimeId = 89;
pub const BLOCK_STONE_BRICKS: BlockRuntimeId = 98;
pub const BLOCK_EMERALD_BLOCK: BlockRuntimeId = 133;
pub const BLOCK_COAL_BLOCK: BlockRuntimeId = 173;
pub const BLOCK_WHITE_CONCRETE: BlockRuntimeId = 236;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockDefinition {
    pub runtime_id: BlockRuntimeId,
    pub name: &'static str,
    pub solid: bool,
    pub transparent: bool,
}

/// Core vanilla blocks registered by the engine (modeled after Dragonfly's block registry).
/// Plugins can register additional custom blocks on top of these.
pub const CORE_BLOCKS: &[BlockDefinition] = &[
    BlockDefinition {
        runtime_id: BLOCK_AIR,
        name: "minecraft:air",
        solid: false,
        transparent: true,
    },
    BlockDefinition {
        runtime_id: BLOCK_STONE,
        name: "minecraft:stone",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_GRASS,
        name: "minecraft:grass_block",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_DIRT,
        name: "minecraft:dirt",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_COBBLESTONE,
        name: "minecraft:cobblestone",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_OAK_PLANKS,
        name: "minecraft:oak_planks",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_BEDROCK,
        name: "minecraft:bedrock",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_WATER,
        name: "minecraft:water",
        solid: false,
        transparent: true,
    },
    BlockDefinition {
        runtime_id: BLOCK_SAND,
        name: "minecraft:sand",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_GRAVEL,
        name: "minecraft:gravel",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_OAK_LOG,
        name: "minecraft:oak_log",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_OAK_LEAVES,
        name: "minecraft:oak_leaves",
        solid: true,
        transparent: true,
    },
    BlockDefinition {
        runtime_id: BLOCK_GLASS,
        name: "minecraft:glass",
        solid: true,
        transparent: true,
    },
    BlockDefinition {
        runtime_id: BLOCK_WHITE_WOOL,
        name: "minecraft:white_wool",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_GOLD_BLOCK,
        name: "minecraft:gold_block",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_IRON_BLOCK,
        name: "minecraft:iron_block",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_BRICK_BLOCK,
        name: "minecraft:brick_block",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_BOOKSHELF,
        name: "minecraft:bookshelf",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_OBSIDIAN,
        name: "minecraft:obsidian",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_DIAMOND_BLOCK,
        name: "minecraft:diamond_block",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_ICE,
        name: "minecraft:ice",
        solid: true,
        transparent: true,
    },
    BlockDefinition {
        runtime_id: BLOCK_SNOW,
        name: "minecraft:snow",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_NETHERRACK,
        name: "minecraft:netherrack",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_GLOWSTONE,
        name: "minecraft:glowstone",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_STONE_BRICKS,
        name: "minecraft:stone_bricks",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_EMERALD_BLOCK,
        name: "minecraft:emerald_block",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_COAL_BLOCK,
        name: "minecraft:coal_block",
        solid: true,
        transparent: false,
    },
    BlockDefinition {
        runtime_id: BLOCK_WHITE_CONCRETE,
        name: "minecraft:white_concrete",
        solid: true,
        transparent: false,
    },
];

pub fn lookup_block(runtime_id: BlockRuntimeId) -> Option<&'static BlockDefinition> {
    CORE_BLOCKS.iter().find(|b| b.runtime_id == runtime_id)
}

pub fn lookup_block_by_name(name: &str) -> Option<&'static BlockDefinition> {
    CORE_BLOCKS.iter().find(|b| b.name == name)
}

/// Typed NBT block-state property value for Bedrock's canonical FNV-1a 32-bit block hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockStateVal {
    Byte(u8),
    Int(i32),
    Str(&'static str),
}

#[inline]
const fn fnv1a_byte(hash: u32, b: u8) -> u32 {
    (hash ^ (b as u32)).wrapping_mul(0x0100_0193)
}

#[inline]
const fn fnv1a_bytes(mut hash: u32, bytes: &[u8]) -> u32 {
    let mut i = 0;
    while i < bytes.len() {
        hash = fnv1a_byte(hash, bytes[i]);
        i += 1;
    }
    hash
}

#[inline]
const fn fnv1a_u16_le(hash: u32, v: u16) -> u32 {
    let b = v.to_le_bytes();
    fnv1a_byte(fnv1a_byte(hash, b[0]), b[1])
}

#[inline]
const fn fnv1a_i32_le(hash: u32, v: i32) -> u32 {
    let b = v.to_le_bytes();
    let h = fnv1a_byte(hash, b[0]);
    let h = fnv1a_byte(h, b[1]);
    let h = fnv1a_byte(h, b[2]);
    fnv1a_byte(h, b[3])
}

/// Computes Minecraft Bedrock's canonical FNV-1a 32-bit block-state network hash
/// (`UseBlockNetworkIDHashes = true` in `StartGame`) over the Little-Endian NBT compound:
/// `{"name": <block_name>, "states": { <sorted_states...> }}`.
///
/// Streaming `const fn` with zero heap allocation so all core block hashes are resolved
/// at compile time.
pub const fn bedrock_network_block_hash(name: &str, states: &[(&str, BlockStateVal)]) -> i32 {
    let nb = name.as_bytes();
    if nb.len() == 17
        && nb[0] == b'm'
        && nb[10] == b'u'
        && nb[11] == b'n'
        && nb[12] == b'k'
        && nb[13] == b'n'
        && nb[14] == b'o'
        && nb[15] == b'w'
        && nb[16] == b'n'
    {
        return -2;
    }

    let mut h: u32 = 0x811c_9dc5;
    // Root TAG_Compound ("")
    h = fnv1a_byte(h, 0x0A);
    h = fnv1a_u16_le(h, 0);

    // TAG_String "name"
    h = fnv1a_byte(h, 0x08);
    h = fnv1a_u16_le(h, 4);
    h = fnv1a_bytes(h, b"name");
    h = fnv1a_u16_le(h, nb.len() as u16);
    h = fnv1a_bytes(h, nb);

    // TAG_Compound "states" (keys must be sorted lexicographically)
    h = fnv1a_byte(h, 0x0A);
    h = fnv1a_u16_le(h, 6);
    h = fnv1a_bytes(h, b"states");
    let mut i = 0;
    while i < states.len() {
        let (key, val) = states[i];
        let kb = key.as_bytes();
        match val {
            BlockStateVal::Byte(b) => {
                h = fnv1a_byte(h, 0x01); // TAG_Byte
                h = fnv1a_u16_le(h, kb.len() as u16);
                h = fnv1a_bytes(h, kb);
                h = fnv1a_byte(h, b);
            }
            BlockStateVal::Int(v) => {
                h = fnv1a_byte(h, 0x03); // TAG_Int
                h = fnv1a_u16_le(h, kb.len() as u16);
                h = fnv1a_bytes(h, kb);
                h = fnv1a_i32_le(h, v);
            }
            BlockStateVal::Str(s) => {
                let sb = s.as_bytes();
                h = fnv1a_byte(h, 0x08); // TAG_String
                h = fnv1a_u16_le(h, kb.len() as u16);
                h = fnv1a_bytes(h, kb);
                h = fnv1a_u16_le(h, sb.len() as u16);
                h = fnv1a_bytes(h, sb);
            }
        }
        i += 1;
    }
    h = fnv1a_byte(h, 0x00); // End "states"
    h = fnv1a_byte(h, 0x00); // End root
    h as i32
}

// Compile-time precomputed Bedrock 1.26.70 FNV-1a 32-bit block-state hashes (0 heap allocs).
const HASH_AIR: i32 = bedrock_network_block_hash("minecraft:air", &[]);
const HASH_STONE: i32 = bedrock_network_block_hash("minecraft:stone", &[]);
const HASH_GRASS: i32 = bedrock_network_block_hash("minecraft:grass_block", &[]);
const HASH_DIRT: i32 = bedrock_network_block_hash("minecraft:dirt", &[]);
const HASH_COBBLESTONE: i32 = bedrock_network_block_hash("minecraft:cobblestone", &[]);
const HASH_OAK_PLANKS: i32 = bedrock_network_block_hash("minecraft:oak_planks", &[]);
const HASH_BEDROCK: i32 = bedrock_network_block_hash(
    "minecraft:bedrock",
    &[("infiniburn_bit", BlockStateVal::Byte(0))],
);
const HASH_WATER: i32 = bedrock_network_block_hash(
    "minecraft:water",
    &[("liquid_depth", BlockStateVal::Int(0))],
);
const HASH_SAND: i32 = bedrock_network_block_hash("minecraft:sand", &[]);
const HASH_GRAVEL: i32 = bedrock_network_block_hash("minecraft:gravel", &[]);
const HASH_OAK_LOG: i32 = bedrock_network_block_hash(
    "minecraft:oak_log",
    &[("pillar_axis", BlockStateVal::Str("y"))],
);
const HASH_OAK_LEAVES: i32 = bedrock_network_block_hash(
    "minecraft:oak_leaves",
    &[
        ("persistent_bit", BlockStateVal::Byte(0)),
        ("update_bit", BlockStateVal::Byte(0)),
    ],
);
const HASH_GLASS: i32 = bedrock_network_block_hash("minecraft:glass", &[]);
const HASH_WHITE_WOOL: i32 = bedrock_network_block_hash("minecraft:white_wool", &[]);
const HASH_GOLD_BLOCK: i32 = bedrock_network_block_hash("minecraft:gold_block", &[]);
const HASH_IRON_BLOCK: i32 = bedrock_network_block_hash("minecraft:iron_block", &[]);
const HASH_BRICK_BLOCK: i32 = bedrock_network_block_hash("minecraft:brick_block", &[]);
const HASH_BOOKSHELF: i32 = bedrock_network_block_hash("minecraft:bookshelf", &[]);
const HASH_OBSIDIAN: i32 = bedrock_network_block_hash("minecraft:obsidian", &[]);
const HASH_DIAMOND_BLOCK: i32 = bedrock_network_block_hash("minecraft:diamond_block", &[]);
const HASH_ICE: i32 = bedrock_network_block_hash("minecraft:ice", &[]);
const HASH_SNOW: i32 = bedrock_network_block_hash("minecraft:snow", &[]);
const HASH_NETHERRACK: i32 = bedrock_network_block_hash("minecraft:netherrack", &[]);
const HASH_GLOWSTONE: i32 = bedrock_network_block_hash("minecraft:glowstone", &[]);
const HASH_STONE_BRICKS: i32 = bedrock_network_block_hash("minecraft:stone_bricks", &[]);
const HASH_EMERALD_BLOCK: i32 = bedrock_network_block_hash("minecraft:emerald_block", &[]);
const HASH_COAL_BLOCK: i32 = bedrock_network_block_hash("minecraft:coal_block", &[]);
const HASH_WHITE_CONCRETE: i32 = bedrock_network_block_hash("minecraft:white_concrete", &[]);

/// Maps bedrust-core's compact internal `BlockRuntimeId` to Bedrock `1.26.70`'s canonical
/// FNV-1a 32-bit network block hash in O(1) with zero heap allocations.
#[inline]
pub const fn to_bedrock_network_hash(runtime_id: BlockRuntimeId) -> i32 {
    match runtime_id {
        BLOCK_AIR => HASH_AIR,
        BLOCK_STONE => HASH_STONE,
        BLOCK_GRASS => HASH_GRASS,
        BLOCK_DIRT => HASH_DIRT,
        BLOCK_COBBLESTONE => HASH_COBBLESTONE,
        BLOCK_OAK_PLANKS => HASH_OAK_PLANKS,
        BLOCK_BEDROCK => HASH_BEDROCK,
        BLOCK_WATER => HASH_WATER,
        BLOCK_SAND => HASH_SAND,
        BLOCK_GRAVEL => HASH_GRAVEL,
        BLOCK_OAK_LOG => HASH_OAK_LOG,
        BLOCK_OAK_LEAVES => HASH_OAK_LEAVES,
        BLOCK_GLASS => HASH_GLASS,
        BLOCK_WHITE_WOOL => HASH_WHITE_WOOL,
        BLOCK_GOLD_BLOCK => HASH_GOLD_BLOCK,
        BLOCK_IRON_BLOCK => HASH_IRON_BLOCK,
        BLOCK_BRICK_BLOCK => HASH_BRICK_BLOCK,
        BLOCK_BOOKSHELF => HASH_BOOKSHELF,
        BLOCK_OBSIDIAN => HASH_OBSIDIAN,
        BLOCK_DIAMOND_BLOCK => HASH_DIAMOND_BLOCK,
        BLOCK_ICE => HASH_ICE,
        BLOCK_SNOW => HASH_SNOW,
        BLOCK_NETHERRACK => HASH_NETHERRACK,
        BLOCK_GLOWSTONE => HASH_GLOWSTONE,
        BLOCK_STONE_BRICKS => HASH_STONE_BRICKS,
        BLOCK_EMERALD_BLOCK => HASH_EMERALD_BLOCK,
        BLOCK_COAL_BLOCK => HASH_COAL_BLOCK,
        BLOCK_WHITE_CONCRETE => HASH_WHITE_CONCRETE,
        _ => HASH_AIR,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_core_blocks_by_id_and_name() {
        assert_eq!(lookup_block(BLOCK_AIR).unwrap().name, "minecraft:air");
        assert_eq!(
            lookup_block_by_name("minecraft:grass_block")
                .unwrap()
                .runtime_id,
            BLOCK_GRASS
        );
        assert_eq!(
            lookup_block_by_name("minecraft:bedrock")
                .unwrap()
                .runtime_id,
            BLOCK_BEDROCK
        );
        assert_eq!(
            lookup_block_by_name("minecraft:stone").unwrap().runtime_id,
            BLOCK_STONE
        );
        assert!(lookup_block_by_name("minecraft:nonexistent_block").is_none());
    }

    #[test]
    fn computes_distinct_bedrock_fnv1a_block_hashes() {
        let hashes: Vec<i32> = CORE_BLOCKS
            .iter()
            .map(|b| to_bedrock_network_hash(b.runtime_id))
            .collect();
        for i in 0..hashes.len() {
            for j in (i + 1)..hashes.len() {
                assert_ne!(
                    hashes[i], hashes[j],
                    "hash collision between {} and {}",
                    CORE_BLOCKS[i].name, CORE_BLOCKS[j].name
                );
            }
        }
        assert_eq!(to_bedrock_network_hash(BLOCK_GRASS), 0xde31_28b4_u32 as i32);
        assert_eq!(to_bedrock_network_hash(BLOCK_DIRT), 0x824e_ef86_u32 as i32);
        assert_eq!(
            to_bedrock_network_hash(BLOCK_BEDROCK),
            0xf5ac_7cfb_u32 as i32
        );
        assert_eq!(bedrock_network_block_hash("minecraft:unknown", &[]), -2);
    }
}
