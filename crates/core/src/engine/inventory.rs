use super::*;

pub(super) fn build_player_inventory_packet(player: &Player) -> InventoryContentPacket {
    let mut slots = Vec::with_capacity(36);
    for idx in 0..36 {
        if let Some(st) = player.inventory.get(idx) {
            slots.push(Some(InventorySlotItem {
                network_id: st.runtime_id as i16,
                count: st.count as u16,
                block_runtime_id: to_bedrock_network_hash(st.runtime_id) as u32,
                stack_net_id: (idx as i32) + 1,
            }));
        } else {
            slots.push(None);
        }
    }
    InventoryContentPacket {
        window_id: 0,
        slot_count: 36,
        items: slots,
    }
}

#[inline]
fn is_cursor_window(window_id: i32) -> bool {
    // Bedrock 1.26.70 ContainerID::UI (124 / 0x7c, ZigZag-decoded as 62 by VarI32).
    window_id == 62 || window_id == 124
}

#[inline]
fn stack_matches_net(server: Option<&ItemStack>, client: Option<&InventorySlotItem>) -> bool {
    match (server, client) {
        (None, None) => true,
        (Some(s), Some(c)) => s.runtime_id == c.network_id as u32 && u16::from(s.count) == c.count,
        _ => false,
    }
}

/// Maximum `ItemStackRequest` entries accepted per packet (DoS & dupe-flood guard).
const MAX_STACK_REQUESTS_PER_PACKET: usize = 64;

/// Maximum actions accepted within a single `ItemStackRequest` entry.
const MAX_ACTIONS_PER_STACK_REQUEST: usize = 64;

/// Zero-heap stack-allocated item counter covering all 36 inventory slots + UI cursor.
struct StackItemTotals {
    entries: [(u32, u32); 37],
    len: usize,
}

impl StackItemTotals {
    #[inline]
    fn new() -> Self {
        Self {
            entries: [(0, 0); 37],
            len: 0,
        }
    }

    #[inline]
    fn add(&mut self, id: u32, count: u32) -> bool {
        if id == 0 || count == 0 {
            return true;
        }
        for i in 0..self.len {
            if self.entries[i].0 == id {
                self.entries[i].1 = self.entries[i].1.saturating_add(count);
                return true;
            }
        }
        if self.len >= self.entries.len() {
            return false;
        }
        self.entries[self.len] = (id, count);
        self.len += 1;
        true
    }

    #[inline]
    fn get(&self, id: u32) -> u32 {
        for &(entry_id, count) in &self.entries[..self.len] {
            if entry_id == id {
                return count;
            }
        }
        0
    }

    #[inline]
    fn equals(&self, other: &Self) -> bool {
        if self.len != other.len {
            return false;
        }
        for &(id, cnt) in &self.entries[..self.len] {
            if other.get(id) != cnt {
                return false;
            }
        }
        true
    }
}

/// Strictly validates and atomically applies Bedrock `ContainerActions` across the 36-slot
/// player inventory (`window_id == 0`) and UI cursor (`window_id == 62 | 124`, `slot == 0`).
///
/// Anti-duplication guarantees (Survival):
/// 1. Rejects duplicate `(window_id, slot)` entries within a single transaction.
/// 2. Rejects out-of-bounds slots, unknown windows, or counts > 64.
/// 3. Requires every `old_item` to exactly match the server's authoritative slot state.
/// 4. Enforces exact item conservation (`new_totals == old_totals`) including cursor & drops.
pub(super) fn validate_and_apply_container_actions(
    player: &mut Player,
    cursor: &mut Option<ItemStack>,
    changes: &[bedrust_protocol::InventorySlotChange],
    dropped: Option<(u32, u8)>,
    is_creative: bool,
) -> bool {
    if changes.is_empty() || changes.len() > 36 {
        return false;
    }

    // Track unique touched (normalized_window, slot) on stack to block duplicate-slot dupes.
    let mut seen: [(i32, u32); 36] = [(0, 0); 36];
    let mut old_totals = StackItemTotals::new();
    let mut new_totals = StackItemTotals::new();

    for (seen_len, ch) in changes.iter().enumerate() {
        let norm_win = if ch.window_id == 0 {
            if ch.slot >= 36 {
                return false;
            }
            0
        } else if is_cursor_window(ch.window_id) {
            if ch.slot != 0 {
                return false;
            }
            62
        } else {
            // Reject unknown / unsupported container windows so items cannot be smuggled out.
            return false;
        };

        // Block duplicate slot entries in the same packet (classic double-count dupe exploit).
        for &(w, s) in &seen[..seen_len] {
            if w == norm_win && s == ch.slot {
                return false;
            }
        }
        seen[seen_len] = (norm_win, ch.slot);

        let server_slot = if norm_win == 0 {
            player.inventory.get(ch.slot as usize)
        } else {
            cursor.as_ref()
        };

        if !is_creative && !stack_matches_net(server_slot, ch.old_item.as_ref()) {
            return false;
        }

        if let Some(cur) = server_slot {
            if !old_totals.add(cur.runtime_id, u32::from(cur.count)) {
                return false;
            }
        }
        if let Some(next) = &ch.new_item {
            if next.network_id <= 0 || next.count == 0 || next.count > 64 {
                return false;
            }
            if !new_totals.add(next.network_id as u32, u32::from(next.count)) {
                return false;
            }
        }
    }

    if let Some((did, dc)) = dropped {
        if did == 0 || dc == 0 || dc > 64 {
            return false;
        }
        if !new_totals.add(did, u32::from(dc)) {
            return false;
        }
    }

    if !is_creative && !new_totals.equals(&old_totals) {
        return false;
    }

    // All checks passed â€” apply atomically.
    for ch in changes {
        let stack = ch
            .new_item
            .as_ref()
            .map(|it| ItemStack::new(it.network_id as u32, it.count as u8));
        if ch.window_id == 0 {
            let _ = player.inventory.set_slot(ch.slot as usize, stack);
        } else if is_cursor_window(ch.window_id) {
            *cursor = stack;
        }
    }
    true
}

