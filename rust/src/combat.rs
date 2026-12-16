use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::items::{CauseKind, EffectKind, EffectSpec, EffectTarget, ItemSpecialEffect};
use crate::params::{
    duration_seconds_to_frames_at_fps, seconds_to_frames_at_fps, GameParams, DEFAULT_ENGINE_FPS,
};
use crate::player::Player;
use crate::rng::DeterministicRandom;
use crate::SpellRef;
use crate::status::{Damage, StatusEffect};
use crate::traits::{self, TraitSummary};
use crate::types::{CombatAction, CombatEventType, DamageType, StatType, StatusTag, Team};
use crate::{BoardRef, LogRef, PlayerRef, Pos, UnitRef};

#[derive(Clone, Debug)]
pub struct CombatEvent {
    pub frame_number: i32,
    pub source: Option<UnitRef>,
    pub target: Option<UnitRef>,
    pub event_type: CombatEventType,
    pub spell_name: Option<String>,
    pub damage: f64,
    pub raw_damage: f64,
    pub damage_mitigated: f64,
    pub crit_bool: bool,
    pub is_dot: bool,
    pub dmg_type: Option<DamageType>,
    pub position: Option<Pos>,
    pub description: String,
    pub match_id: Option<i32>,
}

impl CombatEvent {
    pub fn new(frame_number: i32, event_type: CombatEventType) -> Self {
        Self {
            frame_number,
            source: None,
            target: None,
            event_type,
            spell_name: None,
            damage: 0.0,
            raw_damage: 0.0,
            damage_mitigated: 0.0,
            crit_bool: false,
            is_dot: false,
            dmg_type: None,
            position: None,
            description: String::new(),
            match_id: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PlannedAction {
    pub unit: UnitRef,
    pub action_type: CombatAction,
    pub spell: Option<SpellRef>,
    pub target: Option<UnitRef>,
    pub target_position: Option<Pos>,
    pub resolution_frame: i32,
    pub planned_frame: i32,
    pub description: String,
    pub start_position: Option<Pos>,
    /// Mana actually spent by a CAST_SPELL action (0 for other actions).
    pub mana_spent: f64,
}

impl PlannedAction {
    pub fn new(unit: UnitRef, action_type: CombatAction) -> Self {
        Self {
            unit,
            action_type,
            spell: None,
            target: None,
            target_position: None,
            resolution_frame: 0,
            planned_frame: 0,
            description: String::new(),
            start_position: None,
            mana_spent: 0.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ActionTiming {
    pub wait_delay: f64,
}

impl Default for ActionTiming {
    fn default() -> Self {
        Self { wait_delay: 2.0 }
    }
}

impl ActionTiming {
    /// Basic-attack/movement timing comes from unit base stats and spell
    /// timing comes from each spell's `spellDelaySecs`; only WAIT uses this.
    pub fn get_delay(&self, action: CombatAction) -> f64 {
        match action {
            CombatAction::ATTACK | CombatAction::MOVE | CombatAction::CAST_SPELL => 0.0,
            CombatAction::WAIT => self.wait_delay,
        }
    }
}

pub struct CombatEngine {
    board: BoardRef,
    player1: PlayerRef,
    player2: PlayerRef,
    rng: DeterministicRandom,
    pub params: Option<Rc<GameParams>>,
    pub frame_number: i32,
    pub max_frames: i32,
    pub combat_log: LogRef,
    pub action_timing: ActionTiming,
    pub action_queue: Vec<PlannedAction>,
    pub combat_seed: Option<i32>,
    pub trait_snapshots: HashMap<Team, Vec<TraitSummary>>,
    // Item special-effect runtime state, keyed by (holder unit id, item
    // instance id, special-effect index within the item definition).
    item_cooldowns: HashMap<(i32, i32, i32), i32>,
    item_counters: HashMap<(i32, i32, i32), i32>,
    item_once_used: std::collections::HashSet<(i32, i32, i32)>,
    item_periodic_next: HashMap<(i32, i32, i32), i32>,
    item_event_cursor: usize,
}

/// Context for one cause/effect trigger.
struct ItemEffectCtx {
    target: Option<UnitRef>,
    damage: f64,
    mana_spent: f64,
}

/// Unified status tags for any cause/effect source: source tag (item,
/// trait, or spell) + effect category tags + configured `effect.tags`.
fn source_tags(
    spec: &EffectSpec,
    extra: &[StatusTag],
    is_aura: bool,
    source_tag: StatusTag,
) -> Vec<StatusTag> {
    let mut tags = vec![source_tag];
    tags.extend_from_slice(extra);
    tags.extend(spec.tags.iter().copied());
    if is_aura && !tags.contains(&StatusTag::Aura) {
        tags.push(StatusTag::Aura);
    }
    tags
}

/// True for damage/healing caused by a cause/effect special effect (rather
/// than a normal attack or cast). Such events do not retrigger TAKE_DAMAGE /
/// DEAL_DAMAGE listeners, preventing reflect/burn chains from recursing.
fn is_cause_effect_origin(spell_name: &str) -> bool {
    spell_name.starts_with("Item:")
        || spell_name.starts_with("Trait:")
        || spell_name.starts_with("Spell:")
}

fn cause_below_matches(cur_hp: f64, max_hp: f64, fx: &ItemSpecialEffect) -> bool {
    if let Some(below) = &fx.cause.below {
        if below.stat != StatType::HEALTH {
            return false;
        }
        // Trigger only while HEALTH is at/below the configured threshold
        // (e.g. max HP * 0.5 for 50% HP).
        if max_hp > 0.0 && cur_hp > max_hp * below.pct {
            return false;
        }
    }
    true
}

fn units_of(p: &PlayerRef) -> Vec<UnitRef> {
    p.borrow().units_on_board.values().flatten().cloned().collect()
}

impl CombatEngine {
    pub fn new(
        board: BoardRef,
        p1: PlayerRef,
        p2: PlayerRef,
        combat_seed: Option<i32>,
        action_timing: Option<ActionTiming>,
        game_params: Option<Rc<GameParams>>,
    ) -> Self {
        let max_frames = game_params
            .as_ref()
            .map(|g| g.seconds_to_frames(g.max_combat_seconds).max(1))
            .unwrap_or(2000);
        let timing = action_timing.unwrap_or_else(|| match &game_params {
            Some(g) => ActionTiming {
                wait_delay: seconds_to_frames_at_fps(g.wait_delay_secs, g.engine_fps) as f64,
            },
            None => ActionTiming::default(),
        });
        let mut engine = CombatEngine {
            board,
            player1: p1,
            player2: p2,
            rng: DeterministicRandom::new(combat_seed.unwrap_or(0)),
            params: game_params,
            frame_number: 0,
            max_frames,
            combat_log: Rc::new(RefCell::new(Vec::new())),
            action_timing: timing,
            action_queue: Vec::new(),
            combat_seed,
            trait_snapshots: HashMap::new(),
            item_cooldowns: HashMap::new(),
            item_counters: HashMap::new(),
            item_once_used: std::collections::HashSet::new(),
            item_periodic_next: HashMap::new(),
            item_event_cursor: 0,
        };
        engine.set_teams();
        engine.apply_trait_bonuses();
        // Item bonuses are NOT applied as status effects here anymore: unit
        // getters include equipped-item bonuses live (see Unit::item_stat_*),
        // so prep and combat clones both count them exactly once.
        engine.snapshot_traits();
        // Item passives/COMBAT_START effects (max-HP amps, shields, shred,
        // spell-crit enables...) run before the health reset so max-health
        // increases start the combat at full health.
        let start_units: Vec<UnitRef> = units_of(&engine.player1)
            .into_iter()
            .chain(units_of(&engine.player2))
            .collect();
        for cause in [CauseKind::PASSIVE, CauseKind::COMBAT_START] {
            for u in &start_units {
                engine.fire_item_effects(
                    u,
                    cause,
                    &ItemEffectCtx { target: None, damage: 0.0, mana_spent: 0.0 },
                );
            }
        }
        engine.reset_unit_health();
        engine
    }

    /// Simulation frames per second from config (defaults to 10).
    pub fn engine_fps(&self) -> f64 {
        self.params
            .as_ref()
            .map(|g| g.engine_fps)
            .unwrap_or(DEFAULT_ENGINE_FPS)
    }

    /// Convert seconds to whole frames at this engine's configured FPS.
    pub fn seconds_to_frames(&self, seconds: f64) -> i32 {
        seconds_to_frames_at_fps(seconds, self.engine_fps())
    }

    /// Convert an authored duration in seconds to frames; `<= 0` is permanent.
    pub fn duration_seconds_to_frames(&self, seconds: f64) -> i32 {
        duration_seconds_to_frames_at_fps(seconds, self.engine_fps())
    }

    pub fn frame_duration_seconds(&self, frames: i32) -> f64 {
        if self.engine_fps() > 0.0 {
            frames as f64 / self.engine_fps()
        } else {
            0.0
        }
    }

    pub fn board(&self) -> &BoardRef {
        &self.board
    }
    pub fn player1(&self) -> &PlayerRef {
        &self.player1
    }
    pub fn player2(&self) -> &PlayerRef {
        &self.player2
    }

    pub fn set_teams(&mut self) {
        let log_weak = Rc::downgrade(&self.combat_log);
        for (p, team) in [(&self.player1, Team::TEAM_1), (&self.player2, Team::TEAM_2)] {
            for u in units_of(p) {
                let mut b = u.borrow_mut();
                b.team = team;
                b.combat_log = Some(log_weak.clone());
            }
        }
    }

    fn apply_trait_bonuses(&mut self) {
        let gp = self.params.as_deref();
        let t1 = units_of(&self.player1);
        let t2 = units_of(&self.player2);
        traits::apply_trait_bonuses(&t1, Team::TEAM_1, gp);
        traits::apply_trait_bonuses(&t2, Team::TEAM_2, gp);
    }

    fn snapshot_traits(&mut self) {
        let gp = self.params.as_deref();
        let t1 = units_of(&self.player1);
        let t2 = units_of(&self.player2);
        self.trait_snapshots.insert(Team::TEAM_1, traits::get_trait_summary(&t1, gp));
        self.trait_snapshots.insert(Team::TEAM_2, traits::get_trait_summary(&t2, gp));
    }

    fn reset_unit_health(&self) {
        for u in units_of(&self.player1).iter().chain(units_of(&self.player2).iter()) {
            let mh = u.borrow().get_max_health();
            u.borrow_mut().current_health = mh;
        }
    }

    fn log_event(&self, ev: CombatEvent) {
        self.combat_log.borrow_mut().push(ev);
    }

    pub fn simulate_combat(&mut self) -> i32 {
        self.simulate_combat_max(self.max_frames)
    }

    pub fn simulate_combat_max(&mut self, max_frames: i32) -> i32 {
        self.max_frames = max_frames;
        self.combat_log.borrow_mut().clear();
        self.item_event_cursor = 0;
        self.action_queue.clear();
        self.frame_number = 0;
        if let Some(seed) = self.combat_seed {
            let mut ev = CombatEvent::new(0, CombatEventType::START_EVENT);
            ev.description = format!(
                "Combat started with seed: {}, Engine FPS: {}",
                seed,
                self.engine_fps()
            );
            self.log_event(ev);
        }
        while self.frame_number < self.max_frames {
            let all = self.all_alive_units();
            if all.is_empty() {
                break;
            }
            let t1_alive = all.iter().any(|u| u.borrow().team == Team::TEAM_1);
            let t2_alive = all.iter().any(|u| u.borrow().team == Team::TEAM_2);
            if !t1_alive {
                return 2;
            }
            if !t2_alive {
                return 1;
            }
            // We just verified both sides are alive and the frame cap is not
            // reached, so `is_over()` would be false; reuse the alive list we
            // already collected instead of rescanning both teams.
            self.execute_frame_with_units(all);
        }
        let h1: f64 = units_of(&self.player1)
            .iter()
            .filter(|u| u.borrow().is_alive())
            .map(|u| u.borrow().current_health)
            .sum();
        let h2: f64 = units_of(&self.player2)
            .iter()
            .filter(|u| u.borrow().is_alive())
            .map(|u| u.borrow().current_health)
            .sum();
        if h1 > h2 {
            1
        } else if h2 > h1 {
            2
        } else {
            0
        }
    }

    fn all_alive_units(&self) -> Vec<UnitRef> {
        let mut v = units_of(&self.player1);
        v.extend(units_of(&self.player2));
        v.into_iter().filter(|u| u.borrow().is_alive()).collect()
    }

    fn team_has_alive_units(&self, player: &PlayerRef) -> bool {
        units_of(player).iter().any(|u| u.borrow().is_alive())
    }

    /// Combat is over when a side has no alive units (including empty at
    /// setup) or the frame cap is reached. An empty-side combat therefore
    /// ends immediately at frame 0 in every driving path.
    pub fn is_over(&self) -> bool {
        self.frame_number >= self.max_frames
            || !self.team_has_alive_units(&self.player1)
            || !self.team_has_alive_units(&self.player2)
    }

    pub fn execute_delayed_frame(&mut self) {
        if self.is_over() {
            return;
        }
        let all_units = self.all_alive_units();
        self.execute_frame_with_units(all_units);
    }

    fn execute_frame_with_units(&mut self, mut all_units: Vec<UnitRef>) {
        self.frame_number += 1;
        let height = self.board.borrow().height;
        all_units.sort_by_key(|u| {
            u.borrow()
                .position
                .map(|p| p.0 * height + p.1)
                .unwrap_or(i32::MAX)
        });
        self.execute_queued_actions();
        self.tick_status_effects(&all_units);
        self.tick_periodic_item_effects(&all_units);
        self.process_item_damage_events();
        self.plan_actions(&all_units);
        self.cleanup_dead_units(&mut all_units);
    }

    fn execute_queued_actions(&mut self) {
        let frame = self.frame_number;
        let mut attacks: Vec<PlannedAction> = Vec::new();
        let mut spells: Vec<PlannedAction> = Vec::new();
        let mut moves: Vec<PlannedAction> = Vec::new();
        // Move due actions out in place: keeps the pending queue allocation
        // and order, and avoids cloning `PlannedAction` (description String/Rc).
        let mut i = 0usize;
        while i < self.action_queue.len() {
            if self.action_queue[i].resolution_frame > frame {
                i += 1;
                continue;
            }
            let action = self.action_queue.remove(i);
            match action.action_type {
                CombatAction::ATTACK => attacks.push(action),
                CombatAction::CAST_SPELL => spells.push(action),
                CombatAction::MOVE => moves.push(action),
                _ => {}
            }
        }
        if !attacks.is_empty() {
            self.execute_attacks(&attacks);
        }
        if !spells.is_empty() {
            self.execute_spells(&spells);
        }
        if !moves.is_empty() {
            self.execute_moves(&moves);
        }
    }

    fn tick_status_effects(&mut self, all_units: &[UnitRef]) {
        for u in all_units {
            if !u.borrow().active_status_effects.is_empty() {
                crate::unit::Unit::tick_status_effects(u, self.frame_number, &mut self.rng);
            }
        }
        let tick_interval_secs = self
            .params
            .as_ref()
            .map(|g| g.mana_regen_tick_interval_secs)
            .unwrap_or(1.0);
        let tick_interval = self
            .params
            .as_ref()
            .map(|g| g.seconds_to_frames(tick_interval_secs))
            .unwrap_or(10);
        if tick_interval > 0 && self.frame_number % tick_interval == 0 {
            for u in all_units {
                let (regen, locked, max_mana, cur) = {
                    let b = u.borrow();
                    (b.get_mana_regen(), b.is_mana_locked(), b.base_stats.max_mana, b.current_mana)
                };
                let gain = regen * tick_interval_secs;
                if gain > 0.0 && !locked {
                    u.borrow_mut().current_mana = (cur + gain).min(max_mana);
                }
            }
        }
    }

    fn plan_actions(&mut self, all_units: &[UnitRef]) {
        // Calculate actions in movement priority order (higher role
        // movementPriority, then higher effective attack speed; equal ties keep
        // the deterministic position order). Each unit reserves its MOVE target
        // immediately, so lower-priority movers pathfind around claimed hexes
        // and automatically reroute instead of needing a conflict/WAIT pass.
        // Precompute each unit's sort keys once per frame instead of reevaluating
        // the (status/item-scanning) stat getters in every O(n log n) comparison.
        let mut order: Vec<(UnitRef, f64, f64)> = all_units
            .iter()
            .map(|u| {
                let b = u.borrow();
                (u.clone(), b.get_movement_priority(), b.get_attack_speed())
            })
            .collect();
        order.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal))
        });
        for (unit, _, _) in &order {
            let (alive, stunned, uid, upos) = {
                let b = unit.borrow();
                (b.is_alive(), b.is_stunned(), b.id, b.position)
            };
            if !alive || stunned {
                continue;
            }
            if self.action_queue.iter().any(|a| a.unit.borrow().id == uid) {
                continue;
            }
            let Some(mut action) = self.plan_unit_action(unit, all_units) else { continue };
            if action.action_type == CombatAction::WAIT {
                continue;
            }
            let delay = self.action_timing.get_delay(action.action_type);
            match action.action_type {
                CombatAction::ATTACK => {
                    let (overflow, attack_speed) = {
                        let b = unit.borrow();
                        (b.basic_attack_overflow, b.get_attack_speed())
                    };
                    if !attack_speed.is_finite() || attack_speed <= 0.0 {
                        continue;
                    }
                    // Attack initiative system: a basic attack requires
                    // `engine_fps` initiative and each frame the unit gains its
                    // effective attack speed (attacks/sec) in initiative.
                    // Initiative left over after ceil-rounding carries into the
                    // next attack instead of snapping to a fixed frame interval.
                    let initiative_needed = self.engine_fps() - overflow;
                    let frames_to_wait = initiative_needed / attack_speed;
                    // Treat float noise around whole frames as exact whole
                    // frames (e.g. 9.6 / 1.2 == 8.000000000000002 -> 8).
                    let rounded = (frames_to_wait - 1e-9).ceil().max(1.0) as i32;
                    unit.borrow_mut().basic_attack_overflow =
                        rounded as f64 * attack_speed - initiative_needed;
                    action.resolution_frame = self.frame_number + rounded;
                }
                CombatAction::MOVE => {
                    let (overflow, move_speed) = {
                        let b = unit.borrow();
                        (b.movement_overflow, b.get_move_speed())
                    };
                    if !move_speed.is_finite() || move_speed <= 0.0 {
                        continue;
                    }
                    // Movement initiative system: moving one cell requires
                    // `engine_fps` initiative and each frame the unit gains its
                    // move speed (cells/sec) in initiative; leftover initiative
                    // carries into the next step.
                    let initiative_needed = self.engine_fps() - overflow;
                    let frames_to_wait = initiative_needed / move_speed;
                    let rounded = (frames_to_wait - 1e-9).ceil().max(1.0) as i32;
                    unit.borrow_mut().movement_overflow =
                        rounded as f64 * move_speed - initiative_needed;
                    action.resolution_frame = self.frame_number + rounded;
                }
                CombatAction::CAST_SPELL => {
                    let spell_delay_secs = unit
                        .borrow()
                        .base_stats
                        .spell
                        .as_ref()
                        .map(|s| s.borrow().spell_delay_secs)
                        .unwrap_or(0.0);
                    let sd = self.seconds_to_frames(spell_delay_secs);
                    action.resolution_frame = self.frame_number + sd;
                }
                _ => action.resolution_frame = self.frame_number + delay as i32,
            }
            action.planned_frame = self.frame_number;
            action.start_position = upos;

            let (desc_target, ut_name) = {
                let b = unit.borrow();
                (
                    if let Some(tp) = action.target_position {
                        format!("({tp:?})")
                    } else if let Some(t) = &action.target {
                        format!("{:?}", t.borrow().unit_type)
                    } else {
                        "None".to_string()
                    },
                    format!("{:?}", b.unit_type),
                )
            };
            let spell_name = action.spell.as_ref().map(|s| s.borrow().name.clone());
            let mut ev = CombatEvent::new(self.frame_number, CombatEventType::ACTION_PLANNED);
            ev.source = Some(unit.clone());
            ev.target = action.target.clone();
            ev.spell_name = spell_name;
            ev.description = format!(
                "{ut_name} plans {:?} to {} (resolves in frame {})",
                action.action_type, desc_target, action.resolution_frame
            );
            self.log_event(ev);

            if action.action_type == CombatAction::MOVE {
                if let Some(tp) = action.target_position {
                    if self.board.borrow_mut().set_planned(tp, unit).is_ok() {
                        unit.borrow_mut().planned_position = Some(tp);
                        self.action_queue.push(action);
                    }
                    continue;
                }
            }
            self.action_queue.push(action);
        }
    }

    fn plan_unit_action(&mut self, unit: &UnitRef, all_units: &[UnitRef]) -> Option<PlannedAction> {
        let (uteam, upos, mana, max_mana) = {
            let b = unit.borrow();
            (b.team, b.position, b.current_mana, b.base_stats.max_mana)
        };
        let enemies: Vec<UnitRef> = all_units
            .iter()
            .filter(|u| {
                let b = u.borrow();
                b.is_alive() && !b.is_untargetable() && b.team != uteam
            })
            .cloned()
            .collect();
        if enemies.is_empty() || upos.is_none() {
            return Some(PlannedAction::new(unit.clone(), CombatAction::WAIT));
        }
        let spell_ref = unit.borrow().base_stats.spell.clone();

        if mana >= max_mana {
            if let Some(sr) = &spell_ref {
                let ranged = sr.borrow().ranged;
                if !ranged && sr.borrow_mut().prepare(unit, &self.board) {
                    unit.borrow_mut().current_mana -= max_mana;
                    let mut pa = PlannedAction::new(unit.clone(), CombatAction::CAST_SPELL);
                    pa.spell = Some(sr.clone());
                    pa.target = sr.borrow().target_unit();
                    pa.mana_spent = max_mana;
                    return Some(pa);
                }
            }
        }

        let Some(target) = self.find_target(unit, &enemies) else {
            return Some(PlannedAction::new(unit.clone(), CombatAction::WAIT));
        };
        let tpos = target.borrow().position?;
        let distance = self.board.borrow().l2_distance(upos.unwrap(), tpos);

        if mana >= max_mana {
            if let Some(sr) = &spell_ref {
                let (ranged, srange) = {
                    let b = sr.borrow();
                    (b.ranged, b.range)
                };
                if ranged && distance <= srange && sr.borrow_mut().prepare(unit, &self.board) {
                    unit.borrow_mut().current_mana -= max_mana;
                    let mut pa = PlannedAction::new(unit.clone(), CombatAction::CAST_SPELL);
                    pa.spell = Some(sr.clone());
                    pa.target = sr.borrow().target_unit();
                    pa.mana_spent = max_mana;
                    return Some(pa);
                }
            }
        }

        let (urange, roffset) = {
            let b = unit.borrow();
            (b.base_stats.range, self.board.borrow().range_offset)
        };
        let eff_range = urange + roffset * urange;
        if distance <= eff_range {
            let mut pa = PlannedAction::new(unit.clone(), CombatAction::ATTACK);
            pa.target = Some(target);
            Some(pa)
        } else {
            // If any enemy is already in attack range, this unit must not wait
            // for another enemy to move into range; it conducts normal
            // attack/cast behavior above or continues its own targeting here.
            let any_enemy_in_range = {
                let board = self.board.borrow();
                enemies.iter().any(|e| {
                    let eb = e.borrow();
                    eb.position
                        .map(|ep| board.l2_distance(upos.unwrap(), ep) <= eff_range + 1e-9)
                        .unwrap_or(false)
                })
            };
            // Reevaluate whether we still need to move: if our current target
            // is a higher-priority enemy with a pending MOVE that will finish
            // inside our attack range (and no enemy is already in range), hold
            // position (WAIT) until it arrives, then attack it.
            if !any_enemy_in_range
                && self.should_wait_for_incoming_enemy_move(unit, &target, upos.unwrap())
            {
                return Some(PlannedAction::new(unit.clone(), CombatAction::WAIT));
            }
            let mut target_pos = self.plan_movement(unit, &target);
            if target_pos == upos {
                // The selected target is unreachable under current planned
                // cells; only WAIT if no path exists to be in range of ANY
                // enemy unit. Otherwise move toward the best reachable enemy.
                if let Some((alternate, next_pos)) =
                    self.alternate_move_target(unit, &enemies, &target)
                {
                    unit.borrow_mut().current_target = Some(Rc::downgrade(&alternate));
                    target_pos = Some(next_pos);
                }
            }
            if target_pos == upos {
                Some(PlannedAction::new(unit.clone(), CombatAction::WAIT))
            } else {
                let mut pa = PlannedAction::new(unit.clone(), CombatAction::MOVE);
                pa.target_position = target_pos;
                Some(pa)
            }
        }
    }

    /// True when the unit's current target is a higher-priority enemy with a
    /// pending MOVE whose destination will be inside this unit's attack range.
    /// The unit should wait for that move to resolve and then attack its
    /// current target instead of moving away/rerouting.
    fn should_wait_for_incoming_enemy_move(
        &self,
        unit: &UnitRef,
        current_target: &UnitRef,
        upos: Pos,
    ) -> bool {
        if Rc::ptr_eq(unit, current_target) {
            return false;
        }
        let (uteam, uprio, uas, urange) = {
            let b = unit.borrow();
            (
                b.team,
                b.get_movement_priority(),
                b.get_attack_speed(),
                b.base_stats.range,
            )
        };
        let (eprio, eas, etarget_valid) = {
            let eb = current_target.borrow();
            (
                eb.get_movement_priority(),
                eb.get_attack_speed(),
                eb.team != uteam && eb.is_alive() && !eb.is_untargetable(),
            )
        };
        if !etarget_valid {
            return false;
        }
        let eps = 1e-9;
        let moves_before = eprio > uprio + eps
            || ((eprio - uprio).abs() <= eps && eas > uas + eps);
        if !moves_before {
            return false;
        }
        let roffset = self.board.borrow().range_offset;
        let eff_range = urange + roffset * urange;
        self.action_queue.iter().any(|act| {
            act.action_type == CombatAction::MOVE
                && Rc::ptr_eq(&act.unit, current_target)
                && act
                    .target_position
                    .map(|target_pos| {
                        self.board.borrow().l2_distance(upos, target_pos) <= eff_range + eps
                    })
                    .unwrap_or(false)
        })
    }

    fn alternate_move_target(
        &self,
        unit: &UnitRef,
        enemies: &[UnitRef],
        excluded: &UnitRef,
    ) -> Option<(UnitRef, Pos)> {
        let upos = unit.borrow().position?;
        let urange = unit.borrow().base_stats.range;
        let roffset = self.board.borrow().range_offset;
        let eff_range = urange + roffset * urange;
        let eps = 1e-9;
        let mut best: Option<(f64, f64, f64, UnitRef, Pos)> = None;
        for enemy in enemies {
            if Rc::ptr_eq(enemy, excluded) {
                continue;
            }
            let Some(ep) = enemy.borrow().position else { continue };
            let distance = self
                .board
                .borrow()
                .pathfind_distance_to_range(upos, ep, eff_range);
            if !distance.is_finite() {
                continue;
            }
            let Some(next_pos) = self.plan_movement(unit, enemy) else { continue };
            if next_pos == upos {
                continue;
            }
            let l2 = self.board.borrow().l2_distance(upos, ep);
            let priority = enemy.borrow().get_targeting_priority();
            let better = match &best {
                None => true,
                Some((bd, bp, bl2, _, _)) => {
                    distance < *bd - eps
                        || ((distance - *bd).abs() <= eps
                            && (priority > *bp + eps
                                || ((priority - *bp).abs() <= eps && l2 < *bl2 - eps)))
                }
            };
            if better {
                best = Some((distance, priority, l2, enemy.clone(), next_pos));
            }
        }
        best.map(|(_, _, _, unit, pos)| (unit, pos))
    }

    fn plan_movement(&self, unit: &UnitRef, target: &UnitRef) -> Option<Pos> {
        let (upos, tpos, urange) = {
            let b = unit.borrow();
            (b.position, target.borrow().position, b.base_stats.range)
        };
        let (upos, tpos) = (upos?, tpos?);
        let board = self.board.borrow();
        let range = urange + board.range_offset * urange;
        let path = board.find_path_to_range_guided(upos, tpos, range);
        if path.len() > 1 {
            Some(path[1])
        } else {
            Some(upos)
        }
    }

    fn find_target(&mut self, unit: &UnitRef, enemies: &[UnitRef]) -> Option<UnitRef> {
        let upos = unit.borrow().position?;
        let urange = unit.borrow().base_stats.range;
        let roffset = self.board.borrow().range_offset;
        let eff_range = urange + roffset * urange;

        let ct_opt = unit.borrow().current_target();
        if let Some(ct) = ct_opt {
            let in_enemies = enemies.iter().any(|e| Rc::ptr_eq(e, &ct));
            let cp = ct.borrow().position;
            if in_enemies {
                if let Some(cp) = cp {
                    let d = self.board.borrow().pathfind_distance_to_range(upos, cp, eff_range);
                    if d <= 1.0 {
                        return Some(ct);
                    }
                }
            }
        }

        let mut sorted: Vec<&UnitRef> = enemies.iter().collect();
        {
            let board = self.board.borrow();
            sorted.sort_by(|a, b| {
                let pa = (*a).borrow().position.unwrap();
                let pb = (*b).borrow().position.unwrap();
                board.l2_distance(upos, pa).partial_cmp(&board.l2_distance(upos, pb)).unwrap()
            });
        }
        let eps = 1e-9;
        // Targeting order: closest by path distance first; equal path-distance
        // candidates prefer higher role targetingPriority (Tanks > others >
        // Reapers), then smaller L2 distance, then deterministic RNG.
        let mut closest: Option<UnitRef> = None;
        let mut min_distance = f64::INFINITY;
        let mut min_l2 = f64::INFINITY;
        let mut best_priority = f64::NEG_INFINITY;
        let mut best_count = 0i32;
        for enemy in sorted {
            let (ep, priority) = {
                let b = enemy.borrow();
                let Some(ep) = b.position else { continue };
                (ep, b.get_targeting_priority())
            };
            let (distance, l2) = {
                let board = self.board.borrow();
                let distance = board.pathfind_distance_to_range(upos, ep, eff_range);
                if distance.is_infinite() {
                    continue;
                }
                (distance, board.l2_distance(upos, ep))
            };
            if closest.is_none() || distance < min_distance - eps {
                min_distance = distance;
                min_l2 = l2;
                best_priority = priority;
                best_count = 1;
                closest = Some(Rc::clone(enemy));
            } else if (distance - min_distance).abs() <= eps {
                if priority > best_priority + eps {
                    best_priority = priority;
                    min_l2 = l2;
                    best_count = 1;
                    closest = Some(Rc::clone(enemy));
                } else if (priority - best_priority).abs() <= eps {
                    if l2 < min_l2 - eps {
                        min_l2 = l2;
                        best_count = 1;
                        closest = Some(Rc::clone(enemy));
                    } else if (l2 - min_l2).abs() <= eps {
                        best_count += 1;
                        if self.rng.next_double() < 1.0 / best_count as f64 {
                            closest = Some(Rc::clone(enemy));
                        }
                    }
                }
            }
        }
        unit.borrow_mut().current_target = closest.as_ref().map(|c| Rc::downgrade(c));
        closest
    }

    fn execute_attacks(&mut self, attacks: &[PlannedAction]) {
        let alive_flags: Vec<bool> = attacks.iter().map(|a| a.unit.borrow().is_alive()).collect();
        for (i, action) in attacks.iter().enumerate() {
            let target_dead = action.target.as_ref().map(|t| !t.borrow().is_alive()).unwrap_or(true);
            if !alive_flags[i] || action.target.is_none() || target_dead {
                let mut ev = CombatEvent::new(self.frame_number, CombatEventType::FAILED_ATTACK);
                ev.source = Some(action.unit.clone());
                ev.target = action.target.clone();
                ev.description = format!(
                    "Attack from {:?} fails (target dead)",
                    action.unit.borrow().unit_type
                );
                self.log_event(ev);
                continue;
            }
            let target = action.target.clone().unwrap();
            action.unit.borrow_mut().add_basic_attack_mana();
            // Item effects on launching a basic attack (e.g. attack stacking).
            self.fire_item_effects(&action.unit, CauseKind::BASIC_ATTACK, &ItemEffectCtx { target: Some(target.clone()), damage: 0.0, mana_spent: 0.0 });
            let (premitigated, crit_bool) = {
                let roll = self.rng.next_double();
                action.unit.borrow().get_basic_final_damage(roll)
            };
            let (uid, tid) = (action.unit.borrow().id, target.borrow().id);
            let dmg = Damage {
                value: premitigated,
                frame_number: self.frame_number,
                dmg_type: Some(DamageType::PHYSICAL),
                source_unit_id: Some(uid),
                target_unit_id: Some(tid),
                spell_name: Some("BasicAttack".into()),
                crit: crit_bool,
                is_attack: true,
                ..Damage::new(premitigated, self.frame_number)
            };
            crate::unit::Unit::take_damage(&target, dmg.clone(), Some(&action.unit), "BasicAttack");
            let hit_ctx = ItemEffectCtx { target: Some(target.clone()), damage: dmg.value, mana_spent: 0.0 };
            self.fire_item_effects(&action.unit, CauseKind::BASIC_ATTACK_HIT, &hit_ctx);
            if crit_bool {
                self.fire_item_effects(&action.unit, CauseKind::BASIC_ATTACK_CRIT, &hit_ctx);
            }
        }
    }

    fn execute_spells(&mut self, spells: &[PlannedAction]) {
        for action in spells {
            let target_dead = action.target.as_ref().map(|t| !t.borrow().is_alive()).unwrap_or(true);
            if !action.unit.borrow().is_alive() || action.target.is_none() || target_dead {
                continue;
            }
            let Some(spell_ref) = action.unit.borrow().base_stats.spell.clone() else { continue };
            let (crit_rate, crit_dmg, can_crit) = {
                let b = action.unit.borrow();
                (b.get_crit_rate(), b.get_crit_dmg(), b.spell_crit)
            };
            let spell_name = spell_ref.borrow().name.clone();
            let roll = self.rng.next_double();
            spell_ref.borrow_mut().execute(
                &action.unit,
                &self.board,
                self.frame_number,
                crit_rate,
                crit_dmg,
                can_crit,
                roll,
            );
            let mut ev = CombatEvent::new(self.frame_number, CombatEventType::SPELL_EXECUTED);
            ev.source = Some(action.unit.clone());
            ev.target = action.target.clone();
            ev.spell_name = Some(spell_name.clone());
            ev.description = format!(
                "{:?} casts a {} spell (planned in frame {})",
                action.unit.borrow().unit_type,
                spell_name,
                action.planned_frame
            );
            self.log_event(ev);
            // Item effects on spell cast (burn/shred on target, cast stacks...).
            // Mana spent is recorded on the cast action when planned.
            let mana_spent = if action.mana_spent > 0.0 {
                action.mana_spent
            } else {
                action.unit.borrow().base_stats.max_mana
            };
            self.fire_item_effects(
                &action.unit,
                CauseKind::SPELL_CAST,
                &ItemEffectCtx { target: action.target.clone(), damage: mana_spent, mana_spent },
            );
            // Enemy-held effects that react to casts (e.g. Storm Idol).
            let caster_team = action.unit.borrow().team;
            let enemies: Vec<UnitRef> = units_of(&self.player1)
                .into_iter()
                .chain(units_of(&self.player2))
                .filter(|u| {
                    let b = u.borrow();
                    b.is_alive() && b.team != caster_team
                })
                .collect();
            for enemy in &enemies {
                self.fire_item_effects(
                    enemy,
                    CauseKind::ENEMY_SPELL_CAST,
                    &ItemEffectCtx {
                        target: Some(action.unit.clone()),
                        damage: mana_spent,
                        mana_spent,
                    },
                );
            }
        }
    }

    fn execute_moves(&mut self, moves: &[PlannedAction]) {
        let valid: Vec<PlannedAction> = moves
            .iter()
            .filter(|a| a.unit.borrow().is_alive())
            .cloned()
            .collect();
        for action in &valid {
            let (old_pos, new_pos) = (action.unit.borrow().position, action.target_position);
            if let (Some(old_pos), Some(new_pos)) = (old_pos, new_pos) {
                let moved = self.board.borrow_mut().move_unit(old_pos, new_pos);
                if moved {
                    // Post-move target rule: only clear the cached target when
                    // it is no longer within attack range (or is invalid). If
                    // it is still in range, keep the current target lock.
                    let clear_target = if let Some(target) = action.unit.borrow().current_target() {
                        let (upos, range) = {
                            let b = action.unit.borrow();
                            (b.position, b.base_stats.range)
                        };
                        let (tpos, target_valid) = {
                            let tb = target.borrow();
                            (tb.position, tb.is_alive() && !tb.is_untargetable())
                        };
                        match (upos, tpos) {
                            (Some(up), Some(tp)) if target_valid => {
                                let board = self.board.borrow();
                                let eff_range = range + board.range_offset * range;
                                board.l2_distance(up, tp) > eff_range
                            }
                            _ => true,
                        }
                    } else {
                        false
                    };
                    if clear_target {
                        action.unit.borrow_mut().current_target = None;
                    }
                    let mut ev = CombatEvent::new(self.frame_number, CombatEventType::MOVE_EXECUTED);
                    ev.source = Some(action.unit.clone());
                    ev.position = Some(new_pos);
                    ev.description = format!(
                        "{:?} moves to ({}, {}) (planned in frame {})",
                        action.unit.borrow().unit_type,
                        new_pos.0,
                        new_pos.1,
                        action.planned_frame
                    );
                    self.log_event(ev);
                } else {
                    let mut ev = CombatEvent::new(self.frame_number, CombatEventType::FAILED_MOVE);
                    ev.source = Some(action.unit.clone());
                    ev.position = Some(new_pos);
                    ev.description = format!(
                        "{:?} failed to move to ({}, {}) (occupied); cancelling movement.",
                        action.unit.borrow().unit_type,
                        new_pos.0,
                        new_pos.1
                    );
                    self.log_event(ev);
                    let uid = action.unit.borrow().id;
                    for pending in self.action_queue.iter_mut() {
                        if pending.unit.borrow().id == uid {
                            pending.action_type = CombatAction::WAIT;
                            pending.start_position = None;
                            pending.description =
                                format!("Cancelled move to {:?} (tile occupied)", pending.target_position);
                        }
                    }
                }
            }
        }
    }

    fn cleanup_dead_units(&mut self, all_units: &mut Vec<UnitRef>) {
        for unit in all_units.iter() {
            let (alive, pos, planned) = {
                let b = unit.borrow();
                (b.is_alive(), b.position, b.planned_position)
            };
            if !alive {
                if let Some(pos) = pos {
                    let mut ev = CombatEvent::new(self.frame_number, CombatEventType::UNIT_DIED);
                    ev.target = Some(unit.clone());
                    ev.description = format!("{:?} is defeated!", unit.borrow().unit_type);
                    self.log_event(ev);
                    self.board.borrow_mut().remove_unit_from_cell(pos);
                    if let Some(pp) = planned {
                        self.board.borrow_mut().remove_unit_from_cell(pp);
                    }
                    self.action_queue.retain(|a| !Rc::ptr_eq(&a.unit, unit));
                }
            }
        }
        all_units.retain(|u| u.borrow().is_alive());
    }

    // ---- Item special effects (configurable cause/effect dispatch) ----

    /// Fire every configured cause/effect whose cause matches: equipped item
    /// special effects plus status-effect-granted listeners from traits and
    /// spells, respecting count/below/cooldown/once gates.
    fn fire_item_effects(&mut self, holder: &UnitRef, cause: CauseKind, ctx: &ItemEffectCtx) {
        self.fire_equipped_item_effects(holder, cause, ctx);
        self.fire_granted_cause_effects(holder, cause, ctx);
    }

    fn fire_equipped_item_effects(&mut self, holder: &UnitRef, cause: CauseKind, ctx: &ItemEffectCtx) {
        let item_count = holder.borrow().equipped_items.len();
        if item_count == 0 {
            return;
        }
        let holder_id = holder.borrow().id;
        // Keep the params Rc local so borrowed item definitions do not hold a
        // borrow on `self` across `&mut self` effect application.
        let params = self.params.clone();
        for item_idx in 0..item_count {
            let item_ref = match holder.borrow().equipped_items.get(item_idx) {
                Some(it) => it.clone(),
                None => break,
            };
            let (item_id, item_type) = {
                let ir = item_ref.borrow();
                (ir.id, ir.item_type)
            };
            let Some(def) = ({
                let ir = item_ref.borrow();
                ir.definition_ref(params.as_deref())
            }) else {
                continue;
            };
            for (fx_idx, fx) in def.special_effects.iter().enumerate() {
                if fx.cause.kind != cause {
                    continue;
                }
                let key = (holder_id, item_id, fx_idx as i32);
                if fx.once_per_combat && self.item_once_used.contains(&key) {
                    continue;
                }
                if fx.cause.count > 1 {
                    let c = self.item_counters.entry(key).or_insert(0);
                    *c += 1;
                    if *c % fx.cause.count != 0 {
                        continue;
                    }
                }
                {
                    let (cur, max) = {
                        let b = holder.borrow();
                        (b.current_health, b.get_max_health())
                    };
                    if !cause_below_matches(cur, max, fx) {
                        continue;
                    }
                }
                if fx.cooldown_secs > 0.0 {
                    let next = self.seconds_to_frames(fx.cooldown_secs) + self.frame_number;
                    if self.item_cooldowns.get(&key).map(|n| self.frame_number < *n).unwrap_or(false) {
                        continue;
                    }
                    self.item_cooldowns.insert(key, next);
                }
                if fx.once_per_combat {
                    self.item_once_used.insert(key);
                }
                let source_label = format!("Item:{:?}", item_type);
                for (spec_idx, spec) in fx.effects.iter().enumerate() {
                    self.apply_effect(
                        holder,
                        &source_label,
                        StatusTag::Item,
                        fx_idx,
                        spec_idx,
                        spec,
                        fx.duration_secs,
                        ctx,
                        cause,
                    );
                }
            }
        }
    }

    /// Fire cause/effect listeners granted by traits/spells. Each listener is
    /// a `StatusEffectType::CAUSE_EFFECTS` buff; its runtime counters and
    /// cooldown/interval state live on the status effect itself.
    fn fire_granted_cause_effects(&mut self, holder: &UnitRef, cause: CauseKind, ctx: &ItemEffectCtx) {
        let has_listeners = holder.borrow().active_status_effects.iter().any(|s| {
            s.effect_type == crate::types::StatusEffectType::CAUSE_EFFECTS
                && !s.is_expired()
                && !s.cause_effects.is_empty()
        });
        if !has_listeners {
            return;
        }
        let frame = self.frame_number;
        let (cur_hp, max_hp) = {
            let b = holder.borrow();
            (b.current_health, b.get_max_health())
        };
        let mut pending: Vec<(String, StatusTag, usize, ItemSpecialEffect)> = Vec::new();
        {
            let mut u = holder.borrow_mut();
            for status in u.active_status_effects.iter_mut() {
                if status.effect_type != crate::types::StatusEffectType::CAUSE_EFFECTS
                    || status.is_expired()
                {
                    continue;
                }
                let n = status.cause_effects.len();
                if n == 0 {
                    continue;
                }
                if status.cause_next_frames.len() != n {
                    status.cause_next_frames.resize(n, 0);
                    status.cause_counts.resize(n, 0);
                    status.cause_once_used.resize(n, false);
                }
                let cause_effects = &status.cause_effects;
                let cause_next_frames = &mut status.cause_next_frames;
                let cause_counts = &mut status.cause_counts;
                let cause_once_used = &mut status.cause_once_used;
                let cause_source = &status.cause_source;
                let cause_source_tag = status.cause_source_tag;
                let cause_fx_base = status.cause_fx_index.max(0) as usize;
                for si in 0..n {
                    let fx = &cause_effects[si];
                    if fx.cause.kind != cause {
                        continue;
                    }
                    if fx.once_per_combat && cause_once_used[si] {
                        continue;
                    }
                    if cause == CauseKind::EVERY_N_SECONDS {
                        let interval = self.seconds_to_frames(fx.cause.interval_secs.max(0.1));
                        let next = cause_next_frames[si];
                        if next == 0 {
                            cause_next_frames[si] = frame + interval;
                            continue;
                        }
                        if frame < next {
                            continue;
                        }
                        if !cause_below_matches(cur_hp, max_hp, fx) {
                            continue;
                        }
                        if fx.once_per_combat {
                            cause_once_used[si] = true;
                        }
                        let gap = if fx.cooldown_secs > 0.0 {
                            interval.max(self.seconds_to_frames(fx.cooldown_secs))
                        } else {
                            interval
                        };
                        cause_next_frames[si] = frame + gap;
                    } else {
                        if fx.cause.count > 1 {
                            cause_counts[si] += 1;
                            if cause_counts[si] % fx.cause.count != 0 {
                                continue;
                            }
                        }
                        if !cause_below_matches(cur_hp, max_hp, fx) {
                            continue;
                        }
                        if fx.cooldown_secs > 0.0 {
                            if frame < cause_next_frames[si] {
                                continue;
                            }
                            cause_next_frames[si] =
                                frame + self.seconds_to_frames(fx.cooldown_secs);
                        }
                        if fx.once_per_combat {
                            cause_once_used[si] = true;
                        }
                    }
                    pending.push((
                        cause_source.clone(),
                        cause_source_tag,
                        cause_fx_base + si,
                        fx.clone(),
                    ));
                }
            }
        }
        for (source_label, source_tag, fx_idx, fx) in pending {
            for (spec_idx, spec) in fx.effects.iter().enumerate() {
                self.apply_effect(
                    holder,
                    &source_label,
                    source_tag,
                    fx_idx,
                    spec_idx,
                    spec,
                    fx.duration_secs,
                    ctx,
                    cause,
                );
            }
        }
    }

    fn effect_roles_match(unit: &UnitRef, spec: &EffectSpec) -> bool {
        if spec.roles.is_empty() && spec.exclude_roles.is_empty() {
            return true;
        }
        let b = unit.borrow();
        if !spec.roles.is_empty()
            && !spec
                .roles
                .iter()
                .any(|role| b.params.unit_has_role(&b.unit_type, role))
        {
            return false;
        }
        if !spec.exclude_roles.is_empty()
            && spec
                .exclude_roles
                .iter()
                .any(|role| b.params.unit_has_role(&b.unit_type, role))
        {
            return false;
        }
        true
    }

    /// Remove aura-applied status effects that were not refreshed during the
    /// current frame (target left the aura, or the aura source died/ended).
    fn cleanup_stale_aura_effects(&self) {
        let frame = self.frame_number;
        for u in units_of(&self.player1).into_iter().chain(units_of(&self.player2)) {
            u.borrow_mut().active_status_effects.retain(|e| {
                !e.has_tag(StatusTag::Aura) || e.applied_frame == frame
            });
        }
    }

    /// Per-frame item effects plus periodic (EVERY_N_SECONDS) effects for all
    /// alive units. EVERY_FRAME effects recalculate on every engine frame.
    fn tick_periodic_item_effects(&mut self, units: &[UnitRef]) {
        for holder in units {
            if !holder.borrow().is_alive() {
                continue;
            }
            let frame_ctx = ItemEffectCtx { target: None, damage: 0.0, mana_spent: 0.0 };
            self.fire_item_effects(holder, CauseKind::AURA, &frame_ctx);
            self.fire_item_effects(holder, CauseKind::EVERY_FRAME, &frame_ctx);
        }
        self.cleanup_stale_aura_effects();
        for holder in units {
            if !holder.borrow().is_alive() {
                continue;
            }
            let frame_ctx = ItemEffectCtx { target: None, damage: 0.0, mana_spent: 0.0 };
            // Granted cause/effect listeners with EVERY_N_SECONDS use the
            // same per-frame dispatch as items (interval state lives on the
            // listener status effect).
            self.fire_granted_cause_effects(holder, CauseKind::EVERY_N_SECONDS, &frame_ctx);
            let holder_id = holder.borrow().id;
            let item_count = holder.borrow().equipped_items.len();
            if item_count == 0 {
                continue;
            }
            let params = self.params.clone();
            for item_idx in 0..item_count {
                let item_ref = match holder.borrow().equipped_items.get(item_idx) {
                    Some(it) => it.clone(),
                    None => break,
                };
                let (item_id, item_type) = {
                    let ir = item_ref.borrow();
                    (ir.id, ir.item_type)
                };
                let Some(def) = ({
                    let ir = item_ref.borrow();
                    ir.definition_ref(params.as_deref())
                }) else {
                    continue;
                };
                for (fx_idx, fx) in def.special_effects.iter().enumerate() {
                    if fx.cause.kind != CauseKind::EVERY_N_SECONDS {
                        continue;
                    }
                    let key = (holder_id, item_id, fx_idx as i32);
                    let interval = self.seconds_to_frames(fx.cause.interval_secs.max(0.1));
                    match self.item_periodic_next.get(&key).copied() {
                        None => {
                            self.item_periodic_next.insert(key, self.frame_number + interval);
                        }
                        Some(next) if self.frame_number >= next => {
                            let (cur, max) = {
                                let b = holder.borrow();
                                (b.current_health, b.get_max_health())
                            };
                            if !cause_below_matches(cur, max, fx) {
                                continue;
                            }
                            if fx.once_per_combat && !self.item_once_used.insert(key) {
                                continue;
                            }
                            let gap = if fx.cooldown_secs > 0.0 {
                                interval.max(self.seconds_to_frames(fx.cooldown_secs))
                            } else {
                                interval
                            };
                            self.item_periodic_next.insert(key, self.frame_number + gap);
                            let source_label = format!("Item:{:?}", item_type);
                            for (spec_idx, spec) in fx.effects.iter().enumerate() {
                                self.apply_effect(
                                    holder,
                                    &source_label,
                                    StatusTag::Item,
                                    fx_idx,
                                    spec_idx,
                                    spec,
                                    fx.duration_secs,
                                    &frame_ctx,
                                    CauseKind::EVERY_N_SECONDS,
                                );
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// Fire TAKE_DAMAGE / DEATH cause effects from this frame's damage
    /// events (covers basic attacks, spells and DoTs uniformly). Damage
    /// dealt by cause/effect sources themselves (`Item:...`, `Trait:...`,
    /// `Spell:...`) is skipped so reflect/burn chains cannot recurse.
    fn process_item_damage_events(&mut self) {
        for _pass in 0..8 {
            let fresh: Vec<(CombatEventType, Option<UnitRef>, Option<UnitRef>, f64, bool, bool)> = {
                let log = self.combat_log.borrow();
                if self.item_event_cursor >= log.len() {
                    return;
                }
                let out = log[self.item_event_cursor..]
                    .iter()
                    .map(|e| {
                        (
                            e.event_type,
                            e.source.clone(),
                            e.target.clone(),
                            e.damage,
                            e.spell_name
                                .as_deref()
                                .map(is_cause_effect_origin)
                                .unwrap_or(false),
                            e.spell_name.as_deref() == Some("BasicAttack"),
                        )
                    })
                    .collect::<Vec<_>>();
                out
            };
            {
                let log_len = self.combat_log.borrow().len();
                self.item_event_cursor = log_len;
            }
            let mut died: Vec<UnitRef> = Vec::new();
            for (kind, source, target, damage, item_origin, is_basic_attack) in &fresh {
                if *item_origin {
                    continue;
                }
                match kind {
                    CombatEventType::DAMAGE_DEALT => {
                        if let Some(t) = target {
                            let ctx = ItemEffectCtx { target: source.clone(), damage: *damage, mana_spent: 0.0 };
                            self.fire_item_effects(t, CauseKind::TAKE_DAMAGE, &ctx);
                            if *is_basic_attack {
                                self.fire_item_effects(t, CauseKind::STRUCK_BY_ATTACK, &ctx);
                            }
                        }
                        if let Some(s) = source {
                            let ctx = ItemEffectCtx { target: target.clone(), damage: *damage, mana_spent: 0.0 };
                            self.fire_item_effects(s, CauseKind::DEAL_DAMAGE, &ctx);
                        }
                    }
                    CombatEventType::UNIT_DIED => {
                        if let Some(t) = target {
                            died.push(t.clone());
                        }
                    }
                    _ => {}
                }
            }
            for t in &died {
                let ctx = ItemEffectCtx { target: None, damage: 0.0, mana_spent: 0.0 };
                self.fire_item_effects(t, CauseKind::DEATH, &ctx);
            }
            if fresh.is_empty() {
                return;
            }
        }
    }

    fn nearest_enemy(&self, holder: &UnitRef) -> Option<UnitRef> {
        let (ht, hpos) = {
            let b = holder.borrow();
            (b.team, b.position.unwrap_or((999, 999)))
        };
        let mut best: Option<(i32, UnitRef)> = None;
        for u in units_of(&self.player1).into_iter().chain(units_of(&self.player2)) {
            let b = u.borrow();
            if b.team == ht || !b.is_alive() || b.is_untargetable() {
                continue;
            }
            let p = b.position.unwrap_or((999, 999));
            let d = (p.0 - hpos.0).abs() + (p.1 - hpos.1).abs();
            if best.as_ref().map(|(bd, _)| d < *bd).unwrap_or(true) {
                best = Some((d, u.clone()));
            }
        }
        best.map(|(_, u)| u)
    }

    fn lowest_ally(&self, holder: &UnitRef) -> Option<UnitRef> {
        let (ht, hid) = {
            let b = holder.borrow();
            (b.team, b.id)
        };
        let mut best: Option<(f64, UnitRef)> = None;
        for u in units_of(&self.player1).into_iter().chain(units_of(&self.player2)) {
            let b = u.borrow();
            if b.team != ht || b.id == hid || !b.is_alive() {
                continue;
            }
            let frac = b.current_health / b.get_max_health().max(1.0);
            if best.as_ref().map(|(bf, _)| frac < *bf).unwrap_or(true) {
                best = Some((frac, u.clone()));
            }
        }
        best.map(|(_, u)| u)
    }

    /// When a unit becomes untargetable, any enemy currently targeting it
    /// immediately retargets to another valid enemy, and queued attacks /
    /// casts aimed at it are cancelled (cast mana refunded so the unit can
    /// re-plan against the new target).
    fn retarget_from_untargetable(&mut self, holder: &UnitRef) {
        let holder_team = holder.borrow().team;
        let old_queue = std::mem::take(&mut self.action_queue);
        for action in old_queue {
            let targets_holder = action
                .target
                .as_ref()
                .map(|t| Rc::ptr_eq(t, holder))
                .unwrap_or(false);
            let attacker_enemy = action.unit.borrow().team != holder_team;
            if targets_holder && attacker_enemy {
                if action.action_type == CombatAction::CAST_SPELL {
                    let mut b = action.unit.borrow_mut();
                    let max_mana = b.base_stats.max_mana;
                    b.current_mana = (b.current_mana + max_mana).min(max_mana);
                }
            } else {
                self.action_queue.push(action);
            }
        }
        let all_units = self.all_alive_units();
        let affected: Vec<UnitRef> = all_units
            .iter()
            .filter(|u| {
                let b = u.borrow();
                b.team != holder_team
                    && b.current_target()
                        .map(|t| Rc::ptr_eq(&t, holder))
                        .unwrap_or(false)
            })
            .cloned()
            .collect();
        for u in affected {
            u.borrow_mut().current_target = None;
            let uteam = u.borrow().team;
            let candidates: Vec<UnitRef> = all_units
                .iter()
                .filter(|x| {
                    let b = x.borrow();
                    b.is_alive() && !b.is_untargetable() && b.team != uteam
                })
                .cloned()
                .collect();
            if !candidates.is_empty() {
                if let Some(new_target) = self.find_target(&u, &candidates) {
                    u.borrow_mut().current_target = Some(Rc::downgrade(&new_target));
                }
            }
        }
    }

    fn enemies_within(&self, holder: &UnitRef, radius: f64) -> Vec<UnitRef> {
        let (ht, hpos) = {
            let b = holder.borrow();
            (b.team, b.position.unwrap_or((999, 999)))
        };
        let board = self.board.borrow();
        units_of(&self.player1)
            .into_iter()
            .chain(units_of(&self.player2))
            .filter(|u| {
                let b = u.borrow();
                b.is_alive()
                    && !b.is_untargetable()
                    && b.team != ht
                    && b.position.map(|p| board.l2_distance(hpos, p) <= radius).unwrap_or(false)
            })
            .collect()
    }

    fn resolve_effect_targets(&self, holder: &UnitRef, spec: &EffectSpec, ctx: &ItemEffectCtx) -> Vec<UnitRef> {
        match spec.target {
            EffectTarget::HOLDER => vec![holder.clone()],
            EffectTarget::TARGET => ctx
                .target
                .clone()
                .filter(|t| !t.borrow().is_untargetable())
                .into_iter()
                .collect(),
            EffectTarget::NEAREST_ENEMY => self.nearest_enemy(holder).into_iter().collect(),
            EffectTarget::LOWEST_ALLY => self.lowest_ally(holder).into_iter().collect(),
            EffectTarget::ENEMIES_IN_AURA => self.enemies_within(holder, spec.aura_range),
            EffectTarget::NEAREST_ENEMY_IN_AURA => {
                let (hpos, _) = {
                    let b = holder.borrow();
                    (b.position.unwrap_or((999, 999)), b.team)
                };
                let board = self.board.borrow();
                self.enemies_within(holder, spec.aura_range)
                    .into_iter()
                    .min_by(|a, b| {
                        let da = a.borrow().position.map(|p| board.l2_distance(hpos, p)).unwrap_or(f64::INFINITY);
                        let db = b.borrow().position.map(|p| board.l2_distance(hpos, p)).unwrap_or(f64::INFINITY);
                        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .into_iter()
                    .collect()
            }
        }
    }

    /// Apply one GAIN_STAT-style buff, honoring the stack cap (at cap the
    /// existing stacks' durations refresh).
    fn gain_stat_buff(
        &self,
        target: &UnitRef,
        holder_id: i32,
        holder_team: Team,
        stack_name: &str,
        stat: StatType,
        value: f64,
        mult: bool,
        max_stacks: i32,
        duration_secs: f64,
        tags: &[StatusTag],
    ) -> bool {
        let duration = self.duration_seconds_to_frames(duration_secs);
        {
            let mut t = target.borrow_mut();
            if let Some(existing) = t
                .active_status_effects
                .iter_mut()
                .find(|e| e.effect_type == crate::types::StatusEffectType::STAT_BUFF && e.name == stack_name && e.source_unit_id == holder_id)
            {
                existing.applied_frame = self.frame_number;
                if max_stacks > 0 && existing.stack_count >= max_stacks {
                    existing.remaining_duration = existing.total_duration;
                    existing.add_tags(tags);
                    return false;
                }
                // Stacking is additive: N stacks of X% apply as one buff of
                // N*X% (so 3% per stack => 1 + 0.03N, not 1.03^N).
                existing.stack_count += 1;
                existing.buff_value += value;
                existing.set_duration(duration);
                existing.add_tags(tags);
                let reached = max_stacks > 0 && existing.stack_count == max_stacks;
                return reached;
            }
        }
        let mut eff = StatusEffect::create_stat_buff(stack_name, holder_id, holder_team, stat, value, duration, mult, value < 0.0);
        eff.stack_count = 1;
        eff.applied_frame = self.frame_number;
        eff.add_tags(tags);
        target.borrow_mut().active_status_effects.push(eff);
        max_stacks == 1
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_effect(
        &mut self,
        holder: &UnitRef,
        source_label: &str,
        source_tag: StatusTag,
        fx_idx: usize,
        spec_idx: usize,
        spec: &EffectSpec,
        default_duration_secs: f64,
        ctx: &ItemEffectCtx,
        cause_kind: CauseKind,
    ) {
        let is_aura = cause_kind == CauseKind::AURA;
        // Resolve the enclosing special's default duration in place instead
        // of cloning the whole EffectSpec for every application.
        let duration_secs = if spec.duration_secs <= 0.0 && default_duration_secs > 0.0 {
            default_duration_secs
        } else {
            spec.duration_secs
        };
        let (holder_id, holder_team) = {
            let b = holder.borrow();
            (b.id, b.team)
        };
        let source_name = source_label.to_string();
        let stack_name = match &spec.stack_key {
            Some(k) => format!("{source_label}:sk:{k}"),
            None => format!("{source_label}:{fx_idx}:{spec_idx}"),
        };
        let dur_frames = self.duration_seconds_to_frames(duration_secs);

        if spec.kind == EffectKind::EQUIP_RANDOM_ITEMS {
            if !Self::effect_roles_match(holder, spec) {
                return;
            }
            // Gambler Gloves-style: grant random combined items for this combat.
            let n = spec.value.max(0.0) as usize;
            let candidates: Vec<crate::items::ItemType> = self
                .params
                .as_ref()
                .map(|p| p.combined_item_types())
                .unwrap_or_default();
            for _ in 0..n {
                if candidates.is_empty() || holder.borrow().equipped_items.len() >= 6 {
                    break;
                }
                let pick = candidates[self.rng.next_int(candidates.len() as i32) as usize];
                holder
                    .borrow_mut()
                    .equipped_items
                    .push(Rc::new(RefCell::new(crate::items::Item::new(pick))));
            }
            return;
        }

        for target in self.resolve_effect_targets(holder, spec, ctx) {
            if !Self::effect_roles_match(&target, spec) {
                continue;
            }
            match spec.kind {
                EffectKind::GAIN_STAT => {
                    let Some(stat) = spec.stat else { continue };
                    if spec.pct_of_stat
                        && spec.value < 0.0
                        && matches!(stat, StatType::DEFENSE | StatType::RESISTANCE)
                    {
                        // Percentage Armor/MR reduction (Sunder/Shred): each
                        // source keeps its own duration and ticks down, while
                        // only the strongest active reduction applies.
                        let pct_tag = if stat == StatType::DEFENSE {
                            StatusTag::Sunder
                        } else {
                            StatusTag::Shred
                        };
                        let tags = source_tags(spec, &[StatusTag::Debuff, StatusTag::StatBuff, pct_tag], is_aura, source_tag);
                        self.gain_stat_buff(
                            &target,
                            holder_id,
                            holder_team,
                            &stack_name,
                            stat,
                            spec.value,
                            true,
                            spec.max_stacks.max(1),
                            duration_secs,
                            &tags,
                        );
                        continue;
                    }
                    let mut value = spec.value;
                    if spec.pct_of_stat {
                        let cur = {
                            let b = target.borrow();
                            match stat {
                                StatType::ATTACK => b.get_attack(),
                                StatType::DEFENSE => b.get_defense(),
                                StatType::RESISTANCE => b.get_resistance(),
                                StatType::ATTACK_SPEED => b.get_attack_speed(),
                                StatType::SPELL_POWER => b.get_spell_power(),
                                StatType::HEALTH => b.get_max_health(),
                                _ => 0.0,
                            }
                        };
                        value = spec.value * cur;
                    } else if stat == StatType::HEALTH && spec.value_pct != 0.0 {
                        value += spec.value_pct * target.borrow().get_max_health();
                    }
                    let tags = source_tags(spec, &[], is_aura, source_tag);
                    let reached = self.gain_stat_buff(&target, holder_id, holder_team, &stack_name, stat, value, spec.is_multiplicative, spec.max_stacks, duration_secs, &tags);
                    if reached && !spec.full_stack_effects.is_empty() {
                        for sub in &spec.full_stack_effects {
                            self.apply_effect(holder, source_label, source_tag, fx_idx, spec_idx, sub, duration_secs, ctx, cause_kind);
                        }
                    }
                }
                EffectKind::GAIN_STAT_PER_ENEMY => {
                    let Some(stat) = spec.stat else { continue };
                    let enemies = {
                        let ht = holder_team;
                        units_of(&self.player1)
                            .into_iter()
                            .chain(units_of(&self.player2))
                            .filter(|u| {
                                let b = u.borrow();
                                b.is_alive() && !b.is_untargetable() && b.team != ht
                            })
                            .count() as f64
                    };
                    let tags = source_tags(spec, &[], is_aura, source_tag);
                    self.gain_stat_buff(&target, holder_id, holder_team, &stack_name, stat, spec.value * enemies, spec.is_multiplicative, spec.max_stacks, duration_secs, &tags);
                }
                EffectKind::GAIN_STAT_PER_TARGETING_ENEMY => {
                    // Dynamic stat: count alive enemies whose current target
                    // is the holder; replace the previous named buff so the
                    // value tracks targeting changes exactly on each tick.
                    let Some(stat) = spec.stat else { continue };
                    let count = units_of(&self.player1)
                        .into_iter()
                        .chain(units_of(&self.player2))
                        .filter(|u| {
                            let b = u.borrow();
                            if !b.is_alive() || b.team == holder_team {
                                return false;
                            }
                            b.current_target()
                                .map(|t| Rc::ptr_eq(&t, holder))
                                .unwrap_or(false)
                        })
                        .count() as f64;
                    {
                        let mut t = target.borrow_mut();
                        let prev = t
                            .active_status_effects
                            .iter()
                            .find(|e| e.name == stack_name && e.source_unit_id == holder_id)
                            .map(|e| (e.buff_value, e.remaining_duration));
                        if let Some((old_val, _)) = prev {
                            if (old_val - spec.value * count).abs() < 1e-9 {
                                if let Some(e) = t
                                    .active_status_effects
                                    .iter_mut()
                                    .find(|e| e.name == stack_name && e.source_unit_id == holder_id)
                                {
                                    e.set_duration(dur_frames);
                                    e.applied_frame = self.frame_number;
                                }
                                continue;
                            }
                            t.active_status_effects
                                .retain(|e| !(e.name == stack_name && e.source_unit_id == holder_id));
                        }
                    }
                    if count > 0.0 {
                        let tags = source_tags(spec, &[], is_aura, source_tag);
                        let mut eff = StatusEffect::create_stat_buff(
                            &stack_name, holder_id, holder_team, stat,
                            spec.value * count, dur_frames, spec.is_multiplicative, false,
                        )
                        .with_tags(&tags);
                        eff.stack_count = 1;
                        eff.applied_frame = self.frame_number;
                        target.borrow_mut().active_status_effects.push(eff);
                    }
                }
                EffectKind::HEAL_LOWEST_ALLY_PCT_DAMAGE => {
                    // self_heal the lowest-HP-fraction ally (holder included) for
                    // value_pct of the triggering damage (Gunblade).
                    let amount = spec.value_pct * ctx.damage;
                    if amount > 0.0 {
                        let ht = holder_team;
                        let mut best: Option<(f64, UnitRef)> = None;
                        for u in units_of(&self.player1).into_iter().chain(units_of(&self.player2)) {
                            let b = u.borrow();
                            if b.team != ht || !b.is_alive() {
                                continue;
                            }
                            let frac = b.current_health / b.get_max_health().max(1.0);
                            if best.as_ref().map(|(bf, _)| frac < *bf).unwrap_or(true) {
                                best = Some((frac, u.clone()));
                            }
                        }
                        if let Some((_, ally)) = best {
                            let dmg = Damage { value: amount, heal: true, frame_number: self.frame_number, spell_name: Some(source_name.clone()), ..Damage::new(amount, self.frame_number) };
                            crate::unit::Unit::heal(&ally, dmg, Some(holder), &source_name);
                        }
                    }
                }
                EffectKind::GAIN_RANDOM_STAT => {
                    let (stat, value, mult) = match self.rng.next_int(4) {
                        0 => (StatType::ATTACK, spec.value / 100.0, false),
                        1 => (StatType::SPELL_POWER, spec.value / 100.0, false),
                        2 => (StatType::ATTACK_SPEED, spec.value / 100.0, false),
                        _ => (StatType::CRIT_RATE, spec.value / 100.0, false),
                    };
                    let tags = source_tags(spec, &[], is_aura, source_tag);
                    self.gain_stat_buff(&target, holder_id, holder_team, &stack_name, stat, value, mult, spec.max_stacks, duration_secs, &tags);
                }
                EffectKind::HEAL_SELF => {
                    let amount = {
                        let b = target.borrow();
                        let mh = b.get_max_health();
                        let pct_part = if spec.use_missing_hp { spec.value_pct * (mh - b.current_health).max(0.0) } else { spec.value_pct * mh };
                        spec.value + pct_part
                    };
                    if amount > 0.0 {
                        let dmg = Damage { value: amount, heal: true, frame_number: self.frame_number, spell_name: Some(source_name.clone()), ..Damage::new(amount, self.frame_number) };
                        crate::unit::Unit::heal(&target, dmg, Some(holder), &source_name);
                    }
                }
                EffectKind::SHIELD_SELF => {
                    let amount = (spec.value + spec.value_pct * target.borrow().get_max_health())
                        * (1.0 + target.borrow().get_heal_amp());
                    if amount > 0.0 {
                        let tags = source_tags(spec, &[StatusTag::Buff, StatusTag::Shield], is_aura, source_tag);
                        let mut eff = if spec.decay {
                            StatusEffect::create_shield_decaying(&stack_name, holder_id, holder_team, amount, dur_frames)
                        } else {
                            StatusEffect::create_shield(&stack_name, holder_id, holder_team, amount, dur_frames)
                        }
                        .with_tags(&tags);
                        eff.applied_frame = self.frame_number;
                        target.borrow_mut().active_status_effects.push(eff);
                    }
                }
                EffectKind::DAMAGE_TARGET => {
                    if !target.borrow().is_alive() {
                        continue;
                    }
                    let amount = if spec.use_mana_spent {
                        spec.value * ctx.mana_spent
                    } else if spec.use_damage_taken {
                        spec.value * ctx.damage
                    } else {
                        let b = target.borrow();
                        spec.value + spec.value_pct * if spec.use_current_hp { b.current_health } else { b.get_max_health() }
                    };
                    if amount > 0.0 {
                        let tid = target.borrow().id;
                        let dmg = Damage {
                            value: amount,
                            frame_number: self.frame_number,
                            dmg_type: Some(spec.damage_type.unwrap_or(DamageType::MAGICAL)),
                            source_unit_id: Some(holder_id),
                            target_unit_id: Some(tid),
                            spell_name: Some(source_name.clone()),
                            ..Damage::new(amount, self.frame_number)
                        };
                        crate::unit::Unit::take_damage(&target, dmg, Some(holder), &source_name);
                    }
                }
                EffectKind::APPLY_STATUS => {
                    if !target.borrow().is_alive() {
                        continue;
                    }
                    match spec.status.as_deref() {
                        Some("burn") => {
                            // Burn: value_pct of the target's max Health as
                            // TRUE damage every second for duration_secs.
                            let secs = if duration_secs > 0.0 { duration_secs } else { 5.0 };
                            let per_sec = spec.value_pct * target.borrow().get_max_health();
                            let total_frames = self.seconds_to_frames(secs);
                            let tags = source_tags(spec, &[StatusTag::Debuff, StatusTag::Dot, StatusTag::Burn], is_aura, source_tag);
                            let mut refreshed = false;
                            {
                                let mut t = target.borrow_mut();
                                if let Some(existing) = t
                                    .active_status_effects
                                    .iter_mut()
                                    .find(|e| e.effect_type == crate::types::StatusEffectType::DOT && e.name == stack_name && e.source_unit_id == holder_id)
                                {
                                    existing.set_duration(total_frames);
                                    existing.applied_frame = self.frame_number;
                                    existing.add_tags(&tags);
                                    refreshed = true;
                                }
                            }
                            if !refreshed {
                                let burn_tick_interval = self.seconds_to_frames(1.0).max(1);
                                let mut eff = StatusEffect::create_do_t(
                                    &stack_name, holder_id, holder_team, per_sec, DamageType::TRUE,
                                    total_frames, burn_tick_interval, Some(holder), false, 0.0, 1.0,
                                )
                                .with_tags(&tags);
                                eff.applied_frame = self.frame_number;
                                target.borrow_mut().active_status_effects.push(eff);
                            }
                        }
                        Some("stun") => {
                            let secs = if duration_secs > 0.0 { duration_secs } else { 1.5 };
                            let tags = source_tags(spec, &[StatusTag::Debuff, StatusTag::Stun, StatusTag::CrowdControl], is_aura, source_tag);
                            let mut eff = StatusEffect::create_stun(&stack_name, holder_id, holder_team, self.seconds_to_frames(secs))
                                .with_tags(&tags);
                            eff.applied_frame = self.frame_number;
                            target.borrow_mut().active_status_effects.push(eff);
                        }
                        Some("wound") => {
                            let tags = source_tags(spec, &[StatusTag::Debuff, StatusTag::Wound], is_aura, source_tag);
                            let mut t = target.borrow_mut();
                            t.active_status_effects.retain(|e| {
                                !(e.name == stack_name && e.source_unit_id == holder_id)
                            });
                            let mut eff = StatusEffect::create_stat_buff(
                                &stack_name, holder_id, holder_team, StatType::WOUND,
                                spec.value_pct, dur_frames, false, true,
                            )
                            .with_tags(&tags);
                            eff.applied_frame = self.frame_number;
                            t.active_status_effects.push(eff);
                        }
                        _ => {}
                    }
                }
                EffectKind::CLEANSE => {
                    // Unified tag rule: cleanse removes all Debuff-tagged
                    // statuses (burn, wound, stun, shred/sunder, etc.)
                    // regardless of source.
                    target
                        .borrow_mut()
                        .active_status_effects
                        .retain(|e| !e.has_tag(StatusTag::Debuff));
                }
                EffectKind::CC_IMMUNE => {
                    let tags = source_tags(spec, &[StatusTag::Buff, StatusTag::Unstoppable], is_aura, source_tag);
                    let mut eff = StatusEffect::create_unstoppable(&stack_name, holder_id, holder_team, dur_frames)
                        .with_tags(&tags);
                    eff.applied_frame = self.frame_number;
                    target.borrow_mut().active_status_effects.push(eff);
                }
                EffectKind::UNTARGETABLE => {
                    let tags = source_tags(spec, &[StatusTag::Buff, StatusTag::Untargetable], is_aura, source_tag);
                    let mut eff = StatusEffect::create_untargetable(&stack_name, holder_id, holder_team, dur_frames)
                        .with_tags(&tags);
                    eff.applied_frame = self.frame_number;
                    target.borrow_mut().active_status_effects.push(eff);
                    self.retarget_from_untargetable(&target);
                }
                EffectKind::INVULNERABLE => {
                    let tags = source_tags(spec, &[StatusTag::Buff, StatusTag::Invulnerable], is_aura, source_tag);
                    let mut eff = StatusEffect::create_invulnerable(&stack_name, holder_id, holder_team, dur_frames)
                        .with_tags(&tags);
                    eff.applied_frame = self.frame_number;
                    target.borrow_mut().active_status_effects.push(eff);
                }
                EffectKind::REVIVE => {
                    let mut t = target.borrow_mut();
                    if t.current_health <= 0.0 {
                        let mh = t.get_max_health();
                        let hp = spec.value.max(spec.value_pct * mh);
                        t.current_health = hp.min(mh);
                        t.active_status_effects.retain(|e| !e.has_tag(StatusTag::Debuff));
                    }
                }
                EffectKind::GAIN_MANA => {
                    let mut t = target.borrow_mut();
                    let amp = 1.0 + t.get_mana_amp();
                    t.current_mana = (t.current_mana + spec.value * amp).min(t.base_stats.max_mana);
                }
                EffectKind::ENABLE_SPELL_CRIT => {
                    // Enables spell crit; if already enabled (another source),
                    // add the configured duplicate-source crit damage bonus.
                    let mut t = target.borrow_mut();
                    if t.spell_crit && spec.value > 0.0 {
                        let bonus_name = format!("{stack_name}:DUP_SPELL_CRIT_DMG");
                        if !t.active_status_effects.iter().any(|e| e.name == bonus_name && !e.is_expired()) {
                            let tags = source_tags(spec, &[], is_aura, source_tag);
                            let mut eff = StatusEffect::create_stat_buff(
                                &bonus_name, holder_id, holder_team, StatType::CRIT_DMG,
                                spec.value, StatusEffect::PERMANENT_DURATION, false, false,
                            )
                            .with_tags(&tags);
                            eff.stack_count = 1;
                            eff.applied_frame = self.frame_number;
                            t.active_status_effects.push(eff);
                        }
                    }
                    t.spell_crit = true;
                }
                EffectKind::EQUIP_RANDOM_ITEMS => unreachable!(),
            }
        }
    }

    pub fn set_combat_seed(&mut self, seed: Option<i32>) {
        self.combat_seed = seed;
        self.rng = DeterministicRandom::new(seed.unwrap_or(0));
    }

    pub fn get_pending_actions(&self) -> Vec<PlannedAction> {
        self.action_queue.clone()
    }

    /// Exact fork of a live engine (M2): cloned board/players/log/queue/RNG.
    /// Does not re-apply trait/item bonuses or reset health.
    pub fn fork(&self) -> CombatEngine {
        let mut unit_map: HashMap<usize, UnitRef> = HashMap::new();
        let mut item_map: HashMap<usize, crate::ItemRef> = HashMap::new();
        let p1c = Player::clone_with_maps(&self.player1, &mut unit_map, &mut item_map);
        let p2c = Player::clone_with_maps(&self.player2, &mut unit_map, &mut item_map);
        let mut player_map: HashMap<usize, PlayerRef> = HashMap::new();
        player_map.insert(Rc::as_ptr(&self.player1) as usize, p1c.clone());
        player_map.insert(Rc::as_ptr(&self.player2) as usize, p2c.clone());
        let board_c = self.board.borrow().clone_with_maps(&player_map, &mut unit_map, &mut item_map);

        let mut fork = CombatEngine {
            board: Rc::new(RefCell::new(board_c)),
            player1: p1c,
            player2: p2c,
            rng: self.rng.clone(),
            params: self.params.clone(),
            frame_number: self.frame_number,
            max_frames: self.max_frames,
            combat_log: Rc::new(RefCell::new(Vec::new())),
            action_timing: self.action_timing.clone(),
            action_queue: Vec::new(),
            combat_seed: self.combat_seed,
            trait_snapshots: self.trait_snapshots.clone(),
            item_cooldowns: self.item_cooldowns.clone(),
            item_counters: self.item_counters.clone(),
            item_once_used: self.item_once_used.clone(),
            item_periodic_next: self.item_periodic_next.clone(),
            item_event_cursor: self.item_event_cursor,
        };

        let remap = |u: &Option<UnitRef>| -> Option<UnitRef> {
            u.as_ref()
                .and_then(|x| unit_map.get(&(Rc::as_ptr(x) as usize)).cloned())
        };
        for ev in self.combat_log.borrow().iter() {
            fork.combat_log.borrow_mut().push(CombatEvent {
                frame_number: ev.frame_number,
                source: remap(&ev.source),
                target: remap(&ev.target),
                event_type: ev.event_type,
                spell_name: ev.spell_name.clone(),
                damage: ev.damage,
                raw_damage: ev.raw_damage,
                damage_mitigated: ev.damage_mitigated,
                crit_bool: ev.crit_bool,
                is_dot: ev.is_dot,
                dmg_type: ev.dmg_type,
                position: ev.position,
                description: ev.description.clone(),
                match_id: ev.match_id,
            });
        }
        for a in &self.action_queue {
            let Some(unit_c) = remap(&Some(a.unit.clone())) else { continue };
            fork.action_queue.push(PlannedAction {
                unit: unit_c.clone(),
                action_type: a.action_type,
                spell: unit_c.borrow().base_stats.spell.clone(),
                target: remap(&a.target),
                target_position: a.target_position,
                resolution_frame: a.resolution_frame,
                planned_frame: a.planned_frame,
                description: a.description.clone(),
                start_position: a.start_position,
                mana_spent: a.mana_spent,
            });
        }
        let log_weak = Rc::downgrade(&fork.combat_log);
        for u in units_of(&fork.player1).iter().chain(units_of(&fork.player2).iter()) {
            u.borrow_mut().combat_log = Some(log_weak.clone());
        }
        {
            let mut all_bench: Vec<UnitRef> = Vec::new();
            all_bench.extend(fork.player1.borrow().bench.values().flatten().cloned());
            all_bench.extend(fork.player2.borrow().bench.values().flatten().cloned());
            for u in all_bench {
                u.borrow_mut().combat_log = Some(log_weak.clone());
            }
        }
        fork
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Board, BoardKind};
    use crate::types::UnitType;

    #[test]
    fn moving_one_hex_keeps_in_range_target_and_clears_out_of_range_target() {
        use crate::player::Player;
        let gp = Rc::new(GameParams::default());
        let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
        let p1 = Player::new(1, Team::TEAM_1, gp.clone());
        let p2 = Player::new(2, Team::TEAM_2, gp.clone());
        let warrior = crate::unit::Unit::new(
            UnitType::new("WARRIOR"),
            crate::types::UnitRarity::COMMON,
            Team::TEAM_1,
            gp.clone(),
        );
        let archer = crate::unit::Unit::new(
            UnitType::new("ARCHER"),
            crate::types::UnitRarity::COMMON,
            Team::TEAM_2,
            gp.clone(),
        );
        let tank = crate::unit::Unit::new(
            UnitType::new("TANK"),
            crate::types::UnitRarity::COMMON,
            Team::TEAM_2,
            gp.clone(),
        );
        for (u, pos, owner) in [
            (&warrior, (3, 3), &p1),
            (&archer, (5, 3), &p2),
            (&tank, (4, 4), &p2),
        ] {
            owner.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
            board.borrow_mut().place_board_unit(u, pos);
        }
        board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
        board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
        let mut engine = CombatEngine::new(board, p1, p2, Some(3), None, Some(gp));
        // Lock onto the Archer; the Warrior must move one hex toward it.
        warrior.borrow_mut().current_target = Some(Rc::downgrade(&archer));
        engine.execute_delayed_frame();
        let move_plan = engine
            .action_queue
            .iter()
            .find(|a| a.unit.borrow().id == warrior.borrow().id && a.action_type == CombatAction::MOVE)
            .cloned()
            .expect("warrior should plan a move toward its locked target");
        assert_eq!(move_plan.target_position, Some((4, 3)));
        let resolution = move_plan.resolution_frame;
        while engine.frame_number < resolution {
            engine.execute_delayed_frame();
        }
        assert_eq!(warrior.borrow().position, Some((4, 3)));
        // The Archer is still in range after the move, so the cached target is
        // retained instead of re-running the equal-distance Tank tiebreak.
        let target = warrior.borrow().current_target().expect("warrior should have a target");
        assert!(
            Rc::ptr_eq(&target, &archer),
            "in-range target should be kept after moving one hex, got {:?}",
            target.borrow().unit_type
        );

        // If the current target is out of range after the move, the cached
        // target is cleared for re-evaluation.
        let gp2 = Rc::new(GameParams::default());
        let board2 = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp2.board_size)));
        let q1 = Player::new(1, Team::TEAM_1, gp2.clone());
        let q2 = Player::new(2, Team::TEAM_2, gp2.clone());
        let mover = crate::unit::Unit::new(
            UnitType::new("WARRIOR"),
            crate::types::UnitRarity::COMMON,
            Team::TEAM_1,
            gp2.clone(),
        );
        let far = crate::unit::Unit::new(
            UnitType::new("TANK"),
            crate::types::UnitRarity::COMMON,
            Team::TEAM_2,
            gp2.clone(),
        );
        for (u, pos, owner) in [(&mover, (3, 3), &q1), (&far, (6, 7), &q2)] {
            owner.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
            board2.borrow_mut().place_board_unit(u, pos);
        }
        board2.borrow_mut().players.insert(Team::TEAM_1, q1.clone());
        board2.borrow_mut().players.insert(Team::TEAM_2, q2.clone());
        let mut engine2 = CombatEngine::new(board2, q1, q2, Some(3), None, Some(gp2));
        mover.borrow_mut().current_target = Some(Rc::downgrade(&far));
        let mut move_action = PlannedAction::new(mover.clone(), CombatAction::MOVE);
        move_action.target_position = Some((4, 3));
        engine2.execute_moves(&[move_action]);
        assert_eq!(mover.borrow().position, Some((4, 3)));
        assert!(mover.borrow().current_target().is_none());
    }

    #[test]
    fn unit_waits_only_when_no_enemy_range_path_exists() {
        use crate::player::Player;
        use crate::types::UnitRarity;
        let mut gp = GameParams::default();
        gp.unit_level_up = false;
        let gp = Rc::new(gp);
        let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
        let p1 = Player::new(1, Team::TEAM_1, gp.clone());
        let p2 = Player::new(2, Team::TEAM_2, gp.clone());
        p1.borrow_mut().max_units_on_board = 99;
        p2.borrow_mut().max_units_on_board = 99;
        board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
        board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
        let attacker = crate::unit::Unit::new(
            UnitType::new("WARRIOR"),
            UnitRarity::COMMON,
            Team::TEAM_1,
            gp.clone(),
        );
        let enemy = crate::unit::Unit::new(
            UnitType::new("TANK"),
            UnitRarity::COMMON,
            Team::TEAM_2,
            gp.clone(),
        );
        assert!(board.borrow_mut().place_board_unit(&attacker, (3, 3)));
        assert!(board.borrow_mut().place_board_unit(&enemy, (6, 7)));
        let neighbors = board.borrow().adjacent_positions((3, 3));
        let mut blocker_positions = Vec::new();
        for pos in neighbors {
            let blocker = crate::unit::Unit::new(
                UnitType::new("WARRIOR"),
                UnitRarity::COMMON,
                Team::TEAM_1,
                gp.clone(),
            );
            assert!(board.borrow_mut().place_board_unit(&blocker, pos));
            blocker_positions.push(pos);
        }
        let mut engine = CombatEngine::new(board.clone(), p1, p2, Some(3), None, Some(gp));
        let all_units = vec![attacker.clone(), enemy.clone()];
        let blocked = engine
            .plan_unit_action(&attacker, &all_units)
            .expect("plan result");
        assert_eq!(
            blocked.action_type,
            CombatAction::WAIT,
            "surrounded unit with no path to any enemy range should WAIT"
        );
        // Opening one adjacent cell restores a path, so the unit must MOVE.
        board.borrow_mut().remove_unit_from_cell(blocker_positions[0]);
        let unblocked = engine
            .plan_unit_action(&attacker, &all_units)
            .expect("plan result");
        assert_eq!(
            unblocked.action_type,
            CombatAction::MOVE,
            "unit should move once a path to enemy range exists"
        );
    }

    #[test]
    fn higher_priority_enemy_move_only_forces_wait_when_destination_is_in_range() {
        use crate::player::Player;
        use crate::types::UnitRarity;
        let mut gp = GameParams::default();
        gp.unit_level_up = false;
        let gp = Rc::new(gp);
        let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
        let p1 = Player::new(1, Team::TEAM_1, gp.clone());
        let p2 = Player::new(2, Team::TEAM_2, gp.clone());
        board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
        board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
        let tank = crate::unit::Unit::new(
            UnitType::new("TANK"),
            UnitRarity::COMMON,
            Team::TEAM_1,
            gp.clone(),
        );
        let mover = crate::unit::Unit::new(
            UnitType::new("WARRIOR"),
            UnitRarity::COMMON,
            Team::TEAM_2,
            gp.clone(),
        );
        assert!(board.borrow_mut().place_board_unit(&tank, (3, 3)));
        assert!(board.borrow_mut().place_board_unit(&mover, (0, 7)));
        let mut engine = CombatEngine::new(board, p1, p2, Some(3), None, Some(gp.clone()));
        let all_units = vec![tank.clone(), mover.clone()];

        // Higher-priority enemy MOVE lands far outside Tank range: Tank still
        // plans its own move/reroute.
        engine.action_queue.clear();
        let mut far_move = PlannedAction::new(mover.clone(), CombatAction::MOVE);
        far_move.target_position = Some((0, 0));
        far_move.resolution_frame = 99;
        engine.action_queue.push(far_move);
        let action = engine
            .plan_unit_action(&tank, &all_units)
            .expect("plan result");
        assert_eq!(action.action_type, CombatAction::MOVE);

        // The same higher-priority enemy moving adjacent (into Tank range)
        // makes the Tank hold position instead.
        engine.action_queue.clear();
        let mut incoming = PlannedAction::new(mover.clone(), CombatAction::MOVE);
        incoming.target_position = Some((3, 4));
        incoming.resolution_frame = 99;
        engine.action_queue.push(incoming);
        let action = engine
            .plan_unit_action(&tank, &all_units)
            .expect("plan result");
        assert_eq!(action.action_type, CombatAction::WAIT);

        // But if an enemy is already in range, the Tank must attack it instead
        // of looking at higher-priority enemies moving into range.
        let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
        let q1 = Player::new(1, Team::TEAM_1, gp.clone());
        let q2 = Player::new(2, Team::TEAM_2, gp.clone());
        board.borrow_mut().players.insert(Team::TEAM_1, q1.clone());
        board.borrow_mut().players.insert(Team::TEAM_2, q2.clone());
        let tank2 = crate::unit::Unit::new(
            UnitType::new("TANK"),
            UnitRarity::COMMON,
            Team::TEAM_1,
            gp.clone(),
        );
        let near_enemy = crate::unit::Unit::new(
            UnitType::new("ARCHER"),
            UnitRarity::COMMON,
            Team::TEAM_2,
            gp.clone(),
        );
        let incoming_mover = crate::unit::Unit::new(
            UnitType::new("WARRIOR"),
            UnitRarity::COMMON,
            Team::TEAM_2,
            gp.clone(),
        );
        assert!(board.borrow_mut().place_board_unit(&tank2, (3, 3)));
        assert!(board.borrow_mut().place_board_unit(&near_enemy, (3, 4)));
        assert!(board.borrow_mut().place_board_unit(&incoming_mover, (0, 7)));
        let mut engine2 = CombatEngine::new(board, q1, q2, Some(3), None, Some(gp));
        let all_units2 = vec![tank2.clone(), near_enemy.clone(), incoming_mover.clone()];
        let mut incoming = PlannedAction::new(incoming_mover.clone(), CombatAction::MOVE);
        incoming.target_position = Some((2, 3));
        incoming.resolution_frame = 99;
        engine2.action_queue.push(incoming);
        let action = engine2
            .plan_unit_action(&tank2, &all_units2)
            .expect("plan result");
        assert_eq!(action.action_type, CombatAction::ATTACK);
        assert!(Rc::ptr_eq(action.target.as_ref().unwrap(), &near_enemy));
    }

    #[test]
    fn untargetable_triggers_retarget_and_cancels_queued_attacks() {
        let gp = Rc::new(GameParams::default());
        let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
        let p1 = Player::new(1, Team::TEAM_1, gp.clone());
        let p2 = Player::new(2, Team::TEAM_2, gp.clone());
        let maker = |ty: UnitType, team: Team, pos: Pos| {
            let u = crate::unit::Unit::new(ty, crate::types::UnitRarity::COMMON, team, gp.clone());
            u.borrow_mut().position = Some(pos);
            u
        };
        let holder = maker(UnitType::new("WARRIOR"), Team::TEAM_1, (3, 3));
        let ally = maker(UnitType::new("ARCHER"), Team::TEAM_1, (3, 4));
        let attacker = maker(UnitType::new("WARRIOR"), Team::TEAM_2, (3, 5));
        for (u, owner, pos) in [
            (holder.clone(), &p1, (3, 3)),
            (ally.clone(), &p1, (3, 4)),
            (attacker.clone(), &p2, (3, 5)),
        ] {
            owner.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
            board.borrow_mut().place_board_unit(&u, pos);
        }
        board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
        board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
        let mut engine = CombatEngine::new(board, p1, p2, Some(1), None, Some(gp));
        attacker.borrow_mut().current_target = Some(Rc::downgrade(&holder));
        let mut queued = PlannedAction::new(attacker.clone(), CombatAction::ATTACK);
        queued.target = Some(holder.clone());
        queued.resolution_frame = 10;
        engine.action_queue.push(queued);

        engine.retarget_from_untargetable(&holder);

        assert!(engine.action_queue.is_empty(), "queued attack on untargetable target cancelled");
        let new_target = attacker.borrow().current_target().expect("retargeted");
        assert!(Rc::ptr_eq(&new_target, &ally), "attacker should retarget to the ally");
    }

    #[test]
    fn simulate_combat_max_matches_manual_delayed_frames() {
        use crate::types::UnitRarity;
        fn make_engine(gp: Rc<GameParams>) -> CombatEngine {
            let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
            let p1 = Player::new(1, Team::TEAM_1, gp.clone());
            let p2 = Player::new(2, Team::TEAM_2, gp.clone());
            board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
            board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
            for (ut, team, pos) in [
                (UnitType::new("WARRIOR"), Team::TEAM_1, (3, 3)),
                (UnitType::new("ARCHER"), Team::TEAM_1, (2, 2)),
                (UnitType::new("WARRIOR"), Team::TEAM_2, (3, 4)),
                (UnitType::new("TANK"), Team::TEAM_2, (4, 4)),
            ] {
                let u = crate::unit::Unit::new(ut, UnitRarity::COMMON, team, gp.clone());
                // Let place_board_unit register the unit in the player's
                // units_on_board map and set its position; pre-inserting the
                // same position would make add_unit_to_board reject the cell.
                assert!(
                    board.borrow_mut().place_board_unit(&u, pos),
                    "unit should be placed at {pos:?}"
                );
            }
            CombatEngine::new(board, p1, p2, Some(11), None, Some(gp))
        }
        let gp = Rc::new(GameParams::default());
        let mut simulated = make_engine(gp.clone());
        let winner = simulated.simulate_combat_max(2000);
        let mut manual = make_engine(gp);
        while !manual.is_over() {
            manual.execute_delayed_frame();
        }
        assert_eq!(simulated.frame_number, manual.frame_number);
        assert!(simulated.frame_number > 0, "combat should advance frames");
        // `simulate_combat_max` also records the frame-0 START_EVENT, while
        // the manual `execute_delayed_frame` loop does not.
        assert_eq!(
            simulated.combat_log.borrow().len(),
            manual.combat_log.borrow().len() + 1
        );
        let h1: f64 = units_of(&manual.player1)
            .iter()
            .filter(|u| u.borrow().is_alive())
            .map(|u| u.borrow().current_health)
            .sum();
        let h2: f64 = units_of(&manual.player2)
            .iter()
            .filter(|u| u.borrow().is_alive())
            .map(|u| u.borrow().current_health)
            .sum();
        let p1_alive = manual.team_has_alive_units(&manual.player1);
        let p2_alive = manual.team_has_alive_units(&manual.player2);
        let manual_winner = if !p1_alive && !p2_alive {
            0
        } else if !p1_alive {
            2
        } else if !p2_alive {
            1
        } else if h1 > h2 {
            1
        } else if h2 > h1 {
            2
        } else {
            0
        };
        assert_eq!(winner, manual_winner);
    }
}
