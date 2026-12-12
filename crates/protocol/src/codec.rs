use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtoError {
    UnexpectedEof { needed: usize, remaining: usize },
    CapacityExceeded { needed: usize, max: usize },
    VarIntOverflow,
    InvalidUtf8,
    InvalidPacket(String),
    UnsupportedCompression(u8),
    InvalidStateTransition { from: &'static str, packet_id: u16 },
}

impl fmt::Display for ProtoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof { needed, remaining } => {
                write!(
                    f,
                    "unexpected EOF: needed {}, remaining {}",
                    needed, remaining
                )
            }
            Self::CapacityExceeded { needed, max } => {
                write!(f, "capacity exceeded: needed {}, max {}", needed, max)
            }
            Self::VarIntOverflow => write!(f, "VarInt/VarLong exceeded maximum wire width"),
            Self::InvalidUtf8 => write!(f, "invalid UTF-8 string"),
            Self::InvalidPacket(msg) => write!(f, "invalid protocol packet: {}", msg),
            Self::UnsupportedCompression(id) => {
                write!(f, "unsupported compression algorithm id 0x{:02x}", id)
            }
            Self::InvalidStateTransition { from, packet_id } => {
                write!(
                    f,
                    "packet 0x{:03x} not permitted in protocol state {}",
                    packet_id, from
                )
            }
        }
    }
}

impl std::error::Error for ProtoError {}

