use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::buffer::{BufferError, PacketReader, PacketWriter};

pub const ID_FRAME_SET_MIN: u8 = 0x80;
pub const ID_FRAME_SET_MAX: u8 = 0x8f;
pub const ID_NACK: u8 = 0xa0;
pub const ID_ACK: u8 = 0xc0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reliability {
    Unreliable = 0,
    UnreliableSequenced = 1,
    Reliable = 2,
    ReliableOrdered = 3,
    ReliableSequenced = 4,
}

impl Reliability {
    pub fn from_bits(bits: u8) -> Result<Self, BufferError> {
        match bits {
            0 => Ok(Self::Unreliable),
            1 => Ok(Self::UnreliableSequenced),
            2 => Ok(Self::Reliable),
            3 => Ok(Self::ReliableOrdered),
            4 => Ok(Self::ReliableSequenced),
            other => Err(BufferError::InvalidPacket(format!(
                "unsupported RakNet reliability mode {}",
                other
            ))),
        }
    }

    pub fn is_reliable(self) -> bool {
        matches!(
            self,
            Self::Reliable | Self::ReliableOrdered | Self::ReliableSequenced
        )
    }

    pub fn is_sequenced(self) -> bool {
        matches!(self, Self::UnreliableSequenced | Self::ReliableSequenced)
    }

