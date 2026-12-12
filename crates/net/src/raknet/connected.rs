use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

use crate::buffer::{BufferError, PacketReader, PacketWriter};

pub const ID_CONNECTED_PING: u8 = 0x00;
pub const ID_CONNECTED_PONG: u8 = 0x03;
pub const ID_CONNECTION_REQUEST: u8 = 0x09;
pub const ID_CONNECTION_REQUEST_ACCEPTED: u8 = 0x10;
pub const ID_NEW_INCOMING_CONNECTION: u8 = 0x13;
pub const ID_DISCONNECTION_NOTIFICATION: u8 = 0x15;
pub const ID_GAME_PACKET_WRAPPER: u8 = 0xfe;

/// Number of internal system addresses carried in RakNet connection handshake packets.
pub const RAKNET_SYSTEM_ADDRESS_COUNT: usize = 20;

pub fn default_internal_addresses() -> [SocketAddr; RAKNET_SYSTEM_ADDRESS_COUNT] {
    [SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(0, 0, 0, 0), 0)); RAKNET_SYSTEM_ADDRESS_COUNT]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectedPacket {
    ConnectedPing {
        ping_time: i64,
    },
    ConnectedPong {
        ping_time: i64,
        pong_time: i64,
    },
    ConnectionRequest {
        client_guid: u64,
        request_time: i64,
        use_security: bool,
    },
    ConnectionRequestAccepted {
        client_addr: SocketAddr,
        system_index: u16,
        internal_ids: [SocketAddr; RAKNET_SYSTEM_ADDRESS_COUNT],
        request_time: i64,
        accepted_time: i64,
    },
    NewIncomingConnection {
        server_addr: SocketAddr,
        internal_ids: [SocketAddr; RAKNET_SYSTEM_ADDRESS_COUNT],
        ping_time: i64,
        pong_time: i64,
    },
    DisconnectionNotification,
}

impl ConnectedPacket {
    pub fn decode(raw: &[u8]) -> Result<Self, BufferError> {
        let mut r = PacketReader::new(raw);
        let id = r.read_u8()?;
        match id {
            ID_CONNECTED_PING => {
                let ping_time = r.read_i64_be()?;
                Ok(Self::ConnectedPing { ping_time })
            }
            ID_CONNECTED_PONG => {
                let ping_time = r.read_i64_be()?;
                let pong_time = r.read_i64_be()?;
                Ok(Self::ConnectedPong {
                    ping_time,
                    pong_time,
                })
            }
            ID_CONNECTION_REQUEST => {
                let client_guid = r.read_u64_be()?;
                let request_time = r.read_i64_be()?;
                let use_security = r.read_u8()? != 0;
                Ok(Self::ConnectionRequest {
                    client_guid,
                    request_time,
                    use_security,
                })
            }
            ID_CONNECTION_REQUEST_ACCEPTED => {
                let client_addr = r.read_raknet_addr()?;
                let system_index = r.read_u16_be()?;
                let mut internal_ids = default_internal_addresses();
                for slot in &mut internal_ids {
                    *slot = r.read_raknet_addr()?;
                }
                let request_time = r.read_i64_be()?;
                let accepted_time = r.read_i64_be()?;
                Ok(Self::ConnectionRequestAccepted {
                    client_addr,
                    system_index,
                    internal_ids,
                    request_time,
                    accepted_time,
                })
            }
            ID_NEW_INCOMING_CONNECTION => {
                let server_addr = r.read_raknet_addr()?;
                let mut internal_ids = default_internal_addresses();
                let mut i = 0;
                // Bedrock clients may send 10 or 20 internal addresses before the final 16-byte timestamps.
                while r.remaining() > 16 {
                    let addr = r.read_raknet_addr()?;
                    if i < internal_ids.len() {
                        internal_ids[i] = addr;
                    }
                    i += 1;
                }
                let ping_time = r.read_i64_be()?;
                let pong_time = r.read_i64_be()?;
                Ok(Self::NewIncomingConnection {
                    server_addr,
                    internal_ids,
                    ping_time,
                    pong_time,
                })
            }
            ID_DISCONNECTION_NOTIFICATION => Ok(Self::DisconnectionNotification),
            other => Err(BufferError::InvalidPacket(format!(
                "unknown connected RakNet packet id 0x{:02x}",
                other
            ))),
        }
    }

