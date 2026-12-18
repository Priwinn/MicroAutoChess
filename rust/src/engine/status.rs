use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicI32, Ordering};

use crate::rng::DeterministicRandom;
use crate::types::{DamageOrigin, DamageType, StatType, StatusEffectType, StatusTag, Team};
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
    /// True for basic-attack damage (attack-only reductions like Bramble apply).
    pub is_attack: bool,
    /// Classification of the damage source (spell/basic attack/item/etc.).
    pub origin: DamageOrigin,
    /// Fraction of target Armor ignored for PHYSICAL damage (0.0..=1.0).
    pub armor_pen_pct: f64,
    /// Fraction of target Magic Resist ignored for MAGICAL damage (0.0..=1.0).
    pub mr_pen_pct: f64,
    /// True when this damage was already redirected from a linked ally (prevents redirect loops).
    pub is_redirected: bool,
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
            is_attack: false,
            origin: DamageOrigin::Other,
            armor_pen_pct: 0.0,
            mr_pen_pct: 0.0,
            is_redirected: false,
        }
    }

    /// Resolve the explicit origin, falling back to basic-attack/source-name
    /// inference for callers that construct `Damage` directly.
    pub fn effective_origin(&self, spell_name: &str) -> DamageOrigin {
        if self.origin != DamageOrigin::Other {
            return self.origin;
        }
        if self.is_attack {
            return DamageOrigin::BasicAttack;
        }
        let from_arg = DamageOrigin::from_source_name(spell_name);
        if from_arg != DamageOrigin::Other {
            return from_arg;
        }
        self.spell_name
            .as_deref()
            .map(DamageOrigin::from_source_name)
            .unwrap_or(DamageOrigin::Other)
    }
}

static EFFECT_COUNTER: AtomicI32 = AtomicI32::new(0);

#[derive(Debug)]
pub struct StatusEffect {
    pub id: i32,
    pub name: String,
    pub effect_type: StatusEffectType,
    /// Unified buff/debuff tags shared by spell, item, and trait effects.
    pub tags: Vec<StatusTag>,
    pub source_unit_id: i32,
    pub source_unit: Option<Weak<RefCell<crate::unit::Unit>>>,
    pub source_team: Team,
    /// Remaining effect lifetime in frames. Permanent effects keep this at
    /// `PERMANENT_DURATION` and do not tick down.
    pub remaining_duration: i32,
    pub total_duration: i32,
    /// True for effects with no expiry (still read by getters; skipped by
    /// the per-frame tick path except DoTs/shield cleanup).
    pub permanent: bool,
    pub applied_frame: i32,
    // DoT
    pub dot_damage_per_tick: f64,
    pub dot_damage_type: DamageType,
    pub tick_interval: i32,
    tick_accumulator: i32,
    /// Source classification for DoT tick Damage/events.
    pub damage_origin: DamageOrigin,
    pub can_crit: bool,
    pub crit_rate: f64,
    pub crit_dmg: f64,
    // Stat buff
    pub buff_stat: StatType,
    pub buff_value: f64,
    pub initial_buff_value: f64,
    pub buff_decays: bool,
    pub is_multiplicative: bool,
    // Shield
    pub shield_amount: f64,
    pub max_shield_amount: f64,
    pub shield_decays: bool,
    /// Number of aggregated stacks represented by this STAT_BUFF or MARK.
    pub stack_count: i32,
    /// Optional named key for `StatusEffectType::MARK` debuffs.
    pub mark_key: Option<String>,
    /// Optional per-stack damage amplification the mark's source deals to this target (e.g. 0.15 per mark).
    pub mark_damage_amp_per_stack: f64,
    /// Optional fractional reduction to outgoing damage dealt by a unit carrying this mark.
    pub mark_damage_dealt_reduction: f64,
    /// Optional linked ally to receive redirected damage / receive healing when this unit deals damage.
    pub redirect_target: Option<Weak<RefCell<crate::unit::Unit>>>,
    /// Fraction of incoming non-redirected damage diverted to `redirect_target` (0.0..=1.0).
    pub redirect_pct: f64,
    /// Fraction of actual damage dealt by this unit that heals `redirect_target`.
    pub heal_partner_pct_dealt: f64,
    /// If true, when the holder dies, transfer this MARK's stacks to the nearest living ally.
    pub transfer_on_death: bool,
    /// Optional effects fired on the holder's killer/source when the marked holder dies (e.g. viral explosion).
    pub on_death_explode_effects: Vec<crate::items::EffectSpec>,
    // Granted cause/effect trigger listeners (StatusEffectType::CAUSE_EFFECTS)
    pub cause_effects: Vec<crate::items::ItemSpecialEffect>,
    pub cause_source: String,
    pub cause_source_tag: StatusTag,
    pub cause_fx_index: i32,
    /// Per-special-effect runtime state: next allowed frame, trigger count,
    /// once-per-combat used flag.
    pub cause_next_frames: Vec<i32>,
    pub cause_counts: Vec<i32>,
    pub cause_once_used: Vec<bool>,
}

