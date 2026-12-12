use std::fmt;
use std::net::SocketAddr;

/// Minimum allowed RakNet MTU size (RFC 791 minimum IPv4 datagram).
pub const MIN_MTU_SIZE: u16 = 576;
/// Maximum allowed RakNet MTU size.
pub const MAX_MTU_SIZE: u16 = 1492;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    InvalidBindAddress(String),
    EmptyField(&'static str),
    MtuOutOfRange { value: u16, min: u16, max: u16 },
    ZeroValue(&'static str),
    ParseError { line: usize, message: String },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::InvalidBindAddress(addr) => write!(f, "invalid bind_address: '{}'", addr),
            ConfigError::EmptyField(field) => write!(f, "field '{}' must not be empty", field),
            ConfigError::MtuOutOfRange { value, min, max } => {
                write!(f, "max_mtu_size {} out of range [{}..={}]", value, min, max)
            }
            ConfigError::ZeroValue(field) => write!(f, "field '{}' must be greater than 0", field),
            ConfigError::ParseError { line, message } => {
                write!(f, "config parse error on line {}: {}", line, message)
            }
        }
    }
}

impl std::error::Error for ConfigError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportMode {
    RakNet,
    NetherNet,
    Dual,
}

impl TransportMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "raknet" => Some(Self::RakNet),
            "nethernet" => Some(Self::NetherNet),
            "dual" => Some(Self::Dual),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::RakNet => "raknet",
            Self::NetherNet => "nethernet",
            Self::Dual => "dual",
        }
    }
}

/// Server configuration for bedrust-core.
/// All protocol and version metadata is configurable and never hardcoded in transport logic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    pub bind_address: String,
    pub transport_mode: TransportMode,
    pub server_name: String,
    pub world_name: String,
    pub protocol_version: u32,
    pub game_version: String,
    pub max_players: u32,
    pub gamemode: String,
    pub gamemode_numeric: u8,
    pub max_mtu_size: u16,
    pub max_packet_queue_size: usize,
    pub connection_timeout_secs: u64,
    pub server_guid: u64,
    pub online_mode: bool,
    pub keep_inventory: bool,
    pub verbose: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind_address: "0.0.0.0:19132".to_string(),
            transport_mode: TransportMode::Dual,
            server_name: "bedrust-core Server".to_string(),
            world_name: "bedrust-core World".to_string(),
            protocol_version: 2259,
            game_version: "1.26.70".to_string(),
            max_players: 20,
            gamemode: "Survival".to_string(),
            gamemode_numeric: 1,
            max_mtu_size: 1400,
            max_packet_queue_size: 4096,
            connection_timeout_secs: 10,
            server_guid: 0x5255_5348_4D43_0001,
            online_mode: false,
            keep_inventory: false,
            verbose: false,
        }
    }
}

impl ServerConfig {
    pub fn validate(&self) -> Result<SocketAddr, ConfigError> {
        let addr: SocketAddr = self
            .bind_address
            .parse()
            .map_err(|_| ConfigError::InvalidBindAddress(self.bind_address.clone()))?;

        if self.server_name.trim().is_empty() {
            return Err(ConfigError::EmptyField("server_name"));
        }
        if self.world_name.trim().is_empty() {
            return Err(ConfigError::EmptyField("world_name"));
        }
        if self.game_version.trim().is_empty() {
            return Err(ConfigError::EmptyField("game_version"));
        }
        if self.gamemode.trim().is_empty() {
            return Err(ConfigError::EmptyField("gamemode"));
        }
        if self.protocol_version == 0 {
            return Err(ConfigError::ZeroValue("protocol_version"));
        }
        if self.max_players == 0 {
            return Err(ConfigError::ZeroValue("max_players"));
        }
        if self.max_mtu_size < MIN_MTU_SIZE || self.max_mtu_size > MAX_MTU_SIZE {
            return Err(ConfigError::MtuOutOfRange {
                value: self.max_mtu_size,
                min: MIN_MTU_SIZE,
                max: MAX_MTU_SIZE,
            });
        }
        if self.max_packet_queue_size == 0 {
            return Err(ConfigError::ZeroValue("max_packet_queue_size"));
        }
        if self.connection_timeout_secs == 0 {
            return Err(ConfigError::ZeroValue("connection_timeout_secs"));
        }

        Ok(addr)
    }

