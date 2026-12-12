pub mod dimension;
pub mod tick_queue;
pub mod weather;

use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasher, Hasher};

/// Ultra-fast 64-bit integer hasher for internal `ChunkPos` maps (~3x faster than SipHash).
#[derive(Debug, Default, Clone, Copy)]
pub struct FastChunkHasher;

pub struct FastChunkState(u64);

impl Hasher for FastChunkState {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ (b as u64)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }

    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.0 = (self.0.rotate_left(5) ^ (i as u32 as u64)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl BuildHasher for FastChunkHasher {
    type Hasher = FastChunkState;

    #[inline]
    fn build_hasher(&self) -> Self::Hasher {
        FastChunkState(0)
    }
}

pub use dimension::Dimension;
pub use tick_queue::{BlockTickPos, BlockTickQueue, ScheduledBlockTick};
pub use weather::{WeatherKind, WeatherState};

use bedrust_block::{BlockRuntimeId, BLOCK_BEDROCK, BLOCK_DIRT, BLOCK_GRASS};
use bedrust_chunk::{Chunk, ChunkPos, SUBCHUNK_DIM};

/// Chunk generator interface. Core ships only `FlatWorldGenerator`; custom terrain
/// generators are supplied by plugins via `World::set_generator`.
pub trait ChunkGenerator {
    fn generate(&self, pos: ChunkPos) -> Chunk;
}

impl ChunkGenerator for Box<dyn ChunkGenerator + Send> {
    fn generate(&self, pos: ChunkPos) -> Chunk {
        self.as_ref().generate(pos)
    }
}

/// Deterministic flat-world generator (y=0 bedrock, y=1..=3 dirt, y=4 grass).
/// Vanilla 3D sky clouds are rendered client-side via `StartGame` (`generator = 2`,
/// `dimension = 0`) and `SetTime` daytime synchronization.
#[derive(Debug, Default, Clone, Copy)]
pub struct FlatWorldGenerator;

impl ChunkGenerator for FlatWorldGenerator {
    fn generate(&self, pos: ChunkPos) -> Chunk {
        let mut chunk = Chunk::new(pos);
        for x in 0..SUBCHUNK_DIM {
            for z in 0..SUBCHUNK_DIM {
                chunk.set_block(x, 0, z, BLOCK_BEDROCK);
                chunk.set_block(x, 1, z, BLOCK_DIRT);
                chunk.set_block(x, 2, z, BLOCK_DIRT);
                chunk.set_block(x, 3, z, BLOCK_DIRT);
                chunk.set_block(x, 4, z, BLOCK_GRASS);
            }
        }
        chunk
    }
}

/// World state with an explicitly bounded in-memory chunk cache (FIFO eviction).
pub struct World<G: ChunkGenerator = FlatWorldGenerator> {
    pub name: String,
    generator: G,
    chunks: HashMap<ChunkPos, Chunk, FastChunkHasher>,
    load_order: VecDeque<ChunkPos>,
    max_loaded_chunks: usize,
}

impl<G: ChunkGenerator> World<G> {
    pub fn new(name: impl Into<String>, generator: G, max_loaded_chunks: usize) -> Self {
        assert!(max_loaded_chunks > 0, "max_loaded_chunks must be > 0");
        Self {
            name: name.into(),
            generator,
            chunks: HashMap::with_capacity_and_hasher(max_loaded_chunks.min(256), FastChunkHasher),
            load_order: VecDeque::with_capacity(max_loaded_chunks.min(256)),
            max_loaded_chunks,
        }
    }

    /// Replaces the active chunk generator (used by world-generation plugins).
    pub fn set_generator(&mut self, generator: G) {
        self.generator = generator;
    }

    pub fn get_or_generate_chunk(&mut self, pos: ChunkPos) -> &Chunk {
        if !self.chunks.contains_key(&pos) {
            let chunk = self.generator.generate(pos);
            self.insert_loaded_chunk(chunk);
        }
        self.chunks.get(&pos).unwrap()
    }

    /// Inserts a pre-loaded chunk (e.g. from `bedrust-storage`) into the bounded cache.
    pub fn insert_loaded_chunk(&mut self, chunk: Chunk) {
        let pos = chunk.pos;
        if !self.chunks.contains_key(&pos) {
            if self.chunks.len() >= self.max_loaded_chunks {
                if let Some(evict) = self.load_order.pop_front() {
                    self.chunks.remove(&evict);
                }
            }
            self.load_order.push_back(pos);
        }
        self.chunks.insert(pos, chunk);
    }

    pub fn is_chunk_loaded(&self, pos: ChunkPos) -> bool {
        self.chunks.contains_key(&pos)
    }

    pub fn set_block(&mut self, x: i32, y: i32, z: i32, block: BlockRuntimeId) {
        let pos = ChunkPos {
            x: x.div_euclid(16),
            z: z.div_euclid(16),
        };
        let lx = x.rem_euclid(16) as usize;
        let lz = z.rem_euclid(16) as usize;
        let _ = self.get_or_generate_chunk(pos);
        if let Some(chunk) = self.chunks.get_mut(&pos) {
            chunk.set_block(lx, y, lz, block);
        }
    }

    pub fn get_block(&mut self, x: i32, y: i32, z: i32) -> BlockRuntimeId {
        let pos = ChunkPos {
            x: x.div_euclid(16),
            z: z.div_euclid(16),
        };
        let lx = x.rem_euclid(16) as usize;
        let lz = z.rem_euclid(16) as usize;
        self.get_or_generate_chunk(pos).get_block(lx, y, lz)
    }

    pub fn loaded_chunk_count(&self) -> usize {
        self.chunks.len()
    }

    pub fn unload_chunk(&mut self, pos: ChunkPos) -> bool {
        self.load_order.retain(|&p| p != pos);
        self.chunks.remove(&pos).is_some()
    }
}

pub fn default_spawn_block_check(world: &mut World<FlatWorldGenerator>) -> BlockRuntimeId {
    world.get_block(0, 5, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bedrust_block::{BLOCK_AIR, BLOCK_DIRT};

    #[test]
    fn generates_flat_world_and_enforces_bounded_chunk_cache() {
        let mut world = World::new("bedrust-core World", FlatWorldGenerator, 2);
        assert_eq!(world.get_block(0, 0, 0), BLOCK_BEDROCK);
        assert_eq!(world.get_block(0, 4, 0), BLOCK_GRASS);
        assert_eq!(default_spawn_block_check(&mut world), BLOCK_AIR);
        assert_eq!(world.get_block(0, 96, 0), BLOCK_AIR);

        world.set_block(-1, 5, -1, BLOCK_DIRT);
        assert_eq!(world.get_block(-1, 5, -1), BLOCK_DIRT);
        assert_eq!(world.loaded_chunk_count(), 2);

        // Loading a 3rd chunk evicts the oldest one, keeping cache strictly bounded at 2
        let _ = world.get_or_generate_chunk(ChunkPos { x: 10, z: 10 });
        assert_eq!(world.loaded_chunk_count(), 2);
    }
}
