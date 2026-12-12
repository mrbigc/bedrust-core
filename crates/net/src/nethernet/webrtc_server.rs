use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::Once;
use std::time::{Duration, Instant};

use bedrust_config::ServerConfig;
use str0m::change::SdpOffer;
use str0m::channel::ChannelId;
use str0m::crypto::from_feature_flags;
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig};

use crate::nethernet::framing::{
    encode_nethernet_segments, SegmentReassembler, DEFAULT_NETHERNET_SEGMENT_SIZE,
};
use crate::nethernet::identity::{
    extract_sdp_fingerprint, inject_identity_into_sdp, NetherNetServerIdentity,
};
use crate::queue::BoundedPacketQueue;
use crate::raknet::connected::ID_GAME_PACKET_WRAPPER;
use crate::server::ServerEvent;

/// Maximum HTTP SDP Offer body accepted by `/v1/join/{networkID}` (1 MiB, matching `go-nethernet`).
pub const MAX_SDP_BODY_BYTES: usize = 1024 * 1024;
/// Maximum HTTP header block size (16 KiB).
const MAX_HTTP_HEADER_BYTES: usize = 16 * 1024;
/// Maximum reassembled NetherNet DataChannel message size (4 MiB).
const MAX_NETHERNET_MESSAGE_BYTES: usize = 4 * 1024 * 1024;

static CRYPTO_INIT: Once = Once::new();

/// Installs the process-default `str0m` crypto provider (`wincrypto` on Windows, `rust-crypto` on Unix)
/// idempotently across unit/integration tests and server binaries.
pub fn ensure_webrtc_crypto_provider() {
    CRYPTO_INIT.call_once(|| {
        from_feature_flags().install_process_default();
    });
}

fn json_escape_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out
}

struct NetherNetPeer {
    network_id: u64,
    remote_http_peer: SocketAddr,
    rtc: Rtc,
    udp_socket: UdpSocket,
    udp_local_addr: SocketAddr,
    reliable_channel: Option<ChannelId>,
    unreliable_channel: Option<ChannelId>,
    connected_emitted: bool,
    disconnected: bool,
    reassembler: SegmentReassembler,
    last_activity: Instant,
}

/// Full NetherNet HTTP (`/v1/join` + `/v1/join/{networkID}`) and WebRTC (ICE + DTLS + SCTP DataChannel)
/// server transport for Minecraft Bedrock Edition `1.26.70+` (Protocol `2259+`).
pub struct NetherNetServer {
    listener: TcpListener,
    config: ServerConfig,
    identity: NetherNetServerIdentity,
    peers: HashMap<SocketAddr, NetherNetPeer>,
    max_peers: usize,
    timeout: Duration,
    events: BoundedPacketQueue<ServerEvent>,
    next_peer_seq: u16,
    recv_buf: Vec<u8>,
    verbose: bool,
}

impl NetherNetServer {
    pub fn bind(addr: SocketAddr, config: ServerConfig) -> io::Result<Self> {
        ensure_webrtc_crypto_provider();
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        let max_peers = (config.max_players as usize).saturating_mul(2).max(16);
        let timeout = Duration::from_secs(config.connection_timeout_secs);
        let queue_cap = config.max_packet_queue_size;
        Ok(Self {
            listener,
            config,
            identity: NetherNetServerIdentity::generate(),
            peers: HashMap::new(),
            max_peers,
            timeout,
            events: BoundedPacketQueue::with_capacity(queue_cap),
            next_peer_seq: 1,
            recv_buf: vec![0u8; 65_536],
            verbose: false,
        })
    }