impl StatusEffect {
    /// Display/legacy value for permanent effects; permanence is tracked by
    /// `permanent` and permanent effects never tick this value down.
    pub const PERMANENT_DURATION: i32 = 999999;

    pub fn new(name: &str, effect_type: StatusEffectType) -> Self {
        let tags = match effect_type {
            StatusEffectType::DOT => vec![StatusTag::Debuff, StatusTag::Dot],
            StatusEffectType::STUN => {
                vec![StatusTag::Debuff, StatusTag::Stun, StatusTag::CrowdControl]
            }
            StatusEffectType::SHIELD => vec![StatusTag::Buff, StatusTag::Shield],
            StatusEffectType::STAT_BUFF => vec![StatusTag::Buff, StatusTag::StatBuff],
            StatusEffectType::CAUSE_EFFECTS => vec![StatusTag::Buff, StatusTag::Trigger],
            StatusEffectType::MARK => vec![StatusTag::Debuff, StatusTag::Mark],
        };
        Self {
            id: EFFECT_COUNTER.fetch_add(1, Ordering::Relaxed),
            name: name.to_string(),
            effect_type,
            tags,
            source_unit_id: 0,
            source_unit: None,
            source_team: Team::NEUTRAL,
            remaining_duration: 0,
            total_duration: 0,
            permanent: false,
            applied_frame: 0,
            dot_damage_per_tick: 0.0,
            dot_damage_type: DamageType::MAGICAL,
            tick_interval: 1,
            tick_accumulator: 0,
            damage_origin: DamageOrigin::Other,
            can_crit: false,
            crit_rate: 0.0,
            crit_dmg: 1.0,
            buff_stat: StatType::AD,
            buff_value: 0.0,
            initial_buff_value: 0.0,
            buff_decays: false,
            is_multiplicative: false,
            shield_amount: 0.0,
            max_shield_amount: 0.0,
            shield_decays: false,
            stack_count: 1,
            mark_key: None,
            mark_damage_amp_per_stack: 0.0,
            mark_damage_dealt_reduction: 0.0,
            redirect_target: None,
            redirect_pct: 0.0,
            heal_partner_pct_dealt: 0.0,
            transfer_on_death: false,
            on_death_explode_effects: Vec::new(),
            cause_effects: Vec::new(),
            cause_source: String::new(),
            cause_source_tag: StatusTag::Item,
            cause_fx_index: 0,
            cause_next_frames: Vec::new(),
            cause_counts: Vec::new(),
            cause_once_used: Vec::new(),
        }
    }

    pub fn has_tag(&self, tag: StatusTag) -> bool {
        self.tags.contains(&tag)
    }

    pub fn add_tags(&mut self, tags: &[StatusTag]) {
        for tag in tags {
            if !self.tags.contains(tag) {
                self.tags.push(*tag);
            }
        }
    }

    pub fn with_tags(mut self, tags: &[StatusTag]) -> Self {
        self.add_tags(tags);
        self
    }

    pub fn with_damage_origin(mut self, origin: DamageOrigin) -> Self {
        self.damage_origin = origin;
        self
    }

    pub fn is_buff(&self) -> bool {
        self.has_tag(StatusTag::Buff)
    }

    pub fn is_debuff(&self) -> bool {
        self.has_tag(StatusTag::Debuff)
    }

    pub fn is_permanent(&self) -> bool {
        self.permanent
    }

    /// Set the effect lifetime in frames. Durations at/above
    /// `PERMANENT_DURATION` are permanent and never tick down.
    pub fn set_duration(&mut self, duration: i32) {
        self.permanent = duration >= Self::PERMANENT_DURATION;
        self.remaining_duration = duration;
        self.total_duration = duration;
    }

    pub fn set_permanent(&mut self) {
        self.permanent = true;
        self.remaining_duration = Self::PERMANENT_DURATION;
        self.total_duration = Self::PERMANENT_DURATION;
    }

    /// Whether this effect needs work in the per-frame status tick: finite
    /// countdowns, DoT damage ticks, decaying shields, or removing expired
    /// statuses. Permanent stat buffs/markers/trigger listeners return false.
    pub fn requires_tick(&self) -> bool {
        if self.is_expired() {
            return true;
        }
        match self.effect_type {
            StatusEffectType::DOT => true,
            StatusEffectType::SHIELD if self.shield_decays && self.total_duration > 0 => true,
            StatusEffectType::STAT_BUFF if self.buff_decays && self.total_duration > 0 => true,
            _ => !self.permanent,
        }
    }

