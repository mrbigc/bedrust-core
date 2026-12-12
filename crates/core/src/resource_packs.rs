use std::fs;
use std::path::Path;

use bedrust_protocol::{
    ResourcePackChunkDataPacket, ResourcePackDataInfoPacket, ResourcePackInfoEntry,
};

/// Chunk size used when streaming `.mcpack` / `.zip` resource packs to Bedrock clients (256 KiB).
pub const RESOURCE_PACK_CHUNK_SIZE: usize = 256 * 1024;

#[derive(Debug, Clone)]
pub struct LoadedResourcePack {
    pub uuid: String,
    pub version: String,
    pub pack_id: String,
    pub sha256: [u8; 32],
    pub bytes: Vec<u8>,
}

impl LoadedResourcePack {
    pub fn chunk_count(&self) -> u32 {
        self.bytes.len().div_ceil(RESOURCE_PACK_CHUNK_SIZE) as u32
    }

    pub fn info_entry(&self) -> ResourcePackInfoEntry {
        ResourcePackInfoEntry {
            uuid: self.uuid.clone(),
            version: self.version.clone(),
            size_bytes: self.bytes.len() as u64,
            content_key: String::new(),
            subpack_name: String::new(),
            content_id: self.uuid.clone(),
            has_scripts: false,
        }
    }

    pub fn data_info_packet(&self) -> ResourcePackDataInfoPacket {
        ResourcePackDataInfoPacket {
            pack_id: self.pack_id.clone(),
            max_chunk_size: RESOURCE_PACK_CHUNK_SIZE as u32,
            chunk_count: self.chunk_count(),
            compressed_pack_size: self.bytes.len() as u64,
            sha256: self.sha256.to_vec(),
            is_premium: false,
            pack_type: 1, // ResourcePack
        }
    }

    pub fn chunk_data_packet(&self, chunk_index: u32) -> Option<ResourcePackChunkDataPacket> {
        let start = (chunk_index as usize).saturating_mul(RESOURCE_PACK_CHUNK_SIZE);
        if start >= self.bytes.len() {
            return None;
        }
        let end = (start + RESOURCE_PACK_CHUNK_SIZE).min(self.bytes.len());
        Some(ResourcePackChunkDataPacket {
            pack_id: self.pack_id.clone(),
            chunk_index,
            progress: start as u64,
            payload: self.bytes[start..end].to_vec(),
        })
    }
}

/// Manages `.mcpack` and `.zip` resource packs loaded from `resource_packs/`.
#[derive(Debug, Default)]
pub struct ResourcePackManager {
    packs: Vec<LoadedResourcePack>,
}

impl ResourcePackManager {
    pub fn new() -> Self {
        Self { packs: Vec::new() }
    }

    /// Scans `dir` for `.mcpack` and `.zip` files (up to 32 packs, 64 MiB each).
    pub fn load_from_dir(dir: impl AsRef<Path>) -> Self {
        let mut mgr = Self::new();
        let Ok(entries) = fs::read_dir(dir) else {
            return mgr;
        };
        for entry in entries.flatten() {
            if mgr.packs.len() >= 32 {
                break;
            }
            let path = entry.path();
            let is_pack = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("mcpack") || e.eq_ignore_ascii_case("zip"));
            if !is_pack {
                continue;
            }
            if let Ok(bytes) = fs::read(&path) {
                if bytes.is_empty() || bytes.len() > 64 * 1024 * 1024 {
                    continue;
                }
                let sha256 = sha256_bytes(&bytes);
                let uuid = format_uuid_from_hash(&sha256);
                let version = "1.0.0".to_string();
                let pack_id = format!("{}_{}", uuid, version);
                mgr.packs.push(LoadedResourcePack {
                    uuid,
                    version,
                    pack_id,
                    sha256,
                    bytes,
                });
            }
        }
        mgr
    }

    pub fn is_empty(&self) -> bool {
        self.packs.is_empty()
    }

    pub fn len(&self) -> usize {
        self.packs.len()
    }

    pub fn info_entries(&self) -> Vec<ResourcePackInfoEntry> {
        self.packs
            .iter()
            .map(LoadedResourcePack::info_entry)
            .collect()
    }

    pub fn stack_entries(&self) -> Vec<(String, String)> {
        self.packs
            .iter()
            .map(|p| (p.uuid.clone(), p.version.clone()))
            .collect()
    }

    pub fn find_by_id(&self, pack_id: &str) -> Option<&LoadedResourcePack> {
        self.packs
            .iter()
            .find(|p| p.pack_id == pack_id || p.uuid == pack_id)
    }
}

fn format_uuid_from_hash(h: &[u8; 32]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        h[0], h[1], h[2], h[3],
        h[4], h[5],
        (h[6] & 0x0f) | 0x40, h[7],
        (h[8] & 0x3f) | 0x80, h[9],
        h[10], h[11], h[12], h[13], h[14], h[15]
    )
}

/// Pure safe Rust FIPS 180-4 SHA-256 (zero external crate overhead).
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    #[allow(clippy::chunks_exact_to_as_chunks)]
    for block in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_standard_vector_and_chunks_stream_cleanly() {
        let hash = sha256_bytes(b"abc");
        assert_eq!(
            hash,
            [
                0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
                0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
                0xf2, 0x00, 0x15, 0xad
            ]
        );
        let pack = LoadedResourcePack {
            uuid: format_uuid_from_hash(&hash),
            version: "1.0.0".to_string(),
            pack_id: "test_1.0.0".to_string(),
            sha256: hash,
            bytes: vec![0xAA; RESOURCE_PACK_CHUNK_SIZE + 128],
        };
        assert_eq!(pack.chunk_count(), 2);
        assert_eq!(
            pack.chunk_data_packet(0).unwrap().payload.len(),
            RESOURCE_PACK_CHUNK_SIZE
        );
        assert_eq!(pack.chunk_data_packet(1).unwrap().payload.len(), 128);
        assert!(pack.chunk_data_packet(2).is_none());
    }
}
