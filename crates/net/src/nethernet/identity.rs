use std::time::{SystemTime, UNIX_EPOCH};

use p384::ecdsa::signature::Signer;
use p384::ecdsa::{Signature, SigningKey, VerifyingKey};
use p384::pkcs8::EncodePublicKey;
use rand_core::OsRng;

fn base64_encode(data: &[u8]) -> String {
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

fn base64url_encode(data: &[u8]) -> String {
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

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            _ => out.push(c),
        }
    }
    out
}

/// Persistent P-384 server identity used to generate NetherNet SDP `a=identity:` assertions
/// binding the server's DTLS certificate fingerprint (prevents MITM & satisfies Bedrock 26.40+ TOFU).
pub struct NetherNetServerIdentity {
    signing_key: SigningKey,
}

impl Default for NetherNetServerIdentity {
    fn default() -> Self {
        Self::generate()
    }
}

impl NetherNetServerIdentity {
    pub fn generate() -> Self {
        Self {
            signing_key: SigningKey::random(&mut OsRng),
        }
    }

    /// Generates the Base64-encoded JSON payload for SDP `a=identity:<value>` covering the
    /// local WebRTC DTLS fingerprint (`algorithm` e.g. `"sha-256"`, `digest` e.g. `"AA:BB:..."`).
    pub fn sign_sdp_identity(&self, fp_algorithm: &str, fp_digest: &str) -> Option<String> {
        let vk = VerifyingKey::from(&self.signing_key);
        let spki_der = vk.to_public_key_der().ok()?;
        let x5u = base64_encode(spki_der.as_bytes());

        let point = vk.to_encoded_point(false);
        let x_b64 = base64url_encode(point.x()?);
        let y_b64 = base64url_encode(point.y()?);

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(1_700_000_000);
        let exp = now + 120;

        // 1. Self-signed ES384 identity token with P-384 JWK in 'cpk' (Bedrock 26.40+ format)
        let token_hdr = format!(r#"{{"alg":"ES384","x5u":"{}"}}"#, x5u);
        let token_pay = format!(
            r#"{{"cpk":{{"kty":"EC","crv":"P-384","x":"{}","y":"{}"}},"exp":{},"iat":{}}}"#,
            x_b64, y_b64, exp, now
        );
        let token_input = format!(
            "{}.{}",
            base64url_encode(token_hdr.as_bytes()),
            base64url_encode(token_pay.as_bytes())
        );
        let token_sig: Signature = self.signing_key.sign(token_input.as_bytes());
        let token_jwt = format!(
            "{}.{}",
            token_input,
            base64url_encode(token_sig.to_bytes().as_slice())
        );

        // 2. Detached ES384 JWS over canonical fingerprint JSON: {"fingerprint":[{"algorithm":"...","digest":"..."}]}
        let fp_hdr_b64 = base64url_encode(br#"{"alg":"ES384"}"#);
        let fp_payload = format!(
            r#"{{"fingerprint":[{{"algorithm":"{}","digest":"{}"}}]}}"#,
            fp_algorithm, fp_digest
        );
        let fp_signing_input =
            format!("{}.{}", fp_hdr_b64, base64url_encode(fp_payload.as_bytes()));
        let fp_sig: Signature = self.signing_key.sign(fp_signing_input.as_bytes());
        let detached_jws = format!(
            "{}..{}",
            fp_hdr_b64,
            base64url_encode(fp_sig.to_bytes().as_slice())
        );

        // 3. Nested JSON string assertion inside RemoteIdentity
        let inner_assertion = format!(
            r#"{{"fingerprints":"{}","token":"{}"}}"#,
            detached_jws, token_jwt
        );
        let outer_json = format!(
            r#"{{"assertion":"{}","idp":{{"domain":"self","protocol":"default"}}}}"#,
            json_escape(&inner_assertion)
        );
        Some(base64_encode(outer_json.as_bytes()))
    }
}

/// Extracts `(algorithm, digest)` from the first `a=fingerprint:<alg> <digest>` line in an SDP string.
pub fn extract_sdp_fingerprint(sdp: &str) -> Option<(String, String)> {
    for line in sdp.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("a=fingerprint:") {
            let (alg, dig) = rest.split_once(' ')?;
            return Some((alg.trim().to_string(), dig.trim().to_string()));
        }
    }
    None
}

/// Injects `a=identity:<identity_b64>\r\n` into session-level SDP attributes right before `m=application`.
pub fn inject_identity_into_sdp(sdp: &str, identity_b64: &str) -> String {
    let attr_line = format!("a=identity:{}\r\n", identity_b64);
    if let Some(idx) = sdp.find("m=application") {
        let mut out = String::with_capacity(sdp.len() + attr_line.len());
        out.push_str(&sdp[..idx]);
        out.push_str(&attr_line);
        out.push_str(&sdp[idx..]);
        out
    } else {
        format!("{}{}", sdp, attr_line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_sdp_identity_and_injects_before_media() {
        let id = NetherNetServerIdentity::generate();
        let sample_sdp = "v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\na=fingerprint:sha-256 AA:BB:CC:DD\r\n";
        let (alg, dig) = extract_sdp_fingerprint(sample_sdp).unwrap();
        assert_eq!(alg, "sha-256");
        assert_eq!(dig, "AA:BB:CC:DD");

        let b64 = id.sign_sdp_identity(&alg, &dig).unwrap();
        let updated = inject_identity_into_sdp(sample_sdp, &b64);
        assert!(updated.contains(&format!("a=identity:{}\r\nm=application", b64)));
    }
}
