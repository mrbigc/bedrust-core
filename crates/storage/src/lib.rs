pub mod player_store;
pub mod vanilla_level;

use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

pub use player_store::{PlayerAndWorldStore, PlayerDataBackend, SavedPlayerData, WorldMetadata};
pub use vanilla_level::{load_vanilla_level_dat, parse_level_dat_bytes, VanillaLevelDat};

use bedrust_block::BLOCK_AIR;
use bedrust_chunk::{Chunk, ChunkPos, OVERWORLD_MIN_Y, OVERWORLD_SUBCHUNK_COUNT, SUBCHUNK_DIM};

const CHUNK_MAGIC: &[u8; 4] = b"RMCK";
const CHUNK_FORMAT_VERSION: u8 = 1;

#[derive(Debug)]
pub enum StorageError {
    Io(io::Error),
    CorruptedData(String),
    UnsupportedVersion(u8),
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "storage I/O error: {}", e),
            Self::CorruptedData(msg) => write!(f, "corrupted storage data: {}", msg),
            Self::UnsupportedVersion(v) => write!(f, "unsupported chunk storage version {}", v),
        }
    }
}

impl std::error::Error for StorageError {}

impl From<io::Error> for StorageError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// Abstract chunk persistence backend (decoupled from world logic).
pub trait ChunkStore {
    fn save_chunk(&self, chunk: &Chunk) -> Result<(), StorageError>;
    fn load_chunk(&self, pos: ChunkPos) -> Result<Option<Chunk>, StorageError>;
    fn delete_chunk(&self, pos: ChunkPos) -> Result<bool, StorageError>;
}

