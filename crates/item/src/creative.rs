use std::fmt;

/// Hard upper bound on creative groups to prevent unbounded memory growth.
pub const MAX_CREATIVE_GROUPS: usize = 512;

/// Hard upper bound on creative catalog entries.
pub const MAX_CREATIVE_ITEMS: usize = 4096;

/// Domain errors returned when mutating a [`CreativeCatalog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreativeCatalogError {
    GroupCapacityExceeded {
        max: usize,
    },
    ItemCapacityExceeded {
        max: usize,
    },
    InvalidGroupIndex {
        group_index: u32,
        group_count: usize,
    },
    InvalidItemId,
}

impl fmt::Display for CreativeCatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GroupCapacityExceeded { max } => {
                write!(f, "creative group capacity exceeded (max {max})")
            }
            Self::ItemCapacityExceeded { max } => {
                write!(f, "creative item capacity exceeded (max {max})")
            }
            Self::InvalidGroupIndex {
                group_index,
                group_count,
            } => write!(
                f,
                "invalid creative group index {group_index} (catalog has {group_count} groups)"
            ),
            Self::InvalidItemId => write!(f, "creative item id must be non-zero"),
        }
    }
}

impl std::error::Error for CreativeCatalogError {}

/// Bedrock 1.26.70 (`v2259`) Creative inventory tab category (`CreativeItemCategory`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CreativeCategory {
    Construction = 1,
    Nature = 2,
    Equipment = 3,
    Items = 4,
    ItemCommandOnly = 5,
    Undefined = 6,
}

/// Optional group icon descriptor rendered on collapsible Creative groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreativeIcon {
    pub network_id: i32,
    pub block_runtime_id: i32,
}

impl CreativeIcon {
    /// Empty (air) icon used by anonymous ungrouped Creative entries.
    pub const fn empty() -> Self {
        Self {
            network_id: 0,
            block_runtime_id: 0,
        }
    }
}

/// A Creative inventory group header.
///
/// An empty `name` with [`CreativeIcon::empty()`] represents an anonymous group whose
/// items appear directly in the tab without a collapsible folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreativeGroup {
    pub category: CreativeCategory,
    pub name: String,
    pub icon: CreativeIcon,
}

impl CreativeGroup {
    /// Creates an anonymous group under `category`.
    pub fn anonymous(category: CreativeCategory) -> Self {
        Self {
            category,
            name: String::new(),
            icon: CreativeIcon::empty(),
        }
    }
}

/// A single item entry in the server's Creative inventory catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreativeItem {
    /// 1-based network identifier sent in `CreativeContentPacket` and echoed back in
    /// `ItemStackRequestAction::CraftCreative`.
    pub creative_net_id: u32,
    /// Server item/block runtime ID (`BLOCK_GRASS`, `BLOCK_DIRT`, `BLOCK_BEDROCK`, etc.).
    pub item_id: u32,
    /// Canonical Bedrock FNV-1a 32-bit block-state hash, or `0` for non-block items.
    pub block_runtime_id: i32,
    /// 0-based index into [`CreativeCatalog::groups`].
    pub group_index: u32,
}

/// Bounded authoritative catalog of groups and items exposed in Creative mode.
#[derive(Debug, Clone, Default)]
pub struct CreativeCatalog {
    groups: Vec<CreativeGroup>,
    items: Vec<CreativeItem>,
}

impl CreativeCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a Creative group and returns its 0-based group index.
    pub fn add_group(&mut self, group: CreativeGroup) -> Result<u32, CreativeCatalogError> {
        if self.groups.len() >= MAX_CREATIVE_GROUPS {
            return Err(CreativeCatalogError::GroupCapacityExceeded {
                max: MAX_CREATIVE_GROUPS,
            });
        }
        let idx = self.groups.len() as u32;
        self.groups.push(group);
        Ok(idx)
    }

    /// Registers a Creative item under `group_index` and returns its 1-based `creative_net_id`.
    pub fn add_item(
        &mut self,
        item_id: u32,
        block_runtime_id: i32,
        group_index: u32,
    ) -> Result<u32, CreativeCatalogError> {
        if item_id == 0 {
            return Err(CreativeCatalogError::InvalidItemId);
        }
        if (group_index as usize) >= self.groups.len() {
            return Err(CreativeCatalogError::InvalidGroupIndex {
                group_index,
                group_count: self.groups.len(),
            });
        }
        if self.items.len() >= MAX_CREATIVE_ITEMS {
            return Err(CreativeCatalogError::ItemCapacityExceeded {
                max: MAX_CREATIVE_ITEMS,
            });
        }
        let creative_net_id = (self.items.len() as u32).saturating_add(1);
        self.items.push(CreativeItem {
            creative_net_id,
            item_id,
            block_runtime_id,
            group_index,
        });
        Ok(creative_net_id)
    }

    /// Looks up a Creative item by its 1-based `creative_net_id` in `O(1)`.
    pub fn lookup(&self, creative_net_id: u32) -> Option<&CreativeItem> {
        let idx = creative_net_id.checked_sub(1)? as usize;
        self.items.get(idx)
    }

    pub fn groups(&self) -> &[CreativeGroup] {
        &self.groups
    }

    pub fn items(&self) -> &[CreativeItem] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_groups_and_items_with_one_based_ids() {
        let mut catalog = CreativeCatalog::new();
        let nature = catalog
            .add_group(CreativeGroup::anonymous(CreativeCategory::Nature))
            .expect("nature group");

        let grass_id = catalog.add_item(2, 111, nature).expect("grass");
        let dirt_id = catalog.add_item(3, 222, nature).expect("dirt");
        let bedrock_id = catalog.add_item(7, 333, nature).expect("bedrock");

        assert_eq!((grass_id, dirt_id, bedrock_id), (1, 2, 3));
        assert_eq!(catalog.len(), 3);
        assert_eq!(catalog.lookup(0), None);
        assert_eq!(catalog.lookup(1).map(|i| i.item_id), Some(2));
        assert_eq!(catalog.lookup(2).map(|i| i.item_id), Some(3));
        assert_eq!(catalog.lookup(3).map(|i| i.item_id), Some(7));
        assert_eq!(catalog.lookup(4), None);
    }

    #[test]
    fn rejects_invalid_item_id_and_out_of_range_group() {
        let mut catalog = CreativeCatalog::new();
        assert_eq!(
            catalog.add_item(0, 0, 0),
            Err(CreativeCatalogError::InvalidItemId)
        );
        assert_eq!(
            catalog.add_item(2, 111, 0),
            Err(CreativeCatalogError::InvalidGroupIndex {
                group_index: 0,
                group_count: 0,
            })
        );
    }
}
