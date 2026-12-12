use aes::cipher::{KeyIvInit, StreamCipher};
use ctr::Ctr32BE;
use p384::ecdsa::signature::{Signer, Verifier};
use p384::ecdsa::{Signature, SigningKey, VerifyingKey};
use p384::pkcs8::{DecodePublicKey, EncodePublicKey};
use p384::PublicKey;
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};

use crate::{base64_decode, base64_encode, base64url_decode, base64url_encode, AuthError};

/// Official Mojang Xbox Live root ECDSA P-384 public key (Base64-encoded SPKI DER).
pub const MOJANG_ROOT_PUBLIC_KEY_B64: &str = "MHYwEAYHKoZIzj0CAQYFK4EEACIDYgAECRXueJeTDqNRRgJi/vlRufByu/2G0i2Ebt6YMar5QX/R0DIIyrJMcUpruK4QveTfJSTp3Shlq4Gk34cD/4GUWwkv0DVuzeuB+tXija7HBxii03NHDbPAD0AKnLr2wdAp";

type Aes256Ctr = Ctr32BE<aes::Aes256>;

/// Decodes a Base64-encoded SPKI DER P-384 public key into a `VerifyingKey`.
pub fn parse_spki_verifying_key(b64_spki: &str) -> Result<VerifyingKey, AuthError> {
    let der = base64_decode(b64_spki)?;
    VerifyingKey::from_public_key_der(&der).map_err(|_| AuthError::InvalidPublicKey)
}

/// Decodes a Base64-encoded SPKI DER P-384 public key into an ECDH `PublicKey`.
pub fn parse_spki_ecdh_key(b64_spki: &str) -> Result<PublicKey, AuthError> {
    let der = base64_decode(b64_spki)?;
    PublicKey::from_public_key_der(&der).map_err(|_| AuthError::InvalidPublicKey)
}

/// Encodes a P-384 `VerifyingKey` as Base64 SPKI DER (Bedrock `x5u` / `identityPublicKey` format).
pub fn encode_spki_verifying_key(key: &VerifyingKey) -> Result<String, AuthError> {
    let doc = key
        .to_public_key_der()
        .map_err(|_| AuthError::InvalidPublicKey)?;
    Ok(base64_encode(doc.as_bytes()))
}

/// Signs a JWT with ES384 (ECDSA P-384 + SHA-384, raw 96-byte R||S signature per RFC 7515).
pub fn sign_es384_jwt(signing_key: &SigningKey, header_json: &str, payload_json: &str) -> String {
    let signing_input = format!(
        "{}.{}",
        base64url_encode(header_json.as_bytes()),
        base64url_encode(payload_json.as_bytes())
    );
    let sig: Signature = signing_key.sign(signing_input.as_bytes());
    let sig_b64 = base64url_encode(sig.to_bytes().as_slice());
    format!("{}.{}", signing_input, sig_b64)
}

/// Verifies an ES384 JWT signature against the supplied P-384 `VerifyingKey`.
pub fn verify_es384_jwt(jwt: &str, key: &VerifyingKey) -> Result<(), AuthError> {
    let mut parts = jwt.split('.');
    let hdr = parts.next().ok_or(AuthError::MalformedJwt)?;
    let pay = parts.next().ok_or(AuthError::MalformedJwt)?;
    let sig_b64 = parts.next().ok_or(AuthError::MalformedJwt)?;
    if parts.next().is_some() || hdr.is_empty() || pay.is_empty() || sig_b64.is_empty() {
        return Err(AuthError::MalformedJwt);
    }

    let sig_bytes = base64url_decode(sig_b64)?;
    let sig = Signature::from_slice(&sig_bytes).map_err(|_| AuthError::InvalidSignature)?;
    let signing_input = format!("{}.{}", hdr, pay);
    key.verify(signing_input.as_bytes(), &sig)
        .map_err(|_| AuthError::InvalidSignature)
}

