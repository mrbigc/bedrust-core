use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// Current Unix timestamp in seconds (monotonic-safe fallback to 0).
pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Persistent custom-server player profile (economy, progression, stats, and arbitrary gamemode tags).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerProfile {
    pub rank: String,
    pub coins: i64,
    pub level: u32,
    pub xp: u64,
    pub kills: u32,
    pub deaths: u32,
    pub playtime_secs: u64,
    pub first_join_unix: u64,
    pub last_seen_unix: u64,
    /// Arbitrary key-value tags for custom gamemodes (e.g. `island_id`, `kit`, `quest_stage`).
    pub custom_data: BTreeMap<String, String>,
}

impl Default for PlayerProfile {
    fn default() -> Self {
        let now = now_unix_secs();
        Self {
            rank: "default".to_string(),
            coins: 0,
            level: 1,
            xp: 0,
            kills: 0,
            deaths: 0,
            playtime_secs: 0,
            first_join_unix: now,
            last_seen_unix: now,
            custom_data: BTreeMap::new(),
        }
    }
}

impl PlayerProfile {
    pub fn new() -> Self {
        Self::default()
    }

    /// XP required to advance from `level` to `level + 1`.
    pub fn xp_for_next_level(level: u32) -> u64 {
        u64::from(level.max(1)) * 100
    }

    /// Adds coins safely using saturating arithmetic.
    pub fn add_coins(&mut self, amount: i64) {
        if amount > 0 {
            self.coins = self.coins.saturating_add(amount);
        }
    }

    /// Attempts to spend `amount` coins; returns `true` if balance was sufficient.
    pub fn spend_coins(&mut self, amount: i64) -> bool {
        if amount < 0 || self.coins < amount {
            return false;
        }
        self.coins -= amount;
        true
    }

    /// Adds XP and performs automatic level-ups; returns number of levels gained.
    pub fn add_xp(&mut self, amount: u64) -> u32 {
        self.xp = self.xp.saturating_add(amount);
        let mut gained = 0u32;
        while self.xp >= Self::xp_for_next_level(self.level) {
            self.xp -= Self::xp_for_next_level(self.level);
            self.level = self.level.saturating_add(1);
            gained += 1;
        }
        gained
    }

    pub fn set_custom(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.custom_data.insert(key.into(), value.into());
    }

    pub fn get_custom(&self, key: &str) -> Option<&str> {
        self.custom_data.get(key).map(String::as_str)
    }

    pub fn format_playtime(&self) -> String {
        let h = self.playtime_secs / 3600;
        let m = (self.playtime_secs % 3600) / 60;
        let s = self.playtime_secs % 60;
        if h > 0 {
            format!("{}h {}m {}s", h, m, s)
        } else if m > 0 {
            format!("{}m {}s", m, s)
        } else {
            format!("{}s", s)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_economy_xp_and_custom_tags_work() {
        let mut prof = PlayerProfile::new();
        assert_eq!(prof.level, 1);
        prof.add_coins(500);
        assert!(prof.spend_coins(200));
        assert!(!prof.spend_coins(400));
        assert_eq!(prof.coins, 300);

        // Level 1 needs 100 XP, Level 2 needs 200 XP -> 350 XP = +2 levels, 50 leftover
        assert_eq!(prof.add_xp(350), 2);
        assert_eq!(prof.level, 3);
        assert_eq!(prof.xp, 50);

        prof.set_custom("kit", "warrior");
        assert_eq!(prof.get_custom("kit"), Some("warrior"));
    }
}
