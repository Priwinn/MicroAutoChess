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
use crate::types::{CombatAction, CombatEventType, DamageOrigin, DamageType, StatType, StatusTag, Team};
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
    pub origin: DamageOrigin,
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
            origin: DamageOrigin::Other,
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

/// Combat-to-match meta events emitted by spells/passives during combat and
/// applied back onto real `Player` state by `PvPGameManager::record_combat_result`.
#[derive(Clone, Debug, PartialEq)]
pub enum CombatMetaEvent {
    GrantGold { team: Team, amount: i32 },
    GrantPlayerHp { team: Team, amount: i32 },
    GrantXp { team: Team, amount: i32 },
    GrantRandomComponent { team: Team, count: i32 },
    GrantItem {
        team: Team,
        item_type: crate::items::ItemType,
        every_n_rounds: i32,
    },
    GrantRandomInactiveEmblem { team: Team, count: i32 },
    IncrementUnitStack {
        team: Team,
        source_unit_type: crate::types::UnitType,
        target_unit_type: Option<crate::types::UnitType>,
        origin_unit_id: Option<i32>,
        key: String,
        delta: f64,
    },
    SpawnBenchUnit {
        team: Team,
        unit_type: Option<crate::types::UnitType>,
        trait_key: Option<String>,
        count: i32,
    },
    IncrementPlayerCounter {
        team: Team,
        key: String,
        delta: f64,
        threshold: f64,
        on_threshold_trait_copy: Option<String>,
    },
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
    /// Tracks `(holder_id, listener_key, fx_idx, target_id)` for `oncePerTarget` listeners.
    item_target_once_used: std::collections::HashSet<(i32, String, usize, i32)>,
    /// Tracks team-shared trigger counts keyed by `(team, team_limit_key)`.
    team_trigger_counts: HashMap<(Team, String), i32>,
    /// Tracks `(team, listener_key, fx_idx, target_id)` for `teamOncePerTarget` listeners.
    team_target_once_used: std::collections::HashSet<(Team, String, usize, i32)>,
    /// Cumulative damage dealt this combat by team, by `(team, unit_type)`, and by `(team, trait_key)`.
    pub team_total_damage_dealt: HashMap<Team, f64>,
    pub team_unit_damage_dealt: HashMap<(Team, crate::types::UnitType), f64>,
    /// Snapshot of the strongest non-summon unit ID per `(team, unit_type)` at combat start.
    strongest_unit_ids: HashMap<(Team, crate::types::UnitType), i32>,
    /// Cumulative damage dealt this combat by the strongest copy of each `(team, unit_type)`.
    pub team_strongest_unit_damage_dealt: HashMap<(Team, crate::types::UnitType), f64>,
    pub team_trait_damage_dealt: HashMap<(Team, String), f64>,
    /// Cumulative enemy-seconds spent carrying a named mark, credited to the opposing team.
    pub team_mark_secs: HashMap<(Team, String), f64>,
    /// Cumulative spell casts this combat by `(team, trait_key)` for units holding that active trait.
    pub team_trait_casts: HashMap<(Team, String), i32>,
    /// Cumulative kills this combat credited to `(team, trait_key)` while that trait is active on the killer's team.
    pub team_trait_kills: HashMap<(Team, String), i32>,
    item_periodic_next: HashMap<(i32, i32, i32), i32>,
    item_event_cursor: usize,
    /// Temporary combat-only summoned units / placeables (placed on `board.cells`,
    /// never inserted into `player.units_on_board`).
    pub summons: Vec<UnitRef>,
    /// Combat-to-match meta events (gold, HP, XP, components, persistent stacks).
    pub meta_events: Vec<CombatMetaEvent>,
    /// Snapshot of each team's owning player gold & shop-reroll flag at combat start.
    pub team_player_gold: HashMap<Team, i32>,
    pub team_player_level: HashMap<Team, i32>,
    pub team_rerolled_this_round: HashMap<Team, bool>,
    /// True for player-vs-player combats (false for PvE monster rounds).
    pub is_pvp_combat: bool,
    /// Guard so `CauseKind::COMBAT_WON` fires at most once per combat.
    combat_won_fired: bool,
}

