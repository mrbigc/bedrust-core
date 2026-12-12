use crate::codec::ProtoError;
use crate::packets::{ID_DISCONNECT, ID_PACKET_VIOLATION_WARNING, ID_REQUEST_NETWORK_SETTINGS};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolState {
    AwaitingNetworkSettings,
    AwaitingLogin,
    EncryptionHandshake,
    ResourcePacks,
    InGame,
    Disconnected,
}

impl ProtocolState {
    pub fn name(self) -> &'static str {
        match self {
            Self::AwaitingNetworkSettings => "AwaitingNetworkSettings",
            Self::AwaitingLogin => "AwaitingLogin",
            Self::EncryptionHandshake => "EncryptionHandshake",
            Self::ResourcePacks => "ResourcePacks",
            Self::InGame => "InGame",
            Self::Disconnected => "Disconnected",
        }
    }

    /// Validates whether an incoming client-to-server packet ID is legal in the current state
    /// and returns the next state.
    pub fn on_client_packet(self, packet_id: u16) -> Result<Self, ProtoError> {
        if packet_id == ID_DISCONNECT {
            return Ok(Self::Disconnected);
        }
        if packet_id == ID_PACKET_VIOLATION_WARNING {
            return Ok(self);
        }
        match (self, packet_id) {
            (Self::AwaitingNetworkSettings, ID_REQUEST_NETWORK_SETTINGS) => Ok(Self::AwaitingLogin),
            (Self::AwaitingLogin, 0x01) => Ok(Self::ResourcePacks), // Login (0x01) -> ResourcePacks (or EncryptionHandshake when online-mode enabled)
            (Self::EncryptionHandshake, 0x04) => Ok(Self::ResourcePacks), // ClientToServerHandshake (0x04)
            (Self::ResourcePacks, 0x08 | 0x54) => Ok(Self::ResourcePacks), // ResourcePackClientResponse (0x08) & ResourcePackChunkRequest (0x54)
            (Self::InGame, _) => Ok(Self::InGame),
            _ => Err(ProtoError::InvalidStateTransition {
                from: self.name(),
                packet_id,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_strict_handshake_state_transitions() {
        let s = ProtocolState::AwaitingNetworkSettings;
        // Rejects Login (0x01) before RequestNetworkSettings (0xC1)
        assert!(matches!(
            s.on_client_packet(0x01),
            Err(ProtoError::InvalidStateTransition { .. })
        ));

        let s = s.on_client_packet(ID_REQUEST_NETWORK_SETTINGS).unwrap();
        assert_eq!(s, ProtocolState::AwaitingLogin);
        let s = s.on_client_packet(0x01).unwrap();
        assert_eq!(s, ProtocolState::ResourcePacks);
        let s = s.on_client_packet(0x08).unwrap();
        assert_eq!(s, ProtocolState::ResourcePacks);
    }
}
