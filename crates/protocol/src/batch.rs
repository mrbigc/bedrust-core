use std::io::{Read, Write};

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;

use crate::codec::{ProtoError, ProtoReader, ProtoWriter};

pub const GAME_PACKET_WRAPPER_ID: u8 = 0xfe;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionAlgorithm {
    Zlib = 0x00,
    Snappy = 0x01,
    None = 0xff,
}

impl CompressionAlgorithm {
    pub fn from_byte(b: u8) -> Result<Self, ProtoError> {
        match b {
            0x00 => Ok(Self::Zlib),
            0x01 => Ok(Self::Snappy),
            0xff => Ok(Self::None),
            other => Err(ProtoError::UnsupportedCompression(other)),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BatchConfig {
    pub max_packets_per_batch: usize,
    pub max_batch_bytes: usize,
}

impl Default for BatchConfig {
    fn default() -> Self {
        Self {
            max_packets_per_batch: 256,
            max_batch_bytes: 2 * 1024 * 1024,
        }
    }
}

/// Bedrock `0xFE` game packet batch containing 1+ length-prefixed sub-packets,
/// supporting Raw Deflate (Bedrock Zlib), Snappy, and uncompressed modes with
/// strict decompression-bomb bounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PacketBatch {
    pub packets: Vec<Vec<u8>>,
}

impl PacketBatch {
    /// Decodes a Bedrock `0xFE` batch.
    /// `has_compression_header`: true after `NetworkSettings` negotiation, false for
    /// the initial pre-compression `RequestNetworkSettings` / `NetworkSettings` exchange.
    pub fn decode(
        raw: &[u8],
        has_compression_header: bool,
        cfg: BatchConfig,
    ) -> Result<Self, ProtoError> {
        if raw.len() > cfg.max_batch_bytes {
            return Err(ProtoError::CapacityExceeded {
                needed: raw.len(),
                max: cfg.max_batch_bytes,
            });
        }
        let mut r = ProtoReader::new(raw);
        let wrapper = r.read_u8()?;
        if wrapper != GAME_PACKET_WRAPPER_ID {
            return Err(ProtoError::InvalidPacket(format!(
                "expected 0xfe batch wrapper, got 0x{:02x}",
                wrapper
            )));
        }

        let algo = if has_compression_header {
            CompressionAlgorithm::from_byte(r.read_u8()?)?
        } else {
            CompressionAlgorithm::None
        };

        let compressed_body = r.read_bytes(r.remaining())?;
        let decompressed: Vec<u8> = match algo {
            CompressionAlgorithm::None => compressed_body.to_vec(),
            CompressionAlgorithm::Zlib => {
                // Bedrock uses raw RFC 1951 DEFLATE (no zlib header).
                // Enforce strict max_batch_bytes + 1 bound to prevent decompression bombs.
                let decoder = DeflateDecoder::new(compressed_body);
                let mut limited = decoder.take((cfg.max_batch_bytes as u64).saturating_add(1));
                let mut out = Vec::new();
                limited.read_to_end(&mut out).map_err(|e| {
                    ProtoError::InvalidPacket(format!("deflate decode failed: {}", e))
                })?;
                if out.len() > cfg.max_batch_bytes {
                    return Err(ProtoError::CapacityExceeded {
                        needed: out.len(),
                        max: cfg.max_batch_bytes,
                    });
                }
                out
            }
            CompressionAlgorithm::Snappy => {
                let expected_len = snap::raw::decompress_len(compressed_body).map_err(|e| {
                    ProtoError::InvalidPacket(format!("snappy header invalid: {}", e))
                })?;
                if expected_len > cfg.max_batch_bytes {
                    return Err(ProtoError::CapacityExceeded {
                        needed: expected_len,
                        max: cfg.max_batch_bytes,
                    });
                }
                let mut decoder = snap::raw::Decoder::new();
                decoder.decompress_vec(compressed_body).map_err(|e| {
                    ProtoError::InvalidPacket(format!("snappy decode failed: {}", e))
                })?
            }
        };

        let mut body_reader = ProtoReader::new(&decompressed);
        let mut packets = Vec::new();
        while body_reader.remaining() > 0 {
            if packets.len() >= cfg.max_packets_per_batch {
                return Err(ProtoError::CapacityExceeded {
                    needed: packets.len() + 1,
                    max: cfg.max_packets_per_batch,
                });
            }
            let pkt_len = body_reader.read_var_u32()? as usize;
            let payload = body_reader.read_bytes(pkt_len)?.to_vec();
            packets.push(payload);
        }

        Ok(Self { packets })
    }

    pub fn encode(
        &self,
        algorithm: Option<CompressionAlgorithm>,
        cfg: BatchConfig,
    ) -> Result<Vec<u8>, ProtoError> {
        if self.packets.len() > cfg.max_packets_per_batch {
            return Err(ProtoError::CapacityExceeded {
                needed: self.packets.len(),
                max: cfg.max_packets_per_batch,
            });
        }

        let mut inner = ProtoWriter::with_max_capacity(cfg.max_batch_bytes);
        for pkt in &self.packets {
            inner.write_var_u32(pkt.len() as u32)?;
            inner.write_bytes(pkt)?;
        }
        let raw_inner = inner.into_bytes();

        let mut out = ProtoWriter::with_max_capacity(cfg.max_batch_bytes.saturating_add(64));
        out.write_u8(GAME_PACKET_WRAPPER_ID)?;

        match algorithm {
            None => {
                out.write_bytes(&raw_inner)?;
            }
            Some(CompressionAlgorithm::None) => {
                out.write_u8(CompressionAlgorithm::None as u8)?;
                out.write_bytes(&raw_inner)?;
            }
            Some(CompressionAlgorithm::Zlib) => {
                out.write_u8(CompressionAlgorithm::Zlib as u8)?;
                let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
                encoder.write_all(&raw_inner).map_err(|e| {
                    ProtoError::InvalidPacket(format!("deflate encode failed: {}", e))
                })?;
                let compressed = encoder.finish().map_err(|e| {
                    ProtoError::InvalidPacket(format!("deflate finish failed: {}", e))
                })?;
                out.write_bytes(&compressed)?;
            }
            Some(CompressionAlgorithm::Snappy) => {
                out.write_u8(CompressionAlgorithm::Snappy as u8)?;
                let mut encoder = snap::raw::Encoder::new();
                let compressed = encoder.compress_vec(&raw_inner).map_err(|e| {
                    ProtoError::InvalidPacket(format!("snappy encode failed: {}", e))
                })?;
                out.write_bytes(&compressed)?;
            }
        }

        Ok(out.into_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_batch_uncompressed_zlib_and_snappy() {
        let batch = PacketBatch {
            packets: vec![
                vec![0xc1, 0x01, 0x00, 0x00, 0x02, 0xfe],
                vec![0x02, 0x00, 0x00, 0x00, 0x00],
            ],
        };
        let cfg = BatchConfig::default();

        // Pre-negotiation (no compression byte)
        let raw_pre = batch.encode(None, cfg).unwrap();
        assert_eq!(PacketBatch::decode(&raw_pre, false, cfg).unwrap(), batch);

        // Explicit None
        let raw_none = batch.encode(Some(CompressionAlgorithm::None), cfg).unwrap();
        assert_eq!(PacketBatch::decode(&raw_none, true, cfg).unwrap(), batch);

        // Zlib (Raw Deflate)
        let raw_zlib = batch.encode(Some(CompressionAlgorithm::Zlib), cfg).unwrap();
        assert_eq!(PacketBatch::decode(&raw_zlib, true, cfg).unwrap(), batch);

        // Snappy
        let raw_snappy = batch
            .encode(Some(CompressionAlgorithm::Snappy), cfg)
            .unwrap();
        assert_eq!(PacketBatch::decode(&raw_snappy, true, cfg).unwrap(), batch);
    }

    #[test]
    fn rejects_zlib_decompression_bomb() {
        // Compress 4096 zero bytes (compresses to ~20 bytes), then decode with max_batch_bytes = 512.
        let big = PacketBatch {
            packets: vec![vec![0u8; 4096]],
        };
        let large_cfg = BatchConfig {
            max_packets_per_batch: 16,
            max_batch_bytes: 16384,
        };
        let encoded = big
            .encode(Some(CompressionAlgorithm::Zlib), large_cfg)
            .unwrap();
        assert!(encoded.len() < 100);

        let tight_cfg = BatchConfig {
            max_packets_per_batch: 16,
            max_batch_bytes: 512,
        };
        assert!(matches!(
            PacketBatch::decode(&encoded, true, tight_cfg),
            Err(ProtoError::CapacityExceeded { .. })
        ));
    }

    #[test]
    fn enforces_max_packets_per_batch() {
        let batch = PacketBatch {
            packets: vec![vec![1], vec![2], vec![3]],
        };
        let cfg = BatchConfig {
            max_packets_per_batch: 2,
            max_batch_bytes: 1024,
        };
        assert!(matches!(
            batch.encode(None, cfg),
            Err(ProtoError::CapacityExceeded { needed: 3, max: 2 })
        ));
    }
}
