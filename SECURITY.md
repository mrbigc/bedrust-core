# Security policy

## Supported versions

BEDRUST CORE (`bedrust-core`) is in active pre-release development (`0.1.0-alpha.0`). Security fixes land directly on `main`.

## Authentication and transport defaults

- Online mode (`AuthMode::XboxLiveVerified`) is the default. It verifies Xbox Live ES384 P-384 JWT chains against the Mojang root public key and encrypts RakNet sessions with ECDH P-384 + AES-256-CTR + 8-byte SHA-256 checksums.
- NetherNet (`NetworkType: 2`) sessions run over WebRTC DTLS 1.2 + SCTP with P-384 SDP identity assertions.
- Offline mode (`--offline-dev`) disables Xbox Live signature verification and is intended only for local development and testing.
- All packet queues, decompression outputs, NBT nesting depths, and SDP request bodies have hard upper bounds.

## Reporting a vulnerability

Do not open a public GitHub issue for security vulnerabilities (such as authentication bypasses, remote crashes, or decompression bombs). Report them privately via GitHub Security Advisories on the `bedrust-core` repository, including reproduction steps and the affected commit hash.
