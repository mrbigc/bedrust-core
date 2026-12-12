use std::collections::HashMap;

use bedrust_block::{BlockRuntimeId, BLOCK_AIR};

pub const SUBCHUNK_DIM: usize = 16;
pub const SUBCHUNK_VOLUME: usize = SUBCHUNK_DIM * SUBCHUNK_DIM * SUBCHUNK_DIM; // 4096
pub const OVERWORLD_MIN_Y: i32 = -64;
pub const OVERWORLD_SUBCHUNK_COUNT: usize = 24; // -64..320

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}

/// 16x16x16 Bedrock subchunk using XZY block indexing `(x << 8) | (z << 4) | y`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubChunk {
    blocks: Vec<BlockRuntimeId>,
}

impl Default for SubChunk {
    fn default() -> Self {
        Self::new()
    }
}

impl SubChunk {
    pub fn new() -> Self {
        Self {
            blocks: vec![BLOCK_AIR; SUBCHUNK_VOLUME],
        }
    }

    #[inline]
    fn index(x: usize, y: usize, z: usize) -> usize {
        debug_assert!(x < 16 && y < 16 && z < 16);
        (x << 8) | (z << 4) | y
    }

    pub fn get_block(&self, x: usize, y: usize, z: usize) -> BlockRuntimeId {
        if x >= 16 || y >= 16 || z >= 16 {
            return BLOCK_AIR;
        }
        self.blocks[Self::index(x, y, z)]
    }

    pub fn set_block(&mut self, x: usize, y: usize, z: usize, block: BlockRuntimeId) {
        if x < 16 && y < 16 && z < 16 {
            let idx = Self::index(x, y, z);
            self.blocks[idx] = block;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.iter().all(|&b| b == BLOCK_AIR)
    }

    /// Serializes this subchunk in Minecraft Bedrock Edition network paletted format (v8):
    /// - version byte (`8`)
    /// - storage layer count (`1`)
    /// - palette header (`(bits_per_block << 1) | 1` for runtime network palette)
    /// - packed `u32` LE words (if `bits_per_block > 0`)
    /// - ZigZag VarInt32 palette length (if `bits_per_block > 0`)
    /// - ZigZag VarInt32 runtime IDs in palette
    pub fn encode_network(&self, out: &mut Vec<u8>) {
        // Fast path: uniform subchunk (e.g. all-air) encodes in 4 bytes with zero allocations.
        let first = self.blocks[0];
        if self.blocks.iter().all(|&b| b == first) {
            out.push(8); // SubChunk version 8
            out.push(1); // 1 block storage layer
            out.push(0x01); // 0 bits-per-block runtime palette
            write_var_i32(out, bedrust_block::to_bedrock_network_hash(first));
            return;
        }

        // Fast O(1) direct-mapped lookup for compact block IDs (< 256), falling back to HashMap.
        let mut palette: Vec<BlockRuntimeId> = Vec::with_capacity(16);
        let mut fast_map = [u32::MAX; 256];
        let mut slow_map: Option<HashMap<BlockRuntimeId, u32>> = None;
        let mut indices = [0u32; SUBCHUNK_VOLUME];

        for (i, &b) in self.blocks.iter().enumerate() {
            let idx = if (b as usize) < fast_map.len() {
                let slot = &mut fast_map[b as usize];
                if *slot == u32::MAX {
                    *slot = palette.len() as u32;
                    palette.push(b);
                }
                *slot
            } else {
                let map = slow_map.get_or_insert_with(HashMap::new);
                *map.entry(b).or_insert_with(|| {
                    let next = palette.len() as u32;
                    palette.push(b);
                    next
                })
            };
            indices[i] = idx;
        }

        // SubChunk version 8, 1 block storage layer
        out.push(8);
        out.push(1);

        let bits_per_block: u8 = match palette.len() {
            0..=1 => 0,
            2 => 1,
            3..=4 => 2,
            5..=8 => 3,
            9..=16 => 4,
            17..=32 => 5,
            33..=64 => 6,
            65..=256 => 8,
            _ => 16,
        };

        // LSB = 1 denotes runtime network palette
        out.push((bits_per_block << 1) | 1);

        let blocks_per_word = 32usize / (bits_per_block as usize);
        let word_count = SUBCHUNK_VOLUME.div_ceil(blocks_per_word);
        out.reserve(word_count * 4 + palette.len() * 5 + 8);
        for w_idx in 0..word_count {
            let mut word: u32 = 0;
            let base = w_idx * blocks_per_word;
            for slot in 0..blocks_per_word {
                let block_i = base + slot;
                if block_i >= SUBCHUNK_VOLUME {
                    break;
                }
                word |= indices[block_i] << (slot * (bits_per_block as usize));
            }
            out.extend_from_slice(&word.to_le_bytes());
        }

        write_var_i32(out, palette.len() as i32);
        for runtime_id in palette {
            write_var_i32(out, bedrust_block::to_bedrock_network_hash(runtime_id));
        }
    }
}

fn write_var_u32(out: &mut Vec<u8>, mut v: u32) {
    loop {
        let mut byte = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if v == 0 {
            break;
        }
    }
}

fn write_var_i32(out: &mut Vec<u8>, v: i32) {
    let zigzag = ((v << 1) ^ (v >> 31)) as u32;
    write_var_u32(out, zigzag);
}

/// Full vertical chunk column (`-64..320`, 24 subchunks).
#[derive(Debug, Clone)]
pub struct Chunk {
    pub pos: ChunkPos,
    subchunks: Vec<SubChunk>,
}

impl Chunk {
    pub fn new(pos: ChunkPos) -> Self {
        Self {
            pos,
            subchunks: vec![SubChunk::new(); OVERWORLD_SUBCHUNK_COUNT],
        }
    }

