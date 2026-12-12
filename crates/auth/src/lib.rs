pub mod crypto;
pub mod oidc;

use std::fmt;

pub use crypto::{
    derive_aes256_key, encode_spki_verifying_key, parse_spki_verifying_key, sign_es384_jwt,
    start_server_encryption_handshake, verify_es384_jwt, BedrockCipher, HandshakeResult,
    MOJANG_ROOT_PUBLIC_KEY_B64,
};

/// Authentication policy for bedrust-core sessions.
/// Per bedrust-core security discipline: XboxLiveVerified never silently falls back to offline mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMode {
    /// Explicit local development / automated test mode: validates JWT structure and identity
    /// claims without requiring Mojang ES384 root signature verification.
    OfflineDev,
    /// Production Xbox Live authentication mode: verifies the full ES384 cryptographic JWT chain
    /// anchored against Mojang's official P-384 root public key.
    XboxLiveVerified,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthError {
    MalformedJwt,
    InvalidBase64Url,
    InvalidUtf8,
    InvalidPublicKey,
    InvalidSignature,
    UntrustedChainRoot,
    MissingClaim(&'static str),
    EmptyChain,
    DecryptionFailed,
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedJwt => write!(f, "malformed JWT (expected header.payload.signature)"),
            Self::InvalidBase64Url => write!(f, "invalid base64/base64url encoding in JWT"),
            Self::InvalidUtf8 => write!(f, "JWT segment is not valid UTF-8"),
            Self::InvalidPublicKey => write!(f, "invalid P-384 SPKI public key"),
            Self::InvalidSignature => write!(f, "invalid ES384 JWT signature"),
            Self::UntrustedChainRoot => write!(f, "JWT chain is not anchored to trusted root key"),
            Self::MissingClaim(c) => write!(f, "missing required identity claim '{}'", c),
            Self::EmptyChain => write!(f, "login chain_data_json contains no JWT tokens"),
            Self::DecryptionFailed => {
                write!(f, "packet decryption or checksum verification failed")
            }
        }
    }
}

impl std::error::Error for AuthError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerIdentity {
    pub display_name: String,
    pub uuid: String,
    pub xuid: String,
    pub identity_public_key: Option<String>,
}