impl<T: Transport> ServerEngine<T> {
    pub(super) fn handle_mob_equipment(
        &mut self,
        addr: SocketAddr,
        me: MobEquipmentPacket,
    ) -> io::Result<()> {
        let broadcast_pkt = if let Some(sess) = self.players.get_mut(&addr) {
            if let Some(player) = sess.player.as_mut() {
                let _ = player
                    .inventory
                    .select_hotbar_slot(me.selected_slot as usize);
            }
            Some(MobEquipmentPacket {
                entity_runtime_id: sess.entity_id,
                item: me.item,
                slot: me.slot,
                selected_slot: me.selected_slot,
                window_id: me.window_id,
            })
        } else {
            None
        };
        if let Some(pkt) = broadcast_pkt {
            if !self.plugins.is_empty() {
                if let Some(pname) = self
                    .players
                    .get(&addr)
                    .and_then(|s| s.identity.as_ref())
                    .map(|i| i.display_name.clone())
                {
                    self.plugins
                        .dispatch(&ServerLifecycleEvent::PlayerHotbarChange {
                            player_name: pname,
                            slot: pkt.selected_slot,
                        });
                }
            }
            self.broadcast_to_others(addr, BedrockPacket::MobEquipment(pkt))?;
        }
        Ok(())
    }

