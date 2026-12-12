pub mod connected;
pub mod offline;
pub mod reliability;

/// Standard RakNet offline message magic bytes (16 bytes).
pub const RAKNET_MAGIC: [u8; 16] = [
    0x00, 0xff, 0xff, 0x00, 0xfe, 0xfe, 0xfe, 0xfe, 0xfd, 0xfd, 0xfd, 0xfd, 0x12, 0x34, 0x56, 0x78,
];

/// Current Minecraft Bedrock RakNet protocol version.
pub const RAKNET_PROTOCOL_VERSION: u8 = 11;
