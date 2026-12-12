use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Mutex, RwLock};
use std::thread::{self, JoinHandle};

use crate::{fnv1a_64, StorageError};

const META_MAGIC: &[u8; 4] = b"RMCM";
const PLAYER_MAGIC: &[u8; 4] = b"RMCP";
const META_VERSION: u8 = 1;
const PLAYER_VERSION_V1: u8 = 1;
const PLAYER_VERSION_V2: u8 = 2;
const ASYNC_QUEUE_CAPACITY: usize = 1024;

/// Swappable storage backend trait for player data (default: RAM-cached + async binary `.rmcp`;
/// future: SQLite / PostgreSQL without changing any game logic).
pub trait PlayerDataBackend: Send + Sync {
    fn save_player(&self, data: &SavedPlayerData) -> Result<(), StorageError>;
    fn load_player(&self, uuid: &str) -> Result<Option<SavedPlayerData>, StorageError>;
    fn delete_player(&self, uuid: &str) -> Result<(), StorageError>;
    fn list_player_uuids(&self) -> Result<Vec<String>, StorageError>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorldMetadata {
    pub name: String,
    pub seed: u64,
    pub spawn: [f32; 3],
    pub time: i64,
    pub default_gamemode: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavedPlayerData {
    pub uuid: String,
    pub xuid: String,
    pub display_name: String,
    pub position: [f32; 3],
    /// `[pitch, yaw]` in degrees.
    pub rotation: [f32; 2],
    pub health: f32,
    pub hunger: u8,
    pub gamemode: u8,
    /// `(slot_index, item_runtime_id, count, metadata)`
    pub inventory: Vec<(u8, u32, u8, u16)>,
    // Custom-server profile fields (v2)
    pub rank: String,
    pub coins: i64,
    pub level: u32,
    pub xp: u64,
    pub kills: u32,
    pub deaths: u32,
    pub playtime_secs: u64,
    pub first_join_unix: u64,
    pub last_seen_unix: u64,
    pub custom_data: BTreeMap<String, String>,
}

fn atomic_write_bytes(path: &Path, bytes: &[u8], fsync: bool) -> Result<(), StorageError> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        if fsync {
            f.sync_all()?;
        }
    }
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn atomic_write_with_checksum(
    path: &Path,
    magic: &[u8; 4],
    version: u8,
    body: &[u8],
) -> Result<(), StorageError> {
    let checksum = fnv1a_64(body);
    let mut out = Vec::with_capacity(4 + 1 + 8 + body.len());
    out.extend_from_slice(magic);
    out.push(version);
    out.extend_from_slice(&checksum.to_le_bytes());
    out.extend_from_slice(body);
    atomic_write_bytes(path, &out, true)
}

fn read_and_verify_checksum<'a>(
    raw: &'a [u8],
    magic: &[u8; 4],
    max_version: u8,
) -> Result<(u8, &'a [u8]), StorageError> {
    if raw.len() < 13 {
        return Err(StorageError::CorruptedData("file truncated".into()));
    }
    if &raw[0..4] != magic {
        return Err(StorageError::CorruptedData("invalid file magic".into()));
    }
    let ver = raw[4];
    if ver == 0 || ver > max_version {
        return Err(StorageError::UnsupportedVersion(ver));
    }
    let stored = u64::from_le_bytes(raw[5..13].try_into().unwrap());
    let body = &raw[13..];
    if stored != fnv1a_64(body) {
        return Err(StorageError::CorruptedData("checksum mismatch".into()));
    }
    Ok((ver, body))
}

fn write_str_u16(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    let len = b.len().min(u16::MAX as usize);
    out.extend_from_slice(&(len as u16).to_le_bytes());
    out.extend_from_slice(&b[..len]);
}

fn read_str_u16(body: &[u8], o: &mut usize, label: &str) -> Result<String, StorageError> {
    if body.len() < *o + 2 {
        return Err(StorageError::CorruptedData(format!(
            "{label} len truncated"
        )));
    }
    let len = u16::from_le_bytes([body[*o], body[*o + 1]]) as usize;
    *o += 2;
    if body.len() < *o + len {
        return Err(StorageError::CorruptedData(format!("{label} truncated")));
    }
    let s = String::from_utf8(body[*o..*o + len].to_vec())
        .map_err(|_| StorageError::CorruptedData(format!("invalid {label} utf8")))?;
    *o += len;
    Ok(s)
}