pub(crate) fn fnv1a_64(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in data {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

enum ChunkIoMsg {
    Save(ChunkPos, Vec<u8>),
    Flush(Sender<()>),
    Shutdown,
}

/// Crash-safe filesystem chunk store using atomic write-sync-rename, FNV-1a 64-bit
/// integrity checksums, and a non-blocking coalesced background writer thread.
pub struct FileChunkStore {
    root_dir: PathBuf,
    tx: Sender<ChunkIoMsg>,
    worker: Option<JoinHandle<()>>,
}

impl FileChunkStore {
    pub fn open(root_dir: impl AsRef<Path>) -> Result<Self, StorageError> {
        let root_dir = root_dir.as_ref().to_path_buf();
        fs::create_dir_all(&root_dir)?;
        let (tx, rx) = mpsc::channel::<ChunkIoMsg>();
        let worker_root = root_dir.clone();
        let worker = thread::Builder::new()
            .name("bedrust-chunk-io".to_string())
            .spawn(move || {
                let mut pending: HashMap<ChunkPos, Vec<u8>> = HashMap::new();
                while let Ok(msg) = rx.recv() {
                    let mut flush_ack: Option<Sender<()>> = None;
                    let mut shutting_down = false;
                    match msg {
                        ChunkIoMsg::Save(pos, bytes) => {
                            pending.insert(pos, bytes);
                        }
                        ChunkIoMsg::Flush(ack) => {
                            flush_ack = Some(ack);
                        }
                        ChunkIoMsg::Shutdown => {
                            shutting_down = true;
                        }
                    }
                    // Coalesce burst writes for the same ChunkPos before hitting disk.
                    while let Ok(next) = rx.try_recv() {
                        match next {
                            ChunkIoMsg::Save(pos, bytes) => {
                                pending.insert(pos, bytes);
                            }
                            ChunkIoMsg::Flush(ack) => {
                                if let Some(prev) = flush_ack.replace(ack) {
                                    let _ = prev.send(());
                                }
                            }
                            ChunkIoMsg::Shutdown => {
                                shutting_down = true;
                            }
                        }
                    }
                    for (pos, bytes) in pending.drain() {
                        let _ = Self::write_chunk_atomic(&worker_root, pos, &bytes);
                    }
                    if let Some(ack) = flush_ack {
                        let _ = ack.send(());
                    }
                    if shutting_down {
                        break;
                    }
                }
            })?;
        Ok(Self {
            root_dir,
            tx,
            worker: Some(worker),
        })
    }

    fn chunk_path_in(root: &Path, pos: ChunkPos) -> PathBuf {
        root.join(format!("chunk_{}_{}.rmck", pos.x, pos.z))
    }

    fn chunk_path(&self, pos: ChunkPos) -> PathBuf {
        Self::chunk_path_in(&self.root_dir, pos)
    }

    fn write_chunk_atomic(root: &Path, pos: ChunkPos, bytes: &[u8]) -> Result<(), StorageError> {
        let final_path = Self::chunk_path_in(root, pos);
        let tmp_path = final_path.with_extension("rmck.tmp");
        {
            let mut f = File::create(&tmp_path)?;
            f.write_all(bytes)?;
            f.sync_all()?;
        }
        if final_path.exists() {
            let _ = fs::remove_file(&final_path);
        }
        fs::rename(&tmp_path, &final_path)?;
        Ok(())
    }

    /// Non-blocking chunk save: serializes the chunk and hands off atomic disk write
    /// to the background I/O thread (0ms disk wait on the 20 TPS tick thread).
    pub fn save_chunk_async(&self, chunk: &Chunk) {
        let bytes = Self::serialize_chunk(chunk);
        let _ = self.tx.send(ChunkIoMsg::Save(chunk.pos, bytes));
    }

    /// Blocks until all queued async chunk saves are atomically flushed to disk.
    pub fn flush(&self) {
        let (ack_tx, ack_rx) = mpsc::channel();
        if self.tx.send(ChunkIoMsg::Flush(ack_tx)).is_ok() {
            let _ = ack_rx.recv();
        }
    }

    fn serialize_chunk(chunk: &Chunk) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&chunk.pos.x.to_le_bytes());
        body.extend_from_slice(&chunk.pos.z.to_le_bytes());

        // Sparse encoding: store only non-air blocks (x: u8, y: i16 LE, z: u8, runtime_id: u32 LE)
        let mut entries: Vec<(u8, i16, u8, u32)> = Vec::new();
        let max_y = OVERWORLD_MIN_Y + (OVERWORLD_SUBCHUNK_COUNT * SUBCHUNK_DIM) as i32;
        for y in OVERWORLD_MIN_Y..max_y {
            for x in 0..SUBCHUNK_DIM {
                for z in 0..SUBCHUNK_DIM {
                    let b = chunk.get_block(x, y, z);
                    if b != BLOCK_AIR {
                        entries.push((x as u8, y as i16, z as u8, b));
                    }
                }
            }
        }

        body.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for (x, y, z, id) in entries {
            body.push(x);
            body.extend_from_slice(&y.to_le_bytes());
            body.push(z);
            body.extend_from_slice(&id.to_le_bytes());
        }

        let checksum = fnv1a_64(&body);
        let mut file_bytes = Vec::with_capacity(4 + 1 + 8 + body.len());
        file_bytes.extend_from_slice(CHUNK_MAGIC);
        file_bytes.push(CHUNK_FORMAT_VERSION);
        file_bytes.extend_from_slice(&checksum.to_le_bytes());
        file_bytes.extend_from_slice(&body);
        file_bytes
    }

    fn deserialize_chunk(raw: &[u8]) -> Result<Chunk, StorageError> {
        if raw.len() < 4 + 1 + 8 + 12 {
            return Err(StorageError::CorruptedData(
                "chunk file truncated".to_string(),
            ));
        }
        if &raw[0..4] != CHUNK_MAGIC {
            return Err(StorageError::CorruptedData(
                "invalid chunk magic".to_string(),
            ));
        }
        let version = raw[4];
        if version != CHUNK_FORMAT_VERSION {
            return Err(StorageError::UnsupportedVersion(version));
        }
        let stored_checksum = u64::from_le_bytes(raw[5..13].try_into().unwrap());
        let body = &raw[13..];
        let actual_checksum = fnv1a_64(body);
        if stored_checksum != actual_checksum {
            return Err(StorageError::CorruptedData(format!(
                "checksum mismatch: stored=0x{:016x}, actual=0x{:016x}",
                stored_checksum, actual_checksum
            )));
        }

        let cx = i32::from_le_bytes(body[0..4].try_into().unwrap());
        let cz = i32::from_le_bytes(body[4..8].try_into().unwrap());
        let count = u32::from_le_bytes(body[8..12].try_into().unwrap()) as usize;
        let expected_len =
            12usize
                .checked_add(count.checked_mul(8).ok_or_else(|| {
                    StorageError::CorruptedData("entry count overflow".to_string())
                })?)
                .ok_or_else(|| StorageError::CorruptedData("length overflow".to_string()))?;
        if body.len() != expected_len {
            return Err(StorageError::CorruptedData(format!(
                "body length {} != expected {}",
                body.len(),
                expected_len
            )));
        }

        let mut chunk = Chunk::new(ChunkPos { x: cx, z: cz });
        let mut offset = 12;
        for _ in 0..count {
            let x = body[offset] as usize;
            let y = i16::from_le_bytes(body[offset + 1..offset + 3].try_into().unwrap()) as i32;
            let z = body[offset + 3] as usize;
            let id = u32::from_le_bytes(body[offset + 4..offset + 8].try_into().unwrap());
            chunk.set_block(x, y, z, id);
            offset += 8;
        }
        Ok(chunk)
    }
}

