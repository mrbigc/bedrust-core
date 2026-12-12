use std::collections::HashSet;

/// Hierarchical permission set supporting exact nodes (`bedrust.cmd.list`),
/// prefix wildcards (`bedrust.cmd.*`), and superuser wildcard (`*`).
#[derive(Debug, Clone, Default)]
pub struct PermissionSet {
    nodes: HashSet<String>,
}

impl PermissionSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn operator() -> Self {
        let mut set = Self::new();
        set.grant("*");
        set
    }

    pub fn default_player() -> Self {
        let mut set = Self::new();
        set.grant("bedrust.cmd.help");
        set.grant("bedrust.cmd.list");
        set
    }

    pub fn grant(&mut self, node: impl Into<String>) {
        self.nodes.insert(node.into());
    }

    pub fn revoke(&mut self, node: &str) -> bool {
        self.nodes.remove(node)
    }

    pub fn has(&self, required: &str) -> bool {
        if self.nodes.contains("*") || self.nodes.contains(required) {
            return true;
        }
        // Check prefix wildcards like "bedrust.cmd.*" for "bedrust.cmd.tp"
        let mut prefix = required;
        while let Some(dot) = prefix.rfind('.') {
            prefix = &prefix[..dot];
            let wildcard = format!("{}.*", prefix);
            if self.nodes.contains(&wildcard) {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_exact_prefix_wildcard_and_operator_permissions() {
        let mut p = PermissionSet::default_player();
        assert!(p.has("bedrust.cmd.help"));
        assert!(!p.has("bedrust.cmd.stop"));

        p.grant("bedrust-core.admin.*");
        assert!(p.has("bedrust-core.admin.ban"));
        assert!(p.has("bedrust-core.admin.kick.all"));
        assert!(!p.has("bedrust.cmd.stop"));

        let op = PermissionSet::operator();
        assert!(op.has("bedrust.cmd.stop"));
    }
}
