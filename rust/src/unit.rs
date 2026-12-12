use std::cell::RefCell;
use std::rc::Weak;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};

use crate::combat::CombatEvent;
use crate::ItemRef;
use crate::params::GameParams;
use crate::rng::DeterministicRandom;
use crate::SpellRef;
use crate::status::{Damage, StatusEffect};
use crate::traits::TraitType;
use crate::types::{CombatEventType, DamageType, StatType, StatusEffectType, Team, UnitRarity, UnitType};
use crate::{LogRef, Pos, UnitRef};

#[derive(Debug)]
pub struct UnitStats {
    pub health: f64,
    pub attack: f64,
    pub spell_power: f64,
    pub defense: f64,
    pub resistance: f64,
    pub range: f64,
    pub crit_rate: f64,
    pub crit_dmg: f64,
    pub mana: f64,
    pub max_mana: f64,
    pub move_speed: f64,
    pub attack_speed: f64,
    pub spell: Option<SpellRef>,
    pub initial_mana: f64,
}

impl UnitStats {
    pub fn clone_stats(&self) -> UnitStats {
        UnitStats {
            health: self.health,
            attack: self.attack,
            spell_power: self.spell_power,
            defense: self.defense,
            resistance: self.resistance,
            range: self.range,
            crit_rate: self.crit_rate,
            crit_dmg: self.crit_dmg,
            mana: self.mana,
            max_mana: self.max_mana,
            move_speed: self.move_speed,
            attack_speed: self.attack_speed,
            spell: self.spell.as_ref().map(|s| s.borrow().shallow_copy()),
            initial_mana: self.initial_mana,
        }
    }
}

static UNIT_COUNTER: AtomicI32 = AtomicI32::new(0);

#[derive(Debug)]
pub struct Unit {
    pub id: i32,
    pub unit_type: UnitType,
    pub rarity: UnitRarity,
    pub team: Team,
    pub level: i32,
    pub position: Option<Pos>,
    pub initial_position: Option<Pos>,
    pub planned_position: Option<Pos>,
    pub current_health: f64,
    pub current_mana: f64,
    pub basic_attack_mana: f64,
    pub cost: i32,
    pub spell_crit: bool,
    pub basic_attack_overflow: f64,
    pub current_target: Option<Weak<RefCell<Unit>>>,
    pub buffs: HashMap<String, f64>,
    pub active_status_effects: Vec<StatusEffect>,
    pub equipped_items: Vec<ItemRef>,
    pub base_stats: UnitStats,
    pub params: Rc<GameParams>,
    pub combat_log: Option<Weak<RefCell<Vec<CombatEvent>>>>,
}

impl Unit {
    pub fn new(unit_type: UnitType, rarity: UnitRarity, team: Team, params: Rc<GameParams>) -> UnitRef {
        let stats = Self::default_stats(unit_type, &params);
        let initial_mana = stats.initial_mana;
        let basic_attack_mana = params.default_basic_attack_mana;
        let u = Unit {
            id: UNIT_COUNTER.fetch_add(1, Ordering::Relaxed),
            unit_type,
            rarity,
            team,
            level: 1,
            position: None,
            initial_position: None,
            planned_position: None,
            current_health: 0.0,
            current_mana: initial_mana,
            basic_attack_mana,
            cost: 1,
            spell_crit: false,
            basic_attack_overflow: 0.0,
            current_target: None,
            buffs: HashMap::new(),
            active_status_effects: Vec::new(),
            equipped_items: Vec::new(),
            base_stats: stats,
            params,
            combat_log: None,
        };
        let r = Rc::new(RefCell::new(u));
        let mh = r.borrow().get_max_health();
        r.borrow_mut().current_health = mh;
        r
    }

    fn default_stats(ut: UnitType, gp: &GameParams) -> UnitStats {
        if let Some(cfg) = gp.unit_base_stats.get(&ut) {
            return UnitStats {
                health: cfg.health,
                attack: cfg.attack,
                spell_power: cfg.spell_power,
                defense: cfg.defense,
                resistance: cfg.resistance,
                range: cfg.range,
                crit_rate: cfg.crit_rate,
                crit_dmg: cfg.crit_dmg,
                mana: 0.0,
                max_mana: cfg.max_mana,
                move_speed: 1.0,
                attack_speed: cfg.attack_speed,
                spell: crate::spells::create_spell(&cfg.spell_name, Some(gp)),
                initial_mana: cfg.initial_mana,
            };
        }
        UnitStats {
            health: 100.0,
            attack: 10.0,
            spell_power: 1.0,
            defense: 5.0,
            resistance: 5.0,
            range: 1.0,
            crit_rate: 0.25,
            crit_dmg: 1.5,
            mana: 0.0,
            max_mana: 100.0,
            move_speed: 1.0,
            attack_speed: 1.0,
            spell: None,
            initial_mana: 0.0,
        }
    }

