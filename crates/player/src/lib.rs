pub mod form;
pub mod hud;
pub mod profile;

pub use form::{CustomForm, FormElement, MenuForm, ModalForm};
pub use hud::{BossBar, Scoreboard, TitleMessage};
pub use profile::{now_unix_secs, PlayerProfile};

use bedrust_auth::PlayerIdentity;
use bedrust_item::Inventory;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameMode {
    Survival = 0,
    Creative = 1,
    Adventure = 2,
    Spectator = 6,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    pub fn distance_sq(self, other: Self) -> f32 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        let dz = self.z - other.z;
        dx * dx + dy * dy + dz * dz
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveError {
    NonFiniteCoordinates,
    SpeedLimitExceeded,
    PlayerDead,
}

#[derive(Debug, Clone)]
pub struct Player {
    pub entity_id: u64,
    pub identity: PlayerIdentity,
    pub position: Vec3,
    pub spawn_point: Vec3,
    pub pitch: f32,
    pub yaw: f32,
    pub health: f32,
    pub max_health: f32,
    pub hunger: u8,
    pub saturation: f32,
    pub gamemode: GameMode,
    pub inventory: Inventory,
    pub profile: PlayerProfile,
}

impl Player {
    pub fn new(entity_id: u64, identity: PlayerIdentity, spawn: Vec3, gamemode: GameMode) -> Self {
        Self {
            entity_id,
            identity,
            position: spawn,
            spawn_point: spawn,
            pitch: 0.0,
            yaw: 0.0,
            health: 20.0,
            max_health: 20.0,
            hunger: 20,
            saturation: 5.0,
            gamemode,
            inventory: Inventory::new(),
            profile: PlayerProfile::new(),
        }
    }

    pub fn is_alive(&self) -> bool {
        self.health > 0.0
    }

    /// Validates and applies a player movement update (rejects NaN/Inf and impossible teleports).
    pub fn try_move(
        &mut self,
        next_pos: Vec3,
        pitch: f32,
        yaw: f32,
        max_step_distance: f32,
    ) -> Result<(), MoveError> {
        if !self.is_alive() {
            return Err(MoveError::PlayerDead);
        }
        if !next_pos.is_finite() || !pitch.is_finite() || !yaw.is_finite() {
            return Err(MoveError::NonFiniteCoordinates);
        }
        if self.position.distance_sq(next_pos) > max_step_distance * max_step_distance {
            return Err(MoveError::SpeedLimitExceeded);
        }
        self.position = next_pos;
        self.pitch = pitch.clamp(-90.0, 90.0);
        self.yaw = yaw;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_player() -> Player {
        Player::new(
            1,
            PlayerIdentity {
                display_name: "Alex".to_string(),
                uuid: "0000-0001".to_string(),
                xuid: "1".to_string(),
                identity_public_key: None,
            },
            Vec3::new(0.0, 6.0, 0.0),
            GameMode::Survival,
        )
    }

    #[test]
    fn validates_movement_against_nan_and_speed_hacks() {
        let mut p = test_player();
        assert!(p.try_move(Vec3::new(1.0, 6.0, 0.0), 0.0, 90.0, 5.0).is_ok());
        assert_eq!(
            p.try_move(Vec3::new(f32::NAN, 6.0, 0.0), 0.0, 0.0, 5.0),
            Err(MoveError::NonFiniteCoordinates)
        );
        assert_eq!(
            p.try_move(Vec3::new(100.0, 6.0, 0.0), 0.0, 0.0, 5.0),
            Err(MoveError::SpeedLimitExceeded)
        );
    }
}
