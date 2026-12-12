use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

use bedrust_config::ServerConfig;

use crate::nethernet::signaling::{NetherNetSignal, MAX_SIGNAL_BYTES};
use crate::queue::BoundedPacketQueue;
use crate::raknet::offline::format_bedrock_motd;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignalingEvent {
    PingReceived {
        peer: SocketAddr,
    },
    SignalReceived {
        peer: SocketAddr,
        signal: NetherNetSignal,
    },
}

/// Non-blocking HTTP/TCP NetherNet signaling endpoint (`19132/tcp`) for Bedrock 1.26.70+.
/// Responds to HTTP ping probes with Bedrock MOTD metadata and parses incoming
/// NetherNet WebRTC signaling messages into a bounded event queue.
pub struct NetherNetSignalingServer {
    listener: TcpListener,
    config: ServerConfig,
    events: BoundedPacketQueue<SignalingEvent>,
}

impl NetherNetSignalingServer {
    pub fn bind(addr: SocketAddr, config: ServerConfig) -> io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        let queue_cap = config.max_packet_queue_size;
        Ok(Self {
            listener,
            config,
            events: BoundedPacketQueue::with_capacity(queue_cap),
        })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    pub fn pop_event(&mut self) -> Option<SignalingEvent> {
        self.events.pop()
    }

    /// Accepts and handles at most one pending HTTP signaling connection without blocking.
    pub fn poll_once(&mut self, online_players: u32) -> io::Result<bool> {
        match self.listener.accept() {
            Ok((mut stream, peer)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
                self.handle_connection(&mut stream, peer, online_players)?;
                Ok(true)
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn handle_connection(
        &mut self,
        stream: &mut TcpStream,
        peer: SocketAddr,
        online_players: u32,
    ) -> io::Result<()> {
        let mut buf = vec![0u8; MAX_SIGNAL_BYTES.min(8192)];
        let n = match stream.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(_) => return Ok(()),
        };
        let req = String::from_utf8_lossy(&buf[..n]);
        let first_line = req.lines().next().unwrap_or("");

        if first_line.starts_with("GET ") {
            let port = self.local_addr().map(|a| a.port()).unwrap_or(19132);
            let motd = format_bedrock_motd(&self.config, online_players, port, port + 1);
            let body = format!(
                "{{\"serverName\":\"{}\",\"version\":\"{}\",\"protocol\":{},\"motd\":\"{}\"}}",
                self.config.server_name,
                self.config.game_version,
                self.config.protocol_version,
                motd
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = self.events.push(SignalingEvent::PingReceived { peer });
        } else if first_line.starts_with("POST ") {
            let body = req
                .split_once("\r\n\r\n")
                .map(|(_, b)| b.trim())
                .unwrap_or("");
            match NetherNetSignal::parse(body) {
                Ok(signal) => {
                    let _ = self
                        .events
                        .push(SignalingEvent::SignalReceived { peer, signal });
                    let resp =
                        "HTTP/1.1 202 Accepted\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK";
                    let _ = stream.write_all(resp.as_bytes());
                }
                Err(_) => {
                    let resp = "HTTP/1.1 400 Bad Request\r\nContent-Length: 11\r\nConnection: close\r\n\r\nBad Signal!";
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        } else {
            let resp =
                "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(resp.as_bytes());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_tcp_loopback_nethernet_ping_and_signal_exchange() {
        let cfg = ServerConfig::default();
        let mut srv = NetherNetSignalingServer::bind("127.0.0.1:0".parse().unwrap(), cfg).unwrap();
        let addr = srv.local_addr().unwrap();

        // 1. HTTP GET ping
        let mut c1 = TcpStream::connect(addr).unwrap();
        c1.write_all(b"GET /ping HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        assert!(srv.poll_once(3).unwrap());
        let mut resp = String::new();
        c1.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert!(resp.contains("MCPE;bedrust-core Server;2259;1.26.70;3;20;"));
        assert!(matches!(
            srv.pop_event(),
            Some(SignalingEvent::PingReceived { .. })
        ));

        // 2. HTTP POST NetherNet CONNECTREQUEST signal
        let sig = NetherNetSignal::ConnectRequest {
            session_id: 987654,
            sdp: "v=0".to_string(),
        };
        let body = sig.encode();
        let req = format!(
            "POST /signal HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let mut c2 = TcpStream::connect(addr).unwrap();
        c2.write_all(req.as_bytes()).unwrap();
        assert!(srv.poll_once(3).unwrap());
        let mut resp2 = String::new();
        c2.read_to_string(&mut resp2).unwrap();
        assert!(resp2.starts_with("HTTP/1.1 202 Accepted"));
        assert!(matches!(
            srv.pop_event(),
            Some(SignalingEvent::SignalReceived { signal, .. }) if signal == sig
        ));
    }
}
