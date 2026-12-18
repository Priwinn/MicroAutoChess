use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::bag::{MatchPairing, PvPMatchmaker, SharedUnitBag};
use crate::board::{Board, BoardCell, BoardKind};
use crate::combat::CombatEngine;
use crate::dto::{CombatResult, PlayerAction, PlayerActionResult, PlayerActionType, PlayerGameState};
use crate::items::{basic_item_types, Item, ItemType};
use crate::params::GameParams;
use crate::player::Player;
use crate::rng::DeterministicRandom;
use crate::traits;
use crate::types::{PvPGamePhase, Team, UnitRarity, UnitType};
use crate::unit::Unit;
use crate::{BoardRef, ItemRef, PlayerRef, Pos, UnitRef};

pub fn action_display(action: &PlayerAction) -> String {
    match action.action_type {
        PlayerActionType::BUY_UNIT => format!("Player {}: BUY slot {:?}", action.player_id, action.shop_index),
        PlayerActionType::SELL_UNIT => format!(
            "Player {}: SELL {:?}",
            action.player_id,
            action.target_unit.as_ref().map(|u| u.borrow().unit_type)
        ),
        PlayerActionType::REROLL_SHOP => format!("Player {}: REROLL", action.player_id),
        PlayerActionType::MOVE_UNIT => format!(
            "Player {}: MOVE {:?} → {:?}",
            action.player_id, action.from_position, action.to_position
        ),
        PlayerActionType::BUY_EXPERIENCE => format!("Player {}: BUY XP", action.player_id),
        PlayerActionType::LOCK_SHOP => format!("Player {}: LOCK SHOP", action.player_id),
        PlayerActionType::EQUIP_ITEM => format!(
            "Player {}: EQUIP {:?} on {:?}",
            action.player_id,
            action.equip_item.as_ref().map(|i| i.borrow().item_type),
            action.equip_target_unit.as_ref().map(|u| u.borrow().unit_type)
        ),
        PlayerActionType::PICK_CHOICE => format!("Player {}: PICK_CHOICE {:?}", action.player_id, action.choice_index),
        PlayerActionType::SET_MIXER => format!("Player {}: SET_MIXER {:?}", action.player_id, action.mixer_allocation),
    }
}

/// One carousel draft entry: a champion holding an item (auto-battler x-4 round).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CarouselEntry {
    pub unit_type: UnitType,
    pub rarity: UnitRarity,
    pub item: Option<ItemType>,
}

impl CarouselEntry {
    pub fn cost(&self) -> i32 {
        self.rarity as i32
    }
    /// Draft value score for bot picks: champion cost dominates, full items
    /// beat components.
    pub fn score(&self) -> i32 {
        let item_score = match self.item {
            // Non-component items are combined (full) items: worth more.
            Some(it) if !basic_item_types().contains(&it) => 3,
            Some(_) => 1,
            None => 0,
        };
        self.cost() * 10 + item_score
    }
}

/// Best carousel entry index for a bot pick (highest score, lowest index on ties).
pub fn best_carousel_entry(entries: &[CarouselEntry]) -> usize {
    entries
        .iter()
        .enumerate()
        .max_by(|(ia, a), (ib, b)| a.score().cmp(&b.score()).then_with(|| ib.cmp(ia)))
        .map(|(i, _)| i)
        .unwrap_or(0)
}

pub struct PvPGameManager {
    pub params: Rc<GameParams>,
    pub master_seed: Option<i32>,
    pub phase: PvPGamePhase,
    pub current_round: i32,
    pub(crate) players: HashMap<i32, PlayerRef>,
    pub(crate) boards: HashMap<i32, BoardRef>,
    pub(crate) alive_players: HashSet<i32>,
    pub(crate) locked_shops: HashSet<i32>,
    pub(crate) elimination_order: Vec<i32>,
    action_queues: HashMap<i32, VecDeque<PlayerAction>>,
    last_action_results: HashMap<i32, Option<PlayerActionResult>>,
    phase_start_time: Instant,
    pub unit_bag: SharedUnitBag,
    matchmaker: PvPMatchmaker,
    pub(crate) rng: DeterministicRandom,
    pub(crate) last_round_results: Vec<CombatResult>,
    pub(crate) current_pairings: Vec<MatchPairing>,
    pub(crate) combat_engines: HashMap<i32, CombatEngine>,
    pub(crate) carousel_entries: Vec<CarouselEntry>,
    pub(crate) carousel_order: Vec<i32>,
    pub(crate) carousel_next: usize,
    pub(crate) carousel_picks: Vec<(i32, CarouselEntry)>,
    pub(crate) carousel_turn_elapsed: f64,
    pub(crate) carousel_picked: bool,
    /// Sandbox-only: when true, combat losses deal 0 damage so players are not eliminated.
    pub dev_god_mode: bool,
    /// Sandbox-only: optional forced next pairing `(player1_id, player2_id, is_ghost)`.
    /// Consumed once applied in `begin_combat_phase`.
    pub dev_forced_pairing: Option<(i32, i32, bool)>,
    pub(crate) action_log: Vec<String>,
}

/// Bench-full star-up purchase calculation: if buying `need` copies of a
/// level-1 shop unit would complete a 3-copy merge with the copies already
/// owned (board+bench), returns how many copies to auto-buy (clicking one
/// slot buys all needed). `None` when no merge can complete — buying cannot
/// free bench space. Merges disabled in params always return `None`.
pub fn starup_buy_count(params: &GameParams, owned_l1: i32, shop_copies: i32) -> Option<i32> {
    if !params.unit_level_up || owned_l1 >= 3 || owned_l1 < 0 {
        return None;
    }
    let need = 3 - owned_l1;
    if shop_copies >= need {
        Some(need)
    } else {
        None
    }
}

/// Monster formation for a PvE round from `player_team`'s perspective:
/// (unit type, level, position) placed on the opposite home half in
/// `get_initial_positions` order. Empty on PvP rounds. Shared by combat
/// setup and the UI prep preview so the fight matches the preview.
pub fn pve_monster_formation(
    params: &GameParams,
    board: &Board,
    player_team: Team,
    round: i32,
) -> Vec<(UnitType, i32, Pos)> {
    if !params.is_pve_round(round) {
        return Vec::new();
    }
    let tier = &params.pve_rounds[params.pve_tier_for_round(round)];
    let positions = board.get_initial_positions(player_team.opposite());
    let mut iter = positions.iter();
    let mut out = Vec::new();
    for spawn in &tier.monsters {
        for _ in 0..spawn.count {
            match iter.next() {
                Some(pos) => out.push((spawn.unit_type, spawn.level, *pos)),
                None => break,
            }
        }
    }
    out
}

impl PvPGameManager {
    /// Empty board built directly from the manager's params. Avoids
    /// `Board::new`'s throwaway default-config dummy players: every seat here
    /// immediately replaces both team entries, so `Board::new`'s per-seat
    /// `default_params().clone_params()` JSON/YAML round-trip is wasted.
    fn empty_board(params: &GameParams) -> Board {
        let kind = BoardKind::from_name(&params.board_type);
        let (w, h) = params.board_size;
        let mut cells = BTreeMap::new();
        for x in 0..w {
            for y in 0..h {
                cells.insert((x, y), BoardCell::new((x, y)));
            }
        }
        Board {
            kind,
            width: w,
            height: h,
            size: params.board_size,
            bench_size: params.bench_size,
            cells,
            range_offset: kind.range_offset(),
            players: HashMap::new(),
        }
    }

    pub fn new(player_count: i32, game_params: Option<Rc<GameParams>>, master_seed: Option<i32>) -> Self {
        assert!(player_count >= 2, "Need at least 2 players");
        let mut params = game_params.unwrap_or_else(crate::params::default_params);
        let mut rng = DeterministicRandom::new(master_seed.unwrap_or(0));
        if let Some(rta) = params.random_trait_assignment.clone() {
            if !rta.trait_key.is_empty() && rta.count > 0 {
                let tt = traits::TraitType::new(&rta.trait_key);
                let mut cloned = params.clone_params();
                let mut pool: Vec<crate::types::UnitType> = cloned
                    .units
                    .iter()
                    .filter(|(_, e)| {
                        e.rarity.is_some() && !e.is_placeable_token && !e.traits.contains(&tt)
                    })
                    .map(|(ut, _)| *ut)
                    .collect();
                pool.sort();
                let picks = rta.count.min(pool.len());
                for _ in 0..picks {
                    let idx = rng.next_int(pool.len() as i32) as usize;
                    let chosen = pool.remove(idx);
                    if let Some(entry) = cloned.units.get_mut(&chosen) {
                        entry.traits.push(tt);
                    }
                }
                params = Rc::new(cloned);
            }
        }
        let bag_seed = rng.next_seed();
        let matchmaker_seed = rng.next_seed();
        let unit_bag = SharedUnitBag::new(params.clone(), Some(bag_seed));
        let matchmaker = PvPMatchmaker::new(DeterministicRandom::new(matchmaker_seed));

        let mut players: HashMap<i32, PlayerRef> = HashMap::new();
        let mut boards: HashMap<i32, BoardRef> = HashMap::new();
        let mut alive_players: HashSet<i32> = HashSet::new();
        let mut action_queues: HashMap<i32, VecDeque<PlayerAction>> = HashMap::new();
        let mut last_action_results: HashMap<i32, Option<PlayerActionResult>> = HashMap::new();

        for i in 1..=player_count {
            let team = if (i - 1) % 2 == 0 { Team::TEAM_1 } else { Team::TEAM_2 };
            let player = Player::new(i, team, params.clone());
            players.insert(i, player.clone());
            alive_players.insert(i);

            let mut board = Self::empty_board(&params);
            let opposite = team.opposite();
            board.players.insert(team, player.clone());
            board.players.insert(opposite, Player::new(0, opposite, params.clone()));
            boards.insert(i, Rc::new(RefCell::new(board)));

            action_queues.insert(i, VecDeque::new());
            last_action_results.insert(i, None);
        }

        Self {
            params,
            master_seed,
            phase: PvPGamePhase::PREPARATION,
            current_round: 0,
            players,
            boards,
            alive_players,
            locked_shops: HashSet::new(),
            elimination_order: Vec::new(),
            action_queues,
            last_action_results,
            phase_start_time: Instant::now(),
            unit_bag,
            matchmaker,
            rng,
            last_round_results: Vec::new(),
            current_pairings: Vec::new(),
            combat_engines: HashMap::new(),
            carousel_entries: Vec::new(),
            carousel_order: Vec::new(),
            carousel_next: 0,
            carousel_picks: Vec::new(),
            carousel_turn_elapsed: 0.0,
            carousel_picked: false,
            dev_god_mode: false,
            dev_forced_pairing: None,
            action_log: Vec::new(),
        }
    }

    pub fn get_player(&self, player_id: i32) -> PlayerRef {
        self.players.get(&player_id).expect("invalid player id").clone()
    }
    pub fn try_get_player(&self, player_id: i32) -> Option<PlayerRef> {
        self.players.get(&player_id).cloned()
    }
    pub fn get_board(&self, player_id: i32) -> BoardRef {
        self.boards.get(&player_id).expect("invalid player id").clone()
    }
    pub fn is_player_alive(&self, player_id: i32) -> bool {
        self.alive_players.contains(&player_id)
    }
    pub fn alive_player_count(&self) -> usize {
        self.alive_players.len()
    }
    pub fn alive_player_ids(&self) -> &HashSet<i32> {
        &self.alive_players
    }
    pub fn all_player_ids(&self) -> Vec<i32> {
        let mut v: Vec<i32> = self.players.keys().copied().collect();
        v.sort();
        v
    }
    pub fn elimination_order(&self) -> &[i32] {
        &self.elimination_order
    }
    pub fn player_count(&self) -> usize {
        self.players.len()
    }
    pub fn action_log(&self) -> &[String] {
        &self.action_log
    }
    pub fn last_round_results(&self) -> &[CombatResult] {
        &self.last_round_results
    }
    pub fn current_pairings(&self) -> &[MatchPairing] {
        &self.current_pairings
    }

    pub fn get_game_state_for_player(&self, player_id: i32) -> PlayerGameState {
        PlayerGameState {
            player_id,
            player: self.get_player(player_id),
            board: self.get_board(player_id),
            params: self.params.clone(),
            current_round: self.current_round,
        }
    }

    pub fn get_combat_engine(&self, player_id: i32) -> Option<&CombatEngine> {
        self.combat_engines.get(&player_id)
    }
    pub fn get_combat_engine_mut(&mut self, player_id: i32) -> Option<&mut CombatEngine> {
        self.combat_engines.get_mut(&player_id)
    }

    pub fn get_combat_host_for_player(&self, player_id: i32) -> Option<i32> {
        if self.combat_engines.contains_key(&player_id) {
            return Some(player_id);
        }
        self.current_pairings
            .iter()
            .find(|p| p.player2_id == player_id)
            .map(|p| p.player1_id)
            .filter(|h| self.combat_engines.contains_key(h))
    }

    /// Pairings that `begin_combat_phase` will generate for the current alive
    /// set, computed on a cloned matchmaker so RNG/history state is untouched.
    /// Lets the UI preview the next opponent (e.g. their bench) during prep.
    pub fn preview_pairings(&self) -> Vec<MatchPairing> {
        let mut alive: Vec<i32> = self.alive_players.iter().copied().collect();
        alive.sort();
        let mut matchmaker = self.matchmaker.clone_matchmaker();
        matchmaker.generate_pairings(&alive)
    }

    pub fn get_combat_outcome_for_player(&self, player_id: i32) -> Option<i32> {
        for r in &self.last_round_results {
            if r.player1_id == player_id {
                return Some(if r.winner == 1 { 1 } else if r.winner == 2 { -1 } else { 0 });
            }
            if r.player2_id == player_id {
                return Some(if r.winner == 2 { 1 } else if r.winner == 1 { -1 } else { 0 });
            }
        }
        None
    }

    pub fn get_remaining_phase_time(&self) -> f64 {
        let duration = match self.phase {
            PvPGamePhase::PREPARATION => self.params.preparation_timer_secs,
            PvPGamePhase::COMBAT => self.params.combat_timer_secs,
            _ => 0.0,
        };
        (duration - self.phase_start_time.elapsed().as_secs_f64()).max(0.0)
    }

    pub fn is_phase_timer_expired(&self) -> bool {
        self.get_remaining_phase_time() <= 0.0
    }

    pub fn start_game(&mut self) {
        self.current_round = 1;
        self.phase = PvPGamePhase::PREPARATION;
        self.phase_start_time = Instant::now();
        let alive: Vec<i32> = self.alive_players.iter().copied().collect::<Vec<_>>().into_iter().collect::<Vec<_>>();
        let mut sorted = alive;
        sorted.sort();
        for pid in sorted {
            self.get_player(pid).borrow_mut().rerolls_this_turn = 0;
            self.generate_shop_for_player(pid);
        }
        self.action_log
            .push(format!("[Round {}] Game started — PREPARATION phase", self.current_round));
    }

