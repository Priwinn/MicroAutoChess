use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::agents::{
    AIPlayerTrait, DtoAgentPlayer, FocusedAIPlayer, OneTrickAIPlayer, RandomAIPlayer, TwoTrickAIPlayer,
};
use crate::combat::CombatEvent;
use crate::dto::{
    CombatResult, DtoActionType, Observation, PlayerActionDto, PlayerActionResult,
};
use crate::manager::PvPGameManager;
use crate::params::GameParams;
use crate::rng::DeterministicRandom;
use crate::types::{PvPGamePhase, UnitType};
use crate::UnitRef;

#[derive(Clone, Debug)]
pub struct SeatSpec {
    pub player_id: i32,
    pub kind: String,
    pub seed: Option<i32>,
}

pub fn normalize_kind(kind: &str) -> String {
    match kind.to_lowercase().as_str() {
        "random" => "Random".to_string(),
        "focused" => "Focused".to_string(),
        "onetrick" => "OneTrick".to_string(),
        "twotrick" => "TwoTrick".to_string(),
        "external" => "External".to_string(),
        "dtoagent" => "DtoAgent".to_string(),
        _ => kind.to_string(),
    }
}

pub fn create_bot(player_id: i32, kind: &str, seed: Option<i32>) -> Box<dyn AIPlayerTrait> {
    create_bot_with_params(player_id, kind, seed, &crate::params::default_params())
}

pub fn create_bot_with_params(
    player_id: i32,
    kind: &str,
    seed: Option<i32>,
    params: &GameParams,
) -> Box<dyn AIPlayerTrait> {
    match normalize_kind(kind).as_str() {
        "Random" => Box::new(RandomAIPlayer::new(player_id, seed)),
        "Focused" => Box::new(FocusedAIPlayer::new(player_id, Vec::new(), seed)),
        "OneTrick" => Box::new(OneTrickAIPlayer::new_with_params(player_id, None, seed, params)),
        "TwoTrick" => Box::new(TwoTrickAIPlayer::new_with_params(player_id, None, None, seed, params)),
        other => panic!("Unknown bot kind '{other}' (expected Random/Focused/OneTrick/TwoTrick)"),
    }
}

pub type DtoPolicy = Box<dyn FnMut(&Observation) -> Option<PlayerActionDto>>;

/// Assign each TwoTrick seat two distinct shoppable unit types by cycling
/// through the configured type list. This minimizes repeats: 8 seats × 2 picks
/// over 9 default shoppable types uses all 9 types (seven twice, two once).
pub fn spread_two_trick_pairs(
    player_count: usize,
    unit_types: &[UnitType],
) -> Vec<(UnitType, UnitType)> {
    if unit_types.is_empty() {
        return (0..player_count)
            .map(|_| (UnitType::default(), UnitType::default()))
            .collect();
    }
    let n = unit_types.len();
    (0..player_count)
        .map(|i| {
            let a = unit_types[(2 * i) % n];
            let mut bi = (2 * i + 1) % n;
            if n > 1 && unit_types[bi] == a {
                bi = (bi + 1) % n;
            }
            (a, unit_types[bi])
        })
        .collect()
}

