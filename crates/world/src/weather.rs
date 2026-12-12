#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherKind {
    Clear,
    Rain,
    Thunder,
}

/// World weather controller tracking rain/thunder state and remaining tick duration.
#[derive(Debug, Clone, PartialEq)]
pub struct WeatherState {
    pub kind: WeatherKind,
    pub remaining_ticks: u64,
    pub rain_level: f32,
    pub lightning_level: f32,
}

impl Default for WeatherState {
    fn default() -> Self {
        Self {
            kind: WeatherKind::Clear,
            remaining_ticks: 12_000,
            rain_level: 0.0,
            lightning_level: 0.0,
        }
    }
}

impl WeatherState {
    pub fn set_weather(&mut self, kind: WeatherKind, duration_ticks: u64) {
        self.kind = kind;
        self.remaining_ticks = duration_ticks.max(1);
        match kind {
            WeatherKind::Clear => {
                self.rain_level = 0.0;
                self.lightning_level = 0.0;
            }
            WeatherKind::Rain => {
                self.rain_level = 1.0;
                self.lightning_level = 0.0;
            }
            WeatherKind::Thunder => {
                self.rain_level = 1.0;
                self.lightning_level = 1.0;
            }
        }
    }

    /// Advances weather by one 20 TPS tick. Returns `Some(new_kind)` if weather changed.
    pub fn tick(&mut self) -> Option<WeatherKind> {
        if self.remaining_ticks > 0 {
            self.remaining_ticks -= 1;
        }
        if self.remaining_ticks == 0 && self.kind != WeatherKind::Clear {
            self.set_weather(WeatherKind::Clear, 12_000);
            return Some(WeatherKind::Clear);
        }
        None
    }

    pub fn is_raining(&self) -> bool {
        matches!(self.kind, WeatherKind::Rain | WeatherKind::Thunder)
    }

    pub fn is_thundering(&self) -> bool {
        self.kind == WeatherKind::Thunder
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_transitions_and_clears_after_duration() {
        let mut w = WeatherState::default();
        assert!(!w.is_raining());

        w.set_weather(WeatherKind::Thunder, 2);
        assert!(w.is_raining());
        assert!(w.is_thundering());
        assert_eq!(w.rain_level, 1.0);
        assert_eq!(w.lightning_level, 1.0);

        assert_eq!(w.tick(), None);
        assert_eq!(w.tick(), Some(WeatherKind::Clear));
        assert!(!w.is_raining());
        assert_eq!(w.rain_level, 0.0);
    }
}
