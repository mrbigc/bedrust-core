use std::fs;
use std::path::Path;

use crate::StorageError;

/// Maximum `level.dat` file size accepted (4 MiB) to guard against malformed files.
const MAX_LEVEL_DAT_BYTES: usize = 4 * 1024 * 1024;
/// Maximum NBT nesting depth when scanning Vanilla Bedrock `level.dat`.
const MAX_NBT_DEPTH: usize = 32;

/// Metadata extracted from a Vanilla Minecraft Bedrock Edition `level.dat` file
/// (8-byte LE header `[storage_version: u32, payload_len: u32]` + Little-Endian NBT compound).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VanillaLevelDat {
    pub storage_version: u32,
    pub level_name: String,
    pub spawn_x: i32,
    pub spawn_y: i32,
    pub spawn_z: i32,
    pub world_time: i64,
    pub game_type: i32,
    pub random_seed: i64,
    pub has_leveldb_dir: bool,
}

impl Default for VanillaLevelDat {
    fn default() -> Self {
        Self {
            storage_version: 10,
            level_name: String::new(),
            spawn_x: 0,
            spawn_y: 6,
            spawn_z: 0,
            world_time: 6000,
            game_type: 0,
            random_seed: 0,
            has_leveldb_dir: false,
        }
    }
}

/// Checks if `world_dir` contains a Vanilla Bedrock `level.dat` and parses its root metadata.
pub fn load_vanilla_level_dat(world_dir: &Path) -> Result<Option<VanillaLevelDat>, StorageError> {
    let dat_path = world_dir.join("level.dat");
    if !dat_path.is_file() {
        return Ok(None);
    }
    let bytes = fs::read(&dat_path)?;
    if bytes.len() > MAX_LEVEL_DAT_BYTES {
        return Err(StorageError::CorruptedData(format!(
            "level.dat exceeds {} bytes",
            MAX_LEVEL_DAT_BYTES
        )));
    }
    let mut parsed = parse_level_dat_bytes(&bytes)?;
    parsed.has_leveldb_dir = world_dir.join("db").is_dir();
    Ok(Some(parsed))
}

/// Parses raw Vanilla Bedrock `level.dat` bytes into `VanillaLevelDat`.
pub fn parse_level_dat_bytes(bytes: &[u8]) -> Result<VanillaLevelDat, StorageError> {
    if bytes.len() < 11 {
        return Err(StorageError::CorruptedData(
            "level.dat too short for Bedrock header".to_string(),
        ));
    }
    let storage_version = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let payload_len = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    let payload_end = 8usize.saturating_add(payload_len).min(bytes.len());
    let mut r = NbtLeReader {
        buf: &bytes[8..payload_end],
        pos: 0,
    };

    let root_tag = r.read_u8()?;
    if root_tag != 0x0A {
        return Err(StorageError::CorruptedData(format!(
            "expected root TAG_Compound (0x0A), got 0x{:02x}",
            root_tag
        )));
    }
    let _root_name = r.read_string()?;

    let mut out = VanillaLevelDat {
        storage_version,
        ..VanillaLevelDat::default()
    };

    loop {
        let tag_type = r.read_u8()?;
        if tag_type == 0x00 {
            break;
        }
        let name = r.read_string()?;
        match (tag_type, name.as_str()) {
            (0x08, "LevelName") => out.level_name = r.read_string()?,
            (0x03, "SpawnX") => out.spawn_x = r.read_i32_le()?,
            (0x03, "SpawnY") => out.spawn_y = r.read_i32_le()?,
            (0x03, "SpawnZ") => out.spawn_z = r.read_i32_le()?,
            (0x03, "GameType") => out.game_type = r.read_i32_le()?,
            (0x04, "Time") => out.world_time = r.read_i64_le()?,
            (0x04, "RandomSeed") => out.random_seed = r.read_i64_le()?,
            _ => r.skip_payload(tag_type, 0)?,
        }
    }

    Ok(out)
}

