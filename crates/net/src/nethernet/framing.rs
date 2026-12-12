use crate::buffer::BufferError;

/// Default NetherNet ReliableDataChannel segment payload size (10,000 bytes).
pub const DEFAULT_NETHERNET_SEGMENT_SIZE: usize = 10_000;
/// Vanilla Bedrock caps segmented NetherNet messages at 255 segments (`u8::MAX`).
pub const MAX_NETHERNET_SEGMENTS: usize = 255;

/// Splits a packet payload into 1+ NetherNet DataChannel segments.
/// Each segment is prefixed with a `u8` remaining-segments counter starting at
/// `total_segments - 1` and counting down to `0` on the final segment.
pub fn encode_nethernet_segments(
    payload: &[u8],
    max_segment_payload: usize,
) -> Result<Vec<Vec<u8>>, BufferError> {
    if payload.is_empty() {
        return Err(BufferError::InvalidPacket(
            "empty NetherNet message is invalid".into(),
        ));
    }
    let seg_size = max_segment_payload.max(1);
    let total_segments = payload.len().div_ceil(seg_size);
    if total_segments > MAX_NETHERNET_SEGMENTS {
        return Err(BufferError::CapacityExceeded {
            needed: total_segments,
            max: MAX_NETHERNET_SEGMENTS,
        });
    }

    let mut out = Vec::with_capacity(total_segments);
    for (idx, chunk) in payload.chunks(seg_size).enumerate() {
        let remaining = (total_segments - 1 - idx) as u8;
        let mut seg = Vec::with_capacity(1 + chunk.len());
        seg.push(remaining);
        seg.extend_from_slice(chunk);
        out.push(seg);
    }
    Ok(out)
}

/// Stateful, bounded NetherNet `ReliableDataChannel` segment reassembler.
pub struct SegmentReassembler {
    expected_remaining: Option<u8>,
    buf: Vec<u8>,
    max_message_bytes: usize,
}

impl SegmentReassembler {
    pub fn new(max_message_bytes: usize) -> Self {
        Self {
            expected_remaining: None,
            buf: Vec::new(),
            max_message_bytes,
        }
    }

    pub fn reset(&mut self) {
        self.expected_remaining = None;
        self.buf.clear();
    }

    pub fn push_segment(&mut self, raw: &[u8]) -> Result<Option<Vec<u8>>, BufferError> {
        if raw.len() < 2 {
            self.reset();
            return Err(BufferError::UnexpectedEof {
                needed: 2,
                remaining: raw.len(),
            });
        }
        let remaining = raw[0];
        let data = &raw[1..];

        if let Some(expected) = self.expected_remaining {
            if remaining != expected {
                self.reset();
                return Err(BufferError::InvalidPacket(format!(
                    "NetherNet segment mismatch: expected remaining={}, got {}",
                    expected, remaining
                )));
            }
        }

        let new_len = self.buf.len().saturating_add(data.len());
        if new_len > self.max_message_bytes {
            self.reset();
            return Err(BufferError::CapacityExceeded {
                needed: new_len,
                max: self.max_message_bytes,
            });
        }

        self.buf.extend_from_slice(data);

        if remaining > 0 {
            self.expected_remaining = Some(remaining - 1);
            Ok(None)
        } else {
            self.expected_remaining = None;
            let completed = std::mem::take(&mut self.buf);
            Ok(Some(completed))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_single_and_multi_segment_nethernet_messages() {
        let mut reassembler = SegmentReassembler::new(128 * 1024);

        // Single segment
        let small = vec![0x8f, 0x01, 0x02, 0x03];
        let segs = encode_nethernet_segments(&small, DEFAULT_NETHERNET_SEGMENT_SIZE).unwrap();
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0][0], 0);
        assert_eq!(reassembler.push_segment(&segs[0]).unwrap(), Some(small));

        // 35KB multi-segment (4 segments: remaining 3, 2, 1, 0)
        let big: Vec<u8> = (0..35_000u32).map(|i| (i % 251) as u8).collect();
        let segs = encode_nethernet_segments(&big, DEFAULT_NETHERNET_SEGMENT_SIZE).unwrap();
        assert_eq!(segs.len(), 4);
        assert_eq!(segs[0][0], 3);
        assert_eq!(segs[1][0], 2);
        assert_eq!(segs[2][0], 1);
        assert_eq!(segs[3][0], 0);

        assert_eq!(reassembler.push_segment(&segs[0]).unwrap(), None);
        assert_eq!(reassembler.push_segment(&segs[1]).unwrap(), None);
        assert_eq!(reassembler.push_segment(&segs[2]).unwrap(), None);
        assert_eq!(reassembler.push_segment(&segs[3]).unwrap(), Some(big));
    }

    #[test]
    fn rejects_broken_segment_sequence() {
        let mut reassembler = SegmentReassembler::new(4096);
        assert_eq!(reassembler.push_segment(&[2, 0xAA]).unwrap(), None);
        // Skipping remaining=1 straight to 0 must error
        assert!(reassembler.push_segment(&[0, 0xBB]).is_err());
    }
}
