use std::rc::Rc;

use crate::dto::{
    CarouselEntrySnapshot, CarouselPickSnapshot, CarouselSnapshot, DtoActionType,
    HexOverlaySnapshot, Observation,
    OpponentSnapshot, PlayerAction, PlayerActionDto, PlayerActionResult, PlayerActionType,
    ShopSlotSnapshot, UnitSnapshot,
};
use crate::manager::{CarouselEntry, PvPGameManager};
use crate::types::{PvPGamePhase, UnitType};
use crate::{ItemRef, UnitRef};

fn unit_snapshot(u: &UnitRef, on_bench: bool, bench_index: Option<i32>) -> UnitSnapshot {
    let b = u.borrow();
    UnitSnapshot {
        unit_id: b.id,
        unit_type: format!("{:?}", b.unit_type),
        level: b.level,
        rarity: format!("{:?}", b.rarity),
        position: b.position.map(|p| [p.0, p.1]),
        on_bench,
        bench_index,
        items: b
            .equipped_items
            .iter()
            .map(|i| format!("{:?}", i.borrow().item_type))
            .collect(),
        cost: b.get_cost(),
        sell_value: b.get_sell_value(),
        spell_name: b.base_stats.spell.as_ref().map(|s| s.borrow().name.clone()),
        current_health: b.current_health,
        max_health: b.get_max_health(),
        traits: crate::unit::Unit::get_traits(b.unit_type, Some(&b.params))
            .iter()
            .map(|t| format!("{t:?}"))
            .collect(),
    }
}

fn carousel_entry_snapshot(e: &CarouselEntry) -> CarouselEntrySnapshot {
    CarouselEntrySnapshot {
        unit_type: format!("{:?}", e.unit_type),
        rarity: format!("{:?}", e.rarity),
        cost: e.cost(),
        item: e.item.map(|it| format!("{it:?}")),
    }
}