struct NbtLeReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> NbtLeReader<'a> {
    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], StorageError> {
        let end = self.pos.saturating_add(len);
        if end > self.buf.len() {
            return Err(StorageError::CorruptedData(
                "unexpected EOF in level.dat NBT".to_string(),
            ));
        }
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    fn read_u8(&mut self) -> Result<u8, StorageError> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16_le(&mut self) -> Result<u16, StorageError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_i32_le(&mut self) -> Result<i32, StorageError> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i64_le(&mut self) -> Result<i64, StorageError> {
        let b = self.read_bytes(8)?;
        Ok(i64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn read_string(&mut self) -> Result<String, StorageError> {
        let len = self.read_u16_le()? as usize;
        let bytes = self.read_bytes(len)?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }

    fn skip_payload(&mut self, tag_type: u8, depth: usize) -> Result<(), StorageError> {
        if depth > MAX_NBT_DEPTH {
            return Err(StorageError::CorruptedData(
                "NBT nesting depth exceeded in level.dat".to_string(),
            ));
        }
        match tag_type {
            0x00 => Ok(()),
            0x01 => {
                self.read_bytes(1)?;
                Ok(())
            }
            0x02 => {
                self.read_bytes(2)?;
                Ok(())
            }
            0x03 | 0x05 => {
                self.read_bytes(4)?;
                Ok(())
            }
            0x04 | 0x06 => {
                self.read_bytes(8)?;
                Ok(())
            }
            0x07 => {
                let n = self.read_i32_le()?.max(0) as usize;
                self.read_bytes(n)?;
                Ok(())
            }
            0x08 => {
                let len = self.read_u16_le()? as usize;
                self.read_bytes(len)?;
                Ok(())
            }
            0x09 => {
                let elem_type = self.read_u8()?;
                let n = self.read_i32_le()?.max(0) as usize;
                for _ in 0..n {
                    self.skip_payload(elem_type, depth + 1)?;
                }
                Ok(())
            }
            0x0A => {
                loop {
                    let t = self.read_u8()?;
                    if t == 0x00 {
                        break;
                    }
                    let _ = self.read_string()?;
                    self.skip_payload(t, depth + 1)?;
                }
                Ok(())
            }
            0x0B => {
                let n = self.read_i32_le()?.max(0) as usize;
                self.read_bytes(n.saturating_mul(4))?;
                Ok(())
            }
            0x0C => {
                let n = self.read_i32_le()?.max(0) as usize;
                self.read_bytes(n.saturating_mul(8))?;
                Ok(())
            }
            other => Err(StorageError::CorruptedData(format!(
                "unknown NBT tag 0x{:02x} in level.dat",
                other
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vanilla_bedrock_level_dat_fields() {
        let mut nbt = Vec::new();
        // Root TAG_Compound ("")
        nbt.push(0x0A);
        nbt.extend_from_slice(&0u16.to_le_bytes());
        // TAG_String "LevelName" = "Vanilla Plains"
        nbt.push(0x08);
        nbt.extend_from_slice(&9u16.to_le_bytes());
        nbt.extend_from_slice(b"LevelName");
        nbt.extend_from_slice(&14u16.to_le_bytes());
        nbt.extend_from_slice(b"Vanilla Plains");
        // TAG_Int "SpawnX" = 12, "SpawnY" = 64, "SpawnZ" = -8
        for (name, val) in [("SpawnX", 12i32), ("SpawnY", 64i32), ("SpawnZ", -8i32)] {
            nbt.push(0x03);
            nbt.extend_from_slice(&(name.len() as u16).to_le_bytes());
            nbt.extend_from_slice(name.as_bytes());
            nbt.extend_from_slice(&val.to_le_bytes());
        }
        // TAG_Long "Time" = 12000
        nbt.push(0x04);
        nbt.extend_from_slice(&4u16.to_le_bytes());
        nbt.extend_from_slice(b"Time");
        nbt.extend_from_slice(&12000i64.to_le_bytes());
        // End root
        nbt.push(0x00);

        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(&10u32.to_le_bytes());
        file_bytes.extend_from_slice(&(nbt.len() as u32).to_le_bytes());
        file_bytes.extend_from_slice(&nbt);

        let parsed = parse_level_dat_bytes(&file_bytes).unwrap();
        assert_eq!(parsed.storage_version, 10);
        assert_eq!(parsed.level_name, "Vanilla Plains");
        assert_eq!(
            (parsed.spawn_x, parsed.spawn_y, parsed.spawn_z),
            (12, 64, -8)
        );
        assert_eq!(parsed.world_time, 12000);
    }
}