    pub fn is_expired(&self) -> bool {
        if self.effect_type == StatusEffectType::SHIELD {
            self.shield_amount <= 0.0 || (!self.permanent && self.remaining_duration <= 0)
        } else {
            !self.permanent && self.remaining_duration <= 0
        }
    }

    pub fn tick(&mut self, target: &UnitRef, frame_number: i32, rng: &mut DeterministicRandom) {
        self.tick_with_active(target, frame_number, rng, true);
    }

    /// Tick this effect. For non-stacking Burn DoTs, `dot_active` is false
    /// for weaker burns that are still counting down but are suppressed by a
    /// stronger active burn; their timer advances and they deal damage once
    /// they become the strongest active burn.
    pub fn tick_with_active(
        &mut self,
        target: &UnitRef,
        frame_number: i32,
        rng: &mut DeterministicRandom,
        dot_active: bool,
    ) {
        if self.effect_type == StatusEffectType::DOT && target.borrow().is_alive() {
            self.tick_accumulator += 1;
            if self.tick_accumulator >= self.tick_interval {
                self.tick_accumulator = 0;
                if dot_active {
                    let mut tick_value = self.dot_damage_per_tick;
                    let mut is_crit = false;
                    if self.can_crit
                        && !matches!(self.damage_origin, DamageOrigin::Item | DamageOrigin::Burn)
                        && rng.next_double() < self.crit_rate
                    {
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
                        origin: self.damage_origin,
                        ..Damage::new(tick_value, frame_number)
                    };
                    let source = self.source_unit.as_ref().and_then(|w| w.upgrade());
                    crate::unit::Unit::take_damage(target, dmg, source.as_ref(), &self.name.clone());
                }
            }
        }
        self.tick_time();
    }

