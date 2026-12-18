use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use crate::items::ItemType;
use crate::params::GameParams;
use crate::types::Team;
use crate::{ItemRef, Pos, PlayerRef, UnitRef};

/// Per-player pool of basic component copies. PvE component loot pulls from
/// this bag; carousel rounds refill it with one copy of every component.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComponentBag {
    counts: BTreeMap<ItemType, i32>,
}

impl ComponentBag {
    pub fn new(component_types: &[ItemType], initial_count: i32) -> Self {
        let count = initial_count.max(0);
        let counts = component_types.iter().map(|it| (*it, count)).collect();
        Self { counts }
    }

    pub fn count(&self, item: ItemType) -> i32 {
        self.counts.get(&item).copied().unwrap_or(0)
    }

    pub fn total(&self) -> i32 {
        self.counts.values().copied().sum()
    }

    pub fn is_empty(&self) -> bool {
        self.total() <= 0
    }

    pub fn counts(&self) -> &BTreeMap<ItemType, i32> {
        &self.counts
    }

    /// Add one copy of every component in `component_types`.
    pub fn add_one_of_each(&mut self, component_types: &[ItemType]) {
        for it in component_types {
            *self.counts.entry(*it).or_insert(0) += 1;
        }
    }

    pub fn set_count(&mut self, item: ItemType, count: i32) {
        self.counts.insert(item, count.max(0));
    }

    /// Remove and return the component copy at `index` in deterministic bag
    /// order. Each remaining copy occupies one slot, so callers sampling in
    /// `0..total()` draw uniformly among copies (higher counts are likelier).
    pub fn take_at_index(&mut self, index: i32) -> Option<ItemType> {
        if index < 0 {
            return None;
        }
        let mut remaining = index;
        for (item, count) in self.counts.iter_mut() {
            if *count <= 0 {
                continue;
            }
            if remaining < *count {
                *count -= 1;
                return Some(*item);
            }
            remaining -= *count;
        }
        None
    }
}

/// Unified view of a single shop slot (either a unit or a special shop item).
#[derive(Clone, Debug)]
pub enum ShopOffer {
    Unit(UnitRef),
    Item { item_type: ItemType, cost: i32 },
}

/// Player state. The C# legacy helpers that bypass SharedUnitBag
/// (GenerateShop/RerollShop with a static unseeded Random) are intentionally
/// omitted; Manager/shop flows use SharedUnitBag like the C# PvP path.
#[derive(Debug)]
pub struct Player {
    pub player_id: i32,
    pub team: Team,
    pub health: i32,
    pub gold: i32,
    pub level: i32,
    pub experience: i32,
    pub max_units_on_board: i32,
    pub win_streak: i32,
    pub loss_streak: i32,
    pub shop_units: Vec<Option<UnitRef>>,
    /// Parallel item offers mixed into shop slots (when `Some`, the matching `shop_units[i]` is `None`).
    pub shop_item_offers: Vec<Option<(ItemType, i32)>>,
    pub rerolls_this_turn: i32,
    /// Monotonic counter incremented whenever a unit is placed from bench onto the board
    /// (used for TFT's "last placed from bench" strongest-unit tiebreaker).
    pub next_placed_order: u64,
    pub params: Rc<GameParams>,
    pub bench: BTreeMap<i32, Option<UnitRef>>,
    pub units_on_board: BTreeMap<Pos, Option<UnitRef>>,
    pub item_inventory: Vec<ItemRef>,
    pub component_bag: ComponentBag,
    /// Unit types explicitly unlocked by this player (used when `params.enforce_unit_unlocks` is true).
    pub unlocked_units: std::collections::BTreeSet<crate::types::UnitType>,
    /// Persistent per-player boolean flags toggled by reusable items or traits (e.g. `"record_side_b"`).
    pub flags: std::collections::BTreeSet<String>,
    /// Persistent per-player numeric counters (e.g. `"collab_inspirations"`, shared reward tracks).
    pub trait_counters: BTreeMap<String, f64>,
    /// Cell-level hex overlay tags (e.g. `"spotlight_hex"` at a random back corner); units may stand directly on them.
    pub hex_overlays: BTreeMap<Pos, String>,
    /// Bonus max player level granted by equipped special items (e.g. `+1` for Level 11).
    pub bonus_max_level: i32,
    /// Queued Armory/choice modal prompts awaiting `PICK_CHOICE`.
    pub pending_choices: Vec<crate::dto::PendingChoice>,
    /// Decibel mixer allocation across 4 stat channels `[AD, SP, AS, Armor/MR]`.
    pub mixer_allocation: [i32; 4],
    /// Currently featured band trait chosen by a Producer-style Armory prompt.
    pub featured_band: Option<crate::traits::TraitType>,
}

