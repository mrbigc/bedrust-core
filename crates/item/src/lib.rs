pub mod crafting;
pub mod creative;
pub mod enchantment;

pub use crafting::{
    CraftError, CraftingRecipe, RecipeRegistry, ITEM_COBBLESTONE, ITEM_CRAFTING_TABLE,
    ITEM_FURNACE, ITEM_OAK_LOG, ITEM_OAK_PLANKS, ITEM_STICK,
};
pub use creative::{
    CreativeCatalog, CreativeCatalogError, CreativeCategory, CreativeGroup, CreativeIcon,
    CreativeItem, MAX_CREATIVE_GROUPS, MAX_CREATIVE_ITEMS,
};
pub use enchantment::{Enchantment, EnchantmentSet, EnchantmentType};

pub type ItemRuntimeId = u32;

pub const ITEM_DIRT: ItemRuntimeId = 3;
pub const ITEM_GRASS: ItemRuntimeId = 2;
pub const ITEM_STONE: ItemRuntimeId = 1;
/// Vanilla Bedrock 1.26.70 runtime ID for `minecraft:bone_meal` (Nature non-block item).
pub const ITEM_BONE_MEAL: ItemRuntimeId = 414;

pub const INVENTORY_SIZE: usize = 36;
pub const HOTBAR_SIZE: usize = 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemStack {
    pub runtime_id: ItemRuntimeId,
    pub count: u8,
    pub max_stack: u8,
    pub metadata: u16,
}

impl ItemStack {
    pub fn new(runtime_id: ItemRuntimeId, count: u8) -> Self {
        Self {
            runtime_id,
            count: count.min(64),
            max_stack: 64,
            metadata: 0,
        }
    }

    pub fn can_stack_with(&self, other: &Self) -> bool {
        self.runtime_id == other.runtime_id && self.metadata == other.metadata
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inventory {
    slots: [Option<ItemStack>; INVENTORY_SIZE],
    held_slot: usize,
}

impl Default for Inventory {
    fn default() -> Self {
        Self::new()
    }
}

impl Inventory {
    pub fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| None),
            held_slot: 0,
        }
    }

    pub fn held_slot(&self) -> usize {
        self.held_slot
    }

    pub fn select_hotbar_slot(&mut self, slot: usize) -> bool {
        if slot < HOTBAR_SIZE {
            self.held_slot = slot;
            true
        } else {
            false
        }
    }

    pub fn held_item(&self) -> Option<&ItemStack> {
        self.slots[self.held_slot].as_ref()
    }

    pub fn get(&self, slot: usize) -> Option<&ItemStack> {
        self.slots.get(slot).and_then(|s| s.as_ref())
    }

    /// Replaces a single inventory slot (`0..36`). Returns `true` if `slot` is in bounds.
    pub fn set_slot(&mut self, slot: usize, stack: Option<ItemStack>) -> bool {
        if let Some(target) = self.slots.get_mut(slot) {
            *target = stack.filter(|s| s.count > 0 && s.runtime_id != 0);
            true
        } else {
            false
        }
    }

    /// Adds `stack` into existing matching stacks first, then empty slots.
    /// Returns any leftover items that did not fit.
    pub fn add_item(&mut self, mut stack: ItemStack) -> Option<ItemStack> {
        if stack.count == 0 {
            return None;
        }
        // Pass 1: merge into existing stacks
        for existing in self.slots.iter_mut().flatten() {
            if existing.can_stack_with(&stack) && existing.count < existing.max_stack {
                let space = existing.max_stack - existing.count;
                let transfer = space.min(stack.count);
                existing.count += transfer;
                stack.count -= transfer;
                if stack.count == 0 {
                    return None;
                }
            }
        }
        // Pass 2: place into empty slots
        for slot in &mut self.slots {
            if slot.is_none() {
                let transfer = stack.max_stack.min(stack.count);
                let mut placed = stack;
                placed.count = transfer;
                *slot = Some(placed);
                stack.count -= transfer;
                if stack.count == 0 {
                    return None;
                }
            }
        }
        Some(stack)
    }

    /// Consumes `amount` from the currently held slot; returns true if sufficient items existed.
    pub fn consume_held(&mut self, amount: u8) -> bool {
        if let Some(item) = &mut self.slots[self.held_slot] {
            if item.count >= amount {
                item.count -= amount;
                if item.count == 0 {
                    self.slots[self.held_slot] = None;
                }
                return true;
            }
        }
        false
    }

    pub fn count_item(&self, runtime_id: ItemRuntimeId) -> u32 {
        self.slots
            .iter()
            .flatten()
            .filter(|s| s.runtime_id == runtime_id)
            .map(|s| s.count as u32)
            .sum()
    }

    pub fn remove_item(&mut self, runtime_id: ItemRuntimeId, mut amount: u32) -> bool {
        if self.count_item(runtime_id) < amount {
            return false;
        }
        for slot in &mut self.slots {
            if amount == 0 {
                break;
            }
            if let Some(item) = slot {
                if item.runtime_id == runtime_id {
                    let take = (item.count as u32).min(amount);
                    item.count -= take as u8;
                    amount -= take;
                    if item.count == 0 {
                        *slot = None;
                    }
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stacks_items_and_consumes_from_held_slot() {
        let mut inv = Inventory::new();
        assert_eq!(inv.add_item(ItemStack::new(ITEM_DIRT, 40)), None);
        assert_eq!(inv.add_item(ItemStack::new(ITEM_DIRT, 30)), None);
        assert_eq!(inv.get(0).unwrap().count, 64);
        assert_eq!(inv.get(1).unwrap().count, 6);

        assert!(inv.consume_held(4));
        assert_eq!(inv.held_item().unwrap().count, 60);
    }
}
