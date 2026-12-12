use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignalError {
    InvalidFormat(String),
    InvalidSessionId(String),
    InvalidErrorCode(String),
    PayloadTooLarge { len: usize, max: usize },
}

impl fmt::Display for SignalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFormat(msg) => write!(f, "invalid NetherNet signal: {}", msg),
            Self::InvalidSessionId(s) => write!(f, "invalid NetherNet session id '{}'", s),
            Self::InvalidErrorCode(s) => write!(f, "invalid NetherNet error code '{}'", s),
            Self::PayloadTooLarge { len, max } => {
                write!(f, "NetherNet signal payload {} exceeds max {}", len, max)
            }
        }
    }
}

impl std::error::Error for SignalError {}

pub const MAX_SIGNAL_BYTES: usize = 64 * 1024;

/// Minecraft Bedrock NetherNet WebRTC signaling message wire format:
/// - `CONNECTREQUEST <session_id_u64> <sdp_offer>`
/// - `CONNECTRESPONSE <session_id_u64> <sdp_answer>`
/// - `CANDIDATEADD <session_id_u64> <ice_candidate>`
/// - `CONNECTERROR <session_id_u64> <error_code_u32>`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetherNetSignal {
    ConnectRequest { session_id: u64, sdp: String },
    ConnectResponse { session_id: u64, sdp: String },
    CandidateAdd { session_id: u64, candidate: String },
    ConnectError { session_id: u64, error_code: u32 },
}

impl NetherNetSignal {
    pub fn parse(raw: &str) -> Result<Self, SignalError> {
        if raw.len() > MAX_SIGNAL_BYTES {
            return Err(SignalError::PayloadTooLarge {
                len: raw.len(),
                max: MAX_SIGNAL_BYTES,
            });
        }
        let trimmed = raw.trim();
        let (kind, rest) = trimmed
            .split_once(' ')
            .ok_or_else(|| SignalError::InvalidFormat("missing space after signal type".into()))?;
        let (sid_str, data) = rest
            .split_once(' ')
            .ok_or_else(|| SignalError::InvalidFormat("missing payload after session id".into()))?;
        let session_id: u64 = sid_str
            .parse()
            .map_err(|_| SignalError::InvalidSessionId(sid_str.to_string()))?;

        match kind {
            "CONNECTREQUEST" => Ok(Self::ConnectRequest {
                session_id,
                sdp: data.to_string(),
            }),
            "CONNECTRESPONSE" => Ok(Self::ConnectResponse {
                session_id,
                sdp: data.to_string(),
            }),
            "CANDIDATEADD" => Ok(Self::CandidateAdd {
                session_id,
                candidate: data.to_string(),
            }),
            "CONNECTERROR" => {
                let error_code: u32 = data
                    .parse()
                    .map_err(|_| SignalError::InvalidErrorCode(data.to_string()))?;
                Ok(Self::ConnectError {
                    session_id,
                    error_code,
                })
            }
            other => Err(SignalError::InvalidFormat(format!(
                "unknown NetherNet signal type '{}'",
                other
            ))),
        }
    }

    pub fn encode(&self) -> String {
        match self {
            Self::ConnectRequest { session_id, sdp } => {
                format!("CONNECTREQUEST {} {}", session_id, sdp)
            }
            Self::ConnectResponse { session_id, sdp } => {
                format!("CONNECTRESPONSE {} {}", session_id, sdp)
            }
            Self::CandidateAdd {
                session_id,
                candidate,
            } => format!("CANDIDATEADD {} {}", session_id, candidate),
            Self::ConnectError {
                session_id,
                error_code,
            } => format!("CONNECTERROR {} {}", session_id, error_code),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_nethernet_signaling_messages() {
        let cases = [
            NetherNetSignal::ConnectRequest {
                session_id: 123456789,
                sdp: "v=0\r\no=- 1 2 IN IP4 127.0.0.1".to_string(),
            },
            NetherNetSignal::ConnectResponse {
                session_id: 123456789,
                sdp: "v=0\r\no=- 3 4 IN IP4 127.0.0.1".to_string(),
            },
            NetherNetSignal::CandidateAdd {
                session_id: 123456789,
                candidate: "candidate:1 1 UDP 2122252543 127.0.0.1 54321 typ host".to_string(),
            },
            NetherNetSignal::ConnectError {
                session_id: 123456789,
                error_code: 149,
            },
        ];

        for msg in cases {
            let wire = msg.encode();
            assert_eq!(NetherNetSignal::parse(&wire).unwrap(), msg);
        }
    }

    #[test]
    fn rejects_invalid_and_oversized_signals() {
        assert!(NetherNetSignal::parse("UNKNOWN 1 data").is_err());
        assert!(NetherNetSignal::parse("CONNECTREQUEST notanumber sdp").is_err());
        let huge = format!("CONNECTREQUEST 1 {}", "A".repeat(MAX_SIGNAL_BYTES + 1));
        assert!(matches!(
            NetherNetSignal::parse(&huge),
            Err(SignalError::PayloadTooLarge { .. })
        ));
    }
}
