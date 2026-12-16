use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use crate::dto::{PlayerAction, PlayerActionDto, PlayerActionType, PlayerGameState};
use crate::manager::PvPGameManager;
use crate::rng::DeterministicRandom;
use crate::types::UnitType;
use crate::Pos;

/// In-engine AI player interface (C# AIPlayer equivalent).
pub trait AIPlayerTrait {
    fn player_id(&self) -> i32;
    fn begin_preparation(&mut self, _state: &PlayerGameState) {}
    fn on_preparation_start(&mut self) {}
    fn on_combat_start(&mut self) {}
    fn on_round_end(&mut self) {}
    fn on_game_over(&mut self, _winner_id: Option<i32>) {}
    fn get_next_action(&mut self, state: &PlayerGameState) -> Option<PlayerAction>;
}

fn shuffled_positions(
    state: &PlayerGameState,
    rng: &mut DeterministicRandom,
) -> Vec<Pos> {
    let team = state.player.borrow().team;
    let mut positions = state.board.borrow().get_initial_positions(team);
    for i in (1..positions.len()).rev() {
        let j = rng.next_int((i + 1) as i32) as usize;
        positions.swap(i, j);
    }
    positions
}

fn bench_full(state: &PlayerGameState) -> bool {
    let p = state.player.borrow();
    p.bench.values().filter(|u| u.is_some()).count() >= state.params.bench_size as usize
}

fn board_full(state: &PlayerGameState) -> bool {
    let p = state.player.borrow();
    p.units_on_board.values().filter(|u| u.is_some()).count() >= p.max_units_on_board.max(0) as usize
}

fn try_place_one_shuffled(
    state: &PlayerGameState,
    shuffled: &Option<Vec<Pos>>,
    pos_idx: &mut usize,
    rng: &mut DeterministicRandom,
) -> Option<PlayerAction> {
    if shuffled.is_none() {
        // Caller initializes via ensure_shuffled before calling.
        let _ = rng;
        return None;
    }
    let team = state.player.borrow().team;
    let board = state.board.borrow();
    for bi in 0..state.params.bench_size {
        let Some(bench_unit) = board.get_bench_unit(team, bi) else { continue };
        let positions = shuffled.as_ref().unwrap();
        while *pos_idx < positions.len() && !board.is_empty_cell(positions[*pos_idx]) {
            *pos_idx += 1;
        }
        if *pos_idx >= positions.len() {
            return None;
        }
        let from = bench_unit.borrow().position?;
        let mut a = PlayerAction::new(state.player_id, PlayerActionType::MOVE_UNIT);
        a.from_position = Some(from);
        a.to_position = Some(positions[*pos_idx]);
        return Some(a);
    }
    None
}

pub struct RandomAIPlayer {
    player_id: i32,
    rng: DeterministicRandom,
    done_buying: bool,
    shuffled: Option<Vec<Pos>>,
    pos_idx: usize,
}

impl RandomAIPlayer {
    pub fn new(player_id: i32, seed: Option<i32>) -> Self {
        Self {
            player_id,
            rng: DeterministicRandom::new(seed.unwrap_or(0)),
            done_buying: false,
            shuffled: None,
            pos_idx: 0,
        }
    }
}

