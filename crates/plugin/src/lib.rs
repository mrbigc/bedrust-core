#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerLifecycleEvent {
    PlayerJoin {
        player_name: String,
    },
    PlayerQuit {
        player_name: String,
    },
    PlayerChat {
        player_name: String,
        message: String,
    },
    BlockBreak {
        player_name: String,
        x: i32,
        y: i32,
        z: i32,
    },
    BlockPlace {
        player_name: String,
        x: i32,
        y: i32,
        z: i32,
    },
    PlayerAttack {
        attacker_name: String,
        target_name: String,
        damage_tenths: u32,
    },
    PlayerDeath {
        player_name: String,
        killer_name: Option<String>,
    },
    PlayerRespawn {
        player_name: String,
    },
    FormResponse {
        player_name: String,
        form_id: u32,
        response_json: Option<String>,
    },
    CommandExecuted {
        player_name: String,
        command: String,
    },
    RawPacketReceived {
        player_name: String,
        packet_id: u16,
        payload: Vec<u8>,
    },
    HttpResponse {
        plugin_name: String,
        request_id: u32,
        status: u16,
        body: String,
    },
    PlayerMove {
        player_name: String,
        x_cm: i32,
        y_cm: i32,
        z_cm: i32,
        yaw_deg: i16,
        pitch_deg: i16,
    },
    PlayerInteractBlock {
        player_name: String,
        x: i32,
        y: i32,
        z: i32,
        face: i32,
        item_id: u32,
    },
    PlayerInteractEntity {
        player_name: String,
        target_entity_id: u64,
    },
    PlayerToggleSneak {
        player_name: String,
        sneaking: bool,
    },
    PlayerToggleSprint {
        player_name: String,
        sprinting: bool,
    },
    ItemDrop {
        player_name: String,
        item_id: u32,
        count: u8,
    },
    ItemPickup {
        player_name: String,
        item_id: u32,
        count: u8,
    },
    PlayerHotbarChange {
        player_name: String,
        slot: u8,
    },
    PluginMessage {
        channel: String,
        sender: String,
        payload: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventOutcome {
    Allow,
    Cancel,
}

/// Per-hook handler trait: implement only the events your custom gamemode needs.
pub trait PlayerHandler: Send {
    fn handle_join(&mut self, _player_name: &str) {}
    fn handle_quit(&mut self, _player_name: &str) {}
    fn handle_chat(&mut self, _player_name: &str, _message: &str) -> EventOutcome {
        EventOutcome::Allow
    }
    fn handle_block_break(
        &mut self,
        _player_name: &str,
        _x: i32,
        _y: i32,
        _z: i32,
    ) -> EventOutcome {
        EventOutcome::Allow
    }
    fn handle_block_place(
        &mut self,
        _player_name: &str,
        _x: i32,
        _y: i32,
        _z: i32,
    ) -> EventOutcome {
        EventOutcome::Allow
    }
    fn handle_attack(
        &mut self,
        _attacker_name: &str,
        _target_name: &str,
        _damage_tenths: u32,
    ) -> EventOutcome {
        EventOutcome::Allow
    }
    fn handle_death(&mut self, _player_name: &str, _killer_name: Option<&str>) {}
    fn handle_respawn(&mut self, _player_name: &str) {}
    fn handle_form_response(
        &mut self,
        _player_name: &str,
        _form_id: u32,
        _response_json: Option<&str>,
    ) {
    }
    fn handle_command(&mut self, _player_name: &str, _command: &str) -> EventOutcome {
        EventOutcome::Allow
    }
    fn handle_raw_packet(
        &mut self,
        _player_name: &str,
        _packet_id: u16,
        _payload: &[u8],
    ) -> EventOutcome {
        EventOutcome::Allow
    }
    fn handle_http_response(&mut self, _request_id: u32, _status: u16, _body: &str) {}
    fn handle_move(
        &mut self,
        _player_name: &str,
        _x_cm: i32,
        _y_cm: i32,
        _z_cm: i32,
        _yaw_deg: i16,
        _pitch_deg: i16,
    ) -> EventOutcome {
        EventOutcome::Allow
    }
    fn handle_interact_block(
        &mut self,
        _player_name: &str,
        _x: i32,
        _y: i32,
        _z: i32,
        _face: i32,
        _item_id: u32,
    ) -> EventOutcome {
        EventOutcome::Allow
    }
    fn handle_interact_entity(
        &mut self,
        _player_name: &str,
        _target_entity_id: u64,
    ) -> EventOutcome {
        EventOutcome::Allow
    }
    fn handle_toggle_sneak(&mut self, _player_name: &str, _sneaking: bool) {}
    fn handle_toggle_sprint(&mut self, _player_name: &str, _sprinting: bool) {}
    fn handle_item_drop(&mut self, _player_name: &str, _item_id: u32, _count: u8) -> EventOutcome {
        EventOutcome::Allow
    }
    fn handle_item_pickup(
        &mut self,
        _player_name: &str,
        _item_id: u32,
        _count: u8,
    ) -> EventOutcome {
        EventOutcome::Allow
    }
    fn handle_hotbar_change(&mut self, _player_name: &str, _slot: u8) {}
    fn handle_plugin_message(&mut self, _channel: &str, _sender: &str, _payload: &str) {}
}

/// Extensibility interface for bedrust-core server plugins.
pub trait Plugin: Send {
    fn name(&self) -> &str;
    fn version(&self) -> &str;
    fn on_enable(&mut self) {}
    fn on_disable(&mut self) {}
    fn on_tick(&mut self, _tick: u64) {}
    fn on_event(&mut self, _event: &ServerLifecycleEvent) -> EventOutcome {
        EventOutcome::Allow
    }
}

/// Adapter that wraps a `PlayerHandler` as a registered `Plugin`.
pub struct HandlerPlugin<H: PlayerHandler> {
    name: &'static str,
    version: &'static str,
    handler: H,
}

impl<H: PlayerHandler> HandlerPlugin<H> {
    pub fn new(name: &'static str, version: &'static str, handler: H) -> Self {
        Self {
            name,
            version,
            handler,
        }
    }
}

impl<H: PlayerHandler> Plugin for HandlerPlugin<H> {
    fn name(&self) -> &str {
        self.name
    }

    fn version(&self) -> &str {
        self.version
    }

    fn on_event(&mut self, event: &ServerLifecycleEvent) -> EventOutcome {
        match event {
            ServerLifecycleEvent::PlayerJoin { player_name } => {
                self.handler.handle_join(player_name);
                EventOutcome::Allow
            }
            ServerLifecycleEvent::PlayerQuit { player_name } => {
                self.handler.handle_quit(player_name);
                EventOutcome::Allow
            }
            ServerLifecycleEvent::PlayerChat {
                player_name,
                message,
            } => self.handler.handle_chat(player_name, message),
            ServerLifecycleEvent::BlockBreak {
                player_name,
                x,
                y,
                z,
            } => self.handler.handle_block_break(player_name, *x, *y, *z),
            ServerLifecycleEvent::BlockPlace {
                player_name,
                x,
                y,
                z,
            } => self.handler.handle_block_place(player_name, *x, *y, *z),
            ServerLifecycleEvent::PlayerAttack {
                attacker_name,
                target_name,
                damage_tenths,
            } => self
                .handler
                .handle_attack(attacker_name, target_name, *damage_tenths),
            ServerLifecycleEvent::PlayerDeath {
                player_name,
                killer_name,
            } => {
                self.handler
                    .handle_death(player_name, killer_name.as_deref());
                EventOutcome::Allow
            }
            ServerLifecycleEvent::PlayerRespawn { player_name } => {
                self.handler.handle_respawn(player_name);
                EventOutcome::Allow
            }
            ServerLifecycleEvent::FormResponse {
                player_name,
                form_id,
                response_json,
            } => {
                self.handler
                    .handle_form_response(player_name, *form_id, response_json.as_deref());
                EventOutcome::Allow
            }
            ServerLifecycleEvent::CommandExecuted {
                player_name,
                command,
            } => self.handler.handle_command(player_name, command),
            ServerLifecycleEvent::RawPacketReceived {
                player_name,
                packet_id,
                payload,
            } => self
                .handler
                .handle_raw_packet(player_name, *packet_id, payload),
            ServerLifecycleEvent::HttpResponse {
                plugin_name,
                request_id,
                status,
                body,
            } => {
                if self.name == *plugin_name {
                    self.handler
                        .handle_http_response(*request_id, *status, body);
                }
                EventOutcome::Allow
            }
            ServerLifecycleEvent::PlayerMove {
                player_name,
                x_cm,
                y_cm,
                z_cm,
                yaw_deg,
                pitch_deg,
            } => self
                .handler
                .handle_move(player_name, *x_cm, *y_cm, *z_cm, *yaw_deg, *pitch_deg),
            ServerLifecycleEvent::PlayerInteractBlock {
                player_name,
                x,
                y,
                z,
                face,
                item_id,
            } => self
                .handler
                .handle_interact_block(player_name, *x, *y, *z, *face, *item_id),
            ServerLifecycleEvent::PlayerInteractEntity {
                player_name,
                target_entity_id,
            } => self
                .handler
                .handle_interact_entity(player_name, *target_entity_id),
            ServerLifecycleEvent::PlayerToggleSneak {
                player_name,
                sneaking,
            } => {
                self.handler.handle_toggle_sneak(player_name, *sneaking);
                EventOutcome::Allow
            }
            ServerLifecycleEvent::PlayerToggleSprint {
                player_name,
                sprinting,
            } => {
                self.handler.handle_toggle_sprint(player_name, *sprinting);
                EventOutcome::Allow
            }
            ServerLifecycleEvent::ItemDrop {
                player_name,
                item_id,
                count,
            } => self.handler.handle_item_drop(player_name, *item_id, *count),
            ServerLifecycleEvent::ItemPickup {
                player_name,
                item_id,
                count,
            } => self
                .handler
                .handle_item_pickup(player_name, *item_id, *count),
            ServerLifecycleEvent::PlayerHotbarChange { player_name, slot } => {
                self.handler.handle_hotbar_change(player_name, *slot);
                EventOutcome::Allow
            }
            ServerLifecycleEvent::PluginMessage {
                channel,
                sender,
                payload,
            } => {
                self.handler.handle_plugin_message(channel, sender, payload);
                EventOutcome::Allow
            }
        }
    }
}

/// Bounded plugin registry and cancellable event bus.
pub struct PluginManager {
    plugins: Vec<Box<dyn Plugin>>,
    max_plugins: usize,
}

impl PluginManager {
    pub fn new(max_plugins: usize) -> Self {
        Self {
            plugins: Vec::new(),
            max_plugins,
        }
    }

    pub fn register(&mut self, mut plugin: Box<dyn Plugin>) -> bool {
        if self.plugins.len() >= self.max_plugins {
            return false;
        }
        plugin.on_enable();
        self.plugins.push(plugin);
        true
    }

    pub fn register_handler<H: PlayerHandler + 'static>(
        &mut self,
        name: &'static str,
        version: &'static str,
        handler: H,
    ) -> bool {
        self.register(Box::new(HandlerPlugin::new(name, version, handler)))
    }

    pub fn dispatch(&mut self, event: &ServerLifecycleEvent) -> EventOutcome {
        for plugin in &mut self.plugins {
            if plugin.on_event(event) == EventOutcome::Cancel {
                return EventOutcome::Cancel;
            }
        }
        EventOutcome::Allow
    }

    pub fn tick_all(&mut self, tick: u64) {
        for plugin in &mut self.plugins {
            plugin.on_tick(tick);
        }
    }

    pub fn shutdown_all(&mut self) {
        for plugin in &mut self.plugins {
            plugin.on_disable();
        }
        self.plugins.clear();
    }

    pub fn unload(&mut self, name: &str) -> bool {
        if let Some(idx) = self
            .plugins
            .iter()
            .position(|p| p.name().eq_ignore_ascii_case(name))
        {
            let mut plugin = self.plugins.remove(idx);
            plugin.on_disable();
            true
        } else {
            false
        }
    }

    pub fn is_loaded(&self, name: &str) -> bool {
        self.plugins
            .iter()
            .any(|p| p.name().eq_ignore_ascii_case(name))
    }

    pub fn plugin_count(&self) -> usize {
        self.plugins.len()
    }

    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    pub fn plugin_list(&self) -> Vec<(&str, &str)> {
        self.plugins
            .iter()
            .map(|p| (p.name(), p.version()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SpawnProtectionHandler;

    impl PlayerHandler for SpawnProtectionHandler {
        fn handle_block_break(
            &mut self,
            _player_name: &str,
            x: i32,
            _y: i32,
            z: i32,
        ) -> EventOutcome {
            if x.abs() <= 4 && z.abs() <= 4 {
                EventOutcome::Cancel
            } else {
                EventOutcome::Allow
            }
        }
    }

    #[test]
    fn registers_plugins_and_supports_cancellable_events() {
        let mut mgr = PluginManager::new(8);
        assert!(mgr.register_handler("spawn-protection", "0.1.0", SpawnProtectionHandler));
        assert_eq!(mgr.plugin_count(), 1);

        let protected = ServerLifecycleEvent::BlockBreak {
            player_name: "Steve".to_string(),
            x: 1,
            y: 4,
            z: -2,
        };
        assert_eq!(mgr.dispatch(&protected), EventOutcome::Cancel);

        let outside = ServerLifecycleEvent::BlockBreak {
            player_name: "Steve".to_string(),
            x: 20,
            y: 4,
            z: 20,
        };
        assert_eq!(mgr.dispatch(&outside), EventOutcome::Allow);

        mgr.shutdown_all();
        assert_eq!(mgr.plugin_count(), 0);
    }
}
