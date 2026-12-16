use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::{Rc, Weak};

use crate::params::{
    GameParams, SpellDefinition, SpellEffectConfig, SpellEffectKind, SpellEffectTarget,
    SpellTargetKind,
};
use crate::status::{Damage, StatusEffect};
use crate::types::{DamageOrigin, DamageType, StatType, StatusEffectType, StatusTag};
use crate::{BoardRef, Pos, SpellRef, UnitRef};

/// Runtime spell instance. All behavior, scaling, targeting, description
/// template, and visuals come from a config-defined `SpellDefinition`; no
/// spell names or spell implementations are compiled in.
#[derive(Debug)]
pub struct Spell {
    pub name: String,
    pub definition: SpellDefinition,
    pub level: i32,
    pub range: f64,
    pub spell_delay_secs: f64,
    pub ranged: bool,
    /// C# AbstractSpell.SpellPower (never updated from the caster in C#; stays 1.0).
    pub spell_power: f64,
    pub target: Option<Weak<RefCell<crate::unit::Unit>>>,
    pub target_position: Option<Pos>,
    /// Dynamic target range for in-range target kinds (reset per round,
    /// increased per cast when configured).
    pub target_range: i32,
    pub last_chain_positions: Vec<Pos>,
    pub original_target: Option<Weak<RefCell<crate::unit::Unit>>>,
}

impl Spell {
    pub fn from_definition(key: &str, definition: SpellDefinition) -> Self {
        let name = if definition.name.trim().is_empty() {
            key.to_string()
        } else {
            definition.name.clone()
        };
        let target_range = definition.target.initial_range;
        let range = definition.range;
        let spell_delay_secs = definition.spell_delay_secs;
        let ranged = definition.ranged;
        Self {
            name,
            definition,
            level: 1,
            range,
            spell_delay_secs,
            ranged,
            spell_power: 1.0,
            target: None,
            target_position: None,
            target_range,
            last_chain_positions: Vec::new(),
            original_target: None,
        }
    }

    fn scaled_f(base: f64, per_level: f64, level: i32) -> f64 {
        base + (level - 1).max(0) as f64 * per_level
    }

    fn scaled_i(base: i32, per_level: i32, level: i32) -> i32 {
        base + (level - 1).max(0) * per_level
    }

    /// Pick an explicit per-star value when supplied, otherwise use the legacy
    /// linear `base + (level - 1) * per_level` formula.
    fn scaled_value(
        &self,
        values_by_star: &[f64],
        base: f64,
        per_level: f64,
    ) -> f64 {
        if values_by_star.is_empty() {
            Self::scaled_f(base, per_level, self.level)
        } else {
            let idx = (self.level.max(1) - 1) as usize;
            values_by_star[idx.min(values_by_star.len() - 1)]
        }
    }

    /// Caster-stat scaling contribution for an effect. AD/SP base values are
    /// scaled by the caster's effective AD / SP divided by 100; max-HP,
    /// Armor and MR remain direct caster-stat ratios.
    fn caster_ratio_bonus(&self, effect: &SpellEffectConfig, source: &UnitRef) -> f64 {
        let b = source.borrow();
        effect.attack_damage_base.at_level(self.level) * b.get_attack_damage() / 100.0
            + effect.spell_power_base.at_level(self.level) * b.get_spell_power() / 100.0
            + effect.max_health_ratio.at_level(self.level) * b.get_max_health()
            + effect.defense_ratio.at_level(self.level) * b.get_defense()
            + effect.resistance_ratio.at_level(self.level) * b.get_resistance()
    }

    fn missing_health_multiplier(&self, effect: &SpellEffectConfig, source: &UnitRef) -> f64 {
        if effect.missing_health_scale <= 0.0 {
            return 1.0;
        }
        let b = source.borrow();
        let max_hp = b.get_max_health();
        let missing = if max_hp > 0.0 {
            (1.0 - b.current_health / max_hp).clamp(0.0, 1.0)
        } else {
            0.0
        };
        1.0 + effect.missing_health_scale * missing
    }