pub fn ptr_key_unit(u: &UnitRef) -> usize {
    Rc::as_ptr(u) as usize
}
pub fn ptr_key_item(i: &ItemRef) -> usize {
    Rc::as_ptr(i) as usize
}

impl Player {
    pub fn new(player_id: i32, team: Team, params: Rc<GameParams>) -> PlayerRef {
        let mut bench = BTreeMap::new();
        for i in 0..params.bench_size {
            bench.insert(i, None);
        }
        let component_bag =
            ComponentBag::new(&params.bag_component_item_types(), params.initial_component_bag_count);
        let p = Player {
            player_id,
            team,
            health: params.initial_player_health,
            gold: params.initial_player_gold,
            level: params.initial_player_level,
            experience: 0,
            max_units_on_board: params.initial_player_level,
            win_streak: 0,
            loss_streak: 0,
            shop_units: vec![None; 5],
            shop_item_offers: vec![None; 5],
            rerolls_this_turn: 0,
            next_placed_order: 1,
            bench,
            units_on_board: BTreeMap::new(),
            item_inventory: Vec::new(),
            component_bag,
            unlocked_units: std::collections::BTreeSet::new(),
            flags: std::collections::BTreeSet::new(),
            trait_counters: BTreeMap::new(),
            hex_overlays: BTreeMap::new(),
            bonus_max_level: 0,
            pending_choices: Vec::new(),
            mixer_allocation: [0; 4],
            featured_band: None,
            params: params.clone(),
        };
        let max_units = p.max_units_on_board;
        let _ = max_units;
        Rc::new(RefCell::new(p))
    }

    pub fn add_unit_to_bench(&mut self, unit: &UnitRef, bench_index: i32) -> bool {
        if bench_index == -1 {
            for i in 0..self.params.bench_size {
                if !self.bench.contains_key(&i) || self.bench[&i].is_none() {
                    unit.borrow_mut().position = Some((-(self.team as i32), i));
                    self.bench.insert(i, Some(unit.clone()));
                    return true;
                }
            }
            false
        } else if bench_index >= 0
            && bench_index < self.params.bench_size
            && (!self.bench.contains_key(&bench_index) || self.bench[&bench_index].is_none())
        {
            unit.borrow_mut().position = Some((-(self.team as i32), bench_index));
            self.bench.insert(bench_index, Some(unit.clone()));
            true
        } else {
            false
        }
    }

    /// Effective board unit cap: base `max_units_on_board` plus any
    /// `team_size_bonus` from equipped items on owned bench/board units and
    /// (when `team_size_applies_in_inventory` is true) items in `item_inventory`.
    pub fn effective_max_units_on_board(&self) -> i32 {
        let mut bonus = 0i32;
        for it in &self.item_inventory {
            let ib = it.borrow();
            if let Some(def) = ib.definition_ref(Some(&self.params)) {
                if def.team_size_applies_in_inventory {
                    bonus += def.team_size_bonus;
                }
            }
        }
        for u in self
            .bench
            .values()
            .flatten()
            .chain(self.units_on_board.values().flatten())
        {
            for it in &u.borrow().equipped_items {
                let ib = it.borrow();
                if let Some(def) = ib.definition_ref(Some(&self.params)) {
                    bonus += def.team_size_bonus;
                }
            }
        }
        (self.max_units_on_board + bonus).max(0)
    }

    /// Total board slots currently occupied (summing each unit's configured `boardSlots`).
    pub fn used_board_slots(&self) -> i32 {
        self.units_on_board
            .values()
            .flatten()
            .map(|u| self.params.unit_board_slots(&u.borrow().unit_type))
            .sum()
    }

    pub fn record_placed_from_bench(&mut self, unit: &UnitRef) {
        let order = self.next_placed_order;
        self.next_placed_order = self.next_placed_order.saturating_add(1);
        unit.borrow_mut().placed_order = order;
    }

