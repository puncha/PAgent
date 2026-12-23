//! ULID generation and validation (26 uppercase Crockford Base32 chars,
//! 48-bit millisecond timestamp followed by 80 random bits).

use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

fn encode(millis: u64, random: u128) -> String {
    let value: u128 = ((millis as u128) << 80) | (random & ((1u128 << 80) - 1));
    let mut out = [b'0'; 26];
    let mut v = value;
    for i in (0..26).rev() {
        out[i] = ALPHABET[(v & 31) as usize];
        v >>= 5;
    }
    // The ULID is always 26 ASCII bytes.
    String::from_utf8(out.to_vec()).unwrap_or_default()
}

/// Generate a new, process-monotonic ULID.
///
/// Within the same millisecond (or if the clock moves backwards) the random
/// component is incremented so generated IDs stay strictly increasing.
pub fn new_ulid() -> String {
    static STATE: OnceLock<Mutex<(u64, u128)>> = OnceLock::new();
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut state = STATE
        .get_or_init(|| Mutex::new((0, 0)))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let random: u128 = rand::random::<u128>() & ((1u128 << 80) - 1);
    let (last_millis, next_random) = if millis <= state.0 && state.0 != 0 {
        let next = state.1.wrapping_add(1) & ((1u128 << 80) - 1);
        (state.0, next)
    } else {
        (millis, random)
    };
    state.0 = last_millis;
    state.1 = next_random;
    encode(last_millis, next_random)
}

/// Strict validation used for IDs read from task files: exactly 26 uppercase
/// Crockford Base32 characters, with a timestamp that fits in 48 bits.
pub fn is_valid_ulid(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.len() != 26 {
        return false;
    }
    if !matches!(bytes[0], b'0'..=b'7') {
        return false;
    }
    bytes.iter().all(|b| ALPHABET.contains(b))
}

/// Normalize a user supplied ID prefix and validate its charset.
pub fn normalize_prefix(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.len() < 4 {
        return None;
    }
    let upper = trimmed.to_ascii_uppercase();
    if upper.len() > 26 || !upper.bytes().all(|b| ALPHABET.contains(&b)) {
        return None;
    }
    Some(upper)
}

/// Extract the encoded timestamp (milliseconds since Unix epoch) from a ULID.
pub fn timestamp_millis(id: &str) -> Option<u64> {
    if !is_valid_ulid(id) {
        return None;
    }
    let mut value: u64 = 0;
    for b in id.as_bytes()[..10].iter() {
        let digit = ALPHABET.iter().position(|c| c == b)? as u64;
        value = (value << 5) | digit;
    }
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_ids_are_valid_and_ordered() {
        let a = new_ulid();
        let b = new_ulid();
        assert!(is_valid_ulid(&a), "{a}");
        assert!(is_valid_ulid(&b), "{b}");
        assert!(a < b, "{a} should sort before {b}");
    }

    #[test]
    fn rejects_lowercase_and_bad_chars() {
        let id = new_ulid();
        assert!(!is_valid_ulid(&id.to_lowercase()));
        assert!(!is_valid_ulid("01ARZ3NDEKTSV4RRFFQ69G5FAI"));
        assert!(!is_valid_ulid("81ARZ3NDEKTSV4RRFFQ69G5FAV"));
        assert!(!is_valid_ulid("short"));
    }

    #[test]
    fn timestamp_decodes() {
        let id = new_ulid();
        let ts = timestamp_millis(&id).unwrap();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        assert!(now >= ts && now - ts < 5_000);
    }

    #[test]
    fn prefix_rules() {
        assert_eq!(normalize_prefix("abcd").as_deref(), Some("ABCD"));
        assert!(normalize_prefix("abc").is_none());
        assert!(normalize_prefix("ab-id").is_none());
    }
}
