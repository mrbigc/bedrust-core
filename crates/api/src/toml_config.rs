//! Lightweight, zero-dependency TOML config helper for Bedrust plugins.
//!
//! Designed for standard `plugins/<plugin_name>/config.toml` files:
//! - `[section]` tables
//! - `# comments`
//! - `key = "string" | true | false | 123 | 1.5`
//! - Preserves deterministic ordering when saving back to disk.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

/// A single typed TOML value stored in a plugin's `config.toml`.
#[derive(Debug, Clone, PartialEq)]
pub enum TomlValue {
    String(String),
    Int(i64),
    Float(f64),
    Bool(bool),
}

impl TomlValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            TomlValue::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            TomlValue::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            TomlValue::Float(f) => Some(*f),
            TomlValue::Int(n) => Some(*n as f64),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            TomlValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    fn format_toml(&self) -> String {
        match self {
            TomlValue::String(s) => {
                let escaped = s
                    .replace('\\', "\\\\")
                    .replace('"', "\\\"")
                    .replace('\n', "\\n")
                    .replace('\r', "\\r")
                    .replace('\t', "\\t");
                format!("\"{}\"", escaped)
            }
            TomlValue::Int(n) => n.to_string(),
            TomlValue::Float(f) => {
                let s = f.to_string();
                if s.contains('.') || s.contains('e') || s.contains('E') {
                    s
                } else {
                    format!("{}.0", s)
                }
            }
            TomlValue::Bool(b) => b.to_string(),
        }
    }
}

/// Parsed representation of a plugin's `config.toml` file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TomlConfig {
    /// Section name (`""` for root keys) -> sorted key/value map.
    sections: BTreeMap<String, BTreeMap<String, TomlValue>>,
}

impl TomlConfig {
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads `path` if it exists; otherwise creates parent folders, writes `default_toml`,
    /// and parses that default content.
    pub fn load_or_create(path: &Path, default_toml: &str) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let raw = if path.is_file() {
            fs::read_to_string(path)?
        } else {
            fs::write(path, default_toml)?;
            default_toml.to_string()
        };
        Ok(Self::parse(&raw))
    }

    /// Parses TOML text into sections and typed values. Malformed lines are safely skipped.
    pub fn parse(input: &str) -> Self {
        let mut cfg = Self::new();
        let mut current_section = String::new();

        for raw_line in input.lines() {
            let line = strip_inline_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                current_section = line[1..line.len() - 1].trim().to_string();
                cfg.sections.entry(current_section.clone()).or_default();
                continue;
            }
            if let Some((raw_key, raw_val)) = line.split_once('=') {
                let key = raw_key.trim().trim_matches('"').trim_matches('\'');
                if key.is_empty() {
                    continue;
                }
                if let Some(val) = parse_value(raw_val.trim()) {
                    cfg.sections
                        .entry(current_section.clone())
                        .or_default()
                        .insert(key.to_string(), val);
                }
            }
        }
        cfg
    }

    /// Serializes this config back into clean, human-readable TOML.
    pub fn to_toml_string(&self) -> String {
        let mut out = String::new();
        if let Some(root) = self.sections.get("") {
            for (k, v) in root {
                out.push_str(&format!("{} = {}\n", k, v.format_toml()));
            }
        }
        for (section, keys) in &self.sections {
            if section.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&format!("[{}]\n", section));
            for (k, v) in keys {
                out.push_str(&format!("{} = {}\n", k, v.format_toml()));
            }
        }
        out
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        fs::write(path, self.to_toml_string())
    }

    pub fn set(&mut self, section: &str, key: &str, value: TomlValue) {
        self.sections
            .entry(section.to_string())
            .or_default()
            .insert(key.to_string(), value);
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&TomlValue> {
        self.sections.get(section)?.get(key)
    }

    pub fn get_str(&self, section: &str, key: &str) -> Option<&str> {
        self.get(section, key)?.as_str()
    }

    pub fn get_i64(&self, section: &str, key: &str) -> Option<i64> {
        self.get(section, key)?.as_i64()
    }

    pub fn get_f64(&self, section: &str, key: &str) -> Option<f64> {
        self.get(section, key)?.as_f64()
    }

    pub fn get_bool(&self, section: &str, key: &str) -> Option<bool> {
        self.get(section, key)?.as_bool()
    }
}

fn strip_inline_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_value(raw: &str) -> Option<TomlValue> {
    if raw.is_empty() {
        return None;
    }
    if (raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2)
        || (raw.starts_with('\'') && raw.ends_with('\'') && raw.len() >= 2)
    {
        let inner = &raw[1..raw.len() - 1];
        let unescaped = if raw.starts_with('"') {
            inner
                .replace("\\n", "\n")
                .replace("\\r", "\r")
                .replace("\\t", "\t")
                .replace("\\\"", "\"")
                .replace("\\\\", "\\")
        } else {
            inner.to_string()
        };
        return Some(TomlValue::String(unescaped));
    }
    if raw == "true" {
        return Some(TomlValue::Bool(true));
    }
    if raw == "false" {
        return Some(TomlValue::Bool(false));
    }
    if let Ok(n) = raw.replace('_', "").parse::<i64>() {
        return Some(TomlValue::Int(n));
    }
    if let Ok(f) = raw.replace('_', "").parse::<f64>() {
        return Some(TomlValue::Float(f));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_roundtrips_plugin_toml() {
        let sample = r#"
# Example plugin config
enabled = true
prefix = "[MyPlugin] "

[spawn]
radius = 16
multiplier = 1.5
allow_pvp = false # inline comment
"#;
        let cfg = TomlConfig::parse(sample);
        assert_eq!(cfg.get_bool("", "enabled"), Some(true));
        assert_eq!(cfg.get_str("", "prefix"), Some("[MyPlugin] "));
        assert_eq!(cfg.get_i64("spawn", "radius"), Some(16));
        assert_eq!(cfg.get_f64("spawn", "multiplier"), Some(1.5));
        assert_eq!(cfg.get_bool("spawn", "allow_pvp"), Some(false));

        let serialized = cfg.to_toml_string();
        let reparsed = TomlConfig::parse(&serialized);
        assert_eq!(cfg, reparsed);
    }
}