    pub fn is_ordered(self) -> bool {
        matches!(
            self,
            Self::UnreliableSequenced | Self::ReliableOrdered | Self::ReliableSequenced
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitInfo {
    pub compound_size: u32,
    pub compound_id: u16,
    pub index: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub reliability: Reliability,
    pub reliable_index: Option<u32>,
    pub sequenced_index: Option<u32>,
    pub ordered_index: Option<u32>,
    pub order_channel: Option<u8>,
    pub split: Option<SplitInfo>,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Datagram {
    pub flags: u8,
    pub sequence_number: u32,
    pub frames: Vec<Frame>,
}

impl Datagram {
    pub fn decode(raw: &[u8]) -> Result<Self, BufferError> {
        let mut r = PacketReader::new(raw);
        let flags = r.read_u8()?;
        if !(ID_FRAME_SET_MIN..=ID_FRAME_SET_MAX).contains(&flags) {
            return Err(BufferError::InvalidPacket(format!(
                "invalid datagram header 0x{:02x}",
                flags
            )));
        }
        let sequence_number = r.read_u24_le()?;
        let mut frames = Vec::new();

        while r.remaining() > 0 {
            let frame_flags = r.read_u8()?;
            let reliability = Reliability::from_bits((frame_flags & 0xe0) >> 5)?;
            let is_split = (frame_flags & 0x10) != 0;
            let bit_length = r.read_u16_be()? as usize;
            let byte_length = bit_length.div_ceil(8);

            let reliable_index = if reliability.is_reliable() {
                Some(r.read_u24_le()?)
            } else {
                None
            };
            let sequenced_index = if reliability.is_sequenced() {
                Some(r.read_u24_le()?)
            } else {
                None
            };
            let (ordered_index, order_channel) = if reliability.is_ordered() {
                (Some(r.read_u24_le()?), Some(r.read_u8()?))
            } else {
                (None, None)
            };
            let split = if is_split {
                let compound_size = r.read_u32_be()?;
                let compound_id = r.read_u16_be()?;
                let index = r.read_u32_be()?;
                Some(SplitInfo {
                    compound_size,
                    compound_id,
                    index,
                })
            } else {
                None
            };

            let payload = r.read_bytes(byte_length)?.to_vec();
            frames.push(Frame {
                reliability,
                reliable_index,
                sequenced_index,
                ordered_index,
                order_channel,
                split,
                payload,
            });
        }

        Ok(Self {
            flags,
            sequence_number,
            frames,
        })
    }

    pub fn encode(&self, max_capacity: usize) -> Result<Vec<u8>, BufferError> {
        let mut w = PacketWriter::with_max_capacity(max_capacity);
        w.write_u8(self.flags)?;
        w.write_u24_le(self.sequence_number)?;
        for frame in &self.frames {
            let mut flags = (frame.reliability as u8) << 5;
            if frame.split.is_some() {
                flags |= 0x10;
            }
            w.write_u8(flags)?;
            let bit_len = u16::try_from(frame.payload.len().saturating_mul(8)).map_err(|_| {
                BufferError::CapacityExceeded {
                    needed: frame.payload.len() * 8,
                    max: u16::MAX as usize,
                }
            })?;
            w.write_u16_be(bit_len)?;

            if let Some(idx) = frame.reliable_index {
                w.write_u24_le(idx)?;
            }
            if let Some(idx) = frame.sequenced_index {
                w.write_u24_le(idx)?;
            }
            if let (Some(idx), Some(ch)) = (frame.ordered_index, frame.order_channel) {
                w.write_u24_le(idx)?;
                w.write_u8(ch)?;
            }
            if let Some(split) = &frame.split {
                w.write_u32_be(split.compound_size)?;
                w.write_u16_be(split.compound_id)?;
                w.write_u32_be(split.index)?;
            }
            w.write_bytes(&frame.payload)?;
        }
        Ok(w.into_bytes())
    }
}

/// Splits an oversized payload into MTU-safe RakNet `SplitInfo` chunks.
/// Reserves 64 bytes for IP/UDP + RakNet Datagram + Frame headers.
pub fn split_payload_for_mtu(
    payload: &[u8],
    mtu_size: u16,
    compound_id: u16,
) -> Vec<(Option<SplitInfo>, Vec<u8>)> {
    let max_chunk = (mtu_size as usize).saturating_sub(64).max(256);
    if payload.len() <= max_chunk {
        return vec![(None, payload.to_vec())];
    }
    let total_parts = payload.len().div_ceil(max_chunk) as u32;
    payload
        .chunks(max_chunk)
        .enumerate()
        .map(|(idx, slice)| {
            (
                Some(SplitInfo {
                    compound_size: total_parts,
                    compound_id,
                    index: idx as u32,
                }),
                slice.to_vec(),
            )
        })
        .collect()
}

/// Range-compressed ACK / NACK sequence record packet (`0xc0` / `0xa0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AckNack {
    pub is_ack: bool,
    pub sequence_numbers: Vec<u32>,
}

impl AckNack {
    pub fn decode(raw: &[u8], max_sequences: usize) -> Result<Self, BufferError> {
        let mut r = PacketReader::new(raw);
        let id = r.read_u8()?;
        let is_ack = match id {
            ID_ACK => true,
            ID_NACK => false,
            other => {
                return Err(BufferError::InvalidPacket(format!(
                    "expected ACK(0xc0) or NACK(0xa0), got 0x{:02x}",
                    other
                )))
            }
        };
        let record_count = r.read_u16_be()? as usize;
        let mut seqs = Vec::new();
        for _ in 0..record_count {
            let is_single = r.read_u8()? != 0;
            let start = r.read_u24_le()?;
            if is_single {
                if seqs.len() >= max_sequences {
                    return Err(BufferError::CapacityExceeded {
                        needed: seqs.len() + 1,
                        max: max_sequences,
                    });
                }
                seqs.push(start);
            } else {
                let end = r.read_u24_le()?;
                if end < start {
                    return Err(BufferError::InvalidPacket(format!(
                        "invalid ACK/NACK range {}..={}",
                        start, end
                    )));
                }
                let count = (end - start) as usize + 1;
                if seqs.len().saturating_add(count) > max_sequences {
                    return Err(BufferError::CapacityExceeded {
                        needed: seqs.len().saturating_add(count),
                        max: max_sequences,
                    });
                }
                for n in start..=end {
                    seqs.push(n);
                }
            }
        }
        Ok(Self {
            is_ack,
            sequence_numbers: seqs,
        })
    }

    pub fn encode(&self, max_capacity: usize) -> Result<Vec<u8>, BufferError> {
        let mut sorted = self.sequence_numbers.clone();
        sorted.sort_unstable();
        sorted.dedup();

        let mut ranges: Vec<(u32, u32)> = Vec::new();
        for seq in sorted {
            if let Some(last) = ranges.last_mut() {
                if seq == last.1 + 1 {
                    last.1 = seq;
                    continue;
                }
            }
            ranges.push((seq, seq));
        }

        let mut w = PacketWriter::with_max_capacity(max_capacity);
        w.write_u8(if self.is_ack { ID_ACK } else { ID_NACK })?;
        w.write_u16_be(ranges.len() as u16)?;
        for (start, end) in ranges {
            if start == end {
                w.write_u8(1)?;
                w.write_u24_le(start)?;
            } else {
                w.write_u8(0)?;
                w.write_u24_le(start)?;
                w.write_u24_le(end)?;
            }
        }
        Ok(w.into_bytes())
    }
}

struct PendingCompound {
    total_parts: usize,
    parts: Vec<Option<Vec<u8>>>,
    received_parts: usize,
    created_at: Instant,
}

/// Bounded RakNet split-packet fragment reassembler with DoS protection limits.
pub struct FragmentReassembler {
    compounds: HashMap<u16, PendingCompound>,
    max_compounds: usize,
    max_split_count: usize,
    max_total_bytes: usize,
    expiration: Duration,
}

impl FragmentReassembler {
    pub fn new(
        max_compounds: usize,
        max_split_count: usize,
        max_total_bytes: usize,
        expiration: Duration,
    ) -> Self {
        Self {
            compounds: HashMap::new(),
            max_compounds,
            max_split_count,
            max_total_bytes,
            expiration,
        }
    }

    pub fn evict_expired(&mut self, now: Instant) {
        self.compounds
            .retain(|_, c| now.saturating_duration_since(c.created_at) < self.expiration);
    }

    pub fn insert(
        &mut self,
        split: &SplitInfo,
        payload: Vec<u8>,
        now: Instant,
    ) -> Result<Option<Vec<u8>>, BufferError> {
        let total = split.compound_size as usize;
        let idx = split.index as usize;
        if total == 0 || total > self.max_split_count || idx >= total {
            return Err(BufferError::InvalidPacket(format!(
                "invalid split metadata: index={} total={} (max={})",
                idx, total, self.max_split_count
            )));
        }

        if !self.compounds.contains_key(&split.compound_id) {
            if self.compounds.len() >= self.max_compounds {
                return Err(BufferError::CapacityExceeded {
                    needed: self.compounds.len() + 1,
                    max: self.max_compounds,
                });
            }
            self.compounds.insert(
                split.compound_id,
                PendingCompound {
                    total_parts: total,
                    parts: vec![None; total],
                    received_parts: 0,
                    created_at: now,
                },
            );
        }

        let entry = self.compounds.get_mut(&split.compound_id).unwrap();
        if entry.total_parts != total {
            return Err(BufferError::InvalidPacket(
                "mismatched split compound_size".to_string(),
            ));
        }

        if entry.parts[idx].is_none() {
            entry.parts[idx] = Some(payload);
            entry.received_parts += 1;
        }

        if entry.received_parts == entry.total_parts {
            let completed = self.compounds.remove(&split.compound_id).unwrap();
            let total_bytes: usize = completed
                .parts
                .iter()
                .map(|p| p.as_ref().map_or(0, Vec::len))
                .sum();
            if total_bytes > self.max_total_bytes {
                return Err(BufferError::CapacityExceeded {
                    needed: total_bytes,
                    max: self.max_total_bytes,
                });
            }
            let mut assembled = Vec::with_capacity(total_bytes);
            for bytes in completed.parts.into_iter().flatten() {
                assembled.extend_from_slice(&bytes);
            }
            return Ok(Some(assembled));
        }

        Ok(None)
    }

    pub fn active_compounds(&self) -> usize {
        self.compounds.len()
    }
}

struct SentDatagram {
    raw_bytes: Vec<u8>,
    last_sent: Instant,
    retries: u8,
}

/// Explicitly bounded reliable datagram retransmission tracker (ACK/NACK + RTO).
pub struct RetransmissionQueue {
    pending: HashMap<u32, SentDatagram>,
    max_pending: usize,
    rto: Duration,
    max_retries: u8,
}

impl RetransmissionQueue {
    pub fn new(max_pending: usize, rto: Duration, max_retries: u8) -> Self {
        Self {
            pending: HashMap::new(),
            max_pending,
            rto,
            max_retries,
        }
    }

    pub fn track(
        &mut self,
        sequence_number: u32,
        raw_bytes: Vec<u8>,
        now: Instant,
    ) -> Result<(), BufferError> {
        if self.pending.len() >= self.max_pending && !self.pending.contains_key(&sequence_number) {
            return Err(BufferError::CapacityExceeded {
                needed: self.pending.len() + 1,
                max: self.max_pending,
            });
        }
        self.pending.insert(
            sequence_number,
            SentDatagram {
                raw_bytes,
                last_sent: now,
                retries: 0,
            },
        );
        Ok(())
    }

    pub fn on_ack(&mut self, seqs: &[u32]) {
        for seq in seqs {
            self.pending.remove(seq);
        }
    }

    pub fn on_nack(&mut self, seqs: &[u32], now: Instant) -> Vec<Vec<u8>> {
        let mut resend = Vec::new();
        for seq in seqs {
            if let Some(entry) = self.pending.get_mut(seq) {
                entry.last_sent = now;
                entry.retries = entry.retries.saturating_add(1);
                resend.push(entry.raw_bytes.clone());
            }
        }
        resend
    }

    pub fn collect_timed_out(&mut self, now: Instant) -> Vec<Vec<u8>> {
        let mut resend = Vec::new();
        let mut expired = Vec::new();
        for (&seq, entry) in &mut self.pending {
            if now.saturating_duration_since(entry.last_sent) >= self.rto {
                if entry.retries >= self.max_retries {
                    expired.push(seq);
                } else {
                    entry.last_sent = now;
                    entry.retries += 1;
                    resend.push(entry.raw_bytes.clone());
                }
            }
        }
        for seq in expired {
            self.pending.remove(&seq);
        }
        resend
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_reliable_ordered_datagram() {
        let dgram = Datagram {
            flags: 0x84,
            sequence_number: 42,
            frames: vec![Frame {
                reliability: Reliability::ReliableOrdered,
                reliable_index: Some(1),
                sequenced_index: None,
                ordered_index: Some(0),
                order_channel: Some(0),
                split: None,
                payload: vec![0xfe, 0x01, 0x02, 0x03],
            }],
        };
        let encoded = dgram.encode(1400).unwrap();
        let decoded = Datagram::decode(&encoded).unwrap();
        assert_eq!(dgram, decoded);
    }

    #[test]
    fn roundtrip_ack_range_compression() {
        let ack = AckNack {
            is_ack: true,
            sequence_numbers: vec![1, 2, 3, 7, 10, 11],
        };
        let encoded = ack.encode(256).unwrap();
        let decoded = AckNack::decode(&encoded, 64).unwrap();
        assert_eq!(ack, decoded);
    }

    #[test]
    fn reassembles_out_of_order_fragments_with_bounds() {
        let mut reassembler = FragmentReassembler::new(4, 16, 4096, Duration::from_secs(5));
        let now = Instant::now();

        let s1 = SplitInfo {
            compound_size: 2,
            compound_id: 7,
            index: 1,
        };
        assert_eq!(
            reassembler.insert(&s1, b"world".to_vec(), now).unwrap(),
            None
        );

        let s0 = SplitInfo {
            compound_size: 2,
            compound_id: 7,
            index: 0,
        };
        let assembled = reassembler
            .insert(&s0, b"hello ".to_vec(), now)
            .unwrap()
            .expect("must assemble once all parts arrive");
        assert_eq!(assembled, b"hello world");
        assert_eq!(reassembler.active_compounds(), 0);
    }

    #[test]
    fn retransmission_queue_handles_ack_nack_and_rto() {
        let mut q = RetransmissionQueue::new(4, Duration::from_millis(100), 2);
        let t0 = Instant::now();
        q.track(1, vec![0x84, 0x01], t0).unwrap();
        q.track(2, vec![0x84, 0x02], t0).unwrap();
        assert_eq!(q.pending_count(), 2);

        q.on_ack(&[1]);
        assert_eq!(q.pending_count(), 1);

        let nack_resend = q.on_nack(&[2], t0 + Duration::from_millis(20));
        assert_eq!(nack_resend, vec![vec![0x84, 0x02]]);

        let rto_resend = q.collect_timed_out(t0 + Duration::from_millis(150));
        assert_eq!(rto_resend, vec![vec![0x84, 0x02]]);

        // Exceeding max_retries evicts the unacknowledged entry cleanly
        let after_max = q.collect_timed_out(t0 + Duration::from_millis(300));
        assert!(after_max.is_empty());
        assert_eq!(q.pending_count(), 0);
    }

    #[test]
    fn splits_and_reassembles_10kb_payload_over_1400_mtu() {
        let original: Vec<u8> = (0..10_240u32).map(|i| (i % 251) as u8).collect();
        let parts = split_payload_for_mtu(&original, 1400, 99);
        assert!(parts.len() > 1);
        for (_, chunk) in &parts {
            assert!(chunk.len() <= 1400 - 64);
        }

        let mut reassembler = FragmentReassembler::new(8, 64, 65536, Duration::from_secs(5));
        let now = Instant::now();
        let mut assembled = None;
        for (split, chunk) in parts.into_iter().rev() {
            let info = split.expect("large payload must carry SplitInfo");
            if let Some(done) = reassembler.insert(&info, chunk, now).unwrap() {
                assembled = Some(done);
            }
        }
        assert_eq!(assembled.unwrap(), original);
    }
}