/// Result of a Bedrock ECDH P-384 encryption handshake.
pub struct HandshakeResult {
    /// Signed ES384 JWT to send in `ServerToClientHandshake` (0x03).
    pub server_to_client_jwt: String,
    /// Active bidirectional AES-256-CTR cipher for this session.
    pub cipher: BedrockCipher,
}

/// Performs the server side of Minecraft Bedrock's ECDH P-384 + AES-256-CTR handshake.
pub fn start_server_encryption_handshake(
    client_identity_pub_b64: &str,
) -> Result<HandshakeResult, AuthError> {
    let client_pub = parse_spki_ecdh_key(client_identity_pub_b64)?;

    // Generate ephemeral P-384 keypair for both ECDH and signing the handshake JWT.
    let server_signing = SigningKey::random(&mut OsRng);
    let server_verifying = VerifyingKey::from(&server_signing);
    let server_x5u = encode_spki_verifying_key(&server_verifying)?;

    let server_secret = p384::SecretKey::from_slice(&server_signing.to_bytes())
        .map_err(|_| AuthError::InvalidPublicKey)?;
    let shared =
        p384::ecdh::diffie_hellman(server_secret.to_nonzero_scalar(), client_pub.as_affine());

    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);

    let key = derive_aes256_key(&salt, shared.raw_secret_bytes().as_slice());

    let header_json = format!(r#"{{"alg":"ES384","x5u":"{}"}}"#, server_x5u);
    let payload_json = format!(r#"{{"salt":"{}"}}"#, base64_encode(&salt));
    let server_to_client_jwt = sign_es384_jwt(&server_signing, &header_json, &payload_json);

    Ok(HandshakeResult {
        server_to_client_jwt,
        cipher: BedrockCipher::new(key),
    })
}

/// Derives the 32-byte AES-256 session key: `SHA-256(salt || shared_secret)`.
pub fn derive_aes256_key(salt: &[u8; 16], shared_secret: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(salt);
    hasher.update(shared_secret);
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

/// Derives the 16-byte AES-256-CTR IV: `key[0..12] || 0x00, 0x00, 0x00, 0x02`.
fn derive_ctr_iv(key: &[u8; 32]) -> [u8; 16] {
    let mut iv = [0u8; 16];
    iv[..12].copy_from_slice(&key[..12]);
    iv[12..16].copy_from_slice(&[0x00, 0x00, 0x00, 0x02]);
    iv
}

fn compute_packet_checksum(counter: u64, payload: &[u8], key: &[u8; 32]) -> [u8; 8] {
    let mut hasher = Sha256::new();
    hasher.update(counter.to_le_bytes());
    hasher.update(payload);
    hasher.update(key);
    let digest = hasher.finalize();
    let mut tag = [0u8; 8];
    tag.copy_from_slice(&digest[..8]);
    tag
}

/// Stateful Minecraft Bedrock AES-256-CTR + 8-byte SHA-256 checksum stream cipher.
pub struct BedrockCipher {
    key: [u8; 32],
    encryptor: Aes256Ctr,
    decryptor: Aes256Ctr,
    send_counter: u64,
    recv_counter: u64,
}

impl BedrockCipher {
    pub fn new(key: [u8; 32]) -> Self {
        let iv = derive_ctr_iv(&key);
        Self {
            key,
            encryptor: Aes256Ctr::new(&key.into(), &iv.into()),
            decryptor: Aes256Ctr::new(&key.into(), &iv.into()),
            send_counter: 0,
            recv_counter: 0,
        }
    }

    pub fn encrypt_packet(&mut self, plaintext: &[u8]) -> Vec<u8> {
        let tag = compute_packet_checksum(self.send_counter, plaintext, &self.key);
        self.send_counter = self.send_counter.wrapping_add(1);

        let mut buf = Vec::with_capacity(plaintext.len() + 8);
        buf.extend_from_slice(plaintext);
        buf.extend_from_slice(&tag);
        self.encryptor.apply_keystream(&mut buf);
        buf
    }

    pub fn decrypt_packet(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, AuthError> {
        if ciphertext.len() < 8 {
            return Err(AuthError::DecryptionFailed);
        }
        let mut buf = ciphertext.to_vec();
        self.decryptor.apply_keystream(&mut buf);

        let payload_len = buf.len() - 8;
        let expected_tag =
            compute_packet_checksum(self.recv_counter, &buf[..payload_len], &self.key);
        let actual_tag = &buf[payload_len..];

        // Constant-time tag comparison
        let mut diff: u8 = 0;
        for (a, b) in expected_tag.iter().zip(actual_tag.iter()) {
            diff |= a ^ b;
        }
        if diff != 0 {
            return Err(AuthError::DecryptionFailed);
        }

        self.recv_counter = self.recv_counter.wrapping_add(1);
        buf.truncate(payload_len);
        Ok(buf)
    }
}

/// Client-side helper for deriving the matching session cipher in automated tests.
#[cfg(test)]
pub fn client_complete_handshake(
    client_ephemeral: p384::ecdh::EphemeralSecret,
    server_jwt: &str,
) -> Result<BedrockCipher, AuthError> {
    let (hdr, pay) = crate::parse_jwt_segments(server_jwt)?;
    let server_x5u =
        crate::extract_json_string_field(&hdr, "x5u").ok_or(AuthError::MissingClaim("x5u"))?;
    let server_vk = parse_spki_verifying_key(&server_x5u)?;
    verify_es384_jwt(server_jwt, &server_vk)?;

    let salt_b64 =
        crate::extract_json_string_field(&pay, "salt").ok_or(AuthError::MissingClaim("salt"))?;
    let salt_vec = base64_decode(&salt_b64)?;
    let salt: [u8; 16] = salt_vec
        .try_into()
        .map_err(|_| AuthError::DecryptionFailed)?;

    let server_pub = parse_spki_ecdh_key(&server_x5u)?;
    let shared = client_ephemeral.diffie_hellman(&server_pub);
    let key = derive_aes256_key(&salt, shared.raw_secret_bytes().as_slice());
    Ok(BedrockCipher::new(key))
}

#[cfg(test)]
mod tests {
    use super::*;
    use p384::ecdh::EphemeralSecret;

    #[test]
    fn mojang_root_key_parses_cleanly() {
        let vk = parse_spki_verifying_key(MOJANG_ROOT_PUBLIC_KEY_B64);
        assert!(vk.is_ok(), "official Mojang P-384 root key must parse");
    }

    #[test]
    fn ecdh_handshake_and_aes256_ctr_cipher_roundtrip_and_tamper_detection() {
        let client_secret = EphemeralSecret::random(&mut OsRng);
        let client_pub = PublicKey::from(&client_secret);
        let client_vk = VerifyingKey::from(&client_pub);
        let client_pub_b64 = encode_spki_verifying_key(&client_vk).unwrap();

        let mut server_hs = start_server_encryption_handshake(&client_pub_b64).unwrap();
        let mut client_cipher =
            client_complete_handshake(client_secret, &server_hs.server_to_client_jwt).unwrap();

        // Server -> Client encrypted packet
        let msg1 = b"Hello Bedrock AES-256-CTR!";
        let ct1 = server_hs.cipher.encrypt_packet(msg1);
        assert_ne!(ct1.as_slice(), msg1);
        assert_eq!(client_cipher.decrypt_packet(&ct1).unwrap(), msg1);

        // Client -> Server encrypted packet
        let msg2 = b"Client reply packet #2";
        let ct2 = client_cipher.encrypt_packet(msg2);
        assert_eq!(server_hs.cipher.decrypt_packet(&ct2).unwrap(), msg2);

        // Tampering with 1 bit must fail checksum verification
        let mut tampered = server_hs.cipher.encrypt_packet(b"integrity test");
        tampered[0] ^= 0x01;
        assert_eq!(
            client_cipher.decrypt_packet(&tampered),
            Err(AuthError::DecryptionFailed)
        );
    }
}