    pub fn set_verbose(&mut self, verbose: bool) {
        self.verbose = verbose;
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    pub fn has_peer(&self, addr: &SocketAddr) -> bool {
        self.peers.contains_key(addr)
    }

    pub fn active_sessions(&self) -> usize {
        self.peers.len()
    }

    pub fn pop_event(&mut self) -> Option<ServerEvent> {
        self.events.pop()
    }

    fn allocate_synthetic_addr(&mut self, tcp_peer: SocketAddr) -> SocketAddr {
        let seq = self.next_peer_seq;
        self.next_peer_seq = self.next_peer_seq.wrapping_add(1).max(1);
        let hi = ((seq >> 8) & 0xFF) as u8;
        let lo = (seq & 0xFF) as u8;
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 254, hi, lo)), tcp_peer.port())
    }

    /// Sends a Bedrock packet batch over the peer's WebRTC `ReliableDataChannel`.
    /// Automatically strips any leading `0xFE` RakNet game-packet wrapper byte and splits
    /// payloads > 10,000 bytes using NetherNet's 1-byte remaining-segment counter.
    pub fn send_reliable_payload(&mut self, addr: SocketAddr, payload: Vec<u8>) -> io::Result<()> {
        let raw = if payload.first() == Some(&ID_GAME_PACKET_WRAPPER) {
            &payload[1..]
        } else {
            &payload[..]
        };
        if raw.is_empty() {
            return Ok(());
        }

        let segments = encode_nethernet_segments(raw, DEFAULT_NETHERNET_SEGMENT_SIZE)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;

        let mut pending_events = Vec::new();
        if let Some(peer) = self.peers.get_mut(&addr) {
            let Some(cid) = peer.reliable_channel else {
                return Ok(());
            };
            for seg in segments {
                if let Some(mut ch) = peer.rtc.channel(cid) {
                    if let Err(e) = ch.write(true, &seg) {
                        if self.verbose {
                            eprintln!(
                                "[bedrust-core][nethernet] channel write error to {}: {}",
                                addr, e
                            );
                        }
                        peer.disconnected = true;
                        break;
                    }
                } else {
                    break;
                }
                Self::drain_peer_outputs(addr, peer, &mut pending_events, self.verbose);
            }
        }
        for ev in pending_events {
            let _ = self.events.push(ev);
        }
        Ok(())
    }

    /// Non-blocking poll driving HTTP `/v1/join` requests and all active WebRTC ICE/DTLS/SCTP peers.
    pub fn poll_once(&mut self, online_players: u32) -> io::Result<bool> {
        let mut had_io = false;

        // 1. Accept up to 4 pending HTTP signaling connections
        for _ in 0..4 {
            match self.listener.accept() {
                Ok((mut stream, peer)) => {
                    had_io = true;
                    let _ = stream.set_nodelay(true);
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                    if let Err(e) = self.handle_http_connection(&mut stream, peer, online_players) {
                        if self.verbose {
                            eprintln!(
                                "[bedrust-core][nethernet] HTTP handler error from {}: {}",
                                peer, e
                            );
                        }
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }

        // 2. Drive active WebRTC UDP sockets & timers
        let now = Instant::now();
        let peer_addrs: Vec<SocketAddr> = self.peers.keys().copied().collect();
        let mut pending_events = Vec::new();
        let mut to_remove = Vec::new();

        for addr in peer_addrs {
            let Some(peer) = self.peers.get_mut(&addr) else {
                continue;
            };

            // Read up to 64 incoming UDP datagrams (STUN / DTLS / SCTP) for this peer
            for _ in 0..64 {
                match peer.udp_socket.recv_from(&mut self.recv_buf) {
                    Ok((n, source)) => {
                        if n == 0 {
                            continue;
                        }
                        had_io = true;
                        peer.last_activity = now;
                        if let Ok(contents) = self.recv_buf[..n].try_into() {
                            let input = Input::Receive(
                                Instant::now(),
                                Receive {
                                    proto: Protocol::Udp,
                                    source,
                                    destination: peer.udp_local_addr,
                                    contents,
                                },
                            );
                            if let Err(e) = peer.rtc.handle_input(input) {
                                if self.verbose {
                                    eprintln!(
                                        "[bedrust-core][nethernet] rtc handle_input error for {}: {}",
                                        addr, e
                                    );
                                }
                                peer.disconnected = true;
                                break;
                            }
                            Self::drain_peer_outputs(addr, peer, &mut pending_events, self.verbose);
                        }
                    }
                    Err(e)
                        if e.kind() == io::ErrorKind::WouldBlock
                            || e.kind() == io::ErrorKind::TimedOut =>
                    {
                        break;
                    }
                    Err(_) => {
                        // Windows UDP WSAECONNRESET (ICMP Port Unreachable) can occur transiently during ICE checks; ignore and continue
                        break;
                    }
                }
            }

            // Advance str0m timers and drain all resulting outputs
            if !peer.disconnected && peer.rtc.is_alive() {
                if peer
                    .rtc
                    .handle_input(Input::Timeout(Instant::now()))
                    .is_err()
                {
                    peer.disconnected = true;
                } else {
                    Self::drain_peer_outputs(addr, peer, &mut pending_events, self.verbose);
                }
            }

            let timed_out = now.saturating_duration_since(peer.last_activity) > self.timeout;
            if peer.disconnected || !peer.rtc.is_alive() || timed_out {
                to_remove.push((addr, timed_out));
            }
        }

        for ev in pending_events {
            let _ = self.events.push(ev);
        }

        for (addr, timed_out) in to_remove {
            if let Some(removed) = self.peers.remove(&addr) {
                if self.verbose {
                    eprintln!(
                        "[bedrust-core][nethernet] peer closed: {} (http_peer={}, timed_out={})",
                        addr, removed.remote_http_peer, timed_out
                    );
                }
                if removed.connected_emitted {
                    let ev = if timed_out {
                        ServerEvent::SessionTimedOut { addr }
                    } else {
                        ServerEvent::SessionDisconnected { addr }
                    };
                    let _ = self.events.push(ev);
                }
            }
        }

        Ok(had_io)
    }

    fn drain_peer_outputs(
        addr: SocketAddr,
        peer: &mut NetherNetPeer,
        events: &mut Vec<ServerEvent>,
        verbose: bool,
    ) {
        loop {
            if !peer.rtc.is_alive() {
                peer.disconnected = true;
                break;
            }
            match peer.rtc.poll_output() {
                Ok(Output::Timeout(_)) => break,
                Ok(Output::Transmit(t)) => {
                    let _ = peer.udp_socket.send_to(&t.contents, t.destination);
                }
                Ok(Output::Event(ev)) => match ev {
                    Event::Connected => {
                        if verbose {
                            eprintln!(
                                "[bedrust-core][nethernet] WebRTC ICE+DTLS connected for {} (http_peer={})",
                                addr, peer.remote_http_peer
                            );
                        }
                    }
                    Event::IceConnectionStateChange(state) => {
                        if verbose {
                            eprintln!(
                                "[bedrust-core][nethernet] ICE state -> {:?} for {}",
                                state, addr
                            );
                        }
                        if state == IceConnectionState::Disconnected {
                            peer.disconnected = true;
                        }
                    }
                    Event::ChannelOpen(cid, label) => {
                        if verbose {
                            eprintln!(
                                "[bedrust-core][nethernet] DataChannel opened: label='{}' for {}",
                                label, addr
                            );
                        }
                        if label == "ReliableDataChannel" {
                            peer.reliable_channel = Some(cid);
                            if !peer.connected_emitted {
                                peer.connected_emitted = true;
                                events.push(ServerEvent::ClientConnected {
                                    addr,
                                    client_guid: peer.network_id,
                                });
                            }
                        } else if label == "UnreliableDataChannel" {
                            peer.unreliable_channel = Some(cid);
                        } else if peer.reliable_channel.is_none() {
                            peer.reliable_channel = Some(cid);
                            if !peer.connected_emitted {
                                peer.connected_emitted = true;
                                events.push(ServerEvent::ClientConnected {
                                    addr,
                                    client_guid: peer.network_id,
                                });
                            }
                        }
                    }
                    Event::ChannelData(cd) => {
                        if peer.reliable_channel.is_some() && Some(cd.id) != peer.reliable_channel {
                            continue;
                        }
                        match peer.reassembler.push_segment(&cd.data) {
                            Ok(Some(message)) => {
                                let mut wrapped = Vec::with_capacity(1 + message.len());
                                wrapped.push(ID_GAME_PACKET_WRAPPER);
                                wrapped.extend_from_slice(&message);
                                events.push(ServerEvent::GamePacketReceived {
                                    addr,
                                    payload: wrapped,
                                });
                            }
                            Ok(None) => {}
                            Err(e) => {
                                if verbose {
                                    eprintln!(
                                        "[bedrust-core][nethernet] segment reassembly error from {}: {}",
                                        addr, e
                                    );
                                }
                            }
                        }
                    }
                    Event::ChannelClose(cid) if Some(cid) == peer.reliable_channel => {
                        peer.disconnected = true;
                    }
                    _ => {}
                },
                Err(e) => {
                    if verbose {
                        eprintln!(
                            "[bedrust-core][nethernet] poll_output error for {}: {}",
                            addr, e
                        );
                    }
                    peer.disconnected = true;
                    break;
                }
            }
        }
    }

    fn handle_http_connection(
        &mut self,
        stream: &mut TcpStream,
        peer: SocketAddr,
        online_players: u32,
    ) -> io::Result<()> {
        let mut raw = Vec::with_capacity(4096);
        let mut chunk = [0u8; 4096];

        // Read HTTP headers (detecting TLS ClientHello immediately on the first byte)
        let header_end = loop {
            let n = match stream.read(&mut chunk) {
                Ok(0) => return Ok(()),
                Ok(n) => n,
                Err(_) => return Ok(()),
            };
            if raw.is_empty() && chunk[0] == 0x16 {
                // TLS Handshake ClientHello from Bedrock's initial https://host:port/v1/join probe.
                // Closing immediately causes Bedrock to fall back to http://host:port/v1/join without delay.
                if self.verbose {
                    eprintln!(
                        "[bedrust-core][nethernet] TLS probe from {} -> immediate close for HTTP fallback",
                        peer
                    );
                }
                return Ok(());
            }
            raw.extend_from_slice(&chunk[..n]);
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
            if raw.len() > MAX_HTTP_HEADER_BYTES {
                Self::write_http_response(
                    stream,
                    "431 Request Header Fields Too Large",
                    "text/plain",
                    b"Headers too large",
                );
                return Ok(());
            }
        };

        let header_str = String::from_utf8_lossy(&raw[..header_end]).into_owned();
        let mut lines = header_str.lines();
        let request_line = lines.next().unwrap_or("");
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or("");
        let raw_target = parts.next().unwrap_or("");
        let path = raw_target.split('?').next().unwrap_or(raw_target);

        let mut content_length: usize = 0;
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-length") {
                    if let Ok(len) = v.trim().parse::<usize>() {
                        content_length = len;
                    }
                }
            }
        }

        if content_length > MAX_SDP_BODY_BYTES {
            Self::write_http_response(
                stream,
                "413 Payload Too Large",
                "text/plain",
                b"SDP offer is too large",
            );
            return Ok(());
        }

        while raw.len().saturating_sub(header_end) < content_length {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => raw.extend_from_slice(&chunk[..n]),
                Err(_) => break,
            }
        }

        let body_bytes = if raw.len() >= header_end + content_length {
            &raw[header_end..header_end + content_length]
        } else {
            &raw[header_end..]
        };

        if method == "GET" && (path == "/v1/join" || path == "/ping") {
            let game_type: u8 = match self.config.gamemode.trim().to_ascii_lowercase().as_str() {
                "creative" => 1,
                "adventure" => 2,
                _ => 0,
            };
            let status_json = format!(
                r#"{{"name":"{}","protocol":{},"version":"{}","level":"{}","players":{},"maxPlayers":{},"gameType":{}}}"#,
                json_escape_str(&self.config.server_name),
                self.config.protocol_version,
                json_escape_str(&self.config.game_version),
                json_escape_str(&self.config.world_name),
                online_players,
                self.config.max_players,
                game_type
            );
            if self.verbose {
                eprintln!(
                    "[bedrust-core][nethernet] GET {} from {} -> 200 OK ({})",
                    raw_target, peer, status_json
                );
            }
            Self::write_http_response(stream, "200 OK", "application/json", status_json.as_bytes());
            return Ok(());
        }

        if method == "POST" {
            if let Some(net_id_str) = path.strip_prefix("/v1/join/") {
                let Ok(network_id) = net_id_str.parse::<u64>() else {
                    Self::write_http_response(
                        stream,
                        "400 Bad Request",
                        "text/plain",
                        b"Network ID must be uint64",
                    );
                    return Ok(());
                };

                if body_bytes.is_empty() {
                    Self::write_http_response(
                        stream,
                        "400 Bad Request",
                        "text/plain",
                        b"Missing SDP offer in request body",
                    );
                    return Ok(());
                }

                if self.peers.len() >= self.max_peers {
                    Self::write_http_response(
                        stream,
                        "503 Service Unavailable",
                        "text/plain",
                        b"Server full",
                    );
                    return Ok(());
                }

                let offer_str = String::from_utf8_lossy(body_bytes);
                if self.verbose {
                    eprintln!(
                        "[bedrust-core][nethernet] POST {} from {} (network_id={}, offer_bytes={})",
                        raw_target,
                        peer,
                        network_id,
                        offer_str.len()
                    );
                }

                let offer = match SdpOffer::from_sdp_string(&offer_str) {
                    Ok(o) => o,
                    Err(e) => {
                        if self.verbose {
                            eprintln!(
                                "[bedrust-core][nethernet] invalid SDP offer from {}: {}",
                                peer, e
                            );
                        }
                        Self::write_http_response(
                            stream,
                            "400 Bad Request",
                            "text/plain",
                            b"Invalid SDP offer",
                        );
                        return Ok(());
                    }
                };

                // Bind WebRTC UDP socket on the exact local IP address the client used to reach TCP
                let tcp_local_ip = stream
                    .local_addr()
                    .map(|a| a.ip())
                    .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
                let bind_ip = if tcp_local_ip.is_unspecified() {
                    IpAddr::V4(Ipv4Addr::LOCALHOST)
                } else {
                    tcp_local_ip
                };

                let udp_socket = UdpSocket::bind(SocketAddr::new(bind_ip, 0))?;
                udp_socket.set_nonblocking(true)?;
                let udp_local_addr = udp_socket.local_addr()?;

                let mut rtc = RtcConfig::new().build(Instant::now());
                let cand = Candidate::host(udp_local_addr, "udp")
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
                rtc.add_local_candidate(cand);

                let synthetic_addr = self.allocate_synthetic_addr(peer);
                let mut nn_peer = NetherNetPeer {
                    network_id,
                    remote_http_peer: peer,
                    rtc,
                    udp_socket,
                    udp_local_addr,
                    reliable_channel: None,
                    unreliable_channel: None,
                    connected_emitted: false,
                    disconnected: false,
                    reassembler: SegmentReassembler::new(MAX_NETHERNET_MESSAGE_BYTES),
                    last_activity: Instant::now(),
                };

                let mut init_events = Vec::new();
                Self::drain_peer_outputs(
                    synthetic_addr,
                    &mut nn_peer,
                    &mut init_events,
                    self.verbose,
                );

                let answer = match nn_peer.rtc.sdp_api().accept_offer(offer) {
                    Ok(a) => a,
                    Err(e) => {
                        if self.verbose {
                            eprintln!(
                                "[bedrust-core][nethernet] accept_offer failed from {}: {}",
                                peer, e
                            );
                        }
                        Self::write_http_response(
                            stream,
                            "500 Internal Server Error",
                            "text/plain",
                            b"Failed to accept SDP offer",
                        );
                        return Ok(());
                    }
                };

                Self::drain_peer_outputs(
                    synthetic_addr,
                    &mut nn_peer,
                    &mut init_events,
                    self.verbose,
                );
                for ev in init_events {
                    let _ = self.events.push(ev);
                }

                let mut answer_sdp = answer.to_sdp_string();
                if !answer_sdp.contains("a=max-message-size:") {
                    answer_sdp.push_str("a=max-message-size:262144\r\n");
                }
                if let Some((alg, dig)) = extract_sdp_fingerprint(&answer_sdp) {
                    if let Some(id_b64) = self.identity.sign_sdp_identity(&alg, &dig) {
                        answer_sdp = inject_identity_into_sdp(&answer_sdp, &id_b64);
                    }
                }

                self.peers.insert(synthetic_addr, nn_peer);

                if self.verbose {
                    eprintln!(
                        "[bedrust-core][nethernet] Sent SDP Answer to {} (peer_id={}, webrtc_udp={}, sdp_bytes={})",
                        peer,
                        synthetic_addr,
                        udp_local_addr,
                        answer_sdp.len()
                    );
                }

                Self::write_http_response(
                    stream,
                    "200 OK",
                    "application/sdp",
                    answer_sdp.as_bytes(),
                );
                return Ok(());
            }
        }

        Self::write_http_response(stream, "404 Not Found", "text/plain", b"Not Found");
        Ok(())
    }

    fn write_http_response(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) {
        let header = format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            status,
            content_type,
            body.len()
        );
        let _ = stream.write_all(header.as_bytes());
        if !body.is_empty() {
            let _ = stream.write_all(body);
        }
        let _ = stream.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use str0m::change::SdpAnswer;

    #[test]
    fn live_nethernet_webrtc_join_status_and_datachannel_roundtrip() {
        ensure_webrtc_crypto_provider();
        let cfg = ServerConfig::default();
        let mut server = NetherNetServer::bind("127.0.0.1:0".parse().unwrap(), cfg).unwrap();
        let http_addr = server.local_addr().unwrap();

        // 1. TLS ClientHello probe (first byte 0x16) closes cleanly for HTTP fallback
        {
            let mut tls_probe = TcpStream::connect(http_addr).unwrap();
            tls_probe
                .write_all(&[0x16, 0x03, 0x01, 0x00, 0x05])
                .unwrap();
            let _ = server.poll_once(2).unwrap();
        }

        // 2. GET /v1/join?version=1.26.70&protocol=2259&platform=7&id=424242
        {
            let mut ping_conn = TcpStream::connect(http_addr).unwrap();
            ping_conn
                .write_all(
                    b"GET /v1/join?version=1.26.70&protocol=2259&platform=7&id=424242 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
                )
                .unwrap();
            assert!(server.poll_once(2).unwrap());
            let mut resp = String::new();
            ping_conn.read_to_string(&mut resp).unwrap();
            assert!(resp.starts_with("HTTP/1.1 200 OK"));
            assert!(resp.contains(r#""name":"bedrust-core Server""#));
            assert!(resp.contains(r#""protocol":2259"#));
            assert!(resp.contains(r#""version":"1.26.70""#));
            assert!(resp.contains(r#""players":2"#));
        }

        // 3. Real str0m WebRTC client creates Offer with ReliableDataChannel + UnreliableDataChannel
        let client_udp = UdpSocket::bind("127.0.0.1:0").unwrap();
        client_udp.set_nonblocking(true).unwrap();
        let client_udp_addr = client_udp.local_addr().unwrap();

        let mut client_rtc = RtcConfig::new().build(Instant::now());
        client_rtc.add_local_candidate(Candidate::host(client_udp_addr, "udp").unwrap());
        loop {
            if matches!(client_rtc.poll_output().unwrap(), Output::Timeout(_)) {
                break;
            }
        }

        let mut change = client_rtc.sdp_api();
        let reliable_cid = change.add_channel("ReliableDataChannel".to_string());
        let _unreliable_cid = change.add_channel("UnreliableDataChannel".to_string());
        let (offer, pending) = change.apply().unwrap();
        loop {
            if matches!(client_rtc.poll_output().unwrap(), Output::Timeout(_)) {
                break;
            }
        }

        let offer_sdp = offer.to_sdp_string();
        let post_req = format!(
            "POST /v1/join/424242 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{}",
            offer_sdp.len(),
            offer_sdp
        );
        let mut offer_conn = TcpStream::connect(http_addr).unwrap();
        offer_conn.write_all(post_req.as_bytes()).unwrap();
        assert!(server.poll_once(0).unwrap());

        let mut post_resp = String::new();
        offer_conn.read_to_string(&mut post_resp).unwrap();
        assert!(post_resp.starts_with("HTTP/1.1 200 OK"));
        assert!(post_resp.contains("Content-Type: application/sdp"));
        let (_, answer_body) = post_resp.split_once("\r\n\r\n").unwrap();
        assert!(answer_body.contains("a=identity:"));
        assert!(answer_body.contains("a=max-message-size:"));

        let answer = SdpAnswer::from_sdp_string(answer_body).unwrap();
        client_rtc.sdp_api().accept_answer(pending, answer).unwrap();

        // 4. Drive both client & server UDP loops until ReliableDataChannel opens and exchanges segmented packets
        let mut client_channel_open = false;
        let mut server_peer_addr: Option<SocketAddr> = None;
        let mut client_received: Option<Vec<u8>> = None;
        let mut client_reassembler = SegmentReassembler::new(256 * 1024);
        let mut buf = [0u8; 65_536];

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut sent_from_client = false;
        let mut sent_from_server = false;

        while Instant::now() < deadline {
            // Drain client outputs
            loop {
                match client_rtc.poll_output().unwrap() {
                    Output::Timeout(_) => break,
                    Output::Transmit(t) => {
                        let _ = client_udp.send_to(&t.contents, t.destination);
                    }
                    Output::Event(Event::ChannelOpen(cid, label)) => {
                        if cid == reliable_cid && label == "ReliableDataChannel" {
                            client_channel_open = true;
                        }
                    }
                    Output::Event(Event::ChannelData(cd)) => {
                        if let Some(msg) = client_reassembler.push_segment(&cd.data).unwrap() {
                            client_received = Some(msg);
                        }
                    }
                    Output::Event(_) => {}
                }
            }

            if client_channel_open && !sent_from_client {
                // Send a single-segment NetherNet message (`remaining = 0`, payload `[0x06, 0xc1, 0x01]`)
                if let Some(mut ch) = client_rtc.channel(reliable_cid) {
                    ch.write(true, &[0x00, 0x06, 0xc1, 0x01]).unwrap();
                    sent_from_client = true;
                    continue;
                }
            }

            // Poll server
            let _ = server.poll_once(0).unwrap();
            while let Some(ev) = server.pop_event() {
                match ev {
                    ServerEvent::ClientConnected { addr, client_guid } => {
                        assert_eq!(client_guid, 424242);
                        server_peer_addr = Some(addr);
                    }
                    ServerEvent::GamePacketReceived { addr, payload } => {
                        // Normalized with leading 0xFE
                        assert_eq!(payload, vec![0xFE, 0x06, 0xc1, 0x01]);
                        if !sent_from_server {
                            // Reply with a 25KB payload (> 10,000B -> 3 segments!)
                            let mut big_reply = vec![0xFE];
                            big_reply.extend((0..25_000u32).map(|i| (i % 251) as u8));
                            server.send_reliable_payload(addr, big_reply).unwrap();
                            sent_from_server = true;
                        }
                    }
                    _ => {}
                }
            }

            if client_received.is_some() && server_peer_addr.is_some() {
                break;
            }

            // Read incoming UDP on client
            while let Ok((n, src)) = client_udp.recv_from(&mut buf) {
                if let Ok(contents) = buf[..n].try_into() {
                    client_rtc
                        .handle_input(Input::Receive(
                            Instant::now(),
                            Receive {
                                proto: Protocol::Udp,
                                source: src,
                                destination: client_udp_addr,
                                contents,
                            },
                        ))
                        .unwrap();
                    loop {
                        match client_rtc.poll_output().unwrap() {
                            Output::Timeout(_) => break,
                            Output::Transmit(t) => {
                                let _ = client_udp.send_to(&t.contents, t.destination);
                            }
                            Output::Event(Event::ChannelOpen(cid, label)) => {
                                if cid == reliable_cid && label == "ReliableDataChannel" {
                                    client_channel_open = true;
                                }
                            }
                            Output::Event(Event::ChannelData(cd)) => {
                                if let Some(msg) =
                                    client_reassembler.push_segment(&cd.data).unwrap()
                                {
                                    client_received = Some(msg);
                                }
                            }
                            Output::Event(_) => {}
                        }
                    }
                }
            }

            client_rtc
                .handle_input(Input::Timeout(Instant::now()))
                .unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }

        assert!(
            server_peer_addr.is_some(),
            "server did not emit ClientConnected"
        );
        let got = client_received.expect("client did not receive segmented 25KB server batch");
        let expected: Vec<u8> = (0..25_000u32).map(|i| (i % 251) as u8).collect();
        assert_eq!(got, expected);
    }
}
