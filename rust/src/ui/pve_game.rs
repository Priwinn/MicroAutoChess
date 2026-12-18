//! Playable PvE game controller (used by the egui binary in
//! `src/bin/pve_ui.rs`). Mirrors the C# Avalonia PvE flow: budget from the
//! round manager, spawn-button buying, click-to-place, frame-stepped combat
//! with pause/speed, advance-on-win / retry-on-loss, victory at the end.

use std::rc::Rc;

use crate::combat::CombatEngine;
use crate::params::GameParams;
use crate::player::Player;
use crate::pve::{levels, LevelConfig, PvERoundManager};
use crate::types::{Team, UnitType};
use crate::{BoardRef, PlayerRef, Pos, UnitRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PvEPhase {
    Preparation,
    Combat,
    GameWon,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Selection {
    Bench(i32),
    Board(Pos),
}

#[derive(Clone, Debug)]
pub struct UnitItemDetail {
    pub item_type: crate::items::ItemType,
    pub symbol: String,
    pub name: String,
    pub description: String,
}

/// Snapshot of everything the C# pinned tooltip shows for a unit.
#[derive(Clone, Debug)]
pub struct UnitDetail {
    pub unit_type: UnitType,
    pub level: i32,
    pub rarity: crate::types::UnitRarity,
    pub team: Team,
    pub trait_names: Vec<String>,
    pub current_health: f64,
    pub max_health: f64,
    pub shield_total: f64,
    pub current_mana: f64,
    pub max_mana: f64,
    pub basic_ad: f64,
    /// AD stat on the 100 scale (100 = 100%), incl. buffs/items.
    pub ad: f64,
    /// Effective basic-attack damage (basicAD * AD / 100).
    pub attack_damage: f64,
    pub attack_speed: f64,
    /// SP stat on the 100 scale (100 = 100%), incl. buffs/items.
    pub spell_power: f64,
    pub range_base: f64,
    pub defense: f64,
    pub resistance: f64,
    pub crit_rate: f64,
    pub crit_dmg: f64,
    pub spell_name: String,
    pub spell_description: String,
    pub spell_rich_description: Vec<crate::spells::RichSpan>,
    pub items: Vec<UnitItemDetail>,
}

/// AD/SP bonus in percentage points over the 100 baseline
/// (100 -> 0, 120 -> 20, 80 -> -20), for tooltip display (`SP: 20`).
pub fn spell_power_bonus(spell_power: f64) -> i32 {
    spell_power.round() as i32 - 100
}

#[derive(Clone, Debug, Default)]
pub struct DamageBreakdown {
    pub physical: f64,
    pub magical: f64,
    pub true_dmg: f64,
}

impl DamageBreakdown {
    pub fn total(&self) -> f64 {
        self.physical + self.magical + self.true_dmg
    }
    fn add(&mut self, dmg_type: Option<crate::types::DamageType>, amount: f64) {
        match dmg_type {
            Some(crate::types::DamageType::PHYSICAL) => self.physical += amount,
            Some(crate::types::DamageType::MAGICAL) => self.magical += amount,
            _ => self.true_dmg += amount,
        }
    }
}

/// Per-unit damage accounting for the meter panel (C# DamageDone/Taken/Mitigated).
#[derive(Clone, Debug, Default)]
pub struct DamageStats {
    pub done: std::collections::HashMap<i32, DamageBreakdown>,
    pub taken: std::collections::HashMap<i32, DamageBreakdown>,
    pub mitigated: std::collections::HashMap<i32, DamageBreakdown>,
    /// unit id -> (symbol, team)
    pub info: std::collections::HashMap<i32, (String, Team)>,
}

impl DamageStats {
    pub fn from_events(events: &[crate::combat::CombatEvent]) -> Self {
        let mut stats = DamageStats::default();
        for ev in events {
            if ev.event_type != crate::types::CombatEventType::DAMAGE_DEALT
                && ev.event_type != crate::types::CombatEventType::HEALING_DONE
            {
                continue;
            }
            if ev.damage <= 0.0 {
                continue;
            }
            if let Some(src) = &ev.source {
                let (sid, sym, team) = {
                    let b = src.borrow();
                    (b.id, b.params.unit_symbol(&b.unit_type).to_string(), b.team)
                };
                stats.info.insert(sid, (sym, team));
                stats.done.entry(sid).or_default().add(ev.dmg_type, ev.damage);
            }
            if let Some(tgt) = &ev.target {
                let (tid, sym, team) = {
                    let b = tgt.borrow();
                    (b.id, b.params.unit_symbol(&b.unit_type).to_string(), b.team)
                };
                stats.info.insert(tid, (sym, team));
                stats.taken.entry(tid).or_default().add(ev.dmg_type, ev.damage);
                stats.mitigated.entry(tid).or_default().add(ev.dmg_type, ev.damage_mitigated);
            }
        }
        stats
    }

    pub fn for_tab(&self, tab: usize) -> &std::collections::HashMap<i32, DamageBreakdown> {
        match tab {
            1 => &self.taken,
            2 => &self.mitigated,
            _ => &self.done,
        }
    }
}

pub fn display_name_for(ut: UnitType, params: &GameParams) -> &str {
    params.unit_name(&ut)
}

/// PvE spawn-button roster derived from config: shop-eligible units of the
/// COMMON rarity in shop order (falls back to all shoppable/all configured
/// units when a custom config has no COMMON entries).
pub fn spawn_types(params: &GameParams) -> Vec<UnitType> {
    let all = params.shoppable_unit_types();
    let mut common: Vec<UnitType> = all
        .iter()
        .copied()
        .filter(|ut| {
            params.units.get(ut).and_then(|e| e.rarity) == Some(crate::types::UnitRarity::COMMON)
        })
        .collect();
    if common.is_empty() {
        common = all;
    }
    if common.is_empty() {
        common = params.unit_types();
    }
    common
}

pub struct PvEGame {
    pub manager: PvERoundManager,
    pub board: BoardRef,
    pub enemy: PlayerRef,
    pub player: PlayerRef,
    pub engine: Option<CombatEngine>,
    pub phase: PvEPhase,
    pub selected: Option<Selection>,
    pub paused: bool,
    /// Combat frames per second at speed 1x.
    pub fps: f64,
    accum: f64,
    pub combat_seed: i32,
    pub last_message: String,
    /// Damage accounting from the most recent finished combat (meter panel).
    pub last_damage_stats: Option<DamageStats>,
    params: Rc<GameParams>,
}

impl PvEGame {
    pub fn new() -> Self {
        Self::new_with_levels(levels(), GameParams::default())
    }

    pub fn new_with_levels(levels: Vec<LevelConfig>, gp: GameParams) -> Self {
        let params = Rc::new(gp);
        let engine_fps = params.engine_fps;
        let mut game = PvEGame {
            manager: PvERoundManager::from_levels(levels, 0, Some(params.clone())),
            board: Rc::new(std::cell::RefCell::new(crate::board::Board::new(
                crate::board::BoardKind::Hex,
                (7, 8),
            ))),
            enemy: Player::new(1, Team::TEAM_1, params.clone()),
            player: Player::new(2, Team::TEAM_2, params.clone()),
            engine: None,
            phase: PvEPhase::Preparation,
            selected: None,
            paused: true,
            fps: engine_fps,
            accum: 0.0,
            combat_seed: 42,
            last_message: String::new(),
            last_damage_stats: None,
            params,
        };
        game.setup_current_round();
        game
    }

    fn setup_current_round(&mut self) {
        let (board, enemy_units, _) = self.manager.setup_round().expect("level setup");
        self.board = board;
        self.enemy = Player::new(1, Team::TEAM_1, self.params.clone());
        self.player = Player::new(2, Team::TEAM_2, self.params.clone());
        {
            let mut e = self.enemy.borrow_mut();
            for u in &enemy_units {
                if let Some(pos) = u.borrow().position {
                    e.units_on_board.insert(pos, Some(u.clone()));
                }
            }
        }
        {
            let mut b = self.board.borrow_mut();
            b.players.insert(Team::TEAM_1, self.enemy.clone());
            b.players.insert(Team::TEAM_2, self.player.clone());
        }
        self.engine = None;
        self.phase = PvEPhase::Preparation;
        self.selected = None;
        self.paused = true;
        self.accum = 0.0;
    }

    pub fn restart(&mut self) {
        let levels = levels();
        self.manager = PvERoundManager::from_levels(levels, 0, Some(self.params.clone()));
        self.setup_current_round();
        self.last_message.clear();
    }

    pub fn params(&self) -> &Rc<GameParams> {
        &self.params
    }

    pub fn spawn_types(&self) -> Vec<UnitType> {
        spawn_types(&self.params)
    }

    pub fn spawn_cost(&self, ut: UnitType) -> i32 {
        let rarity = self
            .params
            .units
            .get(&ut)
            .and_then(|u| u.rarity)
            .unwrap_or(crate::types::UnitRarity::COMMON);
        rarity as i32
    }

    pub fn can_buy(&self, ut: UnitType) -> bool {
        self.phase == PvEPhase::Preparation
            && self.manager.player_budget >= self.spawn_cost(ut)
            && self.player.borrow().bench.values().filter(|u| u.is_some()).count()
                < self.params.bench_size as usize
    }

    pub fn buy(&mut self, ut: UnitType) -> bool {
        if self.phase != PvEPhase::Preparation {
            self.last_message = "Can only buy during preparation.".into();
            return false;
        }
        let cost = self.spawn_cost(ut);
        if self.manager.player_budget < cost {
            self.last_message = "Not enough budget.".into();
            return false;
        }
        if self.player.borrow().bench.values().filter(|u| u.is_some()).count()
            >= self.params.bench_size as usize
        {
            self.last_message = "Bench is full.".into();
            return false;
        }
        let rarity = self
            .params
            .units
            .get(&ut)
            .and_then(|u| u.rarity)
            .unwrap_or(crate::types::UnitRarity::COMMON);
        let unit = crate::unit::Unit::new(ut, rarity, Team::TEAM_2, self.params.clone());
        let placed = self.board.borrow_mut().add_bench_unit(Team::TEAM_2, &unit, -1);
        if !placed {
            self.last_message = "Bench is full.".into();
            return false;
        }
        self.manager.player_budget -= cost;
        self.last_message = format!("Bought {ut:?} for {cost} gold.");
        true
    }

    fn bench_pos(&self, bench_index: i32) -> Pos {
        (-(Team::TEAM_2 as i32), bench_index)
    }

    /// Move the currently selected unit to a board cell (click-to-place and
    /// drag-and-drop share this). Returns whether the move succeeded.
    /// Failure messages distinguish the actual reason: wrong half, board
    /// full (level capacity), or a generic invalid move.
    pub fn move_selected_to_board(&mut self, pos: Pos) -> bool {
        if self.phase != PvEPhase::Preparation {
            return false;
        }
        let Some(sel) = self.selected else { return false };
        let from = match sel {
            Selection::Bench(idx) => self.bench_pos(idx),
            Selection::Board(p) => p,
        };
        if !self.board.borrow().is_valid_initial_position(pos, Team::TEAM_2) {
            self.selected = None;
            self.last_message =
                "Invalid cell — units can only be placed in your half (bottom rows).".into();
            return false;
        }
        if from == pos {
            self.selected = None;
            self.last_message = "Unit is already there.".into();
            return false;
        }
        if matches!(sel, Selection::Bench(_)) {
            let (dest_empty, count, max_units) = {
                let board = self.board.borrow();
                let p = self.player.borrow();
                (
                    board.is_empty_cell(pos),
                    p.units_on_board.values().filter(|u| u.is_some()).count() as i32,
                    p.effective_max_units_on_board(),
                )
            };
            if dest_empty && count >= max_units {
                self.selected = None;
                self.last_message = format!(
                    "Board is full ({count}/{max_units}) — buy XP to raise your level."
                );
                return false;
            }
        }
        let moved = self.board.borrow_mut().player_move_unit(from, pos, Team::TEAM_2);
        self.selected = None;
        self.last_message = if moved {
            "Unit moved.".into()
        } else {
            "Move failed.".into()
        };
        moved
    }

    /// Move the currently selected unit to a bench slot (board->bench and
    /// bench->bench), used by click and drag-and-drop alike.
    pub fn move_selected_to_bench(&mut self, bench_index: i32) -> bool {
        if self.phase != PvEPhase::Preparation {
            return false;
        }
        let Some(sel) = self.selected else { return false };
        let from = match sel {
            Selection::Bench(idx) => self.bench_pos(idx),
            Selection::Board(p) => p,
        };
        let to = self.bench_pos(bench_index);
        let moved = self.board.borrow_mut().player_move_unit(from, to, Team::TEAM_2);
        self.selected = None;
        self.last_message = if moved {
            "Unit benched.".into()
        } else {
            "Move failed.".into()
        };
        moved
    }

    pub fn click_board_cell(&mut self, pos: Pos) {
        if self.phase != PvEPhase::Preparation {
            return;
        }
        if self.selected.is_some() {
            self.move_selected_to_board(pos);
            return;
        }
        // Select own unit on this cell, if any.
        let own = self
            .board
            .borrow()
            .cell_unit(pos)
            .map(|u| u.borrow().team == Team::TEAM_2)
            .unwrap_or(false);
        self.selected = if own { Some(Selection::Board(pos)) } else { None };
    }

    pub fn click_bench(&mut self, bench_index: i32) {
        if self.phase != PvEPhase::Preparation {
            return;
        }
        if let Some(Selection::Board(_)) = self.selected {
            self.move_selected_to_bench(bench_index);
            return;
        }
        let has_unit = self
            .player
            .borrow()
            .bench
            .get(&bench_index)
            .cloned()
            .flatten()
            .is_some();
        self.selected = if has_unit {
            if self.selected == Some(Selection::Bench(bench_index)) {
                None
            } else {
                Some(Selection::Bench(bench_index))
            }
        } else {
            None
        };
    }

    /// Pinned-tooltip detail snapshot for a unit (C# DrawPinnedTooltipInPanel fields).
    pub fn unit_detail(&self, unit: &crate::UnitRef) -> UnitDetail {
        unit_detail_for(&self.params, unit)
    }
}

/// Shared detail snapshot used by the PvE and PvP UIs.
pub fn unit_detail_for(params: &Rc<GameParams>, unit: &crate::UnitRef) -> UnitDetail {
        let (ut, level, rarity, team, cur_hp, cur_mana, shield_total, items_raw) = {
            let b = unit.borrow();
            let shield: f64 = b
                .active_status_effects
                .iter()
                .filter(|e| e.effect_type == crate::types::StatusEffectType::SHIELD && e.shield_amount > 0.0)
                .map(|e| e.shield_amount)
                .sum();
            (
                b.unit_type,
                b.level,
                b.rarity,
                b.team,
                b.current_health,
                b.current_mana,
                shield,
                b.equipped_items.clone(),
            )
        };
        let (max_hp, basic_ad, ad, attack_damage, attack_speed, defense, resistance) = {
            let b = unit.borrow();
            (
                b.get_max_health(),
                b.get_basic_ad(),
                b.get_ad(),
                b.get_attack_damage(),
                b.get_attack_speed(),
                b.get_defense(),
                b.get_resistance(),
            )
        };
        let (max_mana, spell_power, range_base, crit_rate, crit_dmg, spell_name, spell_desc, spell_rich_desc) = {
            let b = unit.borrow();
            match &b.base_stats.spell {
                Some(s) => {
                    let sb = s.borrow();
                    (
                        b.base_stats.max_mana,
                        b.get_spell_power(),
                        b.base_stats.range,
                        b.get_crit_rate(),
                        b.get_crit_dmg(),
                        sb.name.clone(),
                        sb.description_for_unit(&b),
                        sb.rich_description_for_unit(&b),
                    )
                }
                None => (
                    b.base_stats.max_mana,
                    b.get_spell_power(),
                    b.base_stats.range,
                    b.get_crit_rate(),
                    b.get_crit_dmg(),
                    "No Spell".to_string(),
                    "No description available.".to_string(),
                    vec![crate::spells::RichSpan {
                        text: "No description available.".to_string(),
                        kind: crate::spells::SpanKind::Plain,
                        bold: false,
                    }],
                ),
            }
        };
        let defs = crate::traits::get_definitions(Some(params));
        let trait_names: Vec<String> = crate::unit::Unit::get_traits(ut, Some(params))
            .iter()
            .filter_map(|t| defs.get(t).map(|d| d.name.clone()))
            .collect();
        let items: Vec<UnitItemDetail> = items_raw
            .iter()
            .map(|it| {
                let def = it.borrow().get_definition(Some(params));
                UnitItemDetail {
                    item_type: def.item_type,
                    symbol: def.symbol.clone(),
                    name: def.name.clone(),
                    description: def.description.clone(),
                }
            })
            .collect();
        UnitDetail {
            unit_type: ut,
            level,
            rarity,
            team,
            trait_names,
            current_health: cur_hp,
            max_health: max_hp,
            shield_total,
            current_mana: cur_mana,
            max_mana,
            basic_ad,
            ad,
            attack_damage,
            attack_speed,
            spell_power,
            range_base,
            defense,
            resistance,
            crit_rate,
            crit_dmg,
            spell_name,
            spell_description: spell_desc,
            spell_rich_description: spell_rich_desc,
            items,
        }
}

impl PvEGame {
    /// Your team's trait summaries (combat snapshot when available, else live).
    pub fn player_traits(&self) -> Vec<crate::traits::TraitSummary> {
        if let Some(engine) = &self.engine {
            if let Some(s) = engine.trait_snapshots.get(&Team::TEAM_2) {
                return s.clone();
            }
        }
        let units: Vec<crate::UnitRef> = self.player.borrow().units_on_board.values().flatten().cloned().collect();
        crate::traits::get_trait_summary(&units, Some(&self.params))
    }

    /// Enemy team's trait summaries (combat snapshot when available, else live).
    pub fn enemy_traits(&self) -> Vec<crate::traits::TraitSummary> {
        if let Some(engine) = &self.engine {
            if let Some(s) = engine.trait_snapshots.get(&Team::TEAM_1) {
                return s.clone();
            }
        }
        let units: Vec<crate::UnitRef> = self.enemy.borrow().units_on_board.values().flatten().cloned().collect();
        crate::traits::get_trait_summary(&units, Some(&self.params))
    }

    pub fn selected_unit_ref(&self) -> Option<crate::UnitRef> {
        match self.selected {
            Some(Selection::Bench(i)) => self.player.borrow().bench.get(&i).cloned().flatten(),
            Some(Selection::Board(pos)) => self.board.borrow().cell_unit(pos),
            None => None,
        }
    }

    pub fn sell_selected(&mut self) -> bool {
        if self.phase != PvEPhase::Preparation {
            return false;
        }
        let Some(unit) = self.selected_unit_ref() else { return false };
        let refund = unit.borrow().get_sell_value();
        let pos = unit.borrow().position;
        match self.selected {
            Some(Selection::Board(p)) => {
                self.board.borrow_mut().remove_unit_from_cell(p);
            }
            Some(Selection::Bench(i)) => {
                self.player.borrow_mut().bench.insert(i, None);
            }
            None => return false,
        }
        let _ = pos;
        self.player.borrow_mut().remove_unit(&unit);
        self.manager.add_budget(refund);
        self.selected = None;
        self.last_message = format!("Sold for {refund} gold.");
        true
    }

    pub fn start_combat(&mut self) {
        if self.phase != PvEPhase::Preparation {
            return;
        }
        // Snapshot prep placements so post-combat restore can return units
        // to their own-half cells instead of combat-end positions.
        {
            let units: Vec<UnitRef> = self.player.borrow().units_on_board.values().flatten().cloned().collect();
            for u in &units {
                let pos = u.borrow().position;
                u.borrow_mut().initial_position = pos;
            }
        }
        let engine = CombatEngine::new(
            self.board.clone(),
            self.enemy.clone(),
            self.player.clone(),
            Some(self.combat_seed),
            None,
            Some(self.params.clone()),
        );
        self.engine = Some(engine);
        self.phase = PvEPhase::Combat;
        self.paused = false;
        self.accum = 0.0;
        self.selected = None;
        self.last_message = "Combat started!".into();
    }

    fn team_alive(&self, team: Team) -> bool {
        self.board
            .borrow()
            .get_units_by_team(team)
            .iter()
            .any(|u| u.borrow().is_alive())
    }

    /// Advance combat by elapsed seconds (ignored outside Combat/unpaused).
    /// Returns true while combat is still running afterward.
    pub fn update(&mut self, dt_secs: f64) -> bool {
        if self.phase != PvEPhase::Combat || self.paused {
            return self.phase == PvEPhase::Combat;
        }
        self.accum += dt_secs * self.fps;
        while self.accum >= 1.0 {
            self.accum -= 1.0;
            let frame_done = {
                let Some(engine) = self.engine.as_mut() else { return false };
                engine.execute_delayed_frame();
                engine.frame_number >= engine.max_frames
            };
            let done = frame_done
                || !self.team_alive(Team::TEAM_1)
                || !self.team_alive(Team::TEAM_2);
            if done {
                self.finish_combat();
                return false;
            }
        }
        true
    }

    /// Damage stats for the meter panel: live from the running combat log,
    /// otherwise the last finished combat's accounting.
    pub fn current_damage_stats(&self) -> DamageStats {
        if let Some(engine) = &self.engine {
            DamageStats::from_events(&engine.combat_log.borrow())
        } else {
            self.last_damage_stats.clone().unwrap_or_default()
        }
    }

    fn finish_combat(&mut self) {
        let player_alive = self.team_alive(Team::TEAM_2);
        let enemy_alive = self.team_alive(Team::TEAM_1);
        if let Some(engine) = &self.engine {
            self.last_damage_stats = Some(DamageStats::from_events(&engine.combat_log.borrow()));
        }
        // Engine intentionally retained after finish so the UI can play out
        // in-flight planned animations on a local clock; replaced by the
        // next start_combat.
        if player_alive && !enemy_alive {
            if self.manager.advance_round() {
                self.manager.apply_round_to_board(&self.board, &self.enemy, &self.player);
                self.phase = PvEPhase::Preparation;
                self.paused = true;
                self.last_message = format!(
                    "Level cleared! Next level (budget {}).",
                    self.manager.player_budget
                );
            } else {
                self.phase = PvEPhase::GameWon;
                self.last_message = "VICTORY! All levels cleared.".into();
            }
        } else {
            // Loss (or mutual wipe): retry the same round with restored units.
            self.manager.apply_round_to_board(&self.board, &self.enemy, &self.player);
            self.phase = PvEPhase::Preparation;
            self.paused = true;
            self.last_message = "Defeated — try again!".into();
        }
        self.selected = None;
    }

    /// Fractional progress through the current engine frame (for C#-style
    /// planned-action interpolation: t = (frame + progress - planned) /
    /// (resolution - planned)).
    pub fn sim_progress(&self) -> f64 {
        self.accum.fract()
    }

    pub fn engine_frame(&self) -> i32 {
        self.engine.as_ref().map(|e| e.frame_number).unwrap_or(0)
    }

    pub fn toggle_pause(&mut self) {
        if self.phase == PvEPhase::Combat {
            self.paused = !self.paused;
        }
    }

    pub fn cycle_speed(&mut self) {
        let base = self.params.engine_fps.max(1.0);
        self.fps = if (self.fps - base * 0.5).abs() < 1e-6 {
            base
        } else if (self.fps - base).abs() < 1e-6 {
            base * 2.0
        } else if (self.fps - base * 2.0).abs() < 1e-6 {
            base * 4.0
        } else {
            base * 0.5
        };
    }

    /// C# speed buttons: double/halve engine fps, clamped to [1, max(80, 8x base)].
    pub fn speed_up(&mut self) {
        let max_fps = (self.params.engine_fps.max(1.0) * 8.0).max(80.0);
        self.fps = (self.fps * 2.0).min(max_fps);
    }

    pub fn speed_down(&mut self) {
        self.fps = (self.fps / 2.0).max(1.0);
    }
}