    pub fn add_unit_to_board(&mut self, unit: &UnitRef, position: Pos) -> bool {
        let need = self.params.unit_board_slots(&unit.borrow().unit_type);
        if self.used_board_slots() + need > self.effective_max_units_on_board() {
            return false;
        }
        if let Some(Some(_)) = self.units_on_board.get(&position) {
            return false;
        }
        unit.borrow_mut().position = Some(position);
        self.units_on_board.insert(position, Some(unit.clone()));
        true
    }

    pub fn add_unit(&mut self, unit: &UnitRef) -> bool {
        let used = self.bench.values().filter(|u| u.is_some()).count();
        if (used as i32) < self.params.bench_size {
            return self.add_unit_to_bench(unit, -1);
        }
        let need = self.params.unit_board_slots(&unit.borrow().unit_type);
        if self.used_board_slots() + need <= self.effective_max_units_on_board() {
            let mut i = 0;
            loop {
                let pos = (i, 0);
                if !self.units_on_board.contains_key(&pos) {
                    return self.add_unit_to_board(unit, pos);
                }
                i += 1;
            }
        }
        false
    }

    pub fn remove_unit(&mut self, unit: &UnitRef) -> bool {
        let Some(pos) = unit.borrow().position else { return false };
        if pos.0 == -(self.team as i32) {
            let idx = pos.1;
            if let Some(Some(u)) = self.bench.get(&idx) {
                if Rc::ptr_eq(u, unit) {
                    self.bench.insert(idx, None);
                    return true;
                }
            }
        } else if pos.0 >= 0 {
            if let Some(Some(u)) = self.units_on_board.get(&pos) {
                if Rc::ptr_eq(u, unit) {
                    self.units_on_board.remove(&pos);
                    return true;
                }
            }
        }
        false
    }

    pub fn effective_max_level(&self) -> i32 {
        self.params.max_level() + self.bonus_max_level.max(0)
    }

    pub fn shop_offer(&self, idx: usize) -> Option<ShopOffer> {
        if let Some(Some((it, cost))) = self.shop_item_offers.get(idx) {
            return Some(ShopOffer::Item { item_type: *it, cost: *cost });
        }
        if let Some(Some(u)) = self.shop_units.get(idx) {
            return Some(ShopOffer::Unit(u.clone()));
        }
        None
    }

    pub fn gain_experience(&mut self, amount: i32) {
        self.experience += amount;
        let cap = self.effective_max_level();
        while self.level < cap {
            let needed = self.xp_to_next_level();
            if needed <= 0 || self.experience < needed {
                break;
            }
            self.experience -= needed;
            self.level += 1;
            self.max_units_on_board = self.level;
        }
        if self.level >= cap {
            self.experience = 0;
        }
    }

    pub fn xp_to_next_level(&self) -> i32 {
        if self.level >= self.effective_max_level() {
            return 0;
        }
        let idx = self.level as usize;
        if idx < self.params.xp_per_level.len() {
            let v = self.params.xp_per_level[idx];
            if v > 0 {
                return v;
            }
        }
        self.params.xp_for_level_11.max(1)
    }

    pub fn take_damage(&mut self, damage: i32) {
        self.health = (self.health - damage).max(0);
    }

    pub fn is_alive(&self) -> bool {
        self.health > 0
    }

    pub fn get_total_unit_count(&self) -> i32 {
        (self.bench.values().filter(|u| u.is_some()).count()
            + self.units_on_board.values().filter(|u| u.is_some()).count()) as i32
    }

    pub fn to_array(&self) -> Vec<f32> {
        let bench_used = self.bench.values().filter(|u| u.is_some()).count();
        let board_used = self.units_on_board.values().filter(|u| u.is_some()).count();
        vec![
            self.health as f32 / 100.0,
            self.gold as f32 / 100.0,
            self.level as f32 / 10.0,
            self.experience as f32 / 20.0,
            bench_used as f32 / (self.params.bench_size.max(1) as f32),
            board_used as f32 / (self.units_on_board.len().max(1) as f32),
            self.rerolls_this_turn as f32 / 10.0,
        ]
    }

