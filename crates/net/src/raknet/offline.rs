use std::net::SocketAddr;

use bedrust_config::ServerConfig;

use crate::buffer::{BufferError, PacketReader, PacketWriter};
use crate::raknet::{RAKNET_MAGIC, RAKNET_PROTOCOL_VERSION};

pub const ID_UNCONNECTED_PING: u8 = 0x01;
pub const ID_UNCONNECTED_PING_OPEN_CONNECTIONS: u8 = 0x02;
pub const ID_OPEN_CONNECTION_REQUEST_1: u8 = 0x05;
pub const ID_OPEN_CONNECTION_REPLY_1: u8 = 0x06;
pub const ID_OPEN_CONNECTION_REQUEST_2: u8 = 0x07;
pub const ID_OPEN_CONNECTION_REPLY_2: u8 = 0x08;
pub const ID_INCOMPATIBLE_PROTOCOL_VERSION: u8 = 0x19;
pub const ID_UNCONNECTED_PONG: u8 = 0x1c;

/// UDP + IP header overhead accounted for in RakNet MTU negotiation.
pub const UDP_IP_HEADER_SIZE: u16 = 28;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfflinePacket {
    UnconnectedPing {
        ping_time: i64,
        client_guid: u64,
    },
    UnconnectedPong {
        ping_time: i64,
        server_guid: u64,
        motd: String,
    },
    OpenConnectionRequest1 {
        protocol_version: u8,
        mtu_size: u16,
    },
    OpenConnectionReply1 {
        server_guid: u64,
        use_security: bool,
        mtu_size: u16,
    },
    OpenConnectionRequest2 {
        server_addr: SocketAddr,
        mtu_size: u16,
        client_guid: u64,
    },
    OpenConnectionReply2 {
        server_guid: u64,
        client_addr: SocketAddr,
        mtu_size: u16,
        encryption_enabled: bool,
    },
    IncompatibleProtocolVersion {
        protocol_version: u8,
        server_guid: u64,
    },
}

/// Formats the Minecraft Bedrock Edition server list MOTD string from `ServerConfig`.
pub fn format_bedrock_motd(
    config: &ServerConfig,
    online_players: u32,
    ipv4_port: u16,
    ipv6_port: u16,
) -> String {
    format!(
        "MCPE;{};{};{};{};{};{};{};{};{};{};{};",
        config.server_name,
        config.protocol_version,
        config.game_version,
        online_players,
        config.max_players,
        config.server_guid,
        config.world_name,
        config.gamemode,
        config.gamemode_numeric,
        ipv4_port,
        ipv6_port
    )
}

fn read_and_verify_magic(r: &mut PacketReader<'_>) -> Result<(), BufferError> {
    let magic = r.read_bytes(16)?;
    if magic != RAKNET_MAGIC {
        return Err(BufferError::InvalidMagic);
    }
    Ok(())
}

impl OfflinePacket {
    pub fn decode(raw: &[u8]) -> Result<Self, BufferError> {
        let mut r = PacketReader::new(raw);
        let id = r.read_u8()?;
        match id {
            ID_UNCONNECTED_PING | ID_UNCONNECTED_PING_OPEN_CONNECTIONS => {
                let ping_time = r.read_i64_be()?;
                read_and_verify_magic(&mut r)?;
                let client_guid = r.read_u64_be()?;
                Ok(OfflinePacket::UnconnectedPing {
                    ping_time,
                    client_guid,
                })
            }
            ID_UNCONNECTED_PONG => {
                let ping_time = r.read_i64_be()?;
                let server_guid = r.read_u64_be()?;
                read_and_verify_magic(&mut r)?;
                let motd = r.read_raknet_string()?;
                Ok(OfflinePacket::UnconnectedPong {
                    ping_time,
                    server_guid,
                    motd,
                })
            }
            ID_OPEN_CONNECTION_REQUEST_1 => {
                read_and_verify_magic(&mut r)?;
                let protocol_version = r.read_u8()?;
                let mtu_size = (raw.len() as u16).saturating_add(UDP_IP_HEADER_SIZE);
                Ok(OfflinePacket::OpenConnectionRequest1 {
                    protocol_version,
                    mtu_size,
                })
            }
            ID_OPEN_CONNECTION_REPLY_1 => {
                read_and_verify_magic(&mut r)?;
                let server_guid = r.read_u64_be()?;
                let use_security = r.read_u8()? != 0;
                let mtu_size = r.read_u16_be()?;
                Ok(OfflinePacket::OpenConnectionReply1 {
                    server_guid,
                    use_security,
                    mtu_size,
                })
            }
            ID_OPEN_CONNECTION_REQUEST_2 => {
                read_and_verify_magic(&mut r)?;
                let server_addr = r.read_raknet_addr()?;
                let mtu_size = r.read_u16_be()?;
                let client_guid = r.read_u64_be()?;
                Ok(OfflinePacket::OpenConnectionRequest2 {
                    server_addr,
                    mtu_size,
                    client_guid,
                })
            }
            ID_OPEN_CONNECTION_REPLY_2 => {
                read_and_verify_magic(&mut r)?;
                let server_guid = r.read_u64_be()?;
                let client_addr = r.read_raknet_addr()?;
                let mtu_size = r.read_u16_be()?;
                let encryption_enabled = r.read_u8()? != 0;
                Ok(OfflinePacket::OpenConnectionReply2 {
                    server_guid,
                    client_addr,
                    mtu_size,
                    encryption_enabled,
                })
            }
            ID_INCOMPATIBLE_PROTOCOL_VERSION => {
                let protocol_version = r.read_u8()?;
                read_and_verify_magic(&mut r)?;
                let server_guid = r.read_u64_be()?;
                Ok(OfflinePacket::IncompatibleProtocolVersion {
                    protocol_version,
                    server_guid,
                })
            }
            other => Err(BufferError::InvalidPacket(format!(
                "unknown offline packet id 0x{:02x}",
                other
            ))),
        }
    }

