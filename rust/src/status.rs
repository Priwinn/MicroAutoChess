use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicI32, Ordering};

use crate::rng::DeterministicRandom;
use crate::types::{DamageType, StatType, StatusEffectType, Team};
use crate::UnitRef;

#[derive(Clone, Debug)]
pub struct Damage {
    pub value: f64,
    pub frame_number: i32,
    pub dmg_type: Option<DamageType>,
    pub source_unit_id: Option<i32>,
    pub target_unit_id: Option<i32>,
    pub spell_name: Option<String>,
    pub crit: bool,
    pub dot: bool,
    pub heal: bool,
    pub match_id: Option<i32>,
}

impl Damage {
    pub fn new(value: f64, frame_number: i32) -> Self {
        Self {
            value,
            frame_number,
            dmg_type: None,
            source_unit_id: None,
            target_unit_id: None,
            spell_name: None,
            crit: false,
            dot: false,
            heal: false,
            match_id: None,
        }
    }
}

static EFFECT_COUNTER: AtomicI32 = AtomicI32::new(0);

#[derive(Debug)]
pub struct StatusEffect {
    pub id: i32,
    pub name: String,
    pub effect_type: StatusEffectType,
    pub is_debuff: bool,
    pub source_unit_id: i32,
    pub source_unit: Option<Weak<RefCell<crate::unit::Unit>>>,
    pub source_team: Team,
    pub remaining_duration: i32,
    pub total_duration: i32,
    pub applied_frame: i32,
    // DoT
    pub dot_damage_per_tick: f64,
    pub dot_damage_type: DamageType,
    pub tick_interval: i32,
    tick_accumulator: i32,
    pub can_crit: bool,
    pub crit_rate: f64,
    pub crit_dmg: f64,
    // Stat buff
    pub buff_stat: StatType,
    pub buff_value: f64,
    pub is_multiplicative: bool,
    // Shield
    pub shield_amount: f64,
    pub max_shield_amount: f64,
}

impl StatusEffect {
    pub fn new(name: &str, effect_type: StatusEffectType) -> Self {
        Self {
            id: EFFECT_COUNTER.fetch_add(1, Ordering::Relaxed),
            name: name.to_string(),
            effect_type,
            is_debuff: false,
            source_unit_id: 0,
            source_unit: None,
            source_team: Team::NEUTRAL,
            remaining_duration: 0,
            total_duration: 0,
            applied_frame: 0,
            dot_damage_per_tick: 0.0,
            dot_damage_type: DamageType::MAGICAL,
            tick_interval: 1,
            tick_accumulator: 0,
            can_crit: false,
            crit_rate: 0.0,
            crit_dmg: 1.0,
            buff_stat: StatType::ATTACK,
            buff_value: 0.0,
            is_multiplicative: false,
            shield_amount: 0.0,
            max_shield_amount: 0.0,
        }
    }

    pub fn is_expired(&self) -> bool {
        if self.effect_type == StatusEffectType::SHIELD {
            self.shield_amount <= 0.0 || self.remaining_duration <= 0
        } else {
            self.remaining_duration <= 0
        }
    }

    pub fn tick(&mut self, target: &UnitRef, frame_number: i32, rng: &mut DeterministicRandom) {
        if self.effect_type == StatusEffectType::DOT && target.borrow().is_alive() {
            self.tick_accumulator += 1;
            if self.tick_accumulator >= self.tick_interval {
                self.tick_accumulator = 0;
                let mut tick_value = self.dot_damage_per_tick;
                let mut is_crit = false;
                if self.can_crit && rng.next_double() < self.crit_rate {
                    tick_value *= self.crit_dmg;
                    is_crit = true;
                }
                let dmg = Damage {
                    value: tick_value,
                    frame_number,
                    dmg_type: Some(self.dot_damage_type),
                    source_unit_id: Some(self.source_unit_id),
                    spell_name: Some(self.name.clone()),
                    crit: is_crit,
                    dot: true,
                    ..Damage::new(tick_value, frame_number)
                };
                let source = self.source_unit.as_ref().and_then(|w| w.upgrade());
                crate::unit::Unit::take_damage(target, dmg, source.as_ref(), &self.name.clone());
            }
        }
        self.remaining_duration -= 1;
    }