impl AIPlayerTrait for RandomAIPlayer {
    fn player_id(&self) -> i32 {
        self.player_id
    }
    fn begin_preparation(&mut self, _state: &PlayerGameState) {
        self.done_buying = false;
        self.shuffled = None;
        self.pos_idx = 0;
    }
    fn get_next_action(&mut self, state: &PlayerGameState) -> Option<PlayerAction> {
        if !self.done_buying {
            if bench_full(state) {
                self.done_buying = true;
            } else {
                let (gold, shop) = {
                    let p = state.player.borrow();
                    (
                        p.gold,
                        p.shop_units
                            .iter()
                            .map(|u| u.as_ref().map(|x| x.borrow().get_cost()))
                            .collect::<Vec<_>>(),
                    )
                };
                let available: Vec<i32> = shop
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.map(|cost| gold >= cost).unwrap_or(false))
                    .map(|(i, _)| i as i32)
                    .collect();
                if !available.is_empty() {
                    let pick = available[self.rng.next_int(available.len() as i32) as usize];
                    let mut a = PlayerAction::new(self.player_id, PlayerActionType::BUY_UNIT);
                    a.shop_index = Some(pick);
                    return Some(a);
                }
                self.done_buying = true;
            }
        }
        if board_full(state) {
            return None;
        }
        if self.shuffled.is_none() {
            self.shuffled = Some(shuffled_positions(state, &mut self.rng));
            self.pos_idx = 0;
        }
        try_place_one_shuffled(state, &self.shuffled, &mut self.pos_idx, &mut self.rng)
    }
}

pub struct FocusedAIPlayer {
    player_id: i32,
    rng: DeterministicRandom,
    target_types: HashSet<UnitType>,
    done_buying: bool,
    shuffled: Option<Vec<Pos>>,
    pos_idx: usize,
}

impl FocusedAIPlayer {
    pub fn new(player_id: i32, target_types: Vec<UnitType>, seed: Option<i32>) -> Self {
        // An empty set means "all shop-eligible units from the active config".
        let set: HashSet<UnitType> = target_types
            .into_iter()
            .filter(|t| !t.as_str().is_empty())
            .collect();
        Self {
            player_id,
            rng: DeterministicRandom::new(seed.unwrap_or(0)),
            target_types: set,
            done_buying: false,
            shuffled: None,
            pos_idx: 0,
        }
    }
}

impl AIPlayerTrait for FocusedAIPlayer {
    fn player_id(&self) -> i32 {
        self.player_id
    }
    fn begin_preparation(&mut self, _state: &PlayerGameState) {
        self.done_buying = false;
        self.shuffled = None;
        self.pos_idx = 0;
    }
    fn get_next_action(&mut self, state: &PlayerGameState) -> Option<PlayerAction> {
        if !self.done_buying {
            if bench_full(state) {
                self.done_buying = true;
            } else {
                let (gold, shop) = {
                    let p = state.player.borrow();
                    (
                        p.gold,
                        p.shop_units
                            .iter()
                            .map(|u| {
                                u.as_ref()
                                    .map(|x| {
                                        let b = x.borrow();
                                        (b.unit_type, b.get_cost())
                                    })
                            })
                            .collect::<Vec<_>>(),
                    )
                };
                for (i, slot) in shop.iter().enumerate() {
                    if let Some((ut, cost)) = slot {
                        if (self.target_types.is_empty() || self.target_types.contains(ut))
                            && gold >= *cost
                        {
                            let mut a = PlayerAction::new(self.player_id, PlayerActionType::BUY_UNIT);
                            a.shop_index = Some(i as i32);
                            return Some(a);
                        }
                    }
                }
                if gold >= state.params.reroll_cost {
                    return Some(PlayerAction::new(self.player_id, PlayerActionType::REROLL_SHOP));
                }
                self.done_buying = true;
            }
        }
        if board_full(state) {
            return None;
        }
        if self.shuffled.is_none() {
            self.shuffled = Some(shuffled_positions(state, &mut self.rng));
            self.pos_idx = 0;
        }
        // Place highest-level bench unit first (C# Focused behavior).
        let team = state.player.borrow().team;
        let mut bench_units: Vec<(i32, crate::UnitRef)> = Vec::new();
        {
            let board = state.board.borrow();
            for bi in 0..state.params.bench_size {
                if let Some(u) = board.get_bench_unit(team, bi) {
                    bench_units.push((bi, u));
                }
            }
        }
        bench_units.sort_by_key(|(_, u)| std::cmp::Reverse(u.borrow().level));
        let board = state.board.borrow();
        for (_bi, bench_unit) in &bench_units {
            let positions = self.shuffled.as_ref().unwrap();
            while self.pos_idx < positions.len() && !board.is_empty_cell(positions[self.pos_idx]) {
                self.pos_idx += 1;
            }
            if self.pos_idx >= positions.len() {
                return None;
            }
            let from = bench_unit.borrow().position?;
            let mut a = PlayerAction::new(self.player_id, PlayerActionType::MOVE_UNIT);
            a.from_position = Some(from);
            a.to_position = Some(positions[self.pos_idx]);
            return Some(a);
        }
        None
    }
}