    pub(super) fn handle_inventory_transaction(
        &mut self,
        addr: SocketAddr,
        tx: bedrust_protocol::InventoryTransactionPacket,
    ) -> io::Result<()> {
        if self.verbose {
            eprintln!(
                "[bedrust-core][proto] InventoryTransaction from {}: kind={:?} raw={:02x?}",
                addr, tx.kind, tx.raw_hex
            );
        }
        match tx.kind {
            InventoryTransactionKind::UseItemClickBlock {
                x,
                y,
                z,
                face,
                hotbar_slot,
            } => {
                self.place_block_from_held(addr, x, y, z, face, hotbar_slot)?;
            }
            InventoryTransactionKind::DropHeldItem { count } => {
                let dropped = if let Some(sess) = self.players.get_mut(&addr) {
                    let comp = sess.compression;
                    if let Some(player) = sess.player.as_mut() {
                        if let Some(held) = player.inventory.held_item().cloned() {
                            let drop_count = count.min(held.count).max(1);
                            let is_creative = player.gamemode == GameMode::Creative;
                            if is_creative || player.inventory.consume_held(drop_count) {
                                let origin = [
                                    player.position.x,
                                    player.position.y - 0.3,
                                    player.position.z,
                                ];
                                let rot = (player.pitch, player.yaw);
                                let inv = build_player_inventory_packet(player);
                                Some((held.runtime_id, drop_count, origin, rot, comp, inv))
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some((item_id, drop_count, origin, (pitch, yaw), comp, inv_pkt)) = dropped {
                    let item_eid = self.next_entity_id;
                    self.next_entity_id += 1;
                    let vel = self.dropped_items.next_throw_velocity(pitch, yaw);
                    let (evicted, spawned) = self.dropped_items.spawn_with_delay(
                        item_eid,
                        item_id,
                        drop_count,
                        origin,
                        vel,
                        THROWN_PICKUP_DELAY_TICKS,
                    );
                    let net_pos = spawned.network_pos();
                    if let Some(old_eid) = evicted {
                        self.broadcast_to_all(BedrockPacket::RemoveEntity(RemoveEntityPacket {
                            entity_unique_id: old_eid as i64,
                        }))?;
                    }
                    self.broadcast_to_all(BedrockPacket::AddItemActor(AddItemActorPacket {
                        entity_unique_id: item_eid as i64,
                        entity_runtime_id: item_eid,
                        item: InventorySlotItem {
                            network_id: item_id as i16,
                            count: drop_count as u16,
                            block_runtime_id: to_bedrock_network_hash(item_id) as u32,
                            stack_net_id: 0,
                        },
                        position: net_pos,
                        velocity: vel,
                        from_fishing: false,
                    }))?;
                    self.send_packets(addr, vec![BedrockPacket::InventoryContent(inv_pkt)], comp)?;
                }
            }
            InventoryTransactionKind::ContainerActions { changes, dropped } => {
                let mut drop_spawn = None;
                let sync_inv = if let Some(sess) = self.players.get_mut(&addr) {
                    let comp = sess.compression;
                    let cursor = &mut sess.cursor_item;
                    if let Some(player) = sess.player.as_mut() {
                        let is_creative = player.gamemode == GameMode::Creative;
                        let accepted = validate_and_apply_container_actions(
                            player,
                            cursor,
                            &changes,
                            dropped,
                            is_creative,
                        );
                        if accepted {
                            if let Some((did, dc)) = dropped {
                                if did != 0 && dc > 0 {
                                    drop_spawn = Some((
                                        did,
                                        dc,
                                        [
                                            player.position.x,
                                            player.position.y - 0.3,
                                            player.position.z,
                                        ],
                                        (player.pitch, player.yaw),
                                    ));
                                }
                            }
                            // Only sync InventoryContent on drop (normal drags/moves stay flicker-free).
                            if drop_spawn.is_some() {
                                Some((comp, build_player_inventory_packet(player)))
                            } else {
                                None
                            }
                        } else {
                            // Rejected (dupe attempt or desync): immediately resync authoritative inventory.
                            Some((comp, build_player_inventory_packet(player)))
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some((item_id, drop_count, origin, (pitch, yaw))) = drop_spawn {
                    let item_eid = self.next_entity_id;
                    self.next_entity_id += 1;
                    let vel = self.dropped_items.next_throw_velocity(pitch, yaw);
                    let (evicted, spawned) = self.dropped_items.spawn_with_delay(
                        item_eid,
                        item_id,
                        drop_count,
                        origin,
                        vel,
                        THROWN_PICKUP_DELAY_TICKS,
                    );
                    let net_pos = spawned.network_pos();
                    if let Some(old_eid) = evicted {
                        self.broadcast_to_all(BedrockPacket::RemoveEntity(RemoveEntityPacket {
                            entity_unique_id: old_eid as i64,
                        }))?;
                    }
                    self.broadcast_to_all(BedrockPacket::AddItemActor(AddItemActorPacket {
                        entity_unique_id: item_eid as i64,
                        entity_runtime_id: item_eid,
                        item: InventorySlotItem {
                            network_id: item_id as i16,
                            count: drop_count as u16,
                            block_runtime_id: to_bedrock_network_hash(item_id) as u32,
                            stack_net_id: 0,
                        },
                        position: net_pos,
                        velocity: vel,
                        from_fishing: false,
                    }))?;
                }
                if let Some((comp, pkt)) = sync_inv {
                    self.send_packets(addr, vec![BedrockPacket::InventoryContent(pkt)], comp)?;
                }
            }
            InventoryTransactionKind::UseItemOnEntity {
                target_entity_runtime_id,
                action_type,
            } => {
                // Action 1 = Attack (melee hit), Action 0 = Interact
                if action_type == 1 {
                    self.handle_entity_attack(addr, target_entity_runtime_id)?;
                }
            }
            InventoryTransactionKind::Other => {}
        }
        Ok(())
    }

    pub(super) fn handle_item_stack_request(
        &mut self,
        addr: SocketAddr,
        req_pkt: ItemStackRequestPacket,
    ) -> io::Result<()> {
        if self.verbose {
            eprintln!(
                "[bedrust-core][proto] ItemStackRequest ({} reqs) from {}: {:?}",
                req_pkt.requests.len(),
                addr,
                req_pkt.requests
            );
        }

        let Some((comp, eid)) = self
            .players
            .get(&addr)
            .map(|s| (s.compression, s.entity_id))
        else {
            return Ok(());
        };

        if req_pkt.requests.len() > MAX_STACK_REQUESTS_PER_PACKET {
            if let Some(inv_pkt) = self
                .players
                .get(&addr)
                .and_then(|s| s.player.as_ref())
                .map(build_player_inventory_packet)
            {
                self.send_packets(addr, vec![BedrockPacket::InventoryContent(inv_pkt)], comp)?;
            }
            return Ok(());
        }

        let mut responses = Vec::with_capacity(req_pkt.requests.len());
        let mut any_error = false;
        let mut drops_to_spawn: Vec<(u32, u8)> = Vec::new();
        let mut held_changed = false;

        for req in &req_pkt.requests {
            let Some(sess) = self.players.get_mut(&addr) else {
                break;
            };
            let Some(player) = sess.player.as_mut() else {
                responses.push(ItemStackResponseEntry {
                    result: 1,
                    client_request_id: req.client_request_id,
                    containers: None,
                });
                any_error = true;
                continue;
            };

            let is_creative = player.gamemode == GameMode::Creative;
            let prev_held = player.inventory.held_item().cloned();

            // Work on scratch copies so any failing action rolls back atomically.
            let mut scratch_slots: [Option<ItemStack>; 36] =
                std::array::from_fn(|i| player.inventory.get(i).cloned());
            let mut scratch_ids = sess.slot_net_ids;
            for i in 0..36 {
                if scratch_slots[i].is_some() && scratch_ids[i] == 0 {
                    scratch_ids[i] = (i as i32) + 1;
                } else if scratch_slots[i].is_none() {
                    scratch_ids[i] = 0;
                }
            }
            let mut scratch_cursor = sess.cursor_item;
            let mut scratch_cursor_id = sess.cursor_net_id;
            let mut next_id = sess.next_stack_net_id.max(37);
            let mut created: Option<ItemStack> = None;
            let mut touched: Vec<(i8, Option<i32>, i8, StackLoc)> = Vec::with_capacity(4);
            let mut req_drops: Vec<(u32, u8)> = Vec::new();
            let mut ok =
                !req.actions.is_empty() && req.actions.len() <= MAX_ACTIONS_PER_STACK_REQUEST;

            // Snapshot exact Survival item totals before executing any action (mathematical
            // anti-duplication conservation invariant: after_totals + drops == before_totals).
            let mut before_totals = StackItemTotals::new();
            if ok && !is_creative {
                for st in scratch_slots.iter().flatten() {
                    if !before_totals.add(st.runtime_id, u32::from(st.count)) {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    if let Some(cur) = &scratch_cursor {
                        if !before_totals.add(cur.runtime_id, u32::from(cur.count)) {
                            ok = false;
                        }
                    }
                }
            }

            for action in &req.actions {
                if !ok {
                    break;
                }
                match action {
                    ItemStackRequestAction::CraftCreative {
                        creative_item_network_id,
                        ..
                    } => {
                        if !is_creative || created.is_some() {
                            ok = false;
                            break;
                        }
                        if let Some(entry) = self.creative_catalog.lookup(*creative_item_network_id)
                        {
                            created = Some(ItemStack::new(entry.item_id, 64));
                        } else {
                            ok = false;
                        }
                    }
                    ItemStackRequestAction::CraftResultsDeprecated
                    | ItemStackRequestAction::Create { .. } => {}
                    ItemStackRequestAction::Take {
                        amount,
                        source,
                        destination,
                    }
                    | ItemStackRequestAction::Place {
                        amount,
                        source,
                        destination,
                    } => {
                        let amt = *amount;
                        if amt <= 0 || amt > 64 {
                            ok = false;
                            break;
                        }
                        let amt_u8 = amt as u8;
                        let (Some(src_loc), Some(dst_loc)) =
                            (map_stack_loc(source), map_stack_loc(destination))
                        else {
                            ok = false;
                            break;
                        };
                        if src_loc == dst_loc || dst_loc == StackLoc::CreatedOutput {
                            ok = false;
                            break;
                        }
                        if !verify_slot_net_id(
                            src_loc,
                            source,
                            &scratch_ids,
                            scratch_cursor_id,
                            req.client_request_id,
                            is_creative,
                        ) || !verify_slot_net_id(
                            dst_loc,
                            destination,
                            &scratch_ids,
                            scratch_cursor_id,
                            req.client_request_id,
                            is_creative,
                        ) {
                            ok = false;
                            break;
                        }
                        let src_item = get_loc(src_loc, &scratch_slots, &scratch_cursor, &created);
                        let Some(src_st) = src_item else {
                            ok = false;
                            break;
                        };
                        if src_st.count < amt_u8 {
                            ok = false;
                            break;
                        }
                        let mut dst_item =
                            get_loc(dst_loc, &scratch_slots, &scratch_cursor, &created);
                        if let Some(dst_st) = &dst_item {
                            if dst_st.runtime_id != src_st.runtime_id {
                                if is_creative && src_loc == StackLoc::CreatedOutput {
                                    dst_item = None;
                                } else {
                                    ok = false;
                                    break;
                                }
                            }
                        }
                        let new_dst_count = dst_item.as_ref().map_or(0u16, |d| u16::from(d.count))
                            + u16::from(amt_u8);
                        if new_dst_count > 64 {
                            ok = false;
                            break;
                        }
                        let next_src = if src_st.count == amt_u8 {
                            None
                        } else {
                            Some(ItemStack::new(src_st.runtime_id, src_st.count - amt_u8))
                        };
                        let next_dst = Some(ItemStack::new(src_st.runtime_id, new_dst_count as u8));
                        set_loc(
                            src_loc,
                            next_src,
                            &mut scratch_slots,
                            &mut scratch_ids,
                            &mut scratch_cursor,
                            &mut scratch_cursor_id,
                            &mut created,
                            &mut next_id,
                        );
                        set_loc(
                            dst_loc,
                            next_dst,
                            &mut scratch_slots,
                            &mut scratch_ids,
                            &mut scratch_cursor,
                            &mut scratch_cursor_id,
                            &mut created,
                            &mut next_id,
                        );
                        if src_loc != StackLoc::CreatedOutput {
                            record_touched(&mut touched, source, src_loc);
                        }
                        record_touched(&mut touched, destination, dst_loc);
                    }
                    ItemStackRequestAction::Swap {
                        source,
                        destination,
                    } => {
                        let (Some(src_loc), Some(dst_loc)) =
                            (map_stack_loc(source), map_stack_loc(destination))
                        else {
                            ok = false;
                            break;
                        };
                        if src_loc == dst_loc
                            || src_loc == StackLoc::CreatedOutput
                            || dst_loc == StackLoc::CreatedOutput
                        {
                            ok = false;
                            break;
                        }
                        if !verify_slot_net_id(
                            src_loc,
                            source,
                            &scratch_ids,
                            scratch_cursor_id,
                            req.client_request_id,
                            is_creative,
                        ) || !verify_slot_net_id(
                            dst_loc,
                            destination,
                            &scratch_ids,
                            scratch_cursor_id,
                            req.client_request_id,
                            is_creative,
                        ) {
                            ok = false;
                            break;
                        }
                        let a = get_loc(src_loc, &scratch_slots, &scratch_cursor, &created);
                        let b = get_loc(dst_loc, &scratch_slots, &scratch_cursor, &created);
                        set_loc(
                            src_loc,
                            b,
                            &mut scratch_slots,
                            &mut scratch_ids,
                            &mut scratch_cursor,
                            &mut scratch_cursor_id,
                            &mut created,
                            &mut next_id,
                        );
                        set_loc(
                            dst_loc,
                            a,
                            &mut scratch_slots,
                            &mut scratch_ids,
                            &mut scratch_cursor,
                            &mut scratch_cursor_id,
                            &mut created,
                            &mut next_id,
                        );
                        record_touched(&mut touched, source, src_loc);
                        record_touched(&mut touched, destination, dst_loc);
                    }
                    ItemStackRequestAction::Destroy { amount, source } => {
                        if !is_creative || *amount <= 0 || *amount > 64 {
                            ok = false;
                            break;
                        }
                        let amt_u8 = *amount as u8;
                        let Some(src_loc) = map_stack_loc(source) else {
                            ok = false;
                            break;
                        };
                        if src_loc == StackLoc::CreatedOutput {
                            ok = false;
                            break;
                        }
                        if !verify_slot_net_id(
                            src_loc,
                            source,
                            &scratch_ids,
                            scratch_cursor_id,
                            req.client_request_id,
                            is_creative,
                        ) {
                            ok = false;
                            break;
                        }
                        let Some(src_st) =
                            get_loc(src_loc, &scratch_slots, &scratch_cursor, &created)
                        else {
                            ok = false;
                            break;
                        };
                        if src_st.count < amt_u8 {
                            ok = false;
                            break;
                        }
                        let rem = if src_st.count == amt_u8 {
                            None
                        } else {
                            Some(ItemStack::new(src_st.runtime_id, src_st.count - amt_u8))
                        };
                        set_loc(
                            src_loc,
                            rem,
                            &mut scratch_slots,
                            &mut scratch_ids,
                            &mut scratch_cursor,
                            &mut scratch_cursor_id,
                            &mut created,
                            &mut next_id,
                        );
                        record_touched(&mut touched, source, src_loc);
                    }
                    ItemStackRequestAction::Drop { amount, source, .. }
                    | ItemStackRequestAction::Consume { amount, source } => {
                        let is_drop = matches!(action, ItemStackRequestAction::Drop { .. });
                        if *amount <= 0 || *amount > 64 {
                            ok = false;
                            break;
                        }
                        let amt_u8 = *amount as u8;
                        let Some(src_loc) = map_stack_loc(source) else {
                            ok = false;
                            break;
                        };
                        if src_loc == StackLoc::CreatedOutput {
                            ok = false;
                            break;
                        }
                        if !verify_slot_net_id(
                            src_loc,
                            source,
                            &scratch_ids,
                            scratch_cursor_id,
                            req.client_request_id,
                            is_creative,
                        ) {
                            ok = false;
                            break;
                        }
                        let Some(src_st) =
                            get_loc(src_loc, &scratch_slots, &scratch_cursor, &created)
                        else {
                            ok = false;
                            break;
                        };
                        if src_st.count < amt_u8 {
                            ok = false;
                            break;
                        }
                        let rem = if src_st.count == amt_u8 {
                            None
                        } else {
                            Some(ItemStack::new(src_st.runtime_id, src_st.count - amt_u8))
                        };
                        if is_drop {
                            req_drops.push((src_st.runtime_id, amt_u8));
                        }
                        set_loc(
                            src_loc,
                            rem,
                            &mut scratch_slots,
                            &mut scratch_ids,
                            &mut scratch_cursor,
                            &mut scratch_cursor_id,
                            &mut created,
                            &mut next_id,
                        );
                        record_touched(&mut touched, source, src_loc);
                    }
                }
            }

            // Final Survival conservation guard: mathematically proves zero items were
            // duplicated or forged across all slots, cursor, and drops before committing.
            if ok && !is_creative {
                if created.is_some() {
                    ok = false;
                } else {
                    let mut after_totals = StackItemTotals::new();
                    for st in scratch_slots.iter().flatten() {
                        if st.runtime_id == 0
                            || st.count == 0
                            || st.count > 64
                            || !after_totals.add(st.runtime_id, u32::from(st.count))
                        {
                            ok = false;
                            break;
                        }
                    }
                    if ok {
                        if let Some(cur) = &scratch_cursor {
                            if cur.runtime_id == 0
                                || cur.count == 0
                                || cur.count > 64
                                || !after_totals.add(cur.runtime_id, u32::from(cur.count))
                            {
                                ok = false;
                            }
                        }
                    }
                    if ok {
                        for &(did, dc) in &req_drops {
                            if did == 0
                                || dc == 0
                                || dc > 64
                                || !after_totals.add(did, u32::from(dc))
                            {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if ok && !after_totals.equals(&before_totals) {
                        ok = false;
                    }
                }
            }

            if ok {
                // Commit scratch state atomically.
                for (idx, st) in scratch_slots.into_iter().enumerate() {
                    let _ = player.inventory.set_slot(idx, st);
                }
                sess.slot_net_ids = scratch_ids;
                sess.cursor_item = scratch_cursor;
                sess.cursor_net_id = scratch_cursor_id;
                sess.next_stack_net_id = next_id;
                drops_to_spawn.extend(req_drops);
                if player.inventory.held_item().cloned() != prev_held {
                    held_changed = true;
                }

                let mut resp_containers: Vec<ItemStackResponseContainer> = Vec::new();
                for (container, dynamic_id, req_slot, loc) in touched {
                    let (count, net_id) = match loc {
                        StackLoc::Main(idx) => {
                            let cnt = player
                                .inventory
                                .get(idx)
                                .map_or(0i8, |s| s.count.min(127) as i8);
                            let nid = if cnt > 0 {
                                Some(sess.slot_net_ids[idx])
                            } else {
                                None
                            };
                            (cnt, nid)
                        }
                        StackLoc::Cursor => {
                            let cnt = sess
                                .cursor_item
                                .as_ref()
                                .map_or(0i8, |s| s.count.min(127) as i8);
                            let nid = if cnt > 0 {
                                Some(sess.cursor_net_id)
                            } else {
                                None
                            };
                            (cnt, nid)
                        }
                        StackLoc::CreatedOutput => continue,
                    };
                    let slot_resp = ItemStackResponseSlot {
                        requested_slot: req_slot,
                        slot: req_slot,
                        amount: count,
                        item_stack_net_id: net_id,
                    };
                    if let Some(existing) = resp_containers
                        .iter_mut()
                        .find(|c| c.container == container && c.dynamic_id == dynamic_id)
                    {
                        existing.slots.push(slot_resp);
                    } else {
                        resp_containers.push(ItemStackResponseContainer {
                            container,
                            dynamic_id,
                            slots: vec![slot_resp],
                        });
                    }
                }
                responses.push(ItemStackResponseEntry {
                    result: 0, // ItemStackNetResult::Success
                    client_request_id: req.client_request_id,
                    containers: Some(resp_containers),
                });
            } else {
                any_error = true;
                responses.push(ItemStackResponseEntry {
                    result: 1, // ItemStackNetResult::Error
                    client_request_id: req.client_request_id,
                    containers: None,
                });
            }
        }

        if self.verbose {
            eprintln!(
                "[bedrust-core][proto] ItemStackResponse ({} resps, any_error={}) to {}: {:?}",
                responses.len(),
                any_error,
                addr,
                responses
            );
        }

        let mut out_pkts = vec![BedrockPacket::ItemStackResponse(ItemStackResponsePacket {
            responses,
        })];

        if any_error {
            if let Some(inv_pkt) = self
                .players
                .get(&addr)
                .and_then(|s| s.player.as_ref())
                .map(build_player_inventory_packet)
            {
                out_pkts.push(BedrockPacket::InventoryContent(inv_pkt));
            }
        }

        if held_changed {
            if let Some(sess) = self.players.get(&addr) {
                if let Some(p) = sess.player.as_ref() {
                    let slot = p.inventory.held_slot();
                    let item = p.inventory.get(slot).map(|st| InventorySlotItem {
                        network_id: st.runtime_id as i16,
                        count: st.count as u16,
                        block_runtime_id: to_bedrock_network_hash(st.runtime_id) as u32,
                        stack_net_id: sess.slot_net_ids[slot],
                    });
                    let eq = MobEquipmentPacket {
                        entity_runtime_id: eid,
                        item,
                        slot: slot as u8,
                        selected_slot: slot as u8,
                        window_id: 0,
                    };
                    out_pkts.push(BedrockPacket::MobEquipment(eq.clone()));
                    let _ = self.broadcast_to_others(addr, BedrockPacket::MobEquipment(eq));
                }
            }
        }

        self.send_packets(addr, out_pkts, comp)?;

        for (item_id, count) in drops_to_spawn {
            if !self.plugins.is_empty() {
                if let Some(pname) = self
                    .players
                    .get(&addr)
                    .and_then(|s| s.identity.as_ref())
                    .map(|i| i.display_name.clone())
                {
                    if self.plugins.dispatch(&ServerLifecycleEvent::ItemDrop {
                        player_name: pname,
                        item_id,
                        count,
                    }) == EventOutcome::Cancel
                    {
                        continue;
                    }
                }
            }
            let origin_rot = self
                .players
                .get(&addr)
                .and_then(|s| s.player.as_ref())
                .map(|p| {
                    (
                        [p.position.x, p.position.y - 0.3, p.position.z],
                        p.pitch,
                        p.yaw,
                    )
                });
            if let Some((origin, pitch, yaw)) = origin_rot {
                let item_eid = self.next_entity_id;
                self.next_entity_id += 1;
                let vel = self.dropped_items.next_throw_velocity(pitch, yaw);
                let (evicted, spawned) = self.dropped_items.spawn_with_delay(
                    item_eid,
                    item_id,
                    count,
                    origin,
                    vel,
                    THROWN_PICKUP_DELAY_TICKS,
                );
                let net_pos = spawned.network_pos();
                if let Some(old_eid) = evicted {
                    self.broadcast_to_all(BedrockPacket::RemoveEntity(RemoveEntityPacket {
                        entity_unique_id: old_eid as i64,
                    }))?;
                }
                self.broadcast_to_all(BedrockPacket::AddItemActor(AddItemActorPacket {
                    entity_unique_id: item_eid as i64,
                    entity_runtime_id: item_eid,
                    item: InventorySlotItem {
                        network_id: item_id as i16,
                        count: count as u16,
                        block_runtime_id: to_bedrock_network_hash(item_id) as u32,
                        stack_net_id: 0,
                    },
                    position: net_pos,
                    velocity: vel,
                    from_fishing: false,
                }))?;
            }
        }

        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StackLoc {
    Main(usize),
    Cursor,
    CreatedOutput,
}

fn map_stack_loc(info: &ItemStackSlotInfo) -> Option<StackLoc> {
    let slot = usize::try_from(info.slot).ok()?;
    match info.container {
        // CombinedHotbarAndInventoryContainer (12)
        12 if slot < 36 => Some(StackLoc::Main(slot)),
        // HotbarContainer (28)
        28 if slot < 9 => Some(StackLoc::Main(slot)),
        // InventoryContainer (29)
        29 if slot < 36 => Some(StackLoc::Main(slot)),
        // CursorContainer (59)
        59 if slot == 0 => Some(StackLoc::Cursor),
        // CreatedOutputContainer (60)
        60 => Some(StackLoc::CreatedOutput),
        _ => None,
    }
}

fn get_loc(
    loc: StackLoc,
    slots: &[Option<ItemStack>; 36],
    cursor: &Option<ItemStack>,
    created: &Option<ItemStack>,
) -> Option<ItemStack> {
    match loc {
        StackLoc::Main(i) => slots[i],
        StackLoc::Cursor => *cursor,
        StackLoc::CreatedOutput => *created,
    }
}

#[allow(clippy::too_many_arguments)]
fn set_loc(
    loc: StackLoc,
    item: Option<ItemStack>,
    slots: &mut [Option<ItemStack>; 36],
    slot_ids: &mut [i32; 36],
    cursor: &mut Option<ItemStack>,
    cursor_id: &mut i32,
    created: &mut Option<ItemStack>,
    next_id: &mut i32,
) {
    let alloc = |next: &mut i32| {
        let id = *next;
        *next = next.saturating_add(1);
        id
    };
    match loc {
        StackLoc::Main(i) => {
            slot_ids[i] = if item.is_some() { alloc(next_id) } else { 0 };
            slots[i] = item;
        }
        StackLoc::Cursor => {
            *cursor_id = if item.is_some() { alloc(next_id) } else { 0 };
            *cursor = item;
        }
        StackLoc::CreatedOutput => {
            *created = item;
        }
    }
}

#[inline]
fn verify_slot_net_id(
    loc: StackLoc,
    info: &ItemStackSlotInfo,
    slot_ids: &[i32; 36],
    cursor_id: i32,
    client_request_id: i32,
    is_creative: bool,
) -> bool {
    let expected = match loc {
        StackLoc::Main(i) => slot_ids[i],
        StackLoc::Cursor => cursor_id,
        StackLoc::CreatedOutput => return is_creative,
    };
    if info.stack_net_id == expected {
        return true;
    }
    // Bedrock clients reference an intra-request modified stack using their negative
    // `client_request_id` when chaining actions in a single ItemStackRequest.
    if info.stack_net_id < 0 && info.stack_net_id == client_request_id {
        return true;
    }
    is_creative && info.stack_net_id == 0
}

fn record_touched(
    touched: &mut Vec<(i8, Option<i32>, i8, StackLoc)>,
    info: &ItemStackSlotInfo,
    loc: StackLoc,
) {
    if !touched.iter().any(|(_, _, _, existing)| *existing == loc) {
        touched.push((info.container, info.dynamic_id, info.slot, loc));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bedrust_protocol::InventorySlotChange;

    fn net_dirt(count: u16) -> InventorySlotItem {
        InventorySlotItem {
            network_id: 3,
            count,
            block_runtime_id: 1,
            stack_net_id: 0,
        }
    }

    fn test_player(name: &str) -> Player {
        Player::new(
            1,
            PlayerIdentity {
                display_name: name.to_string(),
                uuid: "00000000-0000-0000-0000-000000000001".to_string(),
                xuid: "12345".to_string(),
                identity_public_key: None,
            },
            PlayerVec3::new(0.0, 5.0, 0.0),
            GameMode::Survival,
        )
    }

    #[test]
    fn moves_item_hotbar_to_cursor_to_inventory_without_loss() {
        let mut player = test_player("Tester");
        let _ = player.inventory.set_slot(0, Some(ItemStack::new(3, 5)));
        let mut cursor = None;

        // Step 1: Pick up Dirt x5 from hotbar slot 0 onto UI cursor (window 62, slot 0)
        let pickup = vec![
            InventorySlotChange {
                window_id: 0,
                slot: 0,
                old_item: Some(net_dirt(5)),
                new_item: None,
            },
            InventorySlotChange {
                window_id: 62,
                slot: 0,
                old_item: None,
                new_item: Some(net_dirt(5)),
            },
        ];
        assert!(validate_and_apply_container_actions(
            &mut player,
            &mut cursor,
            &pickup,
            None,
            false
        ));
        assert!(player.inventory.get(0).is_none());
        assert_eq!(cursor, Some(ItemStack::new(3, 5)));

        // Step 2: Place Dirt x5 from UI cursor into inventory slot 27
        let place = vec![
            InventorySlotChange {
                window_id: 0,
                slot: 27,
                old_item: None,
                new_item: Some(net_dirt(5)),
            },
            InventorySlotChange {
                window_id: 62,
                slot: 0,
                old_item: Some(net_dirt(5)),
                new_item: None,
            },
        ];
        assert!(validate_and_apply_container_actions(
            &mut player,
            &mut cursor,
            &place,
            None,
            false
        ));
        assert!(cursor.is_none());
        assert_eq!(player.inventory.get(27), Some(&ItemStack::new(3, 5)));
    }

    #[test]
    fn blocks_duplicate_slot_and_phantom_item_dupe_exploits() {
        let mut player = test_player("Duper");
        let _ = player.inventory.set_slot(0, Some(ItemStack::new(3, 1)));
        let mut cursor = None;

        // Exploit 1: duplicate slot 0 in same packet to double item count
        let dup_slot = vec![
            InventorySlotChange {
                window_id: 0,
                slot: 0,
                old_item: Some(net_dirt(1)),
                new_item: Some(net_dirt(2)),
            },
            InventorySlotChange {
                window_id: 0,
                slot: 0,
                old_item: Some(net_dirt(1)),
                new_item: None,
            },
        ];
        assert!(!validate_and_apply_container_actions(
            &mut player,
            &mut cursor,
            &dup_slot,
            None,
            false
        ));
        assert_eq!(player.inventory.get(0), Some(&ItemStack::new(3, 1)));

        // Exploit 2: spawn phantom item in slot 1 without removing from slot 0
        let phantom = vec![InventorySlotChange {
            window_id: 0,
            slot: 1,
            old_item: None,
            new_item: Some(net_dirt(64)),
        }];
        assert!(!validate_and_apply_container_actions(
            &mut player,
            &mut cursor,
            &phantom,
            None,
            false
        ));
        assert!(player.inventory.get(1).is_none());

        // Exploit 3: forged old_item mismatch
        let forged = vec![InventorySlotChange {
            window_id: 0,
            slot: 0,
            old_item: Some(net_dirt(10)),
            new_item: Some(net_dirt(10)),
        }];
        assert!(!validate_and_apply_container_actions(
            &mut player,
            &mut cursor,
            &forged,
            None,
            false
        ));
    }

    #[test]
    fn verify_slot_net_id_blocks_forged_and_replayed_ids_in_survival() {
        let mut slot_ids = [0i32; 36];
        slot_ids[0] = 42;
        let cursor_id = 55;

        let valid_src = ItemStackSlotInfo {
            container: 28,
            dynamic_id: None,
            slot: 0,
            stack_net_id: 42,
        };
        assert!(verify_slot_net_id(
            StackLoc::Main(0),
            &valid_src,
            &slot_ids,
            cursor_id,
            -7,
            false
        ));

        // Replayed / stale stack_net_id must fail in Survival
        let stale_src = ItemStackSlotInfo {
            stack_net_id: 41,
            ..valid_src.clone()
        };
        assert!(!verify_slot_net_id(
            StackLoc::Main(0),
            &stale_src,
            &slot_ids,
            cursor_id,
            -7,
            false
        ));

        // Zero stack_net_id on a non-empty slot must fail in Survival
        let zero_src = ItemStackSlotInfo {
            stack_net_id: 0,
            ..valid_src.clone()
        };
        assert!(!verify_slot_net_id(
            StackLoc::Main(0),
            &zero_src,
            &slot_ids,
            cursor_id,
            -7,
            false
        ));

        // CreatedOutput is strictly forbidden in Survival
        assert!(!verify_slot_net_id(
            StackLoc::CreatedOutput,
            &valid_src,
            &slot_ids,
            cursor_id,
            -7,
            false
        ));

        // Intra-request client_request_id chain is permitted
        let chained = ItemStackSlotInfo {
            stack_net_id: -7,
            ..valid_src
        };
        assert!(verify_slot_net_id(
            StackLoc::Cursor,
            &chained,
            &slot_ids,
            cursor_id,
            -7,
            false
        ));
    }
}