// ── History (feeds replay, M5) ──

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordedAction {
    pub tick: i32,
    pub action: PlayerActionDto,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CombatEventDto {
    pub frame: i32,
    pub event_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spell_name: Option<String>,
    pub damage: f64,
    pub raw_damage: f64,
    pub damage_mitigated: f64,
    pub crit: bool,
    pub is_dot: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dmg_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[i32; 2]>,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CombatHistory {
    pub host_player_id: i32,
    pub player1_id: i32,
    pub player2_id: i32,
    pub is_ghost: bool,
    pub combat_seed: Option<i32>,
    pub winner: i32,
    pub damage_to_loser: i32,
    pub surviving_units: i32,
    pub events: Vec<CombatEventDto>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoundHistory {
    pub round: i32,
    pub actions: Vec<RecordedAction>,
    #[serde(default)]
    pub carousel_picks: Vec<(i32, crate::manager::CarouselEntry)>,
    pub pairings: Vec<crate::bag::MatchPairing>,
    pub results: Vec<CombatResult>,
    pub combats: Vec<CombatHistory>,
}

#[derive(Clone, Debug)]
pub struct SeatRoundOutcome {
    pub player_id: i32,
    pub outcome: Option<i32>,
    pub damage_dealt: i32,
    pub damage_taken: i32,
    pub health_before: i32,
    pub health_after: i32,
    pub eliminated_this_round: bool,
    pub placement: Option<i32>,
}

pub struct RoundResolveResult {
    pub round: i32,
    pub outcomes: HashMap<i32, SeatRoundOutcome>,
    pub history: RoundHistory,
}

pub struct PrepTickResult {
    pub any_action: bool,
    pub results: HashMap<i32, Option<PlayerActionResult>>,
    pub acted_seats: Vec<i32>,
}

pub struct HeadlessMatch {
    manager: Rc<RefCell<PvPGameManager>>,
    bots: BTreeMap<i32, Box<dyn AIPlayerTrait>>,
    external_seats: HashSet<i32>,
    pub seat_specs: Vec<SeatSpec>,
    started: bool,
    game_over_notified: bool,
    pub current_tick: i32,
    current_actions: Vec<RecordedAction>,
    pub history: Vec<RoundHistory>,
    round_in_progress: i32,
    hp_before_round: HashMap<i32, i32>,
    elim_before_round: usize,
    /// Carousel picks supplied by replay before resolving a CAROUSEL phase.
    replay_carousel_picks: Vec<(i32, crate::manager::CarouselEntry)>,
    /// Sandbox-only: when true, AI seats skip all actions during `prep_tick`.
    pub freeze_bots: bool,
}

impl HeadlessMatch {
    pub fn new(
        player_count: i32,
        params: Rc<GameParams>,
        master_seed: Option<i32>,
        seats: Option<Vec<SeatSpec>>,
        mut dto_policies: Option<HashMap<i32, DtoPolicy>>,
    ) -> Self {
        assert!(player_count >= 2, "Need at least 2 players");
        let manager = Rc::new(RefCell::new(PvPGameManager::new(
            player_count,
            Some(params.clone()),
            master_seed,
        )));

        let seats = seats.unwrap_or_else(|| {
            let mut rng = DeterministicRandom::new(master_seed.unwrap_or(0));
            (1..=player_count)
                .map(|id| SeatSpec {
                    player_id: id,
                    kind: "Random".to_string(),
                    seed: Some(rng.next_seed()),
                })
                .collect()
        });

        let mut specs: Vec<SeatSpec> = Vec::new();
        let mut bots: BTreeMap<i32, Box<dyn AIPlayerTrait>> = BTreeMap::new();
        let mut external: HashSet<i32> = HashSet::new();
        for s in &seats {
            let kind = normalize_kind(&s.kind);
            specs.push(SeatSpec { player_id: s.player_id, kind: kind.clone(), seed: s.seed });
            match kind.as_str() {
                "External" => {
                    external.insert(s.player_id);
                }
                "DtoAgent" => {
                    let pol = dto_policies
                        .as_mut()
                        .and_then(|m| m.remove(&s.player_id))
                        .unwrap_or_else(|| panic!("Seat {} is DtoAgent but no dtoPolicy was supplied", s.player_id));
                    bots.insert(s.player_id, Box::new(DtoAgentPlayer::new(s.player_id, manager.clone(), pol)));
                }
                _ => {
                    bots.insert(s.player_id, create_bot_with_params(s.player_id, &kind, s.seed, &params));
                }
            }
        }
        if let Some(ref policies) = dto_policies {
            for pid in policies.keys() {
                assert!(
                    specs.iter().any(|s| s.player_id == *pid && s.kind == "DtoAgent"),
                    "dtoPolicy supplied for seat {pid} which is not a DtoAgent seat"
                );
            }
        }
        let mut ids: Vec<i32> = specs.iter().map(|s| s.player_id).collect();
        ids.sort();
        assert_eq!(ids, (1..=player_count).collect::<Vec<_>>(), "SeatSpecs must cover player ids 1..playerCount exactly once");

        HeadlessMatch {
            manager,
            bots,
            external_seats: external,
            seat_specs: specs,
            started: false,
            game_over_notified: false,
            current_tick: 0,
            current_actions: Vec::new(),
            history: Vec::new(),
            round_in_progress: 0,
            hp_before_round: HashMap::new(),
            elim_before_round: 0,
            replay_carousel_picks: Vec::new(),
            freeze_bots: false,
        }
    }

    /// Replace the inner [`PvPGameManager`] (e.g. when loading a snapshot via
    /// `PvPGameManager::fork()`), resetting stale per-tick match tracking.
    pub fn replace_manager(&mut self, mgr: PvPGameManager) {
        let round = mgr.current_round;
        let elim = mgr.elimination_order().len();
        let game_over = mgr.phase == PvPGamePhase::GAME_OVER;
        *self.manager.borrow_mut() = mgr;
        self.started = true;
        self.game_over_notified = game_over;
        self.current_tick = 0;
        self.current_actions.clear();
        self.round_in_progress = round;
        self.hp_before_round.clear();
        self.elim_before_round = elim;
        self.replay_carousel_picks.clear();
    }

    /// Supply recorded carousel picks for replay verification. They are
    /// consumed by the next CAROUSEL round in pick order.
    pub fn set_replay_carousel_picks(
        &mut self,
        picks: Vec<(i32, crate::manager::CarouselEntry)>,
    ) {
        self.replay_carousel_picks = picks;
    }

    pub fn manager(&self) -> Rc<RefCell<PvPGameManager>> {
        self.manager.clone()
    }
    pub fn external_seats(&self) -> &HashSet<i32> {
        &self.external_seats
    }

    pub fn create_all_bots(
        player_count: i32,
        params: Rc<GameParams>,
        master_seed: Option<i32>,
        kind: &str,
    ) -> Self {
        let mut rng = DeterministicRandom::new(master_seed.unwrap_or(0));
        let seats = (1..=player_count)
            .map(|id| SeatSpec { player_id: id, kind: kind.to_string(), seed: Some(rng.next_seed()) })
            .collect();
        Self::new(player_count, params, master_seed, Some(seats), None)
    }

    pub fn create_standard_field(player_count: i32, params: Rc<GameParams>, master_seed: Option<i32>) -> Self {
        let kinds = ["Random", "Focused", "OneTrick", "TwoTrick"];
        let mut rng = DeterministicRandom::new(master_seed.unwrap_or(0));
        let seats = (1..=player_count)
            .map(|id| SeatSpec {
                player_id: id,
                kind: kinds[((id - 1) as usize) % kinds.len()].to_string(),
                seed: Some(rng.next_seed()),
            })
            .collect();
        Self::new(player_count, params, master_seed, Some(seats), None)
    }

    /// 8-seat (or any player count) TwoTrick field with maximally spread unit
    /// pairs: pick types round-robin so every shoppable type appears as evenly
    /// as possible (for 8 players × 2 picks over 9 types: 7 types twice, 2
    /// types once) with two distinct types per player.
    pub fn create_spread_twotrick_field(
        player_count: i32,
        params: Rc<GameParams>,
        master_seed: Option<i32>,
    ) -> Self {
        let mut rng = DeterministicRandom::new(master_seed.unwrap_or(0));
        let seats: Vec<SeatSpec> = (1..=player_count)
            .map(|id| SeatSpec {
                player_id: id,
                kind: "TwoTrick".to_string(),
                seed: Some(rng.next_seed()),
            })
            .collect();
        let types = params.shoppable_unit_types();
        let pairs = spread_two_trick_pairs(player_count as usize, &types);
        let mut m = Self::new(player_count, params, master_seed, Some(seats.clone()), None);
        for (spec, (a, b)) in seats.iter().zip(pairs) {
            m.bots.insert(
                spec.player_id,
                Box::new(TwoTrickAIPlayer::new(
                    spec.player_id,
                    Some(a),
                    Some(b),
                    spec.seed,
                )),
            );
        }
        m
    }

    pub fn start(&mut self) {
        if self.started {
            return;
        }
        self.manager.borrow_mut().start_game();
        self.started = true;
        self.notify_preparation_start();
    }

    fn notify_preparation_start(&mut self) {
        let ids: Vec<i32> = self.bots.keys().copied().collect();
        for pid in ids {
            if !self.manager.borrow().is_player_alive(pid) {
                continue;
            }
            self.bots.get_mut(&pid).unwrap().on_preparation_start();
            let state = self.manager.borrow().get_game_state_for_player(pid);
            self.bots.get_mut(&pid).unwrap().begin_preparation(&state);
        }
    }

    fn copy_dto(d: &PlayerActionDto) -> PlayerActionDto {
        d.clone()
    }

    pub fn prep_tick(
        &mut self,
        external_actions: Option<&HashMap<i32, Option<PlayerActionDto>>>,
    ) -> PrepTickResult {
        if !self.started {
            self.start();
        }
        let mut acted: Vec<i32> = Vec::new();
        if !self.freeze_bots {
            let bot_ids: Vec<i32> = self.bots.keys().copied().collect();
            for pid in bot_ids {
                if !self.manager.borrow().is_player_alive(pid) {
                    continue;
                }
                let action = {
                    let state = self.manager.borrow().get_game_state_for_player(pid);
                    self.bots.get_mut(&pid).unwrap().get_next_action(&state)
                };
                if let Some(action) = action {
                    if let Some(dto) = self.manager.borrow().dto_from_player_action(&action) {
                        self.current_actions.push(RecordedAction { tick: self.current_tick, action: dto });
                    }
                    self.manager.borrow_mut().enqueue_action(action);
                    acted.push(pid);
                }
            }
        }
        if let Some(ext) = external_actions {
            let mut keys: Vec<i32> = ext.keys().copied().collect();
            keys.sort();
            for pid in keys {
                let Some(dto) = ext.get(&pid).cloned().flatten() else { continue };
                if dto.action_type == DtoActionType::DONE {
                    continue;
                }
                self.current_actions.push(RecordedAction { tick: self.current_tick, action: Self::copy_dto(&dto) });
                acted.push(pid);
                let resolved = self.manager.borrow().try_resolve_dto_action(&dto);
                if let Ok(Some(action)) = resolved {
                    self.manager.borrow_mut().enqueue_action(action);
                }
            }
        }
        self.manager.borrow_mut().process_pending_actions();
        let mut results = HashMap::new();
        for pid in self.manager.borrow().all_player_ids() {
            results.insert(pid, self.manager.borrow().get_last_action_result(pid));
        }
        self.current_tick += 1;
        PrepTickResult {
            any_action: !acted.is_empty(),
            results,
            acted_seats: acted,
        }
    }

    pub fn run_preparation_to_end(
        &mut self,
        external_provider: Option<&dyn Fn(i32) -> Option<HashMap<i32, Option<PlayerActionDto>>>>,
        max_ticks: i32,
    ) -> Result<(), String> {
        let mut stalled = 0;
        for _ in 0..max_ticks {
            let ext = external_provider.and_then(|f| f(self.current_tick));
            let r = self.prep_tick(ext.as_ref());
            if !r.any_action && r.acted_seats.is_empty() {
                return Ok(());
            }
            let any_success = r
                .acted_seats
                .iter()
                .any(|pid| r.results.get(pid).and_then(|x| x.as_ref()).map(|x| x.success).unwrap_or(false));
            if !any_success {
                stalled += 1;
                if stalled >= 3 {
                    return Ok(());
                }
            } else {
                stalled = 0;
            }
        }
        Err(format!(
            "Preparation did not terminate within {max_ticks} ticks (round {})",
            self.manager.borrow().current_round
        ))
    }

    pub fn replay_preparation(&mut self, actions: &[RecordedAction]) -> Result<(), String> {
        if !self.started {
            self.start();
        }
        let mut i = 0;
        while i < actions.len() {
            let tick = actions[i].tick;
            let round = self.manager.borrow().current_round;
            if tick != self.current_tick {
                return Err(format!(
                    "Replay tick gap: expected tick {}, got {} (round {round})",
                    self.current_tick, tick
                ));
            }
            while i < actions.len() && actions[i].tick == tick {
                let rec = &actions[i];
                self.current_actions.push(RecordedAction { tick: rec.tick, action: Self::copy_dto(&rec.action) });
                let resolved = self.manager.borrow().try_resolve_dto_action(&rec.action);
                match resolved {
                    Ok(Some(action)) => self.manager.borrow_mut().enqueue_action(action),
                    Ok(None) => {}
                    Err(e) => {
                        return Err(format!(
                            "Replay divergence at round {round} tick {tick}: cannot resolve {:?}: {e}",
                            rec.action
                        ))
                    }
                }
                i += 1;
            }
            self.manager.borrow_mut().process_pending_actions();
            self.current_tick += 1;
        }
        Ok(())
    }

    pub fn unit_ref(u: &UnitRef) -> String {
        let b = u.borrow();
        let p = b.initial_position.or(b.position);
        let pos = match p {
            Some((x, y)) => format!("({x}, {y})"),
            None => "?".to_string(),
        };
        format!("{:?}:{:?}:L{}@{}", b.team, b.unit_type, b.level, pos)
    }

    fn to_event_dto(e: &CombatEvent) -> CombatEventDto {
        CombatEventDto {
            frame: e.frame_number,
            event_type: format!("{:?}", e.event_type),
            source_ref: e.source.as_ref().map(Self::unit_ref).filter(|s| !s.is_empty()),
            target_ref: e.target.as_ref().map(Self::unit_ref).filter(|s| !s.is_empty()),
            spell_name: e.spell_name.clone(),
            damage: e.damage,
            raw_damage: e.raw_damage,
            damage_mitigated: e.damage_mitigated,
            crit: e.crit_bool,
            is_dot: e.is_dot,
            dmg_type: e.dmg_type.map(|d| format!("{d:?}")),
            position: e.position.map(|p| [p.0, p.1]),
            description: e.description.clone(),
        }
    }

    pub fn begin_combat_phase_only(&mut self) -> Result<(), String> {
        if self.manager.borrow().phase != PvPGamePhase::PREPARATION {
            return Err(format!(
                "BeginCombatPhaseOnly requires PREPARATION, got {:?}",
                self.manager.borrow().phase
            ));
        }
        self.round_in_progress = self.manager.borrow().current_round;
        self.elim_before_round = self.manager.borrow().elimination_order().len();
        self.hp_before_round = self
            .manager
            .borrow()
            .all_player_ids()
            .into_iter()
            .map(|id| (id, self.manager.borrow().get_player(id).borrow().health))
            .collect();
        self.manager.borrow_mut().begin_combat_phase();
        let ids: Vec<i32> = self.bots.keys().copied().collect();
        for pid in ids {
            self.bots.get_mut(&pid).unwrap().on_combat_start();
        }
        Ok(())
    }

    fn resolve_combat_phase_core(&mut self) -> Result<RoundResolveResult, String> {
        self.begin_combat_phase_only()?;
        if self.manager.borrow().phase == PvPGamePhase::CAROUSEL {
            // Carousel round: no combat — draft every seat in pick order
            // using recorded replay picks when present, otherwise the bot's
            // own carousel strategy, then finish the round (income/XP only).
            let mut recorded_round_picks: Vec<(i32, crate::manager::CarouselEntry)> = Vec::new();
            loop {
                let (entries, order, next, _picks) = self.manager.borrow().carousel_snapshot();
                if next >= order.len() {
                    break;
                }
                let picker = order[next];
                let already_picked = self.manager.borrow().carousel_picked_this_turn();
                if !already_picked {
                    let recorded_idx = self
                        .replay_carousel_picks
                        .iter()
                        .position(|(pid, _)| *pid == picker)
                        .map(|pos| self.replay_carousel_picks.remove(pos).1)
                        .and_then(|want| {
                            entries.iter().position(|e| {
                                e.unit_type == want.unit_type
                                    && e.rarity == want.rarity
                                    && e.item == want.item
                            })
                        });
                    let idx = recorded_idx
                        .or_else(|| {
                            self.bots
                                .get_mut(&picker)
                                .and_then(|bot| bot.pick_carousel_entry(&entries))
                        })
                        .unwrap_or_else(|| crate::manager::best_carousel_entry(&entries));
                    recorded_round_picks.push((picker, entries[idx].clone()));
                    self.manager
                        .borrow_mut()
                        .claim_carousel_entry(picker, idx)
                        .map_err(|e| format!("carousel claim by {picker}: {e}"))?;
                }
                // Advance the turn slot (no-op when unlimited: the claim
                // already advanced). Finite mode: ticking a full slot moves
                // to the next picker even though this one already claimed.
                let dur = self.manager.borrow().carousel_turn_duration();
                self.manager.borrow_mut().tick_carousel(dur);
            }
            let round = self.round_in_progress;
            self.manager.borrow_mut().finish_carousel_round();
            // Mirror complete_combat_and_end_round bookkeeping so live and
            // replay tick numbering + bot prep state stay in sync.
            let bot_ids: Vec<i32> = self.bots.keys().copied().collect();
            for pid in &bot_ids {
                self.bots.get_mut(pid).unwrap().on_round_end();
            }
            if self.manager.borrow().phase == PvPGamePhase::GAME_OVER && !self.game_over_notified {
                self.game_over_notified = true;
                let winner = self.manager.borrow().get_winner_id();
                for pid in &bot_ids {
                    self.bots.get_mut(pid).unwrap().on_game_over(winner);
                }
            } else if self.manager.borrow().phase == PvPGamePhase::PREPARATION {
                self.notify_preparation_start();
            }
            self.current_tick = 0;
            self.replay_carousel_picks.clear();
            let hist = RoundHistory {
                round,
                actions: std::mem::take(&mut self.current_actions),
                carousel_picks: recorded_round_picks,
                pairings: Vec::new(),
                results: Vec::new(),
                combats: Vec::new(),
            };
            let game_over = self.manager.borrow().phase == PvPGamePhase::GAME_OVER;
            let standings = self.manager.borrow().get_final_standings();
            let mut outcomes: HashMap<i32, SeatRoundOutcome> = HashMap::new();
            for pid in self.manager.borrow().all_player_ids() {
                let hp_before = self.hp_before_round.get(&pid).copied().unwrap_or(0);
                let hp_after = self.manager.borrow().get_player(pid).borrow().health;
                outcomes.insert(
                    pid,
                    SeatRoundOutcome {
                        player_id: pid,
                        outcome: None,
                        damage_dealt: 0,
                        damage_taken: 0,
                        health_before: hp_before,
                        health_after: hp_after,
                        eliminated_this_round: false,
                        placement: if game_over {
                            standings.iter().position(|x| *x == pid).map(|i| i as i32 + 1)
                        } else {
                            None
                        },
                    },
                );
            }
            return Ok(RoundResolveResult { round, outcomes, history: hist });
        }
        self.manager.borrow_mut().run_all_combats();
        self.complete_combat_and_end_round_core()
    }

    pub fn resolve_combat_phase(&mut self) -> Result<RoundResolveResult, String> {
        let result = self.resolve_combat_phase_core()?;
        self.history.push(result.history.clone());
        Ok(result)
    }

    fn complete_combat_and_end_round_core(&mut self) -> Result<RoundResolveResult, String> {
        if self.manager.borrow().phase != PvPGamePhase::COMBAT {
            return Err(format!(
                "CompleteCombatAndEndRound requires COMBAT, got {:?}",
                self.manager.borrow().phase
            ));
        }
        let round = self.round_in_progress;
        let hp_before = self.hp_before_round.clone();
        let elim_before = self.elim_before_round;
        self.manager.borrow_mut().finalize_all_combats();

        let pairings = self.manager.borrow().current_pairings().to_vec();
        let mut combats: Vec<CombatHistory> = Vec::new();
        for pairing in &pairings {
            let (seed, events) = match self.manager.borrow().get_combat_engine(pairing.player1_id) {
                Some(engine) => (
                    engine.combat_seed,
                    engine.combat_log.borrow().iter().map(Self::to_event_dto).collect(),
                ),
                None => (None, Vec::new()),
            };
            let res = self
                .manager
                .borrow()
                .last_round_results()
                .iter()
                .find(|r| r.player1_id == pairing.player1_id && r.player2_id == pairing.player2_id)
                .cloned();
            combats.push(CombatHistory {
                host_player_id: pairing.player1_id,
                player1_id: pairing.player1_id,
                player2_id: pairing.player2_id,
                is_ghost: pairing.is_ghost_match,
                combat_seed: seed,
                winner: res.as_ref().map(|r| r.winner).unwrap_or(0),
                damage_to_loser: res.as_ref().map(|r| r.damage_to_loser).unwrap_or(0),
                surviving_units: res.as_ref().map(|r| r.surviving_units).unwrap_or(0),
                events,
            });
        }

        self.manager.borrow_mut().end_round();

        let results = self.manager.borrow().last_round_results().to_vec();
        let pairings_copy = self.manager.borrow().current_pairings().to_vec();
        let hist = RoundHistory {
            round,
            actions: std::mem::take(&mut self.current_actions),
            carousel_picks: Vec::new(),
            pairings: pairings_copy,
            results,
            combats,
        };

        let eliminated_now: Vec<i32> = self
            .manager
            .borrow()
            .elimination_order()
            .iter()
            .skip(elim_before)
            .copied()
            .collect();
        let game_over = self.manager.borrow().phase == PvPGamePhase::GAME_OVER;
        let standings = self.manager.borrow().get_final_standings();
        let alive_count = self.manager.borrow().alive_player_count() as i32;
        let mut outcomes: HashMap<i32, SeatRoundOutcome> = HashMap::new();
        for pid in self.manager.borrow().all_player_ids() {
            let res = hist.results.iter().find(|r| r.player1_id == pid || r.player2_id == pid);
            let (outcome, dealt, taken) = match res {
                Some(r) => {
                    let winner_pid = match r.winner {
                        1 => r.player1_id,
                        2 => r.player2_id,
                        _ => -1,
                    };
                    let oc = if winner_pid < 0 {
                        Some(0)
                    } else if winner_pid == pid {
                        Some(1)
                    } else {
                        Some(-1)
                    };
                    (
                        oc,
                        if oc == Some(1) { r.damage_to_loser } else { 0 },
                        if oc == Some(-1) { r.damage_to_loser } else { 0 },
                    )
                }
                None => (None, 0, 0),
            };
            let placement = if game_over {
                standings.iter().position(|x| *x == pid).map(|i| i as i32 + 1)
            } else if eliminated_now.contains(&pid) {
                let i = eliminated_now.iter().position(|x| *x == pid).unwrap() as i32;
                Some(alive_count + (eliminated_now.len() as i32 - i))
            } else {
                None
            };
            outcomes.insert(
                pid,
                SeatRoundOutcome {
                    player_id: pid,
                    outcome,
                    damage_dealt: dealt,
                    damage_taken: taken,
                    health_before: hp_before.get(&pid).copied().unwrap_or(0),
                    health_after: self.manager.borrow().get_player(pid).borrow().health,
                    eliminated_this_round: eliminated_now.contains(&pid),
                    placement,
                },
            );
        }

        let bot_ids: Vec<i32> = self.bots.keys().copied().collect();
        for pid in &bot_ids {
            self.bots.get_mut(pid).unwrap().on_round_end();
        }
        if game_over && !self.game_over_notified {
            self.game_over_notified = true;
            let winner = self.manager.borrow().get_winner_id();
            for pid in &bot_ids {
                self.bots.get_mut(pid).unwrap().on_game_over(winner);
            }
        } else if self.manager.borrow().phase == PvPGamePhase::PREPARATION {
            self.notify_preparation_start();
        }

        self.current_tick = 0;
        Ok(RoundResolveResult { round, outcomes, history: hist })
    }

    pub fn complete_combat_and_end_round(&mut self) -> Result<RoundResolveResult, String> {
        let result = self.complete_combat_and_end_round_core()?;
        self.history.push(result.history.clone());
        Ok(result)
    }

    pub fn run_round(&mut self) -> Result<RoundResolveResult, String> {
        self.run_preparation_to_end(None, 10000)?;
        self.resolve_combat_phase()
    }

    fn run_round_into_history(&mut self) -> Result<(), String> {
        self.run_preparation_to_end(None, 10000)?;
        let RoundResolveResult { history, .. } = self.resolve_combat_phase_core()?;
        self.history.push(history);
        Ok(())
    }

    pub fn run_to_completion(&mut self, max_rounds: i32) -> Result<Vec<i32>, String> {
        if !self.external_seats.is_empty() {
            return Err("RunToCompletion requires all seats to be bots; drive External seats via prep_tick + resolve_combat_phase".into());
        }
        if !self.started {
            self.start();
        }
        let mut guard = 0;
        while self.manager.borrow().phase != PvPGamePhase::GAME_OVER {
            self.run_round_into_history()?;
            guard += 1;
            if guard > max_rounds {
                return Err("Match did not terminate".into());
            }
        }
        Ok(self.manager.borrow().get_final_standings())
    }

    pub fn get_observation(&self, player_id: i32) -> Observation {
        self.manager.borrow().get_observation_for_player(player_id)
    }

    pub fn get_legal_actions(&self, player_id: i32) -> Vec<PlayerActionDto> {
        self.manager.borrow().get_legal_actions(player_id)
    }
}
