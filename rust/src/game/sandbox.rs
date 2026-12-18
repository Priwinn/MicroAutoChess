//! Developer/sandbox mutation helpers on [`PvPGameManager`].
//!
//! Kept strictly outside the `dto` / `agent_api` / `rl_host` protocol so
//! external AI/RL agents and replay schemas cannot invoke cheat actions.

use std::cell::RefCell;
use std::rc::Rc;

use crate::combat::CombatEvent;
use crate::dto::{PlayerAction, PlayerActionType};
use crate::items::{Item, ItemType};
use crate::manager::PvPGameManager;
use crate::player::Player;
use crate::traits::{self, TraitType};
use crate::types::{CombatEventType, PvPGamePhase, UnitRarity, UnitType};
use crate::unit::Unit;
use crate::{Pos, UnitRef};

/// Where [`PvPGameManager::dev_spawn_unit`] places newly created units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnDest {
    Bench,
    Board { ignore_cap: bool },
    Shop,
}

/// Options for [`PvPGameManager::dev_spawn_unit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpawnUnitOpts {
    pub star_level: i32,
    pub count: i32,
    pub dest: SpawnDest,
    pub auto_combine: bool,
    pub ignore_pool: bool,
}

impl Default for SpawnUnitOpts {
    fn default() -> Self {
        Self {
            star_level: 1,
            count: 1,
            dest: SpawnDest::Bench,
            auto_combine: true,
            ignore_pool: true,
        }
    }
}

impl PvPGameManager {
    fn ensure_player(&self, pid: i32) -> Result<(), String> {
        if self.players.contains_key(&pid) {
            Ok(())
        } else {
            Err(format!("Unknown player {pid}"))
        }
    }

    /// Re-run trait bonuses, granted tokens, hex overlays, pending trait choices,
    /// max-level item bonus, and unit unlocks for `pid`.
    pub fn dev_reconcile_player(&mut self, pid: i32) {
        if !self.players.contains_key(&pid) {
            return;
        }
        let player = self.get_player(pid);
        let board = self.get_board(pid);
        traits::recalculate_trait_bonuses(&player);
        traits::reconcile_trait_tokens(&player, &board, Some(&mut self.rng));
        traits::reconcile_trait_hex_overlays(&player, &board, Some(&mut self.rng));
        self.reconcile_trait_choices(pid);
        self.sync_bonus_max_level(pid);
        self.evaluate_unlocks(pid, false);
    }