    pub fn encode(&self, max_capacity: usize) -> Result<Vec<u8>, BufferError> {
        let mut w = PacketWriter::with_max_capacity(max_capacity);
        match self {
            Self::ConnectedPing { ping_time } => {
                w.write_u8(ID_CONNECTED_PING)?;
                w.write_i64_be(*ping_time)?;
            }
            Self::ConnectedPong {
                ping_time,
                pong_time,
            } => {
                w.write_u8(ID_CONNECTED_PONG)?;
                w.write_i64_be(*ping_time)?;
                w.write_i64_be(*pong_time)?;
            }
            Self::ConnectionRequest {
                client_guid,
                request_time,
                use_security,
            } => {
                w.write_u8(ID_CONNECTION_REQUEST)?;
                w.write_u64_be(*client_guid)?;
                w.write_i64_be(*request_time)?;
                w.write_u8(u8::from(*use_security))?;
            }
            Self::ConnectionRequestAccepted {
                client_addr,
                system_index,
                internal_ids,
                request_time,
                accepted_time,
            } => {
                w.write_u8(ID_CONNECTION_REQUEST_ACCEPTED)?;
                w.write_raknet_addr(*client_addr)?;
                w.write_u16_be(*system_index)?;
                for addr in internal_ids {
                    w.write_raknet_addr(*addr)?;
                }
                w.write_i64_be(*request_time)?;
                w.write_i64_be(*accepted_time)?;
            }
            Self::NewIncomingConnection {
                server_addr,
                internal_ids,
                ping_time,
                pong_time,
            } => {
                w.write_u8(ID_NEW_INCOMING_CONNECTION)?;
                w.write_raknet_addr(*server_addr)?;
                for addr in internal_ids {
                    w.write_raknet_addr(*addr)?;
                }
                w.write_i64_be(*ping_time)?;
                w.write_i64_be(*pong_time)?;
            }
            Self::DisconnectionNotification => {
                w.write_u8(ID_DISCONNECTION_NOTIFICATION)?;
            }
        }
        Ok(w.into_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_connected_handshake_and_ping_pong() {
        let req = ConnectedPacket::ConnectionRequest {
            client_guid: 0xABCD_1234,
            request_time: 1000,
            use_security: false,
        };
        assert_eq!(
            ConnectedPacket::decode(&req.encode(256).unwrap()).unwrap(),
            req
        );

        let accepted = ConnectedPacket::ConnectionRequestAccepted {
            client_addr: "127.0.0.1:54321".parse().unwrap(),
            system_index: 0,
            internal_ids: default_internal_addresses(),
            request_time: 1000,
            accepted_time: 1005,
        };
        assert_eq!(
            ConnectedPacket::decode(&accepted.encode(512).unwrap()).unwrap(),
            accepted
        );

        let incoming = ConnectedPacket::NewIncomingConnection {
            server_addr: "127.0.0.1:19132".parse().unwrap(),
            internal_ids: default_internal_addresses(),
            ping_time: 1005,
            pong_time: 1010,
        };
        assert_eq!(
            ConnectedPacket::decode(&incoming.encode(512).unwrap()).unwrap(),
            incoming
        );

        let ping = ConnectedPacket::ConnectedPing { ping_time: 777 };
        assert_eq!(
            ConnectedPacket::decode(&ping.encode(64).unwrap()).unwrap(),
            ping
        );

        let pong = ConnectedPacket::ConnectedPong {
            ping_time: 777,
            pong_time: 780,
        };
        assert_eq!(
            ConnectedPacket::decode(&pong.encode(64).unwrap()).unwrap(),
            pong
        );

        let disc = ConnectedPacket::DisconnectionNotification;
        assert_eq!(
            ConnectedPacket::decode(&disc.encode(16).unwrap()).unwrap(),
            disc
        );
    }
}
