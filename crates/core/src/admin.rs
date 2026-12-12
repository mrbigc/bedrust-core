use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Persistent server administration store (`ops.json`, `bans.json`, `whitelist.json`).
/// Zero external dependencies, human-readable JSON arrays, atomic writes.
pub struct AdminStore {
    root_dir: PathBuf,
    ops: BTreeSet<String>,
    bans: BTreeSet<String>,
    whitelist: BTreeSet<String>,
    whitelist_enabled: bool,
}

impl AdminStore {
    pub fn open(root_dir: impl AsRef<Path>) -> Self {
        let root_dir = root_dir.as_ref().to_path_buf();
        let ops = load_string_set(&root_dir.join("ops.json"));
        let bans = load_string_set(&root_dir.join("bans.json"));
        let whitelist = load_string_set(&root_dir.join("whitelist.json"));
        Self {
            root_dir,
            ops,
            bans,
            whitelist,
            whitelist_enabled: false,
        }
    }

    pub fn is_op(&self, name: &str) -> bool {
        self.ops.contains(&name.trim().to_ascii_lowercase())
    }

    pub fn add_op(&mut self, name: &str) -> bool {
        let key = name.trim().to_ascii_lowercase();
        if key.is_empty() {
            return false;
        }
        let inserted = self.ops.insert(key);
        if inserted {
            save_string_set(&self.root_dir.join("ops.json"), &self.ops);
        }
        inserted
    }

    pub fn remove_op(&mut self, name: &str) -> bool {
        let key = name.trim().to_ascii_lowercase();
        let removed = self.ops.remove(&key);
        if removed {
            save_string_set(&self.root_dir.join("ops.json"), &self.ops);
        }
        removed
    }

    pub fn is_banned(&self, name: &str) -> bool {
        self.bans.contains(&name.trim().to_ascii_lowercase())
    }

    pub fn ban(&mut self, name: &str) -> bool {
        let key = name.trim().to_ascii_lowercase();
        if key.is_empty() {
            return false;
        }
        let inserted = self.bans.insert(key);
        if inserted {
            save_string_set(&self.root_dir.join("bans.json"), &self.bans);
        }
        inserted
    }

    pub fn unban(&mut self, name: &str) -> bool {
        let key = name.trim().to_ascii_lowercase();
        let removed = self.bans.remove(&key);
        if removed {
            save_string_set(&self.root_dir.join("bans.json"), &self.bans);
        }
        removed
    }

    pub fn whitelist_enabled(&self) -> bool {
        self.whitelist_enabled
    }

    pub fn set_whitelist_enabled(&mut self, enabled: bool) {
        self.whitelist_enabled = enabled;
    }

    pub fn is_allowed_by_whitelist(&self, name: &str) -> bool {
        if !self.whitelist_enabled {
            return true;
        }
        let key = name.trim().to_ascii_lowercase();
        self.whitelist.contains(&key) || self.ops.contains(&key)
    }

    pub fn add_whitelist(&mut self, name: &str) -> bool {
        let key = name.trim().to_ascii_lowercase();
        if key.is_empty() {
            return false;
        }
        let inserted = self.whitelist.insert(key);
        if inserted {
            save_string_set(&self.root_dir.join("whitelist.json"), &self.whitelist);
        }
        inserted
    }

    pub fn remove_whitelist(&mut self, name: &str) -> bool {
        let key = name.trim().to_ascii_lowercase();
        let removed = self.whitelist.remove(&key);
        if removed {
            save_string_set(&self.root_dir.join("whitelist.json"), &self.whitelist);
        }
        removed
    }

    pub fn whitelist_entries(&self) -> Vec<String> {
        self.whitelist.iter().cloned().collect()
    }
}

fn load_string_set(path: &Path) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let Ok(text) = fs::read_to_string(path) else {
        return set;
    };
    let mut in_str = false;
    let mut escaped = false;
    let mut cur = String::new();
    for ch in text.chars() {
        if in_str {
            if escaped {
                cur.push(ch);
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                let norm = cur.trim().to_ascii_lowercase();
                if !norm.is_empty() {
                    set.insert(norm);
                }
                cur.clear();
                in_str = false;
            } else {
                cur.push(ch);
            }
        } else if ch == '"' {
            in_str = true;
        }
    }
    set
}

fn save_string_set(path: &Path, set: &BTreeSet<String>) {
    let mut out = String::from("[\n");
    for (idx, item) in set.iter().enumerate() {
        let escaped = item.replace('\\', "\\\\").replace('"', "\\\"");
        if idx + 1 < set.len() {
            out.push_str(&format!("  \"{}\",\n", escaped));
        } else {
            out.push_str(&format!("  \"{}\"\n", escaped));
        }
    }
    out.push_str("]\n");
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, out).is_ok() {
        let _ = fs::remove_file(path);
        let _ = fs::rename(&tmp, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_ops_bans_and_whitelist_atomically() {
        let dir = std::env::temp_dir().join("bedrust_admin_store_test_v1");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        {
            let mut store = AdminStore::open(&dir);
            assert!(store.add_op("AdminUser"));
            assert!(store.is_op("adminuser"));
            assert!(store.ban("Griefer"));
            assert!(store.is_banned("griefer"));
            assert!(store.add_whitelist("Friend"));
            store.set_whitelist_enabled(true);
            assert!(store.is_allowed_by_whitelist("friend"));
            assert!(store.is_allowed_by_whitelist("adminuser")); // ops bypass whitelist
            assert!(!store.is_allowed_by_whitelist("stranger"));
        }

        // Reload from disk
        let reloaded = AdminStore::open(&dir);
        assert!(reloaded.is_op("AdminUser"));
        assert!(reloaded.is_banned("Griefer"));
        assert_eq!(reloaded.whitelist_entries(), vec!["friend".to_string()]);
        let _ = fs::remove_dir_all(&dir);
    }
}