    pub fn begin_combat_phase(&mut self) {
        if self.phase != PvPGamePhase::PREPARATION {
            return;
        }
        self.phase = PvPGamePhase::COMBAT;
        self.phase_start_time = Instant::now();
        self.combat_engines.clear();
        self.last_round_results.clear();
        let alive: Vec<i32> = {
            let mut v: Vec<i32> = self.alive_players.iter().copied().collect();
            v.sort();
            v
        };
        // Overflow units from carousel claims: promote into freed space or
        // auto-sell anything still past the level cap before combat setup.
        self.resolve_overflow_before_combat();
        for &pid in &alive {
            while !self.get_player(pid).borrow().pending_choices.is_empty() {
                let mut act = PlayerAction::new(pid, PlayerActionType::PICK_CHOICE);
                act.choice_index = Some(0);
                self.handle_pick_choice(&act);
            }
        }
        let round_seed = self.rng.next_seed();
        let mut seed_rng = DeterministicRandom::new(round_seed);
        if self.params.is_carousel_round(self.current_round) {
            self.setup_carousel(&alive);
            return;
        }
        if self.params.is_pve_round(self.current_round) {
            // PvE round (stage 1, or x-7 of a stage): every alive player fights
            // the monster tier solo on their own board (pairing player2 = 0).
            let tier = self.params.pve_tier_for_round(self.current_round);
            let tier_name = self.params.pve_rounds[tier].name.clone();
            self.current_pairings = alive
                .iter()
                .map(|pid| MatchPairing { player1_id: *pid, player2_id: 0, is_ghost_match: false })
                .collect();
            self.action_log.push(format!(
                "[Round {}] PvE round ({}) — {} monster fights",
                self.current_round,
                tier_name,
                self.current_pairings.len()
            ));
            let pairings = self.current_pairings.clone();
            for pairing in &pairings {
                let seed = seed_rng.next_seed();
                self.setup_pve_combat(pairing.player1_id, seed);
            }
            return;
        }
        self.current_pairings = if let Some((p1, p2, is_ghost)) = self.dev_forced_pairing.take() {
            if p1 != p2 && alive.contains(&p1) && alive.contains(&p2) {
                let mut pairings = vec![MatchPairing {
                    player1_id: p1,
                    player2_id: p2,
                    is_ghost_match: is_ghost,
                }];
                let remaining: Vec<i32> = alive
                    .iter()
                    .copied()
                    .filter(|&id| id != p1 && (is_ghost || id != p2))
                    .collect();
                if remaining.len() >= 2 {
                    pairings.extend(self.matchmaker.generate_pairings(&remaining));
                } else if let Some(&leftover) = remaining.first() {
                    let ghost_src = if is_ghost { p2 } else { p1 };
                    pairings.push(MatchPairing {
                        player1_id: leftover,
                        player2_id: ghost_src,
                        is_ghost_match: true,
                    });
                }
                pairings
            } else {
                self.matchmaker.generate_pairings(&alive)
            }
        } else {
            self.matchmaker.generate_pairings(&alive)
        };
        self.action_log.push(format!(
            "[Round {}] COMBAT phase — {} matches",
            self.current_round,
            self.current_pairings.len()
        ));
        let pairings = self.current_pairings.clone();
        for pairing in &pairings {
            let seed = seed_rng.next_seed();
            self.setup_combat_for_pairing(pairing, seed);
        }
    }

    pub fn run_all_combats(&mut self) {
        if self.phase != PvPGamePhase::COMBAT {
            return;
        }
        let pairings = self.current_pairings.clone();
        for pairing in &pairings {
            let result = match self.combat_engines.get_mut(&pairing.player1_id) {
                Some(engine) => engine.simulate_combat(),
                None => continue,
            };
            self.record_combat_result(pairing, result);
        }
        self.action_log.push(format!(
            "[Round {}] Combats resolved: {} results",
            self.current_round,
            self.last_round_results.len()
        ));
    }

    fn team_alive(&self, host_id: i32, team: Team) -> bool {
        let units = self.get_board(host_id).borrow().get_units_by_team(team);
        units.iter().any(|u| {
            let b = u.borrow();
            b.is_alive() && !b.is_summon
        })
    }

    /// Winner by remaining health sum (1 = TEAM_1, 2 = TEAM_2, 0 = tie),
    /// matching `CombatEngine::simulate_combat_max`'s timeout tiebreak.
    /// The step path must use this at `max_frames` instead of recording a
    /// damage-free draw whenever both teams are still alive.
    fn health_winner(&self, host_id: i32) -> i32 {
        let board = self.get_board(host_id);
        let board = board.borrow();
        let sum = |team: Team| -> f64 {
            board
                .get_units_by_team(team)
                .iter()
                .filter(|u| {
                    let b = u.borrow();
                    b.is_alive() && !b.is_summon && !b.is_placeable_token()
                })
                .map(|u| u.borrow().current_health)
                .sum()
        };
        let h1 = sum(Team::TEAM_1);
        let h2 = sum(Team::TEAM_2);
        if h1 > h2 {
            1
        } else if h2 > h1 {
            2
        } else {
            0
        }
    }

    pub fn step_all_combats(&mut self) -> bool {
        if self.phase != PvPGamePhase::COMBAT {
            return false;
        }
        let mut any_ongoing = false;
        let pairings = self.current_pairings.clone();
        for pairing in &pairings {
            let Some(frame) = self.combat_engines.get(&pairing.player1_id).map(|e| e.frame_number) else { continue };
            let max_frames = self
                .combat_engines
                .get(&pairing.player1_id)
                .map(|e| e.max_frames)
                .unwrap_or_else(|| self.params.seconds_to_frames(self.params.max_combat_secs).max(1));
            let t1 = self.team_alive(pairing.player1_id, Team::TEAM_1);
            let t2 = self.team_alive(pairing.player1_id, Team::TEAM_2);
            let already = self
                .last_round_results
                .iter()
                .any(|r| r.player1_id == pairing.player1_id && r.player2_id == pairing.player2_id);
            if !t1 || !t2 || frame >= max_frames {
                if !already {
                    let result = if t1 && !t2 {
                        1
                    } else if !t1 && t2 {
                        2
                    } else {
                        self.health_winner(pairing.player1_id)
                    };
                    self.record_combat_result(pairing, result);
                }
                continue;
            }
            if let Some(engine) = self.combat_engines.get_mut(&pairing.player1_id) {
                engine.execute_delayed_frame();
            }
            let t1 = self.team_alive(pairing.player1_id, Team::TEAM_1);
            let t2 = self.team_alive(pairing.player1_id, Team::TEAM_2);
            let frame = self.combat_engines.get(&pairing.player1_id).map(|e| e.frame_number).unwrap_or(max_frames);
            if t1 && t2 && frame < max_frames {
                any_ongoing = true;
            } else if !already {
                let result = if t1 && !t2 {
                    1
                } else if !t1 && t2 {
                    2
                } else {
                    self.health_winner(pairing.player1_id)
                };
                self.record_combat_result(pairing, result);
            }
        }
        any_ongoing
    }

    pub fn step_combat(&mut self, player_id: i32) -> bool {
        if self.phase != PvPGamePhase::COMBAT {
            return false;
        }
        if !self.combat_engines.contains_key(&player_id) {
            return false;
        }
        let t1 = self.team_alive(player_id, Team::TEAM_1);
        let t2 = self.team_alive(player_id, Team::TEAM_2);
        let frame = self.combat_engines.get(&player_id).unwrap().frame_number;
        let max_frames = self.combat_engines.get(&player_id).unwrap().max_frames;
        if !t1 || !t2 || frame >= max_frames {
            return false;
        }
        if let Some(engine) = self.combat_engines.get_mut(&player_id) {
            engine.execute_delayed_frame();
        }
        let t1 = self.team_alive(player_id, Team::TEAM_1);
        let t2 = self.team_alive(player_id, Team::TEAM_2);
        let frame = self.combat_engines.get(&player_id).unwrap().frame_number;
        t1 && t2 && frame < max_frames
    }

    pub fn finalize_all_combats(&mut self) {
        if self.phase != PvPGamePhase::COMBAT {
            return;
        }
        let pairings = self.current_pairings.clone();
        for pairing in &pairings {
            if self
                .last_round_results
                .iter()
                .any(|r| r.player1_id == pairing.player1_id && r.player2_id == pairing.player2_id)
            {
                continue;
            }
            if !self.combat_engines.contains_key(&pairing.player1_id) {
                continue;
            }
            let t1 = self.team_alive(pairing.player1_id, Team::TEAM_1);
            let t2 = self.team_alive(pairing.player1_id, Team::TEAM_2);
            let mut result = if t1 && !t2 {
                1
            } else if !t1 && t2 {
                2
            } else {
                self.health_winner(pairing.player1_id)
            };
            let (frame, max_frames) = {
                let e = self.combat_engines.get(&pairing.player1_id).unwrap();
                (e.frame_number, e.max_frames)
            };
            if t1 && t2 && frame < max_frames {
                result = self.combat_engines.get_mut(&pairing.player1_id).unwrap().simulate_combat();
            }
            self.record_combat_result(pairing, result);
        }
    }

    pub fn end_round(&mut self) {
        if self.phase != PvPGamePhase::COMBAT {
            return;
        }
        self.phase = PvPGamePhase::ROUND_END;
        if self.last_round_results.is_empty() {
            self.run_all_combats();
        } else {
            self.finalize_all_combats();
        }
        let results = self.last_round_results.clone();
        for result in &results {
            let loser_id = match result.winner {
                1 => result.player2_id,
                2 => result.player1_id,
                _ => -1,
            };
            if loser_id > 0 && self.players.contains_key(&loser_id) && self.alive_players.contains(&loser_id) {
                let dead = !self.get_player(loser_id).borrow().is_alive();
                if dead {
                    self.alive_players.remove(&loser_id);
                    self.elimination_order.push(loser_id);
                    self.return_player_units_to_bag(loser_id);
                    self.action_log
                        .push(format!("[Round {}] Player {} eliminated!", self.current_round, loser_id));
                }
            }
        }
        // Update win/loss streaks from this round's results (ghost source
        // player2 gets no outcome; draws reset both streaks) and remember
        // winners for the win bonus below.
        let mut round_winners: std::collections::HashSet<i32> = std::collections::HashSet::new();
        for result in &results {
            if result.player2_id == 0 {
                continue; // PvE round: no streak/win-bonus outcome
            }
            let (winner_id, loser_id) = match result.winner {
                1 => (result.player1_id, result.player2_id),
                2 => (result.player2_id, result.player1_id),
                _ => (-1, -1),
            };
            let apply = |pid: i32, won: bool, manager: &Self| {
                if manager.players.contains_key(&pid) {
                    let player = manager.get_player(pid);
                    let mut pb = player.borrow_mut();
                    if won {
                        pb.win_streak += 1;
                        pb.loss_streak = 0;
                    } else {
                        pb.loss_streak += 1;
                        pb.win_streak = 0;
                    }
                }
            };
            if result.winner == 0 {
                for pid in [result.player1_id, result.player2_id] {
                    if result.is_ghost_match && pid == result.player2_id {
                        continue;
                    }
                    if self.players.contains_key(&pid) {
                        let player = self.get_player(pid);
                        let mut pb = player.borrow_mut();
                        pb.win_streak = 0;
                        pb.loss_streak = 0;
                    }
                }
            } else {
                apply(winner_id, true, self);
                if !result.is_ghost_match {
                    apply(loser_id, false, self);
                }
                round_winners.insert(winner_id);
            }
        }
        let alive_sorted: Vec<i32> = {
            let mut v: Vec<i32> = self.alive_players.iter().copied().collect();
            v.sort();
            v
        };
        for pid in &alive_sorted {
            let player = self.get_player(*pid);
            let mut pb = player.borrow_mut();
            let interest = (pb.gold / self.params.interest_per_gold.max(1)).min(self.params.interest_cap);
            let win_bonus = if round_winners.contains(pid) { self.params.win_bonus_gold } else { 0 };
            let streak = pb.win_streak.max(pb.loss_streak);
            let streak_bonus = self.params.streak_bonus_for(streak);
            let income = self.params.base_gold_income + interest + win_bonus + streak_bonus;
            pb.gold += income;
            pb.gain_experience(self.params.xp_per_round);
            if interest > 0 {
                let mut seen_uts: std::collections::BTreeSet<crate::types::UnitType> = std::collections::BTreeSet::new();
                for u in pb.units_on_board.values().flatten() {
                    let ub = u.borrow();
                    if !ub.is_placeable_token() {
                        seen_uts.insert(ub.unit_type);
                    }
                }
                for ut in seen_uts {
                    *pb.trait_counters
                        .entry(format!("interest_with:{}", ut.as_str()))
                        .or_insert(0.0) += interest as f64;
                }
            }
            let level = pb.level;
            self.action_log.push(format!(
                "[Round {}] Player {}: +{} gold (interest: {}, win: {}, streak: {} x{}), +{} XP → Level {}",
                self.current_round, pid, income, interest, win_bonus, streak_bonus, streak, self.params.xp_per_round, level
            ));
            drop(pb);
            self.evaluate_unlocks(*pid, true);
        }
        // PvE loot (auto-granted, no orbs): winning a monster fight grants
        // the tier's gold + component items pulled from that player's
        // component bag (overflow converts to gold).
        // This replaces the old winner item-drop chance logic entirely.
        if self.params.is_pve_round(self.current_round) {
            let tier = self.params.pve_tier_for_round(self.current_round);
            let cfg = self.params.pve_rounds[tier].clone();
            for result in &results {
                if result.player2_id != 0 || result.winner != 1 {
                    continue;
                }
                let pid = result.player1_id;
                if !self.players.contains_key(&pid) {
                    continue;
                }
                let player = self.get_player(pid);
                let mut pb = player.borrow_mut();
                let mut total_gold = cfg.gold;
                let mut granted = 0;
                for _ in 0..cfg.components {
                    if (pb.item_inventory.len() as i32) >= self.params.max_item_inventory {
                        total_gold += self.params.pve_overflow_gold_per_component;
                        continue;
                    }
                    let bag_total = pb.component_bag.total();
                    if bag_total <= 0 {
                        continue;
                    }
                    let roll = self.rng.next_int(bag_total);
                    if let Some(it) = pb.component_bag.take_at_index(roll) {
                        pb.item_inventory.push(Rc::new(RefCell::new(Item::new(it))));
                        granted += 1;
                    }
                }
                pb.gold += total_gold;
                drop(pb);
                self.action_log.push(format!(
                    "[Round {}] Player {} PvE loot ({}): +{} gold, {} components",
                    self.current_round, pid, cfg.name, total_gold, granted
                ));
            }
        }
        self.advance_after_round(&alive_sorted);
    }

    fn advance_after_round(&mut self, alive_sorted: &[i32]) {
        for pid in alive_sorted {
            self.reset_player_board_for_next_round(*pid);
        }
        if self.alive_players.len() <= 1 {
            self.phase = PvPGamePhase::GAME_OVER;
            self.action_log.push(format!("[Round {}] GAME OVER", self.current_round));
            return;
        }
        self.current_round += 1;
        if self.current_round > self.params.max_rounds {
            self.phase = PvPGamePhase::GAME_OVER;
            self.action_log.push("Max rounds reached — GAME OVER".to_string());
            return;
        }
        self.phase = PvPGamePhase::PREPARATION;
        self.phase_start_time = Instant::now();
        for pid in alive_sorted {
            self.get_player(*pid).borrow_mut().rerolls_this_turn = 0;
            if self.locked_shops.contains(pid) {
                self.locked_shops.remove(pid);
            } else {
                self.return_shop_units_to_bag(*pid);
                self.generate_shop_for_player(*pid);
            }
            self.maybe_enqueue_periodic_choices(*pid);
        }
        self.action_log
            .push(format!("[Round {}] PREPARATION phase", self.current_round));
    }

    pub fn get_winner_id(&self) -> Option<i32> {
        if self.phase != PvPGamePhase::GAME_OVER {
            return None;
        }
        if self.alive_players.len() == 1 {
            self.alive_players.iter().copied().next()
        } else {
            None
        }
    }

    pub fn get_final_standings(&self) -> Vec<i32> {
        // Sorted alive order: HashSet iteration order would differ per
        // process (C# int HashSet order is bucket-deterministic; Rust's is not).
        let mut standings: Vec<i32> = self.alive_players.iter().copied().collect();
        standings.sort();
        standings.extend(self.elimination_order.iter().rev().copied());
        standings
    }

    // ── Actions ──

