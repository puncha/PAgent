//! Labels (Obsidian tags), deterministic colors and `.pagent/labels.yaml`.

use std::collections::BTreeMap;

use crate::error::{AppError, Result};
use crate::yamlutil::{yaml_key, yaml_quote};

/// 16-color palette used for deterministic label colors (FNV-1a mod 16).
pub const PALETTE: [&str; 16] = [
    "#d9482b", "#e07a3f", "#d9a441", "#8a9a3b", "#5f9e52", "#3f9d84", "#3f9fb5", "#4083c4",
    "#586ed1", "#7c62d6", "#a05bc7", "#c0579e", "#ca5d7e", "#b5654e", "#8b7d6b", "#66788a",
];

/// FNV-1a (32-bit) over the UTF-8 bytes of a label name.
pub fn fnv1a_32(input: &str) -> u32 {
    let mut hash: u32 = 0x811c9dc5;
    for byte in input.as_bytes() {
        hash ^= *byte as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// Deterministic palette color for a label name.
pub fn derived_color(name: &str) -> String {
    let index = (fnv1a_32(name) as usize) % PALETTE.len();
    PALETTE[index].to_string()
}

/// Validate and normalize a label name.
///
/// Leading `#` markers and surrounding whitespace are stripped. The result may
/// not contain whitespace, `#` or `,` and may not consist only of digits.
pub fn normalize_label(raw: &str) -> std::result::Result<String, String> {
    let trimmed = raw.trim();
    let stripped = trimmed.trim_start_matches('#');
    if stripped.is_empty() {
        return Err("标签名不能为空".into());
    }
    if stripped.chars().any(|c| c.is_whitespace()) {
        return Err(format!("标签名不能包含空白：{raw}"));
    }
    if stripped.contains('#') {
        return Err(format!("标签名不能包含 #：{raw}"));
    }
    if stripped.contains(',') {
        return Err(format!("标签名不能包含逗号：{raw}"));
    }
    if stripped.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("标签名不能全部是数字：{raw}"));
    }
    if stripped.chars().any(|c| c.is_control()) {
        return Err(format!("标签名包含非法控制字符：{raw}"));
    }
    Ok(stripped.to_string())
}

pub fn validate_label(raw: &str) -> Result<String> {
    normalize_label(raw).map_err(AppError::validation)
}

/// Normalize a list of labels for user input. Duplicates are removed while
/// preserving first occurrence order.
pub fn normalize_label_list<I, S>(labels: I) -> Result<Vec<String>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out = Vec::new();
    for raw in labels {
        let name = validate_label(raw.as_ref())?;
        if !out.contains(&name) {
            out.push(name);
        }
    }
    Ok(out)
}

/// Validate and canonicalize a color to lowercase `#rrggbb`.
pub fn normalize_color(raw: &str) -> Result<String> {
    let s = raw.trim();
    let ok =
        s.len() == 7 && s.starts_with('#') && s.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit);
    if !ok {
        return Err(AppError::validation(format!(
            "颜色必须是 #rrggbb 格式：{raw}"
        )));
    }
    Ok(s.to_ascii_lowercase())
}

pub fn is_valid_color(raw: &str) -> bool {
    normalize_color(raw).is_ok()
}

/// Parse `.pagent/labels.yaml`.
///
/// Invalid entries are skipped. Returns `Err` when the document itself is not
/// a YAML mapping (or is syntactically invalid), so callers can preserve the
/// colors currently known to the index instead of resetting them.
pub fn parse_labels_yaml(text: &str) -> std::result::Result<BTreeMap<String, String>, String> {
    if text.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let value: serde_yaml::Value = serde_yaml::from_str(text).map_err(|e| e.to_string())?;
    match value {
        serde_yaml::Value::Null => Ok(BTreeMap::new()),
        serde_yaml::Value::Mapping(map) => {
            let mut out = BTreeMap::new();
            for (k, v) in map {
                let Some(raw_name) = k.as_str() else { continue };
                let Ok(name) = normalize_label(raw_name) else {
                    continue;
                };
                let Some(raw_color) = v.as_str() else {
                    continue;
                };
                let Ok(color) = normalize_color(raw_color) else {
                    continue;
                };
                out.insert(name, color);
            }
            Ok(out)
        }
        _ => Err("labels.yaml 顶层必须是标签名到颜色的映射".into()),
    }
}

/// Render `labels.yaml` deterministically with a short header.
pub fn render_labels_yaml(map: &BTreeMap<String, String>) -> String {
    let mut out = String::from("# PAgent 标签颜色（标签名 -> #rrggbb）\n");
    if map.is_empty() {
        out.push_str("{}\n");
        return out;
    }
    for (name, color) in map {
        out.push_str(&format!("{}: {}\n", yaml_key(name), yaml_quote(color)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_is_valid_and_deterministic() {
        assert_eq!(PALETTE.len(), 16);
        for c in PALETTE {
            assert!(is_valid_color(c), "{c}");
        }
        let a = derived_color("work");
        let b = derived_color("work");
        assert_eq!(a, b);
        assert!(PALETTE.contains(&a.as_str()));
    }

    #[test]
    fn fnv_reference_value() {
        // Well-known FNV-1a 32-bit test vector.
        assert_eq!(fnv1a_32("hello"), 0x4f9f2cab);
        assert_eq!(fnv1a_32(""), 0x811c9dc5);
    }

    #[test]
    fn label_validation() {
        assert_eq!(normalize_label("#work").unwrap(), "work");
        assert_eq!(normalize_label("  ##work ").unwrap(), "work");
        assert_eq!(normalize_label("项目/子项目").unwrap(), "项目/子项目");
        assert_eq!(normalize_label("v2").unwrap(), "v2");
        assert!(normalize_label("two words").is_err());
        assert!(normalize_label("a,b").is_err());
        assert!(normalize_label("a#b").is_err());
        assert!(normalize_label("2026").is_err());
        assert!(normalize_label("#").is_err());
        let list = normalize_label_list(["#work", "work", "bug"]).unwrap();
        assert_eq!(list, vec!["work", "bug"]);
    }

    #[test]
    fn colors() {
        assert_eq!(normalize_color("#AABBCC").unwrap(), "#aabbcc");
        assert!(normalize_color("aabbcc").is_err());
        assert!(normalize_color("#abc").is_err());
        assert!(normalize_color("#gggggg").is_err());
    }

    #[test]
    fn labels_yaml_roundtrip_and_skips_invalid() {
        let text = "work: \"#4db6ac\"\n\nbug: '#E57373'\nspare: \"#445566\"\nbad name: \"#112233\"\nnum: 5\ncolorless: \"red\"\n\"2026\": \"#112233\"\n";
        let map = parse_labels_yaml(text).unwrap();
        assert_eq!(map.get("work").map(String::as_str), Some("#4db6ac"));
        assert_eq!(map.get("bug").map(String::as_str), Some("#e57373"));
        assert_eq!(map.get("spare").map(String::as_str), Some("#445566"));
        assert_eq!(map.len(), 3);
        let rendered = render_labels_yaml(&map);
        assert_eq!(parse_labels_yaml(&rendered).unwrap(), map);
        assert!(parse_labels_yaml("work: [unclosed").is_err());
        assert!(parse_labels_yaml("- a\n- b").is_err());
        assert_eq!(parse_labels_yaml("").unwrap().len(), 0);
        assert_eq!(parse_labels_yaml("# only comment\n").unwrap().len(), 0);
        assert_eq!(parse_labels_yaml("{}\n").unwrap().len(), 0);
    }
}
