use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::params::GameParams;
use crate::player::Player;
use crate::rng::DeterministicRandom;
use crate::SpellRef;
use crate::status::{Damage, StatusEffect};
use crate::traits::{self, TraitSummary};
use crate::types::{CombatAction, CombatEventType, DamageType, Team};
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
        }
    }
}

#[derive(Clone, Debug)]
pub struct ActionTiming {
    pub attack_delay: f64,
    pub move_delay: f64,
    pub spell_delay: f64,
    pub wait_delay: f64,
}

impl Default for ActionTiming {
    fn default() -> Self {
        Self { attack_delay: 10.0, move_delay: 4.0, spell_delay: 10.0, wait_delay: 2.0 }
    }
}

impl ActionTiming {
    pub fn get_delay(&self, action: CombatAction) -> f64 {
        match action {
            CombatAction::ATTACK => self.attack_delay,
            CombatAction::MOVE => self.move_delay,
            CombatAction::CAST_SPELL => self.spell_delay,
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
        let max_frames = game_params.as_ref().map(|g| g.max_combat_frames).unwrap_or(2000);
        let timing = action_timing.unwrap_or_else(|| match &game_params {
            Some(g) => ActionTiming {
                attack_delay: g.attack_delay,
                move_delay: g.move_delay,
                spell_delay: g.combat_spell_delay,
                wait_delay: g.wait_delay,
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
        };
        engine.set_teams();
        engine.apply_trait_bonuses();
        engine.apply_item_bonuses();
        engine.snapshot_traits();
        engine.reset_unit_health();
        engine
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

    fn apply_item_bonuses(&mut self) {
        let mut all = units_of(&self.player1);
        all.extend(units_of(&self.player2));
        for u in all {
            let items: Vec<crate::ItemRef> = u.borrow().equipped_items.clone();
            if items.is_empty() {
                continue;
            }
            let (uid, uteam) = {
                let b = u.borrow();
                (b.id, b.team)
            };
            let mut effects = Vec::new();
            for item in &items {
                let def = item.borrow().get_definition(self.params.as_deref());
                for bonus in &def.bonuses {
                    effects.push(StatusEffect::create_stat_buff(
                        &def.name,
                        uid,
                        uteam,
                        bonus.stat,
                        bonus.value,
                        i32::MAX,
                        bonus.is_multiplicative,
                        false,
                    ));
                }
            }
            u.borrow_mut().active_status_effects.extend(effects);
        }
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
        self.action_queue.clear();
        self.frame_number = 0;
        if let Some(seed) = self.combat_seed {
            let mut ev = CombatEvent::new(0, CombatEventType::START_EVENT);
            ev.description = format!(
                "Combat started with seed: {}, ActionTiming: {}",
                seed,
                self.action_timing.get_delay(CombatAction::ATTACK)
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
            self.execute_delayed_frame();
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

    pub fn execute_delayed_frame(&mut self) {
        self.frame_number += 1;
        let height = self.board.borrow().height;
        let mut all_units = self.all_alive_units();
        all_units.sort_by_key(|u| {
            u.borrow()
                .position
                .map(|p| p.0 * height + p.1)
                .unwrap_or(i32::MAX)
        });
        self.execute_queued_actions();
        self.tick_status_effects(&all_units);
        self.plan_actions(&all_units);
        self.cleanup_dead_units(&mut all_units);
    }

    fn execute_queued_actions(&mut self) {
        let frame = self.frame_number;
        let due: Vec<PlannedAction> = self
            .action_queue
            .iter()
            .filter(|a| a.resolution_frame <= frame)
            .cloned()
            .collect();
        self.action_queue.retain(|a| a.resolution_frame > frame);
        if due.is_empty() {
            return;
        }
        let attacks: Vec<PlannedAction> = due.iter().filter(|a| a.action_type == CombatAction::ATTACK).cloned().collect();
        let spells: Vec<PlannedAction> = due.iter().filter(|a| a.action_type == CombatAction::CAST_SPELL).cloned().collect();
        let moves: Vec<PlannedAction> = due.iter().filter(|a| a.action_type == CombatAction::MOVE).cloned().collect();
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
        let tick_interval = self.params.as_ref().map(|g| g.mana_regen_tick_interval).unwrap_or(10);
        if tick_interval > 0 && self.frame_number % tick_interval == 0 {
            for u in all_units {
                let (regen, locked, max_mana, cur) = {
                    let b = u.borrow();
                    (b.get_mana_regen(), b.is_mana_locked(), b.base_stats.max_mana, b.current_mana)
                };
                if regen > 0.0 && !locked {
                    u.borrow_mut().current_mana = (cur + regen).min(max_mana);
                }
            }
        }
    }

    fn plan_actions(&mut self, all_units: &[UnitRef]) {
        let mut conflicts: std::collections::BTreeMap<Pos, Vec<PlannedAction>> = Default::default();
        for unit in all_units {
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
                    let (overflow, speed) = {
                        let b = unit.borrow();
                        (b.basic_attack_overflow, b.get_attack_speed())
                    };
                    let initiative_needed = delay - overflow;
                    let frames_to_wait = initiative_needed / speed;
                    let rounded = frames_to_wait.ceil() as i32;
                    unit.borrow_mut().basic_attack_overflow = rounded as f64 * speed - initiative_needed;
                    action.resolution_frame = self.frame_number + rounded;
                }
                CombatAction::CAST_SPELL => {
                    let sd = unit
                        .borrow()
                        .base_stats
                        .spell
                        .as_ref()
                        .map(|s| s.borrow().spell_delay)
                        .unwrap_or(0);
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
                    conflicts.entry(tp).or_default().push(action);
                    continue;
                }
            }
            self.action_queue.push(action);
        }

        for (pos, actions) in conflicts {
            if actions.len() > 1 {
                let chosen_idx = self.rng.next_int(actions.len() as i32) as usize;
                let chosen = actions[chosen_idx].clone();
                if let Some(tp) = chosen.target_position {
                    let _ = self.board.borrow_mut().set_planned(tp, &chosen.unit);
                    chosen.unit.borrow_mut().planned_position = Some(tp);
                }
                self.action_queue.push(chosen.clone());
                for (i, a) in actions.iter().enumerate() {
                    if i == chosen_idx {
                        continue;
                    }
                    let mut wait = a.clone();
                    wait.action_type = CombatAction::WAIT;
                    wait.resolution_frame = self.frame_number + self.action_timing.get_delay(CombatAction::MOVE) as i32;
                    self.action_queue.push(wait);
                    let mut ev = CombatEvent::new(self.frame_number, CombatEventType::CONFLICT_RESOLVED);
                    ev.source = Some(a.unit.clone());
                    ev.description = format!(
                        "Movement plan conflict at {pos:?}: {:?} was set to WAIT.",
                        a.unit.borrow().unit_type
                    );
                    self.log_event(ev);
                }
                let mut ev = CombatEvent::new(self.frame_number, CombatEventType::CONFLICT_RESOLVED);
                ev.source = Some(chosen.unit.clone());
                ev.position = Some(pos);
                ev.description = format!(
                    "Movement plan conflict at {pos:?}: {:?} was randomly chosen to be resolved.",
                    chosen.unit.borrow().unit_type
                );
                self.log_event(ev);
            } else {
                let a = actions[0].clone();
                if let Some(tp) = a.target_position {
                    let _ = self.board.borrow_mut().set_planned(tp, &a.unit);
                    a.unit.borrow_mut().planned_position = Some(tp);
                }
                self.action_queue.push(a);
            }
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
                b.is_alive() && b.team != uteam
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
                    return Some(pa);
                }
            }
        }

        let target = self.find_target(unit, &enemies)?;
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
                    return Some(pa);
                }
            }
        }

        let (urange, roffset) = {
            let b = unit.borrow();
            (b.base_stats.range, self.board.borrow().range_offset)
        };
        if distance <= urange + roffset * urange {
            let mut pa = PlannedAction::new(unit.clone(), CombatAction::ATTACK);
            pa.target = Some(target);
            Some(pa)
        } else {
            let target_pos = self.plan_movement(unit, &target);
            if target_pos == upos {
                Some(PlannedAction::new(unit.clone(), CombatAction::WAIT))
            } else {
                let mut pa = PlannedAction::new(unit.clone(), CombatAction::MOVE);
                pa.target_position = target_pos;
                Some(pa)
            }
        }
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

        let mut sorted: Vec<UnitRef> = enemies.to_vec();
        {
            let board = self.board.borrow();
            sorted.sort_by(|a, b| {
                let pa = a.borrow().position.unwrap();
                let pb = b.borrow().position.unwrap();
                board.l2_distance(upos, pa).partial_cmp(&board.l2_distance(upos, pb)).unwrap()
            });
        }
        let mut closest: Option<UnitRef> = None;
        let mut min_distance = f64::INFINITY;
        let mut best_count = 1i32;
        let consider = |enemy: &UnitRef,
                            closest: &mut Option<UnitRef>,
                            min_distance: &mut f64,
                            best_count: &mut i32,
                            rng: &mut DeterministicRandom,
                            board: &crate::board::Board| {
            let Some(ep) = enemy.borrow().position else { return };
            let distance = board.pathfind_distance_to_range(upos, ep, eff_range);
            if distance.is_infinite() {
                return;
            }
            if distance < *min_distance {
                *min_distance = distance;
                *closest = Some(enemy.clone());
                *best_count = 1;
            } else if (distance - *min_distance).abs() < 1e-9 {
                if let Some(c) = closest.clone() {
                    let l2cur = board.l2_distance(upos, c.borrow().position.unwrap());
                    let l2new = board.l2_distance(upos, ep);
                    if (l2new - l2cur).abs() < 1e-9 {
                        if rng.next_double() < 1.0 / *best_count as f64 {
                            *closest = Some(enemy.clone());
                        }
                        *best_count += 1;
                    } else if l2new <= l2cur {
                        *closest = Some(enemy.clone());
                    }
                }
            }
        };
        {
            let board = self.board.borrow();
            for enemy in sorted.iter().take(3) {
                consider(enemy, &mut closest, &mut min_distance, &mut best_count, &mut self.rng, &board);
            }
            if closest.is_none() {
                for enemy in sorted.iter().skip(3) {
                    consider(enemy, &mut closest, &mut min_distance, &mut best_count, &mut self.rng, &board);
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
                ..Damage::new(premitigated, self.frame_number)
            };
            crate::unit::Unit::take_damage(&target, dmg, Some(&action.unit), "BasicAttack");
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
                (b.base_stats.crit_rate, b.base_stats.crit_dmg, b.spell_crit)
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
        for unit in all_units.clone() {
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
                    self.action_queue.retain(|a| !Rc::ptr_eq(&a.unit, &unit));
                }
            }
        }
        all_units.retain(|u| u.borrow().is_alive());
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
