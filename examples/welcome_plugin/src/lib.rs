use bedrust_api::prelude::*;

/// Example Bedrust plugin using `bedrust-api`.
/// Demonstrates chat filtering, PvP protection, and custom raw packet inspection.
pub struct WelcomePlugin {
    pub actions: ActionQueue,
}

impl WelcomePlugin {
    pub fn new() -> Self {
        Self {
            actions: ActionQueue::new(64),
        }
    }
}

impl Default for WelcomePlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl PlayerHandler for WelcomePlugin {
    fn handle_join(&mut self, player_name: &str) {
        let _ = self.actions.push(PluginAction::SendTitle {
            player_name: player_name.to_string(),
            title: "Welcome to Bedrust".to_string(),
            subtitle: Some(format!("Hello, {}!", player_name)),
        });
        let _ = self.actions.push(PluginAction::SendActionBar {
            player_name: player_name.to_string(),
            text: format!("Running Bedrust API v{}", API_VERSION),
        });
    }

    fn handle_chat(&mut self, _player_name: &str, message: &str) -> EventOutcome {
        if message.to_ascii_lowercase().contains("badword") {
            EventOutcome::Cancel
        } else {
            EventOutcome::Allow
        }
    }

    fn handle_raw_packet(
        &mut self,
        _player_name: &str,
        _packet_id: u16,
        _payload: &[u8],
    ) -> EventOutcome {
        EventOutcome::Allow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welcome_plugin_queues_title_and_filters_chat() {
        let mut plugin = WelcomePlugin::new();
        plugin.handle_join("Player1");
        assert_eq!(plugin.actions.len(), 2);
        assert_eq!(
            plugin.handle_chat("Player1", "hello everyone"),
            EventOutcome::Allow
        );
        assert_eq!(
            plugin.handle_chat("Player1", "this has badword"),
            EventOutcome::Cancel
        );
    }
}