    pub fn get_traits(ut: UnitType, gp: Option<&GameParams>) -> Vec<TraitType> {
        if let Some(gp) = gp {
            if let Some(t) = gp.unit_traits.get(&ut) {
                return t.clone();
            }
        }
        crate::params::default_params()
            .unit_traits
            .get(&ut)
            .cloned()
            .unwrap_or_default()
    }

    pub fn get_symbol(ut: UnitType) -> &'static str {
        match ut {
            UnitType::WARRIOR => "W",
            UnitType::ARCHER => "A",
            UnitType::MAGE => "M",
            UnitType::TANK => "T",
            UnitType::ASSASSIN => "S",
            UnitType::LIGHTNING_MAGE => "LM",
            UnitType::ICE_TANK => "IT",
            UnitType::EARTH_TANK => "ET",
            UnitType::FOREST_ARCHER => "FA",
            UnitType::NONE => "U",
        }
    }

    fn stat_buff_additive(&self, stat: StatType) -> f64 {
        self.active_status_effects
            .iter()
            .filter(|e| e.effect_type == StatusEffectType::STAT_BUFF && e.buff_stat == stat && !e.is_multiplicative && !e.is_expired())
            .map(|e| e.buff_value)
            .sum()
    }

    fn stat_buff_multiplicative(&self, stat: StatType) -> f64 {
        self.active_status_effects
            .iter()
            .filter(|e| e.effect_type == StatusEffectType::STAT_BUFF && e.buff_stat == stat && e.is_multiplicative && !e.is_expired())
            .fold(1.0, |acc, e| acc * (1.0 + e.buff_value))
    }

    pub fn get_max_health(&self) -> f64 {
        let scale = self.params.health_scaling_per_level;
        self.base_stats.health * (1.0 + (self.level - 1) as f64 * scale)
            + self.stat_buff_additive(StatType::HEALTH)
    }

    pub fn get_attack(&self) -> f64 {
        let scale = self.params.attack_scaling_per_level;
        let base = self.base_stats.attack * (1.0 + (self.level - 1) as f64 * scale);
        (base + self.stat_buff_additive(StatType::ATTACK)) * self.stat_buff_multiplicative(StatType::ATTACK)
    }

    pub fn get_defense(&self) -> f64 {
        (self.base_stats.defense + self.stat_buff_additive(StatType::DEFENSE))
            * self.stat_buff_multiplicative(StatType::DEFENSE)
    }

    pub fn get_resistance(&self) -> f64 {
        (self.base_stats.resistance + self.stat_buff_additive(StatType::RESISTANCE))
            * self.stat_buff_multiplicative(StatType::RESISTANCE)
    }

    pub fn get_attack_speed(&self) -> f64 {
        let old = *self.buffs.get("attack_speed").unwrap_or(&1.0);
        let base = self.base_stats.attack_speed * old;
        (base + self.stat_buff_additive(StatType::ATTACK_SPEED))
            * self.stat_buff_multiplicative(StatType::ATTACK_SPEED)
    }

    pub fn get_spell_power(&self) -> f64 {
        (self.base_stats.spell_power + self.stat_buff_additive(StatType::SPELL_POWER))
            * self.stat_buff_multiplicative(StatType::SPELL_POWER)
    }

    pub fn get_mana_regen(&self) -> f64 {
        self.stat_buff_additive(StatType::MANA_REGEN)
    }

    pub fn get_life_steal(&self) -> f64 {
        self.stat_buff_additive(StatType::LIFE_STEAL)
    }

    pub fn is_stunned(&self) -> bool {
        self.active_status_effects
            .iter()
            .any(|e| e.effect_type == StatusEffectType::STUN && !e.is_expired())
    }

    pub fn is_mana_locked(&self) -> bool {
        self.active_status_effects.iter().any(|e| {
            e.effect_type == StatusEffectType::SHIELD && !e.is_expired() && e.source_unit_id == self.id
        })
    }

    pub fn get_cost(&self) -> i32 {
        (self.rarity as i32) * 3i32.pow((self.level - 1).max(0) as u32)
    }

    pub fn get_sell_value(&self) -> i32 {
        if (self.rarity as i32) == 1 {
            return self.get_cost();
        }
        if self.level == 1 {
            self.rarity as i32
        } else {
            self.get_cost() - 1
        }
    }

    pub fn is_alive(&self) -> bool {
        self.current_health > 0.0
    }

    pub fn add_basic_attack_mana(&mut self) {
        if !self.is_mana_locked() {
            self.current_mana += self.basic_attack_mana;
        }
    }

    fn premigitation_mana(&mut self, dmg: f64) {
        if !self.is_mana_locked() {
            self.current_mana = (self.current_mana + self.params.pre_mitigation_mana_rate * dmg)
                .min(self.base_stats.max_mana);
        }
    }

    fn postmigitation_mana(&mut self, dmg: f64) {
        if !self.is_mana_locked() {
            self.current_mana = (self.current_mana + self.params.post_mitigation_mana_rate * dmg)
                .min(self.base_stats.max_mana);
        }
    }

    pub fn level_up(&mut self) {
        self.level += 1;
        self.current_health = self.get_max_health();
        if let Some(s) = &self.base_stats.spell {
            s.borrow_mut().update_level(self.level);
        }
    }

    pub fn round_reset(&mut self) {
        self.buffs.clear();
        self.active_status_effects.clear();
        self.current_health = self.get_max_health();
        self.current_mana = self.base_stats.initial_mana;
        self.current_target = None;
        self.basic_attack_overflow = 0.0;
        if let Some(s) = &self.base_stats.spell {
            s.borrow_mut().round_reset();
        }
        self.position = self.initial_position;
    }

    fn absorb_shields(&mut self, damage: f64) -> f64 {
        let mut d = damage;
        for e in self.active_status_effects.iter_mut() {
            if d <= 0.0 {
                break;
            }
            d = e.absorb_damage(d);
        }
        d
    }

    fn push_log(&self, ev: CombatEvent) {
        if let Some(w) = &self.combat_log {
            if let Some(log) = w.upgrade() {
                log.borrow_mut().push(ev);
            }
        }
    }

    pub fn apply_status_effect(unit: &UnitRef, mut effect: StatusEffect, frame_number: i32) {
        effect.applied_frame = frame_number;
        let effect_name = effect.name.clone();
        let ev = {
            let mut u = unit.borrow_mut();
            let desc = format!(
                "{:?} receives {} ({:?}, {} frames)",
                u.unit_type, effect.name, effect.effect_type, effect.remaining_duration
            );
            let position = u.position;
            u.active_status_effects.push(effect);
            CombatEvent {
                frame_number,
                source: None,
                target: Some(unit.clone()),
                event_type: CombatEventType::STATUS_EFFECT_APPLIED,
                spell_name: Some(effect_name),
                damage: 0.0,
                raw_damage: 0.0,
                damage_mitigated: 0.0,
                crit_bool: false,
                is_dot: false,
                dmg_type: None,
                position,
                description: desc,
                match_id: None,
            }
        };
        unit.borrow().push_log(ev);
    }

    pub fn tick_status_effects(unit: &UnitRef, frame_number: i32, rng: &mut DeterministicRandom) {
        // Take effects out so ticking (which may damage this unit) doesn't
        // hold a borrow on the same RefCell.
        let mut effects = {
            let mut u = unit.borrow_mut();
            std::mem::take(&mut u.active_status_effects)
        };
        let mut kept: Vec<StatusEffect> = Vec::new();
        let mut expired_names: Vec<String> = Vec::new();
        for e in effects.iter_mut() {
            if !e.is_expired() {
                e.tick(unit, frame_number, rng);
            }
        }
        for e in effects.into_iter() {
            if e.is_expired() {
                expired_names.push(e.name.clone());
            } else {
                kept.push(e);
            }
        }
        for name in expired_names {
            let (ut, pos) = {
                let u = unit.borrow();
                (u.unit_type, u.position)
            };
            let ev = CombatEvent {
                frame_number,
                source: None,
                target: Some(unit.clone()),
                event_type: CombatEventType::STATUS_EFFECT_REMOVED,
                spell_name: Some(name.clone()),
                damage: 0.0,
                raw_damage: 0.0,
                damage_mitigated: 0.0,
                crit_bool: false,
                is_dot: false,
                dmg_type: None,
                position: pos,
                description: format!("{name} expired on {ut:?}"),
                match_id: None,
            };
            unit.borrow().push_log(ev);
        }
        unit.borrow_mut().active_status_effects = kept;
    }

    pub fn take_damage(target: &UnitRef, dmg: Damage, source: Option<&UnitRef>, spell_name: &str) -> f64 {
        debug_assert!(!dmg.heal, "healing must use heal()");
        // Snapshot source facts before borrowing target.
        let (src_id, src_type_name, src_alive, src_lifesteal, src_is_self) = match source {
            Some(s) => {
                let b = s.borrow();
                (Some(b.id), format!("{:?}", b.unit_type), b.is_alive(), b.get_life_steal(), Rc::ptr_eq(s, target))
            }
            None => (None, "Unknown".to_string(), false, 0.0, false),
        };
        let _ = src_id;

        let (actual_damage, mitigated_amount, died, target_type_name, target_pos) = {
            let mut t = target.borrow_mut();
            t.premigitation_mana(dmg.value);
            let armor_const = t.params.armor_constant;
            let min_dmg = t.params.min_mitigated_damage;
            let mitigated = match dmg.dmg_type {
                Some(DamageType::PHYSICAL) => {
                    (dmg.value * armor_const / (armor_const + t.get_defense())).max(min_dmg)
                }
                Some(DamageType::MAGICAL) => {
                    (dmg.value * armor_const / (armor_const + t.get_resistance())).max(min_dmg)
                }
                _ => dmg.value,
            };
            let after_shield = t.absorb_shields(mitigated);
            let actual = after_shield.min(t.current_health);
            t.current_health -= actual;
            t.postmigitation_mana(actual);
            let mut m = dmg.value - mitigated;
            if m < 0.0 {
                m = 0.0;
            }
            let died = t.current_health <= 0.0;
            (actual, m, died, format!("{:?}", t.unit_type), t.position)
        };

        let ev = CombatEvent {
            frame_number: dmg.frame_number,
            source: source.cloned(),
            target: Some(target.clone()),
            event_type: CombatEventType::DAMAGE_DEALT,
            spell_name: if spell_name.is_empty() { None } else { Some(spell_name.to_string()) },
            damage: actual_damage,
            raw_damage: dmg.value,
            damage_mitigated: mitigated_amount,
            crit_bool: dmg.crit,
            is_dot: dmg.dot,
            dmg_type: dmg.dmg_type,
            position: target_pos,
            description: format!(
                "{} dealt {} {:?} damage to {}{}",
                src_type_name,
                actual_damage,
                dmg.dmg_type.map(|d| format!("{d:?}")).unwrap_or_default(),
                target_type_name,
                if dmg.crit { " with a crit" } else { "" }
            ),
            match_id: None,
        };
        target.borrow().push_log(ev);

        if let Some(s) = source {
            if !src_is_self && src_alive && actual_damage > 0.0 && src_lifesteal > 0.0 {
                let heal_amt = actual_damage * src_lifesteal;
                let heal_dmg = Damage {
                    value: heal_amt,
                    heal: true,
                    frame_number: dmg.frame_number,
                    source_unit_id: src_id,
                    spell_name: Some("Life Steal".into()),
                    ..Damage::new(heal_amt, dmg.frame_number)
                };
                Unit::heal(s, heal_dmg, Some(s), "Life Steal");
            }
        }

        if died {
            let ev = CombatEvent {
                frame_number: dmg.frame_number,
                source: source.cloned(),
                target: Some(target.clone()),
                event_type: CombatEventType::UNIT_DIED,
                spell_name: if spell_name.is_empty() { None } else { Some(spell_name.to_string()) },
                damage: 0.0,
                raw_damage: 0.0,
                damage_mitigated: 0.0,
                crit_bool: false,
                is_dot: false,
                dmg_type: None,
                position: target_pos,
                description: format!("{target_type_name} died."),
                match_id: None,
            };
            target.borrow().push_log(ev);
        }
        actual_damage
    }

    pub fn heal(target: &UnitRef, dmg: Damage, source: Option<&UnitRef>, spell_name: &str) {
        debug_assert!(dmg.heal, "heal() requires a heal Damage");
        let (ut_name, pos) = {
            let mut t = target.borrow_mut();
            let mh = t.get_max_health();
            t.current_health = (t.current_health + dmg.value).min(mh);
            (format!("{:?}", t.unit_type), t.position)
        };
        let ev = CombatEvent {
            frame_number: 0, // C# self_heal hardcodes FrameNumber = 0 — replicated.
            source: source.cloned(),
            target: Some(target.clone()),
            event_type: CombatEventType::HEALING_DONE,
            spell_name: Some(spell_name.to_string()),
            damage: dmg.value,
            raw_damage: 0.0,
            damage_mitigated: 0.0,
            crit_bool: false,
            is_dot: false,
            dmg_type: None,
            position: pos,
            description: format!("{ut_name} healed for {} health.", dmg.value),
            match_id: None,
        };
        target.borrow().push_log(ev);
    }

    pub fn get_basic_final_damage(&self, crit_roll: f64) -> (f64, bool) {
        let base = self.get_attack();
        if crit_roll < self.base_stats.crit_rate {
            ((base * self.base_stats.crit_dmg) as i32 as f64, true)
        } else {
            (base, false)
        }
    }

    pub fn current_target(&self) -> Option<UnitRef> {
        self.current_target.as_ref().and_then(|w| w.upgrade())
    }

    /// Deep clone a set of units, remapping intra-set references
    /// (current_target, spell target, effect source) to the clones.
    /// `unit_map`/`item_map` are keyed by Rc pointer address and are
    /// populated for reuse by Board/Player cloning (fork support).
    pub fn clone_set(
        units: &[UnitRef],
        unit_map: &mut HashMap<usize, UnitRef>,
        item_map: &mut HashMap<usize, ItemRef>,
    ) -> Vec<UnitRef> {
        let key = |u: &UnitRef| Rc::as_ptr(u) as usize;
        let mut clones: Vec<UnitRef> = Vec::new();
        for o in units {
            if let Some(c) = unit_map.get(&key(o)) {
                clones.push(c.clone());
                continue;
            }
            let c = {
                let b = o.borrow();
                let u = Unit::new(b.unit_type, b.rarity, b.team, b.params.clone());
                {
                    let mut um = u.borrow_mut();
                    um.level = b.level;
                    um.cost = b.cost;
                    um.base_stats = b.base_stats.clone_stats();
                    um.current_health = b.current_health;
                    um.current_mana = b.current_mana;
                    um.basic_attack_mana = b.basic_attack_mana;
                    um.basic_attack_overflow = b.basic_attack_overflow;
                    um.spell_crit = b.spell_crit;
                    um.position = b.position;
                    um.initial_position = b.initial_position;
                    um.planned_position = b.planned_position;
                    um.buffs = b.buffs.clone();
                    um.active_status_effects = b.active_status_effects.iter().map(|e| e.clone_effect()).collect();
                    um.unit_type = b.unit_type;
                    um.rarity = b.rarity;
                    um.team = b.team;
                }
                // Items (deep, registered in item_map).
                let items: Vec<ItemRef> = b
                    .equipped_items
                    .iter()
                    .map(|it| {
                        let k = Rc::as_ptr(it) as usize;
                        item_map
                            .entry(k)
                            .or_insert_with(|| Rc::new(RefCell::new(it.borrow().clone_item())))
                            .clone()
                    })
                    .collect();
                u.borrow_mut().equipped_items = items;
                // Combat log weak ref preserved.
                u.borrow_mut().combat_log = b.combat_log.clone();
                u
            };
            unit_map.insert(key(o), c.clone());
            clones.push(c);
        }
        // Remap intra-set references.
        for o in units {
            let Some(c) = unit_map.get(&key(o)).cloned() else { continue };
            let remapped_target = o.borrow().current_target().and_then(|t| unit_map.get(&key(&t)).cloned());
            let remapped_spell_target = {
                let b = o.borrow();
                match &b.base_stats.spell {
                    Some(s) => {
                        let st = s.borrow().target_unit();
                        st.and_then(|t| unit_map.get(&key(&t)).cloned())
                    }
                    None => None,
                }
            };
            let mut cm = c.borrow_mut();
            cm.current_target = remapped_target.map(|t| Rc::downgrade(&t));
            if let Some(s) = &cm.base_stats.spell {
                s.borrow_mut().set_target(remapped_spell_target);
            }
            for e in cm.active_status_effects.iter_mut() {
                e.source_unit = e
                    .source_unit
                    .as_ref()
                    .and_then(|w| w.upgrade())
                    .and_then(|su| unit_map.get(&key(&su)).cloned())
                    .map(|su| Rc::downgrade(&su));
            }
        }
        clones
    }

    pub fn clone_one(u: &UnitRef) -> UnitRef {
        let mut um = HashMap::new();
        let mut im = HashMap::new();
        Self::clone_set(std::slice::from_ref(u), &mut um, &mut im)[0].clone()
    }
}

pub fn log_ref_new() -> LogRef {
    Rc::new(RefCell::new(Vec::new()))
}
