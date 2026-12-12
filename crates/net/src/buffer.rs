use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BufferError {
    UnexpectedEof { needed: usize, remaining: usize },
    CapacityExceeded { needed: usize, max: usize },
    InvalidUtf8,
    InvalidAddressVersion(u8),
    InvalidMagic,
    InvalidPacket(String),
}

impl fmt::Display for BufferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BufferError::UnexpectedEof { needed, remaining } => {
                write!(
                    f,
                    "unexpected EOF: needed {} bytes, {} remaining",
                    needed, remaining
                )
            }
            BufferError::CapacityExceeded { needed, max } => {
                write!(
                    f,
                    "buffer capacity exceeded: needed {}, max {}",
                    needed, max
                )
            }
            BufferError::InvalidUtf8 => write!(f, "invalid UTF-8 string in packet"),
            BufferError::InvalidAddressVersion(v) => {
                write!(f, "unsupported RakNet address IP version: {}", v)
            }
            BufferError::InvalidMagic => write!(f, "invalid RakNet offline magic bytes"),
            BufferError::InvalidPacket(msg) => write!(f, "invalid packet: {}", msg),
        }
    }
}

impl std::error::Error for BufferError {}

/// Safe, non-panicking binary packet reader over a byte slice.
pub struct PacketReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> PacketReader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], BufferError> {
        if self.remaining() < len {
            return Err(BufferError::UnexpectedEof {
                needed: len,
                remaining: self.remaining(),
            });
        }
        let slice = &self.buf[self.pos..self.pos + len];
        self.pos += len;
        Ok(slice)
    }

    pub fn read_u8(&mut self) -> Result<u8, BufferError> {
        Ok(self.read_bytes(1)?[0])
    }

    pub fn read_u16_be(&mut self) -> Result<u16, BufferError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    /// Reads an unsigned 24-bit little-endian integer (RakNet triad / sequence number).
    pub fn read_u24_le(&mut self) -> Result<u32, BufferError> {
        let b = self.read_bytes(3)?;
        Ok((b[0] as u32) | ((b[1] as u32) << 8) | ((b[2] as u32) << 16))
    }

    pub fn read_u32_be(&mut self) -> Result<u32, BufferError> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_u64_be(&mut self) -> Result<u64, BufferError> {
        let b = self.read_bytes(8)?;
        Ok(u64::from_be_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn read_i64_be(&mut self) -> Result<i64, BufferError> {
        Ok(self.read_u64_be()? as i64)
    }

    pub fn read_raknet_string(&mut self) -> Result<String, BufferError> {
        let len = self.read_u16_be()? as usize;
        let bytes = self.read_bytes(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| BufferError::InvalidUtf8)
    }

    /// Reads a RakNet-encoded IPv4 or IPv6 socket address.
    /// Per RakNet specification, IPv4 octets are bitwise-inverted (`!octet`).
    pub fn read_raknet_addr(&mut self) -> Result<SocketAddr, BufferError> {
        let version = self.read_u8()?;
        match version {
            4 => {
                let raw = self.read_bytes(4)?;
                let ip = Ipv4Addr::new(!raw[0], !raw[1], !raw[2], !raw[3]);
                let port = self.read_u16_be()?;
                Ok(SocketAddr::V4(SocketAddrV4::new(ip, port)))
            }
            6 => {
                let _family = self.read_u16_be()?;
                let port = self.read_u16_be()?;
                let flowinfo = self.read_u32_be()?;
                let raw = self.read_bytes(16)?;
                let mut octets = [0u8; 16];
                octets.copy_from_slice(raw);
                let scope_id = self.read_u32_be()?;
                Ok(SocketAddr::V6(SocketAddrV6::new(
                    Ipv6Addr::from(octets),
                    port,
                    flowinfo,
                    scope_id,
                )))
            }
            other => Err(BufferError::InvalidAddressVersion(other)),
        }
    }
}

/// Explicitly bounded binary packet writer.
pub struct PacketWriter {
    buf: Vec<u8>,
    max_capacity: usize,
}

impl PacketWriter {
    pub fn with_max_capacity(max_capacity: usize) -> Self {
        Self {
            buf: Vec::with_capacity(max_capacity.min(1500)),
            max_capacity,
        }
    }

    fn ensure_space(&self, add: usize) -> Result<(), BufferError> {
        let needed = self.buf.len().saturating_add(add);
        if needed > self.max_capacity {
            return Err(BufferError::CapacityExceeded {
                needed,
                max: self.max_capacity,
            });
        }
        Ok(())
    }

    pub fn write_bytes(&mut self, bytes: &[u8]) -> Result<(), BufferError> {
        self.ensure_space(bytes.len())?;
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    pub fn write_u8(&mut self, v: u8) -> Result<(), BufferError> {
        self.write_bytes(&[v])
    }

    pub fn write_u16_be(&mut self, v: u16) -> Result<(), BufferError> {
        self.write_bytes(&v.to_be_bytes())
    }

    /// Writes an unsigned 24-bit little-endian integer (RakNet triad / sequence number).
    pub fn write_u24_le(&mut self, v: u32) -> Result<(), BufferError> {
        self.write_bytes(&[
            (v & 0xFF) as u8,
            ((v >> 8) & 0xFF) as u8,
            ((v >> 16) & 0xFF) as u8,
        ])
    }

    pub fn write_u32_be(&mut self, v: u32) -> Result<(), BufferError> {
        self.write_bytes(&v.to_be_bytes())
    }

    pub fn write_u64_be(&mut self, v: u64) -> Result<(), BufferError> {
        self.write_bytes(&v.to_be_bytes())
    }

    pub fn write_i64_be(&mut self, v: i64) -> Result<(), BufferError> {
        self.write_u64_be(v as u64)
    }

    pub fn write_raknet_string(&mut self, s: &str) -> Result<(), BufferError> {
        let len = u16::try_from(s.len()).map_err(|_| BufferError::CapacityExceeded {
            needed: s.len(),
            max: u16::MAX as usize,
        })?;
        self.write_u16_be(len)?;
        self.write_bytes(s.as_bytes())
    }

    pub fn write_raknet_addr(&mut self, addr: SocketAddr) -> Result<(), BufferError> {
        match addr.ip() {
            IpAddr::V4(ip) => {
                let o = ip.octets();
                self.write_u8(4)?;
                self.write_bytes(&[!o[0], !o[1], !o[2], !o[3]])?;
                self.write_u16_be(addr.port())
            }
            IpAddr::V6(ip) => {
                self.write_u8(6)?;
                self.write_u16_be(23)?; // AF_INET6
                self.write_u16_be(addr.port())?;
                self.write_u32_be(0)?;
                self.write_bytes(&ip.octets())?;
                self.write_u32_be(0)
            }
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_primitives_and_raknet_addr() {
        let mut w = PacketWriter::with_max_capacity(256);
        w.write_u8(0x1c).unwrap();
        w.write_u24_le(0x00AB_CDEF).unwrap();
        w.write_u64_be(0x1122_3344_5566_7788).unwrap();
        w.write_raknet_string("MCPE;bedrust-core").unwrap();
        let addr: SocketAddr = "127.0.0.1:19132".parse().unwrap();
        w.write_raknet_addr(addr).unwrap();

        let bytes = w.into_bytes();
        let mut r = PacketReader::new(&bytes);
        assert_eq!(r.read_u8().unwrap(), 0x1c);
        assert_eq!(r.read_u24_le().unwrap(), 0x00AB_CDEF);
        assert_eq!(r.read_u64_be().unwrap(), 0x1122_3344_5566_7788);
        assert_eq!(r.read_raknet_string().unwrap(), "MCPE;bedrust-core");
        assert_eq!(r.read_raknet_addr().unwrap(), addr);
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn enforces_max_capacity() {
        let mut w = PacketWriter::with_max_capacity(4);
        w.write_u32_be(42).unwrap();
        assert!(matches!(
            w.write_u8(1),
            Err(BufferError::CapacityExceeded { needed: 5, max: 4 })
        ));
    }
}
