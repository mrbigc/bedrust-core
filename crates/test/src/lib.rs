//! Cross-module integration, regression, and protocol fuzz tests for bedrust-core.

/// Deterministic xorshift64 PRNG for reproducible fuzzing without external dependencies.
pub struct DeterministicRng(u64);

impl DeterministicRng {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn fill_bytes(&mut self, buf: &mut [u8]) {
        for chunk in buf.chunks_mut(8) {
            let v = self.next_u64().to_le_bytes();
            chunk.copy_from_slice(&v[..chunk.len()]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::DeterministicRng;
    use bedrust_auth::{authenticate_login, AuthMode, PlayerIdentity};
    use bedrust_block::{BLOCK_AIR, BLOCK_GRASS};
    use bedrust_chunk::ChunkPos;
    use bedrust_command::CommandRegistry;
    use bedrust_entity::{EntityKind, EntityWorld, Vec3 as EntityVec3};
    use bedrust_gameplay::{break_block, place_block};
    use bedrust_net::nethernet::NetherNetSignal;
    use bedrust_net::raknet::connected::ConnectedPacket;
    use bedrust_net::raknet::offline::OfflinePacket;
    use bedrust_net::raknet::reliability::{AckNack, Datagram};
    use bedrust_permission::PermissionSet;
    use bedrust_player::{GameMode, Player, Vec3 as PlayerVec3};
    use bedrust_plugin::{EventOutcome, Plugin, PluginManager, ServerLifecycleEvent};
    use bedrust_protocol::{BatchConfig, BedrockPacket, NbtTag, PacketBatch};
    use bedrust_storage::{ChunkStore, FileChunkStore};
    use bedrust_world::{FlatWorldGenerator, World};
    use std::{env, fs};

    /// Feeds 5,000 arbitrary mutated/random payloads into every network & protocol decoder
    /// to verify zero panics and bounded resource behavior on untrusted input.
    #[test]
    fn protocol_fuzzer_5000_iterations_never_panics() {
        let mut rng = DeterministicRng::new(0x5255_5348_4D43_F022);
        let batch_cfg = BatchConfig {
            max_packets_per_batch: 64,
            max_batch_bytes: 8192,
        };

        for _ in 0..5000 {
            let len = (rng.next_u64() % 256) as usize;
            let mut payload = vec![0u8; len];
            rng.fill_bytes(&mut payload);

            let _ = OfflinePacket::decode(&payload);
            let _ = ConnectedPacket::decode(&payload);
            let _ = Datagram::decode(&payload);
            let _ = AckNack::decode(&payload, 128);
            let _ = PacketBatch::decode(&payload, false, batch_cfg);
            let _ = PacketBatch::decode(&payload, true, batch_cfg);
            let _ = BedrockPacket::decode(&payload);
            let _ = NbtTag::decode_root_network(&payload);

            if let Ok(s) = std::str::from_utf8(&payload) {
                let _ = authenticate_login(s, s, AuthMode::OfflineDev);
                let _ = authenticate_login(s, s, AuthMode::XboxLiveVerified);
                let _ = NetherNetSignal::parse(s);
            }
        }
    }

    struct DenySpawnBreakPlugin;
    impl Plugin for DenySpawnBreakPlugin {
        fn name(&self) -> &'static str {
            "deny-spawn"
        }
        fn version(&self) -> &'static str {
            "1.0.0"
        }
        fn on_event(&mut self, event: &ServerLifecycleEvent) -> EventOutcome {
            if let ServerLifecycleEvent::BlockBreak { x, z, .. } = event {
                if *x == 0 && *z == 0 {
                    return EventOutcome::Cancel;
                }
            }
            EventOutcome::Allow
        }
    }