    fn fmt_seconds(v: f64) -> String {
        if !v.is_finite() {
            return "0".to_string();
        }
        if (v - v.round()).abs() < 1e-9 {
            return format!("{}", v.round() as i64);
        }
        let s = format!("{v:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }

    /// Unified status tags for effects cast by this spell: shared Spell
    /// source tag + effect-category tags + spell-wide tags + effect tags.
    pub fn effect_tags(&self, extra: &[StatusTag], effect_tags: &[StatusTag]) -> Vec<StatusTag> {
        let mut tags = vec![StatusTag::Spell];
        tags.extend_from_slice(extra);
        tags.extend_from_slice(&self.definition.tags);
        tags.extend_from_slice(effect_tags);
        tags
    }

    fn first_effect(&self, kind: SpellEffectKind) -> Option<&SpellEffectConfig> {
        self.definition.effects.iter().find(|e| e.kind == kind)
    }

    fn template_value(&self, key: &str) -> Option<String> {
        match key {
            "damage" => {
                let e = self.first_effect(SpellEffectKind::DAMAGE)?;
                let v = Self::scaled_value(
                    self,
                    &e.values_by_star,
                    e.base_damage,
                    e.damage_per_level,
                ) * self.spell_power;
                Some((v as i32).to_string())
            }
            "splash_damage" => {
                let e = self
                    .definition
                    .effects
                    .iter()
                    .find(|e| e.kind == SpellEffectKind::DAMAGE && e.splash_ratio > 0.0)?;
                let v = Self::scaled_value(
                    self,
                    &e.values_by_star,
                    e.base_damage,
                    e.damage_per_level,
                ) * self.spell_power
                    * e.splash_ratio;
                Some((v as i32).to_string())
            }
            "bounces" => {
                let e = self
                    .definition
                    .effects
                    .iter()
                    .find(|e| e.kind == SpellEffectKind::DAMAGE && e.chain_bounces > 0)?;
                Some(Self::scaled_i(e.chain_bounces, e.chain_bounces_per_level, self.level).to_string())
            }
            "damage_reduction_pct" => {
                let e = self
                    .definition
                    .effects
                    .iter()
                    .find(|e| e.kind == SpellEffectKind::DAMAGE && e.chain_bounces > 0)?;
                Some(((e.chain_damage_reduction * 100.0) as i32).to_string())
            }
            "shield_amount" => {
                let e = self.first_effect(SpellEffectKind::SHIELD)?;
                let v = Self::scaled_value(
                    self,
                    &e.values_by_star,
                    e.amount,
                    e.amount_per_level,
                ) * self.spell_power;
                Some((v as i32).to_string())
            }
            "shield_duration" => {
                let e = self.first_effect(SpellEffectKind::SHIELD)?;
                let secs = Self::scaled_f(
                    e.duration_secs,
                    e.duration_per_level_secs,
                    self.level,
                );
                Some(Self::fmt_seconds(secs))
            }
            "heal_amount" => {
                let e = self.first_effect(SpellEffectKind::HEAL)?;
                let v = Self::scaled_value(
                    self,
                    &e.values_by_star,
                    e.amount,
                    e.amount_per_level,
                ) * self.spell_power;
                Some((v as i32).to_string())
            }
            "buff_pct" => {
                let e = self.first_effect(SpellEffectKind::STAT_BUFF)?;
                let v = Self::scaled_value(
                    self,
                    &e.values_by_star,
                    e.amount,
                    e.amount_per_level,
                ) * 100.0;
                Some(format!("{v:.1}"))
            }
            "stun_duration" => {
                let e = self.first_effect(SpellEffectKind::STUN)?;
                let secs = Self::scaled_f(
                    e.duration_secs,
                    e.duration_per_level_secs,
                    self.level,
                );
                Some(Self::fmt_seconds(secs))
            }
            "radius" => {
                let e = self
                    .definition
                    .effects
                    .iter()
                    .find(|e| e.kind == SpellEffectKind::STUN)
                    .or_else(|| self.first_effect(SpellEffectKind::DAMAGE))?;
                Some(e.radius.to_string())
            }
            "dot_damage" => {
                let e = self.first_effect(SpellEffectKind::DOT)?;
                let v = Self::scaled_value(
                    self,
                    &e.values_by_star,
                    e.damage_per_tick,
                    e.damage_per_tick_per_level,
                ) * self.spell_power;
                Some((v as i32).to_string())
            }
            "tick_interval" => {
                let e = self.first_effect(SpellEffectKind::DOT)?;
                Some(Self::fmt_seconds(e.tick_interval_secs))
            }
            "dot_duration" => {
                let e = self.first_effect(SpellEffectKind::DOT)?;
                let secs = Self::scaled_f(
                    e.duration_secs,
                    e.duration_per_level_secs,
                    self.level,
                );
                Some(Self::fmt_seconds(secs))
            }
            "target_range" => Some(self.target_range.to_string()),
            "range_increase_per_cast" => {
                Some(self.definition.target.range_increase_per_cast.to_string())
            }
            "range" => Some(self.range.to_string()),
            _ => None,
        }
    }

    /// Description generated from the spell's configured template with live
    /// level-scaled effect values substituted.
    pub fn description(&self) -> String {
        let template = &self.definition.description;
        if template.trim().is_empty() {
            return format!("Casts {}.", self.name);
        }
        let mut out = String::new();
        let mut rest = template.as_str();
        while let Some(start) = rest.find('{') {
            out.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            let Some(end) = after.find('}') else {
                out.push('{');
                rest = after;
                continue;
            };
            let key = &after[..end];
            if let Some(v) = self.template_value(key) {
                out.push_str(&v);
            } else {
                out.push('{');
                out.push_str(key);
                out.push('}');
            }
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        out
    }

    pub fn target_unit(&self) -> Option<UnitRef> {
        self.target.as_ref().and_then(|w| w.upgrade())
    }

    pub fn set_target(&mut self, t: Option<UnitRef>) {
        self.target = t.map(|u| Rc::downgrade(&u));
    }

    /// Independent copy including all mutable state (C# MemberwiseClone equivalent).
    pub fn shallow_copy(&self) -> SpellRef {
        Rc::new(RefCell::new(Spell {
            name: self.name.clone(),
            definition: self.definition.clone(),
            level: self.level,
            range: self.range,
            spell_delay_secs: self.spell_delay_secs,
            ranged: self.ranged,
            spell_power: self.spell_power,
            target: self.target.clone(),
            target_position: self.target_position,
            target_range: self.target_range,
            last_chain_positions: self.last_chain_positions.clone(),
            original_target: self.original_target.clone(),
        }))
    }

    pub fn round_reset(&mut self) {
        self.target = None;
        self.target_position = None;
        self.target_range = self.definition.target.initial_range;
        self.last_chain_positions.clear();
        self.original_target = None;
    }

    pub fn update_level(&mut self, new_level: i32) {
        self.level = new_level.max(1);
    }

    pub fn prepare(&mut self, source: &UnitRef, board: &BoardRef) -> bool {
        match self.definition.target.kind {
            SpellTargetKind::SELF => {
                self.set_target(Some(source.clone()));
                true
            }
            SpellTargetKind::CURRENT_TARGET => {
                let t = source.borrow().current_target();
                self.set_target(t.clone());
                t.is_some()
            }
            SpellTargetKind::LOWEST_HEALTH_ENEMY_IN_RANGE => {
                let spos = source.borrow().position;
                let Some(spos) = spos else { return false };
                let st = source.borrow().team;
                let units = board.borrow().units_in_l1_range(spos, self.target_range.max(0));
                let mut weakest: Option<UnitRef> = None;
                let mut weakest_hp = f64::INFINITY;
                for u in units {
                    let (hp, alive, team) = {
                        let b = u.borrow();
                        (b.current_health, b.is_alive(), b.team)
                    };
                    if alive && team != st && hp < weakest_hp {
                        weakest_hp = hp;
                        weakest = Some(u);
                    }
                }
                let ok = weakest.is_some();
                self.set_target(weakest);
                ok
            }
            SpellTargetKind::FIRST_ENEMY_WITHOUT_EFFECT => {
                if self.definition.target.restore_target {
                    self.original_target = source
                        .borrow()
                        .current_target()
                        .map(|u| Rc::downgrade(&u));
                }
                let st = source.borrow().team;
                let enemies: Vec<UnitRef> = board
                    .borrow()
                    .all_units()
                    .into_iter()
                    .filter(|u| {
                        let b = u.borrow();
                        b.is_alive() && b.team != st
                    })
                    .collect();
                if enemies.is_empty() {
                    return false;
                }
                let pick = enemies
                    .iter()
                    .find(|u| match self.definition.target.avoid_status_effect {
                        Some(kind) => !u
                            .borrow()
                            .active_status_effects
                            .iter()
                            .any(|e| e.effect_type == kind),
                        None => true,
                    })
                    .unwrap_or(&enemies[0])
                    .clone();
                self.target_position = pick.borrow().position;
                self.set_target(Some(pick));
                true
            }
        }
    }

    fn effect_targets(
        &self,
        effect: &SpellEffectConfig,
        source: &UnitRef,
        board: &BoardRef,
        selected: Option<&UnitRef>,
    ) -> Vec<UnitRef> {
        match effect.target {
            SpellEffectTarget::TARGET => selected.cloned().into_iter().collect(),
            SpellEffectTarget::CASTER => vec![source.clone()],
            SpellEffectTarget::ENEMIES_ADJACENT_TO_CASTER => {
                let Some(sp) = source.borrow().position else { return Vec::new() };
                let st = source.borrow().team;
                board
                    .borrow()
                    .adjacent_units(sp)
                    .into_iter()
                    .filter(|u| {
                        let b = u.borrow();
                        b.is_alive() && b.team != st
                    })
                    .collect()
            }
            SpellEffectTarget::ENEMIES_ADJACENT_TO_TARGET => {
                let Some(t) = selected else { return Vec::new() };
                let tp_opt = t.borrow().position;
                let (tid, tteam) = {
                    let b = t.borrow();
                    (b.id, b.team)
                };
                let Some(tp) = tp_opt else { return Vec::new() };
                board
                    .borrow()
                    .adjacent_units(tp)
                    .into_iter()
                    .filter(|u| {
                        let b = u.borrow();
                        b.is_alive() && b.id != tid && b.team == tteam
                    })
                    .collect()
            }
            SpellEffectTarget::ENEMIES_IN_RANGE_OF_CASTER => {
                let Some(sp) = source.borrow().position else { return Vec::new() };
                let st = source.borrow().team;
                board
                    .borrow()
                    .units_in_l1_range(sp, effect.radius.max(0))
                    .into_iter()
                    .filter(|u| {
                        let b = u.borrow();
                        b.is_alive() && b.team != st
                    })
                    .collect()
            }
            SpellEffectTarget::ENEMIES_IN_RANGE_OF_TARGET => {
                let Some(t) = selected else { return Vec::new() };
                let Some(tp) = t.borrow().position else { return Vec::new() };
                let st = source.borrow().team;
                board
                    .borrow()
                    .units_in_l1_range(tp, effect.radius.max(0))
                    .into_iter()
                    .filter(|u| {
                        let b = u.borrow();
                        b.is_alive() && b.team != st
                    })
                    .collect()
            }
            SpellEffectTarget::LOWEST_HEALTH_ALLY_IN_RANGE => {
                let Some(sp) = source.borrow().position else { return Vec::new() };
                let (st, sid) = {
                    let b = source.borrow();
                    (b.team, b.id)
                };
                let mut best: Option<(f64, i32, UnitRef)> = None;
                for u in board.borrow().units_in_l1_range(sp, effect.radius.max(0)) {
                    let (alive, team, id, hp, max_hp) = {
                        let b = u.borrow();
                        (
                            b.is_alive(),
                            b.team,
                            b.id,
                            b.current_health,
                            b.get_max_health(),
                        )
                    };
                    let frac = if max_hp > 0.0 { hp / max_hp } else { 1.0 };
                    if !alive || team != st || id == sid {
                        continue;
                    }
                    if effect.damaged_only && max_hp > 0.0 && hp >= max_hp - 1e-9 {
                        continue;
                    }
                    let better = match &best {
                        None => true,
                        Some((bf, bid, _)) => {
                            frac < *bf - 1e-9 || ((frac - *bf).abs() <= 1e-9 && id < *bid)
                        }
                    };
                    if better {
                        best = Some((frac, id, u));
                    }
                }
                best.map(|(_, _, u)| vec![u]).unwrap_or_default()
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute(
        &mut self,
        source: &UnitRef,
        board: &BoardRef,
        frame_number: i32,
        crit_rate: f64,
        crit_dmg: f64,
        can_crit: bool,
        crit_roll: f64,
    ) {
        let is_crit_roll = can_crit && crit_roll < crit_rate;
        let (src_id, src_team, src_pos, engine_fps) = {
            let b = source.borrow();
            (b.id, b.team, b.position, b.params.engine_fps)
        };
        let spell_name = self.name.clone();
        let mk = |value: f64, dmg_type: DamageType, crit: bool| Damage {
            value,
            frame_number,
            dmg_type: Some(dmg_type),
            crit,
            spell_name: Some(spell_name.clone()),
            origin: DamageOrigin::Spell,
            ..Damage::new(value, frame_number)
        };
        let selected = self.target_unit();
        let effects = self.definition.effects.clone();
        let has_chain = effects
            .iter()
            .any(|e| e.kind == SpellEffectKind::DAMAGE && (e.chain_bounces > 0 || e.chain_bounces_per_level > 0));
        if has_chain {
            self.last_chain_positions.clear();
        }

        let mut grant_fx_cursor: i32 = 0;
        for effect in &effects {
            let crit = effect.can_crit && is_crit_roll;
            match effect.kind {
                SpellEffectKind::DAMAGE => {
                    let dmg_type = effect.damage_type.unwrap_or(DamageType::MAGICAL);
                    let mut base_damage =
                        (Self::scaled_value(self, &effect.values_by_star, effect.base_damage, effect.damage_per_level)
                            * self.spell_power
                            + self.caster_ratio_bonus(effect, source))
                            .max(0.0);
                    if crit {
                        base_damage *= crit_dmg;
                    }
                    if effect.chain_bounces > 0 || effect.chain_bounces_per_level > 0 {
                        let Some(tgt) = selected.clone() else { continue };
                        if !tgt.borrow().is_alive() {
                            continue;
                        }
                        let bounces =
                            Self::scaled_i(effect.chain_bounces, effect.chain_bounces_per_level, self.level);
                        let initial_damage = base_damage;
                        let damage_floor = initial_damage * effect.min_damage_ratio.max(0.0);
                        let mut current_damage = base_damage;
                        let mut hit: HashSet<i32> = HashSet::new();
                        let mut chain: Vec<Pos> = Vec::new();
                        if let Some(p) = src_pos {
                            chain.push(p);
                        }
                        crate::unit::Unit::take_damage(
                            &tgt,
                            mk(current_damage, dmg_type, crit),
                            Some(source),
                            &spell_name,
                        );
                        hit.insert(tgt.borrow().id);
                        if let Some(p) = tgt.borrow().position {
                            chain.push(p);
                        }
                        let tgt_team = tgt.borrow().team;
                        let mut last_hit = tgt;
                        for _ in 0..bounces {
                            current_damage = (current_damage
                                * (1.0 - effect.chain_damage_reduction))
                                .max(damage_floor);
                            let Some(last_pos) = last_hit.borrow().position else { break };
                            let enemies = board.borrow().get_units_by_team(tgt_team);
                            let mut next: Option<UnitRef> = None;
                            let mut best = f64::MAX;
                            for u in enemies {
                                let (alive, id, pos) = {
                                    let b = u.borrow();
                                    (b.is_alive(), b.id, b.position)
                                };
                                if !alive || hit.contains(&id) {
                                    continue;
                                }
                                let Some(pos) = pos else { continue };
                                let d = board.borrow().l1_distance(last_pos, pos);
                                if d < best {
                                    best = d;
                                    next = Some(u);
                                }
                            }
                            let Some(next) = next else { break };
                            crate::unit::Unit::take_damage(
                                &next,
                                mk(current_damage, dmg_type, crit),
                                Some(source),
                                &spell_name,
                            );
                            hit.insert(next.borrow().id);
                            if let Some(p) = next.borrow().position {
                                chain.push(p);
                            }
                            last_hit = next;
                        }
                        self.last_chain_positions = chain;
                    } else if effect.splash_ratio > 0.0 {
                        let Some(tgt) = selected.clone() else { continue };
                        if !tgt.borrow().is_alive() {
                            continue;
                        }
                        crate::unit::Unit::take_damage(
                            &tgt,
                            mk(base_damage, dmg_type, crit),
                            Some(source),
                            &spell_name,
                        );
                        let tp_opt = tgt.borrow().position;
                        if let Some(tp) = tp_opt {
                            let (tteam, tid) = {
                                let b = tgt.borrow();
                                (b.team, b.id)
                            };
                            let adj = board.borrow().adjacent_units(tp);
                            for u in adj {
                                let (alive, team, id) = {
                                    let b = u.borrow();
                                    (b.is_alive(), b.team, b.id)
                                };
                                if alive && id != tid && team == tteam {
                                    crate::unit::Unit::take_damage(
                                        &u,
                                        mk(base_damage * effect.splash_ratio, dmg_type, crit),
                                        Some(source),
                                        &spell_name,
                                    );
                                }
                            }
                        }
                    } else {
                        let targets = self.effect_targets(effect, source, board, selected.as_ref());
                        for u in targets {
                            if !u.borrow().is_alive() {
                                continue;
                            }
                            crate::unit::Unit::take_damage(
                                &u,
                                mk(base_damage, dmg_type, crit),
                                Some(source),
                                &spell_name,
                            );
                        }
                    }
                }
                SpellEffectKind::SHIELD => {
                    let amount = (Self::scaled_value(
                        self,
                        &effect.values_by_star,
                        effect.amount,
                        effect.amount_per_level,
                    ) * self.spell_power
                        + self.caster_ratio_bonus(effect, source))
                    .max(0.0)
                        * self.missing_health_multiplier(effect, source)
                        * (1.0 + source.borrow().get_heal_amp());
                    let duration_secs = Self::scaled_f(
                        effect.duration_secs,
                        effect.duration_per_level_secs,
                        self.level,
                    );
                    let duration = crate::params::duration_seconds_to_frames_at_fps(
                        duration_secs,
                        engine_fps,
                    );
                    let tags = self.effect_tags(&[StatusTag::Buff, StatusTag::Shield], &effect.tags);
                    let targets = self.effect_targets(effect, source, board, selected.as_ref());
                    for u in targets {
                        if !u.borrow().is_alive() {
                            continue;
                        }
                        let shield = StatusEffect::create_shield(
                            &spell_name, src_id, src_team, amount, duration,
                        )
                        .with_tags(&tags);
                        crate::unit::Unit::apply_status_effect(&u, shield, frame_number);
                    }
                }
                SpellEffectKind::HEAL => {
                    let amount = (Self::scaled_value(
                        self,
                        &effect.values_by_star,
                        effect.amount,
                        effect.amount_per_level,
                    ) * self.spell_power
                        + self.caster_ratio_bonus(effect, source))
                    .max(0.0)
                        * self.missing_health_multiplier(effect, source);
                    let targets = self.effect_targets(effect, source, board, selected.as_ref());
                    for t in targets {
                        if !t.borrow().is_alive() {
                            continue;
                        }
                        let dmg = Damage {
                            value: amount,
                            frame_number,
                            heal: true,
                            spell_name: Some(spell_name.clone()),
                            origin: DamageOrigin::Spell,
                            ..Damage::new(amount, frame_number)
                        };
                        crate::unit::Unit::heal(&t, dmg, Some(source), &spell_name);
                    }
                }
                SpellEffectKind::STUN => {
                    let duration_secs = Self::scaled_f(
                        effect.duration_secs,
                        effect.duration_per_level_secs,
                        self.level,
                    );
                    let duration = crate::params::duration_seconds_to_frames_at_fps(
                        duration_secs,
                        engine_fps,
                    );
                    let tags = self.effect_tags(
                        &[StatusTag::Debuff, StatusTag::Stun, StatusTag::CrowdControl],
                        &effect.tags,
                    );
                    let targets = self.effect_targets(effect, source, board, selected.as_ref());
                    for t in targets {
                        if !t.borrow().is_alive() {
                            continue;
                        }
                        let stun =
                            StatusEffect::create_stun(&spell_name, src_id, src_team, duration)
                                .with_tags(&tags);
                        crate::unit::Unit::apply_status_effect(&t, stun, frame_number);
                    }
                }
                SpellEffectKind::STAT_BUFF => {
                    let amount = Self::scaled_value(
                        self,
                        &effect.values_by_star,
                        effect.amount,
                        effect.amount_per_level,
                    ) * self.spell_power
                        + self.caster_ratio_bonus(effect, source);
                    let duration_secs = Self::scaled_f(
                        effect.duration_secs,
                        effect.duration_per_level_secs,
                        self.level,
                    );
                    let duration = crate::params::duration_seconds_to_frames_at_fps(
                        duration_secs,
                        engine_fps,
                    );
                    let stat = effect.stat.unwrap_or(StatType::ATTACK_SPEED);
                    let tags = self.effect_tags(
                        &[
                            if amount < 0.0 {
                                StatusTag::Debuff
                            } else {
                                StatusTag::Buff
                            },
                            StatusTag::StatBuff,
                        ],
                        &effect.tags,
                    );
                    let targets = self.effect_targets(effect, source, board, selected.as_ref());
                    for t in targets {
                        if !t.borrow().is_alive() {
                            continue;
                        }
                        let mut u = t.borrow_mut();
                        if effect.stacking {
                            if let Some(existing) = u.active_status_effects.iter_mut().find(|e| {
                                e.effect_type == StatusEffectType::STAT_BUFF
                                    && e.name == spell_name
                                    && e.buff_stat == stat
                                    && e.source_unit_id == src_id
                            }) {
                                existing.stack_count += 1;
                                existing.buff_value += amount;
                                existing.set_duration(duration);
                                existing.add_tags(&tags);
                                continue;
                            }
                        }
                        let mut e = StatusEffect::create_stat_buff(
                            &spell_name,
                            src_id,
                            src_team,
                            stat,
                            amount,
                            duration,
                            effect.is_multiplicative,
                            amount < 0.0,
                        )
                        .with_tags(&tags);
                        e.stack_count = 1;
                        u.active_status_effects.push(e);
                    }
                }
                SpellEffectKind::DOT => {
                    let dmg_type = effect.damage_type.unwrap_or(DamageType::MAGICAL);
                    let dmg_per_tick = (Self::scaled_value(
                        self,
                        &effect.values_by_star,
                        effect.damage_per_tick,
                        effect.damage_per_tick_per_level,
                    ) * self.spell_power
                        + self.caster_ratio_bonus(effect, source))
                    .max(0.0);
                    let duration_secs = Self::scaled_f(
                        effect.duration_secs,
                        effect.duration_per_level_secs,
                        self.level,
                    );
                    let duration = crate::params::duration_seconds_to_frames_at_fps(
                        duration_secs,
                        engine_fps,
                    );
                    let tick_interval =
                        crate::params::seconds_to_frames_at_fps(effect.tick_interval_secs, engine_fps)
                            .max(1);
                    let tags = self.effect_tags(&[StatusTag::Debuff, StatusTag::Dot], &effect.tags);
                    let targets = self.effect_targets(effect, source, board, selected.as_ref());
                    for t in targets {
                        if !t.borrow().is_alive() {
                            continue;
                        }
                        let dot = StatusEffect::create_do_t(
                            &spell_name,
                            src_id,
                            src_team,
                            dmg_per_tick,
                            dmg_type,
                            duration,
                            tick_interval,
                            Some(source),
                            can_crit && effect.can_crit,
                            crit_rate,
                            crit_dmg,
                        )
                        .with_damage_origin(DamageOrigin::Spell)
                        .with_tags(&tags);
                        crate::unit::Unit::apply_status_effect(&t, dot, frame_number);
                    }
                }
                SpellEffectKind::BLINK_TO_TARGET => {
                    let Some(tgt) = selected.clone() else { continue };
                    let tp = tgt.borrow().position;
                    if let (Some(sp), Some(tp)) = (src_pos, tp) {
                        let mut valid: Vec<Pos> = board
                            .borrow()
                            .adjacent_positions(tp)
                            .into_iter()
                            .filter(|p| {
                                let b = board.borrow();
                                (b.is_empty_cell(*p) && !b.is_planned_cell(*p)) || *p == sp
                            })
                            .collect();
                        valid.sort_by(|a, b| {
                            let bb = board.borrow();
                            bb.l1_distance(sp, *a).partial_cmp(&bb.l1_distance(sp, *b)).unwrap()
                        });
                        if let Some(&dest) = valid.first() {
                            board.borrow_mut().move_unit(sp, dest);
                        }
                    }
                }
                SpellEffectKind::SET_CASTER_TARGET => {
                    let targets = self.effect_targets(effect, source, board, selected.as_ref());
                    if let Some(t) = targets.first() {
                        source.borrow_mut().current_target = Some(Rc::downgrade(t));
                    }
                }
                SpellEffectKind::GRANT_CAUSE_EFFECTS => {
                    if effect.special_effects.is_empty() {
                        continue;
                    }
                    let duration_secs = Self::scaled_f(
                        effect.duration_secs,
                        effect.duration_per_level_secs,
                        self.level,
                    );
                    let duration = crate::params::duration_seconds_to_frames_at_fps(
                        duration_secs,
                        engine_fps,
                    );
                    let tags = self.effect_tags(&[], &effect.tags);
                    let targets = self.effect_targets(effect, source, board, selected.as_ref());
                    for special in &effect.special_effects {
                        let fx_idx = grant_fx_cursor;
                        grant_fx_cursor += 1;
                        let listener_name = format!("Spell:{spell_name}:grant:{fx_idx}");
                        for u in &targets {
                            if !u.borrow().is_alive() {
                                continue;
                            }
                            let mut listener = StatusEffect::create_cause_effects(
                                &listener_name,
                                src_id,
                                src_team,
                                format!("Spell:{spell_name}"),
                                StatusTag::Spell,
                                fx_idx,
                                vec![special.clone()],
                                duration,
                            )
                            .with_tags(&tags);
                            listener.source_unit = Some(Rc::downgrade(source));
                            crate::unit::Unit::upsert_cause_effect(u, listener, frame_number);
                        }
                    }
                }
            }
        }

        if self.definition.target.range_increase_per_cast != 0 {
            self.target_range += self.definition.target.range_increase_per_cast;
        }
        if self.definition.target.restore_target {
            if let Some(orig) = self.original_target.as_ref().and_then(|w| w.upgrade()) {
                if orig.borrow().is_alive() {
                    source.borrow_mut().current_target = Some(Rc::downgrade(&orig));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;

pub fn create_spell(name: &str, gp: Option<&GameParams>) -> Option<SpellRef> {
    let fallback;
    let gp = match gp {
        Some(gp) => gp,
        None => {
            fallback = crate::params::default_params();
            &fallback
        }
    };
    let def = gp.spell_params.get(name)?.clone();
    Some(Rc::new(RefCell::new(Spell::from_definition(name, def))))
}
