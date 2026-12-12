use std::cell::RefCell;
use std::rc::Weak;
use std::collections::HashSet;
use std::rc::Rc;

use crate::params::{GameParams, SpellParamsConfig};
use crate::status::{Damage, StatusEffect};
use crate::types::DamageType;
use crate::Pos;
use crate::{BoardRef, SpellRef, UnitRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpellKind {
    single_target_magic_damage_splash,
    chain_magic_damage,
    SpinSlash,
    SelfShield,
    self_heal,
    AssassinBlink,
    AttackSpeedBuff,
    single_target_physical_damage_stun,
    aoe_magic_damage_stun,
    single_target_magic_damage_dot,
}

pub fn spell_kind_by_name(name: &str) -> Option<SpellKind> {
    Some(match name {
        "single_target_magic_damage_splash" => SpellKind::single_target_magic_damage_splash,
        "chain_magic_damage" => SpellKind::chain_magic_damage,
        "adjacent_physical_damage" => SpellKind::SpinSlash,
        "self_shield" => SpellKind::SelfShield,
        "self_heal" => SpellKind::self_heal,
        "blink_lowest_health_physical_damage" => SpellKind::AssassinBlink,
        "self_attack_speed_buff" => SpellKind::AttackSpeedBuff,
        "single_target_physical_damage_stun" => SpellKind::single_target_physical_damage_stun,
        "aoe_magic_damage_stun" => SpellKind::aoe_magic_damage_stun,
        "single_target_magic_damage_dot" => SpellKind::single_target_magic_damage_dot,
        _ => return None,
    })
}

pub fn spell_name(kind: SpellKind) -> &'static str {
    match kind {
        SpellKind::single_target_magic_damage_splash => "single_target_magic_damage_splash",
        SpellKind::chain_magic_damage => "chain_magic_damage",
        SpellKind::SpinSlash => "adjacent_physical_damage",
        SpellKind::SelfShield => "self_shield",
        SpellKind::self_heal => "self_heal",
        SpellKind::AssassinBlink => "blink_lowest_health_physical_damage",
        SpellKind::AttackSpeedBuff => "self_attack_speed_buff",
        SpellKind::single_target_physical_damage_stun => "single_target_physical_damage_stun",
        SpellKind::aoe_magic_damage_stun => "aoe_magic_damage_stun",
        SpellKind::single_target_magic_damage_dot => "single_target_magic_damage_dot",
    }
}

#[derive(Debug)]
pub struct Spell {
    pub name: String,
    pub kind: SpellKind,
    pub range: f64,
    pub spell_delay: i32,
    pub ranged: bool,
    /// C# AbstractSpell.SpellPower (never updated from the caster in C#; stays 1.0).
    pub spell_power: f64,
    pub target: Option<Weak<RefCell<crate::unit::Unit>>>,
    pub target_position: Option<Pos>,
    pub config: Option<SpellParamsConfig>,
    // Mutable leveled/config state (per-kind fields, C# private props).
    pub damage: f64,
    pub aoe_splash_ratio: f64,
    pub bounces: i32,
    pub damage_reduction: f64,
    pub shield_amount: f64,
    pub shield_duration: i32,
    pub heal_amount: f64,
    pub buff_amount: f64,
    pub stun_duration: i32,
    pub radius: i32,
    pub dot_damage_per_tick: f64,
    pub dot_duration: i32,
    pub tick_interval: i32,
    pub blink_range: i32,
    pub blink_initial_range: i32,
    pub blink_range_increase: i32,
    pub last_chain_positions: Vec<Pos>,
    pub original_target: Option<Weak<RefCell<crate::unit::Unit>>>,
}