    /// Advance time-based state (shield decay and duration countdown).
    /// Permanent effects keep their duration unchanged.
    pub(crate) fn tick_time(&mut self) {
        if self.effect_type == StatusEffectType::SHIELD && self.shield_decays && self.total_duration > 0 {
            self.remaining_duration -= 1;
            let frac = (self.remaining_duration.max(0) as f64) / self.total_duration as f64;
            self.shield_amount = self.shield_amount.min(self.max_shield_amount * frac);
            return;
        }
        if self.effect_type == StatusEffectType::STAT_BUFF && self.buff_decays && self.total_duration > 0 {
            self.remaining_duration -= 1;
            let frac = (self.remaining_duration.max(0) as f64) / self.total_duration as f64;
            self.buff_value = self.initial_buff_value * frac;
            return;
        }
        if !self.permanent {
            self.remaining_duration -= 1;
        }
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
            tags: self.tags.clone(),
            source_unit_id: self.source_unit_id,
            source_unit: self.source_unit.clone(),
            source_team: self.source_team,
            remaining_duration: self.remaining_duration,
            total_duration: self.total_duration,
            permanent: self.permanent,
            applied_frame: self.applied_frame,
            dot_damage_per_tick: self.dot_damage_per_tick,
            dot_damage_type: self.dot_damage_type,
            tick_interval: self.tick_interval,
            tick_accumulator: 0,
            damage_origin: self.damage_origin,
            can_crit: self.can_crit,
            crit_rate: self.crit_rate,
            crit_dmg: self.crit_dmg,
            buff_stat: self.buff_stat,
            buff_value: self.buff_value,
            initial_buff_value: self.initial_buff_value,
            buff_decays: self.buff_decays,
            is_multiplicative: self.is_multiplicative,
            shield_amount: self.shield_amount,
            max_shield_amount: self.max_shield_amount,
            shield_decays: self.shield_decays,
            stack_count: self.stack_count,
            mark_key: self.mark_key.clone(),
            mark_damage_amp_per_stack: self.mark_damage_amp_per_stack,
            mark_damage_dealt_reduction: self.mark_damage_dealt_reduction,
            redirect_target: self.redirect_target.clone(),
            redirect_pct: self.redirect_pct,
            heal_partner_pct_dealt: self.heal_partner_pct_dealt,
            transfer_on_death: self.transfer_on_death,
            on_death_explode_effects: self.on_death_explode_effects.clone(),
            cause_effects: self.cause_effects.clone(),
            cause_source: self.cause_source.clone(),
            cause_source_tag: self.cause_source_tag,
            cause_fx_index: self.cause_fx_index,
            cause_next_frames: self.cause_next_frames.clone(),
            cause_counts: self.cause_counts.clone(),
            cause_once_used: self.cause_once_used.clone(),
        }
    }

    /// Create a granted cause/effect listener buff. `duration_frames <= 0`
    /// means permanent (explicit permanent flag, displayed as 999999 frames).
    pub fn create_cause_effects(
        name: &str,
        source_id: i32,
        source_team: Team,
        source_label: String,
        source_tag: StatusTag,
        cause_fx_index: i32,
        cause_effects: Vec<crate::items::ItemSpecialEffect>,
        duration_frames: i32,
    ) -> Self {
        let mut e = Self::new(name, StatusEffectType::CAUSE_EFFECTS);
        e.source_unit_id = source_id;
        e.source_team = source_team;
        if duration_frames > 0 {
            e.set_duration(duration_frames);
        } else {
            e.set_permanent();
        }
        e.cause_source = source_label;
        e.cause_source_tag = source_tag;
        e.cause_fx_index = cause_fx_index;
        let n = cause_effects.len();
        e.cause_effects = cause_effects;
        e.cause_next_frames = vec![0; n];
        e.cause_counts = vec![0; n];
        e.cause_once_used = vec![false; n];
        e.add_tags(&[StatusTag::Trigger, source_tag]);
        e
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
        e.source_unit_id = source_id;
        e.source_team = source_team;
        e.dot_damage_per_tick = damage_per_tick;
        e.dot_damage_type = dmg_type;
        e.damage_origin = DamageOrigin::from_source_name(name);
        e.set_duration(duration);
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
        e.tags = if is_debuff {
            vec![StatusTag::Debuff, StatusTag::StatBuff]
        } else {
            vec![StatusTag::Buff, StatusTag::StatBuff]
        };
        e.source_unit_id = source_id;
        e.source_team = source_team;
        e.buff_stat = stat;
        e.buff_value = value;
        e.set_duration(duration);
        e.is_multiplicative = multiplicative;
        e
    }

    pub fn create_shield(name: &str, source_id: i32, source_team: Team, amount: f64, duration: i32) -> Self {
        let mut e = Self::new(name, StatusEffectType::SHIELD);
        e.source_unit_id = source_id;
        e.source_team = source_team;
        e.set_duration(duration);
        e.shield_amount = amount;
        e.max_shield_amount = amount;
        e
    }

    pub fn create_shield_decaying(
        name: &str,
        source_id: i32,
        source_team: Team,
        amount: f64,
        duration: i32,
    ) -> Self {
        let mut e = Self::create_shield(name, source_id, source_team, amount, duration);
        // Decaying shields are inherently time-based; preserve legacy decay
        // even when the configured lifetime is the permanent sentinel.
        e.permanent = false;
        e.shield_decays = true;
        e
    }

    pub fn create_stun(name: &str, source_id: i32, source_team: Team, duration: i32) -> Self {
        let mut e = Self::new(name, StatusEffectType::STUN);
        e.source_unit_id = source_id;
        e.source_team = source_team;
        e.set_duration(duration);
        e
    }

    /// Marker buff: cannot be crowd-controlled (Unstoppable).
    pub fn create_unstoppable(name: &str, source_id: i32, source_team: Team, duration: i32) -> Self {
        let mut e = Self::create_stat_buff(name, source_id, source_team, StatType::HEALTH, 0.0, duration, false, false);
        e.add_tags(&[StatusTag::Unstoppable]);
        e
    }

    /// Marker buff: cannot be targeted, but damage (DoTs/AoE) still applies.
    pub fn create_untargetable(name: &str, source_id: i32, source_team: Team, duration: i32) -> Self {
        let mut e = Self::create_stat_buff(name, source_id, source_team, StatType::HEALTH, 0.0, duration, false, false);
        e.add_tags(&[StatusTag::Untargetable]);
        e
    }

    /// Named stackable/consumable mark debuff.
    pub fn create_mark(
        name: &str,
        mark_key: &str,
        source_id: i32,
        source_team: Team,
        duration: i32,
        stacks: i32,
    ) -> Self {
        let mut e = Self::new(name, StatusEffectType::MARK);
        e.source_unit_id = source_id;
        e.source_team = source_team;
        e.mark_key = Some(mark_key.to_string());
        e.stack_count = stacks.max(1);
        e.set_duration(duration);
        e
    }

    /// Marker buff: immune to all damage.
    pub fn create_invulnerable(name: &str, source_id: i32, source_team: Team, duration: i32) -> Self {
        let mut e = Self::create_stat_buff(name, source_id, source_team, StatType::HEALTH, 0.0, duration, false, false);
        e.add_tags(&[StatusTag::Invulnerable]);
        e
    }
}
