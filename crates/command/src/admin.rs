use crate::{CommandError, CommandRegistry, CommandSpec};

/// Registers extended live gameplay commands.
pub fn register_extended_commands(reg: &mut CommandRegistry) {
    reg.register(CommandSpec {
        name: "weather",
        permission: "bedrust.cmd.weather",
        description: "Change world weather (clear, rain, thunder)",
        handler: |args| match args {
            ["clear"] => Ok("§fChanging to §bclear §fweather".to_string()),
            ["rain"] => Ok("§fChanging to §brainy §fweather".to_string()),
            ["thunder"] => Ok("§fChanging to §bthunder §fweather".to_string()),
            _ => Err(CommandError::InvalidUsage(
                "/weather <clear|rain|thunder>".to_string(),
            )),
        },
    });
    reg.register(CommandSpec {
        name: "kill",
        permission: "bedrust.cmd.kill",
        description: "Eliminate a player",
        handler: |args| match args {
            [] => Ok("§fKilled self".to_string()),
            [target] => Ok(format!("§fKilled §e{}", target)),
            _ => Err(CommandError::InvalidUsage("/kill [target]".to_string())),
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use bedrust_permission::PermissionSet;

    #[test]
    fn dispatches_extended_admin_commands() {
        let mut reg = CommandRegistry::new();
        register_extended_commands(&mut reg);
        let op = PermissionSet::operator();

        assert!(reg.dispatch("/weather rain", &op).is_ok());
        assert!(reg.dispatch("/kill", &op).is_ok());
        assert!(reg.dispatch("/kill Steve", &op).is_ok());
        assert!(reg.dispatch("/weather hail", &op).is_err());
    }
}