/// Safe, non-panicking binary reader for Minecraft Bedrock Edition wire types.
pub struct ProtoReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> ProtoReader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub fn remaining_slice(&self) -> &'a [u8] {
        &self.buf[self.pos..]
    }

    pub fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], ProtoError> {
        if self.remaining() < len {
            return Err(ProtoError::UnexpectedEof {
                needed: len,
                remaining: self.remaining(),
            });
        }
        let s = &self.buf[self.pos..self.pos + len];
        self.pos += len;
        Ok(s)
    }

    pub fn read_u8(&mut self) -> Result<u8, ProtoError> {
        Ok(self.read_bytes(1)?[0])
    }

    pub fn read_bool(&mut self) -> Result<bool, ProtoError> {
        Ok(self.read_u8()? != 0)
    }

    pub fn read_u16_le(&mut self) -> Result<u16, ProtoError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn read_i32_be(&mut self) -> Result<i32, ProtoError> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_u32_le(&mut self) -> Result<u32, ProtoError> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_u64_le(&mut self) -> Result<u64, ProtoError> {
        let b = self.read_bytes(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn read_f32_le(&mut self) -> Result<f32, ProtoError> {
        let b = self.read_bytes(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_byte_array(&mut self, max_len: usize) -> Result<Vec<u8>, ProtoError> {
        let len = self.read_var_u32()? as usize;
        if len > max_len {
            return Err(ProtoError::CapacityExceeded {
                needed: len,
                max: max_len,
            });
        }
        Ok(self.read_bytes(len)?.to_vec())
    }

    /// Reads an unsigned 32-bit LEB128 VarInt (max 5 bytes).
    pub fn read_var_u32(&mut self) -> Result<u32, ProtoError> {
        let mut value: u32 = 0;
        for shift in (0..35).step_by(7) {
            let byte = self.read_u8()?;
            value |= ((byte & 0x7F) as u32) << shift;
            if (byte & 0x80) == 0 {
                return Ok(value);
            }
        }
        Err(ProtoError::VarIntOverflow)
    }

    /// Reads a ZigZag-encoded signed 32-bit VarInt.
    pub fn read_var_i32(&mut self) -> Result<i32, ProtoError> {
        let raw = self.read_var_u32()?;
        Ok(((raw >> 1) as i32) ^ -((raw & 1) as i32))
    }

    /// Reads an unsigned 64-bit LEB128 VarLong (max 10 bytes).
    pub fn read_var_u64(&mut self) -> Result<u64, ProtoError> {
        let mut value: u64 = 0;
        for shift in (0..70).step_by(7) {
            let byte = self.read_u8()?;
            value |= ((byte & 0x7F) as u64) << shift;
            if (byte & 0x80) == 0 {
                return Ok(value);
            }
        }
        Err(ProtoError::VarIntOverflow)
    }

    /// Reads a ZigZag-encoded signed 64-bit VarLong.
    pub fn read_var_i64(&mut self) -> Result<i64, ProtoError> {
        let raw = self.read_var_u64()?;
        Ok(((raw >> 1) as i64) ^ -((raw & 1) as i64))
    }

    /// Reads a VarUInt32-length-prefixed UTF-8 string with an explicit max byte bound.
    pub fn read_string(&mut self, max_len: usize) -> Result<String, ProtoError> {
        let len = self.read_var_u32()? as usize;
        if len > max_len {
            return Err(ProtoError::CapacityExceeded {
                needed: len,
                max: max_len,
            });
        }
        let bytes = self.read_bytes(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| ProtoError::InvalidUtf8)
    }
}

/// Explicitly bounded binary writer for Minecraft Bedrock Edition wire types.
pub struct ProtoWriter {
    buf: Vec<u8>,
    max_capacity: usize,
}

impl ProtoWriter {
    pub fn with_max_capacity(max_capacity: usize) -> Self {
        Self {
            buf: Vec::with_capacity(max_capacity.min(4096)),
            max_capacity,
        }
    }

    fn ensure_space(&self, add: usize) -> Result<(), ProtoError> {
        let needed = self.buf.len().saturating_add(add);
        if needed > self.max_capacity {
            return Err(ProtoError::CapacityExceeded {
                needed,
                max: self.max_capacity,
            });
        }
        Ok(())
    }

    pub fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), ProtoError> {
        self.ensure_space(bytes.len())?;
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    pub fn write_u8(&mut self, v: u8) -> Result<(), ProtoError> {
        self.write_bytes(&[v])
    }

    pub fn write_bool(&mut self, v: bool) -> Result<(), ProtoError> {
        self.write_u8(u8::from(v))
    }

    pub fn write_u16_le(&mut self, v: u16) -> Result<(), ProtoError> {
        self.write_bytes(&v.to_le_bytes())
    }

    pub fn write_i32_be(&mut self, v: i32) -> Result<(), ProtoError> {
        self.write_bytes(&v.to_be_bytes())
    }

    pub fn write_u32_le(&mut self, v: u32) -> Result<(), ProtoError> {
        self.write_bytes(&v.to_le_bytes())
    }

    pub fn write_u64_le(&mut self, v: u64) -> Result<(), ProtoError> {
        self.write_bytes(&v.to_le_bytes())
    }

    pub fn write_f32_le(&mut self, v: f32) -> Result<(), ProtoError> {
        self.write_bytes(&v.to_le_bytes())
    }

    pub fn write_byte_array(&mut self, data: &[u8]) -> Result<(), ProtoError> {
        let len = u32::try_from(data.len()).map_err(|_| ProtoError::CapacityExceeded {
            needed: data.len(),
            max: u32::MAX as usize,
        })?;
        self.write_var_u32(len)?;
        self.write_bytes(data)
    }

    pub fn write_var_u32(&mut self, mut v: u32) -> Result<(), ProtoError> {
        loop {
            let mut byte = (v & 0x7F) as u8;
            v >>= 7;
            if v != 0 {
                byte |= 0x80;
            }
            self.write_u8(byte)?;
            if v == 0 {
                break;
            }
        }
        Ok(())
    }

    pub fn write_var_i32(&mut self, v: i32) -> Result<(), ProtoError> {
        let zigzag = ((v << 1) ^ (v >> 31)) as u32;
        self.write_var_u32(zigzag)
    }

    pub fn write_var_u64(&mut self, mut v: u64) -> Result<(), ProtoError> {
        loop {
            let mut byte = (v & 0x7F) as u8;
            v >>= 7;
            if v != 0 {
                byte |= 0x80;
            }
            self.write_u8(byte)?;
            if v == 0 {
                break;
            }
        }
        Ok(())
    }

    pub fn write_var_i64(&mut self, v: i64) -> Result<(), ProtoError> {
        let zigzag = ((v << 1) ^ (v >> 63)) as u64;
        self.write_var_u64(zigzag)
    }

    pub fn write_string(&mut self, s: &str) -> Result<(), ProtoError> {
        let len = u32::try_from(s.len()).map_err(|_| ProtoError::CapacityExceeded {
            needed: s.len(),
            max: u32::MAX as usize,
        })?;
        self.write_var_u32(len)?;
        self.write_bytes(s.as_bytes())
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_varints_varlongs_and_strings() {
        let mut w = ProtoWriter::with_max_capacity(256);
        let u32_vals = [0u32, 1, 127, 128, 16384, u32::MAX];
        let i32_vals = [0i32, -1, 1, -2, 2, i32::MIN, i32::MAX];
        let i64_vals = [0i64, -1, 1, -1_000_000_000_000, i64::MIN, i64::MAX];

        for &v in &u32_vals {
            w.write_var_u32(v).unwrap();
        }
        for &v in &i32_vals {
            w.write_var_i32(v).unwrap();
        }
        for &v in &i64_vals {
            w.write_var_i64(v).unwrap();
        }
        w.write_string("bedrust-core Bedrock").unwrap();

        let bytes = w.into_bytes();
        let mut r = ProtoReader::new(&bytes);
        for &v in &u32_vals {
            assert_eq!(r.read_var_u32().unwrap(), v);
        }
        for &v in &i32_vals {
            assert_eq!(r.read_var_i32().unwrap(), v);
        }
        for &v in &i64_vals {
            assert_eq!(r.read_var_i64().unwrap(), v);
        }
        assert_eq!(r.read_string(64).unwrap(), "bedrust-core Bedrock");
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn rejects_overlong_varint() {
        let bad = [0x80, 0x80, 0x80, 0x80, 0x80, 0x01];
        let mut r = ProtoReader::new(&bad);
        assert_eq!(r.read_var_u32(), Err(ProtoError::VarIntOverflow));
    }
}