    pub fn enqueue_action(&mut self, action: PlayerAction) {
        if let Some(q) = self.action_queues.get_mut(&action.player_id) {
            q.push_back(action);
        }
    }

    pub fn get_last_action_result(&self, player_id: i32) -> Option<PlayerActionResult> {
        self.last_action_results.get(&player_id).cloned().flatten()
    }

    pub fn get_pending_action_count(&self, player_id: i32) -> usize {
        self.action_queues.get(&player_id).map(|q| q.len()).unwrap_or(0)
    }

    pub fn process_pending_actions(&mut self) {
        let mut alive: Vec<i32> = self.alive_players.iter().copied().collect();
        alive.sort();
        for pid in alive {
            let action = match self.action_queues.get_mut(&pid).and_then(|q| q.pop_front()) {
                Some(a) => a,
                None => continue,
            };
            let result = self.execute_action(action);
            self.last_action_results.insert(pid, Some(result));
            // Level-ups/sells/merges may have freed board space for overflow units.
            let p = self.get_player(pid);
            self.promote_overflow(&p);
        }
    }

    pub fn clear_all_action_queues(&mut self) {
        for q in self.action_queues.values_mut() {
            q.clear();
        }
    }

    fn execute_action(&mut self, action: PlayerAction) -> PlayerActionResult {
        if self.phase == PvPGamePhase::GAME_OVER {
            return PlayerActionResult::fail("Game is over");
        }
        if self.phase == PvPGamePhase::ROUND_END {
            return PlayerActionResult::fail("Round is ending — wait for next phase");
        }
        if !self.players.contains_key(&action.player_id) {
            return PlayerActionResult::fail("Invalid player ID");
        }
        if !self.alive_players.contains(&action.player_id) {
            return PlayerActionResult::fail("Player is eliminated");
        }
        if self.phase == PvPGamePhase::COMBAT && action.action_type == PlayerActionType::MOVE_UNIT {
            return PlayerActionResult::fail("Cannot move units on the board during combat");
        }
        match action.action_type {
            PlayerActionType::BUY_UNIT => self.handle_buy_unit(&action),
            PlayerActionType::SELL_UNIT => self.handle_sell_unit(&action),
            PlayerActionType::REROLL_SHOP => self.handle_reroll_shop(&action),
            PlayerActionType::MOVE_UNIT => self.handle_move_unit(&action),
            PlayerActionType::BUY_EXPERIENCE => self.handle_buy_experience(&action),
            PlayerActionType::LOCK_SHOP => self.handle_lock_shop(&action),
            PlayerActionType::EQUIP_ITEM => self.handle_equip_item(&action),
            PlayerActionType::PICK_CHOICE => self.handle_pick_choice(&action),
            PlayerActionType::SET_MIXER => self.handle_set_mixer(&action),
        }
    }

    fn phase_allows_shop_actions(&self) -> bool {
        matches!(self.phase, PvPGamePhase::PREPARATION | PvPGamePhase::COMBAT)
    }