impl Spell {
    fn base(kind: SpellKind) -> Spell {
        let (mut range, mut delay, mut ranged) = (1.0f64, 2i32, false);
        let mut s = Spell {
            name: spell_name(kind).to_string(),
            kind,
            range,
            spell_delay: delay,
            ranged,
            spell_power: 1.0,
            target: None,
            target_position: None,
            config: None,
            damage: 0.0,
            aoe_splash_ratio: 0.5,
            bounces: 3,
            damage_reduction: 0.25,
            shield_amount: 300.0,
            shield_duration: 60,
            heal_amount: 100.0,
            buff_amount: 0.25,
            stun_duration: 0,
            radius: 1,
            dot_damage_per_tick: 20.0,
            dot_duration: 100,
            tick_interval: 5,
            blink_range: 3,
            blink_initial_range: 3,
            blink_range_increase: 1,
            last_chain_positions: Vec::new(),
            original_target: None,
        };
        match kind {
            SpellKind::single_target_magic_damage_splash => {
                ranged = true;
                delay = 2;
                range = 5.0;
                s.damage = 250.0;
            }
            SpellKind::chain_magic_damage => {
                ranged = true;
                delay = 2;
                range = 5.0;
                s.damage = 200.0;
            }
            SpellKind::SpinSlash => {
                delay = 2;
                s.damage = 100.0;
            }
            SpellKind::SelfShield => {
                delay = 1;
            }
            SpellKind::self_heal => {
                delay = 1;
            }
            SpellKind::AssassinBlink => {
                delay = 3;
                ranged = true;
                s.damage = 100.0;
                // NOTE: C# AssassinBlink hides Range with an int property;
                // the base double Range used by the engine stays 1.0.
            }
            SpellKind::AttackSpeedBuff => {
                delay = 1;
            }
            SpellKind::single_target_physical_damage_stun => {
                delay = 2;
                s.damage = 80.0;
                s.stun_duration = 15;
            }
            SpellKind::aoe_magic_damage_stun => {
                delay = 20;
                s.damage = 60.0;
                s.stun_duration = 10;
            }
            SpellKind::single_target_magic_damage_dot => {
                delay = 2;
                range = 4.0;
            }
        }
        s.range = range;
        s.spell_delay = delay;
        s.ranged = ranged;
        let _ = (range, delay, ranged);
        s
    }

    fn init_from_config(&mut self) {
        let Some(cfg) = self.config.clone() else { return };
        match self.kind {
            SpellKind::single_target_magic_damage_splash => {
                self.damage = cfg.base_damage;
                self.aoe_splash_ratio = cfg.aoe_splash_ratio;
                self.spell_delay = cfg.spell_delay;
                self.range = cfg.range;
                self.ranged = cfg.ranged;
            }
            SpellKind::chain_magic_damage => {
                self.damage = cfg.base_damage;
                self.bounces = cfg.bounces;
                self.damage_reduction = cfg.damage_reduction;
                self.spell_delay = cfg.spell_delay;
                self.range = cfg.range;
                self.ranged = cfg.ranged;
            }
            SpellKind::SpinSlash => {
                self.damage = cfg.base_damage;
                self.spell_delay = cfg.spell_delay;
                self.ranged = cfg.ranged;
            }
            SpellKind::SelfShield => {
                self.shield_amount = cfg.shield_amount;
                self.shield_duration = cfg.shield_duration;
                self.spell_delay = cfg.spell_delay;
                self.ranged = cfg.ranged;
            }
            SpellKind::self_heal => {
                self.heal_amount = cfg.heal_amount;
                self.spell_delay = cfg.spell_delay;
                self.ranged = cfg.ranged;
            }
            SpellKind::AssassinBlink => {
                self.damage = cfg.base_damage;
                self.blink_initial_range = cfg.initial_range;
                self.blink_range_increase = cfg.range_increase_per_cast;
                self.blink_range = self.blink_initial_range;
                self.spell_delay = cfg.spell_delay;
                self.ranged = cfg.ranged;
            }
            SpellKind::AttackSpeedBuff => {
                self.buff_amount = cfg.buff_amount;
                self.spell_delay = cfg.spell_delay;
                self.ranged = cfg.ranged;
            }
            SpellKind::single_target_physical_damage_stun => {
                self.damage = cfg.base_damage;
                self.stun_duration = cfg.stun_duration;
                self.spell_delay = cfg.spell_delay;
                self.ranged = cfg.ranged;
            }
            SpellKind::aoe_magic_damage_stun => {
                self.damage = cfg.base_damage;
                self.stun_duration = cfg.stun_duration;
                self.radius = cfg.radius;
                self.spell_delay = cfg.spell_delay;
                self.ranged = cfg.ranged;
            }
            SpellKind::single_target_magic_damage_dot => {
                self.dot_damage_per_tick = cfg.dot_damage_per_tick;
                self.dot_duration = cfg.dot_duration;
                self.tick_interval = cfg.tick_interval;
                self.spell_delay = cfg.spell_delay;
                self.range = cfg.range;
                self.ranged = cfg.ranged;
            }
        }
    }

