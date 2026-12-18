use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use crate::dto::{PlayerAction, PlayerActionDto, PlayerActionType, PlayerGameState};
use crate::manager::{best_carousel_entry, CarouselEntry, PvPGameManager};
use crate::rng::DeterministicRandom;
use crate::types::UnitType;
use crate::{ItemRef, Pos, UnitRef};

/// In-engine AI player interface (C# AIPlayer equivalent).
pub trait AIPlayerTrait {
    fn player_id(&self) -> i32;
    fn begin_preparation(&mut self, _state: &PlayerGameState) {}
    fn on_preparation_start(&mut self) {}
    fn on_combat_start(&mut self) {}
    fn on_round_end(&mut self) {}
    fn on_game_over(&mut self, _winner_id: Option<i32>) {}
    /// Choose a remaining carousel entry index when it is this seat's pick.
    /// Baseline bots override this with their own preference/random strategy.
    fn pick_carousel_entry(&mut self, entries: &[CarouselEntry]) -> Option<usize> {
        if entries.is_empty() {
            None
        } else {
            Some(best_carousel_entry(entries))
        }
    }
    fn get_next_action(&mut self, state: &PlayerGameState) -> Option<PlayerAction>;
}

fn best_matching_carousel_entry(
    entries: &[CarouselEntry],
    mut preferred: impl FnMut(UnitType) -> bool,
) -> Option<usize> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| preferred(entry.unit_type))
        .max_by(|(ia, a), (ib, b)| {
            a.score().cmp(&b.score()).then_with(|| ib.cmp(ia))
        })
        .map(|(idx, _)| idx)
}

/// Prefer the highest-scoring entry matching a bot's preferred unit types;
/// fall back to the highest-scoring remaining entry when none match.
fn preferred_carousel_entry(
    entries: &[CarouselEntry],
    preferred: impl FnMut(UnitType) -> bool,
) -> Option<usize> {
    if entries.is_empty() {
        return None;
    }
    best_matching_carousel_entry(entries, preferred)
        .or_else(|| Some(best_carousel_entry(entries)))
}

fn make_equip_action(player_id: i32, item: ItemRef, unit: UnitRef) -> PlayerAction {
    let mut action = PlayerAction::new(player_id, PlayerActionType::EQUIP_ITEM);
    action.equip_item = Some(item);
    action.equip_target_unit = Some(unit);
    action
}