impl Drop for FileChunkStore {
    fn drop(&mut self) {
        let _ = self.tx.send(ChunkIoMsg::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl ChunkStore for FileChunkStore {
    fn save_chunk(&self, chunk: &Chunk) -> Result<(), StorageError> {
        let bytes = Self::serialize_chunk(chunk);
        Self::write_chunk_atomic(&self.root_dir, chunk.pos, &bytes)
    }

    fn load_chunk(&self, pos: ChunkPos) -> Result<Option<Chunk>, StorageError> {
        let path = self.chunk_path(pos);
        if !path.exists() {
            return Ok(None);
        }
        let raw = fs::read(&path)?;
        let chunk = Self::deserialize_chunk(&raw)?;
        Ok(Some(chunk))
    }

    fn delete_chunk(&self, pos: ChunkPos) -> Result<bool, StorageError> {
        let path = self.chunk_path(pos);
        if path.exists() {
            fs::remove_file(&path)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bedrust_block::{BLOCK_BEDROCK, BLOCK_DIRT, BLOCK_GRASS};
    use std::env;

    #[test]
    fn saves_reloads_and_detects_on_disk_corruption() {
        let dir = env::temp_dir().join("bedrust_storage_test_v1");
        let _ = fs::remove_dir_all(&dir);
        let store = FileChunkStore::open(&dir).unwrap();

        let pos = ChunkPos { x: -3, z: 7 };
        let mut chunk = Chunk::new(pos);
        chunk.set_block(0, 0, 0, BLOCK_BEDROCK);
        chunk.set_block(5, 4, 9, BLOCK_GRASS);
        chunk.set_block(15, 64, 15, BLOCK_DIRT);

        store.save_chunk(&chunk).unwrap();
        let loaded = store.load_chunk(pos).unwrap().expect("chunk must exist");
        assert_eq!(loaded.pos, pos);
        assert_eq!(loaded.get_block(0, 0, 0), BLOCK_BEDROCK);
        assert_eq!(loaded.get_block(5, 4, 9), BLOCK_GRASS);
        assert_eq!(loaded.get_block(15, 64, 15), BLOCK_DIRT);
        assert_eq!(loaded.get_block(1, 1, 1), BLOCK_AIR);

        // Corrupt 1 byte on disk and verify corruption detection
        let path = store.chunk_path(pos);
        let mut corrupted = fs::read(&path).unwrap();
        let last = corrupted.len() - 1;
        corrupted[last] ^= 0xFF;
        fs::write(&path, &corrupted).unwrap();
        assert!(matches!(
            store.load_chunk(pos),
            Err(StorageError::CorruptedData(_))
        ));

        let _ = fs::remove_dir_all(&dir);
    }
}