    /// C# Description() text (values use current fields × SpellPower, int-truncated).
    pub fn description(&self) -> String {
        let sp = self.spell_power;
        match self.kind {
            SpellKind::single_target_magic_damage_splash => format!(
                "Deals {} magical damage to a target and {} to adjacent enemies.",
                (self.damage * sp) as i32,
                (self.damage * self.aoe_splash_ratio * sp) as i32
            ),
            SpellKind::chain_magic_damage => format!(
                "Deals {} magical damage to a target, then bounces to {} nearby enemies with {}% reduced damage each bounce.",
                (self.damage * sp) as i32,
                self.bounces,
                (self.damage_reduction * 100.0) as i32
            ),
            SpellKind::SpinSlash => format!(
                "Deals {} physical damage to all adjacent enemy units.",
                (self.damage * sp) as i32
            ),
            SpellKind::SelfShield => format!(
                "Grants the caster a shield that absorbs {} damage for {} frames.",
                (self.shield_amount * sp) as i32,
                self.shield_duration
            ),
            SpellKind::self_heal => format!("Heals the caster for {} health.", (self.heal_amount * sp) as i32),
            SpellKind::AssassinBlink => format!(
                "Blinks to the weakest enemy within {} cells and deals {} physical damage. Range increases by 1 each cast.",
                self.blink_range,
                (self.damage * sp) as i32
            ),
            SpellKind::AttackSpeedBuff => format!(
                "Increases the caster's attack speed by {:.1}%. Stacks with multiple casts.",
                self.buff_amount * 100.0
            ),
            SpellKind::single_target_physical_damage_stun => format!(
                "Deals {} physical damage and stuns the target for {} frames.",
                (self.damage * sp) as i32,
                self.stun_duration
            ),
            SpellKind::aoe_magic_damage_stun => format!(
                "Deals {} magical damage and stuns all enemies within {} hex for {} frames.",
                (self.damage * sp) as i32,
                self.radius,
                self.stun_duration
            ),
            SpellKind::single_target_magic_damage_dot => format!(
                "Applies a poison dealing {} magical damage every {} frames for {} frames. Prioritizes unaffected targets.",
                (self.dot_damage_per_tick * sp) as i32,
                self.tick_interval,
                self.dot_duration
            ),
        }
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
            kind: self.kind,
            range: self.range,
            spell_delay: self.spell_delay,
            ranged: self.ranged,
            spell_power: self.spell_power,
            target: self.target.clone(),
            target_position: self.target_position,
            config: self.config.clone(),
            damage: self.damage,
            aoe_splash_ratio: self.aoe_splash_ratio,
            bounces: self.bounces,
            damage_reduction: self.damage_reduction,
            shield_amount: self.shield_amount,
            shield_duration: self.shield_duration,
            heal_amount: self.heal_amount,
            buff_amount: self.buff_amount,
            stun_duration: self.stun_duration,
            radius: self.radius,
            dot_damage_per_tick: self.dot_damage_per_tick,
            dot_duration: self.dot_duration,
            tick_interval: self.tick_interval,
            blink_range: self.blink_range,
            blink_initial_range: self.blink_initial_range,
            blink_range_increase: self.blink_range_increase,
            last_chain_positions: self.last_chain_positions.clone(),
            original_target: self.original_target.clone(),
        }))
    }

    pub fn round_reset(&mut self) {
        self.target = None;
        self.target_position = None;
        match self.kind {
            SpellKind::AssassinBlink => self.blink_range = self.blink_initial_range,
            SpellKind::chain_magic_damage => self.last_chain_positions.clear(),
            SpellKind::single_target_magic_damage_dot => self.original_target = None,
            _ => {}
        }
    }

    pub fn update_level(&mut self, new_level: i32) {
        let lvl = (new_level - 1) as f64;
        let cfg = self.config.clone();
        let base = |f: &dyn Fn(&SpellParamsConfig) -> f64, d: f64| cfg.as_ref().map(f).unwrap_or(d);
        match self.kind {
            SpellKind::single_target_magic_damage_splash | SpellKind::SpinSlash | SpellKind::AssassinBlink => {
                let (bd, bl) = match self.kind {
                    SpellKind::single_target_magic_damage_splash => (250.0, 125.0),
                    SpellKind::SpinSlash => (100.0, 50.0),
                    _ => (100.0, 50.0),
                };
                self.damage = base(&|c| c.base_damage, bd) + lvl * base(&|c| c.damage_per_level, bl);
            }
            SpellKind::chain_magic_damage => {
                self.damage = base(&|c| c.base_damage, 200.0) + lvl * base(&|c| c.damage_per_level, 100.0);
                // C# assigns Bounces twice; the second assignment wins (replicated).
                self.bounces = 3 + (new_level - 1);
            }
            SpellKind::SelfShield => {
                self.shield_amount = base(&|c| c.shield_amount, 300.0) + lvl * base(&|c| c.shield_per_level, 150.0);
            }
            SpellKind::self_heal => {
                self.heal_amount = base(&|c| c.heal_amount, 100.0) + lvl * base(&|c| c.heal_per_level, 50.0);
            }
            SpellKind::AttackSpeedBuff => {
                self.buff_amount = base(&|c| c.buff_amount, 0.25) + lvl * base(&|c| c.buff_per_level, 0.025);
            }
            SpellKind::single_target_physical_damage_stun => {
                self.damage = base(&|c| c.base_damage, 80.0) + lvl * base(&|c| c.damage_per_level, 40.0);
                self.stun_duration = cfg.as_ref().map(|c| c.stun_duration).unwrap_or(15)
                    + (new_level - 1) * cfg.as_ref().map(|c| c.stun_duration_per_level).unwrap_or(3);
            }
            SpellKind::aoe_magic_damage_stun => {
                self.damage = base(&|c| c.base_damage, 60.0) + lvl * base(&|c| c.damage_per_level, 30.0);
                self.stun_duration = cfg.as_ref().map(|c| c.stun_duration).unwrap_or(10)
                    + (new_level - 1) * cfg.as_ref().map(|c| c.stun_duration_per_level).unwrap_or(3);
            }
            SpellKind::single_target_magic_damage_dot => {
                self.dot_damage_per_tick = base(&|c| c.dot_damage_per_tick, 20.0)
                    + lvl * base(&|c| c.dot_damage_per_level, 10.0);
                self.dot_duration = cfg.as_ref().map(|c| c.dot_duration).unwrap_or(100)
                    + (new_level - 1) * cfg.as_ref().map(|c| c.dot_duration_per_level).unwrap_or(10);
            }
        }
    }

    pub fn prepare(&mut self, source: &UnitRef, board: &BoardRef) -> bool {
        match self.kind {
            SpellKind::SpinSlash | SpellKind::SelfShield | SpellKind::self_heal
            | SpellKind::AttackSpeedBuff | SpellKind::aoe_magic_damage_stun => {
                self.set_target(Some(source.clone()));
                true
            }
            SpellKind::single_target_magic_damage_splash | SpellKind::chain_magic_damage | SpellKind::single_target_physical_damage_stun => {
                let t = source.borrow().current_target();
                self.set_target(t.clone());
                t.is_some()
            }
            SpellKind::AssassinBlink => {
                let spos = source.borrow().position;
                let Some(spos) = spos else { return false };
                let st = source.borrow().team;
                let units = board.borrow().units_in_l1_range(spos, self.blink_range);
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
            SpellKind::single_target_magic_damage_dot => {
                self.original_target = source.borrow().current_target().map(|u| Rc::downgrade(&u));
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
                    .find(|u| {
                        !u.borrow()
                            .active_status_effects
                            .iter()
                            .any(|e| e.effect_type == crate::types::StatusEffectType::DOT)
                    })
                    .unwrap_or(&enemies[0])
                    .clone();
                self.target_position = pick.borrow().position;
                self.set_target(Some(pick));
                true
            }
        }
    }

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
        let is_crit = can_crit && crit_roll < crit_rate;
        let (src_id, src_team, src_pos) = {
            let b = source.borrow();
            (b.id, b.team, b.position)
        };
        let mk = |value: f64, dmg_type: DamageType| Damage {
            value,
            frame_number,
            dmg_type: Some(dmg_type),
            crit: is_crit,
            spell_name: Some(self.name.clone()),
            ..Damage::new(value, frame_number)
        };
        match self.kind {
            SpellKind::single_target_magic_damage_splash => {
                let Some(tgt) = self.target_unit() else { return };
                if !tgt.borrow().is_alive() {
                    return;
                }
                let mut damage = self.damage * self.spell_power;
                if is_crit {
                    damage *= crit_dmg;
                }
                crate::unit::Unit::take_damage(&tgt, mk(damage, DamageType::MAGICAL), Some(source), &self.name.clone());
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
                            crate::unit::Unit::take_damage(&u, mk(damage * self.aoe_splash_ratio, DamageType::MAGICAL), Some(source), &self.name.clone());
                        }
                    }
                }
            }
            SpellKind::chain_magic_damage => {
                let Some(tgt) = self.target_unit() else { return };
                if !tgt.borrow().is_alive() {
                    return;
                }
                let mut current_damage = self.damage * self.spell_power;
                if is_crit {
                    current_damage *= crit_dmg;
                }
                let mut hit: HashSet<i32> = HashSet::new();
                let mut chain: Vec<Pos> = Vec::new();
                if let Some(p) = src_pos {
                    chain.push(p);
                }
                crate::unit::Unit::take_damage(&tgt, mk(current_damage, DamageType::MAGICAL), Some(source), &self.name.clone());
                hit.insert(tgt.borrow().id);
                if let Some(p) = tgt.borrow().position {
                    chain.push(p);
                }
                let tgt_team = tgt.borrow().team;
                let mut last_hit = tgt;
                for _ in 0..self.bounces {
                    current_damage *= 1.0 - self.damage_reduction;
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
                    crate::unit::Unit::take_damage(&next, mk(current_damage, DamageType::MAGICAL), Some(source), &self.name.clone());
                    hit.insert(next.borrow().id);
                    if let Some(p) = next.borrow().position {
                        chain.push(p);
                    }
                    last_hit = next;
                }
                self.last_chain_positions = chain;
            }
            SpellKind::SpinSlash => {
                let Some(sp) = src_pos else { return };
                let adj = board.borrow().adjacent_units(sp);
                for u in adj {
                    let (alive, team) = {
                        let b = u.borrow();
                        (b.is_alive(), b.team)
                    };
                    if alive && team != src_team {
                        let mut dmg = self.damage * self.spell_power;
                        if is_crit {
                            dmg *= crit_dmg;
                        }
                        crate::unit::Unit::take_damage(&u, mk(dmg, DamageType::PHYSICAL), Some(source), &self.name.clone());
                    }
                }
            }
            SpellKind::SelfShield => {
                if !source.borrow().is_alive() {
                    return;
                }
                let amount = self.shield_amount * self.spell_power;
                let shield = StatusEffect::create_shield(&self.name.clone(), src_id, src_team, amount, self.shield_duration);
                crate::unit::Unit::apply_status_effect(source, shield, frame_number);
            }
            SpellKind::self_heal => {
                let Some(t) = self.target_unit() else { return };
                if t.borrow().is_alive() {
                    let amt = self.heal_amount * self.spell_power;
                    let dmg = Damage {
                        value: amt,
                        frame_number,
                        heal: true,
                        spell_name: Some(self.name.clone()),
                        ..Damage::new(amt, frame_number)
                    };
                    crate::unit::Unit::heal(&t, dmg, Some(source), &self.name.clone());
                }
            }
            SpellKind::AssassinBlink => {
                let Some(tgt) = self.target_unit() else { return };
                if let (Some(sp), Some(tp)) = (src_pos, tgt.borrow().position) {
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
                let dmg_val = self.damage * self.spell_power;
                let d = Damage {
                    value: dmg_val,
                    frame_number,
                    dmg_type: Some(DamageType::PHYSICAL),
                    spell_name: Some(self.name.clone()),
                    ..Damage::new(dmg_val, frame_number)
                };
                crate::unit::Unit::take_damage(&tgt, d, Some(source), &self.name.clone());
                source.borrow_mut().current_target = Some(Rc::downgrade(&tgt));
                self.blink_range += self.blink_range_increase;
            }
            SpellKind::AttackSpeedBuff => {
                if source.borrow().is_alive() {
                    let mut u = source.borrow_mut();
                    let e = u.buffs.entry("attack_speed".to_string()).or_insert(1.0);
                    *e += self.buff_amount;
                }
            }
            SpellKind::single_target_physical_damage_stun => {
                let Some(t) = self.target_unit() else { return };
                if !t.borrow().is_alive() {
                    return;
                }
                let mut damage = self.damage * self.spell_power;
                if is_crit {
                    damage *= crit_dmg;
                }
                crate::unit::Unit::take_damage(&t, mk(damage, DamageType::PHYSICAL), Some(source), &self.name.clone());
                if t.borrow().is_alive() {
                    let stun = StatusEffect::create_stun(&self.name.clone(), src_id, src_team, self.stun_duration);
                    crate::unit::Unit::apply_status_effect(&t, stun, frame_number);
                }
            }
            SpellKind::aoe_magic_damage_stun => {
                if !source.borrow().is_alive() {
                    return;
                }
                let Some(sp) = src_pos else { return };
                let mut damage = self.damage * self.spell_power;
                if is_crit {
                    damage *= crit_dmg;
                }
                let units = board.borrow().units_in_l1_range(sp, self.radius);
                for u in units {
                    let (alive, team) = {
                        let b = u.borrow();
                        (b.is_alive(), b.team)
                    };
                    if alive && team != src_team {
                        crate::unit::Unit::take_damage(&u, mk(damage, DamageType::MAGICAL), Some(source), &self.name.clone());
                        if u.borrow().is_alive() {
                            let stun = StatusEffect::create_stun(&self.name.clone(), src_id, src_team, self.stun_duration);
                            crate::unit::Unit::apply_status_effect(&u, stun, frame_number);
                        }
                    }
                }
            }
            SpellKind::single_target_magic_damage_dot => {
                let Some(t) = self.target_unit() else { return };
                if !t.borrow().is_alive() {
                    return;
                }
                let dmg_per_tick = self.dot_damage_per_tick * self.spell_power;
                let dot = StatusEffect::create_do_t(
                    &self.name.clone(),
                    src_id,
                    src_team,
                    dmg_per_tick,
                    DamageType::MAGICAL,
                    self.dot_duration,
                    self.tick_interval,
                    Some(source),
                    can_crit,
                    crit_rate,
                    crit_dmg,
                );
                crate::unit::Unit::apply_status_effect(&t, dot, frame_number);
                if let Some(orig) = self.original_target.as_ref().and_then(|w| w.upgrade()) {
                    if orig.borrow().is_alive() {
                        source.borrow_mut().current_target = Some(Rc::downgrade(&orig));
                    }
                }
            }
        }
    }
}

pub fn create_spell(name: &str, gp: Option<&GameParams>) -> Option<SpellRef> {
    let kind = spell_kind_by_name(name)?;
    let mut s = Spell::base(kind);
    if let Some(gp) = gp {
        if let Some(cfg) = gp.spell_params.get(name) {
            s.config = Some(cfg.clone());
            s.init_from_config();
        }
    }
    Some(Rc::new(RefCell::new(s)))
}