impl PvPGameManager {
    pub fn get_observation_for_player(&self, player_id: i32) -> Observation {
        let player = self.get_player(player_id);
        let (_board_ref, bench, board_units, shop, gold, health, level, xp, xp_next, max_units, locked, is_alive) = {
            let p = player.borrow();
            let mut bench: Vec<Option<UnitSnapshot>> = Vec::with_capacity(self.params.bench_size as usize);
            for i in 0..self.params.bench_size {
                match p.bench.get(&i).cloned().flatten() {
                    Some(u) => bench.push(Some(unit_snapshot(&u, true, Some(i)))),
                    None => bench.push(None),
                }
            }
            let mut bu: Vec<UnitRef> = p.units_on_board.values().flatten().cloned().collect();
            bu.sort_by_key(|u| u.borrow().position);
            let board_units = bu.iter().map(|u| unit_snapshot(u, false, None)).collect();
            let mut shop: Vec<ShopSlotSnapshot> = Vec::new();
            for i in 0..self.params.shop_size {
                if let Some(Some((it, cost))) = p.shop_item_offers.get(i as usize) {
                    let idef = self.params.item_definitions.get(it);
                    shop.push(ShopSlotSnapshot {
                        index: i,
                        is_empty: false,
                        unit_type: None,
                        item_type: Some(it.as_str().to_string()),
                        item_name: Some(idef.map(|d| d.name.clone()).unwrap_or_else(|| it.as_str().to_string())),
                        level: 0,
                        rarity: idef.and_then(|d| d.shop_rarity).map(|r| format!("{r:?}")),
                        cost: *cost,
                    });
                } else if let Some(u) = p.shop_units.get(i as usize).cloned().flatten() {
                    let b = u.borrow();
                    shop.push(ShopSlotSnapshot {
                        index: i,
                        is_empty: false,
                        unit_type: Some(format!("{:?}", b.unit_type)),
                        item_type: None,
                        item_name: None,
                        level: b.level,
                        rarity: Some(format!("{:?}", b.rarity)),
                        cost: b.get_cost(),
                    });
                } else {
                    shop.push(ShopSlotSnapshot {
                        index: i,
                        is_empty: true,
                        unit_type: None,
                        item_type: None,
                        item_name: None,
                        level: 0,
                        rarity: None,
                        cost: 0,
                    });
                }
            }
            (
                self.get_board(player_id),
                bench,
                board_units,
                shop,
                p.gold,
                p.health,
                p.level,
                p.experience,
                p.xp_to_next_level(),
                p.effective_max_units_on_board(),
                self.locked_shops.contains(&player_id),
                self.is_player_alive(player_id),
            )
        };
        let _ = _board_ref;

        let mut opponents: Vec<OpponentSnapshot> = Vec::new();
        for pid in self.all_player_ids() {
            if pid == player_id {
                continue;
            }
            let op = self.get_player(pid);
            let (o_health, o_level, mut units, bench, item_inventory) = {
                let p = op.borrow();
                let mut us: Vec<UnitRef> = p.units_on_board.values().flatten().cloned().collect();
                us.sort_by_key(|u| u.borrow().position);
                let bench: Vec<Option<UnitSnapshot>> = (0..self.params.bench_size)
                    .map(|i| match p.bench.get(&i).cloned().flatten() {
                        Some(u) => Some(unit_snapshot(&u, true, Some(i))),
                        None => None,
                    })
                    .collect();
                let item_inventory: Vec<String> = p
                    .item_inventory
                    .iter()
                    .map(|i| format!("{:?}", i.borrow().item_type))
                    .collect();
                (p.health, p.level, us, bench, item_inventory)
            };
            let board_units: Vec<UnitSnapshot> =
                units.iter().map(|u| unit_snapshot(u, false, None)).collect();
            let total_level: i32 = units.iter().map(|u| u.borrow().level).sum();
            units.clear();
            opponents.push(OpponentSnapshot {
                player_id: pid,
                is_alive: self.is_player_alive(pid),
                health: o_health,
                level: o_level,
                board_count: board_units.len() as i32,
                total_board_level: total_level,
                board_units,
                bench,
                item_inventory,
            });
        }

        let item_inventory: Vec<String> = player
            .borrow()
            .item_inventory
            .iter()
            .map(|i| format!("{:?}", i.borrow().item_type))
            .collect();
        let carousel = if self.phase == PvPGamePhase::CAROUSEL {
            let (entries, order, next, picks) = self.carousel_snapshot();
            let (turn_elapsed, turn_duration) = self.carousel_turn_progress();
            Some(CarouselSnapshot {
                entries: entries.iter().map(carousel_entry_snapshot).collect(),
                order,
                next_index: next,
                current_picker: self.carousel_picker(),
                picks: picks
                    .iter()
                    .map(|(pid, e)| CarouselPickSnapshot {
                        player_id: *pid,
                        entry: carousel_entry_snapshot(e),
                    })
                    .collect(),
                turn_elapsed,
                turn_duration,
                picked_this_turn: self.carousel_picked_this_turn(),
            })
        } else {
            None
        };
        let (eff_max_level, pending_choices, mixer_allocation, hex_overlays, featured_band) = {
            let pb = player.borrow();
            (
                pb.effective_max_level(),
                pb.pending_choices.clone(),
                pb.mixer_allocation,
                pb.hex_overlays
                    .iter()
                    .map(|(&pos, tag)| HexOverlaySnapshot { position: [pos.0, pos.1], tag: tag.clone() })
                    .collect(),
                pb.featured_band.map(|t| t.as_str().to_string()),
            )
        };
        let (mixer_budget, _, _) = crate::traits::active_mixer_budget(&player);
        Observation {
            player_id,
            round: self.current_round,
            phase: format!("{:?}", self.phase),
            gold,
            health,
            level,
            experience: xp,
            xp_to_next_level: xp_next,
            max_level: eff_max_level,
            max_units_on_board: max_units,
            shop_locked: locked,
            is_alive,
            alive_count: self.alive_player_count() as i32,
            player_count: self.player_count() as i32,
            bench,
            board_units,
            shop,
            item_inventory,
            bag_remaining: self
                .unit_bag
                .get_remaining_by_type()
                .into_iter()
                .map(|(k, v)| (format!("{k:?}"), v))
                .collect(),
            opponents,
            carousel,
            pending_choices,
            mixer_allocation,
            mixer_budget,
            hex_overlays,
            featured_band,
        }
    }