    pub fn get_block(&self, x: usize, y: i32, z: usize) -> BlockRuntimeId {
        let shifted = y - OVERWORLD_MIN_Y;
        if shifted < 0 {
            return BLOCK_AIR;
        }
        let sc_idx = (shifted as usize) / SUBCHUNK_DIM;
        let local_y = (shifted as usize) % SUBCHUNK_DIM;
        self.subchunks
            .get(sc_idx)
            .map_or(BLOCK_AIR, |sc| sc.get_block(x, local_y, z))
    }

    pub fn set_block(&mut self, x: usize, y: i32, z: usize, block: BlockRuntimeId) {
        let shifted = y - OVERWORLD_MIN_Y;
        if shifted < 0 {
            return;
        }
        let sc_idx = (shifted as usize) / SUBCHUNK_DIM;
        let local_y = (shifted as usize) % SUBCHUNK_DIM;
        if let Some(sc) = self.subchunks.get_mut(sc_idx) {
            sc.set_block(x, local_y, z, block);
        }
    }

    /// Returns `(sub_chunk_count, encoded_payload)` for `LevelChunkPacket`.
    pub fn encode_network_payload(&self) -> (u32, Vec<u8>) {
        let highest_non_empty = self
            .subchunks
            .iter()
            .rposition(|sc| !sc.is_empty())
            .map(|idx| idx + 1)
            .unwrap_or(1);

        let mut payload = Vec::new();
        for sc in &self.subchunks[..highest_non_empty] {
            sc.encode_network(&mut payload);
        }
        // Minimal biome palette section (1 single-value biome=1 Plains per subchunk) + border blocks (0)
        for _ in 0..OVERWORLD_SUBCHUNK_COUNT {
            payload.push(0x01); // 0 bits-per-block runtime palette
            write_var_i32(&mut payload, 1); // Plains biome
        }
        payload.push(0); // 0 border blocks
        (highest_non_empty as u32, payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bedrust_block::{BLOCK_BEDROCK, BLOCK_DIRT, BLOCK_GRASS};

    #[test]
    fn subchunk_and_chunk_block_get_set_and_palette_encoding() {
        let mut chunk = Chunk::new(ChunkPos { x: 0, z: 0 });
        chunk.set_block(3, 0, 5, BLOCK_BEDROCK);
        chunk.set_block(3, 1, 5, BLOCK_DIRT);
        chunk.set_block(3, 2, 5, BLOCK_GRASS);

        assert_eq!(chunk.get_block(3, 0, 5), BLOCK_BEDROCK);
        assert_eq!(chunk.get_block(3, 1, 5), BLOCK_DIRT);
        assert_eq!(chunk.get_block(3, 2, 5), BLOCK_GRASS);
        assert_eq!(chunk.get_block(3, 3, 5), BLOCK_AIR);

        let (sc_count, payload) = chunk.encode_network_payload();
        // y=0..2 is in subchunk index 4 ((-64..320) -> 0 is +64 -> index 4)
        assert_eq!(sc_count, 5);
        assert!(!payload.is_empty());
        assert_eq!(payload[0], 8); // subchunk version 8
    }
}
