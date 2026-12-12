use crate::packets::ItemRegistryEntry;

const VANILLA_ITEMS: &[(&str, i16, bool, i32)] = include!("vanilla_items_data.inc");

/// Returns the canonical Bedrock `1.26.70` (`v2259`) vanilla item registry table
/// required for `ItemRegistryPacket` (`0xA2`).
pub fn vanilla_item_registry_entries() -> Vec<ItemRegistryEntry> {
    VANILLA_ITEMS
        .iter()
        .map(
            |&(name, runtime_id, component_based, version)| ItemRegistryEntry {
                name: name.to_string(),
                runtime_id,
                component_based,
                version,
            },
        )
        .collect()
}
