use std::thread;

use bedrust_chunk::{Chunk, ChunkPos};

/// Multi-core parallel chunk encoder using scoped OS worker threads with zero lock contention.
/// Automatically scales to `std::thread::available_parallelism()`.
pub struct ParallelExecutor {
    worker_count: usize,
}

impl Default for ParallelExecutor {
    fn default() -> Self {
        Self::auto_detect()
    }
}

impl ParallelExecutor {
    pub fn auto_detect() -> Self {
        let cores = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2);
        Self {
            worker_count: cores.clamp(1, 32),
        }
    }

    pub fn with_workers(worker_count: usize) -> Self {
        Self {
            worker_count: worker_count.clamp(1, 32),
        }
    }

    pub fn worker_count(&self) -> usize {
        self.worker_count
    }

    /// Encodes a slice of chunks into Bedrock v8 network payloads in parallel across CPU cores.
    /// Falls back to inline execution for small batches (`<= 2`) to avoid thread-spawn overhead.
    pub fn encode_chunks_parallel(&self, chunks: &[Chunk]) -> Vec<(ChunkPos, u32, Vec<u8>)> {
        if chunks.len() <= 2 || self.worker_count <= 1 {
            return chunks
                .iter()
                .map(|c| {
                    let (sc, payload) = c.encode_network_payload();
                    (c.pos, sc, payload)
                })
                .collect();
        }

        let threads = self.worker_count.min(chunks.len());
        let batch_size = chunks.len().div_ceil(threads);
        let mut results: Vec<(ChunkPos, u32, Vec<u8>)> = Vec::with_capacity(chunks.len());

        thread::scope(|s| {
            let mut handles = Vec::with_capacity(threads);
            for slice in chunks.chunks(batch_size) {
                handles.push(s.spawn(move || {
                    let mut local = Vec::with_capacity(slice.len());
                    for c in slice {
                        let (sc, payload) = c.encode_network_payload();
                        local.push((c.pos, sc, payload));
                    }
                    local
                }));
            }
            for h in handles {
                if let Ok(part) = h.join() {
                    results.extend(part);
                }
            }
        });

        results
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bedrust_world::{ChunkGenerator, FlatWorldGenerator};

    #[test]
    fn encodes_chunks_in_parallel_matching_single_threaded_output() {
        let gen = FlatWorldGenerator;
        let chunks: Vec<Chunk> = (0..16)
            .map(|i| gen.generate(ChunkPos { x: i, z: -i }))
            .collect();

        let single = ParallelExecutor::with_workers(1).encode_chunks_parallel(&chunks);
        let multi = ParallelExecutor::with_workers(4).encode_chunks_parallel(&chunks);

        assert_eq!(single.len(), 16);
        assert_eq!(single, multi);
    }
}