    pub fn absorb_damage(&mut self, damage: f64) -> f64 {
        if self.effect_type != StatusEffectType::SHIELD || self.shield_amount <= 0.0 {
            return damage;
        }
        let absorbed = damage.min(self.shield_amount);
        self.shield_amount -= absorbed;
        damage - absorbed
    }

    /// C# Clone does not copy the tick accumulator (it resets to 0) — replicated.
    pub fn clone_effect(&self) -> Self {
        Self {
            id: EFFECT_COUNTER.fetch_add(1, Ordering::Relaxed),
            name: self.name.clone(),
            effect_type: self.effect_type,
            is_debuff: self.is_debuff,
            source_unit_id: self.source_unit_id,
            source_unit: self.source_unit.clone(),
            source_team: self.source_team,
            remaining_duration: self.remaining_duration,
            total_duration: self.total_duration,
            applied_frame: self.applied_frame,
            dot_damage_per_tick: self.dot_damage_per_tick,
            dot_damage_type: self.dot_damage_type,
            tick_interval: self.tick_interval,
            tick_accumulator: 0,
            can_crit: self.can_crit,
            crit_rate: self.crit_rate,
            crit_dmg: self.crit_dmg,
            buff_stat: self.buff_stat,
            buff_value: self.buff_value,
            is_multiplicative: self.is_multiplicative,
            shield_amount: self.shield_amount,
            max_shield_amount: self.max_shield_amount,
        }
    }

    pub fn create_do_t(
        name: &str,
        source_id: i32,
        source_team: Team,
        damage_per_tick: f64,
        dmg_type: DamageType,
        duration: i32,
        tick_interval: i32,
        source_unit: Option<&UnitRef>,
        can_crit: bool,
        crit_rate: f64,
        crit_dmg: f64,
    ) -> Self {
        let mut e = Self::new(name, StatusEffectType::DOT);
        e.is_debuff = true;
        e.source_unit_id = source_id;
        e.source_team = source_team;
        e.dot_damage_per_tick = damage_per_tick;
        e.dot_damage_type = dmg_type;
        e.remaining_duration = duration;
        e.total_duration = duration;
        e.tick_interval = tick_interval;
        e.source_unit = source_unit.map(|u| Rc::downgrade(u));
        e.can_crit = can_crit;
        e.crit_rate = crit_rate;
        e.crit_dmg = crit_dmg;
        e
    }

    pub fn create_stat_buff(
        name: &str,
        source_id: i32,
        source_team: Team,
        stat: StatType,
        value: f64,
        duration: i32,
        multiplicative: bool,
        is_debuff: bool,
    ) -> Self {
        let mut e = Self::new(name, StatusEffectType::STAT_BUFF);
        e.is_debuff = is_debuff;
        e.source_unit_id = source_id;
        e.source_team = source_team;
        e.buff_stat = stat;
        e.buff_value = value;
        e.remaining_duration = duration;
        e.total_duration = duration;
        e.is_multiplicative = multiplicative;
        e
    }

    pub fn create_shield(name: &str, source_id: i32, source_team: Team, amount: f64, duration: i32) -> Self {
        let mut e = Self::new(name, StatusEffectType::SHIELD);
        e.source_unit_id = source_id;
        e.source_team = source_team;
        e.remaining_duration = duration;
        e.total_duration = duration;
        e.shield_amount = amount;
        e.max_shield_amount = amount;
        e
    }

    pub fn create_stun(name: &str, source_id: i32, source_team: Team, duration: i32) -> Self {
        let mut e = Self::new(name, StatusEffectType::STUN);
        e.is_debuff = true;
        e.source_unit_id = source_id;
        e.source_team = source_team;
        e.remaining_duration = duration;
        e.total_duration = duration;
        e
    }
}
