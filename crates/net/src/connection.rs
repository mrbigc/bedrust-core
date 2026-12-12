use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use crate::raknet::reliability::{FragmentReassembler, RetransmissionQueue};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    Handshaking,
    Connected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionError {
    ServerFull { max_connections: usize },
}

impl fmt::Display for ConnectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConnectionError::ServerFull { max_connections } => {
                write!(f, "connection table full (max={})", max_connections)
            }
        }
    }
}

impl std::error::Error for ConnectionError {}

pub struct Session {
    pub addr: SocketAddr,
    pub client_guid: u64,
    pub mtu_size: u16,
    pub state: ConnectionState,
    pub last_activity: Instant,
    pub next_send_sequence: u32,
    pub next_reliable_index: u32,
    pub next_ordered_index: u32,
    pub next_compound_id: u16,
    pub reassembler: FragmentReassembler,
    pub retransmission: RetransmissionQueue,
}

impl Session {
    pub fn new(addr: SocketAddr, client_guid: u64, mtu_size: u16, now: Instant) -> Self {
        Self {
            addr,
            client_guid,
            mtu_size,
            state: ConnectionState::Handshaking,
            last_activity: now,
            next_send_sequence: 0,
            next_reliable_index: 0,
            next_ordered_index: 0,
            next_compound_id: 0,
            reassembler: FragmentReassembler::new(
                32,
                256,
                2 * 1024 * 1024,
                Duration::from_secs(10),
            ),
            retransmission: RetransmissionQueue::new(512, Duration::from_millis(250), 8),
        }
    }

    pub fn next_compound_id(&mut self) -> u16 {
        let id = self.next_compound_id;
        self.next_compound_id = self.next_compound_id.wrapping_add(1);
        id
    }

    pub fn touch(&mut self, now: Instant) {
        self.last_activity = now;
    }

    pub fn next_sequence(&mut self) -> u32 {
        let seq = self.next_send_sequence;
        self.next_send_sequence = (self.next_send_sequence + 1) & 0x00FF_FFFF;
        seq
    }

    pub fn next_reliable(&mut self) -> u32 {
        let idx = self.next_reliable_index;
        self.next_reliable_index = (self.next_reliable_index + 1) & 0x00FF_FFFF;
        idx
    }

    pub fn next_ordered(&mut self) -> u32 {
        let idx = self.next_ordered_index;
        self.next_ordered_index = (self.next_ordered_index + 1) & 0x00FF_FFFF;
        idx
    }
}

/// Bounded connection lifecycle manager with timeout eviction.
pub struct ConnectionManager {
    sessions: HashMap<SocketAddr, Session>,
    max_connections: usize,
    timeout: Duration,
}

impl ConnectionManager {
    pub fn new(max_connections: usize, timeout: Duration) -> Self {
        Self {
            sessions: HashMap::new(),
            max_connections,
            timeout,
        }
    }

    pub fn upsert_session(
        &mut self,
        addr: SocketAddr,
        client_guid: u64,
        mtu_size: u16,
        now: Instant,
    ) -> Result<&mut Session, ConnectionError> {
        if !self.sessions.contains_key(&addr) {
            if self.sessions.len() >= self.max_connections {
                return Err(ConnectionError::ServerFull {
                    max_connections: self.max_connections,
                });
            }
            self.sessions
                .insert(addr, Session::new(addr, client_guid, mtu_size, now));
        } else if let Some(s) = self.sessions.get_mut(&addr) {
            s.client_guid = client_guid;
            s.mtu_size = mtu_size;
            s.touch(now);
        }
        Ok(self.sessions.get_mut(&addr).unwrap())
    }

    pub fn get_mut(&mut self, addr: &SocketAddr) -> Option<&mut Session> {
        self.sessions.get_mut(addr)
    }

    pub fn remove(&mut self, addr: &SocketAddr) -> Option<Session> {
        self.sessions.remove(addr)
    }

    pub fn collect_retransmissions(&mut self, now: Instant) -> Vec<(SocketAddr, Vec<u8>)> {
        let mut out = Vec::new();
        for (&addr, session) in &mut self.sessions {
            for raw in session.retransmission.collect_timed_out(now) {
                out.push((addr, raw));
            }
        }
        out
    }

    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }

    pub fn evict_timed_out(&mut self, now: Instant) -> Vec<SocketAddr> {
        let mut evicted = Vec::new();
        self.sessions.retain(|addr, session| {
            session.reassembler.evict_expired(now);
            let alive = now.saturating_duration_since(session.last_activity) < self.timeout;
            if !alive {
                evicted.push(*addr);
            }
            alive
        });
        evicted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_max_connections_and_evicts_timeouts() {
        let mut mgr = ConnectionManager::new(1, Duration::from_secs(5));
        let t0 = Instant::now();
        let a1: SocketAddr = "127.0.0.1:50001".parse().unwrap();
        let a2: SocketAddr = "127.0.0.1:50002".parse().unwrap();

        mgr.upsert_session(a1, 1, 1400, t0).unwrap();
        assert_eq!(
            mgr.upsert_session(a2, 2, 1400, t0).err(),
            Some(ConnectionError::ServerFull { max_connections: 1 })
        );

        let evicted = mgr.evict_timed_out(t0 + Duration::from_secs(6));
        assert_eq!(evicted, vec![a1]);
        assert!(mgr.is_empty());
    }
}