pub struct OneTrickAIPlayer {
    player_id: i32,
    rng: DeterministicRandom,
    chosen_type: UnitType,
    done_buying: bool,
    shuffled: Option<Vec<Pos>>,
    pos_idx: usize,
}

impl OneTrickAIPlayer {
    pub fn new(player_id: i32, forced_type: Option<UnitType>, seed: Option<i32>) -> Self {
        let mut rng = DeterministicRandom::new(seed.unwrap_or(0));
        let chosen = forced_type.unwrap_or_else(|| pick_random_unit_type(&mut rng));
        Self {
            player_id,
            rng,
            chosen_type: chosen,
            done_buying: false,
            shuffled: None,
            pos_idx: 0,
        }
    }
}

pub fn pick_random_unit_type(rng: &mut DeterministicRandom) -> UnitType {
    let types = crate::params::default_params().shoppable_unit_types();
    if types.is_empty() {
        return UnitType::default();
    }
    types[rng.next_int(types.len() as i32) as usize]
}

impl AIPlayerTrait for OneTrickAIPlayer {
    fn player_id(&self) -> i32 {
        self.player_id
    }
    fn begin_preparation(&mut self, _state: &PlayerGameState) {
        self.done_buying = false;
        self.shuffled = None;
        self.pos_idx = 0;
    }
    fn get_next_action(&mut self, state: &PlayerGameState) -> Option<PlayerAction> {
        if !self.done_buying {
            if bench_full(state) {
                self.done_buying = true;
            } else {
                let (gold, shop) = {
                    let p = state.player.borrow();
                    (
                        p.gold,
                        p.shop_units
                            .iter()
                            .map(|u| {
                                u.as_ref()
                                    .map(|x| {
                                        let b = x.borrow();
                                        (b.unit_type, b.get_cost())
                                    })
                            })
                            .collect::<Vec<_>>(),
                    )
                };
                for (i, slot) in shop.iter().enumerate() {
                    if let Some((ut, cost)) = slot {
                        if *ut == self.chosen_type && gold >= *cost {
                            let mut a = PlayerAction::new(self.player_id, PlayerActionType::BUY_UNIT);
                            a.shop_index = Some(i as i32);
                            return Some(a);
                        }
                    }
                }
                if gold >= state.params.reroll_cost {
                    return Some(PlayerAction::new(self.player_id, PlayerActionType::REROLL_SHOP));
                }
                self.done_buying = true;
            }
        }
        if board_full(state) {
            return None;
        }
        if self.shuffled.is_none() {
            self.shuffled = Some(shuffled_positions(state, &mut self.rng));
            self.pos_idx = 0;
        }
        try_place_one_shuffled(state, &self.shuffled, &mut self.pos_idx, &mut self.rng)
    }
}

pub struct TwoTrickAIPlayer {
    player_id: i32,
    rng: DeterministicRandom,
    type1: UnitType,
    type2: UnitType,
    done_buying: bool,
    shuffled: Option<Vec<Pos>>,
    pos_idx: usize,
}

