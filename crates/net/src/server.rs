use std::io;
use std::net::SocketAddr;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bedrust_config::{ServerConfig, MIN_MTU_SIZE};

use crate::connection::{ConnectionManager, ConnectionState};
use crate::queue::BoundedPacketQueue;
use crate::raknet::connected::{
    default_internal_addresses, ConnectedPacket, ID_CONNECTED_PING, ID_CONNECTION_REQUEST,
    ID_DISCONNECTION_NOTIFICATION, ID_GAME_PACKET_WRAPPER, ID_NEW_INCOMING_CONNECTION,
};
use crate::raknet::offline::{
    format_bedrock_motd, is_supported_raknet_protocol, OfflinePacket, ID_OPEN_CONNECTION_REQUEST_1,
    ID_OPEN_CONNECTION_REQUEST_2, ID_UNCONNECTED_PING, ID_UNCONNECTED_PING_OPEN_CONNECTIONS,
};
use crate::raknet::reliability::{
    split_payload_for_mtu, AckNack, Datagram, Frame, Reliability, ID_ACK, ID_FRAME_SET_MAX,
    ID_FRAME_SET_MIN, ID_NACK,
};
use crate::raknet::RAKNET_PROTOCOL_VERSION;
use crate::transport::Transport;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerEvent {
    SessionOpened {
        addr: SocketAddr,
        client_guid: u64,
        mtu_size: u16,
    },
    ClientConnected {
        addr: SocketAddr,
        client_guid: u64,
    },
    GamePacketReceived {
        addr: SocketAddr,
        payload: Vec<u8>,
    },
    PayloadReceived {
        addr: SocketAddr,
        payload: Vec<u8>,
    },
    SessionDisconnected {
        addr: SocketAddr,
    },
    SessionTimedOut {
        addr: SocketAddr,
    },
}

fn current_timestamp_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub struct RakNetServer<T: Transport> {
    transport: T,
    config: ServerConfig,
    connections: ConnectionManager,
    events: BoundedPacketQueue<ServerEvent>,
    recv_buf: Vec<u8>,
    verbose: bool,
}

impl<T: Transport> RakNetServer<T> {
    pub fn new(transport: T, config: ServerConfig) -> io::Result<Self> {
        let timeout = Duration::from_secs(config.connection_timeout_secs);
        let max_conns = (config.max_players as usize).saturating_mul(2).max(16);
        let queue_cap = config.max_packet_queue_size;
        let max_buf = (config.max_mtu_size as usize).max(2048);

        transport.set_read_timeout(Some(Duration::from_millis(5)))?;

        Ok(Self {
            transport,
            config,
            connections: ConnectionManager::new(max_conns, timeout),
            events: BoundedPacketQueue::with_capacity(queue_cap),
            recv_buf: vec![0u8; max_buf],
            verbose: false,
        })
    }

    pub fn set_verbose(&mut self, verbose: bool) {
        self.verbose = verbose;
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.transport.local_addr()
    }

    pub fn pop_event(&mut self) -> Option<ServerEvent> {
        self.events.pop()
    }

    pub fn active_sessions(&self) -> usize {
        self.connections.len()
    }

    /// Sends a reliable-ordered payload wrapped in one or more MTU-safe RakNet Datagrams
    /// (automatically fragmenting payloads larger than session MTU) and tracks each datagram
    /// in the session's bounded retransmission queue.
    pub fn send_reliable_payload(&mut self, peer: SocketAddr, payload: Vec<u8>) -> io::Result<()> {
        let now = Instant::now();
        let datagrams: Vec<Vec<u8>> = if let Some(session) = self.connections.get_mut(&peer) {
            let mtu = session.mtu_size;
            let compound_id = session.next_compound_id();
            let ordered_idx = session.next_ordered();
            let parts = split_payload_for_mtu(&payload, mtu, compound_id);
            let mut out = Vec::with_capacity(parts.len());

            for (split, chunk) in parts {
                let seq = session.next_sequence();
                let reliable_idx = session.next_reliable();
                let dgram = Datagram {
                    flags: 0x84,
                    sequence_number: seq,
                    frames: vec![Frame {
                        reliability: Reliability::ReliableOrdered,
                        reliable_index: Some(reliable_idx),
                        sequenced_index: None,
                        ordered_index: Some(ordered_idx),
                        order_channel: Some(0),
                        split,
                        payload: chunk,
                    }],
                };
                if let Ok(bytes) = dgram.encode((mtu as usize).max(2048)) {
                    let _ = session.retransmission.track(seq, bytes.clone(), now);
                    out.push(bytes);
                }
            }
            out
        } else {
            Vec::new()
        };

        for bytes in datagrams {
            let _ = self.transport.send_to(&bytes, peer)?;
        }
        Ok(())
    }

