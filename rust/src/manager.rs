use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::time::Instant;

use crate::bag::{MatchPairing, PvPMatchmaker, SharedUnitBag};
use crate::board::Board;
use crate::combat::CombatEngine;
use crate::dto::{CombatResult, PlayerAction, PlayerActionResult, PlayerActionType, PlayerGameState};
use crate::items::{basic_item_types, get_recipe, Item};
use crate::params::GameParams;
use crate::player::Player;
use crate::rng::DeterministicRandom;
use crate::traits;
use crate::types::{PvPGamePhase, Team};
use crate::{BoardRef, ItemRef, PlayerRef, UnitRef};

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
    }
}

pub struct PvPGameManager {
    pub params: Rc<GameParams>,
    pub master_seed: Option<i32>,
    pub phase: PvPGamePhase,
    pub current_round: i32,
    players: HashMap<i32, PlayerRef>,
    boards: HashMap<i32, BoardRef>,
    alive_players: HashSet<i32>,
    pub(crate) locked_shops: HashSet<i32>,
    elimination_order: Vec<i32>,
    action_queues: HashMap<i32, VecDeque<PlayerAction>>,
    last_action_results: HashMap<i32, Option<PlayerActionResult>>,
    phase_start_time: Instant,
    pub unit_bag: SharedUnitBag,
    matchmaker: PvPMatchmaker,
    rng: DeterministicRandom,
    last_round_results: Vec<CombatResult>,
    current_pairings: Vec<MatchPairing>,
    combat_engines: HashMap<i32, CombatEngine>,
    action_log: Vec<String>,
}

