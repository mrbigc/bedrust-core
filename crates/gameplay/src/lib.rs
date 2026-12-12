pub mod effects;

pub use effects::{EffectTickDelta, EffectTracker, EffectType, StatusEffect};

use bedrust_block::{BlockRuntimeId, BLOCK_AIR, BLOCK_BEDROCK};
use bedrust_item::ItemStack;
use bedrust_player::{GameMode, Player};
use bedrust_world::{ChunkGenerator, World};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DamageOutcome {
    Ignored,
    Damaged,
    Died,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockActionError {
    PlayerDead,
    UnbreakableBlock,
    TargetNotAir,
    NoHeldBlockItem,
    AdventureModeDisallowed,
}

/// Applies damage respecting Creative/Spectator invulnerability and death transitions.
pub fn apply_damage(player: &mut Player, amount: f32) -> DamageOutcome {
    if !player.is_alive()
        || amount <= 0.0
        || !amount.is_finite()
        || matches!(player.gamemode, GameMode::Creative | GameMode::Spectator)
    {
        return DamageOutcome::Ignored;
    }
    player.health = (player.health - amount).max(0.0);
    if player.health == 0.0 {
        DamageOutcome::Died
    } else {
        DamageOutcome::Damaged
    }
}

/// Respawns a dead player at their spawn point with full health and hunger.
pub fn respawn_player(player: &mut Player) -> bool {
    if player.is_alive() {
        return false;
    }
    player.position = player.spawn_point;
    player.health = player.max_health;
    player.hunger = 20;
    player.saturation = 5.0;
    true
}

/// Processes a survival hunger tick (drains saturation first, then hunger, then starvation damage).
pub fn tick_hunger(player: &mut Player, exhaustion: f32) -> DamageOutcome {
    if !player.is_alive() || matches!(player.gamemode, GameMode::Creative | GameMode::Spectator) {
        return DamageOutcome::Ignored;
    }
    if player.saturation >= exhaustion {
        player.saturation -= exhaustion;
        return DamageOutcome::Ignored;
    }
    let rem = exhaustion - player.saturation;
    player.saturation = 0.0;
    let drain = rem.ceil() as u8;
    if player.hunger > 0 {
        player.hunger = player.hunger.saturating_sub(drain);
        DamageOutcome::Ignored
    } else {
        apply_damage(player, 1.0)
    }
}

/// Breaks a block in the world and adds the broken block item to the player's inventory in Survival.
pub fn break_block<G: ChunkGenerator>(
    player: &mut Player,
    world: &mut World<G>,
    x: i32,
    y: i32,
    z: i32,
) -> Result<BlockRuntimeId, BlockActionError> {
    if !player.is_alive() {
        return Err(BlockActionError::PlayerDead);
    }
    if player.gamemode == GameMode::Adventure {
        return Err(BlockActionError::AdventureModeDisallowed);
    }
    let existing = world.get_block(x, y, z);
    if existing == BLOCK_BEDROCK && player.gamemode != GameMode::Creative {
        return Err(BlockActionError::UnbreakableBlock);
    }
    world.set_block(x, y, z, BLOCK_AIR);
    if existing != BLOCK_AIR && player.gamemode == GameMode::Survival {
        let _ = player.inventory.add_item(ItemStack::new(existing, 1));
    }
    Ok(existing)
}

/// Places the player's currently held block item into an air space and consumes 1 item in Survival.
pub fn place_block<G: ChunkGenerator>(
    player: &mut Player,
    world: &mut World<G>,
    x: i32,
    y: i32,
    z: i32,
) -> Result<BlockRuntimeId, BlockActionError> {
    if !player.is_alive() {
        return Err(BlockActionError::PlayerDead);
    }
    if player.gamemode == GameMode::Adventure {
        return Err(BlockActionError::AdventureModeDisallowed);
    }
    if world.get_block(x, y, z) != BLOCK_AIR {
        return Err(BlockActionError::TargetNotAir);
    }
    let block_id = player
        .inventory
        .held_item()
        .map(|i| i.runtime_id)
        .ok_or(BlockActionError::NoHeldBlockItem)?;

    if player.gamemode == GameMode::Survival && !player.inventory.consume_held(1) {
        return Err(BlockActionError::NoHeldBlockItem);
    }
    world.set_block(x, y, z, block_id);
    Ok(block_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bedrust_auth::PlayerIdentity;
    use bedrust_block::BLOCK_GRASS;
    use bedrust_player::Vec3;
    use bedrust_world::FlatWorldGenerator;

    fn test_player(mode: GameMode) -> Player {
        Player::new(
            1,
            PlayerIdentity {
                display_name: "Steve".to_string(),
                uuid: "0000-0001".to_string(),
                xuid: "1".to_string(),
                identity_public_key: None,
            },
            Vec3::new(0.0, 6.0, 0.0),
            mode,
        )
    }

    #[test]
    fn survival_damage_death_respawn_and_block_break_place() {
        let mut p = test_player(GameMode::Survival);
        let mut world = World::new("Test", FlatWorldGenerator, 16);

        // Cannot break bedrock in Survival
        assert_eq!(
            break_block(&mut p, &mut world, 0, 0, 0),
            Err(BlockActionError::UnbreakableBlock)
        );

        // Break grass at y=4 -> lands in inventory -> place at y=5
        assert_eq!(break_block(&mut p, &mut world, 0, 4, 0), Ok(BLOCK_GRASS));
        assert_eq!(world.get_block(0, 4, 0), BLOCK_AIR);
        assert_eq!(p.inventory.held_item().unwrap().runtime_id, BLOCK_GRASS);

        assert_eq!(place_block(&mut p, &mut world, 0, 5, 0), Ok(BLOCK_GRASS));
        assert_eq!(world.get_block(0, 5, 0), BLOCK_GRASS);
        assert!(p.inventory.held_item().is_none());

        // Damage -> Death -> Respawn
        assert_eq!(apply_damage(&mut p, 10.0), DamageOutcome::Damaged);
        assert_eq!(apply_damage(&mut p, 15.0), DamageOutcome::Died);
        assert!(!p.is_alive());
        assert!(respawn_player(&mut p));
        assert_eq!(p.health, 20.0);
    }

    #[test]
    fn creative_mode_ignores_damage_and_hunger() {
        let mut p = test_player(GameMode::Creative);
        assert_eq!(apply_damage(&mut p, 100.0), DamageOutcome::Ignored);
        assert_eq!(tick_hunger(&mut p, 50.0), DamageOutcome::Ignored);
        assert_eq!(p.health, 20.0);
    }
}
