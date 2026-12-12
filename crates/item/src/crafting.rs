use crate::{Inventory, ItemRuntimeId, ItemStack};

pub const ITEM_OAK_LOG: ItemRuntimeId = 17;
pub const ITEM_OAK_PLANKS: ItemRuntimeId = 5;
pub const ITEM_STICK: ItemRuntimeId = 280;
pub const ITEM_CRAFTING_TABLE: ItemRuntimeId = 58;
pub const ITEM_COBBLESTONE: ItemRuntimeId = 4;
pub const ITEM_FURNACE: ItemRuntimeId = 61;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CraftingRecipe {
    pub id: &'static str,
    pub inputs: Vec<(ItemRuntimeId, u8)>,
    pub output: ItemStack,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CraftError {
    UnknownRecipe,
    InsufficientIngredients,
    InventoryFull,
}

/// Deterministic recipe registry supporting crafting validation and atomic ingredient consumption.
pub struct RecipeRegistry {
    recipes: Vec<CraftingRecipe>,
}

impl Default for RecipeRegistry {
    fn default() -> Self {
        Self::with_vanilla_basics()
    }
}

impl RecipeRegistry {
    pub fn with_vanilla_basics() -> Self {
        Self {
            recipes: vec![
                CraftingRecipe {
                    id: "oak_planks",
                    inputs: vec![(ITEM_OAK_LOG, 1)],
                    output: ItemStack::new(ITEM_OAK_PLANKS, 4),
                },
                CraftingRecipe {
                    id: "sticks",
                    inputs: vec![(ITEM_OAK_PLANKS, 2)],
                    output: ItemStack::new(ITEM_STICK, 4),
                },
                CraftingRecipe {
                    id: "crafting_table",
                    inputs: vec![(ITEM_OAK_PLANKS, 4)],
                    output: ItemStack::new(ITEM_CRAFTING_TABLE, 1),
                },
                CraftingRecipe {
                    id: "furnace",
                    inputs: vec![(ITEM_COBBLESTONE, 8)],
                    output: ItemStack::new(ITEM_FURNACE, 1),
                },
            ],
        }
    }

    pub fn craft(&self, recipe_id: &str, inv: &mut Inventory) -> Result<ItemStack, CraftError> {
        let recipe = self
            .recipes
            .iter()
            .find(|r| r.id == recipe_id)
            .ok_or(CraftError::UnknownRecipe)?;

        // Check ingredients first without mutating inventory
        for &(item_id, needed) in &recipe.inputs {
            if inv.count_item(item_id) < needed as u32 {
                return Err(CraftError::InsufficientIngredients);
            }
        }

        // Perform transactional clone -> consume -> add so failed craft never loses items
        let mut trial = inv.clone();
        for &(item_id, needed) in &recipe.inputs {
            if !trial.remove_item(item_id, needed as u32) {
                return Err(CraftError::InsufficientIngredients);
            }
        }
        if trial.add_item(recipe.output).is_some() {
            return Err(CraftError::InventoryFull);
        }
        *inv = trial;
        Ok(recipe.output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crafts_planks_and_crafting_table_transactionally() {
        let reg = RecipeRegistry::with_vanilla_basics();
        let mut inv = Inventory::new();
        inv.add_item(ItemStack::new(ITEM_OAK_LOG, 1));

        // 1 log -> 4 planks
        let out1 = reg.craft("oak_planks", &mut inv).unwrap();
        assert_eq!(out1.runtime_id, ITEM_OAK_PLANKS);
        assert_eq!(out1.count, 4);
        assert_eq!(inv.count_item(ITEM_OAK_LOG), 0);

        // 4 planks -> 1 crafting table
        let out2 = reg.craft("crafting_table", &mut inv).unwrap();
        assert_eq!(out2.runtime_id, ITEM_CRAFTING_TABLE);
        assert_eq!(inv.count_item(ITEM_OAK_PLANKS), 0);
        assert_eq!(inv.count_item(ITEM_CRAFTING_TABLE), 1);

        // Crafting again fails cleanly without mutating inventory
        assert_eq!(
            reg.craft("sticks", &mut inv),
            Err(CraftError::InsufficientIngredients)
        );
    }
}