    /// Spawn `opts.count` copies of `ut` for `pid` and reconcile player state.
    /// Returns the number of copies successfully placed.
    pub fn dev_spawn_unit(
        &mut self,
        pid: i32,
        ut: UnitType,
        opts: SpawnUnitOpts,
    ) -> Result<usize, String> {
        self.ensure_player(pid)?;
        let entry = self
            .params
            .units
            .get(&ut)
            .ok_or_else(|| format!("Unknown unit '{}'", ut.as_str()))?
            .clone();
        let rarity = entry.rarity.unwrap_or(UnitRarity::COMMON);
        let max_star = self.params.max_star_level.max(1);
        let star = opts.star_level.clamp(1, max_star);
        let count = opts.count.max(1) as usize;
        let player = self.get_player(pid);
        let board = self.get_board(pid);
        let team = player.borrow().team;

        let mut spawned = 0usize;
        let mut last_err: Option<String> = None;
        let mut shop_overwrite_cursor = 0usize;

        for _ in 0..count {
            if !opts.ignore_pool && !self.unit_bag.take_unit(ut) {
                last_err = Some(format!("No '{}' copies left in shared pool", entry.name));
                break;
            }
            let unit = Unit::new(ut, rarity, team, self.params.clone());
            for _ in 1..star {
                unit.borrow_mut().level_up();
            }

            let placed = match opts.dest {
                SpawnDest::Bench => {
                    let ok = player.borrow_mut().add_unit_to_bench(&unit, -1);
                    if ok && opts.auto_combine && self.params.unit_level_up {
                        board.borrow_mut().check_unit_level_up(&unit);
                    }
                    if !ok {
                        last_err = Some("Bench is full".into());
                    }
                    ok
                }
                SpawnDest::Board { ignore_cap } => {
                    let need = self.params.unit_board_slots(&ut);
                    let cap_ok = {
                        let pb = player.borrow();
                        ignore_cap || pb.used_board_slots() + need <= pb.effective_max_units_on_board()
                    };
                    if !cap_ok {
                        last_err = Some("Board unit cap reached".into());
                        false
                    } else {
                        let free_pos: Option<Pos> = {
                            let bb = board.borrow();
                            let mut found = None;
                            'outer: for y in 0..bb.height {
                                for x in 0..bb.width {
                                    let pos = (x, y);
                                    if bb.is_valid_initial_position(pos, team)
                                        && bb.is_empty_cell(pos)
                                    {
                                        found = Some(pos);
                                        break 'outer;
                                    }
                                }
                            }
                            found
                        };
                        if let Some(pos) = free_pos {
                            {
                                let mut pb = player.borrow_mut();
                                pb.record_placed_from_bench(&unit);
                                pb.units_on_board.insert(pos, Some(unit.clone()));
                            }
                            board.borrow_mut().cells.get_mut(&pos).unwrap().place_unit(&unit);
                            if opts.auto_combine && self.params.unit_level_up {
                                board.borrow_mut().check_unit_level_up(&unit);
                            }
                            true
                        } else {
                            last_err = Some("No empty board hex available".into());
                            false
                        }
                    }
                }
                SpawnDest::Shop => {
                    let shop_len = {
                        let mut pb = player.borrow_mut();
                        let target_len = self.params.shop_size.max(1) as usize;
                        if pb.shop_units.len() < target_len {
                            pb.shop_units.resize(target_len, None);
                        }
                        let cur_len = pb.shop_units.len();
                        if pb.shop_item_offers.len() < cur_len {
                            pb.shop_item_offers.resize(cur_len, None);
                        }
                        pb.shop_units.len()
                    };
                    let empty_slot = {
                        let pb = player.borrow();
                        (0..shop_len).find(|&i| {
                            pb.shop_units[i].is_none() && pb.shop_item_offers[i].is_none()
                        })
                    };
                    let slot = match empty_slot {
                        Some(i) => i,
                        None => {
                            let i = shop_overwrite_cursor % shop_len;
                            shop_overwrite_cursor += 1;
                            if let Some(old) = player.borrow_mut().shop_units[i].take() {
                                self.unit_bag.return_unit(&old);
                            }
                            player.borrow_mut().shop_item_offers[i] = None;
                            i
                        }
                    };
                    player.borrow_mut().shop_units[slot] = Some(unit.clone());
                    true
                }
            };

            if placed {
                spawned += 1;
            } else {
                if !opts.ignore_pool {
                    self.unit_bag.return_unit(&unit);
                }
                break;
            }
        }