    pub fn set_units_on_board_from_list(&mut self, units: &[UnitRef]) {
        self.units_on_board.clear();
        for u in units {
            let pos = u.borrow().position.expect("unit must have a position");
            self.units_on_board.insert(pos, Some(u.clone()));
        }
    }

    pub fn get_units_on_board_list(&self) -> Vec<UnitRef> {
        self.units_on_board
            .values()
            .flatten()
            .cloned()
            .collect()
    }

    /// Deep clone registering clones in shared maps (fork support).
    pub fn clone_with_maps(
        player: &PlayerRef,
        unit_map: &mut HashMap<usize, UnitRef>,
        item_map: &mut HashMap<usize, ItemRef>,
    ) -> PlayerRef {
        let (owned, scalars) = {
            let p = player.borrow();
            let mut owned: Vec<UnitRef> = Vec::new();
            owned.extend(p.bench.values().flatten().cloned());
            owned.extend(p.units_on_board.values().flatten().cloned());
            owned.extend(p.shop_units.iter().flatten().cloned());
            (
                owned,
                (
                    p.player_id,
                    p.team,
                    p.health,
                    p.gold,
                    p.level,
                    p.experience,
                    p.max_units_on_board,
                    p.win_streak,
                    p.loss_streak,
                    p.rerolls_this_turn,
                    p.next_placed_order,
                    p.component_bag.clone(),
                    p.unlocked_units.clone(),
                    p.flags.clone(),
                    p.trait_counters.clone(),
                    p.params.clone(),
                ),
            )
        };
        crate::unit::Unit::clone_set(&owned, unit_map, item_map);
        let (
            pid,
            team,
            health,
            gold,
            level,
            xp,
            max_units,
            win_streak,
            loss_streak,
            rerolls,
            next_placed_order,
            component_bag,
            unlocked_units,
            flags,
            trait_counters,
            params,
        ) = scalars;
        let bench_size = params.bench_size;
        let mut bench = BTreeMap::new();
        for i in 0..bench_size {
            bench.insert(i, None);
        }
        let np = Rc::new(RefCell::new(Player {
            player_id: pid,
            team,
            health,
            gold,
            level,
            experience: xp,
            max_units_on_board: max_units,
            win_streak,
            loss_streak,
            shop_units: Vec::new(),
            shop_item_offers: Vec::new(),
            rerolls_this_turn: rerolls,
            next_placed_order,
            params,
            bench,
            units_on_board: BTreeMap::new(),
            item_inventory: Vec::new(),
            component_bag,
            unlocked_units,
            flags,
            trait_counters,
            hex_overlays: BTreeMap::new(),
            bonus_max_level: 0,
            pending_choices: Vec::new(),
            mixer_allocation: [0; 4],
            featured_band: None,
        }));
        {
            let p = player.borrow();
            let mut nb = np.borrow_mut();
            nb.hex_overlays = p.hex_overlays.clone();
            nb.bonus_max_level = p.bonus_max_level;
            nb.pending_choices = p.pending_choices.clone();
            nb.mixer_allocation = p.mixer_allocation;
            nb.featured_band = p.featured_band;
            nb.shop_item_offers = p.shop_item_offers.clone();
            for (i, u) in p.bench.iter() {
                if let Some(u) = u {
                    let c = unit_map.get(&ptr_key_unit(u)).cloned();
                    nb.bench.insert(*i, c);
                }
            }
            for (pos, u) in p.units_on_board.iter() {
                if let Some(u) = u {
                    if let Some(c) = unit_map.get(&ptr_key_unit(u)) {
                        nb.units_on_board.insert(*pos, Some(c.clone()));
                    }
                }
            }
            nb.shop_units = p
                .shop_units
                .iter()
                .map(|s| s.as_ref().and_then(|u| unit_map.get(&ptr_key_unit(u)).cloned()))
                .collect();
            nb.item_inventory = p
                .item_inventory
                .iter()
                .map(|it| {
                    let k = ptr_key_item(it);
                    item_map
                        .entry(k)
                        .or_insert_with(|| Rc::new(RefCell::new(it.borrow().clone_item())))
                        .clone()
                })
                .collect();
        }
        np
    }

    pub fn clone_player(player: &PlayerRef) -> PlayerRef {
        let mut um = HashMap::new();
        let mut im = HashMap::new();
        Self::clone_with_maps(player, &mut um, &mut im)
    }
}
