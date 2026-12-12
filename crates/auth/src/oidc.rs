use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use num_bigint::BigUint;
use sha2::{Digest, Sha256};

use crate::crypto::{parse_spki_verifying_key, verify_es384_jwt};
use crate::{
    base64url_decode, extract_json_string_field, parse_jwt_segments, AuthError, PlayerIdentity,
};

/// Official Minecraft Services OpenID Connect JWKS endpoint for Bedrock 1.21.90–1.26.70+.
pub const MOJANG_JWKS_URL: &str =
    "https://authorization.franchise.minecraft-services.net/.well-known/keys";
pub const MOJANG_OIDC_ISSUER_PREFIX: &str =
    "https://authorization.franchise.minecraft-services.net";

const JWKS_TTL: Duration = Duration::from_secs(3600);
const JWKS_REFRESH_COOLDOWN: Duration = Duration::from_secs(30);

/// ASN.1 DER DigestInfo prefix for SHA-256 (RFC 8017 Section 9.2).
const SHA256_DIGEST_INFO_PREFIX: [u8; 19] = [
    0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05,
    0x00, 0x04, 0x20,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JwksKey {
    pub kid: String,
    pub n_b64u: String,
    pub e_b64u: String,
}

struct JwksCache {
    keys: Vec<JwksKey>,
    fetched_at: Option<Instant>,
    last_attempt: Option<Instant>,
}

static JWKS_CACHE: OnceLock<Mutex<JwksCache>> = OnceLock::new();

fn cache_lock() -> &'static Mutex<JwksCache> {
    JWKS_CACHE.get_or_init(|| {
        Mutex::new(JwksCache {
            keys: Vec::new(),
            fetched_at: None,
            last_attempt: None,
        })
    })
}

/// Fetches and parses Mojang's OIDC JWKS JSON using the OS-provided `curl` (system TLS root store).
fn fetch_jwks_from_network() -> Option<Vec<JwksKey>> {
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "8", MOJANG_JWKS_URL])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let body = String::from_utf8(out.stdout).ok()?;
    let keys = parse_jwks_json(&body);
    if keys.is_empty() {
        None
    } else {
        Some(keys)
    }
}

/// Returns cached Mojang JWKS keys, fetching or refreshing if expired or when `force_refresh` is true.
pub fn get_mojang_jwks(force_refresh: bool) -> Vec<JwksKey> {
    let Ok(mut cache) = cache_lock().lock() else {
        return Vec::new();
    };
    let now = Instant::now();
    let expired = cache
        .fetched_at
        .is_none_or(|t| now.saturating_duration_since(t) >= JWKS_TTL);
    let cooldown_ok = cache
        .last_attempt
        .is_none_or(|t| now.saturating_duration_since(t) >= JWKS_REFRESH_COOLDOWN);

    if (expired || force_refresh) && cooldown_ok {
        cache.last_attempt = Some(now);
        if let Some(fresh) = fetch_jwks_from_network() {
            cache.keys = fresh;
            cache.fetched_at = Some(now);
        }
    }
    cache.keys.clone()
}