    fn handle_buy_unit(&mut self, action: &PlayerAction) -> PlayerActionResult {
        if !self.phase_allows_shop_actions() {
            return PlayerActionResult::fail("Cannot buy units during this phase");
        }
        let Some(idx) = action.shop_index else {
            return PlayerActionResult::fail("ShopIndex required");
        };
        let player = self.get_player(action.player_id);
        let item_offer = if idx >= 0 {
            player.borrow().shop_item_offers.get(idx as usize).copied().flatten()
        } else {
            None
        };
        if let Some((item_type, cost)) = item_offer {
            if player.borrow().gold < cost {
                return PlayerActionResult::fail(&format!("Not enough gold (need {cost})"));
            }
            let idef = self.params.item_definitions.get(&item_type).cloned();
            {
                let mut p = player.borrow_mut();
                p.gold -= cost;
                if let Some(slot) = p.shop_item_offers.get_mut(idx as usize) {
                    *slot = None;
                }
                if let Some(ref d) = idef {
                    if d.shop_unique {
                        p.trait_counters.insert(format!("__bought_item:{}", item_type.as_str()), 1.0);
                    }
                    if let Some(ck) = &d.shop_counter_key {
                        *p.trait_counters.entry(ck.clone()).or_insert(0.0) += 1.0;
                    }
                    if d.shop_keep_in_inventory {
                        p.item_inventory.push(Rc::new(RefCell::new(Item::new(item_type))));
                    }
                }
            }
            self.evaluate_unlocks(action.player_id, false);
            let name = idef.map(|d| d.name).unwrap_or_else(|| item_type.as_str().to_string());
            self.action_log.push(format!("[Round {}] Player {}: BUY ITEM {name} ({cost}g)", self.current_round, action.player_id));
            return PlayerActionResult::ok(&format!("Bought {name} for {cost} gold"));
        }
        let (unit_opt, gold, bench_used, owned_l1, shop_slots_same) = {
            let p = player.borrow();
            let clicked = p.shop_units.get(idx as usize).cloned().flatten();
            let ct = clicked.as_ref().map(|u| u.borrow().unit_type);
            let owned_l1 = ct
                .map(|t| {
                    p.bench
                        .values()
                        .flatten()
                        .chain(p.units_on_board.values().flatten())
                        .filter(|u| { let b = u.borrow(); b.unit_type == t && b.level == 1 })
                        .count() as i32
                })
                .unwrap_or(0);
            let shop_slots_same: Vec<usize> = ct
                .map(|t| {
                    p.shop_units
                        .iter()
                        .enumerate()
                        .filter_map(|(i, su)| {
                            su.as_ref().and_then(|u| {
                                let b = u.borrow();
                                if b.unit_type == t && b.level == 1 { Some(i) } else { None }
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            (
                clicked,
                p.gold,
                p.bench.values().filter(|u| u.is_some()).count() as i32,
                owned_l1,
                shop_slots_same,
            )
        };
        if idx < 0 || idx as usize >= player.borrow().shop_units.len() {
            return PlayerActionResult::fail("Invalid shop index");
        }
        let Some(unit) = unit_opt else {
            return PlayerActionResult::fail("Shop slot is empty");
        };
        let cost = unit.borrow().get_cost();
        if gold < cost {
            return PlayerActionResult::fail("Not enough gold");
        }
        let team = player.borrow().team;
        let board = self.get_board(action.player_id);
        if bench_used >= self.params.bench_size {
            // Bench full: buying is allowed only when it completes a star-up
            // merge (freeing space). Clicking one slot auto-buys every copy
            // needed from the shop (e.g. both copies when one owned copy on
            // the board needs two more to star up).
            let Some(need) = starup_buy_count(&self.params, owned_l1, shop_slots_same.len() as i32) else {
                return PlayerActionResult::fail("Bench is full");
            };
            if gold < cost * need {
                return PlayerActionResult::fail("Not enough gold to star up");
            }
            let mut slots: Vec<usize> = vec![idx as usize];
            slots.extend(shop_slots_same.iter().copied().filter(|s| *s != idx as usize));
            slots.truncate(need as usize);
            let mut temp_keys: Vec<i32> = Vec::new();
            for slot in slots {
                let Some(su) = player.borrow_mut().shop_units[slot].take() else { continue };
                let c = su.borrow().get_cost();
                su.borrow_mut().team = team;
                player.borrow_mut().gold -= c;
                // Momentary overflow bench slot (consumed by the merge below).
                let temp_idx = 1000 + slot as i32;
                su.borrow_mut().position = Some((-(team as i32), temp_idx));
                player.borrow_mut().bench.insert(temp_idx, Some(su.clone()));
                temp_keys.push(temp_idx);
                board.borrow_mut().check_unit_level_up(&su);
            }
            // Safety: any temp copies the merge didn't consume move to the
            // real bench now that space has been freed.
            for tk in temp_keys {
                let leftover = player.borrow().bench.get(&tk).cloned().flatten();
                if let Some(u) = leftover {
                    player.borrow_mut().bench.remove(&tk);
                    board.borrow_mut().add_bench_unit(team, &u, -1);
                }
            }
            self.action_log.push(format!("[Round {}] {}", self.current_round, action_display(action)));
            let (ut, rar) = {
                let b = unit.borrow();
                (b.unit_type, b.rarity)
            };
            return PlayerActionResult::ok(&format!("Bought {need}x {ut:?} ({rar:?}) — star-up!"));
        }
        player.borrow_mut().gold -= cost;
        unit.borrow_mut().team = team;
        board.borrow_mut().add_bench_unit(team, &unit, -1);
        player.borrow_mut().shop_units[idx as usize] = None;
        self.action_log.push(format!("[Round {}] {}", self.current_round, action_display(action)));
        let (ut, rar) = {
            let b = unit.borrow();
            (b.unit_type, b.rarity)
        };
        PlayerActionResult::ok(&format!("Bought {ut:?} ({rar:?})"))
    }

    fn handle_sell_unit(&mut self, action: &PlayerAction) -> PlayerActionResult {
        if !self.phase_allows_shop_actions() {
            return PlayerActionResult::fail("Cannot sell units during this phase");
        }
        let Some(unit) = &action.target_unit else {
            return PlayerActionResult::fail("TargetUnit required");
        };
        let player = self.get_player(action.player_id);
        let (owned, on_bench) = {
            let p = player.borrow();
            let on_bench = p.bench.values().flatten().any(|u| Rc::ptr_eq(u, unit));
            let on_board = p.units_on_board.values().flatten().any(|u| Rc::ptr_eq(u, unit));
            (on_bench || on_board, on_bench)
        };
        if self.phase == PvPGamePhase::COMBAT && !on_bench {
            return PlayerActionResult::fail("During combat, can only sell units on the bench");
        }
        if !owned {
            return PlayerActionResult::fail("Unit does not belong to this player");
        }
        if unit.borrow().is_placeable_token() {
            return PlayerActionResult::fail("Cannot sell a placeable board token");
        }
        let refund = unit.borrow().get_sell_value();
        let (was_on_board, upos, ut) = {
            let b = unit.borrow();
            (
                b.position.map(|p| p.0 >= 0).unwrap_or(false),
                b.position,
                b.unit_type,
            )
        };
        if was_on_board {
            if let Some(pos) = upos {
                let board = self.get_board(action.player_id);
                // Board cells in prep hold the live units; remove via cell.
                board.borrow_mut().remove_unit_from_cell(pos);
            }
        }
        let items: Vec<ItemRef> = {
            let mut b = unit.borrow_mut();
            std::mem::take(&mut b.equipped_items)
        };
        {
            let mut p = player.borrow_mut();
            for item in items {
                if (p.item_inventory.len() as i32) < self.params.max_item_inventory {
                    p.item_inventory.push(item);
                }
            }
            p.remove_unit(unit);
            p.gold += refund;
        }
        self.unit_bag.return_unit(unit);
        if was_on_board {
            traits::recalculate_trait_bonuses(&player);
            let board = self.get_board(action.player_id);
            traits::reconcile_trait_tokens(&player, &board, Some(&mut self.rng));
        traits::reconcile_trait_hex_overlays(&player, &board, Some(&mut self.rng));
        self.reconcile_trait_choices(action.player_id);
        self.sync_bonus_max_level(action.player_id);
        self.evaluate_unlocks(action.player_id, false);
        }
        self.action_log
            .push(format!("[Round {}] {} (+{} gold)", self.current_round, action_display(action), refund));
        PlayerActionResult::ok(&format!("Sold {ut:?} for {refund} gold"))
    }

    fn handle_reroll_shop(&mut self, action: &PlayerAction) -> PlayerActionResult {
        if !self.phase_allows_shop_actions() {
            return PlayerActionResult::fail("Cannot reroll during this phase");
        }
        let player = self.get_player(action.player_id);
        if player.borrow().gold < self.params.reroll_cost {
            return PlayerActionResult::fail("Not enough gold to reroll");
        }
        {
            let mut pb = player.borrow_mut();
            pb.gold -= self.params.reroll_cost;
            pb.rerolls_this_turn += 1;
            if self.current_round < self.params.stage1_rounds + 4 {
                *pb.trait_counters
                    .entry("early_rerolls".to_string())
                    .or_insert(0.0) += 1.0;
            }
        }
        self.evaluate_unlocks(action.player_id, false);
        self.return_shop_units_to_bag(action.player_id);
        self.generate_shop_for_player(action.player_id);
        self.action_log.push(format!("[Round {}] {}", self.current_round, action_display(action)));
        PlayerActionResult::ok("Shop rerolled")
    }

    fn handle_move_unit(&mut self, action: &PlayerAction) -> PlayerActionResult {
        if self.phase != PvPGamePhase::PREPARATION {
            return PlayerActionResult::fail("Can only move units during PREPARATION phase");
        }
        let (Some(from), Some(to)) = (action.from_position, action.to_position) else {
            return PlayerActionResult::fail("FromPosition and ToPosition required");
        };
        let player = self.get_player(action.player_id);
        let team = player.borrow().team;
        let board = self.get_board(action.player_id);
        let moved = board.borrow_mut().player_move_unit(from, to, team);
        if !moved {
            return PlayerActionResult::fail("Move failed — invalid position or unit");
        }
        traits::recalculate_trait_bonuses(&player);
        traits::reconcile_trait_tokens(&player, &board, Some(&mut self.rng));
        traits::reconcile_trait_hex_overlays(&player, &board, Some(&mut self.rng));
        self.reconcile_trait_choices(action.player_id);
        self.sync_bonus_max_level(action.player_id);
        self.evaluate_unlocks(action.player_id, false);
        self.action_log.push(format!("[Round {}] {}", self.current_round, action_display(action)));
        PlayerActionResult::ok("Unit moved")
    }

    fn handle_buy_experience(&mut self, action: &PlayerAction) -> PlayerActionResult {
        if !self.phase_allows_shop_actions() {
            return PlayerActionResult::fail("Cannot buy XP during this phase");
        }
        let player = self.get_player(action.player_id);
        {
            let p = player.borrow();
            if p.level >= p.effective_max_level() {
                return PlayerActionResult::fail("Already at max level");
            }
            if p.gold < self.params.buy_xp_cost {
                return PlayerActionResult::fail("Not enough gold");
            }
        }
        {
            let mut p = player.borrow_mut();
            p.gold -= self.params.buy_xp_cost;
            p.gain_experience(self.params.buy_xp_amount);
        }
        self.evaluate_unlocks(action.player_id, false);
        self.action_log.push(format!("[Round {}] {}", self.current_round, action_display(action)));
        PlayerActionResult::ok(&format!(
            "Bought {} XP (Level {})",
            self.params.buy_xp_amount,
            player.borrow().level
        ))
    }

    fn handle_lock_shop(&mut self, action: &PlayerAction) -> PlayerActionResult {
        if !self.phase_allows_shop_actions() {
            return PlayerActionResult::fail("Cannot lock shop during this phase");
        }
        if self.locked_shops.contains(&action.player_id) {
            self.locked_shops.remove(&action.player_id);
            self.action_log
                .push(format!("[Round {}] Player {}: UNLOCK SHOP", self.current_round, action.player_id));
            PlayerActionResult::ok("Shop unlocked")
        } else {
            self.locked_shops.insert(action.player_id);
            self.action_log.push(format!("[Round {}] {}", self.current_round, action_display(action)));
            PlayerActionResult::ok("Shop locked — will persist next round")
        }
    }

    pub(crate) fn handle_equip_item(&mut self, action: &PlayerAction) -> PlayerActionResult {
        if self.phase != PvPGamePhase::PREPARATION {
            return PlayerActionResult::fail("Can only equip items during PREPARATION phase");
        }
        let (Some(item), Some(unit)) = (&action.equip_item, &action.equip_target_unit) else {
            return PlayerActionResult::fail("EquipItem and EquipTargetUnit required");
        };
        let player = self.get_player(action.player_id);
        let owned = {
            let p = player.borrow();
            p.bench.values().flatten().any(|u| Rc::ptr_eq(u, unit))
                || p.units_on_board.values().flatten().any(|u| Rc::ptr_eq(u, unit))
        };
        let in_inv = player
            .borrow()
            .item_inventory
            .iter()
            .any(|i| Rc::ptr_eq(i, item));
        if !in_inv {
            return PlayerActionResult::fail("Item not in player's inventory");
        }
        if !owned {
            return PlayerActionResult::fail("Unit does not belong to this player");
        }
        let item_def = item.borrow().get_definition(Some(&self.params));
        if unit.borrow().is_placeable_token() {
            return PlayerActionResult::fail("Cannot equip items onto a placeable board token");
        }
        if item_def.is_consumable {
            // Validate trait requirement if any.
            if let Some(req_trait) = &item_def.consume_require_trait {
                let utraits = traits::unit_traits_with_items(unit, Some(&self.params));
                if !utraits.iter().any(|t| t.as_str() == req_trait.as_str()) {
                    return PlayerActionResult::fail(&format!(
                        "{} can only target a {} unit",
                        item_def.name, req_trait
                    ));
                }
            }
            // Reusable flag toggle (e.g. A-Side / B-Side record flipper).
            if let Some(flag) = &item_def.consume_toggle_flag {
                let mut pb = player.borrow_mut();
                if !pb.flags.remove(flag.as_str()) {
                    pb.flags.insert(flag.clone());
                }
            }
            // Validate forbidden tag (no double-selecting the same unit; allow re-clicking the same unit with the same selector).
            let target_id = unit.borrow().id;
            let prev_sel = item.borrow().selected_unit_id;
            if let Some(forbid) = &item_def.consume_forbid_tag {
                if unit.borrow().persistent_tags.contains(forbid.as_str()) && prev_sel != Some(target_id) {
                    return PlayerActionResult::fail(&format!(
                        "Unit already has {}",
                        item_def.name
                    ));
                }
            }
            // For reusable selectors, strip the tag from this selector's previously chosen unit.
            if item_def.selector_group.is_some() {
                if let Some(pid) = prev_sel {
                    if pid != target_id {
                        if let Some(ref gtag) = item_def.consume_grant_tag {
                            let all_owned: Vec<UnitRef> = {
                                let pb = player.borrow();
                                pb.units_on_board
                                    .values()
                                    .flatten()
                                    .chain(pb.bench.values().flatten())
                                    .cloned()
                                    .collect()
                            };
                            if let Some(prev_u) = all_owned.iter().find(|u| u.borrow().id == pid) {
                                prev_u.borrow_mut().persistent_tags.remove(gtag.as_str());
                            }
                        }
                    }
                }
                item.borrow_mut().selected_unit_id = Some(target_id);
            }
            if let Some(gtag) = &item_def.consume_grant_tag {
                unit.borrow_mut().persistent_tags.insert(gtag.clone());
            }
            if !item_def.consume_keep_in_inventory {
                player.borrow_mut().item_inventory.retain(|x| !Rc::ptr_eq(x, item));
            }
            self.action_log.push(format!("[Round {}] {}", self.current_round, action_display(action)));
            return PlayerActionResult::ok(&format!(
                "Applied {} to {:?}",
                item_def.name,
                unit.borrow().unit_type
            ));
        }
        if !item_def.is_combined && !item_def.is_special {
            let equipped: Vec<ItemRef> = unit.borrow().equipped_items.clone();
            for (i, existing) in equipped.iter().enumerate() {
                let ex_def = existing.borrow().get_definition(Some(&self.params));
                if ex_def.is_combined || ex_def.is_special {
                    continue;
                }
                if let Some(recipe) = self.params.get_recipe(existing.borrow().item_type, item.borrow().item_type) {
                    let combined = Rc::new(RefCell::new(Item::new(recipe)));
                    let combined_def = combined.borrow().get_definition(Some(&self.params));
                    let combined_name = combined_def.name.clone();
                    let dup_unique = combined_def.unique
                        && equipped
                            .iter()
                            .enumerate()
                            .any(|(j, ex)| j != i && ex.borrow().item_type == recipe);
                    let already_has_trait = combined_def
                        .grants_trait
                        .map(|gt| traits::unit_traits_with_items(unit, Some(&self.params)).contains(&gt))
                        .unwrap_or(false);
                    player.borrow_mut().item_inventory.retain(|x| !Rc::ptr_eq(x, item));
                    let detached = dup_unique || already_has_trait;
                    if detached {
                        unit.borrow_mut().equipped_items.remove(i);
                        player.borrow_mut().item_inventory.push(combined);
                    } else {
                        unit.borrow_mut().equipped_items[i] = combined;
                    }
                    traits::recalculate_trait_bonuses(&player);
                    let board = self.get_board(action.player_id);
                    traits::reconcile_trait_tokens(&player, &board, Some(&mut self.rng));
                    traits::reconcile_trait_hex_overlays(&player, &board, Some(&mut self.rng));
                    self.reconcile_trait_choices(action.player_id);
                    self.sync_bonus_max_level(action.player_id);
                    self.evaluate_unlocks(action.player_id, false);
                    self.action_log
                        .push(format!("[Round {}] {}", self.current_round, action_display(action)));
                    if detached {
                        return PlayerActionResult::ok(&format!(
                            "Combined {} + {} into {} on {:?} (detached to inventory)",
                            ex_def.name,
                            item_def.name,
                            combined_name,
                            unit.borrow().unit_type
                        ));
                    }
                    return PlayerActionResult::ok(&format!(
                        "Combined {} + {} into {} on {:?}",
                        ex_def.name,
                        item_def.name,
                        combined_name,
                        unit.borrow().unit_type
                    ));
                }
            }
        }
        if item_def.unique
            && unit
                .borrow()
                .equipped_items
                .iter()
                .any(|ex| ex.borrow().item_type == item.borrow().item_type)
        {
            return PlayerActionResult::fail(&format!(
                "Unit already has unique item {}",
                item_def.name
            ));
        }
        if let Some(gt) = item_def.grants_trait {
            if traits::unit_traits_with_items(unit, Some(&self.params)).contains(&gt) {
                return PlayerActionResult::fail(&format!(
                    "Unit already has the {} trait",
                    gt.as_str()
                ));
            }
        }
        if (unit.borrow().equipped_items.len() as i32) >= self.params.max_item_slots {
            return PlayerActionResult::fail(&format!(
                "Unit already has {} items equipped",
                self.params.max_item_slots
            ));
        }
        player.borrow_mut().item_inventory.retain(|x| !Rc::ptr_eq(x, item));
        unit.borrow_mut().equipped_items.push(item.clone());
        traits::recalculate_trait_bonuses(&player);
        let board = self.get_board(action.player_id);
        traits::reconcile_trait_tokens(&player, &board, Some(&mut self.rng));
        traits::reconcile_trait_hex_overlays(&player, &board, Some(&mut self.rng));
        self.reconcile_trait_choices(action.player_id);
        self.sync_bonus_max_level(action.player_id);
        self.evaluate_unlocks(action.player_id, false);
        self.action_log.push(format!("[Round {}] {}", self.current_round, action_display(action)));
        PlayerActionResult::ok(&format!(
            "Equipped {} on {:?}",
            item_def.name,
            unit.borrow().unit_type
        ))
    }

    // ── Helpers ──

    pub(crate) fn generate_shop_for_player(&mut self, player_id: i32) {
        let player = self.get_player(player_id);
        let (level, team) = {
            let p = player.borrow();
            (p.level, p.team)
        };
        let mut shop = self.unit_bag.generate_shop(level, team, self.params.shop_size);
        if self.params.enforce_unit_unlocks {
            let unlocked = player.borrow().unlocked_units.clone();
            for slot in &mut shop {
                for _ in 0..50 {
                    let ut = slot.borrow().unit_type;
                    let is_locked = self
                        .params
                        .units
                        .get(&ut)
                        .map(|e| e.unlockable && !unlocked.contains(&ut))
                        .unwrap_or(false);
                    if !is_locked {
                        break;
                    }
                    self.unit_bag.return_unit(slot);
                    if let Some(replacement) = self.unit_bag.generate_shop(level, team, 1).into_iter().next() {
                        *slot = replacement;
                    }
                }
            }
        }
        let shop_len = shop.len();
        let mut unit_slots: Vec<Option<UnitRef>> = shop.into_iter().map(Some).collect();
        let mut item_slots: Vec<Option<(crate::items::ItemType, i32)>> = vec![None; shop_len];
        // Weighted shop-item injection (e.g. Maestro's 5 unique Mystic Instruments).
        let (board_units, counters) = {
            let p = player.borrow();
            (
                p.units_on_board.values().flatten().cloned().collect::<Vec<_>>(),
                p.trait_counters.clone(),
            )
        };
        let active_counts = traits::count_traits(&board_units, Some(&self.params));
        let mut shop_items: Vec<&crate::items::ItemDefinition> = self
            .params
            .item_definitions
            .values()
            .filter(|d| d.shop_rarity.is_some() && d.shop_weight > 0.0)
            .collect();
        if !shop_items.is_empty() {
            shop_items.sort_by_key(|d| d.item_type);
            let rem_by_type = self.unit_bag.get_remaining_by_type();
            let mut offered_unique: std::collections::HashSet<crate::items::ItemType> =
                std::collections::HashSet::new();
            for i in 0..shop_len {
                let Some(u) = unit_slots[i].as_ref() else { continue };
                let slot_rarity = self.params.effective_shop_rarity(&u.borrow().unit_type);
                let eligible: Vec<&crate::items::ItemDefinition> = shop_items
                    .iter()
                    .copied()
                    .filter(|d| {
                        if d.shop_rarity != Some(slot_rarity) {
                            return false;
                        }
                        if d.shop_unique {
                            if offered_unique.contains(&d.item_type)
                                || counters.get(&format!("__bought_item:{}", d.item_type.as_str())).copied().unwrap_or(0.0) >= 1.0
                            {
                                return false;
                            }
                        }
                        if let Some(rt) = d.shop_require_trait.as_deref() {
                            if active_counts.get(&traits::TraitType::new(rt)).copied().unwrap_or(0) <= 0 {
                                return false;
                            }
                        }
                        true
                    })
                    .collect();
                if eligible.is_empty() {
                    continue;
                }
                let unit_pool: i32 = rem_by_type
                    .iter()
                    .filter(|(ut, _)| self.params.effective_shop_rarity(ut) == slot_rarity)
                    .map(|(_, c)| *c)
                    .sum();
                let item_weight_sum: f64 = eligible.iter().map(|d| d.shop_weight).sum();
                let total = (unit_pool.max(0) as f64) + item_weight_sum;
                if total <= 0.0 {
                    continue;
                }
                let mut roll = self.rng.next_double() * total;
                if roll < item_weight_sum {
                    for d in eligible {
                        roll -= d.shop_weight;
                        if roll <= 0.0 {
                            if let Some(old_u) = unit_slots[i].take() {
                                self.unit_bag.return_unit(&old_u);
                            }
                            let cost = if d.shop_cost > 0 {
                                d.shop_cost
                            } else {
                                slot_rarity as i32
                            };
                            item_slots[i] = Some((d.item_type, cost));
                            if d.shop_unique {
                                offered_unique.insert(d.item_type);
                            }
                            break;
                        }
                    }
                }
            }
        }
        {
            let mut pb = player.borrow_mut();
            pb.shop_units = unit_slots;
            pb.shop_item_offers = item_slots;
        }
    }

    pub(crate) fn return_shop_units_to_bag(&mut self, player_id: i32) {
        let player = self.get_player(player_id);
        let shop: Vec<UnitRef> = {
            let mut p = player.borrow_mut();
            let old = std::mem::take(&mut p.shop_units);
            old.into_iter().flatten().collect()
        };
        for u in &shop {
            self.unit_bag.return_unit(u);
        }
        let mut p = player.borrow_mut();
        let n = self.params.shop_size.max(0) as usize;
        p.shop_units = vec![None; n];
        p.shop_item_offers = vec![None; n];
    }

    fn return_player_units_to_bag(&mut self, player_id: i32) {
        let player = self.get_player(player_id);
        let units: Vec<UnitRef> = {
            let p = player.borrow();
            let mut v: Vec<UnitRef> = p.bench.values().flatten().cloned().collect();
            v.extend(p.units_on_board.values().flatten().cloned());
            v
        };
        for u in &units {
            self.unit_bag.return_unit(u);
        }
        self.return_shop_units_to_bag(player_id);
    }

    fn setup_combat_for_pairing(&mut self, pairing: &MatchPairing, combat_seed: i32) {
        let host_player = self.get_player(pairing.player1_id);
        let opponent_player = self.get_player(pairing.player2_id);
        self.setup_combat_for_sources(pairing, &host_player, &opponent_player, combat_seed)
    }

    /// Shared combat setup on the host's board: clone both sides' board units
    /// (and benches) with team remapping, then create the engine keyed by the
    /// host (pairing.player1_id). Used for PvP pairings and PvE monster fights
    /// (opponent = temporary monster player with id 0).
    fn setup_combat_for_sources(
        &mut self,
        pairing: &MatchPairing,
        host_player: &PlayerRef,
        opponent_player: &PlayerRef,
        combat_seed: i32,
    ) {
        let board = self.get_board(pairing.player1_id);
        board.borrow_mut().reset_board();

        let host_team = host_player.borrow().team;
        let (team1_source, team2_source) = if host_team == Team::TEAM_1 {
            (host_player.clone(), opponent_player.clone())
        } else {
            (opponent_player.clone(), host_player.clone())
        };

        let combat_team1 = Player::new(team1_source.borrow().player_id, Team::TEAM_1, self.params.clone());
        let combat_team2 = Player::new(team2_source.borrow().player_id, Team::TEAM_2, self.params.clone());
        combat_team1.borrow_mut().max_units_on_board = team1_source.borrow().max_units_on_board;
        combat_team2.borrow_mut().max_units_on_board = team2_source.borrow().max_units_on_board;
        combat_team1.borrow_mut().gold = team1_source.borrow().gold;
        combat_team2.borrow_mut().gold = team2_source.borrow().gold;
        combat_team1.borrow_mut().level = team1_source.borrow().level;
        combat_team2.borrow_mut().level = team2_source.borrow().level;
        combat_team1.borrow_mut().rerolls_this_turn = team1_source.borrow().rerolls_this_turn;
        combat_team2.borrow_mut().rerolls_this_turn = team2_source.borrow().rerolls_this_turn;
        combat_team1.borrow_mut().flags = team1_source.borrow().flags.clone();
        combat_team2.borrow_mut().flags = team2_source.borrow().flags.clone();
        combat_team1.borrow_mut().trait_counters = team1_source.borrow().trait_counters.clone();
        combat_team2.borrow_mut().trait_counters = team2_source.borrow().trait_counters.clone();
        combat_team1.borrow_mut().mixer_allocation = team1_source.borrow().mixer_allocation;
        combat_team2.borrow_mut().mixer_allocation = team2_source.borrow().mixer_allocation;
        combat_team1.borrow_mut().featured_band = team1_source.borrow().featured_band;
        combat_team2.borrow_mut().featured_band = team2_source.borrow().featured_band;
        for (src, dst, team) in [(&team1_source, &combat_team1, Team::TEAM_1), (&team2_source, &combat_team2, Team::TEAM_2)] {
            let mirror = src.borrow().team != team;
            let mut mapped: BTreeMap<Pos, String> = BTreeMap::new();
            for (&pos, tag) in &src.borrow().hex_overlays {
                let p = if mirror { board.borrow().mirror_position(pos) } else { pos };
                mapped.insert(p, tag.clone());
            }
            dst.borrow_mut().hex_overlays = mapped;
        }
        self.resolve_shop_card_draws(pairing.player1_id);
        self.record_token_adjacent_costs(pairing.player1_id);
        if !pairing.is_ghost_match {
            self.resolve_shop_card_draws(pairing.player2_id);
            self.record_token_adjacent_costs(pairing.player2_id);
        }

        // Clone benches (team remapped) for rendering parity.
        for (src, dst, team) in [(&team1_source, &combat_team1, Team::TEAM_1), (&team2_source, &combat_team2, Team::TEAM_2)] {
            let bench_pairs: Vec<(i32, UnitRef)> = src
                .borrow()
                .bench
                .iter()
                .filter_map(|(k, u)| u.as_ref().map(|x| (*k, x.clone())))
                .collect();
            for (k, u) in bench_pairs {
                let orig_id = u.borrow().id;
                let clone = crate::unit::Unit::clone_one(&u);
                clone.borrow_mut().team = team;
                clone.borrow_mut().origin_unit_id = Some(orig_id);
                dst.borrow_mut().bench.insert(k, Some(clone));
            }
        }

        {
            let mut b = board.borrow_mut();
            b.players.insert(Team::TEAM_1, combat_team1.clone());
            b.players.insert(Team::TEAM_2, combat_team2.clone());
        }

        for (src, combat_team, team) in [
            (&team1_source, &combat_team1, Team::TEAM_1),
            (&team2_source, &combat_team2, Team::TEAM_2),
        ] {
            let mirror = src.borrow().team != team;
            let units: Vec<UnitRef> = src.borrow().units_on_board.values().flatten().cloned().collect();
            for u in units {
                let orig_id = u.borrow().id;
                let clone = crate::unit::Unit::clone_one(&u);
                clone.borrow_mut().team = team;
                clone.borrow_mut().origin_unit_id = Some(orig_id);
                if mirror {
                    let pos_opt = clone.borrow().position;
                    if let Some(pos) = pos_opt {
                        let mp = board.borrow().mirror_position(pos);
                        clone.borrow_mut().position = Some(mp);
                    }
                }
                let cpos = clone.borrow().position;
                clone.borrow_mut().initial_position = cpos;
                clone.borrow_mut().round_reset();
                let pos_after = clone.borrow().position;
                if let Some(pos) = pos_after {
                    board.borrow_mut().place_board_unit(&clone, pos);
                }
                let _ = combat_team;
            }
        }

        let mut engine = CombatEngine::new(
            board,
            combat_team1,
            combat_team2,
            Some(combat_seed),
            None,
            Some(self.params.clone()),
        );
        engine.is_pvp_combat = pairing.player2_id > 0;
        self.combat_engines.insert(pairing.player1_id, engine);
    }

    /// PvE monster fight for one player: build a temporary monster player
    /// (id 0) from the round's tier formation on the opposite home half, then
    /// run the shared combat setup on this player's board.
    fn setup_pve_combat(&mut self, player_id: i32, combat_seed: i32) {
        let player = self.get_player(player_id);
        let team = player.borrow().team;
        let monster_team = team.opposite();
        let monsters = Player::new(0, monster_team, self.params.clone());
        let formation = pve_monster_formation(
            &self.params,
            &self.get_board(player_id).borrow(),
            team,
            self.current_round,
        );
        {
            let mut mb = monsters.borrow_mut();
            for (ut, lvl, pos) in formation {
                let rarity = self
                    .params
                    .units
                    .get(&ut)
                    .and_then(|u| u.rarity)
                    .unwrap_or(UnitRarity::COMMON);
                let u = Unit::new(ut, rarity, monster_team, self.params.clone());
                {
                    let mut ub = u.borrow_mut();
                    ub.level = lvl;
                    ub.position = Some(pos);
                }
                mb.units_on_board.insert(pos, Some(u));
            }
        }
        let pairing = MatchPairing { player1_id: player_id, player2_id: 0, is_ghost_match: false };
        self.setup_combat_for_sources(&pairing, &player, &monsters, combat_seed);
    }

    /// Carousel draft setup (x-4 round): generate one entry per alive player
    /// (stage-scaled cost, random component or full item) and the pick order
    /// (lowest health first, ties by player id — auto-battler comeback rule).
    fn setup_carousel(&mut self, alive: &[i32]) {
        self.phase = PvPGamePhase::CAROUSEL;
        self.current_pairings.clear();
        let stage = self.params.stage_for_round(self.current_round);
        let [lo, hi] = self.params.carousel_cost_range(stage);
        let mut with_hp: Vec<(i32, i32)> = alive
            .iter()
            .map(|pid| (*pid, self.get_player(*pid).borrow().health))
            .collect();
        with_hp.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        self.carousel_order = with_hp.iter().map(|(pid, _)| *pid).collect();
        let combined: Vec<ItemType> = self.params.combined_item_types();
        let basics = self.params.bag_component_item_types();
        self.carousel_entries = alive
            .iter()
            .map(|_| {
                let cost = lo + self.rng.next_int((hi - lo + 1).max(1));
                let rarity = UnitRarity::from_index((cost - 1).max(0) as usize);
                let candidates: Vec<UnitType> = self
                    .params
                    .shoppable_unit_types()
                    .into_iter()
                    .filter(|ut| {
                        self.params.units.get(ut).and_then(|entry| entry.rarity) == Some(rarity)
                    })
                    .collect();
                let unit_type = if candidates.is_empty() {
                    self.params
                        .shoppable_unit_types()
                        .into_iter()
                        .next()
                        .or_else(|| self.params.unit_types().into_iter().next())
                        .unwrap_or_default()
                } else {
                    candidates[self.rng.next_int(candidates.len() as i32) as usize]
                };
                let item = if stage >= 5 && !combined.is_empty() && self.rng.next_double() < self.params.carousel_full_item_chance {
                    Some(combined[self.rng.next_int(combined.len() as i32) as usize])
                } else {
                    Some(basics[self.rng.next_int(basics.len() as i32) as usize])
                };
                CarouselEntry { unit_type, rarity, item }
            })
            .collect();
        self.carousel_next = 0;
        self.carousel_turn_elapsed = 0.0;
        self.carousel_picked = false;
        self.carousel_picks.clear();
        self.action_log.push(format!(
            "[Round {}] Carousel — {} entries, pick order {:?}",
            self.current_round,
            self.carousel_entries.len(),
            self.carousel_order
        ));
    }

    /// Current draft snapshot: (remaining entries, pick order, next index,
    /// picks made so far in order).
    pub fn carousel_snapshot(&self) -> (Vec<CarouselEntry>, Vec<i32>, usize, Vec<(i32, CarouselEntry)>) {
        (
            self.carousel_entries.clone(),
            self.carousel_order.clone(),
            self.carousel_next,
            self.carousel_picks.clone(),
        )
    }

    pub fn carousel_picker(&self) -> Option<i32> {
        self.carousel_order.get(self.carousel_next).copied()
    }

    pub fn carousel_complete(&self) -> bool {
        self.phase != PvPGamePhase::CAROUSEL || self.carousel_next >= self.carousel_order.len()
    }

    /// Promote overflow board units to normal while board space exists
    /// (level-ups, sells, merges freeing slots). Deterministic roster order.
    pub fn promote_overflow(&self, player: &PlayerRef) {
        let (mut normal_slots, cap, overflow_units) = {
            let p = player.borrow();
            let mut normal = 0i32;
            let mut overflow = Vec::new();
            for u in p.units_on_board.values().flatten() {
                if u.borrow().overflow_pending {
                    overflow.push(u.clone());
                } else {
                    normal += self.params.unit_board_slots(&u.borrow().unit_type);
                }
            }
            (normal, p.effective_max_units_on_board(), overflow)
        };
        for u in overflow_units {
            let need = self.params.unit_board_slots(&u.borrow().unit_type);
            if normal_slots + need > cap {
                continue;
            }
            u.borrow_mut().overflow_pending = false;
            normal_slots += need;
        }
    }

    /// Before combat setup: promote overflow units into freed space; any
    /// still past the level cap are auto-sold (refund + returned to the bag).
    fn resolve_overflow_before_combat(&mut self) {
        let alive: Vec<i32> = {
            let mut v: Vec<i32> = self.alive_players.iter().copied().collect();
            v.sort();
            v
        };
        for pid in alive {
            let player = self.get_player(pid);
            self.promote_overflow(&player);
            let overflow: Vec<(Pos, UnitRef, i32)> = {
                let p = player.borrow();
                p.units_on_board
                    .iter()
                    .filter_map(|(pos, u)| {
                        u.as_ref().and_then(|u| {
                            if u.borrow().overflow_pending {
                                Some((*pos, u.clone(), u.borrow().get_sell_value()))
                            } else {
                                None
                            }
                        })
                    })
                    .collect()
            };
            for (pos, unit, sell_value) in overflow {
                self.get_board(pid).borrow_mut().remove_unit_from_cell(pos);
                player.borrow_mut().units_on_board.remove(&pos);
                player.borrow_mut().gold += sell_value;
                self.unit_bag.return_unit(&unit);
                self.action_log.push(format!(
                    "[Round {}] Player {} overflow {:?} auto-sold for {}g (no space freed)",
                    self.current_round, pid, unit.borrow().unit_type, sell_value
                ));
            }
        }
    }

    /// Seconds per picking turn (total carousel timer / players), 0 = unlimited.
    pub fn carousel_turn_duration(&self) -> f64 {
        if self.params.carousel_timer_secs <= 0.0 || self.carousel_order.is_empty() {
            0.0
        } else {
            self.params.carousel_timer_secs / self.carousel_order.len() as f64
        }
    }

    /// (elapsed in current turn, turn duration) for UI progress display.
    pub fn carousel_turn_progress(&self) -> (f64, f64) {
        (self.carousel_turn_elapsed, self.carousel_turn_duration())
    }

    pub fn carousel_picked_this_turn(&self) -> bool {
        self.carousel_picked
    }

    /// Record that the current picker has claimed. Unlimited timer: advance
    /// immediately. Finite timer: the turn only advances when its slot
    /// expires in `tick_carousel` (turns last the full slot even after picking).
    fn after_carousel_claim(&mut self) {
        self.carousel_picked = true;
        if self.params.carousel_timer_secs <= 0.0 {
            self.carousel_next += 1;
            self.carousel_picked = false;
            self.carousel_turn_elapsed = 0.0;
        }
    }

    /// Advance carousel turn timers by `dt_secs`. No-op when unlimited.
    /// On slot expiry: auto-pick the best remaining entry for a picker who
    /// hasn't claimed, then move to the next turn (leftover time carries).
    pub fn tick_carousel(&mut self, dt_secs: f64) {
        if self.phase != PvPGamePhase::CAROUSEL || self.params.carousel_timer_secs <= 0.0 {
            return;
        }
        let dur = self.carousel_turn_duration();
        if dur <= 0.0 {
            return;
        }
        self.carousel_turn_elapsed += dt_secs;
        while self.carousel_turn_elapsed >= dur && self.carousel_next < self.carousel_order.len() {
            if !self.carousel_picked {
                let picker = self.carousel_order[self.carousel_next];
                let idx = best_carousel_entry(&self.carousel_entries);
                let _ = self.claim_carousel_entry(picker, idx);
            }
            self.carousel_turn_elapsed -= dur;
            self.carousel_next += 1;
            self.carousel_picked = false;
        }
    }

    /// Claim one carousel entry for the player whose turn it is. The champion
    /// goes to their bench with its item equipped; if bench and board are
    /// full it is placed on the board past the level cap as overflow
    /// (highlighted until space is made, else auto-sold before combat).
    pub fn claim_carousel_entry(&mut self, player_id: i32, entry_index: usize) -> Result<String, String> {
        if self.phase != PvPGamePhase::CAROUSEL {
            return Err("not in carousel phase".into());
        }
        let picker = self
            .carousel_picker()
            .ok_or_else(|| "carousel already complete".to_string())?;
        if picker != player_id {
            return Err(format!("waiting for player {picker} to pick"));
        }
        if self.carousel_picked {
            return Err("already picked this turn".into());
        }
        if entry_index >= self.carousel_entries.len() {
            return Err("invalid carousel entry".into());
        }
        let entry = self.carousel_entries.remove(entry_index);
        self.carousel_picks.push((player_id, entry.clone()));
        let player = self.get_player(player_id);
        let team = player.borrow().team;
        let unit = Unit::new(entry.unit_type, entry.rarity, team, self.params.clone());
        if let Some(it) = entry.item {
            unit.borrow_mut().equipped_items.push(Rc::new(RefCell::new(Item::new(it))));
        }
        let cost = unit.borrow().get_cost();
        let board = self.get_board(player_id);
        let placed = board.borrow_mut().add_bench_unit(team, &unit, -1);
        if placed {
            self.after_carousel_claim();
            self.action_log.push(format!(
                "[Round {}] Player {} claimed {:?} from carousel",
                self.current_round, player_id, entry.unit_type
            ));
            Ok(format!("Claimed {entry:?}"))
        } else {
            // Bench full: place past the level cap on a free own-half cell
            // as overflow (red-highlighted in prep until space is made,
            // auto-sold if still over cap at next combat start).
            let free = {
                let b = board.borrow();
                b.get_initial_positions(team).into_iter().find(|p| b.is_empty_cell(*p))
            };
            match free {
                Some(pos) => {
                    {
                        let mut ub = unit.borrow_mut();
                        ub.overflow_pending = true;
                        ub.position = Some(pos);
                    }
                    player.borrow_mut().units_on_board.insert(pos, Some(unit.clone()));
                    board.borrow_mut().cells.get_mut(&pos).map(|c| c.place_unit(&unit));
                    self.action_log.push(format!(
                        "[Round {}] Player {} claimed {:?} from carousel into overflow (bench+board full)",
                        self.current_round, player_id, entry.unit_type
                    ));
                    self.after_carousel_claim();
                    Ok(format!(
                        "Overflow: {entry:?} placed on board (bench+board full) — free a slot before combat or it auto-sells"
                    ))
                }
                None => {
                    self.after_carousel_claim();
                    player.borrow_mut().gold += cost;
                    self.action_log.push(format!(
                        "[Round {}] Player {} claimed {:?} from carousel (bench full: +{} gold)",
                        self.current_round, player_id, entry.unit_type, cost
                    ));
                    Ok(format!("Bench full: +{cost} gold instead of {entry:?}"))
                }
            }
        }
    }

    /// Finish the carousel round: base+interest income, XP, and one new copy
    /// of every component in each alive player's component bag (no damage,
    /// streaks or win bonus), then advance like a normal round.
    pub fn finish_carousel_round(&mut self) {
        if self.phase != PvPGamePhase::CAROUSEL || !self.carousel_complete() {
            return;
        }
        self.phase = PvPGamePhase::ROUND_END;
        let alive_sorted: Vec<i32> = {
            let mut v: Vec<i32> = self.alive_players.iter().copied().collect();
            v.sort();
            v
        };
        let basics = self.params.bag_component_item_types();
        for pid in &alive_sorted {
            let player = self.get_player(*pid);
            let mut pb = player.borrow_mut();
            let interest = (pb.gold / self.params.interest_per_gold.max(1)).min(self.params.interest_cap);
            let income = self.params.base_gold_income + interest;
            pb.gold += income;
            pb.gain_experience(self.params.xp_per_round);
            if interest > 0 {
                let mut seen_uts: std::collections::BTreeSet<crate::types::UnitType> = std::collections::BTreeSet::new();
                for u in pb.units_on_board.values().flatten() {
                    let ub = u.borrow();
                    if !ub.is_placeable_token() {
                        seen_uts.insert(ub.unit_type);
                    }
                }
                for ut in seen_uts {
                    *pb.trait_counters
                        .entry(format!("interest_with:{}", ut.as_str()))
                        .or_insert(0.0) += interest as f64;
                }
            }
            pb.component_bag.add_one_of_each(&basics);
            let level = pb.level;
            self.action_log.push(format!(
                "[Round {}] Player {}: +{} gold (interest: {}), +{} XP → Level {}",
                self.current_round, pid, income, interest, self.params.xp_per_round, level
            ));
        }
        self.action_log.push(format!(
            "[Round {}] Component bag refill: +1 of each of {} components for {} players",
            self.current_round,
            basics.len(),
            alive_sorted.len()
        ));
        self.advance_after_round(&alive_sorted);
        self.carousel_entries.clear();
        self.carousel_order.clear();
        self.carousel_next = 0;
        self.carousel_turn_elapsed = 0.0;
        self.carousel_picked = false;
    }

    fn record_combat_result(&mut self, pairing: &MatchPairing, result: i32) {
        let host_team = self.get_player(pairing.player1_id).borrow().team;
        let mapped_winner = match result {
            1 => if host_team == Team::TEAM_1 { 1 } else { 2 },
            2 => if host_team == Team::TEAM_1 { 2 } else { 1 },
            _ => 0,
        };
        let surviving = match result {
            1 => self
                .get_board(pairing.player1_id)
                .borrow()
                .get_units_by_team(Team::TEAM_1)
                .iter()
                .filter(|u| {
                    let b = u.borrow();
                    b.is_alive() && !b.is_summon && !b.is_placeable_token()
                })
                .count() as i32,
            2 => self
                .get_board(pairing.player1_id)
                .borrow()
                .get_units_by_team(Team::TEAM_2)
                .iter()
                .filter(|u| {
                    let b = u.borrow();
                    b.is_alive() && !b.is_summon && !b.is_placeable_token()
                })
                .count() as i32,
            _ => 0,
        };
        let stage = self.params.stage_for_round(self.current_round);
        let damage = self.params.player_damage_base_for_stage(stage)
            + self.params.survivor_damage_per_unit * surviving;
        let loser_id = match mapped_winner {
            1 => pairing.player2_id,
            2 => pairing.player1_id,
            _ => -1,
        };
        // Ghost matches: the copied player (player2) is unaffected by the
        // result — when the ghost copy loses, nobody takes the damage. The
        // fighter (player1) still takes damage when it loses to the ghost.
        // PvE rounds (player2 == 0): losses deal no player damage (auto-battler rule).
        let applied_damage = if pairing.player2_id == 0
            || (pairing.is_ghost_match && loser_id == pairing.player2_id)
        {
            0
        } else {
            damage
        };
        let cr = CombatResult {
            player1_id: pairing.player1_id,
            player2_id: pairing.player2_id,
            winner: mapped_winner,
            damage_to_loser: applied_damage,
            surviving_units: surviving,
            is_ghost_match: pairing.is_ghost_match,
        };
        self.last_round_results.push(cr.clone());
        if loser_id > 0 && applied_damage > 0 && self.players.contains_key(&loser_id) && self.alive_players.contains(&loser_id) {
            if !self.dev_god_mode {
                let loser = self.get_player(loser_id);
                loser.borrow_mut().take_damage(applied_damage);
                let hp = loser.borrow().health;
                self.action_log.push(format!(
                    "[Round {}] Player {} takes {} damage (HP: {})",
                    self.current_round, loser_id, damage, hp
                ));
            }
        }
        // Apply combat-to-match meta events back to the real non-ghost owning players.
        let (meta_events, total_dmg, unit_dmg, strongest_unit_dmg, mark_secs, trait_casts, trait_kills) = self
            .combat_engines
            .get_mut(&pairing.player1_id)
            .map(|e| {
                e.fire_combat_won(result);
                (
                    std::mem::take(&mut e.meta_events),
                    e.team_total_damage_dealt.clone(),
                    e.team_unit_damage_dealt.clone(),
                    e.team_strongest_unit_damage_dealt.clone(),
                    e.team_mark_secs.clone(),
                    e.team_trait_casts.clone(),
                    e.team_trait_kills.clone(),
                )
            })
            .unwrap_or_default();
        let owner_for_team = |team: Team| -> Option<i32> {
            let pid = if team == host_team {
                pairing.player1_id
            } else if pairing.is_ghost_match || pairing.player2_id <= 0 {
                return None;
            } else {
                pairing.player2_id
            };
            if self.players.contains_key(&pid) {
                Some(pid)
            } else {
                None
            }
        };
        for ev in meta_events {
            match ev {
                crate::combat::CombatMetaEvent::GrantGold { team, amount } => {
                    if let Some(pid) = owner_for_team(team) {
                        self.get_player(pid).borrow_mut().gold += amount;
                    }
                }
                crate::combat::CombatMetaEvent::GrantPlayerHp { team, amount } => {
                    if let Some(pid) = owner_for_team(team) {
                        let p = self.get_player(pid);
                        let mut pb = p.borrow_mut();
                        if pb.health > 0 {
                            pb.health = (pb.health + amount).max(1);
                        }
                    }
                }
                crate::combat::CombatMetaEvent::GrantXp { team, amount } => {
                    if let Some(pid) = owner_for_team(team) {
                        self.get_player(pid).borrow_mut().gain_experience(amount);
                    }
                }
                crate::combat::CombatMetaEvent::GrantRandomComponent { team, count } => {
                    if let Some(pid) = owner_for_team(team) {
                        let p = self.get_player(pid);
                        let mut pb = p.borrow_mut();
                        for _ in 0..count.max(0) {
                            let total = pb.component_bag.total();
                            if total <= 0 {
                                break;
                            }
                            let roll = self.rng.next_int(total);
                            if let Some(it) = pb.component_bag.take_at_index(roll) {
                                pb.item_inventory.push(Rc::new(RefCell::new(Item::new(it))));
                            }
                        }
                    }
                }
                crate::combat::CombatMetaEvent::GrantItem { team, item_type, every_n_rounds } => {
                    if every_n_rounds > 1 && (self.current_round - 1) % every_n_rounds != 0 {
                        continue;
                    }
                    if let Some(pid) = owner_for_team(team) {
                        self.get_player(pid)
                            .borrow_mut()
                            .item_inventory
                            .push(Rc::new(RefCell::new(Item::new(item_type))));
                    }
                }
                crate::combat::CombatMetaEvent::GrantRandomInactiveEmblem { team, count } => {
                    if let Some(pid) = owner_for_team(team) {
                        let p = self.get_player(pid);
                        let active_traits: std::collections::HashSet<_> = {
                            let bu: Vec<UnitRef> = p.borrow().units_on_board.values().flatten().cloned().collect();
                            traits::get_trait_summary(&bu, Some(&self.params))
                                .into_iter()
                                .filter(|s| s.is_active)
                                .map(|s| s.trait_type)
                                .collect()
                        };
                        let mut candidates: Vec<_> = self
                            .params
                            .item_definitions
                            .iter()
                            .filter_map(|(it, d)| {
                                let gt = d.grants_trait?;
                                if !active_traits.contains(&gt) {
                                    Some(*it)
                                } else {
                                    None
                                }
                            })
                            .collect();
                        candidates.sort();
                        if !candidates.is_empty() {
                            let mut pb = p.borrow_mut();
                            for _ in 0..count.max(0) {
                                let roll = self.rng.next_int(candidates.len() as i32) as usize;
                                pb.item_inventory.push(Rc::new(RefCell::new(Item::new(candidates[roll]))));
                            }
                        }
                    }
                }
                crate::combat::CombatMetaEvent::IncrementUnitStack {
                    team,
                    source_unit_type,
                    target_unit_type,
                    origin_unit_id,
                    key,
                    delta,
                } => {
                    if let Some(pid) = owner_for_team(team) {
                        let p = self.get_player(pid);
                        let pb = p.borrow();
                        let desired_ut = target_unit_type.unwrap_or(source_unit_type);
                        let target_unit = if target_unit_type.is_none() {
                            origin_unit_id.and_then(|oid| {
                                pb.units_on_board
                                    .values()
                                    .flatten()
                                    .find(|u| u.borrow().id == oid)
                                    .cloned()
                            })
                        } else {
                            None
                        }
                        .or_else(|| {
                            pb.units_on_board
                                .values()
                                .flatten()
                                .find(|u| u.borrow().unit_type == desired_ut)
                                .cloned()
                        });
                        if let Some(tu) = target_unit {
                            *tu.borrow_mut().persistent_stacks.entry(key).or_insert(0.0) += delta;
                        }
                    }
                }
                crate::combat::CombatMetaEvent::SpawnBenchUnit {
                    team,
                    unit_type,
                    trait_key,
                    count,
                } => {
                    if let Some(pid) = owner_for_team(team) {
                        for _ in 0..count.max(0) {
                            let resolved_ut = unit_type.or_else(|| {
                                let tk = trait_key.as_deref()?;
                                let tt = traits::TraitType::new(tk);
                                let mut cands: Vec<crate::types::UnitType> = self
                                    .params
                                    .units
                                    .iter()
                                    .filter(|(_, e)| e.rarity.is_some() && e.traits.contains(&tt))
                                    .map(|(ut, _)| *ut)
                                    .collect();
                                cands.sort();
                                if cands.is_empty() {
                                    None
                                } else {
                                    let idx = self.rng.next_int(cands.len() as i32) as usize;
                                    Some(cands[idx])
                                }
                            });
                            let Some(ut) = resolved_ut else { continue };
                            let rarity = self
                                .params
                                .units
                                .get(&ut)
                                .and_then(|e| e.rarity)
                                .unwrap_or(crate::types::UnitRarity::COMMON);
                            let p = self.get_player(pid);
                            let pteam = p.borrow().team;
                            let empty_slot = p
                                .borrow()
                                .bench
                                .iter()
                                .find(|(_, v)| v.is_none())
                                .map(|(k, _)| *k);
                            if let Some(slot) = empty_slot {
                                let u = crate::unit::Unit::new(ut, rarity, pteam, self.params.clone());
                                p.borrow_mut().add_unit_to_bench(&u, slot);
                                let b = self.get_board(pid);
                                b.borrow_mut().check_unit_level_up(&u);
                            }
                        }
                    }
                }
                crate::combat::CombatMetaEvent::IncrementPlayerCounter {
                    team,
                    key,
                    delta,
                    threshold,
                    on_threshold_trait_copy,
                } => {
                    if let Some(pid) = owner_for_team(team) {
                        let p = self.get_player(pid);
                        let mut spawns = 0i32;
                        {
                            let mut pb = p.borrow_mut();
                            let entry = pb.trait_counters.entry(key).or_insert(0.0);
                            *entry += delta;
                            if threshold > 0.0 {
                                while *entry >= threshold {
                                    *entry -= threshold;
                                    spawns += 1;
                                }
                            }
                        }
                        if spawns > 0 {
                            if let Some(tk) = on_threshold_trait_copy.as_deref() {
                                let tt = traits::TraitType::new(tk);
                                let mut cands: Vec<crate::types::UnitType> = self
                                    .params
                                    .units
                                    .iter()
                                    .filter(|(_, e)| e.rarity.is_some() && e.traits.contains(&tt))
                                    .map(|(ut, _)| *ut)
                                    .collect();
                                cands.sort();
                                if !cands.is_empty() {
                                    let pteam = p.borrow().team;
                                    let b = self.get_board(pid);
                                    for _ in 0..spawns {
                                        let idx = self.rng.next_int(cands.len() as i32) as usize;
                                        let ut = cands[idx];
                                        let rarity = self
                                            .params
                                            .units
                                            .get(&ut)
                                            .and_then(|e| e.rarity)
                                            .unwrap_or(crate::types::UnitRarity::COMMON);
                                        let empty_slot = p
                                            .borrow()
                                            .bench
                                            .iter()
                                            .find(|(_, v)| v.is_none())
                                            .map(|(k, _)| *k);
                                        if let Some(slot) = empty_slot {
                                            let u = crate::unit::Unit::new(ut, rarity, pteam, self.params.clone());
                                            p.borrow_mut().add_unit_to_bench(&u, slot);
                                            b.borrow_mut().check_unit_level_up(&u);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        // Apply post-combat reward-track counter deltas (win/loss, team damage) & evaluate thresholds.
        let is_pvp = pairing.player2_id > 0;
        let opp_team = host_team.opposite();
        for (pid, team, won, lost) in [
            (pairing.player1_id, host_team, mapped_winner == 1, mapped_winner == 2),
            (
                if pairing.is_ghost_match { -1 } else { pairing.player2_id },
                opp_team,
                mapped_winner == 2,
                mapped_winner == 1,
            ),
        ] {
            if pid > 0 && self.players.contains_key(&pid) {
                {
                    let p = self.get_player(pid);
                    let mut pb = p.borrow_mut();
                    let fielded: Vec<crate::types::UnitType> = pb
                        .units_on_board
                        .values()
                        .flatten()
                        .filter(|u| !u.borrow().is_placeable_token())
                        .map(|u| u.borrow().unit_type)
                        .collect::<std::collections::BTreeSet<_>>()
                        .into_iter()
                        .collect();
                    let td = total_dmg.get(&team).copied().unwrap_or(0.0);
                    for ut in &fielded {
                        if td > 0.0 {
                            *pb.trait_counters
                                .entry(format!("ally_dmg_with:{}", ut.as_str()))
                                .or_insert(0.0) += td;
                        }
                        if won && applied_damage > 0 {
                            *pb.trait_counters
                                .entry(format!("player_dmg_with:{}", ut.as_str()))
                                .or_insert(0.0) += applied_damage as f64;
                        }
                    }
                    for ((tm, ut), d) in &strongest_unit_dmg {
                        if *tm == team && *d > 0.0 {
                            *pb.trait_counters
                                .entry(format!("unit_dmg:{}", ut.as_str()))
                                .or_insert(0.0) += *d;
                        }
                    }
                    for ((tm, mk), s) in &mark_secs {
                        if *tm == team && *s > 0.0 {
                            *pb.trait_counters
                                .entry(format!("mark_secs:{mk}"))
                                .or_insert(0.0) += *s;
                        }
                    }
                    for ((tm, tk), c) in &trait_casts {
                        if *tm == team && *c > 0 {
                            *pb.trait_counters
                                .entry(format!("trait_casts:{tk}"))
                                .or_insert(0.0) += *c as f64;
                        }
                    }
                    for ((tm, tk), k) in &trait_kills {
                        if *tm == team && *k > 0 {
                            *pb.trait_counters
                                .entry(format!("trait_kills:{tk}"))
                                .or_insert(0.0) += *k as f64;
                        }
                    }
                }
                if is_pvp {
                    self.apply_post_combat_reward_tracks(pid, team, won, lost, &total_dmg, &unit_dmg);
                }
                self.evaluate_reward_tracks(pid);
                self.evaluate_unlocks(pid, true);
            }
        }
    }

    fn spawn_bench_unit_for_player(
        &mut self,
        pid: i32,
        unit_type: Option<crate::types::UnitType>,
        trait_key: Option<&str>,
    ) {
        let resolved = unit_type.or_else(|| {
            let mut cands: Vec<crate::types::UnitType> = self
                .params
                .units
                .iter()
                .filter(|(_, e)| {
                    if e.rarity.is_none() || e.is_placeable_token {
                        return false;
                    }
                    match trait_key {
                        Some(tk) if !tk.is_empty() => e.traits.contains(&traits::TraitType::new(tk)),
                        _ => true,
                    }
                })
                .map(|(ut, _)| *ut)
                .collect();
            cands.sort();
            if cands.is_empty() {
                None
            } else {
                let idx = self.rng.next_int(cands.len() as i32) as usize;
                Some(cands[idx])
            }
        });
        let Some(ut) = resolved else { return };
        let rarity = self
            .params
            .units
            .get(&ut)
            .and_then(|e| e.rarity)
            .unwrap_or(crate::types::UnitRarity::COMMON);
        let p = self.get_player(pid);
        let pteam = p.borrow().team;
        let empty_slot = p.borrow().bench.iter().find(|(_, v)| v.is_none()).map(|(k, _)| *k);
        if let Some(slot) = empty_slot {
            let u = crate::unit::Unit::new(ut, rarity, pteam, self.params.clone());
            p.borrow_mut().add_unit_to_bench(&u, slot);
            let b = self.get_board(pid);
            b.borrow_mut().check_unit_level_up(&u);
        }
    }

    fn apply_post_combat_reward_tracks(
        &mut self,
        pid: i32,
        team: Team,
        won: bool,
        lost: bool,
        total_dmg: &HashMap<Team, f64>,
        unit_dmg: &HashMap<(Team, crate::types::UnitType), f64>,
    ) {
        let p = self.get_player(pid);
        let (board_units, flags) = {
            let pb = p.borrow();
            (pb.units_on_board.values().flatten().cloned().collect::<Vec<_>>(), pb.flags.clone())
        };
        let counts = traits::count_traits(&board_units, Some(&self.params));
        let active = traits::get_active_breakpoints(&counts, Some(&self.params));
        let mut deltas: Vec<(String, f64)> = Vec::new();
        for (_, (def, _)) in active {
            let Some(rt) = &def.reward_track else { continue };
            let flag_ok = rt
                .win_loss_require_flag
                .as_deref()
                .map(|f| flags.contains(f))
                .unwrap_or(true)
                && rt
                    .win_loss_forbid_flag
                    .as_deref()
                    .map(|f| !flags.contains(f))
                    .unwrap_or(true);
            if flag_ok {
                if won && rt.on_win_delta != 0.0 {
                    deltas.push((rt.counter_key.clone(), rt.on_win_delta));
                }
                if lost && rt.on_loss_delta != 0.0 {
                    deltas.push((rt.counter_key.clone(), rt.on_loss_delta));
                }
            } else if rt.win_loss_forbid_flag.is_some() {
                if lost && (rt.alt_side_on_loss_delta != 0.0 || rt.alt_side_loss_streak_bonus != 0.0) {
                    let ls = p.borrow().loss_streak.max(1) as f64;
                    deltas.push((
                        rt.counter_key.clone(),
                        rt.alt_side_on_loss_delta + rt.alt_side_loss_streak_bonus * (ls - 1.0),
                    ));
                }
                if won && rt.alt_side_win_pct_decay > 0.0 {
                    let cur = p.borrow().trait_counters.get(&rt.counter_key).copied().unwrap_or(0.0);
                    deltas.push((rt.counter_key.clone(), -cur * rt.alt_side_win_pct_decay.clamp(0.0, 1.0)));
                }
            }
            if rt.add_team_damage_dealt {
                let mut add = total_dmg.get(&team).copied().unwrap_or(0.0);
                if let Some(but) = rt.damage_bonus_unit_type {
                    if rt.damage_bonus_mult > 1.0 {
                        let extra = unit_dmg.get(&(team, but)).copied().unwrap_or(0.0);
                        add += extra * (rt.damage_bonus_mult - 1.0);
                    }
                }
                if add > 0.0 {
                    deltas.push((rt.counter_key.clone(), add));
                }
            }
        }
        let mut pb = p.borrow_mut();
        for (k, d) in deltas {
            *pb.trait_counters.entry(k).or_insert(0.0) += d;
        }
    }

    pub fn evaluate_reward_tracks(&mut self, pid: i32) {
        let mut tracks: Vec<traits::RewardTrackDefinition> = self
            .params
            .trait_definitions
            .values()
            .filter_map(|d| d.reward_track.clone())
            .collect();
        tracks.sort_by(|a, b| a.counter_key.cmp(&b.counter_key));
        let p = self.get_player(pid);
        for rt in tracks {
            if rt.thresholds.is_empty() || rt.counter_key.is_empty() {
                continue;
            }
            let step_key = format!("__track_step:{}", rt.counter_key);
            loop {
                let (val, claimed) = {
                    let pb = p.borrow();
                    (
                        pb.trait_counters.get(&rt.counter_key).copied().unwrap_or(0.0),
                        pb.trait_counters.get(&step_key).copied().unwrap_or(0.0) as usize,
                    )
                };
                let Some(step) = rt.thresholds.get(claimed) else {
                    break;
                };
                if val < step.value {
                    break;
                }
                {
                    let mut pb = p.borrow_mut();
                    pb.gold += step.gold;
                    pb.experience += step.xp;
                    if step.player_hp != 0 {
                        pb.health = (pb.health + step.player_hp).clamp(1, 100);
                    }
                    for _ in 0..step.components.max(0) {
                        let total = pb.component_bag.total();
                        if total > 0 {
                            let idx = self.rng.next_int(total);
                            if let Some(it) = pb.component_bag.take_at_index(idx) {
                                pb.item_inventory.push(Rc::new(RefCell::new(Item::new(it))));
                            }
                        }
                    }
                    if let Some(it) = step.item_type {
                        pb.item_inventory.push(Rc::new(RefCell::new(Item::new(it))));
                    }
                    if rt.repeatable && claimed + 1 == rt.thresholds.len() {
                        *pb.trait_counters.entry(rt.counter_key.clone()).or_insert(0.0) -= step.value;
                        pb.trait_counters.insert(step_key.clone(), 0.0);
                    } else {
                        pb.trait_counters.insert(step_key.clone(), (claimed + 1) as f64);
                    }
                }
                for _ in 0..step.random_unit_count.max(0) {
                    self.spawn_bench_unit_for_player(pid, None, step.random_unit_trait.as_deref());
                }
            }
        }
    }

    /// Resolve `shopCardDraw` units (e.g. `card_barista`) at combat start when the player rerolled this round.
    pub fn resolve_shop_card_draws(&mut self, pid: i32) {
        if pid <= 0 || !self.players.contains_key(&pid) {
            return;
        }
        let p = self.get_player(pid);
        let (has_drawer, rerolled, shop_snapshot) = {
            let pb = p.borrow();
            let hd = pb.units_on_board.values().flatten().any(|u| {
                self.params
                    .units
                    .get(&u.borrow().unit_type)
                    .map(|e| e.shop_card_draw)
                    .unwrap_or(false)
            });
            let snap: Vec<(crate::types::UnitType, i32)> = pb
                .shop_units
                .iter()
                .flatten()
                .map(|u| {
                    let ub = u.borrow();
                    (ub.unit_type, ub.cost.max(1))
                })
                .collect();
            (hd, pb.rerolls_this_turn > 0, snap)
        };
        if !has_drawer || !rerolled || shop_snapshot.is_empty() {
            return;
        }
        let mut gold_gain = 0i32;
        let mut comp_gain = 0i32;
        let mut copies: Vec<crate::types::UnitType> = Vec::new();
        for (ut, cost) in shop_snapshot {
            let roll = self.rng.next_double();
            match cost {
                1..=3 => {
                    gold_gain += if roll < 0.7 { cost } else { 1 };
                }
                4 => {
                    if roll < 0.35 {
                        comp_gain += 1;
                    } else {
                        gold_gain += 3;
                    }
                }
                _ => {
                    if roll < 0.30 {
                        copies.push(ut);
                    } else if roll < 0.65 {
                        comp_gain += 1;
                    } else {
                        gold_gain += 5;
                    }
                }
            }
        }
        {
            let mut pb = p.borrow_mut();
            pb.gold += gold_gain;
            for _ in 0..comp_gain {
                let total = pb.component_bag.total();
                if total > 0 {
                    let idx = self.rng.next_int(total);
                    if let Some(it) = pb.component_bag.take_at_index(idx) {
                        pb.item_inventory.push(Rc::new(RefCell::new(Item::new(it))));
                    }
                }
            }
        }
        for ut in copies {
            self.spawn_bench_unit_for_player(pid, Some(ut), None);
        }
    }

    fn record_token_adjacent_costs(&mut self, pid: i32) {
        if pid <= 0 || !self.players.contains_key(&pid) {
            return;
        }
        let p = self.get_player(pid);
        let b = self.get_board(pid);
        let units: Vec<UnitRef> = p.borrow().units_on_board.values().flatten().cloned().collect();
        let tokens: Vec<(String, Pos)> = units
            .iter()
            .filter_map(|u| {
                let ub = u.borrow();
                if ub.is_placeable_token() {
                    Some((ub.unit_type.as_str().to_string(), ub.position?))
                } else {
                    None
                }
            })
            .collect();
        if tokens.is_empty() {
            return;
        }
        let board = b.borrow();
        let mut keys: Vec<String> = Vec::new();
        for u in &units {
            let ub = u.borrow();
            if ub.is_placeable_token() {
                continue;
            }
            let Some(upos) = ub.position else { continue };
            let cost = ub.cost.clamp(1, 5);
            for (tkey, tpos) in &tokens {
                if board.l1_distance(upos, *tpos) <= 1.0 {
                    keys.push(format!("__token_cost:{tkey}:{cost}"));
                }
            }
        }
        drop(board);
        let mut pb = p.borrow_mut();
        for k in keys {
            pb.trait_counters.insert(k, 1.0);
        }
    }

    /// Evaluate all declarative `unlockConditions` for `pid` in deterministic unit-key order.
    pub fn evaluate_unlocks(&mut self, pid: i32, is_end_of_combat: bool) {
        use crate::params::UnlockCondition;
        if pid <= 0 || !self.players.contains_key(&pid) {
            return;
        }
        let mut candidates: Vec<crate::types::UnitType> = self
            .params
            .units
            .iter()
            .filter(|(_, e)| e.unlockable && !e.unlock_conditions.is_empty())
            .map(|(ut, _)| *ut)
            .collect();
        candidates.sort();
        if candidates.is_empty() {
            return;
        }
        let p = self.get_player(pid);
        let b = self.get_board(pid);
        let (board_height, team, level, gold, win_streak, loss_streak, board_units, counters) = {
            let pb = p.borrow();
            (
                b.borrow().height,
                pb.team,
                pb.level,
                pb.gold,
                pb.win_streak,
                pb.loss_streak,
                pb.units_on_board
                    .values()
                    .flatten()
                    .filter(|u| {
                        let ub = u.borrow();
                        !ub.is_summon && !ub.is_placeable_token()
                    })
                    .cloned()
                    .collect::<Vec<_>>(),
                pb.trait_counters.clone(),
            )
        };
        let counts = traits::count_traits(&board_units, Some(&self.params));
        let active_non_unique = counts
            .iter()
            .filter(|(tt, c)| {
                self.params
                    .trait_definitions
                    .get(*tt)
                    .map(|d| !d.is_unique && d.breakpoints.iter().any(|bp| **c >= bp.required_count))
                    .unwrap_or(false)
            })
            .count() as i32;
        let mid = board_height / 2;

        for ut in candidates {
            if p.borrow().unlocked_units.contains(&ut) {
                continue;
            }
            let Some(entry) = self.params.units.get(&ut) else { continue };
            let unlocked_snapshot = p.borrow().unlocked_units.clone();
            let all_ok = entry.unlock_conditions.iter().all(|cond| match cond {
                UnlockCondition::MinLevel { level: req } => level >= *req,
                UnlockCondition::MinNonUniqueTraits { count, in_combat_only } => {
                    (!*in_combat_only || is_end_of_combat) && active_non_unique >= *count
                }
                UnlockCondition::FieldTraitCount {
                    traits: req_traits,
                    min_count,
                    by_stars,
                    in_combat_only,
                } => {
                    if *in_combat_only && !is_end_of_combat {
                        return false;
                    }
                    let mut best_by_ut: std::collections::BTreeMap<crate::types::UnitType, i32> =
                        std::collections::BTreeMap::new();
                    for u in &board_units {
                        let utraits = traits::unit_traits_with_items(u, Some(&self.params));
                        if req_traits.iter().any(|rt| utraits.iter().any(|t| t.as_str() == rt)) {
                            let ub = u.borrow();
                            let e = best_by_ut.entry(ub.unit_type).or_insert(0);
                            *e = (*e).max(ub.level.max(1));
                        }
                    }
                    let total: i32 = if *by_stars {
                        best_by_ut.values().sum()
                    } else {
                        best_by_ut.len() as i32
                    };
                    total >= *min_count
                }
                UnlockCondition::FieldUnit {
                    unit_types,
                    min_star,
                    min_items,
                    in_combat_only,
                } => {
                    (!*in_combat_only || is_end_of_combat)
                        && board_units.iter().any(|u| {
                            let ub = u.borrow();
                            unit_types.iter().any(|k| ub.unit_type.as_str() == k)
                                && ub.level >= *min_star
                                && (ub.equipped_items.len() as i32) >= *min_items
                        })
                }
                UnlockCondition::FieldUnitWithItems {
                    traits: req_traits,
                    roles,
                    min_items,
                    require_item_type,
                    in_combat_only,
                } => {
                    (!*in_combat_only || is_end_of_combat)
                        && board_units.iter().any(|u| {
                            let ub = u.borrow();
                            if (ub.equipped_items.len() as i32) < *min_items {
                                return false;
                            }
                            if let Some(rit) = require_item_type.as_deref() {
                                if !ub.equipped_items.iter().any(|it| it.borrow().item_type.as_str() == rit) {
                                    return false;
                                }
                            }
                            if !roles.is_empty()
                                && !roles.iter().any(|r| self.params.unit_has_role(&ub.unit_type, r))
                            {
                                return false;
                            }
                            if !req_traits.is_empty() {
                                let utraits = traits::unit_traits_with_items(u, Some(&self.params));
                                if !req_traits.iter().any(|rt| utraits.iter().any(|t| t.as_str() == rt)) {
                                    return false;
                                }
                            }
                            true
                        })
                }
                UnlockCondition::MinEndCombatGold { gold: req } => is_end_of_combat && gold >= *req,
                UnlockCondition::Streak {
                    min_win_streak,
                    min_loss_streak,
                    in_combat_only,
                } => {
                    (!*in_combat_only || is_end_of_combat)
                        && ((*min_win_streak > 0 && win_streak >= *min_win_streak)
                            || (*min_loss_streak > 0 && loss_streak >= *min_loss_streak))
                }
                UnlockCondition::PlayerCounterAtLeast { key, value } => {
                    counters.get(key).copied().unwrap_or(0.0) >= *value
                }
                UnlockCondition::NotUnlocked { unit_type } => {
                    !unlocked_snapshot.contains(&crate::types::UnitType::new(unit_type))
                }
                UnlockCondition::ExactFrontRowCount { rows, count, in_combat_only } => {
                    if *in_combat_only && !is_end_of_combat {
                        return false;
                    }
                    let r = (*rows).max(1);
                    let in_front = board_units
                        .iter()
                        .filter(|u| {
                            let Some((_, y)) = u.borrow().position else { return false };
                            if team == Team::TEAM_1 {
                                y >= (mid - r).max(0) && y < mid
                            } else {
                                y >= mid && y < mid + r
                            }
                        })
                        .count() as i32;
                    in_front == *count
                }
                UnlockCondition::EachCostAdjacentToToken {
                    token_unit_type,
                    min_cost,
                    max_cost,
                } => (*min_cost..=*max_cost).all(|c| {
                    counters
                        .get(&format!("__token_cost:{token_unit_type}:{c}"))
                        .copied()
                        .unwrap_or(0.0)
                        >= 1.0
                }),
            });
            if all_ok {
                p.borrow_mut().unlocked_units.insert(ut);
                self.action_log.push(format!(
                    "[Round {}] Player {} unlocked {:?}",
                    self.current_round, pid, ut
                ));
            }
        }
    }

    fn handle_pick_choice(&mut self, action: &PlayerAction) -> PlayerActionResult {
        use crate::dto::ChoiceOptionKind;
        let Some(opt_idx) = action.choice_index else {
            return PlayerActionResult::fail("choiceIndex required");
        };
        let player = self.get_player(action.player_id);
        let choice = {
            let mut pb = player.borrow_mut();
            if pb.pending_choices.is_empty() {
                return PlayerActionResult::fail("No pending choice");
            }
            if opt_idx >= pb.pending_choices[0].options.len() {
                return PlayerActionResult::fail("Invalid choiceIndex");
            }
            pb.pending_choices.remove(0)
        };
        let option = choice.options[opt_idx].clone();
        match option.kind {
            ChoiceOptionKind::CashoutCounter { counter_key, gold_per_unit, bonus_components } => {
                let mut pb = player.borrow_mut();
                let val = pb.trait_counters.remove(&counter_key).unwrap_or(0.0).max(0.0);
                pb.trait_counters.remove(&format!("__track_step:{counter_key}"));
                pb.gold += (val * gold_per_unit).round() as i32;
                for _ in 0..bonus_components.max(0) {
                    let total = pb.component_bag.total();
                    if total > 0 {
                        let idx = self.rng.next_int(total);
                        if let Some(it) = pb.component_bag.take_at_index(idx) {
                            pb.item_inventory.push(Rc::new(RefCell::new(Item::new(it))));
                        }
                    }
                }
            }
            ChoiceOptionKind::KeepRising => {}
            ChoiceOptionKind::GrantItem { item_type } => {
                let it = crate::items::ItemType::new(&item_type);
                player.borrow_mut().item_inventory.push(Rc::new(RefCell::new(Item::new(it))));
            }
            ChoiceOptionKind::SelectFeaturedTrait { trait_key } => {
                let tt = traits::TraitType::new(&trait_key);
                let prev = player.borrow().featured_band;
                player.borrow_mut().featured_band = Some(tt);
                let units: Vec<UnitRef> = {
                    let pb = player.borrow();
                    pb.units_on_board
                        .values()
                        .chain(pb.bench.values())
                        .flatten()
                        .cloned()
                        .collect()
                };
                let director_tt = traits::TraitType::new("sound_director");
                for u in units {
                    let is_dir = crate::unit::Unit::get_traits(u.borrow().unit_type, Some(&self.params))
                        .contains(&director_tt);
                    if is_dir {
                        let mut ub = u.borrow_mut();
                        if let Some(old) = prev {
                            ub.bonus_traits.retain(|t| *t != old);
                        }
                        if !ub.bonus_traits.contains(&tt) {
                            ub.bonus_traits.push(tt);
                        }
                    }
                }
                traits::recalculate_trait_bonuses(&player);
                let board = self.get_board(action.player_id);
                traits::reconcile_trait_tokens(&player, &board, Some(&mut self.rng));
                traits::reconcile_trait_hex_overlays(&player, &board, Some(&mut self.rng));
            }
        }
        self.action_log.push(format!(
            "[Round {}] Player {} picked '{}'",
            self.current_round, action.player_id, option.label
        ));
        PlayerActionResult::ok(&format!("Picked {}", option.label))
    }

    fn handle_set_mixer(&mut self, action: &PlayerAction) -> PlayerActionResult {
        let Some(alloc) = action.mixer_allocation else {
            return PlayerActionResult::fail("mixerAllocation required");
        };
        if alloc.iter().any(|&v| v < 0) {
            return PlayerActionResult::fail("Mixer channel values must be >= 0");
        }
        let player = self.get_player(action.player_id);
        let (budget, _, _) = traits::active_mixer_budget(&player);
        let sum: i32 = alloc.iter().sum();
        if sum > budget {
            return PlayerActionResult::fail(&format!("Mixer allocation {sum} exceeds budget {budget}"));
        }
        player.borrow_mut().mixer_allocation = alloc;
        traits::recalculate_trait_bonuses(&player);
        PlayerActionResult::ok("Updated mixer allocation")
    }

    pub fn sync_bonus_max_level(&self, pid: i32) {
        let player = self.get_player(pid);
        let bonus: i32 = {
            let pb = player.borrow();
            pb.units_on_board
                .values()
                .chain(pb.bench.values())
                .flatten()
                .flat_map(|u| u.borrow().equipped_items.clone())
                .filter_map(|it| it.borrow().definition_ref(Some(&self.params)).map(|d| d.grants_max_level))
                .max()
                .unwrap_or(0)
        };
        player.borrow_mut().bonus_max_level = bonus;
    }

    pub fn reconcile_trait_choices(&mut self, pid: i32) {
        use crate::dto::{ChoiceOption, ChoiceOptionKind, PendingChoice};
        let player = self.get_player(pid);
        let (board_units, flags, pending_ids) = {
            let pb = player.borrow();
            (
                pb.units_on_board.values().flatten().cloned().collect::<Vec<_>>(),
                pb.flags.clone(),
                pb.pending_choices.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
            )
        };
        let counts = traits::count_traits(&board_units, Some(&self.params));
        let active = traits::get_active_breakpoints(&counts, Some(&self.params));
        for (_, (_, bp)) in active {
            let Some(cid) = &bp.grant_choice_id else { continue };
            let shown_flag = format!("__choice_shown:{cid}");
            if flags.contains(&shown_flag) || pending_ids.contains(cid) {
                continue;
            }
            let choice = match cid.as_str() {
                "wind_scroll_4" => Some(PendingChoice {
                    id: cid.clone(),
                    title: "Choose a Wind Scroll".into(),
                    options: vec![
                        ChoiceOption {
                            label: "Scroll of Tempest".into(),
                            description: "+35 AD, +35 SP, +25% AS, +250 HP".into(),
                            kind: ChoiceOptionKind::GrantItem { item_type: "scroll_of_tempest".into() },
                        },
                        ChoiceOption {
                            label: "Scroll of Ascension".into(),
                            description: "+25 AD, +25 SP. Raises your max level to 11!".into(),
                            kind: ChoiceOptionKind::GrantItem { item_type: "scroll_of_ascension".into() },
                        },
                    ],
                }),
                "sound_director_band" => {
                    let mut opts: Vec<ChoiceOption> = self
                        .params
                        .trait_definitions
                        .values()
                        .filter(|d| !d.is_unique)
                        .map(|d| ChoiceOption {
                            label: d.name.clone(),
                            description: format!("Feature {} on your Sound Director", d.name),
                            kind: ChoiceOptionKind::SelectFeaturedTrait {
                                trait_key: d.trait_type.as_str().to_string(),
                            },
                        })
                        .collect();
                    opts.sort_by(|a, b| a.label.cmp(&b.label));
                    Some(PendingChoice {
                        id: cid.clone(),
                        title: "Feature a Band".into(),
                        options: opts,
                    })
                }
                _ => None,
            };
            if let Some(c) = choice {
                let mut pb = player.borrow_mut();
                pb.flags.insert(shown_flag);
                pb.pending_choices.push(c);
            }
        }
    }

    pub fn maybe_enqueue_periodic_choices(&mut self, pid: i32) {
        use crate::dto::{ChoiceOption, ChoiceOptionKind, PendingChoice};
        if self.current_round <= 0 || self.current_round % 4 != 0 {
            return;
        }
        let player = self.get_player(pid);
        let (board_units, bling, has_cashout) = {
            let pb = player.borrow();
            (
                pb.units_on_board.values().flatten().cloned().collect::<Vec<_>>(),
                pb.trait_counters.get("bling").copied().unwrap_or(0.0),
                pb.pending_choices.iter().any(|c| c.id == "prism_edge_cashout"),
            )
        };
        if bling < 20.0 || has_cashout {
            return;
        }
        let counts = traits::count_traits(&board_units, Some(&self.params));
        let pe = traits::TraitType::new("prism_edge");
        let active = counts.get(&pe).copied().unwrap_or(0) >= 3;
        if active {
            let est_gold = (bling * 0.15).round() as i32;
            let comps = (bling / 120.0).floor() as i32;
            player.borrow_mut().pending_choices.push(PendingChoice {
                id: "prism_edge_cashout".into(),
                title: format!("Prism Edge ({:.0} Bling)", bling),
                options: vec![
                    ChoiceOption {
                        label: format!("Cash Out (+{est_gold}g, +{comps} comp)"),
                        description: "Convert your accumulated Bling into loot now.".into(),
                        kind: ChoiceOptionKind::CashoutCounter {
                            counter_key: "bling".into(),
                            gold_per_unit: 0.15,
                            bonus_components: comps,
                        },
                    },
                    ChoiceOption {
                        label: "Keep Rising".into(),
                        description: "Keep building Bling for a bigger payout later.".into(),
                        kind: ChoiceOptionKind::KeepRising,
                    },
                ],
            });
        }
    }

    fn reset_player_board_for_next_round(&mut self, player_id: i32) {
        let player = self.get_player(player_id);
        let board = self.get_board(player_id);
        board.borrow_mut().reset_board();
        let team = player.borrow().team;
        {
            let mut b = board.borrow_mut();
            b.players.insert(team, player.clone());
            b.players.insert(team.opposite(), Player::new(0, team.opposite(), self.params.clone()));
        }
        let units: Vec<UnitRef> = {
            let p = player.borrow();
            p.units_on_board
                .values()
                .flatten()
                .filter(|u| u.borrow().position.is_some())
                .cloned()
                .collect()
        };
        player.borrow_mut().units_on_board.clear();
        // Place normal units first, overflow units last: place_board_unit
        // enforces the level cap, so an overflow unit placed early would
        // steal a slot and a legit unit would be silently dropped.
        let mut ordered: Vec<UnitRef> = units.iter().filter(|u| !u.borrow().overflow_pending).cloned().collect();
        ordered.extend(units.iter().filter(|u| u.borrow().overflow_pending).cloned());
        for u in ordered {
            let upos = u.borrow().position;
            u.borrow_mut().initial_position = upos;
            u.borrow_mut().round_reset();
            u.borrow_mut().team = team;
            let place_pos = u.borrow().position;
            let is_overflow = u.borrow().overflow_pending;
            if let Some(pos) = place_pos {
                if is_overflow {
                    // Bypass the cap check: roster + cell directly, past cap.
                    let target = {
                        let b = board.borrow();
                        if b.is_empty_cell(pos) {
                            Some(pos)
                        } else {
                            b.get_initial_positions(team).into_iter().find(|p| b.is_empty_cell(*p))
                        }
                    };
                    match target {
                        Some(tp) => {
                            u.borrow_mut().position = Some(tp);
                            player.borrow_mut().units_on_board.insert(tp, Some(u.clone()));
                            board.borrow_mut().cells.get_mut(&tp).map(|c| c.place_unit(&u));
                        }
                        None => {
                            // No free cell anywhere: bench it and clear overflow.
                            u.borrow_mut().overflow_pending = false;
                            board.borrow_mut().add_bench_unit(team, &u, -1);
                        }
                    }
                } else {
                    board.borrow_mut().place_board_unit(&u, pos);
                }
            }
        }
    }

    pub fn set_master_seed(&mut self, seed: i32) {
        self.master_seed = Some(seed);
        self.rng = DeterministicRandom::new(seed);
        let bag_seed = self.rng.next_seed();
        self.unit_bag.set_seed(bag_seed);
        let mm_seed = self.rng.next_seed();
        self.matchmaker = PvPMatchmaker::new(DeterministicRandom::new(mm_seed));
    }

    /// Exact fork at phase boundaries (PREPARATION/GAME_OVER). During COMBAT
    /// use CombatEngine::fork instead. Forked managers carry no engines.
    pub fn fork(&self) -> PvPGameManager {
        assert!(
            self.phase == PvPGamePhase::PREPARATION || self.phase == PvPGamePhase::GAME_OVER,
            "PvPGameManager::fork is only supported during PREPARATION or GAME_OVER; during COMBAT fork engines via get_combat_engine(id).fork"
        );
        let mut unit_map: HashMap<usize, UnitRef> = HashMap::new();
        let mut item_map: HashMap<usize, ItemRef> = HashMap::new();

        let mut players: HashMap<i32, PlayerRef> = HashMap::new();
        let mut player_map: HashMap<usize, PlayerRef> = HashMap::new();
        let mut ids: Vec<i32> = self.players.keys().copied().collect();
        ids.sort();
        for pid in &ids {
            let orig = self.get_player(*pid);
            let cloned = Player::clone_with_maps(&orig, &mut unit_map, &mut item_map);
            player_map.insert(Rc::as_ptr(&orig) as usize, cloned.clone());
            players.insert(*pid, cloned);
        }

        let mut action_queues: HashMap<i32, VecDeque<PlayerAction>> = HashMap::new();
        let mut last_action_results: HashMap<i32, Option<PlayerActionResult>> = HashMap::new();
        for pid in &ids {
            last_action_results.insert(*pid, self.last_action_results.get(pid).cloned().flatten());
            let mut q = VecDeque::new();
            if let Some(orig_q) = self.action_queues.get(pid) {
                for a in orig_q {
                    let remap_unit = |u: &Option<UnitRef>| -> Option<UnitRef> {
                        u.as_ref().and_then(|x| unit_map.get(&(Rc::as_ptr(x) as usize)).cloned()).or_else(|| u.clone())
                    };
                    let remap_item = |i: &Option<ItemRef>| -> Option<ItemRef> {
                        i.as_ref().and_then(|x| item_map.get(&(Rc::as_ptr(x) as usize)).cloned()).or_else(|| i.clone())
                    };
                    q.push_back(PlayerAction {
                        player_id: a.player_id,
                        action_type: a.action_type,
                        shop_index: a.shop_index,
                        target_unit: remap_unit(&a.target_unit),
                        from_position: a.from_position,
                        to_position: a.to_position,
                        equip_item: remap_item(&a.equip_item),
                        equip_target_unit: remap_unit(&a.equip_target_unit),
                        choice_index: a.choice_index,
                        mixer_allocation: a.mixer_allocation,
                    });
                }
            }
            action_queues.insert(*pid, q);
        }

        let mut boards: HashMap<i32, BoardRef> = HashMap::new();
        for pid in &ids {
            let orig_board = self.get_board(*pid);
            let cloned_board = orig_board.borrow().clone_with_maps(&player_map, &mut unit_map, &mut item_map);
            boards.insert(*pid, Rc::new(RefCell::new(cloned_board)));
        }

        // Dummy opposite players on boards that are not in player_map get
        // cloned inside Board::clone_with_maps via clone_with_maps fallback.

        PvPGameManager {
            params: self.params.clone(),
            master_seed: self.master_seed,
            phase: self.phase,
            current_round: self.current_round,
            players,
            boards,
            alive_players: self.alive_players.clone(),
            locked_shops: self.locked_shops.clone(),
            elimination_order: self.elimination_order.clone(),
            action_queues,
            last_action_results,
            phase_start_time: Instant::now(),
            unit_bag: self.unit_bag.clone_bag(),
            matchmaker: self.matchmaker.clone_matchmaker(),
            rng: self.rng.clone(),
            last_round_results: self.last_round_results.clone(),
            current_pairings: self.current_pairings.clone(),
            combat_engines: HashMap::new(),
            carousel_entries: Vec::new(),
            carousel_order: Vec::new(),
            carousel_next: 0,
            carousel_picks: Vec::new(),
            carousel_turn_elapsed: 0.0,
            carousel_picked: false,
            dev_god_mode: self.dev_god_mode,
            dev_forced_pairing: self.dev_forced_pairing,
            action_log: self.action_log.clone(),
        }
    }

    pub fn is_shop_locked(&self, player_id: i32) -> bool {
        self.locked_shops.contains(&player_id)
    }
}

pub fn ptr_eq_unit(a: &UnitRef, b: &UnitRef) -> bool {
    Rc::ptr_eq(a, b)
}
