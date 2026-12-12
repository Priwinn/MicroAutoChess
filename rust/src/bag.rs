use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use crate::params::GameParams;
use crate::rng::DeterministicRandom;
use crate::types::{Team, UnitRarity, UnitType};
use crate::UnitRef;

pub const SHOPPABLE_TYPES: [UnitType; 9] = [
    UnitType::WARRIOR,
    UnitType::ARCHER,
    UnitType::MAGE,
    UnitType::TANK,
    UnitType::ASSASSIN,
    UnitType::LIGHTNING_MAGE,
    UnitType::ICE_TANK,
    UnitType::EARTH_TANK,
    UnitType::FOREST_ARCHER,
];

#[derive(Debug)]
pub struct SharedUnitBag {
    pool: HashMap<UnitType, i32>,
    params: Rc<GameParams>,
    rng: DeterministicRandom,
    seed: Option<i32>,
}

impl SharedUnitBag {
    pub fn new(params: Rc<GameParams>, seed: Option<i32>) -> Self {
        let mut bag = SharedUnitBag {
            pool: HashMap::new(),
            params: params.clone(),
            rng: DeterministicRandom::new(seed.unwrap_or(0)),
            seed,
        };
        bag.reset_pool();
        bag
    }

    fn reset_pool(&mut self) {
        for ut in SHOPPABLE_TYPES {
            let rarity = self
                .params
                .unit_type_rarities
                .get(&ut)
                .copied()
                .unwrap_or(UnitRarity::COMMON);
            let sz = self.params.pool_sizes.get(&rarity).copied().unwrap_or(0);
            self.pool.insert(ut, sz);
        }
    }

    pub fn get_remaining(&self, ut: UnitType) -> i32 {
        self.pool.get(&ut).copied().unwrap_or(0)
    }

    pub fn total_remaining(&self) -> i32 {
        self.pool.values().sum()
    }

    pub fn get_remaining_by_type(&self) -> BTreeMap<UnitType, i32> {
        SHOPPABLE_TYPES.iter().map(|ut| (*ut, self.get_remaining(*ut))).collect()
    }

    pub fn generate_shop(&mut self, player_level: i32, team: Team, shop_size: i32) -> Vec<UnitRef> {
        (0..shop_size).map(|_| self.draw_unit(player_level, team)).collect()
    }

    fn draw_unit(&mut self, player_level: i32, team: Team) -> UnitRef {
        if self.total_remaining() == 0 {
            self.reset_pool();
        }
        let mut available: Vec<UnitType> = Vec::new();
        for _ in 0..500 {
            let rolled = self.roll_rarity(player_level);
            available = SHOPPABLE_TYPES
                .iter()
                .copied()
                .filter(|ut| {
                    self.params
                        .unit_type_rarities
                        .get(ut)
                        .copied()
                        .unwrap_or(UnitRarity::COMMON)
                        == rolled
                        && self.get_remaining(*ut) > 0
                })
                .collect();
            if !available.is_empty() {
                break;
            }
        }
        if available.is_empty() {
            available = SHOPPABLE_TYPES
                .iter()
                .copied()
                .filter(|ut| self.get_remaining(*ut) > 0)
                .collect();
        }
        assert!(!available.is_empty(), "Unit bag is empty! Cannot draw more units.");
        let total_weight: i32 = available.iter().map(|ut| self.get_remaining(*ut)).sum();
        let roll = self.rng.next_int(total_weight);
        let mut accum = 0;
        let mut chosen = available[0];
        for ut in &available {
            accum += self.get_remaining(*ut);
            if roll < accum {
                chosen = *ut;
                break;
            }
        }
        *self.pool.get_mut(&chosen).unwrap() -= 1;
        let rarity = self
            .params
            .unit_type_rarities
            .get(&chosen)
            .copied()
            .unwrap_or(UnitRarity::COMMON);
        crate::unit::Unit::new(chosen, rarity, team, self.params.clone())
    }

    fn roll_rarity(&mut self, player_level: i32) -> UnitRarity {
        let rows = &self.params.rarity_probabilities;
        let idx = (player_level.clamp(1, rows.len() as i32) - 1) as usize;
        let dist = &rows[idx];
        let roll = self.rng.next_double();
        let mut accum = 0.0;
        for (i, p) in dist.iter().enumerate() {
            accum += p;
            if roll <= accum {
                // C# returns (UnitRarity)(i + 1); enum starts at COMMON=1.
                return UnitRarity::from_index(i);
            }
        }
        UnitRarity::COMMON
    }

    pub fn return_unit(&mut self, unit: &UnitRef) {
        let ut = unit.borrow().unit_type;
        *self.pool.entry(ut).or_insert(0) += 1;
    }