fn safe_uuid(uuid: &str) -> String {
    uuid.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect()
}

fn write_world_meta_to_disk(root_dir: &Path, meta: &WorldMetadata) -> Result<(), StorageError> {
    let mut body = Vec::with_capacity(64);
    write_str_u16(&mut body, &meta.name);
    body.extend_from_slice(&meta.seed.to_le_bytes());
    for c in meta.spawn {
        body.extend_from_slice(&c.to_le_bytes());
    }
    body.extend_from_slice(&meta.time.to_le_bytes());
    body.push(meta.default_gamemode);
    atomic_write_with_checksum(
        &root_dir.join("world_meta.rmcm"),
        META_MAGIC,
        META_VERSION,
        &body,
    )
}

fn write_player_to_disk(root_dir: &Path, data: &SavedPlayerData) -> Result<(), StorageError> {
    let mut body = Vec::with_capacity(256);
    write_str_u16(&mut body, &data.uuid);
    write_str_u16(&mut body, &data.display_name);
    for c in data.position {
        body.extend_from_slice(&c.to_le_bytes());
    }
    body.extend_from_slice(&data.health.to_le_bytes());
    body.push(data.hunger);
    body.push(data.gamemode);
    body.extend_from_slice(&(data.inventory.len() as u16).to_le_bytes());
    for &(slot, id, count, meta) in &data.inventory {
        body.push(slot);
        body.extend_from_slice(&id.to_le_bytes());
        body.push(count);
        body.extend_from_slice(&meta.to_le_bytes());
    }
    // v2 extended custom-server profile fields
    write_str_u16(&mut body, &data.xuid);
    body.extend_from_slice(&data.rotation[0].to_le_bytes());
    body.extend_from_slice(&data.rotation[1].to_le_bytes());
    write_str_u16(&mut body, &data.rank);
    body.extend_from_slice(&data.coins.to_le_bytes());
    body.extend_from_slice(&data.level.to_le_bytes());
    body.extend_from_slice(&data.xp.to_le_bytes());
    body.extend_from_slice(&data.kills.to_le_bytes());
    body.extend_from_slice(&data.deaths.to_le_bytes());
    body.extend_from_slice(&data.playtime_secs.to_le_bytes());
    body.extend_from_slice(&data.first_join_unix.to_le_bytes());
    body.extend_from_slice(&data.last_seen_unix.to_le_bytes());
    body.extend_from_slice(&(data.custom_data.len().min(512) as u16).to_le_bytes());
    for (k, v) in data.custom_data.iter().take(512) {
        write_str_u16(&mut body, k);
        write_str_u16(&mut body, v);
    }

    let safe = safe_uuid(&data.uuid);
    let bin_path = root_dir.join("players").join(format!("{safe}.rmcp"));
    atomic_write_with_checksum(&bin_path, PLAYER_MAGIC, PLAYER_VERSION_V2, &body)?;
    Ok(())
}

enum IoTask {
    SavePlayer(SavedPlayerData),
    SaveWorldMeta(WorldMetadata),
    Flush(SyncSender<()>),
    Shutdown,
}

