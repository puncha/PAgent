//! Small YAML scalar helpers shared by frontmatter and label rendering.
//! Rendering is intentionally conservative: plain scalars when obviously safe,
//! otherwise JSON-style double quoted strings (a subset of YAML).

/// True when a timestamp/date/time may be written without quotes.
/// Only digits and `- : T + . Z` are allowed, as required by the spec.
pub fn is_bare_datetime(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '-' | ':' | 'T' | '+' | '.' | 'Z'))
}

/// Quote a string for YAML using double quotes with JSON escapes.
pub fn yaml_quote(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| format!("\"{}\"", s.replace('"', "\\\"")))
}

/// True for `0x`/`0o`/`0b` integers (with optional sign and `_` separators),
/// which `serde_yaml` resolves as numbers even though `i64::from_str` does not.
fn is_prefixed_yaml_int(s: &str) -> bool {
    let body = s.strip_prefix(['+', '-']).unwrap_or(s);
    let (rest, radix) = if let Some(rest) = body.strip_prefix("0x") {
        (rest, 16)
    } else if let Some(rest) = body.strip_prefix("0o") {
        (rest, 8)
    } else if let Some(rest) = body.strip_prefix("0b") {
        (rest, 2)
    } else {
        return false;
    };
    !rest.is_empty() && rest.chars().all(|c| c == '_' || c.is_digit(radix))
}

fn looks_non_string(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "true"
            | "false"
            | "null"
            | "~"
            | "yes"
            | "no"
            | "on"
            | "off"
            | ".nan"
            | ".inf"
            | "-.inf"
            | "+.inf"
    ) {
        return true;
    }
    if s.parse::<i64>().is_ok() || s.parse::<f64>().is_ok() || is_prefixed_yaml_int(s) {
        return true;
    }
    // Date / timestamp-ish tokens should stay strings unless explicitly emitted
    // by the datetime field renderer.
    let bytes = s.as_bytes();
    bytes.len() >= 8
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && matches!(bytes.get(4), Some(b'-' | b':' | b'/'))
}

/// Render a value as a YAML string scalar: plain when unambiguously a string,
/// double-quoted otherwise.
pub fn yaml_string(s: &str) -> String {
    if s.is_empty() || s.trim() != s {
        return yaml_quote(s);
    }
    if s.chars().any(|c| c.is_control()) {
        return yaml_quote(s);
    }
    let first = s.chars().next().unwrap_or(' ');
    if matches!(
        first,
        '-' | '?'
            | ':'
            | ','
            | '['
            | ']'
            | '{'
            | '}'
            | '#'
            | '&'
            | '*'
            | '!'
            | '|'
            | '>'
            | '\''
            | '"'
            | '%'
            | '@'
            | '`'
    ) {
        return yaml_quote(s);
    }
    if s.contains(": ")
        || s.contains(" #")
        || s.ends_with(':')
        || s.contains('\t')
        || s.contains('\n')
        || s.contains('\r')
    {
        return yaml_quote(s);
    }
    if looks_non_string(s) {
        return yaml_quote(s);
    }
    s.to_string()
}

/// Render a date/time/timestamp scalar, quoting it if it contains anything
/// outside the allowed unquoted character set or is empty (caller handles empty).
pub fn yaml_datetime(s: &str) -> String {
    if is_bare_datetime(s) {
        s.to_string()
    } else {
        yaml_quote(s)
    }
}

/// Render a mapping key. Tag names / labels are strings.
pub fn yaml_key(s: &str) -> String {
    if s.is_empty()
        || s.chars().any(|c| c.is_whitespace() || c.is_control())
        || s.contains(':')
        || s.contains('#')
        || s.starts_with([
            '-', '?', '[', ']', '{', '}', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`', ',',
        ])
        || looks_non_string(s)
    {
        yaml_quote(s)
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datetime_quoting_rules() {
        assert_eq!(yaml_datetime("2026-11-18"), "2026-11-18");
        assert_eq!(yaml_datetime("14:30"), "14:30");
        assert_eq!(
            yaml_datetime("2026-11-16T15:00:00+08:00"),
            "2026-11-16T15:00:00+08:00"
        );
        assert_eq!(yaml_datetime("2026-11-16 15:00"), "\"2026-11-16 15:00\"");
        assert_eq!(yaml_datetime("bad;value"), "\"bad;value\"");
    }

    #[test]
    fn string_quoting_rules() {
        assert_eq!(yaml_string("写周报"), "写周报");
        assert_eq!(yaml_string("hello world"), "hello world");
        assert_eq!(yaml_string("true"), "\"true\"");
        assert_eq!(yaml_string("2026-11-18"), "\"2026-11-18\"");
        assert_eq!(yaml_string("a: b"), "\"a: b\"");
        assert_eq!(yaml_string("a # b"), "\"a # b\"");
        assert_eq!(yaml_string(" leading"), "\" leading\"");
        assert_eq!(yaml_string("line\nbreak"), "\"line\\nbreak\"");
        assert_eq!(yaml_string("#tag"), "\"#tag\"");
        assert_eq!(yaml_string(""), "\"\"");
        assert_eq!(
            yaml_string("0123456789ABCDEFGHJKMNPQRS"),
            "0123456789ABCDEFGHJKMNPQRS"
        );
        assert_eq!(yaml_key("work"), "work");
        assert_eq!(yaml_key("true"), "\"true\"");
    }

    #[test]
    fn yaml_prefixed_numbers_are_quoted_and_roundtrip_as_strings() {
        for value in ["0x10", "0o17", "0b101", "+0x1f", "-0b10", "0x1_A", "0xFF"] {
            let rendered = yaml_string(value);
            assert_eq!(rendered, yaml_quote(value), "{value}");
            let parsed: serde_yaml::Value = serde_yaml::from_str(&rendered).unwrap();
            assert_eq!(parsed.as_str(), Some(value), "{value}");

            let key = yaml_key(value);
            assert_eq!(key, yaml_quote(value), "{value}");
            let doc = format!("{key}: {}", yaml_quote("#112233"));
            let map: serde_yaml::Value = serde_yaml::from_str(&doc).unwrap();
            assert_eq!(
                map.get(value).and_then(serde_yaml::Value::as_str),
                Some("#112233"),
                "{value}"
            );
        }
        // Non-numeric prefixed tokens stay plain.
        assert_eq!(yaml_string("0xZZ"), "0xZZ");
        assert_eq!(yaml_string("0b2"), "0b2");
    }
}
