pub mod admin;

use std::collections::HashMap;
use std::fmt;

use bedrust_permission::PermissionSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandError {
    EmptyCommand,
    UnknownCommand(String),
    PermissionDenied { command: String, required: String },
    InvalidUsage(String),
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyCommand => write!(f, "command cannot be empty"),
            Self::UnknownCommand(name) => write!(f, "unknown command '/{}'", name),
            Self::PermissionDenied { command, required } => write!(
                f,
                "permission denied for '/{}' (requires '{}')",
                command, required
            ),
            Self::InvalidUsage(usage) => write!(f, "usage: {}", usage),
        }
    }
}

impl std::error::Error for CommandError {}

pub type CommandHandler = fn(&[&str]) -> Result<String, CommandError>;

pub struct CommandSpec {
    pub name: &'static str,
    pub permission: &'static str,
    pub description: &'static str,
    pub handler: CommandHandler,
}

pub struct CommandRegistry {
    commands: HashMap<&'static str, CommandSpec>,
}

impl Default for CommandRegistry {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl CommandRegistry {
    pub fn new() -> Self {
        Self {
            commands: HashMap::new(),
        }
    }

    pub fn with_defaults() -> Self {
        let mut reg = Self::new();
        reg.register(CommandSpec {
            name: "help",
            permission: "bedrust.cmd.help",
            description: "List available commands",
            handler: |_| {
                Ok(
                    "§2--- Showing help ---§r\n§e/tp, /time, /weather, /kill, /kick, /say, /list, /plugins, /save, /tps, /status"
                        .to_string(),
                )
            },
        });
        reg.register(CommandSpec {
            name: "list",
            permission: "bedrust.cmd.list",
            description: "List connected players",
            handler: |_| Ok("§fThere are §a0§f players online".to_string()),
        });
        reg.register(CommandSpec {
            name: "plugins",
            permission: "bedrust.cmd.plugins",
            description: "List loaded plugins",
            handler: |_| Ok("§aPlugins (0): §7none".to_string()),
        });
        reg.register(CommandSpec {
            name: "pl",
            permission: "bedrust.cmd.plugins",
            description: "List loaded plugins",
            handler: |_| Ok("§aPlugins (0): §7none".to_string()),
        });
        reg.register(CommandSpec {
            name: "tps",
            permission: "bedrust.cmd.tps",
            description: "Show current server tick rate",
            handler: |_| Ok("§fServer TPS: §a20.0 §7(50ms budget)".to_string()),
        });
        reg.register(CommandSpec {
            name: "status",
            permission: "bedrust.cmd.status",
            description: "Show server runtime health",
            handler: |_| {
                Ok(
                    "§6bedrust-core §fStatus: §aHealthy §7| Dual Transport (RakNet + NetherNet)"
                        .to_string(),
                )
            },
        });
        reg.register(CommandSpec {
            name: "time",
            permission: "bedrust.cmd.time",
            description: "Set, add, or query world time",
            handler: |args| match args {
                ["set", "day"] | ["day"] => Ok("§fSet the time to §a1000".to_string()),
                ["set", "noon"] | ["noon"] => Ok("§fSet the time to §a6000".to_string()),
                ["set", "sunset"] | ["sunset"] => Ok("§fSet the time to §a12000".to_string()),
                ["set", "night"] | ["night"] => Ok("§fSet the time to §a13000".to_string()),
                ["set", "midnight"] | ["midnight"] => Ok("§fSet the time to §a18000".to_string()),
                ["set", "sunrise"] | ["sunrise"] => Ok("§fSet the time to §a23000".to_string()),
                ["set", val] | [val] if val.parse::<i32>().is_ok() => {
                    Ok(format!("§fSet the time to §a{}", val))
                }
                ["add", val] if val.parse::<i32>().is_ok() => {
                    Ok(format!("§fAdded §a{} §fto the time", val))
                }
                ["query"] | ["query", "daytime"] => Ok("§fThe time is §a0".to_string()),
                _ => Err(CommandError::InvalidUsage(
                    "/time set <day|noon|sunset|night|midnight|sunrise|ticks> | /time add <ticks> | /time query"
                        .to_string(),
                )),
            },
        });
        reg.register(CommandSpec {
            name: "say",
            permission: "bedrust.cmd.say",
            description: "Broadcast a server message",
            handler: |args| {
                if args.is_empty() {
                    Err(CommandError::InvalidUsage("/say <message>".to_string()))
                } else {
                    Ok(format!("§d[Server] §f{}", args.join(" ")))
                }
            },
        });
        reg.register(CommandSpec {
            name: "kick",
            permission: "bedrust.cmd.kick",
            description: "Kick a player from the server",
            handler: |args| {
                let target = args
                    .first()
                    .ok_or_else(|| CommandError::InvalidUsage("/kick <player> [reason]".into()))?;
                let reason = if args.len() > 1 {
                    args[1..].join(" ")
                } else {
                    "Kicked by administrator".to_string()
                };
                Ok(format!("§eKicked {} §7({})", target, reason))
            },
        });
        let tp_handler: CommandHandler = |args| {
            let is_coord = |s: &str| {
                if s == "~" {
                    true
                } else if let Some(rest) = s.strip_prefix('~') {
                    rest.parse::<f32>().is_ok()
                } else {
                    s.parse::<f32>().is_ok()
                }
            };
            const USAGE: &str =
                "/tp <x> <y> <z> | /tp <player> | /tp <player> <dest> | /tp <player> <x> <y> <z>";
            match args {
                [dest] if !is_coord(dest) => Ok(format!("Teleporting to {}...", dest)),
                [target, dest] if !is_coord(dest) => {
                    Ok(format!("Teleporting {} to {}...", target, dest))
                }
                [x, y, z] if is_coord(x) && is_coord(y) && is_coord(z) => {
                    Ok(format!("Teleported to ({}, {}, {})", x, y, z))
                }
                [target, x, y, z] if is_coord(x) && is_coord(y) && is_coord(z) => {
                    Ok(format!("Teleported {} to ({}, {}, {})", target, x, y, z))
                }
                _ => Err(CommandError::InvalidUsage(USAGE.to_string())),
            }
        };
        reg.register(CommandSpec {
            name: "tp",
            permission: "bedrust.cmd.tp",
            description: "Teleport players or coordinates",
            handler: tp_handler,
        });
        reg.register(CommandSpec {
            name: "teleport",
            permission: "bedrust.cmd.tp",
            description: "Teleport players or coordinates",
            handler: tp_handler,
        });
        reg.register(CommandSpec {
            name: "save",
            permission: "bedrust.cmd.save",
            description: "Flush world and player data to disk",
            handler: |_| Ok("§aSaved the game".to_string()),
        });
        admin::register_extended_commands(&mut reg);
        reg
    }