    pub fn return_units(&mut self, units: &[UnitRef]) {
        for u in units {
            self.return_unit(u);
        }
    }

    pub fn clone_bag(&self) -> Self {
        let mut b = SharedUnitBag {
            pool: self.pool.clone(),
            params: self.params.clone(),
            rng: self.rng.clone(),
            seed: self.seed,
        };
        b.rng = self.rng.clone();
        b
    }

    pub fn set_seed(&mut self, seed: i32) {
        self.seed = Some(seed);
        self.rng = DeterministicRandom::new(seed);
    }

    pub fn get_seed(&self) -> Option<i32> {
        self.seed
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchPairing {
    pub player1_id: i32,
    pub player2_id: i32,
    pub is_ghost_match: bool,
}

#[derive(Debug)]
pub struct PvPMatchmaker {
    rng: DeterministicRandom,
    recent_opponents: HashMap<i32, Vec<i32>>,
    pub history_depth: i32,
}

impl PvPMatchmaker {
    pub fn new(rng: DeterministicRandom) -> Self {
        Self {
            rng,
            recent_opponents: HashMap::new(),
            history_depth: 3,
        }
    }

    pub fn clone_matchmaker(&self) -> Self {
        Self {
            rng: self.rng.clone(),
            recent_opponents: self.recent_opponents.clone(),
            history_depth: self.history_depth,
        }
    }

    pub fn generate_pairings(&mut self, alive: &[i32]) -> Vec<MatchPairing> {
        if alive.len() < 2 {
            return Vec::new();
        }
        let mut ids: Vec<i32> = alive.to_vec();
        self.shuffle(&mut ids);

        let mut ghost_source: Option<i32> = None;
        if ids.len() % 2 != 0 {
            let ghost_fighter = *ids.last().unwrap();
            let candidates: Vec<i32> = ids[..ids.len() - 1].iter().copied().filter(|c| *c != ghost_fighter).collect();
            if !candidates.is_empty() {
                let pick = self.rng.next_int(candidates.len() as i32) as usize;
                ghost_source = Some(candidates[pick]);
            }
        }

        let mut pairings = Vec::new();
        let mut unpaired = ids.clone();
        if let Some(gs) = ghost_source {
            if unpaired.len() % 2 != 0 {
                let ghost_fighter = *unpaired.last().unwrap();
                unpaired.pop();
                self.pair_players(&unpaired, &mut pairings);
                pairings.push(MatchPairing {
                    player1_id: ghost_fighter,
                    player2_id: gs,
                    is_ghost_match: true,
                });
            } else {
                self.pair_players(&unpaired, &mut pairings);
            }
        } else {
            self.pair_players(&unpaired, &mut pairings);
        }

        for p in &pairings {
            self.record_opponent(p.player1_id, p.player2_id);
            if !p.is_ghost_match {
                self.record_opponent(p.player2_id, p.player1_id);
            }
        }
        pairings
    }

    fn pair_players(&mut self, players: &[i32], pairings: &mut Vec<MatchPairing>) {
        let mut available: HashSet<i32> = players.iter().copied().collect();
        for pid in players {
            if !available.contains(pid) {
                continue;
            }
            available.remove(pid);
            let mut best: Option<i32> = None;
            let mut best_score = i32::MAX;
            // Sorted iteration: HashSet order is randomized per process and
            // would make pairing tie-breaks nondeterministic across runs.
            let mut candidates: Vec<i32> = available.iter().copied().collect();
            candidates.sort();
            for oid in &candidates {
                let recency = self.get_recency(*pid, *oid);
                if recency < best_score {
                    best_score = recency;
                    best = Some(*oid);
                }
            }
            let Some(best_oid) = best else { break };
            available.remove(&best_oid);
            if self.rng.next_int(2) == 0 {
                pairings.push(MatchPairing { player1_id: *pid, player2_id: best_oid, is_ghost_match: false });
            } else {
                pairings.push(MatchPairing { player1_id: best_oid, player2_id: *pid, is_ghost_match: false });
            }
        }
    }

    fn get_recency(&self, player_id: i32, opponent_id: i32) -> i32 {
        let Some(history) = self.recent_opponents.get(&player_id) else { return 0 };
        for i in (0..history.len()).rev() {
            if history[i] == opponent_id {
                return (history.len() - i) as i32;
            }
        }
        0
    }

    fn record_opponent(&mut self, player_id: i32, opponent_id: i32) {
        let h = self.recent_opponents.entry(player_id).or_default();
        h.push(opponent_id);
        while h.len() > self.history_depth.max(0) as usize {
            h.remove(0);
        }
    }

    fn shuffle(&mut self, list: &mut [i32]) {
        for i in (1..list.len()).rev() {
            let j = self.rng.next_int((i + 1) as i32) as usize;
            list.swap(i, j);
        }
    }
}