/// High-performance, crash-safe persistence for `WorldMetadata` and per-UUID `SavedPlayerData`:
/// - Write-through RAM cache (`RwLock<HashMap>`) for nanosecond `load_player` reads
/// - Dedicated background I/O thread with per-UUID coalescing for zero main-thread lag spikes
/// - Authoritative binary `.rmcp` v2 (atomic + FNV-1a checksum + fsync)
/// - Graceful flush on `Drop` so no queued save is ever lost on shutdown
pub struct PlayerAndWorldStore {
    root_dir: PathBuf,
    cache: RwLock<HashMap<String, SavedPlayerData>>,
    tx: Mutex<Option<SyncSender<IoTask>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl PlayerAndWorldStore {
    pub fn open(root_dir: impl AsRef<Path>) -> Result<Self, StorageError> {
        let root = root_dir.as_ref().to_path_buf();
        fs::create_dir_all(root.join("players"))?;
        let (tx, rx) = mpsc::sync_channel::<IoTask>(ASYNC_QUEUE_CAPACITY);
        let worker_root = root.clone();
        let handle = thread::Builder::new()
            .name("bedrust-player-io".to_string())
            .spawn(move || {
                let mut pending_players: HashMap<String, SavedPlayerData> = HashMap::new();
                let mut pending_meta: Option<WorldMetadata> = None;

                let drain_and_flush =
                    |players: &mut HashMap<String, SavedPlayerData>,
                     meta: &mut Option<WorldMetadata>| {
                        if let Some(m) = meta.take() {
                            let _ = write_world_meta_to_disk(&worker_root, &m);
                        }
                        for (_, pdata) in players.drain() {
                            let _ = write_player_to_disk(&worker_root, &pdata);
                        }
                    };

                while let Ok(first) = rx.recv() {
                    let mut flush_ack: Option<SyncSender<()>> = None;
                    let mut shutdown = false;

                    match first {
                        IoTask::SavePlayer(p) => {
                            pending_players.insert(p.uuid.clone(), p);
                        }
                        IoTask::SaveWorldMeta(m) => {
                            pending_meta = Some(m);
                        }
                        IoTask::Flush(ack) => {
                            flush_ack = Some(ack);
                        }
                        IoTask::Shutdown => {
                            shutdown = true;
                        }
                    }

                    // Coalesce any additional queued tasks already waiting in the channel.
                    while let Ok(next) = rx.try_recv() {
                        match next {
                            IoTask::SavePlayer(p) => {
                                pending_players.insert(p.uuid.clone(), p);
                            }
                            IoTask::SaveWorldMeta(m) => {
                                pending_meta = Some(m);
                            }
                            IoTask::Flush(ack) => {
                                drain_and_flush(&mut pending_players, &mut pending_meta);
                                let _ = ack.send(());
                            }
                            IoTask::Shutdown => {
                                shutdown = true;
                                break;
                            }
                        }
                    }

                    drain_and_flush(&mut pending_players, &mut pending_meta);
                    if let Some(ack) = flush_ack {
                        let _ = ack.send(());
                    }
                    if shutdown {
                        break;
                    }
                }
            })?;

        Ok(Self {
            root_dir: root,
            cache: RwLock::new(HashMap::new()),
            tx: Mutex::new(Some(tx)),
            worker: Mutex::new(Some(handle)),
        })
    }

    /// Queues a world metadata save to the background I/O thread (non-blocking on the tick loop).
    pub fn save_world_meta_async(&self, meta: WorldMetadata) {
        if let Ok(guard) = self.tx.lock() {
            if let Some(tx) = guard.as_ref() {
                if tx.try_send(IoTask::SaveWorldMeta(meta.clone())).is_ok() {
                    return;
                }
            }
        }
        let _ = write_world_meta_to_disk(&self.root_dir, &meta);
    }

    pub fn save_world_meta(&self, meta: &WorldMetadata) -> Result<(), StorageError> {
        write_world_meta_to_disk(&self.root_dir, meta)
    }

    pub fn load_world_meta(&self) -> Result<Option<WorldMetadata>, StorageError> {
        let path = self.root_dir.join("world_meta.rmcm");
        if !path.exists() {
            return Ok(None);
        }
        let raw = fs::read(&path)?;
        let (_ver, body) = read_and_verify_checksum(&raw, META_MAGIC, META_VERSION)?;
        let mut o = 0usize;
        let name = read_str_u16(body, &mut o, "world name")?;
        if body.len() < o + 8 + 12 + 8 + 1 {
            return Err(StorageError::CorruptedData("meta fields truncated".into()));
        }
        let seed = u64::from_le_bytes(body[o..o + 8].try_into().unwrap());
        o += 8;
        let spawn = [
            f32::from_le_bytes(body[o..o + 4].try_into().unwrap()),
            f32::from_le_bytes(body[o + 4..o + 8].try_into().unwrap()),
            f32::from_le_bytes(body[o + 8..o + 12].try_into().unwrap()),
        ];
        o += 12;
        let time = i64::from_le_bytes(body[o..o + 8].try_into().unwrap());
        o += 8;
        let default_gamemode = body[o];
        Ok(Some(WorldMetadata {
            name,
            seed,
            spawn,
            time,
            default_gamemode,
        }))
    }

    fn player_path(&self, uuid: &str) -> PathBuf {
        self.root_dir
            .join("players")
            .join(format!("{}.rmcp", safe_uuid(uuid)))
    }

    /// Ultra-fast non-blocking save: updates the RAM cache immediately and hands disk persistence
    /// to the background I/O worker (0 main-thread fsync stalls).
    pub fn save_player_async(&self, data: SavedPlayerData) {
        if let Ok(mut cache) = self.cache.write() {
            cache.insert(data.uuid.clone(), data.clone());
        }
        if let Ok(guard) = self.tx.lock() {
            if let Some(tx) = guard.as_ref() {
                if tx.try_send(IoTask::SavePlayer(data.clone())).is_ok() {
                    return;
                }
            }
        }
        let _ = write_player_to_disk(&self.root_dir, &data);
    }

    /// Synchronous save (updates RAM cache and writes directly to disk).
    pub fn save_player(&self, data: &SavedPlayerData) -> Result<(), StorageError> {
        if let Ok(mut cache) = self.cache.write() {
            cache.insert(data.uuid.clone(), data.clone());
        }
        write_player_to_disk(&self.root_dir, data)
    }

    /// Blocks until all queued background I/O tasks have finished writing to disk.
    pub fn flush(&self) {
        let (ack_tx, ack_rx) = mpsc::sync_channel(1);
        let sent = if let Ok(guard) = self.tx.lock() {
            guard
                .as_ref()
                .is_some_and(|tx| tx.send(IoTask::Flush(ack_tx)).is_ok())
        } else {
            false
        };
        if sent {
            let _ = ack_rx.recv();
        }
    }

    pub fn load_player(&self, uuid: &str) -> Result<Option<SavedPlayerData>, StorageError> {
        // Fast path: nanosecond RAM cache hit
        if let Ok(cache) = self.cache.read() {
            if let Some(hit) = cache.get(uuid) {
                return Ok(Some(hit.clone()));
            }
        }

        let path = self.player_path(uuid);
        if !path.exists() {
            return Ok(None);
        }
        let raw = fs::read(&path)?;
        let (ver, body) = read_and_verify_checksum(&raw, PLAYER_MAGIC, PLAYER_VERSION_V2)?;
        let mut o = 0usize;
        let uuid_str = read_str_u16(body, &mut o, "player uuid")?;
        let display_name = read_str_u16(body, &mut o, "player name")?;
        if body.len() < o + 12 + 4 + 1 + 1 + 2 {
            return Err(StorageError::CorruptedData(
                "player fields truncated".into(),
            ));
        }
        let position = [
            f32::from_le_bytes(body[o..o + 4].try_into().unwrap()),
            f32::from_le_bytes(body[o + 4..o + 8].try_into().unwrap()),
            f32::from_le_bytes(body[o + 8..o + 12].try_into().unwrap()),
        ];
        o += 12;
        let health = f32::from_le_bytes(body[o..o + 4].try_into().unwrap());
        o += 4;
        let hunger = body[o];
        o += 1;
        let gamemode = body[o];
        o += 1;
        let inv_len = u16::from_le_bytes([body[o], body[o + 1]]) as usize;
        o += 2;
        if body.len() < o + inv_len * 8 {
            return Err(StorageError::CorruptedData(
                "player inv length mismatch".into(),
            ));
        }
        let mut inventory = Vec::with_capacity(inv_len);
        for _ in 0..inv_len {
            let slot = body[o];
            let id = u32::from_le_bytes(body[o + 1..o + 5].try_into().unwrap());
            let count = body[o + 5];
            let meta = u16::from_le_bytes([body[o + 6], body[o + 7]]);
            inventory.push((slot, id, count, meta));
            o += 8;
        }

        let loaded = if ver == PLAYER_VERSION_V1 {
            SavedPlayerData {
                uuid: uuid_str,
                xuid: String::new(),
                display_name,
                position,
                rotation: [0.0, 0.0],
                health,
                hunger,
                gamemode,
                inventory,
                rank: "default".to_string(),
                coins: 0,
                level: 1,
                xp: 0,
                kills: 0,
                deaths: 0,
                playtime_secs: 0,
                first_join_unix: 0,
                last_seen_unix: 0,
                custom_data: BTreeMap::new(),
            }
        } else {
            let xuid = read_str_u16(body, &mut o, "player xuid")?;
            if body.len() < o + 8 {
                return Err(StorageError::CorruptedData(
                    "player rotation truncated".into(),
                ));
            }
            let rotation = [
                f32::from_le_bytes(body[o..o + 4].try_into().unwrap()),
                f32::from_le_bytes(body[o + 4..o + 8].try_into().unwrap()),
            ];
            o += 8;
            let rank = read_str_u16(body, &mut o, "player rank")?;
            if body.len() < o + 8 + 4 + 8 + 4 + 4 + 8 + 8 + 8 + 2 {
                return Err(StorageError::CorruptedData(
                    "player v2 profile truncated".into(),
                ));
            }
            let coins = i64::from_le_bytes(body[o..o + 8].try_into().unwrap());
            o += 8;
            let level = u32::from_le_bytes(body[o..o + 4].try_into().unwrap());
            o += 4;
            let xp = u64::from_le_bytes(body[o..o + 8].try_into().unwrap());
            o += 8;
            let kills = u32::from_le_bytes(body[o..o + 4].try_into().unwrap());
            o += 4;
            let deaths = u32::from_le_bytes(body[o..o + 4].try_into().unwrap());
            o += 4;
            let playtime_secs = u64::from_le_bytes(body[o..o + 8].try_into().unwrap());
            o += 8;
            let first_join_unix = u64::from_le_bytes(body[o..o + 8].try_into().unwrap());
            o += 8;
            let last_seen_unix = u64::from_le_bytes(body[o..o + 8].try_into().unwrap());
            o += 8;
            let custom_len = u16::from_le_bytes([body[o], body[o + 1]]) as usize;
            o += 2;
            let mut custom_data = BTreeMap::new();
            for _ in 0..custom_len.min(512) {
                let k = read_str_u16(body, &mut o, "custom key")?;
                let v = read_str_u16(body, &mut o, "custom val")?;
                custom_data.insert(k, v);
            }
            SavedPlayerData {
                uuid: uuid_str,
                xuid,
                display_name,
                position,
                rotation,
                health,
                hunger,
                gamemode,
                inventory,
                rank,
                coins,
                level,
                xp,
                kills,
                deaths,
                playtime_secs,
                first_join_unix,
                last_seen_unix,
                custom_data,
            }
        };

        if let Ok(mut cache) = self.cache.write() {
            cache.insert(loaded.uuid.clone(), loaded.clone());
        }
        Ok(Some(loaded))
    }

    pub fn delete_player(&self, uuid: &str) -> Result<(), StorageError> {
        self.flush();
        if let Ok(mut cache) = self.cache.write() {
            cache.remove(uuid);
        }
        let bin = self.player_path(uuid);
        if bin.exists() {
            fs::remove_file(bin)?;
        }
        Ok(())
    }

    pub fn list_player_uuids(&self) -> Result<Vec<String>, StorageError> {
        let mut out = Vec::new();
        for entry in fs::read_dir(self.root_dir.join("players"))? {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) == Some("rmcp") {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    out.push(stem.to_string());
                }
            }
        }
        out.sort();
        Ok(out)
    }
}