/// Decodes standard Base64 (with `+`, `/`, and optional `=`).
pub fn base64_decode(input: &str) -> Result<Vec<u8>, AuthError> {
    let trimmed = input.trim().trim_end_matches('=');
    let mut out = Vec::with_capacity((trimmed.len() * 3) / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;

    for b in trimmed.bytes() {
        let val: u8 = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return Err(AuthError::InvalidBase64Url),
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

/// Encodes bytes as standard padded Base64 (used for SPKI keys and salt).
pub fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < data.len() {
        let b0 = data[i];
        let b1 = if i + 1 < data.len() { data[i + 1] } else { 0 };
        let b2 = if i + 2 < data.len() { data[i + 2] } else { 0 };

        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if i + 1 < data.len() {
            out.push(TABLE[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < data.len() {
            out.push(TABLE[(b2 & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

/// Decodes unpadded (or padded) RFC 4648 base64url data.
pub fn base64url_decode(input: &str) -> Result<Vec<u8>, AuthError> {
    let trimmed = input.trim_end_matches('=');
    let mut out = Vec::with_capacity((trimmed.len() * 3) / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;

    for b in trimmed.bytes() {
        let val: u8 = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return Err(AuthError::InvalidBase64Url),
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

/// Encodes bytes as unpadded RFC 4648 base64url.
pub fn base64url_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((data.len() * 4).div_ceil(3));
    let mut i = 0;
    while i < data.len() {
        let b0 = data[i];
        let b1 = if i + 1 < data.len() { data[i + 1] } else { 0 };
        let b2 = if i + 2 < data.len() { data[i + 2] } else { 0 };

        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if i + 1 < data.len() {
            out.push(TABLE[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize] as char);
        }
        if i + 2 < data.len() {
            out.push(TABLE[(b2 & 0x3F) as usize] as char);
        }
        i += 3;
    }
    out
}

/// Decodes a JWT's header and payload JSON strings after validating 3-segment structure.
pub fn parse_jwt_segments(jwt: &str) -> Result<(String, String), AuthError> {
    let mut parts = jwt.split('.');
    let hdr = parts.next().ok_or(AuthError::MalformedJwt)?;
    let pay = parts.next().ok_or(AuthError::MalformedJwt)?;
    let _sig = parts.next().ok_or(AuthError::MalformedJwt)?;
    if parts.next().is_some() || hdr.is_empty() || pay.is_empty() {
        return Err(AuthError::MalformedJwt);
    }

    let hdr_bytes = base64url_decode(hdr)?;
    let pay_bytes = base64url_decode(pay)?;
    let hdr_str = String::from_utf8(hdr_bytes).map_err(|_| AuthError::InvalidUtf8)?;
    let pay_str = String::from_utf8(pay_bytes).map_err(|_| AuthError::InvalidUtf8)?;
    Ok((hdr_str, pay_str))
}

pub(crate) fn extract_json_string_field(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\"", key);
    let idx = json.find(&needle)?;
    let after_key = &json[idx + needle.len()..];
    let colon = after_key.find(':')?;
    let after_colon = after_key[colon + 1..].trim_start();
    if !after_colon.starts_with('"') {
        return None;
    }
    let rest = &after_colon[1..];
    let mut out = String::new();
    let mut escaped = false;
    for ch in rest.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn extract_chain_tokens(chain_json: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    // Modern Bedrock 1.21.90+ / 1.26.70 wraps the chain JSON as an escaped string in "Certificate"
    // and/or provides an OpenID JWT in "Token".
    let unescaped: String;
    let search_target =
        if let Some(cert_inner) = extract_json_string_field(chain_json, "Certificate") {
            unescaped = cert_inner;
            unescaped.as_str()
        } else {
            chain_json
        };

    if let Some(idx) = search_target.find("\"chain\"") {
        let rest = &search_target[idx..];
        if let Some(open) = rest.find('[') {
            if let Some(close) = rest[open..].find(']') {
                let inner = &rest[open + 1..open + close];
                let mut in_str = false;
                let mut current = String::new();
                for ch in inner.chars() {
                    if ch == '"' {
                        if in_str {
                            if !current.is_empty() {
                                tokens.push(current.clone());
                                current.clear();
                            }
                            in_str = false;
                        } else {
                            in_str = true;
                        }
                    } else if in_str {
                        current.push(ch);
                    }
                }
            }
        }
    }

    if let Some(oidc_token) = extract_json_string_field(chain_json, "Token") {
        if !oidc_token.is_empty() && oidc_token.contains('.') {
            tokens.push(oidc_token);
        }
    }
    tokens
}

/// Validates a Bedrock login chain according to `mode` and extracts `PlayerIdentity`.
pub fn authenticate_login(
    chain_data_json: &str,
    client_data_jwt: &str,
    mode: AuthMode,
) -> Result<PlayerIdentity, AuthError> {
    authenticate_login_with_root(
        chain_data_json,
        client_data_jwt,
        mode,
        MOJANG_ROOT_PUBLIC_KEY_B64,
    )
}

/// Validates a Bedrock login chain against a specific trusted P-384 root public key.
pub fn authenticate_login_with_root(
    chain_data_json: &str,
    client_data_jwt: &str,
    mode: AuthMode,
    trusted_root_key_b64: &str,
) -> Result<PlayerIdentity, AuthError> {
    let _ = parse_jwt_segments(client_data_jwt)?;

    // Modern Bedrock 1.21.90–1.26.70+ OpenID Connect (`Token`, RS256 signed via Mojang JWKS):
    if mode == AuthMode::XboxLiveVerified {
        if let Some(oidc_token) = extract_json_string_field(chain_data_json, "Token") {
            if !oidc_token.is_empty() && oidc_token.contains('.') {
                return oidc::authenticate_oidc_live(&oidc_token, client_data_jwt);
            }
        }
    }

    let tokens = extract_chain_tokens(chain_data_json);
    if tokens.is_empty() {
        return Err(AuthError::EmptyChain);
    }

    let mut display_name = None;
    let mut uuid = None;
    let mut xuid = String::new();
    let mut last_identity_key: Option<String> = None;
    let mut root_trusted = false;
    let mut expected_signer_b64: Option<String> = None;

    for token in &tokens {
        let (hdr, payload) = parse_jwt_segments(token)?;

        if mode == AuthMode::XboxLiveVerified {
            let x5u =
                extract_json_string_field(&hdr, "x5u").ok_or(AuthError::MissingClaim("x5u"))?;
            if x5u == trusted_root_key_b64 {
                root_trusted = true;
            }
            let verify_key_b64 = expected_signer_b64.as_deref().unwrap_or(&x5u);
            if let Some(exp) = &expected_signer_b64 {
                if exp != &x5u {
                    return Err(AuthError::InvalidSignature);
                }
            }
            let vk = parse_spki_verifying_key(verify_key_b64)?;
            verify_es384_jwt(token, &vk)?;
        }

        if let Some(id_key) = extract_json_string_field(&payload, "identityPublicKey") {
            expected_signer_b64 = Some(id_key.clone());
            last_identity_key = Some(id_key);
        }
        if let Some(name) = extract_json_string_field(&payload, "displayName")
            .or_else(|| extract_json_string_field(&payload, "xname"))
        {
            display_name = Some(name);
        }
        if let Some(id) = extract_json_string_field(&payload, "identity")
            .or_else(|| extract_json_string_field(&payload, "mid"))
            .or_else(|| extract_json_string_field(&payload, "sub"))
        {
            uuid = Some(id);
        }
        if let Some(x) = extract_json_string_field(&payload, "XUID")
            .or_else(|| extract_json_string_field(&payload, "xid"))
        {
            xuid = x;
        }
    }

    if mode == AuthMode::XboxLiveVerified {
        if !root_trusted {
            return Err(AuthError::UntrustedChainRoot);
        }
        let client_key_b64 = last_identity_key
            .as_deref()
            .ok_or(AuthError::MissingClaim("identityPublicKey"))?;
        let client_vk = parse_spki_verifying_key(client_key_b64)?;
        verify_es384_jwt(client_data_jwt, &client_vk)?;
    }

    Ok(PlayerIdentity {
        display_name: display_name.ok_or(AuthError::MissingClaim("displayName"))?,
        uuid: uuid.ok_or(AuthError::MissingClaim("identity"))?,
        xuid,
        identity_public_key: last_identity_key,
    })
}

/// Builds a structurally valid unsigned offline-dev JWT for automated tests.
pub fn build_unsigned_jwt(header_json: &str, payload_json: &str) -> String {
    format!(
        "{}.{}.devsig",
        base64url_encode(header_json.as_bytes()),
        base64url_encode(payload_json.as_bytes())
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use p384::ecdsa::{SigningKey, VerifyingKey};
    use rand_core::OsRng;

    #[test]
    fn offline_dev_authenticates_valid_jwt_chain() {
        let token = build_unsigned_jwt(
            r#"{"alg":"ES384"}"#,
            r#"{"extraData":{"displayName":"Steve","identity":"00000000-0000-0000-0000-000000000001","XUID":"12345"}}"#,
        );
        let chain_json = format!(r#"{{"chain":["{}"]}}"#, token);
        let client_jwt = build_unsigned_jwt(r#"{"alg":"ES384"}"#, r#"{"ClientRandomId":42}"#);

        let identity = authenticate_login(&chain_json, &client_jwt, AuthMode::OfflineDev).unwrap();
        assert_eq!(identity.display_name, "Steve");
        assert_eq!(identity.uuid, "00000000-0000-0000-0000-000000000001");
        assert_eq!(identity.xuid, "12345");
    }

    #[test]
    fn xbox_live_verified_validates_real_signed_p384_chain_and_rejects_untrusted() {
        let root_sk = SigningKey::random(&mut OsRng);
        let root_vk = VerifyingKey::from(&root_sk);
        let root_b64 = encode_spki_verifying_key(&root_vk).unwrap();

        let client_sk = SigningKey::random(&mut OsRng);
        let client_vk = VerifyingKey::from(&client_sk);
        let client_b64 = encode_spki_verifying_key(&client_vk).unwrap();

        // Link 1: signed by root, delegates identityPublicKey to client
        let link1 = sign_es384_jwt(
            &root_sk,
            &format!(r#"{{"alg":"ES384","x5u":"{}"}}"#, root_b64),
            &format!(
                r#"{{"identityPublicKey":"{}","extraData":{{"displayName":"CryptoSteve","identity":"22222222-2222-2222-2222-222222222222","XUID":"77777"}}}}"#,
                client_b64
            ),
        );
        let chain_json = format!(r#"{{"chain":["{}"]}}"#, link1);

        // Client data JWT signed by client_sk
        let client_jwt = sign_es384_jwt(
            &client_sk,
            &format!(r#"{{"alg":"ES384","x5u":"{}"}}"#, client_b64),
            r#"{"ClientRandomId":999}"#,
        );

        // Valid against trusted root
        let id = authenticate_login_with_root(
            &chain_json,
            &client_jwt,
            AuthMode::XboxLiveVerified,
            &root_b64,
        )
        .unwrap();
        assert_eq!(id.display_name, "CryptoSteve");
        assert_eq!(id.xuid, "77777");

        // Rejected against real Mojang root (untrusted self-signed root)
        assert_eq!(
            authenticate_login(&chain_json, &client_jwt, AuthMode::XboxLiveVerified),
            Err(AuthError::UntrustedChainRoot)
        );
    }

    #[test]
    fn rejects_malformed_jwt() {
        assert_eq!(
            authenticate_login(r#"{"chain":["not-a-jwt"]}"#, "a.b.c", AuthMode::OfflineDev),
            Err(AuthError::MalformedJwt)
        );
    }
}