impl TwoTrickAIPlayer {
    pub fn new(player_id: i32, forced1: Option<UnitType>, forced2: Option<UnitType>, seed: Option<i32>) -> Self {
        let mut rng = DeterministicRandom::new(seed.unwrap_or(0));
        let (t1, t2) = match (forced1, forced2) {
            (Some(a), Some(b)) => (a, b),
            _ => {
                let types = crate::params::default_params().shoppable_unit_types();
                if types.is_empty() {
                    (UnitType::default(), UnitType::default())
                } else {
                    let first = types[rng.next_int(types.len() as i32) as usize];
                    let mut second = types[rng.next_int(types.len() as i32) as usize];
                    while second == first && types.len() > 1 {
                        second = types[rng.next_int(types.len() as i32) as usize];
                    }
                    (first, second)
                }
            }
        };
        Self {
            player_id,
            rng,
            type1: t1,
            type2: t2,
            done_buying: false,
            shuffled: None,
            pos_idx: 0,
        }
    }
}

impl AIPlayerTrait for TwoTrickAIPlayer {
    fn player_id(&self) -> i32 {
        self.player_id
    }
    fn begin_preparation(&mut self, _state: &PlayerGameState) {
        self.done_buying = false;
        self.shuffled = None;
        self.pos_idx = 0;
    }
    fn get_next_action(&mut self, state: &PlayerGameState) -> Option<PlayerAction> {
        if !self.done_buying {
            if bench_full(state) {
                self.done_buying = true;
            } else {
                let (gold, shop) = {
                    let p = state.player.borrow();
                    (
                        p.gold,
                        p.shop_units
                            .iter()
                            .map(|u| {
                                u.as_ref()
                                    .map(|x| {
                                        let b = x.borrow();
                                        (b.unit_type, b.get_cost())
                                    })
                            })
                            .collect::<Vec<_>>(),
                    )
                };
                for (i, slot) in shop.iter().enumerate() {
                    if let Some((ut, cost)) = slot {
                        if (*ut == self.type1 || *ut == self.type2) && gold >= *cost {
                            let mut a = PlayerAction::new(self.player_id, PlayerActionType::BUY_UNIT);
                            a.shop_index = Some(i as i32);
                            return Some(a);
                        }
                    }
                }
                if gold >= state.params.reroll_cost {
                    return Some(PlayerAction::new(self.player_id, PlayerActionType::REROLL_SHOP));
                }
                self.done_buying = true;
            }
        }
        if board_full(state) {
            return None;
        }
        if self.shuffled.is_none() {
            self.shuffled = Some(shuffled_positions(state, &mut self.rng));
            self.pos_idx = 0;
        }
        try_place_one_shuffled(state, &self.shuffled, &mut self.pos_idx, &mut self.rng)
    }
}

/// Agent driven purely by Observation DTOs + a policy function (C# DtoAgentPlayer).
pub struct DtoAgentPlayer {
    player_id: i32,
    manager: Rc<RefCell<PvPGameManager>>,
    policy: Box<dyn FnMut(&crate::dto::Observation) -> Option<PlayerActionDto>>,
}

impl DtoAgentPlayer {
    pub fn new(
        player_id: i32,
        manager: Rc<RefCell<PvPGameManager>>,
        policy: Box<dyn FnMut(&crate::dto::Observation) -> Option<PlayerActionDto>>,
    ) -> Self {
        Self { player_id, manager, policy }
    }
}

impl AIPlayerTrait for DtoAgentPlayer {
    fn player_id(&self) -> i32 {
        self.player_id
    }
    fn get_next_action(&mut self, _state: &PlayerGameState) -> Option<PlayerAction> {
        let obs = self.manager.borrow().get_observation_for_player(self.player_id);
        let mut dto = (self.policy)(&obs)?;
        if dto.action_type == crate::dto::DtoActionType::DONE {
            return None;
        }
        dto.player_id = self.player_id;
        match self.manager.borrow().try_resolve_dto_action(&dto) {
            Ok(Some(action)) => Some(action),
            _ => None,
        }
    }
}

pub fn all_shoppable_types() -> Vec<UnitType> {
    crate::params::default_params().shoppable_unit_types()
}
