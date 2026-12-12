use crate::codec::{ProtoError, ProtoReader, ProtoWriter};
use crate::header::PacketHeader;

pub const ID_LEVEL_EVENT: u16 = 0x19;
pub const ID_MOB_EFFECT: u16 = 0x1C;
pub const ID_RESPAWN: u16 = 0x2D;
pub const ID_BOSS_EVENT: u16 = 0x4A;
pub const ID_SET_TITLE: u16 = 0x58;
pub const ID_MODAL_FORM_REQUEST: u16 = 0x64;
pub const ID_MODAL_FORM_RESPONSE: u16 = 0x65;
pub const ID_REMOVE_OBJECTIVE: u16 = 0x6A;
pub const ID_SET_DISPLAY_OBJECTIVE: u16 = 0x6B;
pub const ID_SET_SCORE: u16 = 0x6C;
pub const ID_AVAILABLE_COMMANDS: u16 = 0x4C;
pub const ID_PLAY_SOUND: u16 = 0x56;
pub const ID_SPAWN_PARTICLE_EFFECT: u16 = 0x76;

/// Weather and world event packet (e.g., 3001 = StartRain, 3002 = StartThunder, 3003 = StopRain).
#[derive(Debug, Clone, PartialEq)]
pub struct LevelEventPacket {
    pub event_type: i32,
    pub position: [f32; 3],
    pub event_data: i32,
}