    /// Processes a single incoming UDP datagram (if available before read timeout),
    /// retransmits timed-out reliable datagrams, and evicts timed-out sessions.
    pub fn poll_once(&mut self) -> io::Result<bool> {
        let now = Instant::now();
        for addr in self.connections.evict_timed_out(now) {
            let _ = self.events.push(ServerEvent::SessionTimedOut { addr });
        }
        for (peer, raw) in self.connections.collect_retransmissions(now) {
            let _ = self.transport.send_to(&raw, peer);
        }

        match self.transport.recv_from(&mut self.recv_buf) {
            Ok((len, peer)) => {
                if len == 0 {
                    return Ok(true);
                }
                let packet = self.recv_buf[..len].to_vec();
                if self.verbose
                    && packet[0] != ID_UNCONNECTED_PING
                    && packet[0] != ID_UNCONNECTED_PING_OPEN_CONNECTIONS
                {
                    eprintln!(
                        "[bedrust-core][udp] recv id=0x{:02x} len={} from {}",
                        packet[0], len, peer
                    );
                }
                self.handle_packet(&packet, peer, now)?;
                Ok(true)
            }
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    fn handle_packet(&mut self, data: &[u8], peer: SocketAddr, now: Instant) -> io::Result<()> {
        let id = data[0];
        let local_port = self
            .transport
            .local_addr()
            .map(|a| a.port())
            .unwrap_or(19132);
        let max_mtu = self.config.max_mtu_size;

        match id {
            ID_UNCONNECTED_PING | ID_UNCONNECTED_PING_OPEN_CONNECTIONS => {
                if let Ok(OfflinePacket::UnconnectedPing { ping_time, .. }) =
                    OfflinePacket::decode(data)
                {
                    let motd = format_bedrock_motd(
                        &self.config,
                        self.connections.len() as u32,
                        local_port,
                        local_port.saturating_add(1),
                    );
                    let pong = OfflinePacket::UnconnectedPong {
                        ping_time,
                        server_guid: self.config.server_guid,
                        motd,
                    };
                    if let Ok(encoded) = pong.encode(max_mtu as usize) {
                        let _ = self.transport.send_to(&encoded, peer)?;
                    }
                }
            }
            ID_OPEN_CONNECTION_REQUEST_1 => {
                if let Ok(OfflinePacket::OpenConnectionRequest1 {
                    protocol_version,
                    mtu_size,
                }) = OfflinePacket::decode(data)
                {
                    let reply = if is_supported_raknet_protocol(protocol_version) {
                        let negotiated = mtu_size.clamp(MIN_MTU_SIZE, max_mtu);
                        OfflinePacket::OpenConnectionReply1 {
                            server_guid: self.config.server_guid,
                            use_security: false,
                            mtu_size: negotiated,
                        }
                    } else {
                        OfflinePacket::IncompatibleProtocolVersion {
                            protocol_version: RAKNET_PROTOCOL_VERSION,
                            server_guid: self.config.server_guid,
                        }
                    };
                    if let Ok(encoded) = reply.encode(max_mtu as usize) {
                        let _ = self.transport.send_to(&encoded, peer)?;
                    }
                }
            }
            ID_OPEN_CONNECTION_REQUEST_2 => {
                if let Ok(OfflinePacket::OpenConnectionRequest2 {
                    mtu_size,
                    client_guid,
                    ..
                }) = OfflinePacket::decode(data)
                {
                    let negotiated = mtu_size.clamp(MIN_MTU_SIZE, max_mtu);
                    if self
                        .connections
                        .upsert_session(peer, client_guid, negotiated, now)
                        .is_ok()
                    {
                        let reply = OfflinePacket::OpenConnectionReply2 {
                            server_guid: self.config.server_guid,
                            client_addr: peer,
                            mtu_size: negotiated,
                            encryption_enabled: false,
                        };
                        if let Ok(encoded) = reply.encode(max_mtu as usize) {
                            let _ = self.transport.send_to(&encoded, peer)?;
                        }
                        let _ = self.events.push(ServerEvent::SessionOpened {
                            addr: peer,
                            client_guid,
                            mtu_size: negotiated,
                        });
                    }
                }
            }
            id if (ID_FRAME_SET_MIN..=ID_FRAME_SET_MAX).contains(&id) => {
                if let Ok(dgram) = Datagram::decode(data) {
                    let mut assembled_payloads = Vec::new();
                    let session_exists = if let Some(session) = self.connections.get_mut(&peer) {
                        session.touch(now);
                        for frame in dgram.frames {
                            let completed = if let Some(split) = &frame.split {
                                session
                                    .reassembler
                                    .insert(split, frame.payload, now)
                                    .ok()
                                    .flatten()
                            } else {
                                Some(frame.payload)
                            };
                            if let Some(payload) = completed {
                                assembled_payloads.push(payload);
                            }
                        }
                        true
                    } else {
                        false
                    };

                    if session_exists {
                        let ack = AckNack {
                            is_ack: true,
                            sequence_numbers: vec![dgram.sequence_number],
                        };
                        if let Ok(encoded_ack) = ack.encode(max_mtu as usize) {
                            let _ = self.transport.send_to(&encoded_ack, peer)?;
                        }

                        for payload in assembled_payloads {
                            self.handle_connected_payload(peer, payload)?;
                        }
                    }
                }
            }
            ID_ACK => {
                if let Ok(ack) = AckNack::decode(data, 512) {
                    if let Some(session) = self.connections.get_mut(&peer) {
                        session.touch(now);
                        session.retransmission.on_ack(&ack.sequence_numbers);
                    }
                }
            }
            ID_NACK => {
                if let Ok(nack) = AckNack::decode(data, 512) {
                    let resends = if let Some(session) = self.connections.get_mut(&peer) {
                        session.touch(now);
                        session.retransmission.on_nack(&nack.sequence_numbers, now)
                    } else {
                        Vec::new()
                    };
                    for raw in resends {
                        let _ = self.transport.send_to(&raw, peer)?;
                    }
                }
            }
            _ => {}
        }

        Ok(())
    }

    fn handle_connected_payload(&mut self, peer: SocketAddr, payload: Vec<u8>) -> io::Result<()> {
        if payload.is_empty() {
            return Ok(());
        }
        match payload[0] {
            ID_CONNECTION_REQUEST => {
                if let Ok(ConnectedPacket::ConnectionRequest { request_time, .. }) =
                    ConnectedPacket::decode(&payload)
                {
                    let accepted = ConnectedPacket::ConnectionRequestAccepted {
                        client_addr: peer,
                        system_index: 0,
                        internal_ids: default_internal_addresses(),
                        request_time,
                        accepted_time: current_timestamp_ms(),
                    };
                    if let Ok(bytes) = accepted.encode(self.config.max_mtu_size as usize) {
                        self.send_reliable_payload(peer, bytes)?;
                    }
                }
            }
            ID_NEW_INCOMING_CONNECTION => {
                if ConnectedPacket::decode(&payload).is_ok() {
                    let guid = if let Some(session) = self.connections.get_mut(&peer) {
                        session.state = ConnectionState::Connected;
                        Some(session.client_guid)
                    } else {
                        None
                    };
                    if let Some(client_guid) = guid {
                        let _ = self.events.push(ServerEvent::ClientConnected {
                            addr: peer,
                            client_guid,
                        });
                    }
                }
            }
            ID_CONNECTED_PING => {
                if let Ok(ConnectedPacket::ConnectedPing { ping_time }) =
                    ConnectedPacket::decode(&payload)
                {
                    let pong = ConnectedPacket::ConnectedPong {
                        ping_time,
                        pong_time: current_timestamp_ms(),
                    };
                    if let Ok(bytes) = pong.encode(64) {
                        self.send_reliable_payload(peer, bytes)?;
                    }
                }
            }
            ID_DISCONNECTION_NOTIFICATION => {
                self.connections.remove(&peer);
                let _ = self
                    .events
                    .push(ServerEvent::SessionDisconnected { addr: peer });
            }
            ID_GAME_PACKET_WRAPPER => {
                let _ = self.events.push(ServerEvent::GamePacketReceived {
                    addr: peer,
                    payload,
                });
            }
            _ => {
                let _ = self.events.push(ServerEvent::PayloadReceived {
                    addr: peer,
                    payload,
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::UdpTransport;
    use std::net::UdpSocket;

    fn send_client_reliable(
        client: &UdpSocket,
        server_addr: SocketAddr,
        seq: u32,
        payload: Vec<u8>,
    ) {
        let dgram = Datagram {
            flags: 0x84,
            sequence_number: seq,
            frames: vec![Frame {
                reliability: Reliability::ReliableOrdered,
                reliable_index: Some(seq),
                sequenced_index: None,
                ordered_index: Some(seq),
                order_channel: Some(0),
                split: None,
                payload,
            }],
        };
        client
            .send_to(&dgram.encode(1400).unwrap(), server_addr)
            .unwrap();
    }

    #[test]
    fn live_udp_loopback_full_raknet_lifecycle() {
        let cfg = ServerConfig {
            bind_address: "127.0.0.1:0".to_string(),
            ..Default::default()
        };
        let bind_addr = cfg.validate().unwrap();

        let transport = UdpTransport::bind(bind_addr).unwrap();
        let mut server = RakNetServer::new(transport, cfg.clone()).unwrap();
        let server_addr = server.local_addr().unwrap();

        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut buf = [0u8; 2048];

        // 1. UnconnectedPing -> UnconnectedPong with Bedrock MOTD
        let ping = OfflinePacket::UnconnectedPing {
            ping_time: 424242,
            client_guid: 0x1111_2222_3333_4444,
        };
        client
            .send_to(&ping.encode(256).unwrap(), server_addr)
            .unwrap();
        assert!(server.poll_once().unwrap());

        let (n, _) = client.recv_from(&mut buf).unwrap();
        match OfflinePacket::decode(&buf[..n]).unwrap() {
            OfflinePacket::UnconnectedPong {
                ping_time,
                server_guid,
                motd,
            } => {
                assert_eq!(ping_time, 424242);
                assert_eq!(server_guid, cfg.server_guid);
                assert!(motd.starts_with("MCPE;bedrust-core Server;"));
            }
            other => panic!("unexpected packet: {:?}", other),
        }

        // 2. OpenConnectionRequest1 -> OpenConnectionReply1
        let req1 = OfflinePacket::OpenConnectionRequest1 {
            protocol_version: RAKNET_PROTOCOL_VERSION,
            mtu_size: 1400,
        };
        client
            .send_to(&req1.encode(1500).unwrap(), server_addr)
            .unwrap();
        assert!(server.poll_once().unwrap());
        let (n, _) = client.recv_from(&mut buf).unwrap();
        assert!(matches!(
            OfflinePacket::decode(&buf[..n]).unwrap(),
            OfflinePacket::OpenConnectionReply1 { mtu_size: 1400, .. }
        ));

        // 3. OpenConnectionRequest2 -> OpenConnectionReply2 + SessionOpened
        let req2 = OfflinePacket::OpenConnectionRequest2 {
            server_addr,
            mtu_size: 1400,
            client_guid: 0x9999_8888,
        };
        client
            .send_to(&req2.encode(256).unwrap(), server_addr)
            .unwrap();
        assert!(server.poll_once().unwrap());
        let (n, _) = client.recv_from(&mut buf).unwrap();
        assert!(matches!(
            OfflinePacket::decode(&buf[..n]).unwrap(),
            OfflinePacket::OpenConnectionReply2 { mtu_size: 1400, .. }
        ));
        assert!(matches!(
            server.pop_event(),
            Some(ServerEvent::SessionOpened {
                client_guid: 0x9999_8888,
                ..
            })
        ));

        // 4. ConnectionRequest -> ACK + ConnectionRequestAccepted
        let conn_req = ConnectedPacket::ConnectionRequest {
            client_guid: 0x9999_8888,
            request_time: 12345,
            use_security: false,
        };
        send_client_reliable(&client, server_addr, 0, conn_req.encode(128).unwrap());
        assert!(server.poll_once().unwrap());

        // Expect ACK (seq 0) and Datagram containing ConnectionRequestAccepted
        let (n1, _) = client.recv_from(&mut buf).unwrap();
        let ack = AckNack::decode(&buf[..n1], 16).unwrap();
        assert!(ack.is_ack && ack.sequence_numbers == vec![0]);

        let (n2, _) = client.recv_from(&mut buf).unwrap();
        let reply_dgram = Datagram::decode(&buf[..n2]).unwrap();
        assert!(matches!(
            ConnectedPacket::decode(&reply_dgram.frames[0].payload).unwrap(),
            ConnectedPacket::ConnectionRequestAccepted {
                request_time: 12345,
                ..
            }
        ));

        // 5. NewIncomingConnection -> ClientConnected event
        let new_inc = ConnectedPacket::NewIncomingConnection {
            server_addr,
            internal_ids: default_internal_addresses(),
            ping_time: 12345,
            pong_time: 12350,
        };
        send_client_reliable(&client, server_addr, 1, new_inc.encode(512).unwrap());
        assert!(server.poll_once().unwrap());
        let (n, _) = client.recv_from(&mut buf).unwrap();
        let ack = AckNack::decode(&buf[..n], 16).unwrap();
        assert_eq!(ack.sequence_numbers, vec![1]);
        assert!(matches!(
            server.pop_event(),
            Some(ServerEvent::ClientConnected {
                client_guid: 0x9999_8888,
                ..
            })
        ));

        // 6. ConnectedPing -> ConnectedPong
        let cping = ConnectedPacket::ConnectedPing { ping_time: 55555 };
        send_client_reliable(&client, server_addr, 2, cping.encode(64).unwrap());
        assert!(server.poll_once().unwrap());
        let _ = client.recv_from(&mut buf).unwrap(); // ACK
        let (n, _) = client.recv_from(&mut buf).unwrap(); // ConnectedPong datagram
        let pong_dgram = Datagram::decode(&buf[..n]).unwrap();
        assert!(matches!(
            ConnectedPacket::decode(&pong_dgram.frames[0].payload).unwrap(),
            ConnectedPacket::ConnectedPong {
                ping_time: 55555,
                ..
            }
        ));

        // 7. 0xfe Game Packet -> GamePacketReceived event
        send_client_reliable(&client, server_addr, 3, vec![0xfe, 0xff, 0x01, 0x02]);
        assert!(server.poll_once().unwrap());
        let _ = client.recv_from(&mut buf).unwrap(); // ACK
        assert!(matches!(
            server.pop_event(),
            Some(ServerEvent::GamePacketReceived { payload, .. })
                if payload == vec![0xfe, 0xff, 0x01, 0x02]
        ));

        // 8. DisconnectionNotification -> SessionDisconnected + 0 active sessions
        let disc = ConnectedPacket::DisconnectionNotification;
        send_client_reliable(&client, server_addr, 4, disc.encode(16).unwrap());
        assert!(server.poll_once().unwrap());
        let _ = client.recv_from(&mut buf).unwrap(); // ACK
        assert!(matches!(
            server.pop_event(),
            Some(ServerEvent::SessionDisconnected { .. })
        ));
        assert_eq!(server.active_sessions(), 0);
    }
}