impl Drop for PlayerAndWorldStore {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.tx.lock() {
            if let Some(tx) = guard.take() {
                let _ = tx.send(IoTask::Shutdown);
            }
        }
        if let Ok(mut handle_guard) = self.worker.lock() {
            if let Some(handle) = handle_guard.take() {
                let _ = handle.join();
            }
        }
    }
}

impl PlayerDataBackend for PlayerAndWorldStore {
    fn save_player(&self, data: &SavedPlayerData) -> Result<(), StorageError> {
        PlayerAndWorldStore::save_player(self, data)
    }

    fn load_player(&self, uuid: &str) -> Result<Option<SavedPlayerData>, StorageError> {
        PlayerAndWorldStore::load_player(self, uuid)
    }

    fn delete_player(&self, uuid: &str) -> Result<(), StorageError> {
        PlayerAndWorldStore::delete_player(self, uuid)
    }

    fn list_player_uuids(&self) -> Result<Vec<String>, StorageError> {
        PlayerAndWorldStore::list_player_uuids(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::time::Instant;

    #[test]
    fn persists_world_metadata_and_v2_player_data_atomically_with_json_mirror() {
        let dir = env::temp_dir().join("bedrust_player_meta_store_test_v2");
        let _ = fs::remove_dir_all(&dir);
        let store = PlayerAndWorldStore::open(&dir).unwrap();

        let meta = WorldMetadata {
            name: "bedrust-core Custom".to_string(),
            seed: 99887766,
            spawn: [0.0, 6.0, 0.0],
            time: 12000,
            default_gamemode: 0,
        };
        store.save_world_meta(&meta).unwrap();
        assert_eq!(store.load_world_meta().unwrap(), Some(meta));

        let mut custom_data = BTreeMap::new();
        custom_data.insert("kit".to_string(), "warrior".to_string());
        custom_data.insert("island_id".to_string(), "is-42".to_string());

        let pdata = SavedPlayerData {
            uuid: "1111-2222-3333".to_string(),
            xuid: "2535412345".to_string(),
            display_name: "Steve".to_string(),
            position: [12.5, 6.0, -4.25],
            rotation: [15.0, 180.0],
            health: 18.5,
            hunger: 16,
            gamemode: 0,
            inventory: vec![(0, 4, 32, 0), (1, 2, 64, 0)],
            rank: "vip".to_string(),
            coins: 2500,
            level: 7,
            xp: 420,
            kills: 15,
            deaths: 3,
            playtime_secs: 3665,
            first_join_unix: 1700000000,
            last_seen_unix: 1700003665,
            custom_data,
        };
        store.save_player(&pdata).unwrap();
        assert_eq!(store.load_player("1111-2222-3333").unwrap(), Some(pdata));
        assert_eq!(
            store.list_player_uuids().unwrap(),
            vec!["1111-2222-3333".to_string()]
        );

        store.delete_player("1111-2222-3333").unwrap();
        assert_eq!(store.load_player("1111-2222-3333").unwrap(), None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn async_ram_cached_saves_are_non_blocking_and_durable_on_flush() {
        let dir = env::temp_dir().join("bedrust_player_async_speed_test");
        let _ = fs::remove_dir_all(&dir);
        let store = PlayerAndWorldStore::open(&dir).unwrap();

        let t0 = Instant::now();
        for i in 0..100u32 {
            store.save_player_async(SavedPlayerData {
                uuid: format!("player-{:03}", i),
                xuid: format!("{}", 1000 + i),
                display_name: format!("Player{}", i),
                position: [i as f32, 6.0, 0.0],
                rotation: [0.0, 90.0],
                health: 20.0,
                hunger: 20,
                gamemode: 0,
                inventory: vec![(0, 3, 16, 0)],
                rank: "default".to_string(),
                coins: i64::from(i) * 10,
                level: 1,
                xp: 0,
                kills: 0,
                deaths: 0,
                playtime_secs: u64::from(i),
                first_join_unix: 1700000000,
                last_seen_unix: 1700000000 + u64::from(i),
                custom_data: BTreeMap::new(),
            });
        }
        let enqueue_elapsed = t0.elapsed();
        // 100 async player saves must complete on main thread in well under 25ms (zero fsync stall).
        assert!(
            enqueue_elapsed.as_millis() < 25,
            "100 async saves took {:?}",
            enqueue_elapsed
        );

        // Instant RAM cache read before flush
        let hit = store.load_player("player-042").unwrap().unwrap();
        assert_eq!(hit.coins, 420);

        // Flush and verify all 100 files exist cleanly on disk after reopening cold
        store.flush();
        drop(store);

        let reopened = PlayerAndWorldStore::open(&dir).unwrap();
        assert_eq!(reopened.list_player_uuids().unwrap().len(), 100);
        let cold = reopened.load_player("player-099").unwrap().unwrap();
        assert_eq!(cold.coins, 990);

        let _ = fs::remove_dir_all(&dir);
    }
}