    /// Full cross-module integration: World + Storage + Gameplay + Plugin + Entity + Commands.
    #[test]
    fn full_cross_module_server_integration() {
        let dir = env::temp_dir().join("bedrust_integration_test_v1");
        let _ = fs::remove_dir_all(&dir);
        let store = FileChunkStore::open(&dir).unwrap();

        let mut world = World::new("IntegrationWorld", FlatWorldGenerator, 16);
        let mut plugins = PluginManager::new(4);
        plugins.register(Box::new(DenySpawnBreakPlugin));

        let mut player = Player::new(
            1,
            PlayerIdentity {
                display_name: "Builder".to_string(),
                uuid: "aaaa-bbbb".to_string(),
                xuid: "100".to_string(),
                identity_public_key: None,
            },
            PlayerVec3::new(0.0, 6.0, 0.0),
            GameMode::Survival,
        );

        // Plugin cancels breaking (0,4,0), allows breaking (2,4,2)
        assert_eq!(
            plugins.dispatch(&ServerLifecycleEvent::BlockBreak {
                player_name: player.identity.display_name.clone(),
                x: 0,
                y: 4,
                z: 0,
            }),
            EventOutcome::Cancel
        );
        assert_eq!(
            plugins.dispatch(&ServerLifecycleEvent::BlockBreak {
                player_name: player.identity.display_name.clone(),
                x: 2,
                y: 4,
                z: 2,
            }),
            EventOutcome::Allow
        );

        // Break grass at (2,4,2), place at (2,5,2), persist chunk to disk, reload and verify
        assert_eq!(
            break_block(&mut player, &mut world, 2, 4, 2),
            Ok(BLOCK_GRASS)
        );
        assert_eq!(
            place_block(&mut player, &mut world, 2, 5, 2),
            Ok(BLOCK_GRASS)
        );
        let chunk_ref = world.get_or_generate_chunk(ChunkPos { x: 0, z: 0 });
        store.save_chunk(chunk_ref).unwrap();

        let reloaded = store
            .load_chunk(ChunkPos { x: 0, z: 0 })
            .unwrap()
            .expect("saved chunk must reload");
        assert_eq!(reloaded.get_block(2, 4, 2), BLOCK_AIR);
        assert_eq!(reloaded.get_block(2, 5, 2), BLOCK_GRASS);

        // Entity physics + command dispatch
        let mut entities = EntityWorld::new(32, 5.0);
        let zid = entities
            .spawn(EntityKind::Zombie, EntityVec3::new(5.0, 8.0, 5.0))
            .unwrap();
        entities.tick(Some(EntityVec3::new(0.0, 5.0, 0.0)));
        assert!(entities.get(zid).is_some());

        let cmds = CommandRegistry::with_defaults();
        let op = PermissionSet::operator();
        assert!(cmds.dispatch("/gamemode creative", &op).is_err());
        assert!(cmds
            .dispatch("/weather rain", &op)
            .unwrap()
            .contains("rain"));
        assert!(cmds.dispatch("/tp 0 10 0", &op).is_ok());

        // Verify extended gameplay and UI modules together
        let grass_props = bedrust_block::block_properties(bedrust_block::BLOCK_GRASS);
        assert!(grass_props
            .break_time_secs(bedrust_block::ToolKind::Shovel, 6.0)
            .is_some());

        let mut weather = bedrust_world::WeatherState::default();
        weather.set_weather(bedrust_world::WeatherKind::Rain, 100);
        assert!(weather.is_raining());
        assert!(bedrust_world::Dimension::Overworld.has_sky_light());

        let mut ticks = bedrust_world::BlockTickQueue::new(16);
        assert!(ticks.schedule(bedrust_world::BlockTickPos { x: 0, y: 4, z: 0 }, 5, 0));
        assert_eq!(ticks.pop_due(5, 4).len(), 1);

        let mut ench = bedrust_item::EnchantmentSet::new();
        assert!(ench.apply(bedrust_item::EnchantmentType::Sharpness, 5));
        assert_eq!(ench.melee_damage_bonus(), 6.25);

        let mut effects = bedrust_gameplay::EffectTracker::new();
        assert!(effects.add(bedrust_gameplay::StatusEffect {
            kind: bedrust_gameplay::EffectType::Speed,
            amplifier: 0,
            remaining_ticks: 40,
            show_particles: true,
        }));
        assert!(effects.movement_speed_multiplier() > 1.0);

        let form_json = bedrust_player::MenuForm::new("Menu", "Select")
            .button("Play")
            .to_json();
        let form_pkt = bedrust_protocol::UiPacket::ModalFormRequest(
            bedrust_protocol::ModalFormRequestPacket {
                form_id: 1,
                form_data: form_json,
            },
        );
        let encoded_form = form_pkt.encode().unwrap();
        assert_eq!(
            bedrust_protocol::UiPacket::decode(&encoded_form).unwrap(),
            form_pkt
        );

        let mut brain = bedrust_entity::MobBrain::new(true, 7);
        let decision = brain.tick(
            EntityVec3::new(0.0, 5.0, 0.0),
            Some(EntityVec3::new(5.0, 5.0, 0.0)),
        );
        assert_eq!(decision.goal, bedrust_entity::AiGoal::Chase);

        let _ = fs::remove_dir_all(&dir);
    }
}