/// Status effect add/modify/remove packet (`operation`: 1=Add, 2=Modify, 3=Remove).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MobEffectPacket {
    pub entity_runtime_id: u64,
    pub operation: u8,
    pub effect_type: i32,
    pub amplifier: i32,
    pub particles: bool,
    pub duration: i32,
    pub tick: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RespawnPacket {
    pub position: [f32; 3],
    pub state: u8,
    pub entity_runtime_id: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BossEventPacket {
    pub boss_entity_unique_id: i64,
    pub event_type: u32, // 0=Show, 2=Hide, 4=HealthPercentage, 5=Title
    pub title: String,
    pub health_percentage: f32,
    pub color: u32,
    pub overlay: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetTitlePacket {
    pub action_type: i32, // 0=Clear, 1=Reset, 2=SetTitle, 3=SetSubtitle, 4=SetActionBar, 5=SetDurations
    pub text: String,
    pub fade_in_duration: i32,
    pub remain_duration: i32,
    pub fade_out_duration: i32,
    pub xuid: String,
    pub platform_online_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModalFormRequestPacket {
    pub form_id: u32,
    pub form_data: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModalFormResponsePacket {
    pub form_id: u32,
    pub response_data: Option<String>,
    pub cancel_reason: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveObjectivePacket {
    pub objective_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetDisplayObjectivePacket {
    pub display_slot: String, // "sidebar", "list", "belowname"
    pub objective_name: String,
    pub display_name: String,
    pub criteria_name: String, // "dummy"
    pub sort_order: i32,       // 0=Ascending, 1=Descending
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoreEntry {
    pub entry_id: i64,
    pub objective_name: String,
    pub score: i32,
    pub display_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetScorePacket {
    pub action_type: u8, // 0=Modify, 1=Remove
    pub entries: Vec<ScoreEntry>,
}

pub const CMD_ARG_FLAG_VALID: u32 = 0x0010_0000;
pub const CMD_ARG_FLAG_ENUM: u32 = 0x0020_0000;
pub const CMD_ARG_TYPE_INT: u32 = 1;
pub const CMD_ARG_TYPE_TARGET: u32 = 8;
pub const CMD_ARG_TYPE_STRING: u32 = 56;
pub const CMD_ARG_TYPE_POSITION: u32 = 65;
pub const CMD_ARG_TYPE_MESSAGE: u32 = 67;
pub const CMD_ARG_TYPE_RAWTEXT: u32 = 70;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandEnumData {
    pub name: String,
    pub value_indices: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandParam {
    pub name: String,
    pub parse_symbol: u32,
    pub is_optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableCommandEntry {
    pub name: String,
    pub description: String,
    pub permission_level: String,
    pub overloads: Vec<Vec<CommandParam>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableCommandsPacket {
    pub enum_values: Vec<String>,
    pub enum_data: Vec<CommandEnumData>,
    pub commands: Vec<AvailableCommandEntry>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlaySoundPacket {
    pub sound_name: String,
    pub position: [f32; 3],
    pub volume: f32,
    pub pitch: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpawnParticleEffectPacket {
    pub dimension_id: u8,
    pub position: [f32; 3],
    pub effect_name: String,
}

/// Extended gameplay packets for HUD, Forms, Scoreboards, Weather, Effects, and Respawn.
#[derive(Debug, Clone, PartialEq)]
pub enum UiPacket {
    LevelEvent(LevelEventPacket),
    MobEffect(MobEffectPacket),
    Respawn(RespawnPacket),
    BossEvent(BossEventPacket),
    SetTitle(SetTitlePacket),
    ModalFormRequest(ModalFormRequestPacket),
    ModalFormResponse(ModalFormResponsePacket),
    RemoveObjective(RemoveObjectivePacket),
    SetDisplayObjective(SetDisplayObjectivePacket),
    SetScore(SetScorePacket),
    AvailableCommands(AvailableCommandsPacket),
    PlaySound(PlaySoundPacket),
    SpawnParticleEffect(SpawnParticleEffectPacket),
}

impl UiPacket {
    pub fn id(&self) -> u16 {
        match self {
            Self::LevelEvent(_) => ID_LEVEL_EVENT,
            Self::MobEffect(_) => ID_MOB_EFFECT,
            Self::Respawn(_) => ID_RESPAWN,
            Self::BossEvent(_) => ID_BOSS_EVENT,
            Self::SetTitle(_) => ID_SET_TITLE,
            Self::ModalFormRequest(_) => ID_MODAL_FORM_REQUEST,
            Self::ModalFormResponse(_) => ID_MODAL_FORM_RESPONSE,
            Self::RemoveObjective(_) => ID_REMOVE_OBJECTIVE,
            Self::SetDisplayObjective(_) => ID_SET_DISPLAY_OBJECTIVE,
            Self::SetScore(_) => ID_SET_SCORE,
            Self::AvailableCommands(_) => ID_AVAILABLE_COMMANDS,
            Self::PlaySound(_) => ID_PLAY_SOUND,
            Self::SpawnParticleEffect(_) => ID_SPAWN_PARTICLE_EFFECT,
        }
    }

    pub fn encode(&self) -> Result<Vec<u8>, ProtoError> {
        let mut w = ProtoWriter::with_max_capacity(64 * 1024);
        PacketHeader::new(self.id()).encode(&mut w)?;
        match self {
            Self::LevelEvent(p) => {
                w.write_var_i32(p.event_type)?;
                for c in p.position {
                    w.write_f32_le(c)?;
                }
                w.write_var_i32(p.event_data)?;
            }
            Self::MobEffect(p) => {
                w.write_var_u64(p.entity_runtime_id)?;
                w.write_u8(p.operation)?;
                w.write_var_i32(p.effect_type)?;
                w.write_var_i32(p.amplifier)?;
                w.write_bool(p.particles)?;
                w.write_var_i32(p.duration)?;
                w.write_var_u64(p.tick)?;
            }
            Self::Respawn(p) => {
                for c in p.position {
                    w.write_f32_le(c)?;
                }
                w.write_u8(p.state)?;
                w.write_var_u64(p.entity_runtime_id)?;
            }
            Self::BossEvent(p) => {
                w.write_var_i64(p.boss_entity_unique_id)?;
                w.write_var_u32(p.event_type)?;
                match p.event_type {
                    0 => {
                        w.write_string(&p.title)?;
                        w.write_string(&p.title)?; // FilteredTitle (Bedrock 1.21.60+)
                        w.write_f32_le(p.health_percentage)?;
                        w.write_u16_le(0)?; // DarkenScreen
                        w.write_var_u32(p.color)?;
                        w.write_var_u32(p.overlay)?;
                    }
                    4 => {
                        w.write_f32_le(p.health_percentage)?;
                    }
                    5 => {
                        w.write_string(&p.title)?;
                        w.write_string(&p.title)?;
                    }
                    _ => {}
                }
            }
            Self::SetTitle(p) => {
                w.write_var_i32(p.action_type)?;
                w.write_string(&p.text)?;
                w.write_var_i32(p.fade_in_duration)?;
                w.write_var_i32(p.remain_duration)?;
                w.write_var_i32(p.fade_out_duration)?;
                w.write_string(&p.xuid)?;
                w.write_string(&p.platform_online_id)?;
                w.write_string(&p.text)?; // FilteredTitleText
            }
            Self::ModalFormRequest(p) => {
                w.write_var_u32(p.form_id)?;
                w.write_string(&p.form_data)?;
            }
            Self::ModalFormResponse(p) => {
                w.write_var_u32(p.form_id)?;
                match &p.response_data {
                    Some(data) => {
                        w.write_bool(true)?;
                        w.write_string(data)?;
                    }
                    None => w.write_bool(false)?,
                }
                match p.cancel_reason {
                    Some(reason) => {
                        w.write_bool(true)?;
                        w.write_u8(reason)?;
                    }
                    None => w.write_bool(false)?,
                }
            }
            Self::RemoveObjective(p) => {
                w.write_string(&p.objective_name)?;
            }
            Self::SetDisplayObjective(p) => {
                w.write_string(&p.display_slot)?;
                w.write_string(&p.objective_name)?;
                w.write_string(&p.display_name)?;
                w.write_string(&p.criteria_name)?;
                w.write_var_i32(p.sort_order)?;
            }
            Self::SetScore(p) => {
                w.write_u8(p.action_type)?;
                w.write_var_u32(p.entries.len() as u32)?;
                for e in &p.entries {
                    w.write_var_i64(e.entry_id)?;
                    w.write_string(&e.objective_name)?;
                    w.write_u32_le(e.score as u32)?;
                    if p.action_type == 0 {
                        w.write_u8(3)?; // FakePlayer identity type
                        w.write_string(&e.display_name)?;
                    }
                }
            }
            Self::AvailableCommands(p) => {
                // Bedrock 1.21.130+ / 1.26.70 (protocol 898+) AvailableCommandsPacket (0x4C)
                w.write_var_u32(p.enum_values.len() as u32)?;
                for v in &p.enum_values {
                    w.write_string(v)?;
                }
                w.write_var_u32(0)?; // sub_command_values
                w.write_var_u32(0)?; // post_fixes
                w.write_var_u32(p.enum_data.len() as u32)?;
                for ed in &p.enum_data {
                    w.write_string(&ed.name)?;
                    w.write_var_u32(ed.value_indices.len() as u32)?;
                    for &idx in &ed.value_indices {
                        w.write_u32_le(idx)?;
                    }
                }
                w.write_var_u32(0)?; // chained_sub_command_data
                w.write_var_u32(p.commands.len() as u32)?;
                for cmd in &p.commands {
                    w.write_string(&cmd.name)?;
                    w.write_string(&cmd.description)?;
                    w.write_u16_le(0x80)?; // flags = NOT_CHEAT so all players see tab-complete
                    w.write_string(&cmd.permission_level)?; // "any", "gamedirectors", "admin", etc.
                    w.write_u32_le((-1i32) as u32)?; // alias_enum = -1 (none)
                    w.write_var_u32(0)?; // chained_sub_command_indices
                    if cmd.overloads.is_empty() {
                        w.write_var_u32(1)?;
                        w.write_bool(false)?;
                        w.write_var_u32(0)?;
                    } else {
                        w.write_var_u32(cmd.overloads.len() as u32)?;
                        for overload in &cmd.overloads {
                            w.write_bool(false)?; // is_chaining
                            w.write_var_u32(overload.len() as u32)?;
                            for param in overload {
                                w.write_string(&param.name)?;
                                w.write_u32_le(param.parse_symbol)?;
                                w.write_bool(param.is_optional)?;
                                w.write_u8(0)?; // options
                            }
                        }
                    }
                }
                w.write_var_u32(0)?; // soft_enums
                w.write_var_u32(0)?; // constraints
            }
            Self::PlaySound(p) => {
                // Bedrock PlaySoundPacket (0x56): position is scaled by 8 as block coords
                w.write_string(&p.sound_name)?;
                w.write_var_i32((p.position[0] * 8.0) as i32)?;
                w.write_var_u32(((p.position[1] * 8.0) as i32) as u32)?;
                w.write_var_i32((p.position[2] * 8.0) as i32)?;
                w.write_f32_le(p.volume)?;
                w.write_f32_le(p.pitch)?;
            }
            Self::SpawnParticleEffect(p) => {
                // Bedrock SpawnParticleEffectPacket (0x76)
                w.write_u8(p.dimension_id)?;
                w.write_var_i64(-1)?; // actor_unique_id (-1 = world position)
                for c in p.position {
                    w.write_f32_le(c)?;
                }
                w.write_string(&p.effect_name)?;
                w.write_bool(false)?; // molang_variables_json = None
            }
        }
        Ok(w.into_bytes())
    }

    pub fn decode(data: &[u8]) -> Result<Self, ProtoError> {
        let mut r = ProtoReader::new(data);
        let hdr = PacketHeader::decode(&mut r)?;
        let pkt = match hdr.packet_id {
            ID_LEVEL_EVENT => Self::LevelEvent(LevelEventPacket {
                event_type: r.read_var_i32()?,
                position: [r.read_f32_le()?, r.read_f32_le()?, r.read_f32_le()?],
                event_data: r.read_var_i32()?,
            }),
            ID_MOB_EFFECT => Self::MobEffect(MobEffectPacket {
                entity_runtime_id: r.read_var_u64()?,
                operation: r.read_u8()?,
                effect_type: r.read_var_i32()?,
                amplifier: r.read_var_i32()?,
                particles: r.read_bool()?,
                duration: r.read_var_i32()?,
                tick: r.read_var_u64()?,
            }),
            ID_RESPAWN => Self::Respawn(RespawnPacket {
                position: [r.read_f32_le()?, r.read_f32_le()?, r.read_f32_le()?],
                state: r.read_u8()?,
                entity_runtime_id: r.read_var_u64()?,
            }),
            ID_BOSS_EVENT => {
                let boss_entity_unique_id = r.read_var_i64()?;
                let event_type = r.read_var_u32()?;
                let mut title = String::new();
                let mut health_percentage = 1.0;
                let mut color = 0;
                let mut overlay = 0;
                match event_type {
                    0 => {
                        title = r.read_string(4096)?;
                        let _filtered = r.read_string(4096)?;
                        health_percentage = r.read_f32_le()?;
                        let _darken = r.read_u16_le()?;
                        color = r.read_var_u32()?;
                        overlay = r.read_var_u32()?;
                    }
                    4 => health_percentage = r.read_f32_le()?,
                    5 => {
                        title = r.read_string(4096)?;
                        let _filtered = r.read_string(4096)?;
                    }
                    _ => {}
                }
                Self::BossEvent(BossEventPacket {
                    boss_entity_unique_id,
                    event_type,
                    title,
                    health_percentage,
                    color,
                    overlay,
                })
            }
            ID_SET_TITLE => {
                let action_type = r.read_var_i32()?;
                let text = r.read_string(4096)?;
                let fade_in_duration = r.read_var_i32()?;
                let remain_duration = r.read_var_i32()?;
                let fade_out_duration = r.read_var_i32()?;
                let xuid = r.read_string(256)?;
                let platform_online_id = r.read_string(256)?;
                let _filtered = r.read_string(4096)?;
                Self::SetTitle(SetTitlePacket {
                    action_type,
                    text,
                    fade_in_duration,
                    remain_duration,
                    fade_out_duration,
                    xuid,
                    platform_online_id,
                })
            }
            ID_MODAL_FORM_REQUEST => Self::ModalFormRequest(ModalFormRequestPacket {
                form_id: r.read_var_u32()?,
                form_data: r.read_string(32 * 1024)?,
            }),
            ID_MODAL_FORM_RESPONSE => {
                let form_id = r.read_var_u32()?;
                let response_data = if r.read_bool()? {
                    Some(r.read_string(32 * 1024)?)
                } else {
                    None
                };
                let cancel_reason = if r.read_bool()? {
                    Some(r.read_u8()?)
                } else {
                    None
                };
                Self::ModalFormResponse(ModalFormResponsePacket {
                    form_id,
                    response_data,
                    cancel_reason,
                })
            }
            ID_REMOVE_OBJECTIVE => Self::RemoveObjective(RemoveObjectivePacket {
                objective_name: r.read_string(256)?,
            }),
            ID_SET_DISPLAY_OBJECTIVE => Self::SetDisplayObjective(SetDisplayObjectivePacket {
                display_slot: r.read_string(64)?,
                objective_name: r.read_string(256)?,
                display_name: r.read_string(256)?,
                criteria_name: r.read_string(64)?,
                sort_order: r.read_var_i32()?,
            }),
            ID_SET_SCORE => {
                let action_type = r.read_u8()?;
                let count = r.read_var_u32()? as usize;
                if count > 64 {
                    return Err(ProtoError::CapacityExceeded {
                        needed: count,
                        max: 64,
                    });
                }
                let mut entries = Vec::with_capacity(count);
                for _ in 0..count {
                    let entry_id = r.read_var_i64()?;
                    let objective_name = r.read_string(256)?;
                    let score = r.read_u32_le()? as i32;
                    let display_name = if action_type == 0 {
                        let _id_type = r.read_u8()?;
                        r.read_string(256)?
                    } else {
                        String::new()
                    };
                    entries.push(ScoreEntry {
                        entry_id,
                        objective_name,
                        score,
                        display_name,
                    });
                }
                Self::SetScore(SetScorePacket {
                    action_type,
                    entries,
                })
            }
            ID_AVAILABLE_COMMANDS => {
                let ev_len = r.read_var_u32()?.min(4096);
                let mut enum_values = Vec::with_capacity(ev_len as usize);
                for _ in 0..ev_len {
                    enum_values.push(r.read_string(256)?);
                }
                let sub_len = r.read_var_u32()?.min(4096);
                for _ in 0..sub_len {
                    let _ = r.read_string(256)?;
                }
                let pf_len = r.read_var_u32()?.min(4096);
                for _ in 0..pf_len {
                    let _ = r.read_string(256)?;
                }
                let enum_data_len = r.read_var_u32()?.min(1024);
                let mut enum_data = Vec::with_capacity(enum_data_len as usize);
                for _ in 0..enum_data_len {
                    let name = r.read_string(256)?;
                    let vals = r.read_var_u32()?.min(1024);
                    let mut value_indices = Vec::with_capacity(vals as usize);
                    for _ in 0..vals {
                        value_indices.push(r.read_u32_le()?);
                    }
                    enum_data.push(CommandEnumData {
                        name,
                        value_indices,
                    });
                }
                let chained_len = r.read_var_u32()?.min(1024);
                for _ in 0..chained_len {
                    let _ = r.read_string(256)?;
                    let vals = r.read_var_u32()?.min(1024);
                    for _ in 0..vals {
                        let _ = r.read_var_u32()?;
                        let _ = r.read_var_u32()?;
                    }
                }
                let cmd_len = r.read_var_u32()?.min(1024);
                let mut commands = Vec::with_capacity(cmd_len as usize);
                for _ in 0..cmd_len {
                    let name = r.read_string(128)?;
                    let description = r.read_string(512)?;
                    let _flags = r.read_u16_le()?;
                    let permission_level = r.read_string(64)?;
                    let _alias = r.read_u32_le()?;
                    let chained_idx = r.read_var_u32()?.min(256);
                    for _ in 0..chained_idx {
                        let _ = r.read_u32_le()?;
                    }
                    let overload_len = r.read_var_u32()?.min(64);
                    let mut overloads = Vec::with_capacity(overload_len as usize);
                    for _ in 0..overload_len {
                        let _chaining = r.read_bool()?;
                        let param_len = r.read_var_u32()?.min(64);
                        let mut params = Vec::with_capacity(param_len as usize);
                        for _ in 0..param_len {
                            let pname = r.read_string(128)?;
                            let parse_symbol = r.read_u32_le()?;
                            let is_optional = r.read_bool()?;
                            let _ = r.read_u8()?;
                            params.push(CommandParam {
                                name: pname,
                                parse_symbol,
                                is_optional,
                            });
                        }
                        overloads.push(params);
                    }
                    commands.push(AvailableCommandEntry {
                        name,
                        description,
                        permission_level,
                        overloads,
                    });
                }
                Self::AvailableCommands(AvailableCommandsPacket {
                    enum_values,
                    enum_data,
                    commands,
                })
            }
            ID_PLAY_SOUND => {
                let sound_name = r.read_string(256)?;
                let x = (r.read_var_i32()? as f32) / 8.0;
                let y = (r.read_var_u32()? as i32 as f32) / 8.0;
                let z = (r.read_var_i32()? as f32) / 8.0;
                let volume = r.read_f32_le()?;
                let pitch = r.read_f32_le()?;
                Self::PlaySound(PlaySoundPacket {
                    sound_name,
                    position: [x, y, z],
                    volume,
                    pitch,
                })
            }
            ID_SPAWN_PARTICLE_EFFECT => {
                let dimension_id = r.read_u8()?;
                let _actor_id = r.read_var_i64()?;
                let position = [r.read_f32_le()?, r.read_f32_le()?, r.read_f32_le()?];
                let effect_name = r.read_string(256)?;
                if r.remaining() > 0 && r.read_bool().unwrap_or(false) {
                    let _ = r.read_string(4096);
                }
                Self::SpawnParticleEffect(SpawnParticleEffectPacket {
                    dimension_id,
                    position,
                    effect_name,
                })
            }
            other => {
                return Err(ProtoError::InvalidPacket(format!(
                    "unregistered UI packet id 0x{:03x}",
                    other
                )))
            }
        };
        Ok(pkt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_weather_effect_form_and_scoreboard_packets_roundtrip() {
        let samples = vec![
            UiPacket::LevelEvent(LevelEventPacket {
                event_type: 3001,
                position: [0.0, 0.0, 0.0],
                event_data: 65535,
            }),
            UiPacket::MobEffect(MobEffectPacket {
                entity_runtime_id: 1,
                operation: 1,
                effect_type: 1,
                amplifier: 2,
                particles: true,
                duration: 600,
                tick: 42,
            }),
            UiPacket::Respawn(RespawnPacket {
                position: [0.0, 6.5, 0.0],
                state: 1,
                entity_runtime_id: 1,
            }),
            UiPacket::BossEvent(BossEventPacket {
                boss_entity_unique_id: 99,
                event_type: 0,
                title: "BEDRUST CORE".to_string(),
                health_percentage: 0.75,
                color: 5,
                overlay: 0,
            }),
            UiPacket::SetTitle(SetTitlePacket {
                action_type: 2,
                text: "Welcome".to_string(),
                fade_in_duration: 10,
                remain_duration: 70,
                fade_out_duration: 20,
                xuid: String::new(),
                platform_online_id: String::new(),
            }),
            UiPacket::ModalFormRequest(ModalFormRequestPacket {
                form_id: 7,
                form_data: "{\"type\":\"form\",\"title\":\"Menu\"}".to_string(),
            }),
            UiPacket::ModalFormResponse(ModalFormResponsePacket {
                form_id: 7,
                response_data: Some("0".to_string()),
                cancel_reason: None,
            }),
            UiPacket::SetDisplayObjective(SetDisplayObjectivePacket {
                display_slot: "sidebar".to_string(),
                objective_name: "hud".to_string(),
                display_name: "BEDRUST".to_string(),
                criteria_name: "dummy".to_string(),
                sort_order: 0,
            }),
            UiPacket::SetScore(SetScorePacket {
                action_type: 0,
                entries: vec![ScoreEntry {
                    entry_id: 1,
                    objective_name: "hud".to_string(),
                    score: 1,
                    display_name: "Online: 1".to_string(),
                }],
            }),
            UiPacket::RemoveObjective(RemoveObjectivePacket {
                objective_name: "hud".to_string(),
            }),
        ];

        for pkt in samples {
            let bytes = pkt.encode().expect("encode failed");
            let decoded = UiPacket::decode(&bytes).expect("decode failed");
            assert_eq!(pkt, decoded);
        }
    }
}