    pub fn find_unit_at_position(&self, player_id: i32, pos: [i32; 2]) -> Option<UnitRef> {
        let player = self.try_get_player(player_id)?;
        let p = player.borrow();
        for u in p.bench.values().flatten() {
            if u.borrow().position == Some((pos[0], pos[1])) {
                return Some(u.clone());
            }
        }
        for u in p.units_on_board.values().flatten() {
            if u.borrow().position == Some((pos[0], pos[1])) {
                return Some(u.clone());
            }
        }
        None
    }

    /// Resolve a DTO to a live action. Ok(None) for DONE; Err(reason) if unresolvable.
    pub fn try_resolve_dto_action(&self, dto: &PlayerActionDto) -> Result<Option<PlayerAction>, String> {
        if dto.action_type == DtoActionType::DONE {
            return Ok(None);
        }
        let Some(player) = self.try_get_player(dto.player_id) else {
            return Err(format!("Invalid player ID {}", dto.player_id));
        };
        let mut a = PlayerAction::new(dto.player_id, match dto.action_type {
            DtoActionType::BUY_UNIT => PlayerActionType::BUY_UNIT,
            DtoActionType::SELL_UNIT => PlayerActionType::SELL_UNIT,
            DtoActionType::REROLL_SHOP => PlayerActionType::REROLL_SHOP,
            DtoActionType::MOVE_UNIT => PlayerActionType::MOVE_UNIT,
            DtoActionType::BUY_EXPERIENCE => PlayerActionType::BUY_EXPERIENCE,
            DtoActionType::LOCK_SHOP => PlayerActionType::LOCK_SHOP,
            DtoActionType::EQUIP_ITEM => PlayerActionType::EQUIP_ITEM,
            DtoActionType::PICK_CHOICE => PlayerActionType::PICK_CHOICE,
            DtoActionType::SET_MIXER => PlayerActionType::SET_MIXER,
            DtoActionType::DONE => unreachable!(),
        });
        match dto.action_type {
            DtoActionType::BUY_UNIT => {
                let Some(idx) = dto.shop_index else { return Err("ShopIndex required".into()) };
                a.shop_index = Some(idx);
            }
            DtoActionType::SELL_UNIT => {
                let Some(from) = dto.from else { return Err("No unit at null".into()) };
                let Some(u) = self.find_unit_at_position(dto.player_id, from) else {
                    return Err(format!("No unit at [{},{}]", from[0], from[1]));
                };
                a.target_unit = Some(u);
            }
            DtoActionType::MOVE_UNIT => {
                let (Some(f), Some(t)) = (dto.from, dto.to) else {
                    return Err("From and To positions required".into());
                };
                a.from_position = Some((f[0], f[1]));
                a.to_position = Some((t[0], t[1]));
            }
            DtoActionType::EQUIP_ITEM => {
                let Some(ii) = dto.item_index else { return Err("ItemIndex required".into()) };
                let inv_len = player.borrow().item_inventory.len() as i32;
                if ii < 0 || ii >= inv_len {
                    return Err(format!("ItemIndex {ii} out of range (inventory size {inv_len})"));
                }
                let Some(from) = dto.from else { return Err("No unit at null".into()) };
                let Some(u) = self.find_unit_at_position(dto.player_id, from) else {
                    return Err(format!("No unit at [{},{}]", from[0], from[1]));
                };
                let item: ItemRef = player.borrow().item_inventory[ii as usize].clone();
                a.equip_item = Some(item);
                a.equip_target_unit = Some(u);
            }
            DtoActionType::PICK_CHOICE => {
                let Some(ci) = dto.choice_index else { return Err("choiceIndex required".into()) };
                a.choice_index = Some(ci);
            }
            DtoActionType::SET_MIXER => {
                let Some(ma) = dto.mixer_allocation else { return Err("mixerAllocation required".into()) };
                a.mixer_allocation = Some(ma);
            }
            _ => {}
        }
        Ok(Some(a))
    }