/// Next automatic equipment action for a baseline bot:
/// 1. Prefer combining an inventory component with a compatible basic item
///    already equipped on an owned unit (anywhere it yields a combined item).
/// 2. Otherwise equip the first inventory item onto the first owned unit with
///    a free item slot (board units in position order, then bench units).
/// Returns `None` when the inventory is empty or no owned unit can take an item.
fn equip_action_from_inventory(state: &PlayerGameState) -> Option<PlayerAction> {
    let (items, units) = {
        let p = state.player.borrow();
        if p.item_inventory.is_empty() {
            return None;
        }
        let mut units: Vec<UnitRef> = Vec::new();
        for unit in p.units_on_board.values().flatten() {
            if !unit.borrow().is_placeable_token() {
                units.push(unit.clone());
            }
        }
        for unit in p.bench.values().flatten() {
            units.push(unit.clone());
        }
        if units.is_empty() {
            return None;
        }
        (p.item_inventory.clone(), units)
    };
    let mut fallback: Option<(ItemRef, UnitRef)> = None;
    for item in items {
        let (item_type, already_selected) = {
            let ib = item.borrow();
            (ib.item_type, ib.selected_unit_id.is_some())
        };
        let def_opt = state.params.item_definitions.get(&item_type);
        if def_opt.map(|d| d.is_consumable && (d.consume_keep_in_inventory || already_selected || d.consume_toggle_flag.is_some())).unwrap_or(false) {
            continue;
        }
        if def_opt.map(|d| d.is_consumable).unwrap_or(false) {
            continue;
        }
        let item_is_basic = def_opt
            .map(|d| !d.is_combined && !d.is_special)
            .unwrap_or(false);
        for unit in &units {
            let equipped_types: Vec<_> = unit
                .borrow()
                .equipped_items
                .iter()
                .map(|it| it.borrow().item_type)
                .collect();
            let can_combine = item_is_basic
                && equipped_types.iter().any(|existing| {
                    state
                        .params
                        .item_definitions
                        .get(existing)
                        .map(|d| !d.is_combined)
                        .unwrap_or(false)
                        && state.params.get_recipe(*existing, item_type).is_some()
                });
            if can_combine {
                return Some(make_equip_action(
                    state.player_id,
                    item.clone(),
                    unit.clone(),
                ));
            }
            let can_direct_equip = (equipped_types.len() as i32) < state.params.max_item_slots
                && def_opt
                    .map(|d| !d.unique || !equipped_types.contains(&item_type))
                    .unwrap_or(true)
                && def_opt
                    .and_then(|d| d.grants_trait)
                    .map(|gt| {
                        !crate::traits::unit_traits_with_items(unit, Some(&state.params))
                            .contains(&gt)
                    })
                    .unwrap_or(true);
            if fallback.is_none() && can_direct_equip {
                fallback = Some((item.clone(), unit.clone()));
            }
        }
    }
    fallback.map(|(item, unit)| make_equip_action(state.player_id, item, unit))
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
    p.used_board_slots() >= p.effective_max_units_on_board()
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
    fn pick_carousel_entry(&mut self, entries: &[CarouselEntry]) -> Option<usize> {
        if entries.is_empty() {
            None
        } else {
            Some(self.rng.next_int(entries.len() as i32) as usize)
        }
    }
    fn get_next_action(&mut self, state: &PlayerGameState) -> Option<PlayerAction> {
        if let Some(action) = equip_action_from_inventory(state) {
            return Some(action);
        }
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
    fn pick_carousel_entry(&mut self, entries: &[CarouselEntry]) -> Option<usize> {
        if entries.is_empty() {
            return None;
        }
        if self.target_types.is_empty() {
            return Some(best_carousel_entry(entries));
        }
        let target_types = &self.target_types;
        preferred_carousel_entry(entries, |ut| target_types.contains(&ut))
    }
    fn get_next_action(&mut self, state: &PlayerGameState) -> Option<PlayerAction> {
        if let Some(action) = equip_action_from_inventory(state) {
            return Some(action);
        }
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
        Self::new_with_params(player_id, forced_type, seed, &crate::params::default_params())
    }

    pub fn new_with_params(
        player_id: i32,
        forced_type: Option<UnitType>,
        seed: Option<i32>,
        params: &crate::params::GameParams,
    ) -> Self {
        let mut rng = DeterministicRandom::new(seed.unwrap_or(0));
        let chosen = forced_type.unwrap_or_else(|| pick_random_unit_type_from(&mut rng, params));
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
    pick_random_unit_type_from(rng, &crate::params::default_params())
}

pub fn pick_random_unit_type_from(
    rng: &mut DeterministicRandom,
    params: &crate::params::GameParams,
) -> UnitType {
    let types = params.shoppable_unit_types();
    if types.is_empty() {
        return UnitType::default();
    }
    types[rng.next_int(types.len() as i32) as usize]
}

impl AIPlayerTrait for OneTrickAIPlayer {
    fn player_id(&self) -> i32 {
        self.player_id
    }
    fn begin_preparation(&mut self, state: &PlayerGameState) {
        if !state.params.units.contains_key(&self.chosen_type) {
            self.chosen_type = pick_random_unit_type_from(&mut self.rng, &state.params);
        }
        self.done_buying = false;
        self.shuffled = None;
        self.pos_idx = 0;
    }
    fn pick_carousel_entry(&mut self, entries: &[CarouselEntry]) -> Option<usize> {
        let chosen = self.chosen_type;
        preferred_carousel_entry(entries, |ut| ut == chosen)
    }
    fn get_next_action(&mut self, state: &PlayerGameState) -> Option<PlayerAction> {
        if let Some(action) = equip_action_from_inventory(state) {
            return Some(action);
        }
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
        Self::new_with_params(player_id, forced1, forced2, seed, &crate::params::default_params())
    }

    pub fn new_with_params(
        player_id: i32,
        forced1: Option<UnitType>,
        forced2: Option<UnitType>,
        seed: Option<i32>,
        params: &crate::params::GameParams,
    ) -> Self {
        let mut rng = DeterministicRandom::new(seed.unwrap_or(0));
        let (t1, t2) = match (forced1, forced2) {
            (Some(a), Some(b)) => (a, b),
            _ => {
                let types = params.shoppable_unit_types();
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
    fn begin_preparation(&mut self, state: &PlayerGameState) {
        if !state.params.units.contains_key(&self.type1)
            || !state.params.units.contains_key(&self.type2)
        {
            let types = state.params.shoppable_unit_types();
            if !types.is_empty() {
                let first = types[self.rng.next_int(types.len() as i32) as usize];
                let mut second = types[self.rng.next_int(types.len() as i32) as usize];
                while second == first && types.len() > 1 {
                    second = types[self.rng.next_int(types.len() as i32) as usize];
                }
                self.type1 = first;
                self.type2 = second;
            }
        }
        self.done_buying = false;
        self.shuffled = None;
        self.pos_idx = 0;
    }
    fn pick_carousel_entry(&mut self, entries: &[CarouselEntry]) -> Option<usize> {
        let (t1, t2) = (self.type1, self.type2);
        preferred_carousel_entry(entries, |ut| ut == t1 || ut == t2)
    }
    fn get_next_action(&mut self, state: &PlayerGameState) -> Option<PlayerAction> {
        if let Some(action) = equip_action_from_inventory(state) {
            return Some(action);
        }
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
