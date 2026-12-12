use crate::codec::{ProtoError, ProtoReader, ProtoWriter};

/// Minecraft Bedrock Edition packet header encoded as a single VarUInt32:
/// - bits 0..=9  : packet_id (10 bits, 0..=1023)
/// - bits 10..=11: sender_subclient_id (2 bits)
/// - bits 12..=13: target_subclient_id (2 bits)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacketHeader {
    pub packet_id: u16,
    pub sender_subclient_id: u8,
    pub target_subclient_id: u8,
}

impl PacketHeader {
    pub fn new(packet_id: u16) -> Self {
        Self {
            packet_id,
            sender_subclient_id: 0,
            target_subclient_id: 0,
        }
    }

    pub fn decode(r: &mut ProtoReader<'_>) -> Result<Self, ProtoError> {
        let raw = r.read_var_u32()?;
        Ok(Self {
            packet_id: (raw & 0x3FF) as u16,
            sender_subclient_id: ((raw >> 10) & 0x03) as u8,
            target_subclient_id: ((raw >> 12) & 0x03) as u8,
        })
    }

    pub fn encode(&self, w: &mut ProtoWriter) -> Result<(), ProtoError> {
        let raw = (self.packet_id as u32 & 0x3FF)
            | (((self.sender_subclient_id as u32) & 0x03) << 10)
            | (((self.target_subclient_id as u32) & 0x03) << 12);
        w.write_var_u32(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_packet_header() {
        let h = PacketHeader {
            packet_id: 0xC1,
            sender_subclient_id: 1,
            target_subclient_id: 2,
        };
        let mut w = ProtoWriter::with_max_capacity(16);
        h.encode(&mut w).unwrap();
        let bytes = w.into_bytes();
        let mut r = ProtoReader::new(&bytes);
        assert_eq!(PacketHeader::decode(&mut r).unwrap(), h);
    }
}