    pub fn encode(&self, max_capacity: usize) -> Result<Vec<u8>, BufferError> {
        let mut w = PacketWriter::with_max_capacity(max_capacity);
        match self {
            OfflinePacket::UnconnectedPing {
                ping_time,
                client_guid,
            } => {
                w.write_u8(ID_UNCONNECTED_PING)?;
                w.write_i64_be(*ping_time)?;
                w.write_bytes(&RAKNET_MAGIC)?;
                w.write_u64_be(*client_guid)?;
            }
            OfflinePacket::UnconnectedPong {
                ping_time,
                server_guid,
                motd,
            } => {
                w.write_u8(ID_UNCONNECTED_PONG)?;
                w.write_i64_be(*ping_time)?;
                w.write_u64_be(*server_guid)?;
                w.write_bytes(&RAKNET_MAGIC)?;
                w.write_raknet_string(motd)?;
            }
            OfflinePacket::OpenConnectionRequest1 {
                protocol_version,
                mtu_size,
            } => {
                w.write_u8(ID_OPEN_CONNECTION_REQUEST_1)?;
                w.write_bytes(&RAKNET_MAGIC)?;
                w.write_u8(*protocol_version)?;
                let target_len = mtu_size.saturating_sub(UDP_IP_HEADER_SIZE) as usize;
                let current_len = w.as_slice().len();
                if target_len > current_len {
                    let pad = vec![0u8; target_len - current_len];
                    w.write_bytes(&pad)?;
                }
            }
            OfflinePacket::OpenConnectionReply1 {
                server_guid,
                use_security,
                mtu_size,
            } => {
                w.write_u8(ID_OPEN_CONNECTION_REPLY_1)?;
                w.write_bytes(&RAKNET_MAGIC)?;
                w.write_u64_be(*server_guid)?;
                w.write_u8(u8::from(*use_security))?;
                w.write_u16_be(*mtu_size)?;
            }
            OfflinePacket::OpenConnectionRequest2 {
                server_addr,
                mtu_size,
                client_guid,
            } => {
                w.write_u8(ID_OPEN_CONNECTION_REQUEST_2)?;
                w.write_bytes(&RAKNET_MAGIC)?;
                w.write_raknet_addr(*server_addr)?;
                w.write_u16_be(*mtu_size)?;
                w.write_u64_be(*client_guid)?;
            }
            OfflinePacket::OpenConnectionReply2 {
                server_guid,
                client_addr,
                mtu_size,
                encryption_enabled,
            } => {
                w.write_u8(ID_OPEN_CONNECTION_REPLY_2)?;
                w.write_bytes(&RAKNET_MAGIC)?;
                w.write_u64_be(*server_guid)?;
                w.write_raknet_addr(*client_addr)?;
                w.write_u16_be(*mtu_size)?;
                w.write_u8(u8::from(*encryption_enabled))?;
            }
            OfflinePacket::IncompatibleProtocolVersion {
                protocol_version,
                server_guid,
            } => {
                w.write_u8(ID_INCOMPATIBLE_PROTOCOL_VERSION)?;
                w.write_u8(*protocol_version)?;
                w.write_bytes(&RAKNET_MAGIC)?;
                w.write_u64_be(*server_guid)?;
            }
        }
        Ok(w.into_bytes())
    }
}

pub fn is_supported_raknet_protocol(version: u8) -> bool {
    version == RAKNET_PROTOCOL_VERSION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_ping_and_pong() {
        let ping = OfflinePacket::UnconnectedPing {
            ping_time: 123456789,
            client_guid: 0xDEAD_BEEF_CAFE_BABE,
        };
        let encoded = ping.encode(256).unwrap();
        assert_eq!(OfflinePacket::decode(&encoded).unwrap(), ping);

        let cfg = ServerConfig::default();
        let motd = format_bedrock_motd(&cfg, 3, 19132, 19133);
        assert!(motd.starts_with("MCPE;bedrust-core Server;2259;1.26.70;3;20;"));

        let pong = OfflinePacket::UnconnectedPong {
            ping_time: 123456789,
            server_guid: cfg.server_guid,
            motd,
        };
        let encoded_pong = pong.encode(512).unwrap();
        assert_eq!(OfflinePacket::decode(&encoded_pong).unwrap(), pong);
    }

    #[test]
    fn roundtrip_open_connection_handshake() {
        let req1 = OfflinePacket::OpenConnectionRequest1 {
            protocol_version: RAKNET_PROTOCOL_VERSION,
            mtu_size: 1400,
        };
        let raw1 = req1.encode(1500).unwrap();
        assert_eq!(OfflinePacket::decode(&raw1).unwrap(), req1);

        let req2 = OfflinePacket::OpenConnectionRequest2 {
            server_addr: "127.0.0.1:19132".parse().unwrap(),
            mtu_size: 1400,
            client_guid: 99999,
        };
        let raw2 = req2.encode(256).unwrap();
        assert_eq!(OfflinePacket::decode(&raw2).unwrap(), req2);
    }
}