impl PvPGameManager {
    pub fn new(player_count: i32, game_params: Option<Rc<GameParams>>, master_seed: Option<i32>) -> Self {
        assert!(player_count >= 2, "Need at least 2 players");
        let params = game_params.unwrap_or_else(crate::params::default_params);
        let mut rng = DeterministicRandom::new(master_seed.unwrap_or(0));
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

            let mut board = crate::board::Board::new(
                crate::board::BoardKind::from_name(&params.board_type),
                params.board_size,
            );
            board.bench_size = params.bench_size;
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
            PvPGamePhase::PREPARATION => self.params.preparation_timer_seconds,
            PvPGamePhase::COMBAT => self.params.combat_timer_seconds,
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
        self.current_pairings = self.matchmaker.generate_pairings(&alive);
        self.action_log.push(format!(
            "[Round {}] COMBAT phase — {} matches",
            self.current_round,
            self.current_pairings.len()
        ));
        let round_seed = self.rng.next_seed();
        let mut seed_rng = DeterministicRandom::new(round_seed);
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
        units.iter().any(|u| u.borrow().is_alive())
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
                .filter(|u| u.borrow().is_alive())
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
            let max_frames = self.combat_engines.get(&pairing.player1_id).map(|e| e.max_frames).unwrap_or(2000);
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
        let alive_sorted: Vec<i32> = {
            let mut v: Vec<i32> = self.alive_players.iter().copied().collect();
            v.sort();
            v
        };
        for pid in &alive_sorted {
            let player = self.get_player(*pid);
            let mut pb = player.borrow_mut();
            let interest = (pb.gold / self.params.interest_per_gold.max(1)).min(self.params.interest_cap);
            let income = self.params.base_gold_income + interest;
            pb.gold += income;
            pb.gain_experience(self.params.xp_per_round);
            let level = pb.level;
            self.action_log.push(format!(
                "[Round {}] Player {}: +{} gold (interest: {}), +{} XP → Level {}",
                self.current_round, pid, income, interest, self.params.xp_per_round, level
            ));
        }
        // Item drops for winners.
        for result in &results {
            let winner_id = match result.winner {
                1 => result.player1_id,
                2 => result.player2_id,
                _ => -1,
            };
            if winner_id < 0 || !self.players.contains_key(&winner_id) {
                continue;
            }
            let winner = self.get_player(winner_id);
            if winner.borrow().item_inventory.len() >= self.params.max_item_inventory as usize {
                continue;
            }
            if self.rng.next_double() < self.params.item_drop_chance {
                let basics = basic_item_types();
                let it = basics[self.rng.next_int(basics.len() as i32) as usize];
                let item = Rc::new(RefCell::new(Item::new(it)));
                let name = item.borrow().get_definition(Some(&self.params)).name;
                winner.borrow_mut().item_inventory.push(item);
                self.action_log.push(format!(
                    "[Round {}] Player {} received {}!",
                    self.current_round, winner_id, name
                ));
            }
        }
        for pid in &alive_sorted {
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
        for pid in &alive_sorted {
            if self.locked_shops.contains(pid) {
                self.locked_shops.remove(pid);
            } else {
                self.return_shop_units_to_bag(*pid);
                self.generate_shop_for_player(*pid);
            }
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
        let (unit_opt, gold, bench_used) = {
            let p = player.borrow();
            (
                p.shop_units.get(idx as usize).cloned().flatten(),
                p.gold,
                p.bench.values().filter(|u| u.is_some()).count() as i32,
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
        if bench_used >= self.params.bench_size {
            return PlayerActionResult::fail("Bench is full");
        }
        let team = player.borrow().team;
        player.borrow_mut().gold -= cost;
        unit.borrow_mut().team = team;
        let board = self.get_board(action.player_id);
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
        player.borrow_mut().gold -= self.params.reroll_cost;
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
            if p.level >= self.params.max_level() {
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

    fn handle_equip_item(&mut self, action: &PlayerAction) -> PlayerActionResult {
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
        if !item_def.is_combined {
            let equipped: Vec<ItemRef> = unit.borrow().equipped_items.clone();
            for (i, existing) in equipped.iter().enumerate() {
                let ex_def = existing.borrow().get_definition(Some(&self.params));
                if ex_def.is_combined {
                    continue;
                }
                if let Some(recipe) = get_recipe(existing.borrow().item_type, item.borrow().item_type) {
                    let combined = Rc::new(RefCell::new(Item::new(recipe)));
                    let combined_name = combined.borrow().get_definition(Some(&self.params)).name;
                    unit.borrow_mut().equipped_items[i] = combined;
                    player.borrow_mut().item_inventory.retain(|x| !Rc::ptr_eq(x, item));
                    self.action_log
                        .push(format!("[Round {}] {}", self.current_round, action_display(action)));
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
        if (unit.borrow().equipped_items.len() as i32) >= self.params.max_item_slots {
            return PlayerActionResult::fail(&format!(
                "Unit already has {} items equipped",
                self.params.max_item_slots
            ));
        }
        player.borrow_mut().item_inventory.retain(|x| !Rc::ptr_eq(x, item));
        unit.borrow_mut().equipped_items.push(item.clone());
        self.action_log.push(format!("[Round {}] {}", self.current_round, action_display(action)));
        PlayerActionResult::ok(&format!(
            "Equipped {} on {:?}",
            item_def.name,
            unit.borrow().unit_type
        ))
    }

    // ── Helpers ──

    fn create_board(&self) -> BoardRef {
        let mut b = Board::new(
            crate::board::BoardKind::from_name(&self.params.board_type),
            self.params.board_size,
        );
        b.bench_size = self.params.bench_size;
        Rc::new(RefCell::new(b))
    }

    fn generate_shop_for_player(&mut self, player_id: i32) {
        let player = self.get_player(player_id);
        let (level, team) = {
            let p = player.borrow();
            (p.level, p.team)
        };
        let shop = self.unit_bag.generate_shop(level, team, self.params.shop_size);
        player.borrow_mut().shop_units = shop.into_iter().map(Some).collect();
    }

    fn return_shop_units_to_bag(&mut self, player_id: i32) {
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
        p.shop_units = vec![None; self.params.shop_size.max(0) as usize];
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

        // Clone benches (team remapped) for rendering parity.
        for (src, dst, team) in [(&team1_source, &combat_team1, Team::TEAM_1), (&team2_source, &combat_team2, Team::TEAM_2)] {
            let bench_pairs: Vec<(i32, UnitRef)> = src
                .borrow()
                .bench
                .iter()
                .filter_map(|(k, u)| u.as_ref().map(|x| (*k, x.clone())))
                .collect();
            for (k, u) in bench_pairs {
                let clone = crate::unit::Unit::clone_one(&u);
                clone.borrow_mut().team = team;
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
                let clone = crate::unit::Unit::clone_one(&u);
                clone.borrow_mut().team = team;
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

        let engine = CombatEngine::new(
            board,
            combat_team1,
            combat_team2,
            Some(combat_seed),
            None,
            Some(self.params.clone()),
        );
        self.combat_engines.insert(pairing.player1_id, engine);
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
                .filter(|u| u.borrow().is_alive())
                .count() as i32,
            2 => self
                .get_board(pairing.player1_id)
                .borrow()
                .get_units_by_team(Team::TEAM_2)
                .iter()
                .filter(|u| u.borrow().is_alive())
                .count() as i32,
            _ => 0,
        };
        let damage = self.params.base_combat_damage + surviving;
        let cr = CombatResult {
            player1_id: pairing.player1_id,
            player2_id: pairing.player2_id,
            winner: mapped_winner,
            damage_to_loser: damage,
            surviving_units: surviving,
            is_ghost_match: pairing.is_ghost_match,
        };
        self.last_round_results.push(cr.clone());
        let loser_id = match mapped_winner {
            1 => pairing.player2_id,
            2 => pairing.player1_id,
            _ => -1,
        };
        if loser_id > 0 && self.players.contains_key(&loser_id) && self.alive_players.contains(&loser_id) {
            let loser = self.get_player(loser_id);
            loser.borrow_mut().take_damage(damage);
            let hp = loser.borrow().health;
            self.action_log.push(format!(
                "[Round {}] Player {} takes {} damage (HP: {})",
                self.current_round, loser_id, damage, hp
            ));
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
        for u in units {
            let upos = u.borrow().position;
            u.borrow_mut().initial_position = upos;
            u.borrow_mut().round_reset();
            u.borrow_mut().team = team;
            let place_pos = u.borrow().position;
            if let Some(pos) = place_pos {
                board.borrow_mut().place_board_unit(&u, pos);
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
