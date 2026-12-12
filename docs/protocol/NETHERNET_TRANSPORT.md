# NetherNet transport specification and implementation (`bedrust-net::nethernet`)

Date: 2026-12-10
Owners: Agent 03 (Networking Engineer), Agent 04 (Protocol Engineer), Agent 00 (Principal Architect)
Target protocol: Minecraft Bedrock Edition `1.26.70` (Protocol `2259`, `NetworkType: 2`)

## 1. Transport overview

Starting in Minecraft Bedrock `26.60` / `26.70`, external server address joins (`host:port`) probe NetherNet HTTP signaling before falling back to UDP RakNet.

| Transport | Underlying stack | Discovery and join endpoints | Packet batch framing | Application-layer AES-256-CTR |
|---|---|---|---|---|
| NetherNet (`bedrust-net::nethernet`) | TCP HTTP (`19132/tcp`) + `str0m` sans-I/O WebRTC (ICE, DTLS, SCTP DataChannels over UDP) | `GET /v1/join` (JSON status) and `POST /v1/join/{networkID}` (raw SDP Offer to SDP Answer) | No `0xFE` header; 1-byte `remaining_segments` counter (`<= 10,000` B/segment) | Disabled (DTLS encrypts SCTP DataChannels) |
| RakNet v11 (`bedrust-net::raknet`) | Raw UDP (`19132/udp`) | `UnconnectedPing` (`0x01`/`0x02`) to `UnconnectedPong` (`0x1c`) | Leading `0xFE` game-packet wrapper byte | Enabled (`ServerToClientHandshake` + `BedrockCipher`) |

## 2. Implemented modules (`RMC-025` and `RMC-029`)

1. `nethernet/webrtc_server.rs` (`NetherNetServer`):
   - Closes initial `0x16` TLS ClientHello probes on `19132/tcp` immediately so plain-HTTP fallback (`http://host:19132/v1/join`) proceeds without a timeout delay.
   - `GET /v1/join` (with optional `?version=...&protocol=...&platform=...&id=...`) returns `application/json` server status (`name`, `protocol`, `version`, `level`, `players`, `maxPlayers`, `gameType`).
   - `POST /v1/join/{networkID}` (capped at `1 MiB` SDP body) parses non-trickle `SdpOffer`, binds a local host UDP candidate matching the incoming TCP interface IP, generates `SdpAnswer` via `str0m::Rtc`, signs DTLS `a=fingerprint` into session-level `a=identity:`, and drives STUN/ICE, DTLS, SCTP, and DCEP (`ReliableDataChannel` and `UnreliableDataChannel`).
2. `nethernet/identity.rs` (`NetherNetServerIdentity`):
   - Ephemeral/session-persistent NIST P-384 ECDSA keypair producing Bedrock `26.40+` self-signed ES384 JWTs (`cpk` JWK + `x5u` SPKI) and detached ES384 JWS assertions over canonical DTLS fingerprint JSON.
3. `nethernet/framing.rs` (`encode_nethernet_segments`, `SegmentReassembler`):
   - Splits outbound batches into `10,000`-byte chunks prefixed by `remaining_segments: u8` (`total - 1 ..= 0`, max `255` segments) and reassembles inbound frames with a `4 MiB` message cap.
4. Dual-transport `ServerEngine` (`crates/core/src/engine.rs`):
   - Polls `RakNetServer` (`19132/udp`) and `NetherNetServer` (`19132/tcp` + WebRTC UDP) in the same loop, normalizing inbound DataChannel batches to `0xFE` internally and stripping `0xFE` while skipping `BedrockCipher` on outbound NetherNet sessions.
