use std::cell::RefCell;
use std::rc::Weak;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};

use crate::combat::CombatEvent;
use crate::ItemRef;
use crate::params::GameParams;
use crate::rng::DeterministicRandom;
use crate::SpellRef;
use crate::status::{Damage, StatusEffect};
use crate::traits::TraitType;
use crate::types::{CombatEventType, DamageOrigin, DamageType, StatType, StatusEffectType, StatusTag, Team, UnitRarity, UnitType};
use crate::{LogRef, Pos, UnitRef};

#[derive(Debug)]
pub struct UnitStats {
    pub health: f64,
    /// Unit base attack damage before the AD stat multiplier.
    pub basic_ad: f64,
    /// AD stat on the 100 scale (100 = 100%), derived attack damage multiplier.
    pub ad: f64,
    /// SP stat on the 100 scale (100 = 100%).
    pub spell_power: f64,
    pub defense: f64,
    pub resistance: f64,
    pub range: f64,
    pub crit_rate: f64,
    pub crit_dmg: f64,
    pub mana: f64,
    pub max_mana: f64,
    /// Base movement rate in cells per second.
    pub base_move_speed: f64,
    /// Base basic-attack rate in attacks per second.
    pub base_attack_speed: f64,
    pub spell: Option<SpellRef>,
    pub initial_mana: f64,
}

