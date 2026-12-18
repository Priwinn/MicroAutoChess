//! Developer/sandbox mutation helpers on [`PvPGameManager`].
//!
//! Kept strictly outside the `dto` / `agent_api` / `rl_host` protocol so
//! external AI/RL agents and replay schemas cannot invoke cheat actions.

use std::cell::RefCell;
use std::rc::Rc;

use crate::dto::{PlayerAction, PlayerActionType};
use crate::items::{Item, ItemType};
use crate::manager::PvPGameManager;
use crate::traits;
use crate::types::{PvPGamePhase, UnitRarity, UnitType};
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
}
