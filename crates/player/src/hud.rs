/// Sidebar scoreboard model with bounded lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scoreboard {
    pub objective_name: String,
    pub display_name: String,
    pub lines: Vec<String>,
}

impl Scoreboard {
    pub const MAX_LINES: usize = 15;

    pub fn new(objective_name: impl Into<String>, display_name: impl Into<String>) -> Self {
        Self {
            objective_name: objective_name.into(),
            display_name: display_name.into(),
            lines: Vec::new(),
        }
    }

    pub fn set_line(&mut self, index: usize, text: impl Into<String>) -> bool {
        if index >= Self::MAX_LINES {
            return false;
        }
        if index >= self.lines.len() {
            self.lines.resize(index + 1, String::new());
        }
        self.lines[index] = text.into();
        true
    }

    pub fn push_line(&mut self, text: impl Into<String>) -> bool {
        if self.lines.len() >= Self::MAX_LINES {
            return false;
        }
        self.lines.push(text.into());
        true
    }

    pub fn clear(&mut self) {
        self.lines.clear();
    }
}

/// BossBar HUD element.
#[derive(Debug, Clone, PartialEq)]
pub struct BossBar {
    pub title: String,
    pub health_percentage: f32,
    pub color: u32,
}

impl BossBar {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            health_percentage: 1.0,
            color: 5, // Purple default
        }
    }

    pub fn with_health(mut self, pct: f32) -> Self {
        self.health_percentage = pct.clamp(0.0, 1.0);
        self
    }

    pub fn with_color(mut self, color: u32) -> Self {
        self.color = color;
        self
    }
}

/// On-screen title, subtitle, and action-bar specification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleMessage {
    pub title: String,
    pub subtitle: Option<String>,
    pub fade_in_ticks: i32,
    pub stay_ticks: i32,
    pub fade_out_ticks: i32,
}

impl TitleMessage {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            fade_in_ticks: 10,
            stay_ticks: 70,
            fade_out_ticks: 20,
        }
    }

    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoreboard_and_bossbar_enforce_bounds() {
        let mut sb = Scoreboard::new("sidebar", "BEDRUST CORE");
        for i in 0..Scoreboard::MAX_LINES {
            assert!(sb.push_line(format!("Line {}", i)));
        }
        assert!(!sb.push_line("overflow"));
        assert_eq!(sb.lines.len(), 15);

        let bar = BossBar::new("Dragon").with_health(2.5).with_color(2);
        assert_eq!(bar.health_percentage, 1.0);
        assert_eq!(bar.color, 2);
    }
}