    pub fn from_kv_str(input: &str) -> Result<Self, ConfigError> {
        let mut cfg = Self::default();
        for (idx, raw_line) in input.lines().enumerate() {
            let line_num = idx + 1;
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, val) = line
                .split_once('=')
                .ok_or_else(|| ConfigError::ParseError {
                    line: line_num,
                    message: "expected 'key=value'".to_string(),
                })?;
            let key = key.trim();
            let val = val.trim();
            match key {
                "server-port" => {
                    let port: u16 = val.parse().map_err(|_| ConfigError::ParseError {
                        line: line_num,
                        message: format!("invalid server-port '{}' (expected 1..=65535)", val),
                    })?;
                    if port == 0 {
                        return Err(ConfigError::ParseError {
                            line: line_num,
                            message: "server-port must be between 1 and 65535".to_string(),
                        });
                    }
                    cfg.bind_address = format!("0.0.0.0:{}", port);
                }
                "bind_address" => cfg.bind_address = val.to_string(),
                "transport-mode" | "transport_mode" => {
                    cfg.transport_mode =
                        TransportMode::parse(val).ok_or_else(|| ConfigError::ParseError {
                            line: line_num,
                            message: format!(
                                "invalid transport-mode '{}' (expected dual|nethernet|raknet)",
                                val
                            ),
                        })?;
                }
                "server-name" | "server_name" => cfg.server_name = val.to_string(),
                "world-name" | "world_name" => cfg.world_name = val.to_string(),
                "protocol_version" => {
                    cfg.protocol_version = val.parse().map_err(|_| ConfigError::ParseError {
                        line: line_num,
                        message: format!("invalid u32 for protocol_version: '{}'", val),
                    })?;
                }
                "game_version" => cfg.game_version = val.to_string(),
                "max-players" | "max_players" => {
                    cfg.max_players = val.parse().map_err(|_| ConfigError::ParseError {
                        line: line_num,
                        message: format!("invalid u32 for max-players: '{}'", val),
                    })?;
                }
                "gamemode" => {
                    cfg.gamemode = val.to_string();
                    cfg.gamemode_numeric = match val.to_ascii_lowercase().as_str() {
                        "creative" => 1,
                        "adventure" => 2,
                        _ => 0,
                    };
                }
                "gamemode_numeric" => {
                    cfg.gamemode_numeric = val.parse().map_err(|_| ConfigError::ParseError {
                        line: line_num,
                        message: format!("invalid u8 for gamemode_numeric: '{}'", val),
                    })?;
                }
                "max_mtu_size" => {
                    cfg.max_mtu_size = val.parse().map_err(|_| ConfigError::ParseError {
                        line: line_num,
                        message: format!("invalid u16 for max_mtu_size: '{}'", val),
                    })?;
                }
                "max_packet_queue_size" => {
                    cfg.max_packet_queue_size =
                        val.parse().map_err(|_| ConfigError::ParseError {
                            line: line_num,
                            message: format!("invalid usize for max_packet_queue_size: '{}'", val),
                        })?;
                }
                "connection_timeout_secs" => {
                    cfg.connection_timeout_secs =
                        val.parse().map_err(|_| ConfigError::ParseError {
                            line: line_num,
                            message: format!("invalid u64 for connection_timeout_secs: '{}'", val),
                        })?;
                }
                "server_guid" => {
                    cfg.server_guid = val.parse().map_err(|_| ConfigError::ParseError {
                        line: line_num,
                        message: format!("invalid u64 for server_guid: '{}'", val),
                    })?;
                }
                "online-mode" | "online_mode" => {
                    cfg.online_mode = val.parse().map_err(|_| ConfigError::ParseError {
                        line: line_num,
                        message: format!(
                            "invalid boolean for online-mode '{}' (expected true|false)",
                            val
                        ),
                    })?;
                }
                "keep-inventory" | "keep_inventory" => {
                    cfg.keep_inventory = val.parse().map_err(|_| ConfigError::ParseError {
                        line: line_num,
                        message: format!(
                            "invalid boolean for keep-inventory '{}' (expected true|false)",
                            val
                        ),
                    })?;
                }
                "verbose" | "debug-log" | "debug_log" => {
                    cfg.verbose = val.parse().map_err(|_| ConfigError::ParseError {
                        line: line_num,
                        message: format!(
                            "invalid boolean for verbose '{}' (expected true|false)",
                            val
                        ),
                    })?;
                }
                unknown => {
                    return Err(ConfigError::ParseError {
                        line: line_num,
                        message: format!("unknown config key '{}'", unknown),
                    });
                }
            }
        }
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn to_kv_str(&self) -> String {
        let port = self
            .bind_address
            .parse::<SocketAddr>()
            .map(|a| a.port())
            .unwrap_or(19132);
        format!(
            "# bedrust-core server configuration\n\n\
             # Name shown in the Minecraft Bedrock server list.\n\
             # Allowed values: Any non-empty string\n\
             server-name={}\n\n\
             # World folder and level display name.\n\
             # Allowed values: Any non-empty string\n\
             world-name={}\n\n\
             # Network port for NetherNet (TCP/WebRTC) and RakNet (UDP).\n\
             # Allowed values: 1 to 65535\n\
             server-port={}\n\n\
             # Default gamemode for players.\n\
             # Allowed values: \"survival\", \"creative\", \"adventure\"\n\
             gamemode={}\n\n\
             # Maximum number of players allowed on the server at once.\n\
             # Allowed values: Any positive integer\n\
             max-players={}\n\n\
             # Network transport mode for incoming Bedrock connections.\n\
             # Allowed values: \"dual\", \"nethernet\", \"raknet\"\n\
             transport-mode={}\n\n\
             # Require Xbox Live authentication (set false for local/offline play).\n\
             # Allowed values: true, false\n\
             online-mode={}\n\n\
             # Keep player inventory items on death.\n\
             # Allowed values: true, false\n\
             keep-inventory={}\n\n\
             # Enable verbose protocol and transport debug logs.\n\
             # Allowed values: true, false\n\
             verbose={}\n",
            self.server_name,
            self.world_name,
            port,
            self.gamemode.to_ascii_lowercase(),
            self.max_players,
            self.transport_mode.as_str(),
            self.online_mode,
            self.keep_inventory,
            self.verbose,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        let cfg = ServerConfig::default();
        let addr = cfg.validate().expect("default config must be valid");
        assert_eq!(addr.port(), 19132);
    }

    #[test]
    fn roundtrip_kv_serialization() {
        let cfg = ServerConfig {
            server_name: "Test Bedrock".to_string(),
            world_name: "Flat World".to_string(),
            bind_address: "0.0.0.0:19135".to_string(),
            gamemode: "creative".to_string(),
            gamemode_numeric: 1,
            max_players: 50,
            transport_mode: TransportMode::Dual,
            ..Default::default()
        };

        let encoded = cfg.to_kv_str();
        assert!(encoded.contains("server-port=19135"));
        assert!(!encoded.contains("bind_address"));
        let decoded = ServerConfig::from_kv_str(&encoded).expect("roundtrip parse failed");
        assert_eq!(cfg, decoded);
    }

    #[test]
    fn rejects_invalid_mtu() {
        let cfg = ServerConfig {
            max_mtu_size: 100,
            ..Default::default()
        };
        assert!(matches!(
            cfg.validate(),
            Err(ConfigError::MtuOutOfRange { value: 100, .. })
        ));
    }

    #[test]
    fn rejects_zero_queue_size() {
        let cfg = ServerConfig {
            max_packet_queue_size: 0,
            ..Default::default()
        };
        assert_eq!(
            cfg.validate(),
            Err(ConfigError::ZeroValue("max_packet_queue_size"))
        );
    }

    #[test]
    fn rejects_unknown_key() {
        let err = ServerConfig::from_kv_str("unknown_setting=123").unwrap_err();
        assert!(matches!(err, ConfigError::ParseError { line: 1, .. }));
    }
}