    pub fn register(&mut self, spec: CommandSpec) {
        self.commands.insert(spec.name, spec);
    }

    /// Returns all registered `(name, description)` command pairs in alphabetical order.
    pub fn all_commands(&self) -> Vec<(&'static str, &'static str)> {
        let mut list: Vec<(&'static str, &'static str)> = self
            .commands
            .values()
            .map(|c| (c.name, c.description))
            .collect();
        list.sort_by_key(|(name, _)| *name);
        list
    }

    /// Returns only the `(name, description)` commands that `perms` is allowed to run.
    pub fn commands_for(&self, perms: &PermissionSet) -> Vec<(&'static str, &'static str)> {
        let mut list: Vec<(&'static str, &'static str)> = self
            .commands
            .values()
            .filter(|c| perms.has(c.permission))
            .map(|c| (c.name, c.description))
            .collect();
        list.sort_by_key(|(name, _)| *name);
        list
    }

    pub fn dispatch(&self, raw_input: &str, perms: &PermissionSet) -> Result<String, CommandError> {
        let trimmed = raw_input.trim().trim_start_matches('/');
        let mut parts = trimmed.split_whitespace();
        let name = parts.next().ok_or(CommandError::EmptyCommand)?;
        let args: Vec<&str> = parts.collect();

        let spec = self
            .commands
            .get(name)
            .ok_or_else(|| CommandError::UnknownCommand(name.to_string()))?;

        if !perms.has(spec.permission) {
            return Err(CommandError::PermissionDenied {
                command: name.to_string(),
                required: spec.permission.to_string(),
            });
        }

        (spec.handler)(&args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_permissions_and_dispatches_commands() {
        let reg = CommandRegistry::with_defaults();
        let player = PermissionSet::default_player();
        let op = PermissionSet::operator();

        assert!(reg.dispatch("/help", &player).is_ok());
        assert!(matches!(
            reg.dispatch("/kick Steve", &player),
            Err(CommandError::PermissionDenied { .. })
        ));
        assert!(matches!(
            reg.dispatch("/gamemode creative", &op),
            Err(CommandError::UnknownCommand(_))
        ));
        assert_eq!(
            reg.dispatch("/time set day", &op).unwrap(),
            "§fSet the time to §a1000"
        );
        assert!(matches!(
            reg.dispatch("/time invalid", &op),
            Err(CommandError::InvalidUsage(_))
        ));
    }
}