/// Minimal zero-dependency parser for standard JWKS JSON (`{"keys":[{...}, ...]}`).
pub fn parse_jwks_json(json: &str) -> Vec<JwksKey> {
    let mut keys = Vec::new();
    let mut rest = json;
    while let Some(open) = rest.find('{') {
        rest = &rest[open + 1..];
        let mut depth = 1usize;
        let mut in_str = false;
        let mut escaped = false;
        let mut end_idx = None;
        for (i, ch) in rest.char_indices() {
            if in_str {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_str = false;
                }
            } else {
                match ch {
                    '"' => in_str = true,
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end_idx = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
        let Some(end) = end_idx else {
            break;
        };
        let obj = &rest[..end];
        if obj.contains("\"keys\"") {
            // Recurse into inner objects inside the top-level wrapper
            keys.extend(parse_jwks_json(obj));
        } else if let (Some(kid), Some(n), Some(e)) = (
            extract_json_string_field(obj, "kid"),
            extract_json_string_field(obj, "n"),
            extract_json_string_field(obj, "e"),
        ) {
            let kty_ok = extract_json_string_field(obj, "kty").is_none_or(|k| k == "RSA");
            if kty_ok && !kid.is_empty() && !n.is_empty() && !e.is_empty() {
                keys.push(JwksKey {
                    kid,
                    n_b64u: n,
                    e_b64u: e,
                });
            }
        }
        rest = &rest[end + 1..];
    }
    keys
}

/// Extracts an integer JSON field (e.g. `"exp": 1796975000`).
fn extract_json_u64_field(json: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{}\"", key);
    let idx = json.find(&needle)?;
    let after = json[idx + needle.len()..].trim_start();
    let after = after.strip_prefix(':')?.trim_start();
    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u64>().ok()
}

/// Verifies an RS256 (RSA PKCS#1 v1.5 + SHA-256) JWT signature in pure safe Rust.
pub fn verify_rs256_jwt(jwt: &str, n_b64u: &str, e_b64u: &str) -> Result<(), AuthError> {
    let mut parts = jwt.split('.');
    let hdr = parts.next().ok_or(AuthError::MalformedJwt)?;
    let pay = parts.next().ok_or(AuthError::MalformedJwt)?;
    let sig_b64u = parts.next().ok_or(AuthError::MalformedJwt)?;
    if parts.next().is_some() {
        return Err(AuthError::MalformedJwt);
    }

    let n_bytes = base64url_decode(n_b64u)?;
    let e_bytes = base64url_decode(e_b64u)?;
    let sig_bytes = base64url_decode(sig_b64u)?;
    let k = n_bytes.len();
    // Minimum RSA-1024 (128 bytes) and DigestInfo+padding overhead
    if k < 128 || sig_bytes.len() > k {
        return Err(AuthError::InvalidPublicKey);
    }

    let n = BigUint::from_bytes_be(&n_bytes);
    let e = BigUint::from_bytes_be(&e_bytes);
    let s = BigUint::from_bytes_be(&sig_bytes);
    if s >= n {
        return Err(AuthError::InvalidSignature);
    }

    let m = s.modpow(&e, &n);
    let m_raw = m.to_bytes_be();
    if m_raw.len() > k {
        return Err(AuthError::InvalidSignature);
    }
    let mut em = vec![0u8; k];
    em[k - m_raw.len()..].copy_from_slice(&m_raw);

    // Build exact expected EMSA-PKCS1-v1_5 block: 0x00 || 0x01 || 0xFF..0xFF || 0x00 || DigestInfo || SHA256(hdr.pay)
    let signing_input = format!("{}.{}", hdr, pay);
    let digest = Sha256::digest(signing_input.as_bytes());
    let t_len = SHA256_DIGEST_INFO_PREFIX.len() + digest.len();
    if k < t_len + 11 {
        return Err(AuthError::InvalidSignature);
    }
    let ps_len = k - t_len - 3;
    let mut expected = Vec::with_capacity(k);
    expected.push(0x00);
    expected.push(0x01);
    expected.resize(2 + ps_len, 0xFF);
    expected.push(0x00);
    expected.extend_from_slice(&SHA256_DIGEST_INFO_PREFIX);
    expected.extend_from_slice(&digest);

    // Constant-time comparison
    let mut diff = 0u8;
    for (a, b) in em.iter().zip(expected.iter()) {
        diff |= a ^ b;
    }
    if diff != 0 {
        return Err(AuthError::InvalidSignature);
    }
    Ok(())
}

/// Verifies a Bedrock `1.21.90–1.26.70+` OpenID Connect `Token` against `jwks`,
/// validates issuer & expiry, verifies `client_data_jwt` with `cpk`, and returns `PlayerIdentity`.
pub fn authenticate_oidc_with_jwks(
    oidc_token: &str,
    client_data_jwt: &str,
    jwks: &[JwksKey],
) -> Result<PlayerIdentity, AuthError> {
    let (hdr, payload) = parse_jwt_segments(oidc_token)?;
    let alg = extract_json_string_field(&hdr, "alg").ok_or(AuthError::MissingClaim("alg"))?;
    if alg != "RS256" {
        return Err(AuthError::InvalidSignature);
    }
    let kid = extract_json_string_field(&hdr, "kid").ok_or(AuthError::MissingClaim("kid"))?;
    let key = jwks
        .iter()
        .find(|k| k.kid == kid)
        .ok_or(AuthError::UntrustedChainRoot)?;

    verify_rs256_jwt(oidc_token, &key.n_b64u, &key.e_b64u)?;

    // Validate issuer
    let iss = extract_json_string_field(&payload, "iss").ok_or(AuthError::MissingClaim("iss"))?;
    if !iss.starts_with(MOJANG_OIDC_ISSUER_PREFIX) {
        return Err(AuthError::UntrustedChainRoot);
    }

    // Validate expiration (60s clock skew tolerance)
    if let Some(exp) = extract_json_u64_field(&payload, "exp") {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if now > exp.saturating_add(60) {
            return Err(AuthError::InvalidSignature);
        }
    }

    // Verify client_data_jwt signature using Client Public Key (`cpk`) when present
    let cpk = extract_json_string_field(&payload, "cpk")
        .or_else(|| extract_json_string_field(&payload, "identityPublicKey"));
    if let Some(ref cpk_b64) = cpk {
        let client_vk = parse_spki_verifying_key(cpk_b64)?;
        verify_es384_jwt(client_data_jwt, &client_vk)?;
    }

    let display_name = extract_json_string_field(&payload, "xname")
        .or_else(|| extract_json_string_field(&payload, "displayName"))
        .ok_or(AuthError::MissingClaim("xname"))?;
    let uuid = extract_json_string_field(&payload, "mid")
        .or_else(|| extract_json_string_field(&payload, "sub"))
        .or_else(|| extract_json_string_field(&payload, "identity"))
        .ok_or(AuthError::MissingClaim("mid"))?;
    let xuid = extract_json_string_field(&payload, "xid")
        .or_else(|| extract_json_string_field(&payload, "XUID"))
        .unwrap_or_default();

    Ok(PlayerIdentity {
        display_name,
        uuid,
        xuid,
        identity_public_key: cpk,
    })
}

/// Authenticates a live Bedrock 1.26.70 OIDC token using cached Mojang JWKS (auto-refreshes once on key rotation).
pub fn authenticate_oidc_live(
    oidc_token: &str,
    client_data_jwt: &str,
) -> Result<PlayerIdentity, AuthError> {
    let jwks = get_mojang_jwks(false);
    match authenticate_oidc_with_jwks(oidc_token, client_data_jwt, &jwks) {
        Ok(id) => Ok(id),
        Err(AuthError::UntrustedChainRoot) => {
            let refreshed = get_mojang_jwks(true);
            authenticate_oidc_with_jwks(oidc_token, client_data_jwt, &refreshed)
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base64url_encode;

    #[test]
    fn parses_mojang_jwks_json() {
        let sample = r#"{"keys":[{"kty":"RSA","use":"sig","kid":"key-1","n":"AAAA","e":"AQAB"},{"kty":"RSA","use":"sig","kid":"key-2","n":"BBBB","e":"AQAB"}]}"#;
        let keys = parse_jwks_json(sample);
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].kid, "key-1");
        assert_eq!(keys[1].kid, "key-2");
    }

    fn is_probable_prime(n: &BigUint) -> bool {
        let one = BigUint::from(1u32);
        let n_minus_1 = n - &one;
        let mut d = n_minus_1.clone();
        let mut s = 0u32;
        while !d.bit(0) {
            d >>= 1;
            s += 1;
        }
        for a in [2u32, 3, 5, 7, 11, 13, 17] {
            let mut x = BigUint::from(a).modpow(&d, n);
            if x == one || x == n_minus_1 {
                continue;
            }
            let mut composite = true;
            for _ in 1..s {
                x = x.modpow(&BigUint::from(2u32), n);
                if x == n_minus_1 {
                    composite = false;
                    break;
                }
            }
            if composite {
                return false;
            }
        }
        true
    }

    fn next_prime_below(mut cand: BigUint) -> BigUint {
        if !cand.bit(0) {
            cand -= 1u32;
        }
        while !is_probable_prime(&cand) {
            cand -= 2u32;
        }
        cand
    }

    #[test]
    fn verifies_valid_rs256_jwt_and_rejects_tampered_payload() {
        // Generate two verified 512-bit primes for a real 1024-bit RSA keypair (e = 65537)
        let base = BigUint::from(1u32) << 512;
        let p = next_prime_below(&base - 569u32);
        let q = next_prime_below(&p - 2u32);
        let n = &p * &q;
        let phi = (&p - 1u32) * (&q - 1u32);
        let e = BigUint::from(65537u32);
        let d = e.modinv(&phi).expect("e invertible mod phi");

        let hdr = base64url_encode(br#"{"alg":"RS256","kid":"test-kid"}"#);
        let pay = base64url_encode(
            br#"{"iss":"https://authorization.franchise.minecraft-services.net","xname":"Steve","mid":"1111-2222","xid":"99999"}"#,
        );
        let signing_input = format!("{}.{}", hdr, pay);
        let digest = Sha256::digest(signing_input.as_bytes());
        let k = n.to_bytes_be().len();
        let t_len = SHA256_DIGEST_INFO_PREFIX.len() + digest.len();
        let ps_len = k - t_len - 3;
        let mut em = Vec::with_capacity(k);
        em.push(0x00);
        em.push(0x01);
        em.resize(2 + ps_len, 0xFF);
        em.push(0x00);
        em.extend_from_slice(&SHA256_DIGEST_INFO_PREFIX);
        em.extend_from_slice(&digest);
        let sig = BigUint::from_bytes_be(&em).modpow(&d, &n);
        let jwt = format!("{}.{}.{}", hdr, pay, base64url_encode(&sig.to_bytes_be()));

        let jwks = vec![JwksKey {
            kid: "test-kid".to_string(),
            n_b64u: base64url_encode(&n.to_bytes_be()),
            e_b64u: base64url_encode(&e.to_bytes_be()),
        }];

        let dummy_client_jwt = crate::build_unsigned_jwt(r#"{"alg":"ES384"}"#, r#"{}"#);
        let id = authenticate_oidc_with_jwks(&jwt, &dummy_client_jwt, &jwks)
            .expect("valid RS256 OIDC JWT must verify");
        assert_eq!(id.display_name, "Steve");
        assert_eq!(id.uuid, "1111-2222");
        assert_eq!(id.xuid, "99999");

        // Tampered payload must fail
        let bad_pay = base64url_encode(
            br#"{"iss":"https://authorization.franchise.minecraft-services.net","xname":"Hacker","mid":"1111-2222","xid":"99999"}"#,
        );
        let tampered = format!(
            "{}.{}.{}",
            hdr,
            bad_pay,
            base64url_encode(&sig.to_bytes_be())
        );
        assert!(matches!(
            authenticate_oidc_with_jwks(&tampered, &dummy_client_jwt, &jwks),
            Err(AuthError::InvalidSignature)
        ));
    }
}