    pub fn dto_from_player_action(&self, action: &PlayerAction) -> Option<PlayerActionDto> {
        let mut dto = PlayerActionDto {
            player_id: action.player_id,
            action_type: match action.action_type {
                PlayerActionType::BUY_UNIT => DtoActionType::BUY_UNIT,
                PlayerActionType::SELL_UNIT => DtoActionType::SELL_UNIT,
                PlayerActionType::REROLL_SHOP => DtoActionType::REROLL_SHOP,
                PlayerActionType::MOVE_UNIT => DtoActionType::MOVE_UNIT,
                PlayerActionType::BUY_EXPERIENCE => DtoActionType::BUY_EXPERIENCE,
                PlayerActionType::LOCK_SHOP => DtoActionType::LOCK_SHOP,
                PlayerActionType::EQUIP_ITEM => DtoActionType::EQUIP_ITEM,
                PlayerActionType::PICK_CHOICE => DtoActionType::PICK_CHOICE,
                PlayerActionType::SET_MIXER => DtoActionType::SET_MIXER,
            },
            shop_index: action.shop_index,
            from: None,
            to: None,
            item_index: None,
            choice_index: action.choice_index,
            mixer_allocation: action.mixer_allocation,
        };
        match action.action_type {
            PlayerActionType::SELL_UNIT => {
                if let Some(u) = &action.target_unit {
                    if let Some(p) = u.borrow().position {
                        dto.from = Some([p.0, p.1]);
                    }
                }
            }
            PlayerActionType::MOVE_UNIT => {
                if let Some(f) = action.from_position {
                    dto.from = Some([f.0, f.1]);
                }
                if let Some(t) = action.to_position {
                    dto.to = Some([t.0, t.1]);
                }
            }
            PlayerActionType::EQUIP_ITEM => {
                if let (Some(item), Some(player)) = (&action.equip_item, self.try_get_player(action.player_id)) {
                    let idx = player
                        .borrow()
                        .item_inventory
                        .iter()
                        .position(|x| Rc::ptr_eq(x, item));
                    dto.item_index = idx.map(|i| i as i32);
                }
                if let Some(u) = &action.equip_target_unit {
                    if let Some(p) = u.borrow().position {
                        dto.from = Some([p.0, p.1]);
                    }
                }
            }
            _ => {}
        }
        Some(dto)
    }

    /// Synchronous DTO submit (requires empty queue for the player).
    pub fn submit_dto_action(&mut self, dto: &PlayerActionDto) -> PlayerActionResult {
        if dto.action_type == DtoActionType::DONE {
            return PlayerActionResult::ok("done");
        }
        if self.get_pending_action_count(dto.player_id) > 0 {
            return PlayerActionResult::fail(
                "Player already has pending actions; drain the queue first (use tick-based driving)",
            );
        }
        match self.try_resolve_dto_action(dto) {
            Err(e) => PlayerActionResult::fail(&e),
            Ok(None) => PlayerActionResult::ok("done"),
            Ok(Some(action)) => {
                self.enqueue_action(action);
                self.process_pending_actions();
                self.get_last_action_result(dto.player_id)
                    .unwrap_or_else(|| PlayerActionResult::fail("Action was not processed (player not alive or wrong phase)"))
            }
        }
    }