/// Context for one cause/effect trigger.
#[derive(Default)]
struct ItemEffectCtx {
    target: Option<UnitRef>,
    damage: f64,
    mana_spent: f64,
    trigger_count: i32,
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

fn cause_below_matches(cur_hp: f64, max_hp: f64, fx: &ItemSpecialEffect) -> bool {
    if fx.cause.min_max_health > 0.0 && max_hp < fx.cause.min_max_health {
        return false;
    }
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
    if let Some(above) = &fx.cause.above {
        if above.stat != StatType::HEALTH {
            return false;
        }
        if max_hp > 0.0 && cur_hp <= max_hp * above.pct {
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
            .map(|g| g.seconds_to_frames(g.max_combat_secs).max(1))
            .unwrap_or(2000);
        let timing = action_timing.unwrap_or_else(|| match &game_params {
            Some(g) => ActionTiming {
                wait_delay: seconds_to_frames_at_fps(g.wait_delay_secs, g.engine_fps) as f64,
            },
            None => ActionTiming::default(),
        });
        let p1_gold = p1.borrow().gold;
        let p2_gold = p2.borrow().gold;
        let p1_level = p1.borrow().level.max(1);
        let p2_level = p2.borrow().level.max(1);
        let p1_rerolled = p1.borrow().rerolls_this_turn > 0;
        let p2_rerolled = p2.borrow().rerolls_this_turn > 0;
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
            item_target_once_used: std::collections::HashSet::new(),
            team_trigger_counts: HashMap::new(),
            team_target_once_used: std::collections::HashSet::new(),
            team_total_damage_dealt: HashMap::new(),
            team_unit_damage_dealt: HashMap::new(),
            strongest_unit_ids: HashMap::new(),
            team_strongest_unit_damage_dealt: HashMap::new(),
            team_trait_damage_dealt: HashMap::new(),
            team_mark_secs: HashMap::new(),
            team_trait_casts: HashMap::new(),
            team_trait_kills: HashMap::new(),
            item_periodic_next: HashMap::new(),
            item_event_cursor: 0,
            summons: Vec::new(),
            meta_events: Vec::new(),
            team_player_gold: HashMap::from([(Team::TEAM_1, p1_gold), (Team::TEAM_2, p2_gold)]),
            team_player_level: HashMap::from([(Team::TEAM_1, p1_level), (Team::TEAM_2, p2_level)]),
            team_rerolled_this_round: HashMap::from([(Team::TEAM_1, p1_rerolled), (Team::TEAM_2, p2_rerolled)]),
            is_pvp_combat: true,
            combat_won_fired: false,
        };
        engine.set_teams();
        engine.snapshot_strongest_units();
        engine.apply_trait_bonuses();
        traits::apply_mixer_bonuses(&engine.player1);
        traits::apply_mixer_bonuses(&engine.player2);
        engine.apply_unit_passives();
        engine.apply_persistent_stat_stacks();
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
                    &ItemEffectCtx::default(),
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

    fn snapshot_strongest_units(&mut self) {
        self.strongest_unit_ids.clear();
        for (p, team) in [(&self.player1, Team::TEAM_1), (&self.player2, Team::TEAM_2)] {
            let team_units = units_of(p);
            let mut seen_types = std::collections::BTreeSet::new();
            for u in &team_units {
                let b = u.borrow();
                if !b.is_summon && !b.is_placeable_token() {
                    seen_types.insert(b.unit_type);
                }
            }
            for ut in seen_types {
                if let Some(strongest) = crate::unit::strongest_unit_of_type(&team_units, ut) {
                    self.strongest_unit_ids
                        .insert((team, ut), strongest.borrow().id);
                }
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

    fn install_unit_passives(&self, u: &UnitRef) {
        let gp = self
            .params
            .clone()
            .unwrap_or_else(crate::params::default_params);
        let (ut, id, team, spell_passives, spell_name) = {
            let b = u.borrow();
            let (sp_passives, sp_name) = match &b.base_stats.spell {
                Some(s) => {
                    let sb = s.borrow();
                    (sb.definition.passives.clone(), sb.name.clone())
                }
                None => (Vec::new(), String::new()),
            };
            (b.unit_type, b.id, b.team, sp_passives, sp_name)
        };
        if let Some(def) = gp.units.get(&ut) {
            for (fx_idx, fx) in def.special_effects.iter().enumerate() {
                let listener_name = format!("Unit:{}:passive:{}", ut.as_str(), fx_idx);
                let source_label = format!("Unit:{}", ut.as_str());
                let listener = StatusEffect::create_cause_effects(
                    &listener_name,
                    id,
                    team,
                    source_label,
                    StatusTag::Unit,
                    fx_idx as i32,
                    vec![fx.clone()],
                    0,
                );
                crate::unit::Unit::upsert_cause_effect(u, listener, self.frame_number);
            }
        }
        for (fx_idx, fx) in spell_passives.into_iter().enumerate() {
            let listener_name = format!("Spell:{}:passive:{}", spell_name, fx_idx);
            let source_label = format!("Spell:{}", spell_name);
            let listener = StatusEffect::create_cause_effects(
                &listener_name,
                id,
                team,
                source_label,
                StatusTag::Spell,
                fx_idx as i32,
                vec![fx],
                0,
            );
            crate::unit::Unit::upsert_cause_effect(u, listener, self.frame_number);
        }
        // Install tag-linked passive effects (e.g. Record Contract) from persistent unit tags.
        let ptags: Vec<String> = u.borrow().persistent_tags.iter().cloned().collect();
        if !ptags.is_empty() {
            let mut ordered_items: Vec<_> = gp.item_definitions.iter().collect();
            ordered_items.sort_by_key(|(k, _)| **k);
            for (itype, idef) in ordered_items {
                if idef.consume_grant_effects.is_empty() {
                    continue;
                }
                let Some(ref gtag) = idef.consume_grant_tag else { continue };
                if !ptags.iter().any(|t| t == gtag) {
                    continue;
                }
                for (fx_idx, fx) in idef.consume_grant_effects.iter().enumerate() {
                    let listener_name = format!("Tag:{}:{}:{}", itype.as_str(), gtag, fx_idx);
                    let listener = StatusEffect::create_cause_effects(
                        &listener_name,
                        id,
                        team,
                        format!("Tag:{}", gtag),
                        StatusTag::Item,
                        fx_idx as i32,
                        vec![fx.clone()],
                        0,
                    );
                    crate::unit::Unit::upsert_cause_effect(u, listener, self.frame_number);
                }
            }
        }
    }

    /// Install configured inherent unit passive cause/effect listeners
    /// (`units.<TYPE>.specialEffects`) before combat-start dispatch runs.
    fn apply_unit_passives(&self) {
        let (p1_flags, p1_counters, p1_overlays) = {
            let p = self.player1.borrow();
            (p.flags.clone(), p.trait_counters.clone(), p.hex_overlays.clone())
        };
        let (p2_flags, p2_counters, p2_overlays) = {
            let p = self.player2.borrow();
            (p.flags.clone(), p.trait_counters.clone(), p.hex_overlays.clone())
        };
        let init_unit = |u: &UnitRef,
                         flags: &std::collections::BTreeSet<String>,
                         counters: &std::collections::BTreeMap<String, f64>,
                         overlays: &std::collections::BTreeMap<Pos, String>| {
            let is_tok = {
                let mut ub = u.borrow_mut();
                ub.active_player_flags = flags.clone();
                ub.active_player_counters = counters.clone();
                let start_pos = ub.initial_position.or(ub.position);
                ub.active_hex_tag = start_pos.and_then(|pos| overlays.get(&pos).cloned());
                ub.is_placeable_token()
            };
            if is_tok {
                let (uid, uteam) = {
                    let ub = u.borrow();
                    (ub.id, ub.team)
                };
                let eff = StatusEffect::create_stat_buff(
                    "Token:untargetable",
                    uid,
                    uteam,
                    StatType::HEALTH,
                    0.0,
                    StatusEffect::PERMANENT_DURATION,
                    false,
                    false,
                )
                .with_tags(&[StatusTag::Untargetable, StatusTag::Invulnerable]);
                u.borrow_mut().active_status_effects.push(eff);
            }
            self.install_unit_passives(u);
        };
        for u in units_of(&self.player1) {
            init_unit(&u, &p1_flags, &p1_counters, &p1_overlays);
        }
        for u in units_of(&self.player2) {
            init_unit(&u, &p2_flags, &p2_counters, &p2_overlays);
        }
    }

    fn all_combat_units(&self) -> Vec<UnitRef> {
        let mut v = units_of(&self.player1);
        v.extend(units_of(&self.player2));
        v.extend(self.summons.iter().cloned());
        v
    }

    /// Switch a unit into a named alternate combat form (or back to base form
    /// when `form_key` is `None`, empty, or `"base"`).
    pub fn switch_unit_form(&mut self, unit: &UnitRef, form_key: Option<String>) {
        if !unit.borrow().is_alive() {
            return;
        }
        let target_key = form_key.and_then(|k| {
            let trimmed = k.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("base") {
                None
            } else {
                Some(trimmed.to_string())
            }
        });
        let gp = self
            .params
            .clone()
            .unwrap_or_else(crate::params::default_params);
        let (ut, id, team, level, old_max_hp) = {
            let b = unit.borrow();
            (b.unit_type, b.id, b.team, b.level, b.get_max_health())
        };
        let Some(entry) = gp.units.get(&ut) else { return };
        let form_cfg = target_key
            .as_deref()
            .and_then(|fk| entry.forms.get(fk).cloned());
        let new_spell_name = form_cfg
            .as_ref()
            .and_then(|f| f.spell_name.clone())
            .unwrap_or_else(|| entry.base_stats.spell_name.clone());
        let new_range = form_cfg
            .as_ref()
            .and_then(|f| f.range)
            .unwrap_or(entry.base_stats.range);
        let new_max_mana = (entry.base_stats.max_mana
            + form_cfg.as_ref().map(|f| f.max_mana_bonus).unwrap_or(0.0))
        .max(0.0);
        let new_spell = crate::spells::create_spell(&new_spell_name, Some(&gp));
        if let Some(ref s) = new_spell {
            s.borrow_mut().update_level(level);
        }
        {
            let mut ub = unit.borrow_mut();
            ub.active_status_effects.retain(|e| {
                !(e.name.starts_with("Form:bonus:") || e.name.starts_with("Form:passive:"))
            });
            ub.active_form = if form_cfg.is_some() { target_key.clone() } else { None };
            ub.base_stats.range = new_range;
            ub.base_stats.max_mana = new_max_mana;
            if new_max_mana > 0.0 && ub.current_mana > new_max_mana {
                ub.current_mana = new_max_mana;
            }
            if new_spell.is_some() {
                ub.base_stats.spell = new_spell;
            }
            if let Some(ref f) = form_cfg {
                let bonuses = [
                    ("hp", StatType::HEALTH, f.health_bonus),
                    ("ad", StatType::AD, f.ad_bonus),
                    ("sp", StatType::SPELL_POWER, f.spell_power_bonus),
                    ("as", StatType::ATTACK_SPEED, f.attack_speed_bonus),
                    ("def", StatType::DEFENSE, f.defense_bonus),
                    ("res", StatType::RESISTANCE, f.resistance_bonus),
                    ("ov", StatType::LIFE_STEAL, f.omnivamp_bonus),
                    ("dr", StatType::DAMAGE_REDUCTION, f.damage_reduction_bonus),
                ];
                for (label, stat, val) in bonuses {
                    if val.abs() > 1e-9 {
                        let mut eff = StatusEffect::create_stat_buff(
                            &format!("Form:bonus:{label}"),
                            id,
                            team,
                            stat,
                            val,
                            StatusEffect::PERMANENT_DURATION,
                            false,
                            val < 0.0,
                        );
                        eff.applied_frame = self.frame_number;
                        ub.active_status_effects.push(eff);
                    }
                }
            }
        }
        if let (Some(ref fk), Some(ref f)) = (&target_key, &form_cfg) {
            for (idx, fx) in f.extra_passives.iter().enumerate() {
                let listener = StatusEffect::create_cause_effects(
                    &format!("Form:passive:{fk}:{idx}"),
                    id,
                    team,
                    format!("Form:{fk}"),
                    StatusTag::Unit,
                    idx as i32,
                    vec![fx.clone()],
                    0,
                );
                crate::unit::Unit::upsert_cause_effect(unit, listener, self.frame_number);
            }
        }
        let new_max_hp = unit.borrow().get_max_health();
        let mut ub = unit.borrow_mut();
        if ub.is_alive() {
            if new_max_hp > old_max_hp {
                ub.current_health = (ub.current_health + (new_max_hp - old_max_hp)).min(new_max_hp);
            } else if ub.current_health > new_max_hp {
                ub.current_health = new_max_hp;
            }
        }
    }

    fn despawn_summon(&mut self, unit: &UnitRef) {
        let pos_opt = unit.borrow().position;
        if let Some(pos) = pos_opt {
            self.board.borrow_mut().remove_unit_from_cell(pos);
        }
        let mut ub = unit.borrow_mut();
        ub.current_health = 0.0;
        ub.position = None;
        ub.planned_position = None;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_summon(
        &mut self,
        owner: &UnitRef,
        anchor: Option<Pos>,
        unit_type: &str,
        count: i32,
        duration_secs: f64,
        max_attacks: i32,
        inherit_owner_stats: bool,
        ad_scale: f64,
        sp_scale: f64,
        hp_scale: f64,
    ) -> Vec<UnitRef> {
        self.spawn_summon_ext(
            owner,
            anchor,
            unit_type,
            count,
            duration_secs,
            max_attacks,
            inherit_owner_stats,
            ad_scale,
            sp_scale,
            hp_scale,
            false,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn_summon_ext(
        &mut self,
        owner: &UnitRef,
        anchor: Option<Pos>,
        unit_type: &str,
        count: i32,
        duration_secs: f64,
        max_attacks: i32,
        inherit_owner_stats: bool,
        ad_scale: f64,
        sp_scale: f64,
        hp_scale: f64,
        copy_combined_items: bool,
        scale_by_trait_stars: Option<&str>,
    ) -> Vec<UnitRef> {
        let gp = self
            .params
            .clone()
            .unwrap_or_else(crate::params::default_params);
        let Some(&ut) = gp.units.keys().find(|k| k.as_str().eq_ignore_ascii_case(unit_type)) else {
            return Vec::new();
        };
        let is_untargetable = gp.units.get(&ut).map(|e| e.untargetable).unwrap_or(false);
        let (owner_id, owner_team, owner_level, owner_pos, owner_atk, owner_sp, owner_hp, owner_def, owner_res, owner_tiers, owner_combined_items) = {
            let ob = owner.borrow();
            let combined: Vec<crate::items::Item> = if copy_combined_items {
                ob.equipped_items
                    .iter()
                    .filter(|it| it.borrow().definition_ref(Some(&gp)).map(|d| d.is_combined).unwrap_or(false))
                    .map(|it| it.borrow().clone_item())
                    .collect()
            } else {
                Vec::new()
            };
            (
                ob.id,
                ob.team,
                ob.level.max(1),
                ob.position,
                ob.get_attack_damage(),
                ob.get_spell_power(),
                ob.get_max_health(),
                ob.get_defense(),
                ob.get_resistance(),
                ob.active_trait_tiers.clone(),
                combined,
            )
        };
        let trait_star_mult: f64 = if let Some(tk) = scale_by_trait_stars {
            let team_units = if owner_team == Team::TEAM_1 {
                units_of(&self.player1)
            } else {
                units_of(&self.player2)
            };
            let tt = crate::traits::TraitType::new(tk);
            let total_stars: i32 = team_units
                .iter()
                .filter(|u| crate::traits::unit_traits_with_items(u, Some(&gp)).contains(&tt))
                .map(|u| u.borrow().level.max(1))
                .sum();
            1.0 + 0.12 * (total_stars.max(1) - 1) as f64
        } else {
            1.0
        };
        let center = anchor.or(owner_pos).unwrap_or((0, 0));
        let mut empty_cells: Vec<(i32, Pos)> = {
            let board = self.board.borrow();
            board
                .cells
                .keys()
                .filter(|&&p| board.is_empty_cell(p) && !board.is_planned_cell(p))
                .map(|&p| ((p.0 - center.0).abs() + (p.1 - center.1).abs(), p))
                .collect()
        };
        empty_cells.sort_by_key(|&(d, p)| (d, p));
        let n = (count.max(1) as usize).min(empty_cells.len());
        let rem_frames = if duration_secs > 0.0 {
            Some(self.seconds_to_frames(duration_secs).max(1))
        } else {
            None
        };
        let rem_attacks = if max_attacks > 0 { Some(max_attacks) } else { None };
        let hp_mult = gp.star_health_multiplier(owner_level).max(1e-6);
        let atk_mult = gp.star_attack_multiplier(owner_level).max(1e-6);
        let mut spawned = Vec::with_capacity(n);
        for (_, pos) in empty_cells.into_iter().take(n) {
            let summon = crate::unit::Unit::new(ut, crate::types::UnitRarity::COMMON, owner_team, gp.clone());
            {
                let mut sb = summon.borrow_mut();
                sb.level = owner_level;
                if let Some(ref sp) = sb.base_stats.spell {
                    sp.borrow_mut().update_level(owner_level);
                }
                sb.is_summon = true;
                sb.summon_owner_id = Some(owner_id);
                sb.summon_remaining_frames = rem_frames;
                sb.summon_remaining_attacks = rem_attacks;
                sb.active_trait_tiers = owner_tiers.clone();
                if copy_combined_items && !owner_combined_items.is_empty() {
                    sb.equipped_items = owner_combined_items
                        .iter()
                        .map(|ci| Rc::new(RefCell::new(ci.clone_item())))
                        .collect();
                }
                if inherit_owner_stats {
                    sb.base_stats.defense = owner_def;
                    sb.base_stats.resistance = owner_res;
                    sb.base_stats.ad = 100.0;
                    if ad_scale > 0.0 {
                        sb.base_stats.basic_ad = (owner_atk * ad_scale) / atk_mult;
                    }
                    if sp_scale > 0.0 {
                        sb.base_stats.spell_power = owner_sp * sp_scale;
                    } else {
                        sb.base_stats.spell_power = owner_sp;
                    }
                    if hp_scale > 0.0 {
                        sb.base_stats.health = (owner_hp * hp_scale) / hp_mult;
                    }
                } else if (trait_star_mult - 1.0).abs() > 1e-6 {
                    sb.base_stats.health *= trait_star_mult;
                    sb.base_stats.basic_ad *= trait_star_mult;
                    sb.base_stats.spell_power *= trait_star_mult;
                }
                if is_untargetable {
                    let eff = StatusEffect::create_stat_buff(
                        "Summon:untargetable",
                        owner_id,
                        owner_team,
                        StatType::HEALTH,
                        0.0,
                        StatusEffect::PERMANENT_DURATION,
                        false,
                        false,
                    )
                    .with_tags(&[StatusTag::Untargetable, StatusTag::Invulnerable]);
                    sb.active_status_effects.push(eff);
                }
                sb.combat_log = Some(Rc::downgrade(&self.combat_log));
            }
            let mh = summon.borrow().get_max_health();
            summon.borrow_mut().current_health = mh;
            if let Some(cell) = self.board.borrow_mut().cells.get_mut(&pos) {
                cell.place_unit(&summon);
            }
            self.install_unit_passives(&summon);
            for cause in [CauseKind::PASSIVE, CauseKind::COMBAT_START] {
                self.fire_item_effects(&summon, cause, &ItemEffectCtx::default());
            }
            self.summons.push(summon.clone());
            spawned.push(summon);
        }
        spawned
    }

    fn apply_persistent_stat_stacks(&self) {
        for u in units_of(&self.player1).into_iter().chain(units_of(&self.player2)) {
            let (id, team, stacks) = {
                let b = u.borrow();
                (b.id, b.team, b.persistent_stacks.clone())
            };
            let mut ub = u.borrow_mut();
            for (k, v) in stacks {
                if v.abs() <= 1e-9 {
                    continue;
                }
                let stat = match k.as_str() {
                    "stat:spell_power" => Some(StatType::SPELL_POWER),
                    "stat:ad" => Some(StatType::AD),
                    "stat:health" => Some(StatType::HEALTH),
                    "stat:defense" => Some(StatType::DEFENSE),
                    "stat:resistance" => Some(StatType::RESISTANCE),
                    "stat:attack_speed" => Some(StatType::ATTACK_SPEED),
                    "stat:damage_reduction" => Some(StatType::DAMAGE_REDUCTION),
                    _ => None,
                };
                if let Some(st) = stat {
                    let eff = StatusEffect::create_stat_buff(
                        &format!("Persistent:{k}"),
                        id,
                        team,
                        st,
                        v,
                        StatusEffect::PERMANENT_DURATION,
                        false,
                        v < 0.0,
                    );
                    ub.active_status_effects.push(eff);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn process_emit_meta(
        &mut self,
        source: &UnitRef,
        meta_kind: &str,
        meta_key: Option<&str>,
        meta_amount: f64,
        meta_amount_random_max: i32,
        meta_per_gold_step: i32,
        meta_max_gold_steps: i32,
        meta_require_rerolled: bool,
        meta_require_pvp: bool,
        meta_target_unit_type: Option<&str>,
        meta_interval_rounds: i32,
        meta_threshold_value: f64,
        meta_threshold_step: f64,
        meta_threshold_consume: bool,
        meta_on_threshold_gold: i32,
        meta_on_threshold_component: i32,
        meta_on_threshold_emblem: i32,
        meta_on_threshold_form: Option<&str>,
    ) {
        let (team, ut, origin_id) = {
            let b = source.borrow();
            if b.is_summon {
                return;
            }
            (b.team, b.unit_type, b.origin_unit_id)
        };
        if meta_require_pvp && !self.is_pvp_combat {
            return;
        }
        if meta_require_rerolled && !self.team_rerolled_this_round.get(&team).copied().unwrap_or(false) {
            return;
        }
        let mut amt = if meta_amount_random_max > 0 {
            let lo = meta_amount.max(1.0) as i32;
            let hi = meta_amount_random_max.max(lo);
            (lo + self.rng.next_int(hi - lo + 1)) as f64
        } else {
            meta_amount
        };
        if meta_per_gold_step > 0 {
            let gold = self.team_player_gold.get(&team).copied().unwrap_or(0);
            let mut steps = (gold / meta_per_gold_step).max(0);
            if meta_max_gold_steps > 0 {
                steps = steps.min(meta_max_gold_steps);
            }
            amt += steps as f64;
        }
        match meta_kind {
            "gold" => {
                if amt as i32 != 0 {
                    self.meta_events.push(CombatMetaEvent::GrantGold { team, amount: amt as i32 });
                }
            }
            "player_hp" => {
                if amt as i32 != 0 {
                    self.meta_events.push(CombatMetaEvent::GrantPlayerHp { team, amount: amt as i32 });
                }
            }
            "xp" => {
                if amt as i32 != 0 {
                    self.meta_events.push(CombatMetaEvent::GrantXp { team, amount: amt as i32 });
                }
            }
            "component" => {
                if amt as i32 > 0 {
                    self.meta_events.push(CombatMetaEvent::GrantRandomComponent { team, count: amt as i32 });
                }
            }
            "item" => {
                if let Some(key) = meta_key {
                    self.meta_events.push(CombatMetaEvent::GrantItem {
                        team,
                        item_type: crate::items::ItemType::new(key),
                        every_n_rounds: meta_interval_rounds,
                    });
                }
            }
            "inactive_emblem" => {
                let cnt = amt.max(1.0) as i32;
                self.meta_events.push(CombatMetaEvent::GrantRandomInactiveEmblem { team, count: cnt });
            }
            "unit_stack" => {
                let Some(key) = meta_key else { return };
                let (new_val, threshold_hit) = {
                    let mut sb = source.borrow_mut();
                    let cur = sb.persistent_stacks.get(key).copied().unwrap_or(0.0);
                    if meta_threshold_value > 0.0 && !meta_threshold_consume && cur >= meta_threshold_value {
                        // Already reached permanent threshold (e.g. Platinum): emit threshold reward instead.
                        (cur, true)
                    } else {
                        let updated = cur + amt;
                        let thresh = if meta_threshold_step > 0.0 {
                            let count_key = format!("{key}__thresh_hits");
                            let hits = sb.persistent_stacks.get(&count_key).copied().unwrap_or(0.0);
                            meta_threshold_value + hits * meta_threshold_step
                        } else {
                            meta_threshold_value
                        };
                        if meta_threshold_value > 0.0 && updated >= thresh {
                            if meta_threshold_consume {
                                sb.persistent_stacks.insert(key.to_string(), (updated - thresh).max(0.0));
                                let count_key = format!("{key}__thresh_hits");
                                *sb.persistent_stacks.entry(count_key).or_insert(0.0) += 1.0;
                            } else {
                                sb.persistent_stacks.insert(key.to_string(), updated);
                            }
                            (updated, true)
                        } else {
                            sb.persistent_stacks.insert(key.to_string(), updated);
                            (updated, false)
                        }
                    }
                };
                let _ = new_val;
                if !meta_threshold_consume {
                    let target_ut = meta_target_unit_type.map(crate::types::UnitType::new);
                    self.meta_events.push(CombatMetaEvent::IncrementUnitStack {
                        team,
                        source_unit_type: ut,
                        target_unit_type: target_ut,
                        origin_unit_id: origin_id,
                        key: key.to_string(),
                        delta: amt,
                    });
                }
                if threshold_hit {
                    if meta_on_threshold_gold > 0 {
                        self.meta_events.push(CombatMetaEvent::GrantGold { team, amount: meta_on_threshold_gold });
                    }
                    if meta_on_threshold_component > 0 {
                        self.meta_events.push(CombatMetaEvent::GrantRandomComponent { team, count: meta_on_threshold_component });
                    }
                    if meta_on_threshold_emblem > 0 {
                        self.meta_events.push(CombatMetaEvent::GrantRandomInactiveEmblem { team, count: meta_on_threshold_emblem });
                    }
                    if let Some(fk) = meta_on_threshold_form {
                        self.switch_unit_form(source, Some(fk.to_string()));
                    }
                }
            }
            _ => {}
        }
    }

    fn snapshot_traits(&mut self) {
        let gp = self.params.as_deref();
        let t1 = units_of(&self.player1);
        let t2 = units_of(&self.player2);
        let s1 = traits::get_trait_summary(&t1, gp);
        let s2 = traits::get_trait_summary(&t2, gp);
        let p1_counters = self.player1.borrow().trait_counters.clone();
        let p2_counters = self.player2.borrow().trait_counters.clone();
        let populate = |units: &[UnitRef], summaries: &[TraitSummary], counters: &std::collections::BTreeMap<String, f64>| {
            let mut tiers: std::collections::BTreeMap<String, i32> = std::collections::BTreeMap::new();
            for s in summaries {
                let mut tier = match s.active_breakpoint {
                    Some(ab) => s
                        .breakpoints
                        .iter()
                        .position(|&bp| bp == ab)
                        .map(|i| (i + 1) as i32)
                        .unwrap_or(1),
                    None => 0,
                };
                if tier > 0 {
                    if let Some(def) = gp.and_then(|g| g.trait_definitions.get(&s.trait_type)) {
                        if let Some(ck) = &def.tier_override_counter_key {
                            let val = counters.get(ck).copied().unwrap_or(0.0);
                            let mut over = 1i32;
                            for &th in &def.tier_override_thresholds {
                                if val >= th {
                                    over += 1;
                                }
                            }
                            tier = tier.max(over);
                        }
                    }
                    tiers.insert(s.trait_type.as_str().to_string(), tier);
                }
            }
            for u in units {
                u.borrow_mut().active_trait_tiers = tiers.clone();
            }
        };
        populate(&t1, &s1, &p1_counters);
        populate(&t2, &s2, &p2_counters);
        self.trait_snapshots.insert(Team::TEAM_1, s1);
        self.trait_snapshots.insert(Team::TEAM_2, s2);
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
            let t1_alive = all.iter().any(|u| {
                let b = u.borrow();
                !b.is_summon && b.team == Team::TEAM_1
            });
            let t2_alive = all.iter().any(|u| {
                let b = u.borrow();
                !b.is_summon && b.team == Team::TEAM_2
            });
            if !t1_alive {
                self.fire_combat_won(2);
                return 2;
            }
            if !t2_alive {
                self.fire_combat_won(1);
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
        let winner = if h1 > h2 {
            1
        } else if h2 > h1 {
            2
        } else {
            0
        };
        self.fire_combat_won(winner);
        winner
    }

    /// Fire `CauseKind::COMBAT_WON` listeners once for all non-summon,
    /// non-token units belonging to the winning team (`1` or `2`).
    pub fn fire_combat_won(&mut self, winner: i32) {
        if self.combat_won_fired || (winner != 1 && winner != 2) {
            return;
        }
        self.combat_won_fired = true;
        let winning_player = if winner == 1 {
            self.player1.clone()
        } else {
            self.player2.clone()
        };
        let winners: Vec<UnitRef> = units_of(&winning_player)
            .into_iter()
            .filter(|u| {
                let b = u.borrow();
                !b.is_summon && !b.is_placeable_token()
            })
            .collect();
        let ctx = ItemEffectCtx::default();
        for u in &winners {
            self.fire_item_effects(u, CauseKind::COMBAT_WON, &ctx);
        }
    }

    fn all_alive_units(&self) -> Vec<UnitRef> {
        self.all_combat_units()
            .into_iter()
            .filter(|u| u.borrow().is_alive())
            .collect()
    }

    fn team_has_alive_units(&self, player: &PlayerRef) -> bool {
        units_of(player).iter().any(|u| {
            let b = u.borrow();
            b.is_alive() && !b.is_placeable_token()
        })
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
        for u in &all_units {
            u.borrow_mut().cast_clock_frame = self.frame_number;
        }
        let height = self.board.borrow().height;
        all_units.sort_by_key(|u| {
            u.borrow()
                .position
                .map(|p| p.0 * height + p.1)
                .unwrap_or(i32::MAX)
        });
        self.execute_queued_actions();
        self.tick_status_effects(&all_units);
        // Accumulate per-enemy mark-seconds (e.g. `captivated`) credited to the opposing team.
        let dt = 1.0
            / self
                .params
                .as_deref()
                .map(|g| g.engine_fps)
                .unwrap_or(crate::params::DEFAULT_ENGINE_FPS)
                .max(1.0);
        for u in &all_units {
            let b = u.borrow();
            if !b.is_alive() || b.is_placeable_token() {
                continue;
            }
            let opp = b.team.opposite();
            let mut seen_keys: Vec<&str> = Vec::new();
            for e in &b.active_status_effects {
                if e.effect_type == crate::types::StatusEffectType::MARK && !e.is_expired() {
                    if let Some(mk) = e.mark_key.as_deref() {
                        if !seen_keys.contains(&mk) {
                            seen_keys.push(mk);
                        }
                    }
                }
            }
            for mk in seen_keys {
                *self.team_mark_secs.entry((opp, mk.to_string())).or_insert(0.0) += dt;
            }
        }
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
        // Collect finite CAUSE_EFFECTS listeners with onExpiryEffects that are about to expire on this tick.
        let mut expiring: Vec<(UnitRef, String, StatusTag, usize, Vec<EffectSpec>, i32)> = Vec::new();
        for u in all_units {
            let b = u.borrow();
            if !b.is_alive() {
                continue;
            }
            for s in &b.active_status_effects {
                if s.effect_type == crate::types::StatusEffectType::CAUSE_EFFECTS
                    && !s.permanent
                    && s.remaining_duration == 1
                {
                    for (si, fx) in s.cause_effects.iter().enumerate() {
                        if !fx.on_expiry_effects.is_empty() {
                            let trig = s.cause_counts.get(si).copied().unwrap_or(0);
                            expiring.push((
                                u.clone(),
                                s.cause_source.clone(),
                                s.cause_source_tag,
                                s.cause_fx_index.max(0) as usize + si,
                                fx.on_expiry_effects.clone(),
                                trig,
                            ));
                        }
                    }
                }
            }
        }
        for u in all_units {
            if !u.borrow().active_status_effects.is_empty() {
                crate::unit::Unit::tick_status_effects(u, self.frame_number, &mut self.rng);
            }
        }
        for (u, source_label, source_tag, fx_idx, effects, trig) in expiring {
            if !u.borrow().is_alive() {
                continue;
            }
            let tgt = u.borrow().current_target().or_else(|| self.nearest_enemy(&u));
            let ctx = ItemEffectCtx {
                target: tgt,
                damage: 0.0,
                mana_spent: 0.0,
                trigger_count: trig,
            };
            for (spec_idx, spec) in effects.iter().enumerate() {
                self.apply_effect(
                    &u,
                    &source_label,
                    source_tag,
                    fx_idx,
                    spec_idx,
                    spec,
                    0.0,
                    &ctx,
                    CauseKind::PASSIVE,
                );
            }
        }
        // Tick temporary combat summon lifetimes and prune dead/expired summons.
        if !self.summons.is_empty() {
            let mut expired_summons: Vec<UnitRef> = Vec::new();
            for s in &self.summons {
                let mut sb = s.borrow_mut();
                if !sb.is_alive() {
                    if sb.position.is_some() {
                        expired_summons.push(s.clone());
                    }
                    continue;
                }
                if let Some(ref mut rem) = sb.summon_remaining_frames {
                    *rem -= 1;
                    if *rem <= 0 {
                        expired_summons.push(s.clone());
                    }
                }
            }
            for s in expired_summons {
                self.despawn_summon(&s);
            }
            self.summons.retain(|s| s.borrow().is_alive());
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
                    (b.get_mana_regen(), b.is_mana_locked(), b.get_max_mana(), b.current_mana)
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
            let (alive, stunned, busy, uid, upos) = {
                let b = unit.borrow();
                (b.is_alive(), b.is_stunned(), b.is_cast_busy(), b.id, b.position)
            };
            if !alive || stunned || busy {
                continue;
            }
            if self.action_queue.iter().any(|a| {
                a.action_type != CombatAction::CAST_SPELL && a.unit.borrow().id == uid
            }) {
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
                    let (impact_secs, busy_secs, lock_secs, lock_mode) = unit
                        .borrow()
                        .base_stats
                        .spell
                        .as_ref()
                        .map(|s| {
                            let sb = s.borrow();
                            (
                                sb.effective_cast_impact_secs(),
                                sb.effective_cast_busy_secs(),
                                sb.effective_mana_lock_secs(),
                                sb.mana_lock_mode(),
                            )
                        })
                        .unwrap_or((0.0, 0.0, 0.0, crate::params::ManaLockMode::Timed));
                    let impact_frames = self.seconds_to_frames(impact_secs);
                    let busy_frames = self.seconds_to_frames(busy_secs);
                    let lock_frames = self.seconds_to_frames(lock_secs);
                    action.resolution_frame = self.frame_number + impact_frames;
                    let mut ub = unit.borrow_mut();
                    ub.cast_clock_frame = self.frame_number;
                    ub.cast_busy_until_frame = self.frame_number + busy_frames;
                    ub.mana_lock_until_frame = self.frame_number + lock_frames;
                    ub.mana_lock_mode = lock_mode;
                    ub.cast_impact_pending = true;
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
            (b.team, b.position, b.current_mana, b.get_max_mana())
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

        if max_mana > 0.0 && mana >= max_mana {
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

        if max_mana > 0.0 && mana >= max_mana {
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

        if !unit.borrow().can_attack() {
            return Some(PlannedAction::new(unit.clone(), CombatAction::WAIT));
        }
        let (urange, roffset, is_bounce_line) = {
            let b = unit.borrow();
            let bl = b
                .params
                .units
                .get(&b.unit_type)
                .map(|u| u.movement_mode == crate::params::MovementMode::BounceLine)
                .unwrap_or(false);
            (b.get_range(), self.board.borrow().range_offset, bl)
        };
        if is_bounce_line {
            if let Some(next_pos) = self.plan_bounce_line_movement(unit, &enemies) {
                if next_pos != upos.unwrap() {
                    let mut pa = PlannedAction::new(unit.clone(), CombatAction::MOVE);
                    pa.target_position = Some(next_pos);
                    return Some(pa);
                }
            }
            return Some(PlannedAction::new(unit.clone(), CombatAction::WAIT));
        }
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
                b.get_range(),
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
        let urange = unit.borrow().get_range();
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
            (b.position, target.borrow().position, b.get_range())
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

    fn plan_bounce_line_movement(&self, unit: &UnitRef, enemies: &[UnitRef]) -> Option<Pos> {
        let (upos, saved_dir, hit_counts) = {
            let b = unit.borrow();
            (b.position?, b.move_dir, b.combat_hit_counts.clone())
        };
        let board = self.board.borrow();
        let (ux, uy) = board.pos_to_xy(upos);

        let normalize = |dx: f64, dy: f64| -> (f64, f64) {
            let len = (dx * dx + dy * dy).sqrt();
            if len > 1e-9 {
                (dx / len, dy / len)
            } else {
                (1.0, 0.0)
            }
        };

        let pick_least_hit_dir = |from: Pos| -> Option<(f64, f64)> {
            let (fx, fy) = board.pos_to_xy(from);
            let mut best: Option<((i32, u64, i32), Pos)> = None;
            for e in enemies {
                let eb = e.borrow();
                if !eb.is_alive() {
                    continue;
                }
                let Some(ep) = eb.position else { continue };
                if ep == from {
                    continue;
                }
                let hits = hit_counts.get(&eb.id).copied().unwrap_or(0);
                let dist = board.l2_distance(from, ep);
                let key = (hits, dist.to_bits(), eb.id);
                if best.map(|(bk, _)| key < bk).unwrap_or(true) {
                    best = Some((key, ep));
                }
            }
            let (_, ep) = best?;
            let (ex, ey) = board.pos_to_xy(ep);
            Some(normalize(ex - fx, ey - fy))
        };

        let has_forward_neighbor = |from: Pos, dir: (f64, f64)| -> bool {
            let (fx, fy) = board.pos_to_xy(from);
            board.adjacent_positions(from).into_iter().any(|cand| {
                let (cx, cy) = board.pos_to_xy(cand);
                (cx - fx) * dir.0 + (cy - fy) * dir.1 > 1e-6
            })
        };

        // Scan forward along ray `dir`, ghosting through occupied/planned cells
        // until finding the first empty, non-planned, in-bounds cell.
        let scan_ray = |dir: (f64, f64)| -> (Option<Pos>, bool) {
            let mut cur = upos;
            let mut visited: std::collections::BTreeSet<Pos> = std::collections::BTreeSet::new();
            visited.insert(cur);
            loop {
                let (cx, cy) = board.pos_to_xy(cur);
                let mut best_next: Option<((u64, u64, Pos), Pos)> = None;
                for cand in board.adjacent_positions(cur) {
                    if visited.contains(&cand) {
                        continue;
                    }
                    let (nx, ny) = board.pos_to_xy(cand);
                    let dx = nx - cx;
                    let dy = ny - cy;
                    let step_len = (dx * dx + dy * dy).sqrt().max(1e-9);
                    let fwd = dx * dir.0 + dy * dir.1;
                    // Require forward progress within 45 degrees of the ray so a
                    // straight move bounces off walls instead of sliding 60 degrees along them.
                    if fwd / step_len <= std::f64::consts::FRAC_1_SQRT_2 {
                        continue;
                    }
                    let rx = nx - ux;
                    let ry = ny - uy;
                    let proj = rx * dir.0 + ry * dir.1;
                    let perp = (rx - proj * dir.0).powi(2) + (ry - proj * dir.1).powi(2);
                    let key = (perp.to_bits(), (-proj).to_bits(), cand);
                    if best_next.map(|(bk, _)| key < bk).unwrap_or(true) {
                        best_next = Some((key, cand));
                    }
                }
                let Some((_, next_cell)) = best_next else {
                    return (None, true); // hit wall / board edge
                };
                if board.is_empty_cell(next_cell) && !board.is_planned_cell(next_cell) {
                    return (Some(next_cell), false);
                }
                visited.insert(next_cell);
                cur = next_cell;
            }
        };

        let mut dir = saved_dir
            .or_else(|| pick_least_hit_dir(upos))
            .unwrap_or((1.0, 0.0));
        dir = normalize(dir.0, dir.1);

        let (mut dest, hit_wall) = scan_ray(dir);
        if dest.is_none() || hit_wall {
            // Bounce off board wall toward least-hit living enemy; if that points
            // into the wall, reflect `dir` off the wall normal.
            let bounced_to_enemy = pick_least_hit_dir(upos)
                .filter(|&d| has_forward_neighbor(upos, d));
            let reflected = {
                let (w, h) = board.size;
                let mut rx = dir.0;
                let mut ry = dir.1;
                if upos.0 <= 0 && rx < 0.0 {
                    rx = -rx;
                } else if upos.0 >= w - 1 && rx > 0.0 {
                    rx = -rx;
                }
                if upos.1 <= 0 && ry < 0.0 {
                    ry = -ry;
                } else if upos.1 >= h - 1 && ry > 0.0 {
                    ry = -ry;
                }
                if (rx - dir.0).abs() < 1e-9 && (ry - dir.1).abs() < 1e-9 {
                    rx = -dir.0;
                    ry = -dir.1;
                }
                normalize(rx, ry)
            };
            if let Some(ed) = bounced_to_enemy {
                let (d_try, _) = scan_ray(ed);
                if d_try.is_some() {
                    dir = ed;
                    dest = d_try;
                } else {
                    dir = reflected;
                    dest = scan_ray(dir).0;
                }
            } else {
                dir = reflected;
                dest = scan_ray(dir).0;
            }
        }
        if dest.is_none() {
            // Fallback: open adjacent cell best aligned with `dir`.
            let mut open: Vec<Pos> = board
                .adjacent_positions(upos)
                .into_iter()
                .filter(|&p| board.is_empty_cell(p) && !board.is_planned_cell(p))
                .collect();
            open.sort_by(|&a, &b| {
                let (ax, ay) = board.pos_to_xy(a);
                let (bx, by) = board.pos_to_xy(b);
                let da = (ax - ux) * dir.0 + (ay - uy) * dir.1;
                let db = (bx - ux) * dir.0 + (by - uy) * dir.1;
                db.total_cmp(&da).then_with(|| a.cmp(&b))
            });
            dest = open.first().copied();
        }
        drop(board);
        unit.borrow_mut().move_dir = Some(dir);
        dest
    }

    fn find_target(&mut self, unit: &UnitRef, enemies: &[UnitRef]) -> Option<UnitRef> {
        let upos = unit.borrow().position?;
        let urange = unit.borrow().get_range();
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
            // Item/spell/unit effects on launching a basic attack (e.g. attack stacking or attack replacement).
            let replaced = self.fire_item_effects(
                &action.unit,
                CauseKind::BASIC_ATTACK,
                &ItemEffectCtx { target: Some(target.clone()), ..Default::default() },
            );
            if !replaced {
                let (premitigated, crit_bool) = {
                    let roll = self.rng.next_double();
                    action.unit.borrow().get_basic_final_damage(roll)
                };
                let (uid, tid, atk_dmg_type) = {
                    let ab = action.unit.borrow();
                    let dt = if ab.has_status_tag(StatusTag::AdaptiveAttacks)
                        && ab.get_spell_power() > ab.get_ad()
                    {
                        DamageType::MAGICAL
                    } else {
                        DamageType::PHYSICAL
                    };
                    (ab.id, target.borrow().id, dt)
                };
                let dmg = Damage {
                    value: premitigated,
                    frame_number: self.frame_number,
                    dmg_type: Some(atk_dmg_type),
                    source_unit_id: Some(uid),
                    target_unit_id: Some(tid),
                    spell_name: Some("BasicAttack".into()),
                    crit: crit_bool,
                    is_attack: true,
                    origin: DamageOrigin::BasicAttack,
                    ..Damage::new(premitigated, self.frame_number)
                };
                crate::unit::Unit::take_damage(&target, dmg.clone(), Some(&action.unit), "BasicAttack");
                let hit_ctx = ItemEffectCtx { target: Some(target.clone()), damage: dmg.value, ..Default::default() };
                self.fire_item_effects(&action.unit, CauseKind::BASIC_ATTACK_HIT, &hit_ctx);
                if crit_bool {
                    self.fire_item_effects(&action.unit, CauseKind::BASIC_ATTACK_CRIT, &hit_ctx);
                }
            }
            let summon_done = {
                let mut ub = action.unit.borrow_mut();
                if let Some(ref mut rem) = ub.summon_remaining_attacks {
                    *rem -= 1;
                    *rem <= 0
                } else {
                    false
                }
            };
            if summon_done {
                self.despawn_summon(&action.unit);
            }
        }
    }

    fn execute_spells(&mut self, spells: &[PlannedAction]) {
        for action in spells {
            let uid = action.unit.borrow().id;
            let has_other_pending = self.action_queue.iter().any(|a| {
                a.action_type == CombatAction::CAST_SPELL && a.unit.borrow().id == uid
            });
            let target_dead = action.target.as_ref().map(|t| !t.borrow().is_alive()).unwrap_or(true);
            if !action.unit.borrow().is_alive() || action.target.is_none() || target_dead {
                if !has_other_pending {
                    action.unit.borrow_mut().cast_impact_pending = false;
                }
                continue;
            }
            let Some(spell_ref) = action.unit.borrow().base_stats.spell.clone() else {
                if !has_other_pending {
                    action.unit.borrow_mut().cast_impact_pending = false;
                }
                continue;
            };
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
            if !has_other_pending {
                action.unit.borrow_mut().cast_impact_pending = false;
            }
            let is_proj = spell_ref.borrow().definition.visual.projectile;
            let echo_scale = action.unit.borrow().get_echo_spell_scale();
            if is_proj && echo_scale > 0.0 && action.unit.borrow().is_alive() {
                let echo_roll = self.rng.next_double();
                spell_ref.borrow_mut().execute_with_scale(
                    &action.unit,
                    &self.board,
                    self.frame_number,
                    crit_rate,
                    crit_dmg,
                    can_crit,
                    echo_roll,
                    echo_scale,
                    1,
                );
            }
            let post_actions = std::mem::take(&mut spell_ref.borrow_mut().pending_actions);
            for pa in post_actions {
                match pa {
                    crate::spells::PostSpellAction::SwitchForm { unit, form_key } => {
                        self.switch_unit_form(&unit, form_key);
                    }
                    crate::spells::PostSpellAction::SummonUnit {
                        owner,
                        anchor,
                        unit_type,
                        count,
                        duration_secs,
                        max_attacks,
                        inherit_owner_stats,
                        ad_scale,
                        sp_scale,
                        hp_scale,
                    } => {
                        self.spawn_summon(
                            &owner,
                            anchor,
                            &unit_type,
                            count,
                            duration_secs,
                            max_attacks,
                            inherit_owner_stats,
                            ad_scale,
                            sp_scale,
                            hp_scale,
                        );
                    }
                    crate::spells::PostSpellAction::EmitMeta {
                        source,
                        meta_kind,
                        meta_key,
                        meta_amount,
                        meta_amount_random_max,
                        meta_per_gold_step,
                        meta_max_gold_steps,
                        meta_require_rerolled,
                        meta_require_pvp,
                        meta_target_unit_type,
                        meta_interval_rounds,
                        meta_threshold_value,
                        meta_threshold_step,
                        meta_threshold_consume,
                        meta_on_threshold_gold,
                        meta_on_threshold_component,
                        meta_on_threshold_emblem,
                        meta_on_threshold_form,
                    } => {
                        self.process_emit_meta(
                            &source,
                            &meta_kind,
                            meta_key.as_deref(),
                            meta_amount,
                            meta_amount_random_max,
                            meta_per_gold_step,
                            meta_max_gold_steps,
                            meta_require_rerolled,
                            meta_require_pvp,
                            meta_target_unit_type.as_deref(),
                            meta_interval_rounds,
                            meta_threshold_value,
                            meta_threshold_step,
                            meta_threshold_consume,
                            meta_on_threshold_gold,
                            meta_on_threshold_component,
                            meta_on_threshold_emblem,
                            meta_on_threshold_form.as_deref(),
                        );
                    }
                }
            }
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
                action.unit.borrow().get_max_mana()
            };
            self.fire_item_effects(
                &action.unit,
                CauseKind::SPELL_CAST,
                &ItemEffectCtx { target: action.target.clone(), damage: mana_spent, mana_spent, ..Default::default() },
            );
            {
                let (cteam, tiers) = {
                    let b = action.unit.borrow();
                    (b.team, b.active_trait_tiers.clone())
                };
                for tt in crate::traits::unit_traits_with_items(&action.unit, self.params.as_deref()) {
                    if tiers.get(tt.as_str()).copied().unwrap_or(0) > 0 {
                        *self
                            .team_trait_casts
                            .entry((cteam, tt.as_str().to_string()))
                            .or_insert(0) += 1;
                    }
                }
            }
            // Enemy-held effects that react to casts (e.g. Storm Idol).
            let caster_team = action.unit.borrow().team;
            let enemies: Vec<UnitRef> = self
                .all_combat_units()
                .into_iter()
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
                        ..Default::default()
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
                            (b.position, b.get_range())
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
                        if pending.action_type == CombatAction::MOVE
                            && pending.unit.borrow().id == uid
                        {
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
    fn fire_item_effects(&mut self, holder: &UnitRef, cause: CauseKind, ctx: &ItemEffectCtx) -> bool {
        self.fire_equipped_item_effects(holder, cause, ctx);
        self.fire_granted_cause_effects(holder, cause, ctx)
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
                if cause == CauseKind::ALLY_DIED {
                    if let Some(req_ut) = &fx.cause.unit_type {
                        let matched = ctx
                            .target
                            .as_ref()
                            .map(|t| t.borrow().unit_type.as_str().eq_ignore_ascii_case(req_ut))
                            .unwrap_or(false);
                        if !matched {
                            continue;
                        }
                    }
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
    fn fire_granted_cause_effects(&mut self, holder: &UnitRef, cause: CauseKind, ctx: &ItemEffectCtx) -> bool {
        let has_listeners = holder.borrow().active_status_effects.iter().any(|s| {
            s.effect_type == crate::types::StatusEffectType::CAUSE_EFFECTS
                && !s.is_expired()
                && !s.cause_effects.is_empty()
        });
        if !has_listeners {
            return false;
        }
        let frame = self.frame_number;
        let (cur_hp, max_hp, bonus_hp, hpos_opt, hteam, hid) = {
            let b = holder.borrow();
            let mult = b.params.star_health_multiplier(b.level);
            let base_hp = b.base_stats.health * mult;
            let mh = b.get_max_health();
            (b.current_health, mh, (mh - base_hp).max(0.0), b.position, b.team, b.id)
        };
        let board_height = self.board.borrow().height;
        let has_adj_ally = if let Some(hp) = hpos_opt {
            self.board
                .borrow()
                .adjacent_units(hp)
                .iter()
                .any(|u| {
                    let b = u.borrow();
                    b.is_alive() && b.team == hteam && b.id != hid && !(b.is_summon && b.is_untargetable())
                })
        } else {
            false
        };
        let mut pending: Vec<(String, StatusTag, usize, ItemSpecialEffect)> = Vec::new();
        let mut replaced_attack = false;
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
                let mut should_expire = false;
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
                    if cause == CauseKind::ALLY_DIED {
                        if let Some(req_ut) = &fx.cause.unit_type {
                            let matched = ctx
                                .target
                                .as_ref()
                                .map(|t| t.borrow().unit_type.as_str().eq_ignore_ascii_case(req_ut))
                                .unwrap_or(false);
                            if !matched {
                                continue;
                            }
                        }
                    }
                    if fx.once_per_combat && cause_once_used[si] {
                        continue;
                    }
                    if fx.once_per_target {
                        let Some(tid) = ctx.target.as_ref().map(|t| t.borrow().id) else { continue };
                        let tkey = (hid, cause_source.clone(), cause_fx_base + si, tid);
                        if self.item_target_once_used.contains(&tkey) {
                            continue;
                        }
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
                        if fx.cause.min_bonus_health > 0.0 && bonus_hp < fx.cause.min_bonus_health {
                            continue;
                        }
                        if fx.cause.require_no_adjacent_allies && has_adj_ally {
                            continue;
                        }
                        if fx.cause.front_rows != 0 {
                            let Some(hp) = hpos_opt else { continue };
                            let mid = board_height / 2;
                            let n = fx.cause.front_rows.abs();
                            let in_front = match hteam {
                                Team::TEAM_1 => hp.0 >= (mid - n).max(0) && hp.0 < mid,
                                Team::TEAM_2 => hp.0 > mid && hp.0 <= mid + n,
                                _ => false,
                            };
                            if (fx.cause.front_rows > 0 && !in_front) || (fx.cause.front_rows < 0 && in_front) {
                                continue;
                            }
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
                    } else if cause == CauseKind::AT_SECONDS {
                        let target_frame = self.seconds_to_frames(fx.cause.at_secs.max(0.0));
                        if cause_once_used[si] || frame < target_frame {
                            continue;
                        }
                        if fx.cause.min_bonus_health > 0.0 && bonus_hp < fx.cause.min_bonus_health {
                            continue;
                        }
                        cause_once_used[si] = true;
                    } else {
                        if fx.cause.count > 1 {
                            cause_counts[si] += 1;
                            if cause_counts[si] % fx.cause.count != 0 {
                                continue;
                            }
                        }
                        if cause != CauseKind::ENEMY_BELOW_HP && !cause_below_matches(cur_hp, max_hp, fx) {
                            continue;
                        }
                        if fx.cause.min_bonus_health > 0.0 && bonus_hp < fx.cause.min_bonus_health {
                            continue;
                        }
                        if fx.cause.require_no_adjacent_allies && has_adj_ally {
                            continue;
                        }
                        if fx.cause.front_rows != 0 {
                            let Some(hp) = hpos_opt else { continue };
                            let mid = board_height / 2;
                            let n = fx.cause.front_rows.abs();
                            let in_front = match hteam {
                                Team::TEAM_1 => hp.0 >= (mid - n).max(0) && hp.0 < mid,
                                Team::TEAM_2 => hp.0 > mid && hp.0 <= mid + n,
                                _ => false,
                            };
                            if (fx.cause.front_rows > 0 && !in_front) || (fx.cause.front_rows < 0 && in_front) {
                                continue;
                            }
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
                        if fx.cause.count <= 1 && (fx.max_triggers > 0 || !fx.on_expiry_effects.is_empty()) {
                            cause_counts[si] += 1;
                        }
                    }
                    if fx.replace_basic_attack {
                        replaced_attack = true;
                    }
                    if fx.max_triggers > 0 && cause_counts[si] >= fx.max_triggers {
                        should_expire = true;
                    }
                    pending.push((
                        cause_source.clone(),
                        cause_source_tag,
                        cause_fx_base + si,
                        fx.clone(),
                    ));
                }
                if should_expire {
                    status.permanent = false;
                    status.remaining_duration = 0;
                }
            }
        }
        for (source_label, source_tag, fx_idx, fx) in pending {
            if let Some(req_ut) = &fx.cause.require_unit_type {
                if !holder.borrow().unit_type.as_str().eq_ignore_ascii_case(req_ut) {
                    continue;
                }
            }
            if let Some(req_hex) = &fx.cause.require_on_hex_tag {
                if holder.borrow().active_hex_tag.as_deref() != Some(req_hex.as_str()) {
                    continue;
                }
            }
            if let Some(req_living) = &fx.cause.require_living_unit_type {
                let hteam = holder.borrow().team;
                let has_living = self.all_alive_units().iter().any(|u| {
                    let ub = u.borrow();
                    ub.team == hteam && ub.unit_type.as_str().eq_ignore_ascii_case(req_living)
                });
                if !has_living {
                    continue;
                }
            }
            if let Some(req_adj) = &fx.cause.require_adjacent_unit_type {
                let (hteam, hpos_opt) = {
                    let hb = holder.borrow();
                    (hb.team, hb.position)
                };
                let Some(hpos) = hpos_opt else { continue };
                let max_r = fx.cause.adjacent_range.max(1) as f64;
                let board = self.board.borrow();
                let has_adj = self.all_alive_units().iter().any(|u| {
                    let ub = u.borrow();
                    if ub.team != hteam || !ub.unit_type.as_str().eq_ignore_ascii_case(req_adj) {
                        return false;
                    }
                    ub.position
                        .map(|p| board.l1_distance(hpos, p) <= max_r)
                        .unwrap_or(false)
                });
                if !has_adj {
                    continue;
                }
            }
            if cause == CauseKind::ENEMY_BELOW_HP {
                let matched = ctx
                    .target
                    .as_ref()
                    .map(|t| {
                        let tb = t.borrow();
                        if !tb.is_alive() {
                            return false;
                        }
                        cause_below_matches(tb.current_health, tb.get_max_health(), &fx)
                    })
                    .unwrap_or(false);
                if !matched {
                    continue;
                }
            }
            if let Some(rm) = &fx.cause.require_target_mark {
                let matched = ctx
                    .target
                    .as_ref()
                    .map(|t| t.borrow().has_mark(rm))
                    .unwrap_or(false);
                if !matched {
                    continue;
                }
            }
            if let Some(rm) = &fx.cause.require_any_marked_enemy {
                let hteam = holder.borrow().team;
                let any_marked = self.all_alive_units().iter().any(|u| {
                    let ub = u.borrow();
                    ub.team != hteam && ub.has_mark(rm)
                });
                if !any_marked {
                    continue;
                }
            }
            if fx.cause.team_once_per_target {
                let Some(tid) = ctx.target.as_ref().map(|t| t.borrow().id) else { continue };
                let hteam = holder.borrow().team;
                if !self.team_target_once_used.insert((hteam, source_label.clone(), fx_idx, tid)) {
                    continue;
                }
            }
            if let Some(tlk) = &fx.cause.team_limit_key {
                let hteam = holder.borrow().team;
                let cur = self.team_trigger_counts.get(&(hteam, tlk.clone())).copied().unwrap_or(0);
                if cur < fx.cause.team_limit_min || (fx.cause.team_limit > 0 && cur >= fx.cause.team_limit) {
                    continue;
                }
                self.team_trigger_counts.insert((hteam, tlk.clone()), cur + 1);
            }
            if fx.cause.require_unit_tag.is_some()
                || fx.cause.forbid_unit_tag.is_some()
                || fx.cause.require_player_flag.is_some()
                || fx.cause.forbid_player_flag.is_some()
            {
                let hb = holder.borrow();
                if let Some(rt) = &fx.cause.require_unit_tag {
                    if !hb.persistent_tags.contains(rt.as_str()) {
                        continue;
                    }
                }
                if let Some(ft) = &fx.cause.forbid_unit_tag {
                    if hb.persistent_tags.contains(ft.as_str()) {
                        continue;
                    }
                }
                if let Some(rf) = &fx.cause.require_player_flag {
                    if !hb.active_player_flags.contains(rf.as_str()) {
                        continue;
                    }
                }
                if let Some(ff) = &fx.cause.forbid_player_flag {
                    if hb.active_player_flags.contains(ff.as_str()) {
                        continue;
                    }
                }
            }
            if fx.cause.require_holder_strongest {
                let (h_ut, h_team) = {
                    let b = holder.borrow();
                    (b.unit_type, b.team)
                };
                let team_units = if h_team == Team::TEAM_1 {
                    units_of(&self.player1)
                } else {
                    units_of(&self.player2)
                };
                let is_strongest = crate::unit::strongest_unit_of_type(&team_units, h_ut)
                    .map(|u| Rc::ptr_eq(&u, holder))
                    .unwrap_or(false);
                if !is_strongest {
                    continue;
                }
            }
            if cause == CauseKind::ALLY_DIED && fx.cause.require_strongest_target {
                let Some(dead_u) = ctx.target.as_ref() else { continue };
                let (d_ut, d_team) = {
                    let b = dead_u.borrow();
                    (b.unit_type, b.team)
                };
                let team_units = if d_team == Team::TEAM_1 {
                    units_of(&self.player1)
                } else {
                    units_of(&self.player2)
                };
                let is_strongest = crate::unit::strongest_unit_of_type(&team_units, d_ut)
                    .map(|u| Rc::ptr_eq(&u, dead_u))
                    .unwrap_or(false);
                if !is_strongest {
                    continue;
                }
            }
            if fx.once_per_target {
                let Some(tid) = ctx.target.as_ref().map(|t| t.borrow().id) else { continue };
                let tkey = (hid, source_label.clone(), fx_idx, tid);
                if !self.item_target_once_used.insert(tkey) {
                    continue;
                }
            }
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
        replaced_attack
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
        for u in self.all_combat_units() {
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
            let frame_ctx = ItemEffectCtx::default();
            self.fire_item_effects(holder, CauseKind::AURA, &frame_ctx);
            self.fire_item_effects(holder, CauseKind::EVERY_FRAME, &frame_ctx);
        }
        self.cleanup_stale_aura_effects();
        for holder in units {
            if !holder.borrow().is_alive() {
                continue;
            }
            let frame_ctx = ItemEffectCtx::default();
            // Granted cause/effect listeners with EVERY_N_SECONDS use the
            // same per-frame dispatch as items (interval state lives on the
            // listener status effect).
            self.fire_granted_cause_effects(holder, CauseKind::EVERY_N_SECONDS, &frame_ctx);
            self.fire_granted_cause_effects(holder, CauseKind::AT_SECONDS, &frame_ctx);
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
                    if fx.cause.kind == CauseKind::AT_SECONDS {
                        let key = (holder_id, item_id, fx_idx as i32);
                        if self.item_once_used.contains(&key) {
                            continue;
                        }
                        let target_frame = self.seconds_to_frames(fx.cause.at_secs.max(0.0));
                        if self.frame_number < target_frame {
                            continue;
                        }
                        self.item_once_used.insert(key);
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
                                CauseKind::AT_SECONDS,
                            );
                        }
                        continue;
                    }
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
    /// events (covers basic attacks, spells and DoTs uniformly). Item-,
    /// trait-, and unit-origin damage is skipped so cause/effect damage
    /// cannot recurse; spell-origin damage (including spell DOTs/burns)
    /// behaves like ordinary spell damage and triggers these listeners.
    fn process_item_damage_events(&mut self) {
        for _pass in 0..8 {
            let fresh: Vec<(CombatEventType, Option<UnitRef>, Option<UnitRef>, f64, DamageOrigin)> = {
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
                            e.origin,
                        )
                    })
                    .collect::<Vec<_>>();
                out
            };
            {
                let log_len = self.combat_log.borrow().len();
                self.item_event_cursor = log_len;
            }
            let mut died: Vec<(Option<UnitRef>, UnitRef)> = Vec::new();
            for (kind, source, target, damage, origin) in &fresh {
                if !origin.triggers_damage_listeners() {
                    continue;
                }
                match kind {
                    CombatEventType::DAMAGE_DEALT => {
                        if let Some(t) = target {
                            let ctx = ItemEffectCtx { target: source.clone(), damage: *damage, ..Default::default() };
                            self.fire_item_effects(t, CauseKind::TAKE_DAMAGE, &ctx);
                            self.fire_granted_cause_effects(t, CauseKind::DAMAGE_TAKEN_OR_DEALT, &ctx);
                            if *origin == DamageOrigin::BasicAttack {
                                self.fire_item_effects(t, CauseKind::STRUCK_BY_ATTACK, &ctx);
                            }
                            if t.borrow().is_alive() {
                                let t_team = t.borrow().team;
                                let enemies: Vec<UnitRef> = self
                                    .all_alive_units()
                                    .into_iter()
                                    .filter(|u| u.borrow().team != t_team)
                                    .collect();
                                let ectx = ItemEffectCtx { target: Some(t.clone()), damage: *damage, ..Default::default() };
                                for en in &enemies {
                                    self.fire_granted_cause_effects(en, CauseKind::ENEMY_BELOW_HP, &ectx);
                                    if !t.borrow().is_alive() {
                                        break;
                                    }
                                }
                            }
                        }
                        if let Some(s) = source {
                            if *damage > 0.0 {
                                let (sid, steam, sut) = {
                                    let sb = s.borrow();
                                    (sb.id, sb.team, sb.unit_type)
                                };
                                *self.team_total_damage_dealt.entry(steam).or_insert(0.0) += *damage;
                                *self.team_unit_damage_dealt.entry((steam, sut)).or_insert(0.0) += *damage;
                                if self.strongest_unit_ids.get(&(steam, sut)) == Some(&sid) {
                                    *self
                                        .team_strongest_unit_damage_dealt
                                        .entry((steam, sut))
                                        .or_insert(0.0) += *damage;
                                }
                                for tt in crate::traits::unit_traits_with_items(s, self.params.as_deref()) {
                                    *self
                                        .team_trait_damage_dealt
                                        .entry((steam, tt.as_str().to_string()))
                                        .or_insert(0.0) += *damage;
                                }
                            }
                            let ctx = ItemEffectCtx { target: target.clone(), damage: *damage, ..Default::default() };
                            self.fire_item_effects(s, CauseKind::DEAL_DAMAGE, &ctx);
                            self.fire_granted_cause_effects(s, CauseKind::DAMAGE_TAKEN_OR_DEALT, &ctx);
                        }
                    }
                    CombatEventType::UNIT_DIED => {
                        if let Some(t) = target {
                            died.push((source.clone(), t.clone()));
                        }
                    }
                    _ => {}
                }
            }
            for (killer, t) in &died {
                self.fire_item_effects(t, CauseKind::DEATH, &ItemEffectCtx::default());
                // Handle mark transfer_on_death and on_death_explode_effects (if victim actually died).
                if !t.borrow().is_alive() {
                    let (vteam, vid, vpos, death_marks): (Team, i32, Option<Pos>, Vec<StatusEffect>) = {
                        let tb = t.borrow();
                        let ms = tb
                            .active_status_effects
                            .iter()
                            .filter(|e| {
                                e.effect_type == crate::types::StatusEffectType::MARK
                                    && !e.is_expired()
                                    && (e.transfer_on_death || !e.on_death_explode_effects.is_empty())
                            })
                            .map(|e| e.clone_effect())
                            .collect();
                        (tb.team, tb.id, tb.position, ms)
                    };
                    for m in death_marks {
                        if m.transfer_on_death {
                            if let (Some(key), Some(vp)) = (m.mark_key.as_deref(), vpos) {
                                let board = self.board.borrow();
                                let mut best: Option<(f64, i32, UnitRef)> = None;
                                for u in units_of(&self.player1).into_iter().chain(units_of(&self.player2)) {
                                    let (alive, team, id, pos) = {
                                        let b = u.borrow();
                                        (b.is_alive(), b.team, b.id, b.position)
                                    };
                                    if !alive || team != vteam || id == vid {
                                        continue;
                                    }
                                    let Some(up) = pos else { continue };
                                    let d = board.l1_distance(vp, up);
                                    if best.as_ref().map(|(bd, bid, _)| d < *bd || ((d - *bd).abs() < 1e-9 && id < *bid)).unwrap_or(true) {
                                        best = Some((d, id, u));
                                    }
                                }
                                drop(board);
                                if let Some((_, _, next_host)) = best {
                                    let mut nh = next_host.borrow_mut();
                                    if let Some(ex) = nh.active_status_effects.iter_mut().find(|e| {
                                        e.effect_type == crate::types::StatusEffectType::MARK
                                            && e.mark_key.as_deref() == Some(key)
                                            && e.source_unit_id == m.source_unit_id
                                    }) {
                                        ex.stack_count += m.stack_count;
                                    } else {
                                        nh.active_status_effects.push(m.clone_effect());
                                    }
                                }
                            }
                        }
                        if !m.on_death_explode_effects.is_empty() {
                            if let (Some(src), Some(vp)) = (m.source_unit.as_ref().and_then(|w| w.upgrade()), vpos) {
                                let targets: Vec<UnitRef> = {
                                    let board = self.board.borrow();
                                    units_of(&self.player1)
                                        .into_iter()
                                        .chain(units_of(&self.player2))
                                        .filter(|u| {
                                            let b = u.borrow();
                                            b.is_alive()
                                                && b.team == vteam
                                                && b.id != vid
                                                && b.position.map(|p| board.l1_distance(vp, p) <= 1.5).unwrap_or(false)
                                        })
                                        .collect()
                                };
                                for (si, spec) in m.on_death_explode_effects.iter().enumerate() {
                                    for nt in &targets {
                                        self.apply_effect(
                                            &src,
                                            &m.name,
                                            StatusTag::Spell,
                                            900,
                                            si,
                                            spec,
                                            0.0,
                                            &ItemEffectCtx { target: Some(nt.clone()), ..Default::default() },
                                            CauseKind::DEATH,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                if !t.borrow().is_alive() {
                    let (dead_team, dead_id) = {
                        let tb = t.borrow();
                        (tb.team, tb.id)
                    };
                    let allies: Vec<UnitRef> = self
                        .all_combat_units()
                        .into_iter()
                        .filter(|u| {
                            let b = u.borrow();
                            b.is_alive() && b.team == dead_team && b.id != dead_id && !b.is_summon
                        })
                        .collect();
                    let ally_ctx = ItemEffectCtx { target: Some(t.clone()), ..Default::default() };
                    for ally in &allies {
                        self.fire_item_effects(ally, CauseKind::ALLY_DIED, &ally_ctx);
                    }
                    let enemies: Vec<UnitRef> = self
                        .all_alive_units()
                        .into_iter()
                        .filter(|u| u.borrow().team != dead_team && !u.borrow().is_summon)
                        .collect();
                    for en in &enemies {
                        self.fire_granted_cause_effects(en, CauseKind::ENEMY_DIED, &ally_ctx);
                    }
                    // Remove teamwide trait buffs for traits with `requireLivingOwner` when the last owner dies.
                    let gp_opt = self.params.clone();
                    if let Some(gp) = gp_opt {
                        let dead_traits = crate::traits::unit_traits_with_items(t, Some(&gp));
                        for tt in dead_traits {
                            let Some(def) = gp.trait_definitions.get(&tt) else { continue };
                            if !def.require_living_owner {
                                continue;
                            }
                            let any_owner_alive = allies.iter().any(|a| {
                                crate::traits::unit_traits_with_items(a, Some(&gp)).contains(&tt)
                            });
                            if !any_owner_alive {
                                let exact = format!("Trait:{}", def.name);
                                let prefix = format!("Trait:{}:", def.name);
                                for ally in &allies {
                                    ally.borrow_mut().active_status_effects.retain(|e| {
                                        e.name != exact && !e.name.starts_with(&prefix)
                                    });
                                }
                            }
                        }
                    }
                }
                if let Some(k) = killer {
                    if !Rc::ptr_eq(k, t) && k.borrow().is_alive() {
                        {
                            let mut kb = k.borrow_mut();
                            for status in kb.active_status_effects.iter_mut() {
                                if status.effect_type == crate::types::StatusEffectType::CAUSE_EFFECTS
                                    && !status.is_expired()
                                {
                                    for (si, fx) in status.cause_effects.iter().enumerate() {
                                        if fx.refill_on_kill {
                                            if let Some(c) = status.cause_counts.get_mut(si) {
                                                *c = (*c - 1).max(0);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        self.fire_item_effects(
                            k,
                            CauseKind::ON_KILL,
                            &ItemEffectCtx { target: Some(t.clone()), ..Default::default() },
                        );
                        let (kteam, ktiers) = {
                            let kb = k.borrow();
                            (kb.team, kb.active_trait_tiers.clone())
                        };
                        for (tk, tier) in ktiers {
                            if tier > 0 {
                                *self.team_trait_kills.entry((kteam, tk)).or_insert(0) += 1;
                            }
                        }
                    }
                }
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
        for u in self.all_combat_units() {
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
        for u in self.all_combat_units() {
            let b = u.borrow();
            if b.team != ht || b.id == hid || !b.is_alive() || (b.is_summon && b.is_untargetable()) {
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
                    let max_mana = b.get_max_mana();
                    b.current_mana = (b.current_mana + max_mana).min(max_mana);
                    b.cast_busy_until_frame = 0;
                    b.mana_lock_until_frame = 0;
                    b.mana_lock_mode = crate::params::ManaLockMode::Timed;
                    b.cast_impact_pending = false;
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
        self.all_combat_units()
            .into_iter()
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
            EffectTarget::ENEMIES_IN_AURA => {
                let mut out = self.enemies_within(holder, spec.aura_range);
                if spec.exclude_primary {
                    if let Some(pid) = ctx.target.as_ref().map(|t| t.borrow().id) {
                        out.retain(|u| u.borrow().id != pid);
                    }
                }
                out
            }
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
            EffectTarget::ALLIES_IN_AURA => {
                let r = if spec.aura_range > 0.0 { spec.aura_range } else { 2.0 };
                let (ht, hid, hpos) = {
                    let b = holder.borrow();
                    (b.team, b.id, b.position.unwrap_or((999, 999)))
                };
                let board = self.board.borrow();
                units_of(&self.player1)
                    .into_iter()
                    .chain(units_of(&self.player2))
                    .filter(|u| {
                        let b = u.borrow();
                        b.is_alive()
                            && b.team == ht
                            && b.id != hid
                            && b.position.map(|p| board.l2_distance(hpos, p) <= r).unwrap_or(false)
                    })
                    .collect()
            }
            EffectTarget::N_NEAREST_ENEMIES => {
                let (ht, hpos, level) = {
                    let b = holder.borrow();
                    (b.team, b.position.unwrap_or((999, 999)), b.level.max(1))
                };
                let max_t = if !spec.max_targets_by_star.is_empty() {
                    spec.max_targets_by_star[((level - 1) as usize).min(spec.max_targets_by_star.len() - 1)]
                } else {
                    spec.max_targets
                };
                let primary_id = if spec.exclude_primary {
                    ctx.target.as_ref().map(|t| t.borrow().id)
                } else {
                    None
                };
                let board = self.board.borrow();
                let mut candidates: Vec<(i32, i32, UnitRef)> = self
                    .all_combat_units()
                    .into_iter()
                    .filter_map(|u| {
                        let b = u.borrow();
                        if !b.is_alive() || b.is_untargetable() || b.team == ht || primary_id == Some(b.id) {
                            return None;
                        }
                        let p = b.position?;
                        Some((board.l1_distance(hpos, p).round() as i32, b.id, u.clone()))
                    })
                    .collect();
                candidates.sort_by_key(|(d, id, _)| (*d, *id));
                if max_t > 0 {
                    candidates.truncate(max_t as usize);
                }
                candidates.into_iter().map(|(_, _, u)| u).collect()
            }
            EffectTarget::N_NEAREST_ALLIES => {
                let (ht, hid, hpos, level) = {
                    let b = holder.borrow();
                    (b.team, b.id, b.position.unwrap_or((999, 999)), b.level.max(1))
                };
                let max_t = if !spec.max_targets_by_star.is_empty() {
                    spec.max_targets_by_star[((level - 1) as usize).min(spec.max_targets_by_star.len() - 1)]
                } else {
                    spec.max_targets
                };
                let board = self.board.borrow();
                let mut candidates: Vec<(i32, i32, UnitRef)> = self
                    .all_combat_units()
                    .into_iter()
                    .filter_map(|u| {
                        let b = u.borrow();
                        if !b.is_alive()
                            || (b.is_summon && b.is_untargetable())
                            || b.team != ht
                            || (!spec.include_caster && b.id == hid)
                        {
                            return None;
                        }
                        let p = b.position?;
                        Some((board.l1_distance(hpos, p).round() as i32, b.id, u.clone()))
                    })
                    .collect();
                candidates.sort_by_key(|(d, id, _)| (*d, *id));
                if max_t > 0 {
                    candidates.truncate(max_t as usize);
                }
                candidates.into_iter().map(|(_, _, u)| u).collect()
            }
            EffectTarget::ENEMIES_IN_CONE => {
                let (ht, hpos) = {
                    let b = holder.borrow();
                    (b.team, b.position.unwrap_or((999, 999)))
                };
                let tpos = ctx
                    .target
                    .as_ref()
                    .and_then(|t| t.borrow().position)
                    .unwrap_or((hpos.0 + 1, hpos.1));
                let primary_id = if spec.exclude_primary {
                    ctx.target.as_ref().map(|t| t.borrow().id)
                } else {
                    None
                };
                let radius = if spec.aura_range > 0.0 { spec.aura_range } else { 2.0 };
                let half_angle = (if spec.cone_angle_deg > 0.0 { spec.cone_angle_deg } else { 90.0 }) * 0.5;
                let cos_lim = half_angle.to_radians().cos();
                let (fx, fy) = ((tpos.0 - hpos.0) as f64, (tpos.1 - hpos.1) as f64);
                let flen = (fx * fx + fy * fy).sqrt().max(1e-6);
                let board = self.board.borrow();
                self.all_combat_units()
                    .into_iter()
                    .filter(|u| {
                        let b = u.borrow();
                        if !b.is_alive() || b.is_untargetable() || b.team == ht || primary_id == Some(b.id) {
                            return false;
                        }
                        let Some(p) = b.position else { return false };
                        let dist = board.l2_distance(hpos, p);
                        if dist <= 1e-6 || dist > radius + 0.5 {
                            return false;
                        }
                        let (dx, dy) = ((p.0 - hpos.0) as f64, (p.1 - hpos.1) as f64);
                        let dlen = (dx * dx + dy * dy).sqrt().max(1e-6);
                        ((fx * dx + fy * dy) / (flen * dlen)) >= cos_lim - 1e-6
                    })
                    .collect()
            }
            EffectTarget::ALL_ENEMIES => {
                let ht = holder.borrow().team;
                self.all_combat_units()
                    .into_iter()
                    .filter(|u| {
                        let b = u.borrow();
                        b.is_alive() && !b.is_untargetable() && b.team != ht
                    })
                    .collect()
            }
            EffectTarget::ENEMIES_IN_LINE => {
                let (ht, hpos) = {
                    let b = holder.borrow();
                    (b.team, b.position.unwrap_or((0, 0)))
                };
                let tpos = ctx
                    .target
                    .as_ref()
                    .and_then(|t| t.borrow().position)
                    .unwrap_or(match ht {
                        Team::TEAM_1 => (hpos.0 + 4, hpos.1),
                        _ => (hpos.0 - 4, hpos.1),
                    });
                let radius = if spec.aura_range > 0.0 { spec.aura_range } else { 6.0 };
                let (fx, fy) = ((tpos.0 - hpos.0) as f64, (tpos.1 - hpos.1) as f64);
                let flen = (fx * fx + fy * fy).sqrt().max(1e-6);
                let (ux, uy) = (fx / flen, fy / flen);
                self.all_combat_units()
                    .into_iter()
                    .filter(|u| {
                        let b = u.borrow();
                        if !b.is_alive() || b.is_untargetable() || b.team == ht {
                            return false;
                        }
                        let Some(p) = b.position else { return false };
                        let (dx, dy) = ((p.0 - hpos.0) as f64, (p.1 - hpos.1) as f64);
                        let proj = dx * ux + dy * uy;
                        if proj <= 0.0 || proj > radius + 0.5 {
                            return false;
                        }
                        let perp = (dx * uy - dy * ux).abs();
                        perp <= 0.95
                    })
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
    fn effect_scaled_value(holder: &UnitRef, spec: &EffectSpec) -> f64 {
        let b = holder.borrow();
        let level = b.level.max(1);
        let base = if spec.values_by_star.is_empty() {
            spec.value
        } else {
            let idx = (level - 1) as usize;
            spec.values_by_star[idx.min(spec.values_by_star.len() - 1)]
        };
        let mult = b.params.star_spell_fallback_multiplier;
        let no_ext = spec.no_star_extrapolate;
        let caster_bonus = spec.attack_damage_base.at_level_with_fallback(level, mult, no_ext) * b.get_attack_damage() / 100.0
            + spec.spell_power_base.at_level_with_fallback(level, mult, no_ext) * b.get_spell_power() / 100.0
            + spec.max_health_ratio.at_level_with_fallback(level, mult, no_ext) * b.get_max_health()
            + spec.defense_ratio.at_level_with_fallback(level, mult, no_ext) * b.get_defense()
            + spec.resistance_ratio.at_level_with_fallback(level, mult, no_ext) * b.get_resistance();
        base + caster_bonus
    }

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
        let duration_secs = if !spec.duration_by_star.is_empty() {
            let lvl = holder.borrow().level.max(1) as usize;
            spec.duration_by_star[(lvl - 1).min(spec.duration_by_star.len() - 1)]
        } else if spec.duration_secs <= 0.0 && default_duration_secs > 0.0 {
            default_duration_secs
        } else {
            spec.duration_secs
        };
        let (holder_id, holder_team) = {
            let b = holder.borrow();
            (b.id, b.team)
        };
        let damage_origin = DamageOrigin::from_status_tag(source_tag);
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

        let three_star_trait_mult: f64 = if let Some(tk) = spec.scale_by_three_star_trait.as_deref() {
            let tt = crate::traits::TraitType::new(tk);
            let cnt = self
                .all_alive_units()
                .iter()
                .filter(|u| {
                    let ub = u.borrow();
                    ub.team == holder_team
                        && !ub.is_summon
                        && !ub.is_placeable_token()
                        && ub.level >= 3
                        && crate::traits::unit_traits_with_items(u, self.params.as_deref()).contains(&tt)
                })
                .count();
            cnt as f64
        } else {
            1.0
        };
        let mut reset_trait_dmg_key: Option<String> = None;
        for target in self.resolve_effect_targets(holder, spec, ctx) {
            if !Rc::ptr_eq(&target, holder) && target.borrow().is_placeable_token() {
                continue;
            }
            if !Self::effect_roles_match(&target, spec) {
                continue;
            }
            if let Some(rm) = &spec.require_target_mark {
                if !target.borrow().has_mark(rm) {
                    continue;
                }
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
                    let mut value = Self::effect_scaled_value(holder, spec);
                    if spec.value_at_zero_hp != 0.0 {
                        let (ch, mh) = {
                            let b = target.borrow();
                            (b.current_health, b.get_max_health().max(1.0))
                        };
                        let missing_frac = (1.0 - ch / mh).clamp(0.0, 1.0);
                        value += (spec.value_at_zero_hp - value) * missing_frac;
                    }
                    if spec.scale_by_player_level {
                        let lvl = self.team_player_level.get(&holder_team).copied().unwrap_or(1) as f64;
                        value *= lvl;
                    }
                    if let Some(ck) = spec.scale_by_player_counter.as_deref() {
                        let cv = holder
                            .borrow()
                            .active_player_counters
                            .get(ck)
                            .copied()
                            .unwrap_or(0.0);
                        value *= cv;
                    }
                    if let Some(mk) = spec.scale_by_mark_secs.as_deref() {
                        let secs = self
                            .team_mark_secs
                            .get(&(holder_team, mk.to_string()))
                            .copied()
                            .unwrap_or(0.0);
                        let step = if spec.mark_secs_step > 0.0 { spec.mark_secs_step } else { 1.0 };
                        value *= (secs / step).floor();
                    }
                    if spec.scale_by_active_traits {
                        let gp_opt = self.params.as_deref();
                        let active_non_unique = self
                            .trait_snapshots
                            .get(&holder_team)
                            .map(|list| {
                                list.iter()
                                    .filter(|s| {
                                        s.is_active
                                            && !gp_opt
                                                .and_then(|g| g.trait_definitions.get(&s.trait_type))
                                                .map(|d| d.is_unique)
                                                .unwrap_or(false)
                                    })
                                    .count()
                            })
                            .unwrap_or(0) as f64;
                        value *= active_non_unique;
                    }
                    if spec.pct_of_stat {
                        let cur = {
                            let b = target.borrow();
                            match stat {
                                StatType::AD => b.get_ad(),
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
                    if spec.value_at_zero_hp != 0.0 || spec.scale_by_player_level || spec.scale_by_active_traits || spec.scale_by_mark_secs.is_some() {
                        let mut tb = target.borrow_mut();
                        if let Some(ex) = tb.active_status_effects.iter_mut().find(|e| {
                            e.effect_type == crate::types::StatusEffectType::STAT_BUFF
                                && e.name == stack_name
                                && e.source_unit_id == holder_id
                        }) {
                            ex.buff_value = value;
                        }
                    }
                    if spec.decay {
                        let mut tb = target.borrow_mut();
                        if let Some(ex) = tb.active_status_effects.iter_mut().find(|e| {
                            e.effect_type == crate::types::StatusEffectType::STAT_BUFF
                                && e.name == stack_name
                                && e.source_unit_id == holder_id
                        }) {
                            ex.buff_decays = true;
                            ex.initial_buff_value = value;
                            ex.buff_value = value;
                        }
                    }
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
                        for u in self.all_combat_units() {
                            let b = u.borrow();
                            if b.team != ht || !b.is_alive() {
                                continue;
                            }
                            if let Some(hut) = &spec.heal_unit_type {
                                if !b.unit_type.as_str().eq_ignore_ascii_case(hut) {
                                    continue;
                                }
                            } else if b.is_summon {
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
                        0 => (StatType::AD, spec.value, false),
                        1 => (StatType::SPELL_POWER, spec.value, false),
                        2 => (StatType::ATTACK_SPEED, spec.value / 100.0, false),
                        _ => (StatType::CRIT_RATE, spec.value / 100.0, false),
                    };
                    let tags = source_tags(spec, &[], is_aura, source_tag);
                    self.gain_stat_buff(&target, holder_id, holder_team, &stack_name, stat, value, mult, spec.max_stacks, duration_secs, &tags);
                }
                EffectKind::HEAL_SELF => {
                    let scaled = Self::effect_scaled_value(holder, spec);
                    let amount = {
                        let b = target.borrow();
                        let mh = b.get_max_health();
                        let pct_part = if spec.use_missing_hp { spec.value_pct * (mh - b.current_health).max(0.0) } else { spec.value_pct * mh };
                        (scaled + pct_part) * three_star_trait_mult
                    };
                    if amount > 0.0 {
                        let dmg = Damage { value: amount, heal: true, frame_number: self.frame_number, spell_name: Some(source_name.clone()), ..Damage::new(amount, self.frame_number) };
                        crate::unit::Unit::heal(&target, dmg, Some(holder), &source_name);
                    }
                }
                EffectKind::SHIELD_SELF => {
                    let scaled = Self::effect_scaled_value(holder, spec);
                    let base_pool = {
                        let tb = target.borrow();
                        if spec.use_heal_shield_received {
                            tb.healing_and_shielding_received
                        } else {
                            tb.get_max_health()
                        }
                    };
                    let amount = (scaled + spec.value_pct * base_pool)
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
                        let mut tb = target.borrow_mut();
                        tb.active_status_effects.push(eff);
                        tb.healing_and_shielding_received += amount;
                    }
                }
                EffectKind::DAMAGE_TARGET => {
                    let repeats = spec.repeat_count.max(1);
                    let level = holder.borrow().level.max(1);
                    let eff_value_pct = if spec.value_pct_by_star.is_empty() {
                        spec.value_pct
                    } else {
                        let idx = (level - 1) as usize;
                        spec.value_pct_by_star[idx.min(spec.value_pct_by_star.len() - 1)]
                    };
                    let trig_mult = if spec.scale_by_triggers {
                        ctx.trigger_count.max(0) as f64
                    } else if let Some(sk) = spec.scale_by_stack_key.as_deref() {
                        let suffix = format!(":sk:{sk}");
                        let stacks: i32 = holder
                            .borrow()
                            .active_status_effects
                            .iter()
                            .filter(|e| !e.is_expired() && (e.name.ends_with(&suffix) || e.mark_key.as_deref() == Some(sk)))
                            .map(|e| e.stack_count)
                            .sum();
                        stacks.max(0) as f64
                    } else {
                        1.0
                    };
                    for _ in 0..repeats {
                        if !target.borrow().is_alive() {
                            break;
                        }
                        let amount = if let Some(tk) = spec.use_trait_damage_dealt.as_deref() {
                            if spec.reset_trait_damage_dealt {
                                reset_trait_dmg_key = Some(tk.to_string());
                            }
                            let td = self
                                .team_trait_damage_dealt
                                .get(&(holder_team, tk.to_string()))
                                .copied()
                                .unwrap_or(0.0);
                            eff_value_pct * td
                        } else if spec.use_mana_spent {
                            spec.value * ctx.mana_spent
                        } else if spec.use_damage_taken {
                            spec.value * ctx.damage
                        } else {
                            let scaled = Self::effect_scaled_value(holder, spec);
                            let b = target.borrow();
                            (scaled + eff_value_pct * if spec.use_current_hp { b.current_health } else { b.get_max_health() }) * trig_mult * three_star_trait_mult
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
                                origin: damage_origin,
                                ..Damage::new(amount, self.frame_number)
                            };
                            crate::unit::Unit::take_damage(&target, dmg, Some(holder), &source_name);
                        }
                    }
                }
                EffectKind::APPLY_STATUS => {
                    if !target.borrow().is_alive() {
                        continue;
                    }
                    match spec.status.as_deref() {
                        Some("burn") | Some("dot") => {
                            let is_burn = spec.status.as_deref() == Some("burn");
                            let dtype = spec.damage_type.unwrap_or(DamageType::TRUE);
                            let secs = if duration_secs > 0.0 { duration_secs } else { 5.0 };
                            let per_sec = spec.value_pct * target.borrow().get_max_health();
                            let total_frames = self.seconds_to_frames(secs);
                            let base_tags: &[StatusTag] = if is_burn {
                                &[StatusTag::Debuff, StatusTag::Dot, StatusTag::Burn]
                            } else {
                                &[StatusTag::Debuff, StatusTag::Dot]
                            };
                            let tags = source_tags(spec, base_tags, is_aura, source_tag);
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
                                    existing.damage_origin = DamageOrigin::Burn;
                                    existing.can_crit = false;
                                    existing.crit_rate = 0.0;
                                    existing.crit_dmg = 1.0;
                                    refreshed = true;
                                }
                            }
                            if !refreshed {
                                let burn_tick_interval = self.seconds_to_frames(1.0).max(1);
                                let mut eff = StatusEffect::create_do_t(
                                    &stack_name, holder_id, holder_team, per_sec, dtype,
                                    total_frames, burn_tick_interval, Some(holder), false, 0.0, 1.0,
                                )
                                .with_damage_origin(DamageOrigin::Burn)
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
                        Some("mark") => {
                            if let Some(key) = spec.status_key.as_deref() {
                                let add_stacks = (spec.value.round() as i32).max(1);
                                let tags = source_tags(spec, &[StatusTag::Debuff, StatusTag::Mark], is_aura, source_tag);
                                let mut t = target.borrow_mut();
                                if let Some(existing) = t.active_status_effects.iter_mut().find(|e| {
                                    e.effect_type == crate::types::StatusEffectType::MARK
                                        && e.mark_key.as_deref() == Some(key)
                                        && e.source_unit_id == holder_id
                                }) {
                                    let next = existing.stack_count + add_stacks;
                                    existing.stack_count = if spec.max_stacks > 0 {
                                        next.min(spec.max_stacks)
                                    } else {
                                        next
                                    };
                                    existing.set_duration(dur_frames);
                                    existing.applied_frame = self.frame_number;
                                    existing.add_tags(&tags);
                                } else {
                                    let stacks = if spec.max_stacks > 0 {
                                        add_stacks.min(spec.max_stacks)
                                    } else {
                                        add_stacks
                                    };
                                    let mut eff = StatusEffect::create_mark(
                                        &stack_name, key, holder_id, holder_team, dur_frames, stacks,
                                    )
                                    .with_tags(&tags);
                                    eff.transfer_on_death = spec.transfer_on_death;
                                    eff.on_death_explode_effects = spec.on_death_explode_effects.clone();
                                    eff.mark_damage_dealt_reduction = spec.mark_damage_dealt_reduction;
                                    eff.source_unit = Some(Rc::downgrade(holder));
                                    eff.applied_frame = self.frame_number;
                                    t.active_status_effects.push(eff);
                                }
                            }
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
                    if !t.is_mana_locked() {
                        let amp = 1.0 + t.get_mana_amp();
                        let mm = t.get_max_mana();
                        t.current_mana = (t.current_mana + spec.value * amp).min(mm);
                    }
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
                EffectKind::REPOSITION_NEARBY => {
                    let (sp_opt, t_team, t_range, is_ranged, target_pos) = {
                        let tb = target.borrow();
                        let tp = ctx
                            .target
                            .as_ref()
                            .and_then(|t| t.borrow().position)
                            .or_else(|| tb.current_target().and_then(|t| t.borrow().position));
                        (tb.position, tb.team, tb.get_range(), tb.get_range() > 1.5, tp)
                    };
                    if let Some(sp) = sp_opt {
                        let enemies: Vec<(i32, Pos)> = self
                            .board
                            .borrow()
                            .get_units()
                            .into_iter()
                            .filter_map(|u| {
                                let b = u.borrow();
                                if b.is_alive() && !b.is_untargetable() && b.team != t_team {
                                    b.position.map(|p| (b.id, p))
                                } else {
                                    None
                                }
                            })
                            .collect();
                        let dest = {
                            let bb = self.board.borrow();
                            crate::board::find_dash_destination(
                                &bb,
                                &crate::board::DashQuery {
                                    origin: sp,
                                    target_pos,
                                    attack_range: t_range,
                                    is_ranged,
                                    mode: spec.dash_mode,
                                    steps: spec.dash_steps.max(1),
                                    closest_enemies: spec.dash_closest_enemies,
                                    aoe_radius: spec.aura_range,
                                    allow_stay: false,
                                    enemies: &enemies,
                                },
                            )
                        };
                        if let Some(dest) = dest {
                            self.board.borrow_mut().move_unit(sp, dest);
                        }
                    }
                }
                EffectKind::DASH_TO_TARGET => {
                    let dest_target = ctx.target.clone().or_else(|| target.borrow().current_target());
                    let (sp_opt, t_team, t_range, is_ranged) = {
                        let tb = target.borrow();
                        (tb.position, tb.team, tb.get_range(), tb.get_range() > 1.5)
                    };
                    if let (Some(sp), Some(dt)) = (sp_opt, dest_target) {
                        let tp_opt = dt.borrow().position;
                        if let Some(tp) = tp_opt {
                            let enemies: Vec<(i32, Pos)> = self
                                .board
                                .borrow()
                                .get_units()
                                .into_iter()
                                .filter_map(|u| {
                                    let b = u.borrow();
                                    if b.is_alive() && !b.is_untargetable() && b.team != t_team {
                                        b.position.map(|p| (b.id, p))
                                    } else {
                                        None
                                    }
                                })
                                .collect();
                            let mode = if spec.dash_mode == crate::params::DashMode::Auto {
                                if is_ranged {
                                    crate::params::DashMode::FarthestFromEnemies
                                } else {
                                    crate::params::DashMode::AroundTarget
                                }
                            } else {
                                spec.dash_mode
                            };
                            let dest = {
                                let bb = self.board.borrow();
                                crate::board::find_dash_destination(
                                    &bb,
                                    &crate::board::DashQuery {
                                        origin: sp,
                                        target_pos: Some(tp),
                                        attack_range: t_range,
                                        is_ranged,
                                        mode,
                                        steps: spec.dash_steps.max(1),
                                        closest_enemies: spec.dash_closest_enemies,
                                        aoe_radius: spec.aura_range,
                                        allow_stay: true,
                                        enemies: &enemies,
                                    },
                                )
                            };
                            if let Some(dest) = dest {
                                if dest != sp {
                                    self.board.borrow_mut().move_unit(sp, dest);
                                }
                            }
                        }
                    }
                }
                EffectKind::CONVERT_STAT => {
                    let (Some(src_stat), Some(dst_stat)) = (spec.source_stat, spec.stat) else { continue };
                    let bonus_val = match src_stat {
                        StatType::ATTACK_SPEED => {
                            if !target.borrow().has_status_tag(StatusTag::FixedAttackSpeed) {
                                let lock = StatusEffect::create_stat_buff(
                                    &format!("{stack_name}:lock"), holder_id, holder_team,
                                    StatType::HEALTH, 0.0, StatusEffect::PERMANENT_DURATION, false, false,
                                ).with_tags(&[StatusTag::FixedAttackSpeed]);
                                target.borrow_mut().active_status_effects.push(lock);
                            }
                            target.borrow().raw_bonus_attack_speed_pct() * 100.0
                        }
                        StatType::AD => (target.borrow().get_ad() - target.borrow().base_stats.ad).max(0.0),
                        StatType::SPELL_POWER => (target.borrow().get_spell_power() - target.borrow().base_stats.spell_power).max(0.0),
                        StatType::DEFENSE => target.borrow().get_defense().max(0.0),
                        StatType::RESISTANCE => target.borrow().get_resistance().max(0.0),
                        _ => 0.0,
                    };
                    let granted = bonus_val * spec.value;
                    let conv_name = format!("{stack_name}:conv");
                    let mut tb = target.borrow_mut();
                    tb.active_status_effects.retain(|e| !(e.name == conv_name && e.source_unit_id == holder_id));
                    if granted.abs() > 1e-6 {
                        let tags = source_tags(spec, &[], is_aura, source_tag);
                        let eff = StatusEffect::create_stat_buff(
                            &conv_name, holder_id, holder_team, dst_stat,
                            granted, StatusEffect::PERMANENT_DURATION, false, false,
                        ).with_tags(&tags);
                        tb.active_status_effects.push(eff);
                    }
                }
                EffectKind::SWITCH_FORM => {
                    self.switch_unit_form(&target, spec.form_key.clone());
                }
                EffectKind::SUMMON_UNIT => {
                    let Some(ut) = spec.summon_unit_type.as_deref() else { continue };
                    let level = holder.borrow().level.max(1);
                    let anchor = if spec.summon_near_target {
                        ctx.target.as_ref().and_then(|t| t.borrow().position).or_else(|| holder.borrow().position)
                    } else {
                        holder.borrow().position
                    };
                    let sc = (spec.summon_count.at_level(level).round() as i32).max(1);
                    self.spawn_summon_ext(
                        holder,
                        anchor,
                        ut,
                        sc,
                        spec.summon_duration_secs,
                        spec.summon_max_attacks,
                        spec.summon_inherit_owner_stats,
                        spec.summon_ad_scale.at_level(level),
                        spec.summon_sp_scale.at_level(level),
                        spec.summon_hp_scale.at_level(level),
                        spec.summon_copy_combined_items,
                        spec.summon_scale_by_trait_stars.as_deref(),
                    );
                }
                EffectKind::EMIT_META => {
                    let Some(mk) = spec.meta_kind.as_deref() else { continue };
                    if spec.meta_require_pvp && !self.is_pvp_combat {
                        continue;
                    }
                    if spec.meta_chance > 0.0 && spec.meta_chance < 1.0 && self.rng.next_double() >= spec.meta_chance {
                        continue;
                    }
                    let level = holder.borrow().level.max(1);
                    let amt = if spec.meta_amount_by_star.is_empty() {
                        spec.meta_amount
                    } else {
                        spec.meta_amount_by_star[((level - 1) as usize).min(spec.meta_amount_by_star.len() - 1)]
                    };
                    if mk == "spawn_bench_unit" {
                        if holder.borrow().is_summon {
                            continue;
                        }
                        let (unit_type, trait_key) = if spec.meta_from_target {
                            let Some(t) = &ctx.target else { continue };
                            let tb = t.borrow();
                            if tb.is_summon {
                                continue;
                            }
                            (Some(tb.unit_type), None)
                        } else if let Some(k) = spec.meta_key.as_deref() {
                            (Some(crate::types::UnitType::new(k)), None)
                        } else {
                            (None, spec.meta_on_threshold_trait_copy.clone())
                        };
                        self.meta_events.push(CombatMetaEvent::SpawnBenchUnit {
                            team: holder_team,
                            unit_type,
                            trait_key,
                            count: (amt.round() as i32).max(1),
                        });
                        continue;
                    }
                    if mk == "player_counter" {
                        if holder.borrow().is_summon {
                            continue;
                        }
                        let Some(key) = spec.meta_key.as_deref() else { continue };
                        let final_delta = if spec.meta_scale_by_damage { amt * ctx.damage } else { amt };
                        self.meta_events.push(CombatMetaEvent::IncrementPlayerCounter {
                            team: holder_team,
                            key: key.to_string(),
                            delta: final_delta,
                            threshold: spec.meta_threshold_value,
                            on_threshold_trait_copy: spec.meta_on_threshold_trait_copy.clone(),
                        });
                        continue;
                    }
                    self.process_emit_meta(
                        holder,
                        mk,
                        spec.meta_key.as_deref(),
                        amt,
                        spec.meta_amount_random_max,
                        spec.meta_per_gold_step,
                        spec.meta_max_gold_steps,
                        spec.meta_require_rerolled,
                        spec.meta_require_pvp,
                        spec.meta_target_unit_type.as_deref(),
                        spec.meta_interval_rounds,
                        spec.meta_threshold_value,
                        spec.meta_threshold_step,
                        spec.meta_threshold_consume,
                        spec.meta_on_threshold_gold,
                        spec.meta_on_threshold_component,
                        spec.meta_on_threshold_emblem,
                        spec.meta_on_threshold_form.as_deref(),
                    );
                }
                EffectKind::STEAL_STAT => {
                    let Some(stat) = spec.stat else { continue };
                    let cur = {
                        let tb = target.borrow();
                        match stat {
                            StatType::AD => tb.get_ad(),
                            StatType::SPELL_POWER => tb.get_spell_power(),
                            StatType::ATTACK_SPEED => tb.get_attack_speed(),
                            StatType::DEFENSE => tb.get_defense(),
                            StatType::RESISTANCE => tb.get_resistance(),
                            StatType::CRIT_RATE => tb.get_crit_rate(),
                            _ => 0.0,
                        }
                    };
                    let stolen = if spec.pct_of_stat {
                        (cur * spec.value).max(0.0)
                    } else {
                        spec.value.min(cur.max(0.0))
                    };
                    if stolen <= 1e-6 {
                        continue;
                    }
                    let tags = source_tags(spec, &[], is_aura, source_tag);
                    self.gain_stat_buff(&target, holder_id, holder_team, &format!("{stack_name}:debuff"), stat, -stolen, false, 1, duration_secs, &tags);
                    self.gain_stat_buff(holder, holder_id, holder_team, &format!("{stack_name}:buff"), stat, stolen, false, 0, duration_secs, &tags);
                }
                EffectKind::LINK_ALLY => {
                    let Some(partner_key) = spec.link_target_unit_type.as_deref() else { continue };
                    let partner_ut = crate::types::UnitType::new(partner_key);
                    let team_units = if holder_team == Team::TEAM_1 {
                        units_of(&self.player1)
                    } else {
                        units_of(&self.player2)
                    };
                    let Some(partner) = crate::unit::strongest_unit_of_type(&team_units, partner_ut) else {
                        continue;
                    };
                    if Rc::ptr_eq(&partner, &target) {
                        continue;
                    }
                    let tags = source_tags(spec, &[StatusTag::Buff], is_aura, source_tag);
                    let mut eff = StatusEffect::create_stat_buff(
                        &format!("{stack_name}:LINK"),
                        holder_id,
                        holder_team,
                        StatType::HEALTH,
                        0.0,
                        dur_frames,
                        false,
                        false,
                    )
                    .with_tags(&tags);
                    eff.redirect_target = Some(Rc::downgrade(&partner));
                    eff.redirect_pct = spec.link_redirect_pct.clamp(0.0, 1.0);
                    eff.heal_partner_pct_dealt = spec.link_heal_partner_pct.max(0.0);
                    eff.applied_frame = self.frame_number;
                    target.borrow_mut().active_status_effects.push(eff);
                }
                EffectKind::EXECUTE_TARGET => {
                    if target.borrow().is_alive() {
                        let lethal = target.borrow().get_max_health().max(1.0) * 10.0;
                        let dmg = Damage {
                            value: lethal,
                            frame_number: self.frame_number,
                            dmg_type: Some(DamageType::TRUE),
                            source_unit_id: Some(holder_id),
                            target_unit_id: Some(target.borrow().id),
                            spell_name: Some(source_name.clone()),
                            is_redirected: true,
                            ..Damage::new(lethal, self.frame_number)
                        };
                        crate::unit::Unit::take_damage(&target, dmg, Some(holder), &source_name);
                    }
                }
                EffectKind::ASCEND_STAR => {
                    let desired = spec.ascend_level.max(4);
                    let mut tb = target.borrow_mut();
                    if tb.is_alive() && tb.level < desired {
                        let old_mh = tb.get_max_health().max(1.0);
                        let frac = (tb.current_health / old_mh).clamp(0.0, 1.0);
                        let prev = tb.level;
                        tb.pre_ascend_level.get_or_insert(prev);
                        tb.level = desired;
                        if let Some(ref s) = tb.base_stats.spell {
                            s.borrow_mut().update_level(desired);
                        }
                        let new_mh = tb.get_max_health();
                        tb.current_health = (new_mh * frac).max(1.0);
                    }
                }
                EffectKind::EQUIP_RANDOM_ITEMS => unreachable!(),
            }
        }
        if let Some(tk) = reset_trait_dmg_key {
            self.team_trait_damage_dealt.insert((holder_team, tk), 0.0);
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

        let mut strongest_id_map: HashMap<i32, i32> = HashMap::new();
        for u in units_of(&self.player1).into_iter().chain(units_of(&self.player2)) {
            if let Some(cu) = unit_map.get(&(Rc::as_ptr(&u) as usize)) {
                strongest_id_map.insert(u.borrow().id, cu.borrow().id);
            }
        }
        let strongest_unit_ids = self
            .strongest_unit_ids
            .iter()
            .map(|(k, old_id)| (*k, strongest_id_map.get(old_id).copied().unwrap_or(*old_id)))
            .collect();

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
            item_target_once_used: self.item_target_once_used.clone(),
            team_trigger_counts: self.team_trigger_counts.clone(),
            team_target_once_used: self.team_target_once_used.clone(),
            team_total_damage_dealt: self.team_total_damage_dealt.clone(),
            team_unit_damage_dealt: self.team_unit_damage_dealt.clone(),
            strongest_unit_ids,
            team_strongest_unit_damage_dealt: self.team_strongest_unit_damage_dealt.clone(),
            team_trait_damage_dealt: self.team_trait_damage_dealt.clone(),
            team_mark_secs: self.team_mark_secs.clone(),
            team_trait_casts: self.team_trait_casts.clone(),
            team_trait_kills: self.team_trait_kills.clone(),
            item_periodic_next: self.item_periodic_next.clone(),
            item_event_cursor: self.item_event_cursor,
            summons: crate::unit::Unit::clone_set(&self.summons, &mut unit_map, &mut item_map),
            meta_events: self.meta_events.clone(),
            team_player_gold: self.team_player_gold.clone(),
            team_player_level: self.team_player_level.clone(),
            team_rerolled_this_round: self.team_rerolled_this_round.clone(),
            is_pvp_combat: self.is_pvp_combat,
            combat_won_fired: self.combat_won_fired,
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
                origin: ev.origin,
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
        for u in units_of(&fork.player1)
            .iter()
            .chain(units_of(&fork.player2).iter())
            .chain(fork.summons.iter())
        {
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
mod tests;