        if spawned > 0 {
            self.dev_reconcile_player(pid);
            self.action_log.push(format!(
                "[Round {}] [DEV] Spawned {}x {}* {} for P{} ({:?})",
                self.current_round, spawned, star, entry.name, pid, opts.dest
            ));
            Ok(spawned)
        } else {
            Err(last_err.unwrap_or_else(|| "Could not spawn unit".into()))
        }
    }

    /// Remove all units from `pid`'s board, returning equipped items to inventory.
    pub fn dev_clear_board(&mut self, pid: i32, return_to_bag: bool) -> usize {
        if !self.players.contains_key(&pid) {
            return 0;
        }
        let player = self.get_player(pid);
        let board = self.get_board(pid);
        let positions: Vec<Pos> = player
            .borrow()
            .units_on_board
            .iter()
            .filter_map(|(pos, u)| u.as_ref().map(|_| *pos))
            .collect();
        let mut removed = 0usize;
        for pos in positions {
            let unit_opt = board.borrow_mut().remove_unit_from_cell(pos);
            let unit_opt = unit_opt.or_else(|| player.borrow_mut().units_on_board.remove(&pos).flatten());
            player.borrow_mut().units_on_board.remove(&pos);
            if let Some(u) = unit_opt {
                let items: Vec<_> = std::mem::take(&mut u.borrow_mut().equipped_items);
                player.borrow_mut().item_inventory.extend(items);
                if return_to_bag {
                    self.unit_bag.return_unit(&u);
                }
                removed += 1;
            }
        }
        self.dev_reconcile_player(pid);
        removed
    }

    /// Remove all units from `pid`'s bench, returning equipped items to inventory.
    pub fn dev_clear_bench(&mut self, pid: i32, return_to_bag: bool) -> usize {
        if !self.players.contains_key(&pid) {
            return 0;
        }
        let player = self.get_player(pid);
        let board = self.get_board(pid);
        let team = player.borrow().team;
        let indices: Vec<i32> = player
            .borrow()
            .bench
            .iter()
            .filter_map(|(idx, u)| u.as_ref().map(|_| *idx))
            .collect();
        let mut removed = 0usize;
        for idx in indices {
            if let Some(u) = board.borrow_mut().remove_bench_unit(team, idx) {
                let items: Vec<_> = std::mem::take(&mut u.borrow_mut().equipped_items);
                player.borrow_mut().item_inventory.extend(items);
                if return_to_bag {
                    self.unit_bag.return_unit(&u);
                }
                removed += 1;
            }
        }
        self.dev_reconcile_player(pid);
        removed
    }

    /// Grant an item to `pid`'s inventory, optionally equipping it directly onto `equip_target`.
    pub fn dev_grant_item(
        &mut self,
        pid: i32,
        it: ItemType,
        equip_target: Option<&UnitRef>,
    ) -> Result<String, String> {
        self.ensure_player(pid)?;
        let def = self
            .params
            .item_definitions
            .get(&it)
            .ok_or_else(|| format!("Unknown item '{}'", it.as_str()))?
            .clone();
        let item = Rc::new(RefCell::new(Item::new(it)));
        let player = self.get_player(pid);
        player.borrow_mut().item_inventory.push(item.clone());

        if let Some(target) = equip_target {
            let mut act = PlayerAction::new(pid, PlayerActionType::EQUIP_ITEM);
            act.equip_item = Some(item.clone());
            act.equip_target_unit = Some(target.clone());
            let res = self.handle_equip_item(&act);
            if !res.success {
                // Roll back the inventory push so failed direct-equip is atomic.
                player
                    .borrow_mut()
                    .item_inventory
                    .retain(|i| !Rc::ptr_eq(i, &item));
                return Err(res.message);
            }
            self.dev_reconcile_player(pid);
            return Ok(format!("Equipped {} on P{}", def.name, pid));
        }

        self.dev_reconcile_player(pid);
        self.action_log.push(format!(
            "[Round {}] [DEV] Granted item {} to P{}",
            self.current_round, def.name, pid
        ));
        Ok(format!("Granted {} to P{}", def.name, pid))
    }

    /// Clear all items from `pid`'s inventory.
    pub fn dev_clear_inventory(&mut self, pid: i32) -> usize {
        if !self.players.contains_key(&pid) {
            return 0;
        }
        let player = self.get_player(pid);
        let n = player.borrow().item_inventory.len();
        player.borrow_mut().item_inventory.clear();
        n
    }

    /// Return all equipped items on `unit` back to `pid`'s inventory.
    pub fn dev_unequip_all(&mut self, pid: i32, unit: &UnitRef) -> usize {
        if !self.players.contains_key(&pid) {
            return 0;
        }
        let items: Vec<_> = std::mem::take(&mut unit.borrow_mut().equipped_items);
        let n = items.len();
        if n > 0 {
            self.get_player(pid).borrow_mut().item_inventory.extend(items);
            self.dev_reconcile_player(pid);
        }
        n
    }

    /// Set `pid`'s health directly, reviving from elimination (or eliminating at 0 HP)
    /// while keeping `alive_players`, `elimination_order`, and `phase` consistent.
    pub fn dev_set_health(&mut self, pid: i32, hp: i32) -> Result<(), String> {
        self.ensure_player(pid)?;
        let hp = hp.max(0);
        self.get_player(pid).borrow_mut().health = hp;
        if hp > 0 {
            if self.alive_players.insert(pid) {
                self.elimination_order.retain(|&id| id != pid);
                if self.phase == PvPGamePhase::GAME_OVER && self.alive_players.len() >= 2 {
                    self.phase = PvPGamePhase::PREPARATION;
                }
            }
        } else if self.alive_players.remove(&pid) {
            if !self.elimination_order.contains(&pid) {
                self.elimination_order.push(pid);
            }
        }
        Ok(())
    }

    /// Set `pid`'s level (clamped to `1..=effective_max_level()`), resetting XP to 0
    /// and matching `max_units_on_board` to the new level.
    pub fn dev_set_level(&mut self, pid: i32, level: i32) -> Result<i32, String> {
        self.ensure_player(pid)?;
        let player = self.get_player(pid);
        let new_level = {
            let mut pb = player.borrow_mut();
            let cap = pb.effective_max_level().max(1);
            let clamped = level.clamp(1, cap);
            pb.level = clamped;
            pb.experience = 0;
            pb.max_units_on_board = clamped;
            clamped
        };
        self.dev_reconcile_player(pid);
        Ok(new_level)
    }

    /// Set `pid`'s win and loss streaks directly.
    pub fn dev_set_streaks(&mut self, pid: i32, win: i32, loss: i32) -> Result<(), String> {
        self.ensure_player(pid)?;
        let player = self.get_player(pid);
        let mut pb = player.borrow_mut();
        pb.win_streak = win.max(0);
        pb.loss_streak = loss.max(0);
        drop(pb);
        self.evaluate_unlocks(pid, false);
        Ok(())
    }

    /// Reroll `pid`'s shop for free.
    pub fn dev_free_reroll(&mut self, pid: i32, count_as_reroll: bool) -> Result<(), String> {
        self.ensure_player(pid)?;
        if count_as_reroll {
            let player = self.get_player(pid);
            let mut pb = player.borrow_mut();
            pb.rerolls_this_turn += 1;
            if self.current_round < self.params.stage1_rounds + 4 {
                *pb.trait_counters
                    .entry("early_rerolls".to_string())
                    .or_insert(0.0) += 1.0;
            }
        }
        self.return_shop_units_to_bag(pid);
        self.generate_shop_for_player(pid);
        self.evaluate_unlocks(pid, false);
        Ok(())
    }

    /// Toggle `pid`'s shop lock state; returns the new lock status.
    pub fn dev_toggle_shop_lock(&mut self, pid: i32) -> Result<bool, String> {
        self.ensure_player(pid)?;
        let locked = if self.locked_shops.contains(&pid) {
            self.locked_shops.remove(&pid);
            false
        } else {
            self.locked_shops.insert(pid);
            true
        };
        Ok(locked)
    }

    // ---- Phase S2: Flow, Unit Editor, and Combat Helpers ----

    /// Abort an in-progress `COMBAT` or `CAROUSEL` phase back to `PREPARATION`
    /// without applying HP damage, advancing the round, or ending the match.
    ///
    /// Note: `begin_combat_phase` clones prep units into combat engines rather
    /// than mutating their HP/mana/items directly, so prep unit rosters remain
    /// intact. However, it replaces `board.cells` and `board.players` with
    /// combat clones, so we restore every player's board cells directly without
    /// dropping units spawned past `max_units_on_board`. (Any pre-combat side
    /// effects such as `resolve_overflow_before_combat`, auto-picked choices,
    /// or `resolve_shop_card_draws` have already run before combat began.)
    pub fn dev_abort_combat(&mut self) -> bool {
        if self.phase != PvPGamePhase::COMBAT && self.phase != PvPGamePhase::CAROUSEL {
            return false;
        }
        self.combat_engines.clear();
        self.last_round_results.clear();
        self.current_pairings.clear();
        self.carousel_entries.clear();
        self.carousel_order.clear();
        self.carousel_next = 0;
        self.carousel_picks.clear();
        self.carousel_turn_elapsed = 0.0;
        self.carousel_picked = false;
        self.phase = PvPGamePhase::PREPARATION;

        let pids = self.all_player_ids();
        for pid in &pids {
            let player = self.get_player(*pid);
            let board = self.get_board(*pid);
            let team = player.borrow().team;
            {
                let mut b = board.borrow_mut();
                b.reset_board();
                b.players.insert(team, player.clone());
                b.players
                    .insert(team.opposite(), Player::new(0, team.opposite(), self.params.clone()));
            }
            let units: Vec<(Pos, UnitRef)> = player
                .borrow()
                .units_on_board
                .iter()
                .filter_map(|(&pos, u)| u.as_ref().map(|u| (pos, u.clone())))
                .collect();
            for (pos, u) in units {
                {
                    let mut ub = u.borrow_mut();
                    ub.position = Some(pos);
                    ub.initial_position = Some(pos);
                    ub.round_reset();
                    ub.team = team;
                }
                if let Some(cell) = board.borrow_mut().cells.get_mut(&pos) {
                    cell.place_unit(&u);
                }
            }
            let saved_overlays = player.borrow().hex_overlays.clone();
            self.dev_reconcile_player(*pid);
            player.borrow_mut().hex_overlays = saved_overlays;
        }
        self.action_log.push(format!(
            "[Round {}] [DEV] Aborted combat — returned to PREPARATION",
            self.current_round
        ));
        true
    }

    /// Set `current_round` directly (clamped to `1..=max_rounds`).
    pub fn dev_set_round(&mut self, round: i32) -> i32 {
        let cap = self.params.max_rounds.max(1);
        let clamped = round.clamp(1, cap);
        self.current_round = clamped;
        self.action_log
            .push(format!("[Round {}] [DEV] Jumped to round {clamped}", self.current_round));
        clamped
    }

    /// Set (or clear) the forced next combat pairing `(player1_id, player2_id, is_ghost)`.
    pub fn dev_set_forced_pairing(
        &mut self,
        pairing: Option<(i32, i32, bool)>,
    ) -> Result<(), String> {
        if let Some((p1, p2, _)) = pairing {
            self.ensure_player(p1)?;
            self.ensure_player(p2)?;
            if p1 == p2 {
                return Err("Cannot pair a player against themselves".into());
            }
            if !self.is_player_alive(p1) || !self.is_player_alive(p2) {
                return Err("Both players must be alive to force a pairing".into());
            }
        }
        self.dev_forced_pairing = pairing;
        Ok(())
    }

    /// Set a prep unit's star level (clamped to `1..=max_star_level`) and reconcile.
    pub fn dev_set_unit_star(
        &mut self,
        pid: i32,
        unit: &UnitRef,
        star: i32,
    ) -> Result<i32, String> {
        self.ensure_player(pid)?;
        let max_star = self.params.max_star_level.max(1);
        let target_star = star.clamp(1, max_star);
        {
            let mut ub = unit.borrow_mut();
            ub.level = target_star;
            ub.current_health = ub.get_max_health();
            if let Some(s) = &ub.base_stats.spell {
                s.borrow_mut().update_level(target_star);
            }
        }
        self.dev_reconcile_player(pid);
        Ok(target_star)
    }

    /// Clone a unit (type, star level, bonus traits, fresh copies of equipped items)
    /// onto `pid`'s bench or board.
    pub fn dev_clone_unit(
        &mut self,
        pid: i32,
        unit: &UnitRef,
        dest: SpawnDest,
    ) -> Result<UnitRef, String> {
        self.ensure_player(pid)?;
        if matches!(dest, SpawnDest::Shop) {
            return Err("Cloning directly into shop is not supported".into());
        }
        let (ut, rarity, star, bonus_traits, item_types) = {
            let ub = unit.borrow();
            (
                ub.unit_type,
                ub.rarity,
                ub.level,
                ub.bonus_traits.clone(),
                ub.equipped_items
                    .iter()
                    .map(|i| i.borrow().item_type)
                    .collect::<Vec<_>>(),
            )
        };
        let player = self.get_player(pid);
        let board = self.get_board(pid);
        let team = player.borrow().team;
        let clone = Unit::new(ut, rarity, team, self.params.clone());
        {
            let mut cb = clone.borrow_mut();
            cb.level = star.clamp(1, self.params.max_star_level.max(1));
            cb.current_health = cb.get_max_health();
            if let Some(s) = &cb.base_stats.spell {
                s.borrow_mut().update_level(cb.level);
            }
            cb.bonus_traits = bonus_traits;
            cb.equipped_items = item_types
                .into_iter()
                .map(|it| Rc::new(RefCell::new(Item::new(it))))
                .collect();
        }
        let placed = match dest {
            SpawnDest::Bench => {
                if player.borrow_mut().add_unit_to_bench(&clone, -1) {
                    true
                } else {
                    return Err("Bench is full".into());
                }
            }
            SpawnDest::Board { ignore_cap } => {
                let need = self.params.unit_board_slots(&ut);
                let cap_ok = {
                    let pb = player.borrow();
                    ignore_cap || pb.used_board_slots() + need <= pb.effective_max_units_on_board()
                };
                if !cap_ok {
                    return Err("Board unit cap reached".into());
                }
                let free_pos: Option<Pos> = {
                    let bb = board.borrow();
                    let mut found = None;
                    'outer: for y in 0..bb.height {
                        for x in 0..bb.width {
                            let pos = (x, y);
                            if bb.is_valid_initial_position(pos, team) && bb.is_empty_cell(pos) {
                                found = Some(pos);
                                break 'outer;
                            }
                        }
                    }
                    found
                };
                if let Some(pos) = free_pos {
                    {
                        let mut pb = player.borrow_mut();
                        pb.record_placed_from_bench(&clone);
                        pb.units_on_board.insert(pos, Some(clone.clone()));
                    }
                    board
                        .borrow_mut()
                        .cells
                        .get_mut(&pos)
                        .unwrap()
                        .place_unit(&clone);
                    true
                } else {
                    return Err("No empty board hex available".into());
                }
            }
            SpawnDest::Shop => unreachable!(),
        };
        if placed {
            self.dev_reconcile_player(pid);
        }
        Ok(clone)
    }

    /// Delete a specific unit from `pid`'s board or bench, returning its equipped
    /// items to `pid`'s inventory and optionally returning the unit to `unit_bag`.
    pub fn dev_delete_unit(
        &mut self,
        pid: i32,
        unit: &UnitRef,
        return_to_bag: bool,
    ) -> Result<bool, String> {
        self.ensure_player(pid)?;
        let player = self.get_player(pid);
        let board = self.get_board(pid);
        let team = player.borrow().team;

        let board_pos: Option<Pos> = player
            .borrow()
            .units_on_board
            .iter()
            .find_map(|(&pos, u)| {
                u.as_ref()
                    .filter(|x| Rc::ptr_eq(x, unit))
                    .map(|_| pos)
            });
        let removed = if let Some(pos) = board_pos {
            let from_cell = board.borrow_mut().remove_unit_from_cell(pos);
            let from_map = player.borrow_mut().units_on_board.remove(&pos).flatten();
            from_cell.or(from_map)
        } else {
            let bench_idx: Option<i32> = player.borrow().bench.iter().find_map(|(&idx, u)| {
                u.as_ref()
                    .filter(|x| Rc::ptr_eq(x, unit))
                    .map(|_| idx)
            });
            if let Some(idx) = bench_idx {
                let from_board = board.borrow_mut().remove_bench_unit(team, idx);
                from_board.or_else(|| player.borrow_mut().bench.insert(idx, None).flatten())
            } else {
                None
            }
        };
        if let Some(u) = removed {
            let items: Vec<_> = std::mem::take(&mut u.borrow_mut().equipped_items);
            player.borrow_mut().item_inventory.extend(items);
            if return_to_bag {
                self.unit_bag.return_unit(&u);
            }
            self.dev_reconcile_player(pid);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Toggle a bonus trait on `unit`; returns `true` if added, `false` if removed.
    pub fn dev_toggle_bonus_trait(
        &mut self,
        pid: i32,
        unit: &UnitRef,
        trait_type: TraitType,
    ) -> Result<bool, String> {
        self.ensure_player(pid)?;
        let added = {
            let mut ub = unit.borrow_mut();
            if let Some(idx) = ub.bonus_traits.iter().position(|&t| t == trait_type) {
                ub.bonus_traits.remove(idx);
                false
            } else {
                ub.bonus_traits.push(trait_type);
                true
            }
        };
        self.dev_reconcile_player(pid);
        Ok(added)
    }

    fn verify_combat_unit(&self, host_id: i32, unit: &UnitRef) -> Result<(), String> {
        if self.phase != PvPGamePhase::COMBAT {
            return Err("Not in COMBAT phase".into());
        }
        let engine = self
            .combat_engines
            .get(&host_id)
            .ok_or_else(|| format!("No combat engine for host P{host_id}"))?;
        let found_on_board = engine
            .board()
            .borrow()
            .cells
            .values()
            .any(|c| c.unit.as_ref().map(|u| Rc::ptr_eq(u, unit)).unwrap_or(false));
        let found_in_queue = engine.action_queue.iter().any(|a| Rc::ptr_eq(&a.unit, unit));
        if found_on_board || found_in_queue {
            Ok(())
        } else {
            // Also accept units still living in the combat players' rosters (e.g. off-cell).
            let in_p1 = engine
                .player1()
                .borrow()
                .units_on_board
                .values()
                .flatten()
                .any(|u| Rc::ptr_eq(u, unit));
            let in_p2 = engine
                .player2()
                .borrow()
                .units_on_board
                .values()
                .flatten()
                .any(|u| Rc::ptr_eq(u, unit));
            if in_p1 || in_p2 {
                Ok(())
            } else {
                Err("Selected unit is not active in this combat engine".into())
            }
        }
    }

    /// Set a combat unit's HP to `pct` (`0.0..=1.0`) of its max HP.
    pub fn dev_set_combat_unit_hp_pct(
        &mut self,
        host_id: i32,
        unit: &UnitRef,
        pct: f64,
    ) -> Result<f64, String> {
        self.verify_combat_unit(host_id, unit)?;
        let pct = pct.clamp(0.0, 1.0);
        let new_hp = {
            let mut ub = unit.borrow_mut();
            let max_hp = ub.get_max_health().max(1.0);
            let target = if pct <= 0.0 {
                0.0
            } else {
                (max_hp * pct).max(1.0).min(max_hp)
            };
            ub.current_health = target;
            target
        };
        Ok(new_hp)
    }

    /// Fill or zero a combat unit's mana.
    pub fn dev_set_combat_unit_mana(
        &mut self,
        host_id: i32,
        unit: &UnitRef,
        fill: bool,
    ) -> Result<f64, String> {
        self.verify_combat_unit(host_id, unit)?;
        let new_mana = {
            let mut ub = unit.borrow_mut();
            let target = if fill { ub.get_max_mana() } else { 0.0 };
            ub.current_mana = target;
            target
        };
        Ok(new_mana)
    }

    /// Immediately kill a combat unit, logging `UNIT_DIED` and removing it from
    /// its cell and pending action queue (mirroring `CombatEngine::cleanup_dead_units`).
    pub fn dev_kill_combat_unit(&mut self, host_id: i32, unit: &UnitRef) -> Result<(), String> {
        self.verify_combat_unit(host_id, unit)?;
        let engine = self
            .combat_engines
            .get_mut(&host_id)
            .ok_or_else(|| format!("No combat engine for host P{host_id}"))?;
        let (pos, planned, ut) = {
            let mut ub = unit.borrow_mut();
            ub.current_health = 0.0;
            (ub.position, ub.planned_position, ub.unit_type)
        };
        let mut ev = CombatEvent::new(engine.frame_number, CombatEventType::UNIT_DIED);
        ev.target = Some(unit.clone());
        ev.description = format!("{ut:?} is defeated! [DEV]");
        engine.combat_log.borrow_mut().push(ev);
        if let Some(p) = pos {
            engine.board().borrow_mut().remove_unit_from_cell(p);
        }
        if let Some(pp) = planned {
            engine.board().borrow_mut().remove_unit_from_cell(pp);
        }
        engine.action_queue.retain(|a| !Rc::ptr_eq(&a.unit, unit));
        Ok(())
    }

    /// Restore a combat unit to full HP and strip all active debuffs.
    pub fn dev_heal_and_cleanse_combat_unit(
        &mut self,
        host_id: i32,
        unit: &UnitRef,
    ) -> Result<usize, String> {
        self.verify_combat_unit(host_id, unit)?;
        let cleared = {
            let mut ub = unit.borrow_mut();
            ub.current_health = ub.get_max_health();
            let before = ub.active_status_effects.len();
            ub.active_status_effects.retain(|e| !e.is_debuff());
            before - ub.active_status_effects.len()
        };
        Ok(cleared)
    }

    // ---- Phase S3: State Inspector Helpers ----

    /// Insert or update a player's `trait_counters` entry.
    pub fn dev_set_trait_counter(
        &mut self,
        pid: i32,
        key: &str,
        value: f64,
    ) -> Result<(), String> {
        self.ensure_player(pid)?;
        let k = key.trim();
        if k.is_empty() {
            return Err("Counter key cannot be empty".into());
        }
        self.get_player(pid)
            .borrow_mut()
            .trait_counters
            .insert(k.to_string(), value);
        Ok(())
    }

    /// Remove a player's `trait_counters` entry.
    pub fn dev_remove_trait_counter(&mut self, pid: i32, key: &str) -> Result<bool, String> {
        self.ensure_player(pid)?;
        Ok(self
            .get_player(pid)
            .borrow_mut()
            .trait_counters
            .remove(key)
            .is_some())
    }

    /// Insert or remove a player flag.
    pub fn dev_set_flag(&mut self, pid: i32, flag: &str, present: bool) -> Result<(), String> {
        self.ensure_player(pid)?;
        let f = flag.trim();
        if f.is_empty() {
            return Err("Flag cannot be empty".into());
        }
        let player = self.get_player(pid);
        let mut pb = player.borrow_mut();
        if present {
            pb.flags.insert(f.to_string());
        } else {
            pb.flags.remove(f);
        }
        Ok(())
    }

    /// Toggle `params.enforce_unit_unlocks` live across the manager, shared bag,
    /// players, and existing units.
    pub fn dev_set_enforce_unit_unlocks(&mut self, enforce: bool) {
        let mut gp = self.params.clone_params();
        gp.enforce_unit_unlocks = enforce;
        let new_rc = Rc::new(gp);
        self.params = new_rc.clone();
        self.unit_bag.set_params(new_rc.clone());
        let pids = self.all_player_ids();
        for pid in pids {
            let player = self.get_player(pid);
            let mut pb = player.borrow_mut();
            pb.params = new_rc.clone();
            for u in pb.units_on_board.values().flatten() {
                u.borrow_mut().params = new_rc.clone();
            }
            for u in pb.bench.values().flatten() {
                u.borrow_mut().params = new_rc.clone();
            }
            for u in pb.shop_units.iter().flatten() {
                u.borrow_mut().params = new_rc.clone();
            }
        }
    }

    /// Unlock all unlockable units for `pid`.
    pub fn dev_unlock_all_units(&mut self, pid: i32) -> Result<usize, String> {
        self.ensure_player(pid)?;
        let unlockables: Vec<UnitType> = self
            .params
            .units
            .iter()
            .filter_map(|(&ut, e)| e.unlockable.then_some(ut))
            .collect();
        let n = unlockables.len();
        let player = self.get_player(pid);
        let mut pb = player.borrow_mut();
        for ut in unlockables {
            pb.unlocked_units.insert(ut);
        }
        Ok(n)
    }

    /// Clear all unlocked units for `pid`.
    pub fn dev_lock_all_units(&mut self, pid: i32) -> Result<(), String> {
        self.ensure_player(pid)?;
        self.get_player(pid).borrow_mut().unlocked_units.clear();
        Ok(())
    }

    /// Set a hex overlay tag at `pos` for `pid`. Does not run trait overlay
    /// reconciliation so manually placed overlays (e.g. `spotlight_hex`) persist.
    pub fn dev_set_hex_overlay(
        &mut self,
        pid: i32,
        pos: Pos,
        tag: &str,
    ) -> Result<(), String> {
        self.ensure_player(pid)?;
        let t = tag.trim();
        if t.is_empty() {
            return Err("Overlay tag cannot be empty".into());
        }
        let (w, h) = self.get_board(pid).borrow().size;
        if pos.0 < 0 || pos.1 < 0 || pos.0 >= w || pos.1 >= h {
            return Err(format!("Hex ({}, {}) is out of bounds ({w}x{h})", pos.0, pos.1));
        }
        self.get_player(pid)
            .borrow_mut()
            .hex_overlays
            .insert(pos, t.to_string());
        Ok(())
    }

    /// Remove a hex overlay at `pos` for `pid`.
    pub fn dev_remove_hex_overlay(&mut self, pid: i32, pos: Pos) -> Result<bool, String> {
        self.ensure_player(pid)?;
        let removed = self
            .get_player(pid)
            .borrow_mut()
            .hex_overlays
            .remove(&pos)
            .is_some();
        Ok(removed)
    }

    /// Reconcile every player in sorted id order.
    pub fn dev_reconcile_all(&mut self) {
        let pids = self.all_player_ids();
        for pid in pids {
            self.dev_reconcile_player(pid);
        }
    }
}