impl UnitStats {
    pub fn clone_stats(&self) -> UnitStats {
        UnitStats {
            health: self.health,
            basic_ad: self.basic_ad,
            ad: self.ad,
            spell_power: self.spell_power,
            defense: self.defense,
            resistance: self.resistance,
            range: self.range,
            crit_rate: self.crit_rate,
            crit_dmg: self.crit_dmg,
            mana: self.mana,
            max_mana: self.max_mana,
            base_move_speed: self.base_move_speed,
            base_attack_speed: self.base_attack_speed,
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
    /// Board unit obtained while bench+board were full (carousel overflow):
    /// sits past the level cap until space is made, else auto-sold at combat start.
    pub overflow_pending: bool,
    /// Saved overflow initiative carried into the next basic-attack timing check.
    pub basic_attack_overflow: f64,
    /// Saved overflow initiative carried into the next movement timing check.
    pub movement_overflow: f64,
    /// Current combat frame mirrored from `CombatEngine::frame_number` for `&self` lock queries.
    pub cast_clock_frame: i32,
    /// Frame number until which this unit is busy casting/channeling (`frame < cast_busy_until_frame`).
    pub cast_busy_until_frame: i32,
    /// Frame number until which cast mana lock applies (`frame < mana_lock_until_frame`).
    pub mana_lock_until_frame: i32,
    /// Mana-lock behavior for the current/most recent cast.
    pub mana_lock_mode: crate::params::ManaLockMode,
    /// True between `CAST_SPELL` planning and spell execution/cancellation.
    pub cast_impact_pending: bool,
    /// Cumulative post-mitigation damage dealt by this unit during the current combat.
    pub damage_dealt_this_combat: f64,
    /// Current continuous movement direction for `MovementMode::BounceLine` units (cleared in `round_reset`).
    pub move_dir: Option<(f64, f64)>,
    /// Per-target hit count dealt by this unit during the current combat (cleared in `round_reset`).
    pub combat_hit_counts: BTreeMap<i32, i32>,
    /// Rolling buffer of `(frame_number, actual_damage)` taken for rewind/delayed-heal effects.
    pub recent_damage_taken: Vec<(i32, f64)>,
    /// Currently active alternate combat form key (`None` = base form).
    pub active_form: Option<String>,
    /// True for temporary combat-only summoned units / placeables.
    pub is_summon: bool,
    pub summon_owner_id: Option<i32>,
    pub summon_remaining_frames: Option<i32>,
    pub summon_remaining_attacks: Option<i32>,
    /// Cross-round persistent per-unit counters/stacks (e.g. `"stat:spell_power"`, `"takedowns"`, `"fame"`, `"beats"`).
    /// NOT cleared by `round_reset()`.
    pub persistent_stacks: BTreeMap<String, f64>,
    /// Original owning unit ID when cloned into a combat engine (so meta events write back accurately).
    pub origin_unit_id: Option<i32>,
    /// Active trait tier map (1-based breakpoint tier, 0 = inactive) populated at combat start.
    pub active_trait_tiers: BTreeMap<String, i32>,
    /// Cross-round persistent per-unit tags (e.g. `"bias"`, `"record_contract"`). NOT cleared by `round_reset()`.
    pub persistent_tags: BTreeSet<String>,
    /// Snapshot of owning player's `flags` at combat start (e.g. `"record_side_b"`).
    pub active_player_flags: BTreeSet<String>,
    /// Monotonic placement order stamped when moved from bench onto the board
    /// (used for strongest-unit tiebreaker).
    pub placed_order: u64,
    /// Cumulative healing and shielding received during the current combat (cleared in `round_reset`).
    pub healing_and_shielding_received: f64,
    /// Original star level prior to temporary combat ascension (`EffectKind::ASCEND_STAR`); restored in `round_reset`.
    pub pre_ascend_level: Option<i32>,
    /// Snapshot of owning player's `trait_counters` at combat start (e.g. `"hype"`).
    pub active_player_counters: BTreeMap<String, f64>,
    /// For 0-slot placeable board tokens: the trait that spawned and owns this token.
    pub bound_token_trait: Option<crate::traits::TraitType>,
    /// Hex-overlay tag at this unit's combat-start position (e.g. `"spotlight_hex"`). Cleared in `round_reset`.
    pub active_hex_tag: Option<String>,
    /// Extra traits granted to this unit instance (e.g. chosen featured band). NOT cleared in `round_reset`.
    pub bonus_traits: Vec<crate::traits::TraitType>,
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
        let basic_attack_mana = params
            .primary_role_definition(&unit_type)
            .map(|r| r.mana_per_attack)
            .unwrap_or(params.default_basic_attack_mana);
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
            overflow_pending: false,
            basic_attack_overflow: 0.0,
            movement_overflow: 0.0,
            cast_clock_frame: 0,
            cast_busy_until_frame: 0,
            mana_lock_until_frame: 0,
            mana_lock_mode: crate::params::ManaLockMode::Timed,
            cast_impact_pending: false,
            damage_dealt_this_combat: 0.0,
            move_dir: None,
            combat_hit_counts: BTreeMap::new(),
            recent_damage_taken: Vec::new(),
            active_form: None,
            is_summon: false,
            summon_owner_id: None,
            summon_remaining_frames: None,
            summon_remaining_attacks: None,
            persistent_stacks: BTreeMap::new(),
            origin_unit_id: None,
            active_trait_tiers: BTreeMap::new(),
            persistent_tags: BTreeSet::new(),
            active_player_flags: BTreeSet::new(),
            placed_order: 0,
            healing_and_shielding_received: 0.0,
            pre_ascend_level: None,
            active_player_counters: BTreeMap::new(),
            bound_token_trait: None,
            active_hex_tag: None,
            bonus_traits: Vec::new(),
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
        if let Some(cfg) = gp.units.get(&ut).map(|u| &u.base_stats) {
            return UnitStats {
                health: cfg.health,
                basic_ad: cfg.basic_ad,
                ad: cfg.ad,
                spell_power: cfg.spell_power,
                defense: cfg.defense,
                resistance: cfg.resistance,
                range: cfg.range,
                crit_rate: cfg.crit_rate,
                crit_dmg: cfg.crit_dmg,
                mana: 0.0,
                max_mana: cfg.max_mana,
                base_move_speed: cfg.base_move_speed,
                base_attack_speed: cfg.base_attack_speed,
                spell: crate::spells::create_spell(&cfg.spell_name, Some(gp)),
                initial_mana: cfg.initial_mana,
            };
        }
        UnitStats {
            health: 100.0,
            basic_ad: 10.0,
            ad: 100.0,
            spell_power: 100.0,
            defense: 5.0,
            resistance: 5.0,
            range: 1.0,
            crit_rate: 0.25,
            crit_dmg: 1.5,
            mana: 0.0,
            max_mana: 100.0,
            base_move_speed: 2.5,
            base_attack_speed: 1.0,
            spell: None,
            initial_mana: 0.0,
        }
    }

    pub fn get_traits(ut: UnitType, gp: Option<&GameParams>) -> Vec<TraitType> {
        if let Some(gp) = gp {
            if let Some(u) = gp.units.get(&ut) {
                return u.traits.clone();
            }
        }
        crate::params::default_params()
            .units
            .get(&ut)
            .map(|u| u.traits.clone())
            .unwrap_or_default()
    }

    /// Token symbol from the unit's params (config-driven), falling back to
    /// the unit key.
    pub fn symbol(&self) -> &str {
        self.params.unit_symbol(&self.unit_type)
    }

    /// Display name from the unit's params (config-driven).
    pub fn display_name(&self) -> &str {
        self.params.unit_name(&self.unit_type)
    }

    /// Legacy static helper; resolves against default config unless params
    /// are supplied.
    pub fn get_symbol(ut: UnitType, gp: Option<&GameParams>) -> String {
        match gp {
            Some(gp) => gp.unit_symbol(&ut).to_string(),
            None => crate::params::default_params().unit_symbol(&ut).to_string(),
        }
    }

    fn stat_buff_additive(&self, stat: StatType) -> f64 {
        self.active_status_effects
            .iter()
            .filter(|e| {
                (e.effect_type == StatusEffectType::STAT_BUFF
                    || (e.effect_type == StatusEffectType::CAUSE_EFFECTS && e.buff_value != 0.0))
                    && e.buff_stat == stat
                    && !e.is_multiplicative
                    && !e.has_tag(StatusTag::Sunder)
                    && !e.has_tag(StatusTag::Shred)
                    && !e.is_expired()
            })
            .map(|e| e.buff_value)
            .sum()
    }

    /// AD and SP are stored on a 100-point scale (100 = 100%). Their
    /// multiplicative bonus fields are also authored in points and divided
    /// by 100 when folded into the multiplier pool.
    fn is_point_stat(stat: StatType) -> bool {
        matches!(stat, StatType::AD | StatType::SPELL_POWER)
    }

    fn stat_buff_multiplicative(&self, stat: StatType) -> f64 {
        1.0 + self
            .active_status_effects
            .iter()
            .filter(|e| {
                e.effect_type == StatusEffectType::STAT_BUFF
                    && e.buff_stat == stat
                    && e.is_multiplicative
                    && !e.has_tag(StatusTag::Sunder)
                    && !e.has_tag(StatusTag::Shred)
                    && !e.is_expired()
            })
            .map(|e| e.buff_value)
            .sum::<f64>()
            * if Self::is_point_stat(stat) { 0.01 } else { 1.0 }
    }

    /// Strongest active percentage reduction (Sunder for Defense, Shred for
    /// Resistance). Multiple sources coexist and tick independently, but only
    /// the highest reduction applies; weaker ones take over when it expires.
    fn percent_armor_resistance_reduction(&self, stat: StatType, tag: StatusTag) -> f64 {
        self.active_status_effects
            .iter()
            .filter(|e| {
                e.effect_type == StatusEffectType::STAT_BUFF
                    && e.buff_stat == stat
                    && e.has_tag(tag)
                    && !e.is_expired()
            })
            .map(|e| (-e.buff_value).max(0.0))
            .fold(0.0, f64::max)
            .clamp(0.0, 1.0)
    }

    /// Equipped-item bonuses, applied live in the getters below so prep and
    /// combat tooltips both reflect current equipment. (Previously items
    /// only became STAT_BUFF effects inside CombatEngine setup, so prep
    /// unit views never showed item stats and combat clones were the sole
    /// consumers. Trait/spell buffs still flow through status effects.)
    fn unconditional_max_health(&self) -> f64 {
        let mult = self.params.star_health_multiplier(self.level);
        let mut hp = self.base_stats.health * mult + self.stat_buff_additive(StatType::HEALTH);
        for item in &self.equipped_items {
            let ib = item.borrow();
            let Some(def) = ib.definition_ref(Some(&self.params)) else { continue };
            for bonus in &def.bonuses {
                if bonus.stat == StatType::HEALTH && !bonus.is_multiplicative {
                    hp += bonus.value;
                }
            }
        }
        hp
    }

    /// Threshold check using the explicitly configured stat selector.
    /// Health thresholds compare current HP against max HP * pct.
    fn conditional_active(
        above: Option<&crate::items::PercentThreshold>,
        below: Option<&crate::items::PercentThreshold>,
        current_hp: f64,
        max_hp: f64,
    ) -> bool {
        if let Some(a) = above {
            if a.stat != StatType::HEALTH {
                return false;
            }
            if max_hp <= 0.0 || current_hp <= max_hp * a.pct {
                return false;
            }
        }
        if let Some(b) = below {
            if b.stat != StatType::HEALTH {
                return false;
            }
            if max_hp > 0.0 && current_hp >= max_hp * b.pct {
                return false;
            }
        }
        true
    }

    fn item_stat_additive(&self, stat: StatType) -> f64 {
        let mut sum = 0.0;
        let max_hp = if stat == StatType::HEALTH { None } else { Some(self.unconditional_max_health()) };
        for item in &self.equipped_items {
            let ib = item.borrow();
            let Some(def) = ib.definition_ref(Some(&self.params)) else { continue };
            for bonus in &def.bonuses {
                if bonus.stat == stat && !bonus.is_multiplicative {
                    sum += bonus.value;
                }
            }
            if let Some(max_hp) = max_hp {
                for cb in &def.conditional_bonuses {
                    if cb.stat == stat
                        && !cb.is_multiplicative
                        && Self::conditional_active(cb.above.as_ref(), cb.below.as_ref(), self.current_health, max_hp)
                    {
                        sum += cb.value;
                    }
                }
            }
        }
        sum
    }

    fn item_stat_multiplicative(&self, stat: StatType) -> f64 {
        let mut sum = 0.0;
        let max_hp = if stat == StatType::HEALTH { None } else { Some(self.unconditional_max_health()) };
        for item in &self.equipped_items {
            let ib = item.borrow();
            let Some(def) = ib.definition_ref(Some(&self.params)) else { continue };
            for bonus in &def.bonuses {
                if bonus.stat == stat && bonus.is_multiplicative {
                    sum += bonus.value;
                }
            }
            if let Some(max_hp) = max_hp {
                for cb in &def.conditional_bonuses {
                    if cb.stat == stat
                        && cb.is_multiplicative
                        && Self::conditional_active(cb.above.as_ref(), cb.below.as_ref(), self.current_health, max_hp)
                    {
                        sum += cb.value;
                    }
                }
            }
        }
        1.0 + sum * if Self::is_point_stat(stat) { 0.01 } else { 1.0 }
    }

    pub fn get_max_health(&self) -> f64 {
        let mult = self.params.star_health_multiplier(self.level);
        (self.base_stats.health * mult
            + self.stat_buff_additive(StatType::HEALTH)
            + self.item_stat_additive(StatType::HEALTH))
            * self.stat_buff_multiplicative(StatType::HEALTH)
            * self.item_stat_multiplicative(StatType::HEALTH)
    }

    /// Star-scaled basic AD before the AD stat multiplier.
    pub fn get_basic_ad(&self) -> f64 {
        let mult = self.params.star_attack_multiplier(self.level);
        self.base_stats.basic_ad * mult
    }

    /// AD stat on the 100 scale (100 = 100%): starts at 100, increased by
    /// additive point bonuses and multiplicative point pools.
    pub fn get_ad(&self) -> f64 {
        (self.base_stats.ad
            + self.stat_buff_additive(StatType::AD)
            + self.item_stat_additive(StatType::AD))
            * (self.stat_buff_multiplicative(StatType::AD)
                * self.item_stat_multiplicative(StatType::AD))
    }

    /// Effective basic-attack damage after applying AD to basicAD.
    pub fn get_attack_damage(&self) -> f64 {
        self.get_basic_ad() * self.get_ad() / 100.0
    }

    pub fn get_defense(&self) -> f64 {
        let base = (self.base_stats.defense
            + self.stat_buff_additive(StatType::DEFENSE)
            + self.item_stat_additive(StatType::DEFENSE))
            * (self.stat_buff_multiplicative(StatType::DEFENSE)
                * self.item_stat_multiplicative(StatType::DEFENSE));
        base * (1.0 - self.percent_armor_resistance_reduction(StatType::DEFENSE, StatusTag::Sunder))
    }

    pub fn get_resistance(&self) -> f64 {
        let base = (self.base_stats.resistance
            + self.stat_buff_additive(StatType::RESISTANCE)
            + self.item_stat_additive(StatType::RESISTANCE))
            * (self.stat_buff_multiplicative(StatType::RESISTANCE)
                * self.item_stat_multiplicative(StatType::RESISTANCE));
        base * (1.0 - self.percent_armor_resistance_reduction(StatType::RESISTANCE, StatusTag::Shred))
    }

    /// Effective basic-attack rate in attacks per second: configured base
    /// attack speed with additive percentage bonuses and multiplicative pools.
    pub fn get_attack_speed(&self) -> f64 {
        let old = *self.buffs.get("attack_speed").unwrap_or(&1.0);
        let base = self.base_stats.base_attack_speed * old;
        if self.has_status_tag(StatusTag::FixedAttackSpeed) {
            return base;
        }
        base * (1.0
            + self.stat_buff_additive(StatType::ATTACK_SPEED)
            + self.item_stat_additive(StatType::ATTACK_SPEED))
            * (self.stat_buff_multiplicative(StatType::ATTACK_SPEED)
                * self.item_stat_multiplicative(StatType::ATTACK_SPEED))
    }

    /// Raw additive bonus attack speed fraction (even when `FixedAttackSpeed` locks effective AS).
    pub fn raw_bonus_attack_speed_pct(&self) -> f64 {
        (self.stat_buff_additive(StatType::ATTACK_SPEED)
            + self.item_stat_additive(StatType::ATTACK_SPEED))
        .max(0.0)
    }

    pub fn has_status_tag(&self, tag: StatusTag) -> bool {
        self.active_status_effects
            .iter()
            .any(|e| !e.is_expired() && e.has_tag(tag))
    }

    pub fn get_base_attack_speed(&self) -> f64 {
        self.base_stats.base_attack_speed
    }

    /// Effective movement rate in cells per second.
    pub fn get_move_speed(&self) -> f64 {
        (self.base_stats.base_move_speed
            * (1.0
                + self.stat_buff_additive(StatType::MOVE_SPEED)
                + self.item_stat_additive(StatType::MOVE_SPEED)))
        .max(0.5)
    }

    /// Sum of actual post-mitigation damage taken within the last `window_frames` frames.
    pub fn recent_damage_in_window(&self, current_frame: i32, window_frames: i32) -> f64 {
        let cutoff = current_frame - window_frames.max(0);
        self.recent_damage_taken
            .iter()
            .filter(|(f, _)| *f >= cutoff)
            .map(|(_, d)| *d)
            .sum()
    }

    pub fn get_base_move_speed(&self) -> f64 {
        self.base_stats.base_move_speed
    }

    /// Effective attack range in hex cells (base + additive ATTACK_RANGE buffs/items).
    pub fn get_range(&self) -> f64 {
        (self.base_stats.range
            + self.stat_buff_additive(StatType::ATTACK_RANGE)
            + self.item_stat_additive(StatType::ATTACK_RANGE))
        .max(1.0)
    }

    /// Whether this unit can perform basic attacks (respects active form override).
    pub fn can_attack(&self) -> bool {
        if let Some(entry) = self.params.units.get(&self.unit_type) {
            if let Some(fk) = &self.active_form {
                if let Some(Some(ca)) = entry.forms.get(fk).map(|f| f.can_attack) {
                    return ca;
                }
            }
            entry.can_attack
        } else {
            true
        }
    }

    /// Primary configured combat role definition, if the unit's roles list
    /// contains a configured role.
    pub fn role_definition(&self) -> Option<&crate::roles::RoleDefinition> {
        self.params.primary_role_definition(&self.unit_type)
    }

    pub fn get_mana_per_attack(&self) -> f64 {
        self.basic_attack_mana
    }

    /// Equal-distance targeting tiebreak weight from the unit's primary role
    /// (higher wins only after attack distance/L2 distance ties).
    pub fn get_targeting_priority(&self) -> f64 {
        self.role_definition()
            .map(|r| r.targeting_priority)
            .unwrap_or(0.0)
    }

    /// Contested-movement priority from the unit's primary role (higher wins
    /// when multiple units try to enter the same hex; attack speed breaks ties).
    pub fn get_movement_priority(&self) -> f64 {
        self.role_definition()
            .map(|r| r.movement_priority)
            .unwrap_or(0.0)
    }

    pub fn get_spell_power(&self) -> f64 {
        (self.base_stats.spell_power
            + self.stat_buff_additive(StatType::SPELL_POWER)
            + self.item_stat_additive(StatType::SPELL_POWER))
            * (self.stat_buff_multiplicative(StatType::SPELL_POWER)
                * self.item_stat_multiplicative(StatType::SPELL_POWER))
    }

    pub fn get_mana_regen(&self) -> f64 {
        self.stat_buff_additive(StatType::MANA_REGEN)
            + self.item_stat_additive(StatType::MANA_REGEN)
            + self
                .role_definition()
                .map(|r| r.mana_regen_per_second)
                .unwrap_or(0.0)
    }

    pub fn get_max_mana(&self) -> f64 {
        if self.base_stats.max_mana <= 0.0 {
            0.0
        } else {
            let pct = self.stat_buff_additive(StatType::MAX_MANA_PCT)
                + self.item_stat_additive(StatType::MAX_MANA_PCT);
            (self.base_stats.max_mana * (1.0 + pct)).max(1.0)
        }
    }

    pub fn get_ability_damage_reduction(&self) -> f64 {
        (self.stat_buff_additive(StatType::ABILITY_DAMAGE_REDUCTION)
            + self.item_stat_additive(StatType::ABILITY_DAMAGE_REDUCTION))
        .clamp(0.0, 0.9)
    }

    pub fn get_damage_dealt_reduction(&self) -> f64 {
        let stat_red = self
            .active_status_effects
            .iter()
            .filter(|e| {
                e.effect_type == StatusEffectType::STAT_BUFF
                    && e.buff_stat == StatType::DAMAGE_DEALT_REDUCTION
                    && !e.is_multiplicative
                    && !e.is_expired()
            })
            .map(|e| e.buff_value)
            .fold(0.0_f64, f64::max);
        let mark_red: f64 = self
            .active_status_effects
            .iter()
            .filter(|e| {
                e.effect_type == StatusEffectType::MARK
                    && !e.is_expired()
                    && e.mark_damage_dealt_reduction > 0.0
            })
            .map(|e| e.mark_damage_dealt_reduction)
            .fold(0.0_f64, f64::max);
        stat_red.max(mark_red).clamp(0.0, 0.9)
    }

    pub fn get_echo_spell_scale(&self) -> f64 {
        (self.stat_buff_additive(StatType::ECHO_SPELL_SCALE)
            + self.item_stat_additive(StatType::ECHO_SPELL_SCALE))
        .clamp(0.0, 2.0)
    }

    pub fn has_mark(&self, key: &str) -> bool {
        self.active_status_effects.iter().any(|e| {
            e.effect_type == StatusEffectType::MARK
                && !e.is_expired()
                && e.mark_key.as_deref() == Some(key)
        })
    }

    pub fn is_placeable_token(&self) -> bool {
        self.params
            .units
            .get(&self.unit_type)
            .map(|e| e.is_placeable_token)
            .unwrap_or(false)
    }

    pub fn is_movable(&self) -> bool {
        self.params
            .units
            .get(&self.unit_type)
            .map(|e| e.movable)
            .unwrap_or(true)
    }

    pub fn get_life_steal(&self) -> f64 {
        self.stat_buff_additive(StatType::LIFE_STEAL)
            + self.item_stat_additive(StatType::LIFE_STEAL)
            + self.role_definition().map(|r| r.omnivamp).unwrap_or(0.0)
    }

    pub fn get_omnivamp(&self) -> f64 {
        self.get_life_steal()
    }

    pub fn get_crit_rate(&self) -> f64 {
        (self.base_stats.crit_rate + self.stat_buff_additive(StatType::CRIT_RATE) + self.item_stat_additive(StatType::CRIT_RATE))
            * (self.stat_buff_multiplicative(StatType::CRIT_RATE) * self.item_stat_multiplicative(StatType::CRIT_RATE))
    }

    pub fn get_crit_dmg(&self) -> f64 {
        (self.base_stats.crit_dmg + self.stat_buff_additive(StatType::CRIT_DMG) + self.item_stat_additive(StatType::CRIT_DMG))
            * (self.stat_buff_multiplicative(StatType::CRIT_DMG) * self.item_stat_multiplicative(StatType::CRIT_DMG))
    }

    /// Flat additive percentage stats (item bonuses + buffs): damage
    /// reduction taken, damage amplification dealt, mana-gain amp,
    /// healing/shielding received amp, and wound (healing reduction).
    pub fn get_damage_reduction(&self) -> f64 {
        (self.stat_buff_additive(StatType::DAMAGE_REDUCTION) + self.item_stat_additive(StatType::DAMAGE_REDUCTION)).clamp(-0.9, 0.9)
    }

    pub fn get_flat_damage_reduction(&self) -> f64 {
        (self.stat_buff_additive(StatType::FLAT_DAMAGE_REDUCTION)
            + self.item_stat_additive(StatType::FLAT_DAMAGE_REDUCTION))
        .max(0.0)
    }

    pub fn get_damage_amp(&self) -> f64 {
        self.stat_buff_additive(StatType::DAMAGE_AMP) + self.item_stat_additive(StatType::DAMAGE_AMP)
    }

    pub fn get_mana_amp(&self) -> f64 {
        self.stat_buff_additive(StatType::MANA_AMP) + self.item_stat_additive(StatType::MANA_AMP)
    }

    pub fn get_heal_amp(&self) -> f64 {
        self.stat_buff_additive(StatType::HEAL_AMP) + self.item_stat_additive(StatType::HEAL_AMP)
    }

    pub fn get_wound_reduction(&self) -> f64 {
        // Wound does not stack: only the strongest active source applies.
        let strongest = self
            .active_status_effects
            .iter()
            .filter(|e| {
                e.effect_type == StatusEffectType::STAT_BUFF
                    && e.buff_stat == StatType::WOUND
                    && !e.is_expired()
            })
            .map(|e| e.buff_value)
            .fold(0.0, f64::max);
        (strongest + self.item_stat_additive(StatType::WOUND)).clamp(0.0, 0.9)
    }

    pub fn get_attack_damage_reduction(&self) -> f64 {
        (self.stat_buff_additive(StatType::ATTACK_DAMAGE_REDUCTION)
            + self.item_stat_additive(StatType::ATTACK_DAMAGE_REDUCTION))
            .clamp(-0.9, 0.9)
    }

    pub fn get_damage_amp_vs_tank(&self) -> f64 {
        self.stat_buff_additive(StatType::DAMAGE_AMP_VS_TANK) + self.item_stat_additive(StatType::DAMAGE_AMP_VS_TANK)
    }

    pub fn is_untargetable(&self) -> bool {
        self.active_status_effects
            .iter()
            .any(|e| e.has_tag(StatusTag::Untargetable) && !e.is_expired())
    }

    pub fn is_invulnerable(&self) -> bool {
        self.active_status_effects
            .iter()
            .any(|e| e.has_tag(StatusTag::Invulnerable) && !e.is_expired())
    }

    pub fn is_stunned(&self) -> bool {
        // Unstoppable-tagged effects suppress stuns/CC.
        if self
            .active_status_effects
            .iter()
            .any(|e| e.has_tag(StatusTag::Unstoppable) && !e.is_expired())
        {
            return false;
        }
        self.active_status_effects
            .iter()
            .any(|e| (e.effect_type == StatusEffectType::STUN || e.has_tag(StatusTag::Stun)) && !e.is_expired())
    }

    pub fn has_self_shield(&self) -> bool {
        self.active_status_effects.iter().any(|e| {
            e.has_tag(StatusTag::Shield) && !e.is_expired() && e.source_unit_id == self.id
        })
    }

    pub fn is_cast_busy(&self) -> bool {
        self.cast_clock_frame < self.cast_busy_until_frame
    }

    pub fn is_mana_locked(&self) -> bool {
        if self.cast_clock_frame >= self.mana_lock_until_frame {
            return false;
        }
        match self.mana_lock_mode {
            crate::params::ManaLockMode::Timed | crate::params::ManaLockMode::EffectDuration => true,
            crate::params::ManaLockMode::WhileSelfShieldHolds => {
                self.has_self_shield()
                    || (self.cast_impact_pending && self.cast_clock_frame < self.cast_busy_until_frame)
            }
        }
    }

    pub fn base_unit_cost(&self) -> i32 {
        self.params
            .units
            .get(&self.unit_type)
            .and_then(|u| u.cost_override)
            .unwrap_or(self.rarity as i32)
    }

    pub fn get_cost(&self) -> i32 {
        self.base_unit_cost() * self.params.star_cost_multiplier.pow((self.level - 1).max(0) as u32)
    }

    pub fn get_sell_value(&self) -> i32 {
        let base = self.base_unit_cost();
        if base == 1 {
            return self.get_cost();
        }
        if self.level == 1 {
            base
        } else {
            (self.get_cost() - self.params.sellback_penalty).max(0)
        }
    }

    pub fn is_alive(&self) -> bool {
        self.current_health > 0.0
    }

    pub fn add_basic_attack_mana(&mut self) {
        if !self.is_mana_locked() {
            self.current_mana += self.basic_attack_mana * (1.0 + self.get_mana_amp());
        }
    }

    /// Role-based mana from taking damage. Units with a configured role only
    /// gain it when `manaFromDamageTaken` is enabled (Tank); units without a
    /// role fall back to the legacy global pre/post mitigation rates.
    fn gain_damage_taken_mana(&mut self, raw_pre_mitigation: f64, actual_post_mitigation: f64) {
        if self.is_mana_locked() {
            return;
        }
        let (pre_rate, post_rate, cap) = match self.role_definition() {
            Some(role) => {
                if !role.mana_from_damage_taken {
                    return;
                }
                (
                    role.pre_mitigation_mana_rate,
                    role.post_mitigation_mana_rate,
                    role.damage_taken_mana_cap,
                )
            }
            None => (
                self.params.pre_mitigation_mana_rate,
                self.params.post_mitigation_mana_rate,
                0.0,
            ),
        };
        let raw_gain = pre_rate * raw_pre_mitigation + post_rate * actual_post_mitigation;
        let capped = if cap > 0.0 { raw_gain.min(cap) } else { raw_gain };
        if capped > 0.0 {
            let amp = 1.0 + self.get_mana_amp();
            self.current_mana = (self.current_mana + capped * amp).min(self.get_max_mana());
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
        self.movement_overflow = 0.0;
        self.cast_clock_frame = 0;
        self.cast_busy_until_frame = 0;
        self.mana_lock_until_frame = 0;
        self.mana_lock_mode = crate::params::ManaLockMode::Timed;
        self.cast_impact_pending = false;
        self.damage_dealt_this_combat = 0.0;
        self.move_dir = None;
        self.combat_hit_counts.clear();
        self.recent_damage_taken.clear();
        self.active_trait_tiers.clear();
        self.active_player_flags.clear();
        self.active_player_counters.clear();
        self.active_hex_tag = None;
        self.healing_and_shielding_received = 0.0;
        if let Some(prev_lvl) = self.pre_ascend_level.take() {
            self.level = prev_lvl;
            if let Some(ref s) = self.base_stats.spell {
                s.borrow_mut().update_level(prev_lvl);
            }
            self.current_health = self.get_max_health();
        }
        if self.active_form.take().is_some() {
            if let Some(cfg) = self.params.units.get(&self.unit_type).map(|u| &u.base_stats) {
                self.base_stats.range = cfg.range;
                self.base_stats.max_mana = cfg.max_mana;
                let mut sp = crate::spells::create_spell(&cfg.spell_name, Some(&self.params));
                if let Some(ref s) = sp {
                    s.borrow_mut().update_level(self.level);
                }
                self.base_stats.spell = sp.take();
            }
        }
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

    /// Insert or refresh a granted cause/effect listener buff (same name and
    /// source id refreshes duration/definition while preserving runtime
    /// counters/cooldowns when the effect count is unchanged).
    pub fn upsert_cause_effect(unit: &UnitRef, mut effect: StatusEffect, frame_number: i32) {
        effect.applied_frame = frame_number;
        {
            let mut u = unit.borrow_mut();
            if let Some(existing) = u.active_status_effects.iter_mut().find(|e| {
                e.effect_type == StatusEffectType::CAUSE_EFFECTS
                    && e.name == effect.name
                    && e.source_unit_id == effect.source_unit_id
            }) {
                existing.remaining_duration = effect.remaining_duration;
                existing.total_duration = effect.total_duration;
                existing.permanent = effect.permanent;
                existing.applied_frame = frame_number;
                existing.tags = effect.tags;
                existing.cause_effects = effect.cause_effects;
                existing.cause_source = effect.cause_source;
                existing.cause_source_tag = effect.cause_source_tag;
                existing.cause_fx_index = effect.cause_fx_index;
                let n = existing.cause_effects.len();
                if existing.cause_next_frames.len() != n {
                    existing.cause_next_frames = vec![0; n];
                    existing.cause_counts = vec![0; n];
                    existing.cause_once_used = vec![false; n];
                }
                return;
            }
        }
        Self::apply_status_effect(unit, effect, frame_number);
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
                origin: DamageOrigin::Other,
            }
        };
        unit.borrow().push_log(ev);
    }

    pub fn tick_status_effects(unit: &UnitRef, frame_number: i32, rng: &mut DeterministicRandom) {
        // Fast path: permanent stat buffs/markers/trigger listeners never
        // tick, so units carrying only those skip the tick machinery entirely.
        let needs_tick = {
            let u = unit.borrow();
            u.active_status_effects.iter().any(|e| e.requires_tick())
        };
        if !needs_tick {
            return;
        }
        let has_active_dot = {
            let u = unit.borrow();
            u.active_status_effects
                .iter()
                .any(|e| e.effect_type == StatusEffectType::DOT && !e.is_expired())
        };
        let mut expired_names: Vec<String> = Vec::new();
        if !has_active_dot {
            // No active DoT can damage this unit during the tick, so advance
            // durations in place without relocating/allocating the Vec.
            let mut u = unit.borrow_mut();
            u.active_status_effects.retain_mut(|e| {
                if !e.is_expired() {
                    e.tick_time();
                }
                if e.is_expired() {
                    expired_names.push(e.name.clone());
                    false
                } else {
                    true
                }
            });
        } else {
            // Take effects out so DoT ticks (which may damage this unit)
            // don't hold a borrow on the same RefCell.
            let mut effects = {
                let mut u = unit.borrow_mut();
                std::mem::take(&mut u.active_status_effects)
            };
            let mut kept: Vec<StatusEffect> = Vec::with_capacity(effects.len());
            // Burns do not stack: all active burns tick down, but only the
            // strongest currently active burn deals damage. Weaker burns take
            // over automatically when stronger ones expire.
            let strongest_burn_id = effects
                .iter()
                .filter(|e| {
                    e.effect_type == StatusEffectType::DOT
                        && e.has_tag(StatusTag::Burn)
                        && !e.is_expired()
                })
                .max_by(|a, b| {
                    a.dot_damage_per_tick
                        .partial_cmp(&b.dot_damage_per_tick)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|e| e.id);
            for e in effects.iter_mut() {
                if !e.is_expired() {
                    if e.effect_type == StatusEffectType::DOT {
                        let dot_active =
                            !e.has_tag(StatusTag::Burn) || Some(e.id) == strongest_burn_id;
                        e.tick_with_active(unit, frame_number, rng, dot_active);
                    } else {
                        e.tick_time();
                    }
                }
            }
            for e in effects.into_iter() {
                if e.is_expired() {
                    expired_names.push(e.name.clone());
                } else {
                    kept.push(e);
                }
            }
            unit.borrow_mut().active_status_effects = kept;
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
                origin: DamageOrigin::Other,
            };
            unit.borrow().push_log(ev);
        }
    }

    pub fn take_damage(target: &UnitRef, mut dmg: Damage, source: Option<&UnitRef>, spell_name: &str) -> f64 {
        debug_assert!(!dmg.heal, "healing must use heal()");
        // Untargetable only blocks targeting; damage such as DoTs/AoE still
        // applies. Only Invulnerable blocks incoming damage.
        if target.borrow().is_invulnerable() {
            return 0.0;
        }
        // Soul-link damage redirection (single-hop only via `is_redirected`).
        if !dmg.is_redirected && dmg.value > 0.0 {
            let redirect_link: Option<(UnitRef, f64)> = {
                let tb = target.borrow();
                tb.active_status_effects.iter().find_map(|e| {
                    if !e.is_expired() && e.redirect_pct > 0.0 {
                        if let Some(partner) = e.redirect_target.as_ref().and_then(|w| w.upgrade()) {
                            if !Rc::ptr_eq(&partner, target) && partner.borrow().is_alive() {
                                return Some((partner, e.redirect_pct.clamp(0.0, 1.0)));
                            }
                        }
                    }
                    None
                })
            };
            if let Some((partner, pct)) = redirect_link {
                let diverted = dmg.value * pct;
                dmg.value -= diverted;
                let mut rdmg = dmg.clone();
                rdmg.value = diverted;
                rdmg.is_redirected = true;
                Unit::take_damage(&partner, rdmg, source, spell_name);
            }
        }
        let origin = dmg.effective_origin(spell_name);
        let crit = dmg.crit && !matches!(origin, DamageOrigin::Item | DamageOrigin::Burn);
        // Snapshot source facts before borrowing target.
        let (src_id, src_type_name, src_alive, src_lifesteal, src_is_self, src_amp, src_amp_vs_tank, src_dmg_red, src_heal_partners) = match source {
            Some(s) => {
                let b = s.borrow();
                let life_steal = if origin.allows_omnivamp() {
                    b.get_life_steal()
                } else {
                    0.0
                };
                let is_self = Rc::ptr_eq(s, target);
                let partners: Vec<(UnitRef, f64)> = if is_self {
                    Vec::new()
                } else {
                    b.active_status_effects
                        .iter()
                        .filter_map(|e| {
                            if !e.is_expired() && e.heal_partner_pct_dealt > 0.0 {
                                let p = e.redirect_target.as_ref()?.upgrade()?;
                                if !Rc::ptr_eq(&p, s) {
                                    return Some((p, e.heal_partner_pct_dealt));
                                }
                            }
                            None
                        })
                        .collect()
                };
                (
                    Some(b.id),
                    format!("{:?}", b.unit_type),
                    b.is_alive(),
                    life_steal,
                    is_self,
                    if is_self { 0.0 } else { b.get_damage_amp() },
                    if is_self { 0.0 } else { b.get_damage_amp_vs_tank() },
                    if is_self { 0.0 } else { b.get_damage_dealt_reduction() },
                    partners,
                )
            }
            None => (None, "Unknown".to_string(), false, 0.0, false, 0.0, 0.0, 0.0, Vec::new()),
        };
        let _ = src_id;

        let (actual_damage, mitigated_amount, died, target_type_name, target_pos) = {
            let mut t = target.borrow_mut();
            let vs_tank = t.params.unit_has_role(&t.unit_type, "tank");
            let mark_amp: f64 = match src_id {
                Some(sid) if !src_is_self => t
                    .active_status_effects
                    .iter()
                    .filter(|e| {
                        e.effect_type == StatusEffectType::MARK
                            && e.source_unit_id == sid
                            && e.mark_damage_amp_per_stack > 0.0
                            && !e.is_expired()
                    })
                    .map(|e| e.stack_count as f64 * e.mark_damage_amp_per_stack)
                    .sum(),
                _ => 0.0,
            };
            let src_amp_total = src_amp + if vs_tank { src_amp_vs_tank } else { 0.0 } + mark_amp;
            let raw = dmg.value * (1.0 + src_amp_total) * (1.0 - src_dmg_red);
            let armor_const = t.params.armor_constant;
            let min_dmg = t.params.min_mitigated_damage;
            let dr = (t.get_damage_reduction()
                + if dmg.is_attack { t.get_attack_damage_reduction() } else { 0.0 }
                + if origin == DamageOrigin::Spell { t.get_ability_damage_reduction() } else { 0.0 })
                .clamp(0.0, 0.95);
            let eff_def = (t.get_defense() * (1.0 - dmg.armor_pen_pct.clamp(0.0, 1.0))).max(0.0);
            let eff_res = (t.get_resistance() * (1.0 - dmg.mr_pen_pct.clamp(0.0, 1.0))).max(0.0);
            let mut mitigated = (match dmg.dmg_type {
                Some(DamageType::PHYSICAL) => {
                    (raw * armor_const / (armor_const + eff_def)).max(min_dmg)
                }
                Some(DamageType::MAGICAL) => {
                    (raw * armor_const / (armor_const + eff_res)).max(min_dmg)
                }
                _ => raw,
            }) * (1.0 - dr);
            let flat_dr = t.get_flat_damage_reduction();
            if flat_dr > 0.0 {
                mitigated = (mitigated - flat_dr).max(0.0);
            }
            let after_shield = t.absorb_shields(mitigated);
            let actual = after_shield.min(t.current_health);
            t.current_health -= actual;
            if actual > 0.0 {
                let keep_frames = (t.params.engine_fps * 15.0).round() as i32;
                let cutoff = dmg.frame_number - keep_frames;
                t.recent_damage_taken.retain(|(f, _)| *f >= cutoff);
                t.recent_damage_taken.push((dmg.frame_number, actual));
            }
            t.gain_damage_taken_mana(raw, actual);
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
            crit_bool: crit,
            is_dot: dmg.dot,
            dmg_type: dmg.dmg_type,
            position: target_pos,
            description: format!(
                "{} dealt {} {:?} damage to {}{}",
                src_type_name,
                actual_damage,
                dmg.dmg_type.map(|d| format!("{d:?}")).unwrap_or_default(),
                target_type_name,
                if crit { " with a crit" } else { "" }
            ),
            match_id: None,
            origin,
        };
        target.borrow().push_log(ev);

        if let Some(s) = source {
            if !src_is_self && actual_damage > 0.0 {
                let target_id = target.borrow().id;
                let mut sb = s.borrow_mut();
                sb.damage_dealt_this_combat += actual_damage;
                *sb.combat_hit_counts.entry(target_id).or_insert(0) += 1;
            }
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
            if !src_is_self && actual_damage > 0.0 && !src_heal_partners.is_empty() {
                for (partner, pct) in &src_heal_partners {
                    if partner.borrow().is_alive() {
                        let h_amt = actual_damage * *pct;
                        let h_dmg = Damage {
                            value: h_amt,
                            heal: true,
                            frame_number: dmg.frame_number,
                            source_unit_id: src_id,
                            spell_name: Some("Soul Link".into()),
                            ..Damage::new(h_amt, dmg.frame_number)
                        };
                        Unit::heal(partner, h_dmg, Some(s), "Soul Link");
                    }
                }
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
                origin,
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
            let amount = dmg.value * (1.0 + t.get_heal_amp()) * (1.0 - t.get_wound_reduction());
            t.current_health = (t.current_health + amount).min(mh);
            if amount > 0.0 {
                t.healing_and_shielding_received += amount;
            }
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
            origin: DamageOrigin::Other,
        };
        target.borrow().push_log(ev);
    }

    pub fn get_basic_final_damage(&self, crit_roll: f64) -> (f64, bool) {
        let base = self.get_attack_damage();
        if crit_roll < self.get_crit_rate() {
            ((base * self.get_crit_dmg()) as i32 as f64, true)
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
                    um.movement_overflow = b.movement_overflow;
                    um.cast_clock_frame = b.cast_clock_frame;
                    um.cast_busy_until_frame = b.cast_busy_until_frame;
                    um.mana_lock_until_frame = b.mana_lock_until_frame;
                    um.mana_lock_mode = b.mana_lock_mode;
                    um.cast_impact_pending = b.cast_impact_pending;
                    um.damage_dealt_this_combat = b.damage_dealt_this_combat;
                    um.move_dir = b.move_dir;
                    um.combat_hit_counts = b.combat_hit_counts.clone();
                    um.recent_damage_taken = b.recent_damage_taken.clone();
                    um.active_form = b.active_form.clone();
                    um.is_summon = b.is_summon;
                    um.summon_owner_id = b.summon_owner_id;
                    um.summon_remaining_frames = b.summon_remaining_frames;
                    um.summon_remaining_attacks = b.summon_remaining_attacks;
                    um.persistent_stacks = b.persistent_stacks.clone();
                    um.origin_unit_id = b.origin_unit_id;
                    um.active_trait_tiers = b.active_trait_tiers.clone();
                    um.persistent_tags = b.persistent_tags.clone();
                    um.active_player_flags = b.active_player_flags.clone();
                    um.placed_order = b.placed_order;
                    um.healing_and_shielding_received = b.healing_and_shielding_received;
                    um.pre_ascend_level = b.pre_ascend_level;
                    um.active_player_counters = b.active_player_counters.clone();
                    um.bound_token_trait = b.bound_token_trait;
                    um.active_hex_tag = b.active_hex_tag.clone();
                    um.bonus_traits = b.bonus_traits.clone();
                    um.spell_crit = b.spell_crit;
                    um.overflow_pending = b.overflow_pending;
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
                e.redirect_target = e
                    .redirect_target
                    .as_ref()
                    .and_then(|w| w.upgrade())
                    .and_then(|ru| unit_map.get(&key(&ru)).cloned())
                    .map(|ru| Rc::downgrade(&ru));
            }
        }
        clones
    }

    pub fn clone_one(u: &UnitRef) -> UnitRef {
        let mut um = HashMap::new();
        let mut im = HashMap::new();
        Self::clone_set(std::slice::from_ref(u), &mut um, &mut im)[0].clone()
    }

    /// Sort key for TFT's strongest-unit tiebreaker (higher wins, except `id` where lower wins):
    /// equipped item count → last placed from bench → star level → base cost → deterministic ID.
    pub fn strongest_key(&self) -> (usize, u64, i32, i32, std::cmp::Reverse<i32>) {
        (
            self.equipped_items.len(),
            self.placed_order,
            self.level,
            self.base_unit_cost(),
            std::cmp::Reverse(self.id),
        )
    }
}

/// Return the strongest unit of `unit_type` among `units` using `Unit::strongest_key`.
pub fn strongest_unit_of_type(units: &[UnitRef], ut: UnitType) -> Option<UnitRef> {
    units
        .iter()
        .filter(|u| {
            let b = u.borrow();
            b.unit_type == ut && !b.is_summon
        })
        .max_by_key(|u| u.borrow().strongest_key())
        .cloned()
}

pub fn log_ref_new() -> LogRef {
    Rc::new(RefCell::new(Vec::new()))
}