    /// Legal actions in deterministic group order (BUY, MOVE, EQUIP, SELL,
    /// REROLL, BUY_XP, LOCK). DONE is not included. Handlers remain authority.
    pub fn get_legal_actions(&self, player_id: i32) -> Vec<PlayerActionDto> {
        let mut result = Vec::new();
        let Some(player) = self.try_get_player(player_id) else { return result };
        if !self.is_player_alive(player_id) {
            return result;
        }
        if !matches!(self.phase, PvPGamePhase::PREPARATION | PvPGamePhase::COMBAT) {
            return result;
        }
        let prep = self.phase == PvPGamePhase::PREPARATION;
        let board = self.get_board(player_id);

        let (gold, level, max_units, team, bench_used, board_used, owned) = {
            let p = player.borrow();
            let mut owned: Vec<UnitRef> = Vec::new();
            for i in 0..self.params.bench_size {
                if let Some(u) = p.bench.get(&i).cloned().flatten() {
                    owned.push(u);
                }
            }
            let mut bu: Vec<UnitRef> = p.units_on_board.values().flatten().cloned().collect();
            bu.sort_by_key(|u| u.borrow().position);
            owned.extend(bu);
            (
                p.gold,
                p.level,
                p.effective_max_units_on_board(),
                p.team,
                p.bench.values().filter(|u| u.is_some()).count() as i32,
                p.used_board_slots(),
                owned,
            )
        };

        {
            let p = player.borrow();
            for (i, io) in p.shop_item_offers.iter().enumerate() {
                if let Some((_, cost)) = io {
                    if gold >= *cost {
                        result.push(PlayerActionDto::buy(player_id, i as i32));
                    }
                }
            }
            if let Some(choice) = p.pending_choices.first() {
                for ci in 0..choice.options.len() {
                    result.push(PlayerActionDto::pick_choice(player_id, ci));
                }
            }
            // Owned level-1 copies per type (for bench-full star-up buys).
            let owned_l1 = |t: UnitType| -> i32 {
                owned
                    .iter()
                    .filter(|u| { let b = u.borrow(); b.unit_type == t && b.level == 1 })
                    .count() as i32
            };
            for (i, su) in p.shop_units.iter().enumerate() {
                if let Some(u) = su {
                    let (ut, cost) = { let b = u.borrow(); (b.unit_type, b.get_cost()) };
                    if bench_used < self.params.bench_size {
                        if gold >= cost {
                            result.push(PlayerActionDto::buy(player_id, i as i32));
                        }
                    } else {
                        // Bench full: buy is legal only when it (auto-)buys
                        // enough copies to complete a star-up merge.
                        let shop_copies = p
                            .shop_units
                            .iter()
                            .filter(|s| s.as_ref().map(|x| x.borrow().unit_type == ut && x.borrow().level == 1).unwrap_or(false))
                            .count() as i32;
                        if let Some(need) = crate::manager::starup_buy_count(&self.params, owned_l1(ut), shop_copies) {
                            if gold >= cost * need {
                                result.push(PlayerActionDto::buy(player_id, i as i32));
                            }
                        }
                    }
                }
            }
        }

        if prep {
            let mut dests: Vec<(i32, i32)> = board.borrow().get_initial_positions(team);
            for i in 0..self.params.bench_size {
                dests.push((-(team as i32), i));
            }
            for u in &owned {
                let Some(from) = u.borrow().position else { continue };
                let from_bench = from.0 < 0;
                for to in &dests {
                    if *to == from {
                        continue;
                    }
                    if from_bench && to.0 >= 0 {
                        let need = self.params.unit_board_slots(&u.borrow().unit_type);
                        let freed = board
                            .borrow()
                            .cell_unit(*to)
                            .map(|tu| self.params.unit_board_slots(&tu.borrow().unit_type))
                            .unwrap_or(0);
                        if board_used - freed + need > max_units {
                            continue;
                        }
                    }
                    result.push(PlayerActionDto::move_unit(player_id, from, *to));
                }
            }
            let inv_len = player.borrow().item_inventory.len();
            for ii in 0..inv_len {
                for u in &owned {
                    if let Some(pos) = u.borrow().position {
                        result.push(PlayerActionDto::equip(player_id, ii as i32, pos));
                    }
                }
            }
        }

        for u in &owned {
            let Some(pos) = u.borrow().position else { continue };
            if !prep && pos.0 >= 0 {
                continue;
            }
            result.push(PlayerActionDto::sell(player_id, pos));
        }

        if gold >= self.params.reroll_cost {
            result.push(PlayerActionDto::reroll(player_id));
        }
        if gold >= self.params.buy_xp_cost && level < player.borrow().effective_max_level() {
            result.push(PlayerActionDto::buy_experience(player_id));
        }
        result.push(PlayerActionDto::lock_shop(player_id));
        result
    }
}
