use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::params::ScalingValue;
use crate::types::{DamageType, StatType, StatusTag};

/// Config-backed item identifier. Item type keys and recipes are fully
/// config-defined (uppercased underscore form, e.g. `WARRIORS_BLADE`,
/// `KINGSBANE`, `DOOMSPIRE_CROWN`). No item names or recipes are compiled
/// into the engine.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemType(&'static str);

fn intern_item_type(name: &str) -> &'static str {
    static INTERNED: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut set = INTERNED.get_or_init(|| Mutex::new(HashSet::new())).lock().unwrap();
    if let Some(existing) = set.iter().copied().find(|s| *s == name) {
        return existing;
    }
    let leaked: &'static str = Box::leak(name.to_string().into_boxed_str());
    set.insert(leaked);
    leaked
}

impl ItemType {
    pub fn new(name: impl AsRef<str>) -> Self {
        Self(intern_item_type(name.as_ref()))
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }

    /// All item types from the default config, in configured order.
    pub fn all() -> Vec<ItemType> {
        crate::params::default_params().item_types()
    }
}

impl Default for ItemType {
    fn default() -> Self {
        Self("")
    }
}

impl fmt::Display for ItemType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl fmt::Debug for ItemType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl From<&str> for ItemType {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for ItemType {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl PartialEq<str> for ItemType {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for ItemType {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl Serialize for ItemType {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for ItemType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        Ok(Self::new(name))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemStatBonus {
    pub stat: StatType,
    pub value: f64,
    #[serde(default)]
    pub is_multiplicative: bool,
}

/// Stat bonus that only applies while the holder's health fraction meets
/// a threshold (evaluated live in the unit getters, e.g. Ironheart Amulet's
/// above-50% durability or Hand of the Justiciar's doubling).
/// Explicit stat threshold used by conditional item bonuses and item-effect
/// causes. The compared stat is selected in config (`stat: HEALTH`), and
/// `pct` is a fraction of that stat's maximum (e.g. `0.5` = 50% max HP).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PercentThreshold {
    pub stat: StatType,
    pub pct: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionalItemBonus {
    pub stat: StatType,
    pub value: f64,
    #[serde(default)]
    pub is_multiplicative: bool,
    #[serde(default)]
    pub above: Option<PercentThreshold>,
    #[serde(default)]
    pub below: Option<PercentThreshold>,
}

/// When an item special effect can trigger. Configured per effect in
/// `itemDefinitions[].specialEffects[]` (see `ItemSpecialEffect`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CauseKind {
    #[default]
    COMBAT_START,
    /// Always-on passive applied once during combat setup.
    PASSIVE,
    /// Runs once per engine frame (for continuously recalculated effects
    /// such as Stoneward Aegis's per-targeting-enemy bonus).
    EVERY_FRAME,
    /// Continuous aura: effects are applied each frame to targets within the
    /// configured `auraRange` and removed once the target leaves / source dies.
    AURA,
    BASIC_ATTACK,
    BASIC_ATTACK_HIT,
    BASIC_ATTACK_CRIT,
    SPELL_CAST,
    TAKE_DAMAGE,
    DEATH,
    EVERY_N_SECONDS,
    ENEMY_SPELL_CAST,
    STRUCK_BY_ATTACK,
    DEAL_DAMAGE,
    ON_KILL,
    /// Fires on living allies when a teammate dies (optionally gated by `unitType`).
    ALLY_DIED,
    /// Fires on living enemies when an opposing unit dies (optionally gated by `requireTargetMark`).
    ENEMY_DIED,
    /// Fires on living enemies when an opposing unit is damaged and left at/below `below` threshold.
    ENEMY_BELOW_HP,
    /// Fires once when elapsed combat time reaches `atSecs`.
    AT_SECONDS,
    /// Fires on both `TAKE_DAMAGE` and `DEAL_DAMAGE` using a single shared trigger counter.
    DAMAGE_TAKEN_OR_DEALT,
    /// Fires once on the winning team's participating units when combat ends with a winner.
    COMBAT_WON,
}

/// Trigger parameters for an item special effect.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CauseSpec {
    pub kind: CauseKind,
    /// For BASIC_ATTACK/SPELL_CAST: fire every Nth trigger (0/1 = always).
    pub count: i32,
    /// For EVERY_N_SECONDS: tick interval in seconds.
    pub interval_secs: f64,
    /// For TAKE_DAMAGE: only fire while the selected stat is at/below this
    /// configured threshold (typically `{stat: HEALTH, pct: 0.5}` for 50% HP).
    pub below: Option<PercentThreshold>,
    /// Optional threshold requiring the selected stat to be strictly above `pct` of max.
    pub above: Option<PercentThreshold>,
    /// Optional minimum absolute max Health required for this cause to trigger (0 = none).
    pub min_max_health: f64,
    /// For ALLY_DIED: optional unit-type key filter (case-insensitive) matching the dying ally.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit_type: Option<String>,
    /// Optional minimum bonus max Health (above star-scaled base HP) required to trigger.
    pub min_bonus_health: f64,
    /// Optional row filter on the team's side: `> 0` requires starting in the front N rows; `< 0` requires starting behind the front |N| rows.
    pub front_rows: i32,
    /// When true, only fires if the holder currently has no living adjacent allies.
    pub require_no_adjacent_allies: bool,
    /// For `ALLY_DIED`: only fires if the dying ally was the team's strongest copy of its unit type.
    pub require_strongest_target: bool,
    /// Only fires if the holder is the team's strongest copy of its unit type.
    pub require_holder_strongest: bool,
    /// Optional persistent tag gates on the holder (`Unit.persistent_tags`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_unit_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forbid_unit_tag: Option<String>,
    /// Optional player flag gates (`Player.flags` copied into `Unit.active_player_flags`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_player_flag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forbid_player_flag: Option<String>,
    /// For `AT_SECONDS`: elapsed combat seconds at which this trigger fires once.
    #[serde(default)]
    pub at_secs: f64,
    /// Optional holder unit-type key filter (case-insensitive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_unit_type: Option<String>,
    /// Optional mark key required on `ctx.target` (e.g. `captivated`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_target_mark: Option<String>,
    /// Optional mark key required on at least one living enemy (e.g. for `EVERY_N_SECONDS` scaling).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_any_marked_enemy: Option<String>,
    /// Optional team-shared trigger counter key (enforces `teamLimitMin..teamLimit` across all teammates).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_limit_key: Option<String>,
    /// Inclusive lower bound (0-based) on the team-shared trigger counter before incrementing.
    #[serde(default)]
    pub team_limit_min: i32,
    /// Exclusive upper bound on the team-shared trigger counter (0 = unlimited).
    #[serde(default)]
    pub team_limit: i32,
    /// When true, this listener fires at most once per distinct victim (`ctx.target`) across the entire team.
    #[serde(default)]
    pub team_once_per_target: bool,
    /// Optional unit-type key that must be alive on the holder's team for this trigger to fire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_living_unit_type: Option<String>,
    /// Optional unit-type key that must be within `adjacentRange` hexes (default 1) of the holder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_adjacent_unit_type: Option<String>,
    #[serde(default)]
    pub adjacent_range: i32,
    /// Optional hex-overlay tag required at the holder's combat-start position (e.g. `spotlight_hex`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_on_hex_tag: Option<String>,
}

/// Who an effect applies to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectTarget {
    #[default]
    HOLDER,
    TARGET,
    NEAREST_ENEMY,
    LOWEST_ALLY,
    /// All enemies within `EffectSpec.aura_range` hexes of the holder.
    ENEMIES_IN_AURA,
    /// Nearest enemy within `EffectSpec.aura_range` hexes of the holder.
    NEAREST_ENEMY_IN_AURA,
    /// All living allies (excluding holder) within `EffectSpec.aura_range` hexes of the holder.
    ALLIES_IN_AURA,
    /// Up to `maxTargets` nearest living enemies to the holder (board-wide).
    N_NEAREST_ENEMIES,
    /// Up to `maxTargets` nearest living allies to the holder (board-wide).
    N_NEAREST_ALLIES,
    /// Living enemies in a cone of `coneAngleDeg` and `auraRange` aimed toward `ctx.target`.
    ENEMIES_IN_CONE,
    /// All living enemies on the board.
    ALL_ENEMIES,
    /// Living enemies in a forward line from holder toward `ctx.target` (or opposite team edge) up to `auraRange`.
    ENEMIES_IN_LINE,
}

/// A single effect application (see `CombatEngine` item-effect dispatch).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EffectSpec {
    pub kind: EffectKind,
    pub target: EffectTarget,
    /// Stat for GAIN_STAT / GAIN_RANDOM_STAT.
    pub stat: Option<StatType>,
    /// Flat amount (damage/health/mana/shield/stat value).
    pub value: f64,
    /// Optional explicit per-star values (`[1*, 2*, 3*, ...]`); overrides `value` when non-empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values_by_star: Vec<f64>,
    /// Caster-stat scaling contributions evaluated using the holder's star level & live stats.
    #[serde(default)]
    pub attack_damage_base: ScalingValue,
    #[serde(default)]
    pub spell_power_base: ScalingValue,
    #[serde(default)]
    pub max_health_ratio: ScalingValue,
    #[serde(default)]
    pub defense_ratio: ScalingValue,
    #[serde(default)]
    pub resistance_ratio: ScalingValue,
    /// Number of times to apply a DAMAGE_TARGET effect per trigger (<= 1 = once).
    #[serde(default)]
    pub repeat_count: i32,
    /// Fraction of max HP (or current HP with `use_current_hp`, missing HP
    /// with `use_missing_hp`) added to the amount.
    pub value_pct: f64,
    /// Optional explicit per-star `value_pct` table (`[1*, 2*, 3*, ...]`); overrides `value_pct` when non-empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub value_pct_by_star: Vec<f64>,
    /// Multiply computed value by the enclosing listener's accumulated trigger count (for `onExpiryEffects`).
    #[serde(default)]
    pub scale_by_triggers: bool,
    /// Multiply computed value by the holder's current stack count of a named buff/stack key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_by_stack_key: Option<String>,
    /// For `APPLY_STATUS` with `status: "mark"`: transfer stacks on death and/or explode on death.
    #[serde(default)]
    pub transfer_on_death: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_death_explode_effects: Vec<EffectSpec>,
    /// Optional `sourceStat` for `EffectKind::CONVERT_STAT` (e.g. `ATTACK_SPEED` -> `AD`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_stat: Option<StatType>,
    /// GAIN_STAT stack cap (0 = uncapped).
    pub max_stacks: i32,
    /// Buff/status duration in seconds (0 = permanent for buffs).
    pub duration_secs: f64,
    pub is_multiplicative: bool,
    /// APPLY_STATUS kind string: "burn" (DoT), "stun", "wound", or "mark".
    pub status: Option<String>,
    /// Optional named key for `APPLY_STATUS` with `status: "mark"`.
    pub status_key: Option<String>,
    /// DAMAGE_TARGET amount scales with the victim's current HP.
    pub use_current_hp: bool,
    /// HEAL_SELF amount scales with missing HP.
    pub use_missing_hp: bool,
    /// DAMAGE_TARGET amount = `value` × triggering damage taken (or dealt on `DEAL_DAMAGE`).
    #[serde(alias = "useDamageDealt")]
    pub use_damage_taken: bool,
    /// DAMAGE_TARGET amount = `value` × mana spent by the triggering caster.
    pub use_mana_spent: bool,
    /// DAMAGE_TARGET damage type (defaults to MAGICAL if omitted).
    pub damage_type: Option<DamageType>,
    /// Radius in hexes for `ENEMIES_IN_AURA` / `NEAREST_ENEMY_IN_AURA`.
    pub aura_range: f64,
    /// GAIN_STAT value is a fraction of the target's current stat value
    /// (e.g. -0.30 = 30% shred/sunder of current Defense/Resistance).
    pub pct_of_stat: bool,
    /// If non-empty, the resolved target must have at least one of these
    /// roles (matched case-insensitively against unit registry roles).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<String>,
    /// If non-empty, the resolved target must have none of these roles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_roles: Vec<String>,
    /// Extra effects applied once when this GAIN_STAT effect first
    /// reaches `max_stacks` (e.g. Bulwark Valor full-stack bonus).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub full_stack_effects: Vec<EffectSpec>,
    /// Shared stack-group key: different triggers (e.g. attacking and
    /// taking damage) using the same key accumulate the same stacks.
    pub stack_key: Option<String>,
    /// SHIELD_SELF decays linearly from full to 0 over its duration.
    pub decay: bool,
    /// Extra unified buff/debuff tags attached to status effects from this
    /// effect (merged with its automatic kind/source tags).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<StatusTag>,
    // Wave 4 passive targeting / form / summon fields
    #[serde(default)]
    pub max_targets: i32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub max_targets_by_star: Vec<i32>,
    #[serde(default)]
    pub exclude_primary: bool,
    #[serde(default)]
    pub include_caster: bool,
    #[serde(default)]
    pub cone_angle_deg: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub duration_by_star: Vec<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summon_unit_type: Option<String>,
    #[serde(default)]
    pub summon_count: ScalingValue,
    #[serde(default)]
    pub summon_copy_combined_items: bool,
    /// Optional trait key whose total star level scales a summoned unit's HP/AD/SP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summon_scale_by_trait_stars: Option<String>,
    #[serde(default)]
    pub summon_duration_secs: f64,
    #[serde(default)]
    pub summon_max_attacks: i32,
    #[serde(default)]
    pub summon_inherit_owner_stats: bool,
    #[serde(default)]
    pub summon_ad_scale: ScalingValue,
    #[serde(default)]
    pub summon_sp_scale: ScalingValue,
    #[serde(default)]
    pub summon_hp_scale: ScalingValue,
    #[serde(default)]
    pub summon_near_target: bool,
    // Wave 5 meta bridge fields
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_key: Option<String>,
    #[serde(default)]
    pub meta_amount: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meta_amount_by_star: Vec<f64>,
    #[serde(default)]
    pub meta_amount_random_max: i32,
    #[serde(default)]
    pub meta_per_gold_step: i32,
    #[serde(default)]
    pub meta_max_gold_steps: i32,
    #[serde(default)]
    pub meta_require_rerolled: bool,
    #[serde(default)]
    pub meta_require_pvp: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_target_unit_type: Option<String>,
    #[serde(default)]
    pub meta_interval_rounds: i32,
    #[serde(default)]
    pub meta_threshold_value: f64,
    #[serde(default)]
    pub meta_threshold_step: f64,
    #[serde(default)]
    pub meta_threshold_consume: bool,
    #[serde(default)]
    pub meta_on_threshold_gold: i32,
    #[serde(default)]
    pub meta_on_threshold_component: i32,
    #[serde(default)]
    pub meta_on_threshold_emblem: i32,
    #[serde(default)]
    pub scale_by_player_level: bool,
    #[serde(default)]
    pub scale_by_active_traits: bool,
    #[serde(default)]
    pub value_at_zero_hp: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_on_threshold_form: Option<String>,
    /// Optional probability (0.0..=1.0; `0.0` = always) for `EMIT_META` to fire using combat RNG.
    #[serde(default)]
    pub meta_chance: f64,
    /// For `EMIT_META` `spawn_bench_unit`: when true, spawns `ctx.target`'s `UnitType` (if not a summon).
    #[serde(default)]
    pub meta_from_target: bool,
    /// For `EMIT_META` `player_counter`: optional trait key whose random unit is spawned on bench each threshold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_on_threshold_trait_copy: Option<String>,
    /// For `SHIELD_SELF`: scale `valuePct` by the target's `healing_and_shielding_received` instead of max HP.
    #[serde(default)]
    pub use_heal_shield_received: bool,
    /// For `LINK_ALLY`: unit-type key of the strongest ally to link with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_target_unit_type: Option<String>,
    /// For `LINK_ALLY`: fraction of incoming non-redirected damage diverted to the linked partner.
    #[serde(default)]
    pub link_redirect_pct: f64,
    /// For `LINK_ALLY`: fraction of actual damage dealt by holder that heals the linked partner.
    #[serde(default)]
    pub link_heal_partner_pct: f64,
    /// For `HEAL_LOWEST_ALLY_PCT_DAMAGE`: optional unit-type filter (e.g. heal a specific summon).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heal_unit_type: Option<String>,
    /// Optional mark key required on each resolved target before applying this effect (e.g. `captivated`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_target_mark: Option<String>,
    /// For `APPLY_STATUS` (`mark`): fractional reduction to outgoing damage dealt by the marked unit.
    #[serde(default)]
    pub mark_damage_dealt_reduction: f64,
    /// For `ASCEND_STAR`: temporary combat star level to promote to (default 4).
    #[serde(default)]
    pub ascend_level: i32,
    /// When true, prevents `ScalingValue` magnitude fields from extrapolating beyond their authored star table.
    #[serde(default)]
    pub no_star_extrapolate: bool,
    /// For `EMIT_META` `player_counter`: multiply `metaAmount` by `ctx.damage`.
    #[serde(default)]
    pub meta_scale_by_damage: bool,
    /// For `GAIN_STAT`: multiply granted stat value by the holder's active player counter with this key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_by_player_counter: Option<String>,
    /// For `HEAL_SELF` / `DAMAGE_TARGET`: multiply base amount by the count of living 3★+ allies with this trait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_by_three_star_trait: Option<String>,
    /// For `DAMAGE_TARGET`: read and consume accumulated team damage dealt by this trait since the last reset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_trait_damage_dealt: Option<String>,
    /// For `DAMAGE_TARGET` with `useTraitDamageDealt`: reset the accumulated trait damage counter after firing.
    #[serde(default)]
    pub reset_trait_damage_dealt: bool,
    /// For `GAIN_STAT`: multiply `value` by `floor(team_mark_secs[key] / markSecsStep)` (e.g. +1% per 6s enemy captivated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_by_mark_secs: Option<String>,
    #[serde(default)]
    pub mark_secs_step: f64,
    /// Destination strategy for `REPOSITION_NEARBY` / `DASH_TO_TARGET`.
    #[serde(default)]
    pub dash_mode: crate::params::DashMode,
    /// Fixed number of steps for dashes (`0` defaults to `1`).
    #[serde(default = "default_dash_steps")]
    pub dash_steps: i32,
    /// Optional number of closest enemies used for the centroid when dashing away from enemies (`None` = all enemies).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dash_closest_enemies: Option<usize>,
}

fn default_dash_steps() -> i32 {
    1
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectKind {
    #[default]
    GAIN_STAT,
    GAIN_RANDOM_STAT,
    HEAL_SELF,
    SHIELD_SELF,
    DAMAGE_TARGET,
    APPLY_STATUS,
    CLEANSE,
    REVIVE,
    GAIN_MANA,
    ENABLE_SPELL_CRIT,
    CC_IMMUNE,
    EQUIP_RANDOM_ITEMS,
    GAIN_STAT_PER_ENEMY,
    HEAL_LOWEST_ALLY_PCT_DAMAGE,
    UNTARGETABLE,
    INVULNERABLE,
    GAIN_STAT_PER_TARGETING_ENEMY,
    /// Reposition holder to an adjacent empty hex (short dash/tumble).
    REPOSITION_NEARBY,
    /// Dash holder to an empty hex adjacent to `ctx.target`.
    DASH_TO_TARGET,
    /// Convert bonus `sourceStat` into `stat` using `value` as the ratio (locks `ATTACK_SPEED` when converting from it).
    CONVERT_STAT,
    /// Switch the holder into a configured combat form (`formKey`; empty / `"base"` reverts to base form).
    SWITCH_FORM,
    /// Summon temporary combat unit(s) near the holder or target.
    SUMMON_UNIT,
    /// Emit a combat-to-match meta event (gold, player HP, XP, component, or persistent unit stack).
    EMIT_META,
    /// Steal `value` (or `value * target_stat` if `pctOfStat`) of `stat` from each target and grant to holder.
    STEAL_STAT,
    /// Soul-link holder to the strongest ally matching `linkTargetUnitType` (redirect damage + heal partner).
    LINK_ALLY,
    /// Immediately execute the target unit (lethal true damage, ignoring redirect).
    EXECUTE_TARGET,
    /// Temporarily promote the target unit to `ascendLevel` stars for the rest of combat (reverted in `round_reset`).
    ASCEND_STAR,
}

/// One configurable item special effect: a cause plus what happens.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ItemSpecialEffect {
    pub cause: CauseSpec,
    pub effects: Vec<EffectSpec>,
    /// Default duration (seconds) for this special's effects, independent
    /// of the effect kind and configurable per special. An effect's own
    /// `duration_secs` overrides this when non-zero.
    pub duration_secs: f64,
    /// Minimum seconds between firings (0 = no cooldown).
    pub cooldown_secs: f64,
    /// Fire at most once per combat.
    pub once_per_combat: bool,
    /// Fire at most once per distinct target unit (`ctx.target`) per combat.
    pub once_per_target: bool,
    /// Expire the enclosing listener automatically after firing this many times (0 = unlimited).
    pub max_triggers: i32,
    /// For `BASIC_ATTACK` listeners: suppress the normal basic-attack damage roll and replace it with `effects`.
    pub replace_basic_attack: bool,
    /// If true, scoring a kill while this listener is active refunds 1 trigger charge.
    pub refill_on_kill: bool,
    /// Optional additive stat bonus granted while this listener is active (expires automatically with the listener).
    pub bonus_stat: Option<StatType>,
    pub bonus_stat_value: f64,
    #[serde(default)]
    pub bonus_stat_spell_power_base: ScalingValue,
    /// Effects fired automatically when a finite-duration listener expires (trigger count available via `scaleByTriggers`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_expiry_effects: Vec<EffectSpec>,
}

impl ItemSpecialEffect {
    /// Resolve an effect with this special's default duration applied
    /// when the effect does not specify its own.
    pub fn resolve_effect(&self, spec: &EffectSpec) -> EffectSpec {
        let mut out = spec.clone();
        if out.duration_secs <= 0.0 && self.duration_secs > 0.0 {
            out.duration_secs = self.duration_secs;
        }
        for sub in &mut out.full_stack_effects {
            if sub.duration_secs <= 0.0 && out.duration_secs > 0.0 {
                sub.duration_secs = out.duration_secs;
            }
        }
        out
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemDefinition {
    #[serde(default)]
    pub item_type: ItemType,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_symbol")]
    pub symbol: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub bonuses: Vec<ItemStatBonus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditional_bonuses: Vec<ConditionalItemBonus>,
    #[serde(default)]
    pub is_combined: bool,
    /// Recipe pair of component item types (config-defined; empty for
    /// component items).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recipe: Vec<ItemType>,
    /// Deterministic ordering hint for shop/carousel/basic lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<i32>,
    /// Icon glyph kind for component items (`SWORD`, `BOW`, `VEST`, ...).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub glyph: String,
    /// Configurable special effects (cause/effect), may be empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub special_effects: Vec<ItemSpecialEffect>,
    /// Non-craftable special item (e.g. trait emblem); excluded from `ComponentBag` and recipes.
    #[serde(default)]
    pub is_special: bool,
    /// Trait granted to the equipped unit (for emblems).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grants_trait: Option<crate::traits::TraitType>,
    /// Applied immediately via `EQUIP_ITEM` without consuming an equipment slot.
    #[serde(default)]
    pub is_consumable: bool,
    /// When true, the consumable stays in `item_inventory` after use (reusable selector or flag toggle).
    #[serde(default)]
    pub consume_keep_in_inventory: bool,
    /// Optional trait required on the target unit to apply this consumable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consume_require_trait: Option<String>,
    /// Optional persistent tag that must NOT already be on the target unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consume_forbid_tag: Option<String>,
    /// Optional persistent tag added to the target unit's `persistent_tags`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consume_grant_tag: Option<String>,
    /// Optional player flag toggled in `Player.flags` when used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consume_toggle_flag: Option<String>,
    /// Exclusive selector group: each `Item` instance moves `consume_grant_tag` off its previous `selected_unit_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector_group: Option<String>,
    /// Cause/effect listeners installed in combat on any unit carrying `consume_grant_tag`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub consume_grant_effects: Vec<ItemSpecialEffect>,
    /// Bonus player max level granted while this item is equipped (e.g. `1` for Level 11).
    #[serde(default)]
    pub grants_max_level: i32,
    /// Optional shop-item offer rarity tier (mixed into `shop_units` via weighted roll).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shop_rarity: Option<crate::types::UnitRarity>,
    /// Gold cost when purchased from a shop slot.
    #[serde(default)]
    pub shop_cost: i32,
    /// Configurable weight dial within `shop_rarity` (competes against remaining unit copies in that rarity).
    #[serde(default)]
    pub shop_weight: f64,
    /// Optional trait key that must be fielded for this item to appear in the player's shop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shop_require_trait: Option<String>,
    /// When true, each player can purchase this shop item at most once per match.
    #[serde(default)]
    pub shop_unique: bool,
    /// Optional `Player.trait_counters` key incremented by `+1` when bought from the shop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shop_counter_key: Option<String>,
    /// When true (default), buying this item from the shop places it in `item_inventory`.
    #[serde(default = "default_true_item")]
    pub shop_keep_in_inventory: bool,
    /// Whether this component enters per-player `ComponentBag` draws and carousel refills.
    #[serde(default = "default_true_item")]
    pub in_component_bag: bool,
    /// When true, a single unit cannot equip more than one copy of this item.
    #[serde(default)]
    pub unique: bool,
    /// Bonus maximum team size (`effective_max_units_on_board`) granted by owning this item.
    #[serde(default)]
    pub team_size_bonus: i32,
    /// When true, `team_size_bonus` counts even while the item sits unequipped in `item_inventory`.
    #[serde(default)]
    pub team_size_applies_in_inventory: bool,
}

fn default_true_item() -> bool {
    true
}

fn default_symbol() -> String {
    "?".to_string()
}

#[derive(Debug)]
pub struct Item {
    pub id: i32,
    pub item_type: ItemType,
    /// For reusable selector items: the ID of the unit currently selected by this instance.
    pub selected_unit_id: Option<i32>,
    /// For trait-bound selector items: `(trait_type, required_count)` that owns this token.
    pub bound_trait: Option<(crate::traits::TraitType, i32)>,
}

static ITEM_COUNTER: AtomicI32 = AtomicI32::new(0);

impl Item {
    pub fn new(item_type: ItemType) -> Self {
        Self {
            id: ITEM_COUNTER.fetch_add(1, Ordering::Relaxed),
            item_type,
            selected_unit_id: None,
            bound_trait: None,
        }
    }

    pub fn clone_item(&self) -> Self {
        let mut c = Self::new(self.item_type);
        c.selected_unit_id = self.selected_unit_id;
        c.bound_trait = self.bound_trait;
        c
    }

    /// Borrow the configured definition for this item (params first, then the
    /// embedded registry fallback) without cloning it.
    pub fn definition_ref<'a>(&self, gp: Option<&'a crate::params::GameParams>) -> Option<&'a ItemDefinition> {
        if let Some(gp) = gp {
            if let Some(d) = gp.item_definitions.get(&self.item_type) {
                return Some(d);
            }
        }
        registry_definitions().get(&self.item_type)
    }

    pub fn get_definition(&self, gp: Option<&crate::params::GameParams>) -> ItemDefinition {
        if let Some(d) = self.definition_ref(gp) {
            return d.clone();
        }
        ItemDefinition {
            item_type: self.item_type,
            name: String::new(),
            symbol: "?".into(),
            description: String::new(),
            bonuses: vec![],
            conditional_bonuses: vec![],
            is_combined: false,
            recipe: vec![],
            order: None,
            glyph: String::new(),
            special_effects: vec![],
            is_special: false,
            grants_trait: None,
            is_consumable: false,
            consume_keep_in_inventory: false,
            consume_require_trait: None,
            consume_forbid_tag: None,
            consume_grant_tag: None,
            consume_toggle_flag: None,
            selector_group: None,
            consume_grant_effects: vec![],
            grants_max_level: 0,
            shop_rarity: None,
            shop_cost: 0,
            shop_weight: 0.0,
            shop_require_trait: None,
            shop_unique: false,
            shop_counter_key: None,
            shop_keep_in_inventory: true,
            in_component_bag: true,
            unique: false,
            team_size_bonus: 0,
            team_size_applies_in_inventory: false,
        }
    }
}

/// Component item types from the default config, in configured order.
pub fn basic_item_types() -> Vec<ItemType> {
    crate::params::default_params().basic_item_types()
}

/// Recipe lookup against the default config.
pub fn get_recipe(a: ItemType, b: ItemType) -> Option<ItemType> {
    crate::params::default_params().get_recipe(a, b)
}

fn fmt_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn stat_label(s: StatType) -> &'static str {
    match s {
        StatType::AD => "AD",
        StatType::DEFENSE => "Defense",
        StatType::RESISTANCE => "Resistance",
        StatType::ATTACK_SPEED => "Attack Speed",
        StatType::SPELL_POWER => "SP",
        StatType::HEALTH => "Health",
        StatType::MANA_REGEN => "Mana Regen",
        StatType::LIFE_STEAL => "Life Steal",
        StatType::CRIT_RATE => "Crit Chance",
        StatType::CRIT_DMG => "Crit Damage",
        StatType::DAMAGE_REDUCTION => "Damage Reduction",
        StatType::DAMAGE_AMP => "Damage Amp",
        StatType::MANA_AMP => "Mana Gain",
        StatType::HEAL_AMP => "Healing and Shielding",
        StatType::WOUND => "Wound",
        StatType::ATTACK_DAMAGE_REDUCTION => "Damage Reduction (attacks)",
        StatType::DAMAGE_AMP_VS_TANK => "Damage Amp vs Tanks",
        StatType::FLAT_DAMAGE_REDUCTION => "Flat Damage Reduction",
        StatType::ATTACK_RANGE => "Attack Range",
        StatType::MOVE_SPEED => "Move Speed",
        StatType::MAX_MANA_PCT => "Max Mana",
        StatType::ABILITY_DAMAGE_REDUCTION => "Ability Damage Reduction",
        StatType::DAMAGE_DEALT_REDUCTION => "Damage Dealt Reduction",
        StatType::ECHO_SPELL_SCALE => "Spell Echo Effectiveness",
    }
}

fn target_suffix(spec: &EffectSpec) -> String {
    match spec.target {
        EffectTarget::HOLDER => String::new(),
        EffectTarget::TARGET => " to target".to_string(),
        EffectTarget::NEAREST_ENEMY => " to nearest enemy".to_string(),
        EffectTarget::LOWEST_ALLY => " to lowest ally".to_string(),
        EffectTarget::ENEMIES_IN_AURA => {
            format!(" to enemies within {} hexes", fmt_num(spec.aura_range))
        }
        EffectTarget::NEAREST_ENEMY_IN_AURA => {
            format!(" to an enemy within {} hexes", fmt_num(spec.aura_range))
        }
        EffectTarget::ALLIES_IN_AURA => {
            format!(" to allies within {} hexes", fmt_num(spec.aura_range))
        }
        EffectTarget::N_NEAREST_ENEMIES => {
            format!(" to {} nearest enemies", spec.max_targets.max(1))
        }
        EffectTarget::N_NEAREST_ALLIES => {
            format!(" to {} nearest allies", spec.max_targets.max(1))
        }
        EffectTarget::ENEMIES_IN_CONE => " to enemies in a cone".to_string(),
        EffectTarget::ALL_ENEMIES => " to all enemies".to_string(),
        EffectTarget::ENEMIES_IN_LINE => " to enemies in a line".to_string(),
    }
}

fn target_noun(spec: &EffectSpec) -> String {
    match spec.target {
        EffectTarget::HOLDER => "the holder".to_string(),
        EffectTarget::TARGET => "the target".to_string(),
        EffectTarget::NEAREST_ENEMY => "the nearest enemy".to_string(),
        EffectTarget::LOWEST_ALLY => "the lowest ally".to_string(),
        EffectTarget::ENEMIES_IN_AURA => {
            format!("enemies within {} hexes", fmt_num(spec.aura_range))
        }
        EffectTarget::NEAREST_ENEMY_IN_AURA => {
            format!("an enemy within {} hexes", fmt_num(spec.aura_range))
        }
        EffectTarget::ALLIES_IN_AURA => {
            format!("allies within {} hexes", fmt_num(spec.aura_range))
        }
        EffectTarget::N_NEAREST_ENEMIES => {
            format!("the {} nearest enemies", spec.max_targets.max(1))
        }
        EffectTarget::N_NEAREST_ALLIES => {
            format!("the {} nearest allies", spec.max_targets.max(1))
        }
        EffectTarget::ENEMIES_IN_CONE => "enemies in a cone".to_string(),
        EffectTarget::ALL_ENEMIES => "all enemies".to_string(),
        EffectTarget::ENEMIES_IN_LINE => "enemies in a line".to_string(),
    }
}

fn fmt_stat_change(stat: StatType, value: f64, is_multiplicative: bool, _is_effect: bool) -> (String, bool) {
    let label = stat_label(stat);
    let point_stat = matches!(stat, StatType::AD | StatType::SPELL_POWER);
    let pct_stat = matches!(
        stat,
        StatType::LIFE_STEAL
            | StatType::DAMAGE_REDUCTION
            | StatType::DAMAGE_AMP
            | StatType::MANA_AMP
            | StatType::HEAL_AMP
            | StatType::WOUND
            | StatType::CRIT_RATE
            | StatType::DAMAGE_AMP_VS_TANK
            | StatType::ATTACK_DAMAGE_REDUCTION
            | StatType::ATTACK_SPEED
    );
    let verb = if value >= 0.0 { "+" } else { "-" };
    if point_stat {
        // AD/SP are already on a 100-point scale; display without `%`.
        (format!("{verb}{} {label}", fmt_num(value.abs())), false)
    } else if is_multiplicative || pct_stat {
        (format!("{verb}{}% {label}", fmt_num(value.abs() * 100.0)), true)
    } else {
        (format!("{verb}{} {label}", fmt_num(value.abs())), false)
    }
}

fn describe_conditional_bonus(cb: &ConditionalItemBonus) -> String {
    let (txt, _) = fmt_stat_change(cb.stat, cb.value, cb.is_multiplicative, false);
    let cond = match (&cb.above, &cb.below) {
        (Some(a), _) => format!(
            "While above {}% {}: ",
            fmt_num(a.pct * 100.0),
            stat_label(a.stat)
        ),
        (_, Some(b)) => format!(
            "While below {}% {}: ",
            fmt_num(b.pct * 100.0),
            stat_label(b.stat)
        ),
        _ => String::new(),
    };
    format!("{cond}{txt}")
}

fn ordinal(n: i32) -> String {
    let suffix = match n % 100 {
        11 | 12 | 13 => "th",
        _ => match n % 10 {
            1 => "st",
            2 => "nd",
            3 => "rd",
            _ => "th",
        },
    };
    format!("{n}{suffix}")
}

fn describe_effect(spec: &EffectSpec, cause_kind: CauseKind) -> String {
    let tgt = target_suffix(spec);
    match spec.kind {
        EffectKind::GAIN_STAT_PER_ENEMY => {
            let Some(stat) = spec.stat else { return String::new() };
            format!("gain +{} {} per enemy{}", fmt_num(spec.value), stat_label(stat), tgt)
        }
        EffectKind::GAIN_STAT_PER_TARGETING_ENEMY => {
            let Some(stat) = spec.stat else { return String::new() };
            format!("gain +{} {} for each enemy targeting the holder", fmt_num(spec.value), stat_label(stat))
        }
        EffectKind::GAIN_STAT => {
            let Some(stat) = spec.stat else { return String::new() };
            let label = stat_label(stat);
            if spec.pct_of_stat {
                return format!("apply -{}% {label}{tgt}", fmt_num(-spec.value * 100.0));
            }
            if stat == StatType::HEALTH && spec.value_pct > 0.0 {
                return format!("gain +{}% max Health{tgt}", fmt_num(spec.value_pct * 100.0));
            }
            // AD/SP use 100-scale numeric values without `%`.
            let point_stat = matches!(stat, StatType::AD | StatType::SPELL_POWER);
            let pct_stat = matches!(
                stat,
                StatType::LIFE_STEAL
                    | StatType::DAMAGE_REDUCTION
                    | StatType::DAMAGE_AMP
                    | StatType::MANA_AMP
                    | StatType::HEAL_AMP
                    | StatType::WOUND
                    | StatType::CRIT_RATE
                    | StatType::DAMAGE_AMP_VS_TANK
                    | StatType::ATTACK_DAMAGE_REDUCTION
                    | StatType::ATTACK_SPEED
            );
            let as_pct = !point_stat && (spec.is_multiplicative || pct_stat);
            let mut s = if spec.value >= 0.0 {
                if point_stat {
                    format!("gain +{} {label}", fmt_num(spec.value))
                } else if as_pct {
                    format!("gain +{}% {label}", fmt_num(spec.value * 100.0))
                } else {
                    format!("gain +{} {label}", fmt_num(spec.value))
                }
            } else if as_pct {
                format!("apply -{}% {label}", fmt_num(-spec.value * 100.0))
            } else {
                format!("apply -{} {label}", fmt_num(-spec.value))
            };
            s.push_str(&tgt);
            if spec.max_stacks > 1 {
                s.push_str(&format!(" (max {} stacks)", spec.max_stacks));
            }
            if spec.duration_secs > 0.0 {
                s.push_str(&format!(" for {}s", fmt_num(spec.duration_secs)));
            }
            if !spec.full_stack_effects.is_empty() {
                let subs: Vec<String> = spec
                    .full_stack_effects
                    .iter()
                    .map(|sub| describe_effect(sub, cause_kind))
                    .filter(|x| !x.is_empty())
                    .collect();
                s.push_str(&format!("; at full stacks: {}", subs.join("; ")));
            }
            s
        }
        EffectKind::GAIN_RANDOM_STAT => {
            format!("gain +{} random stat (AD/SP/Attack Speed/Crit Chance){tgt}", fmt_num(spec.value))
        }
        EffectKind::HEAL_LOWEST_ALLY_PCT_DAMAGE => {
            format!("heal the lowest ally for {}% of damage dealt", fmt_num(spec.value_pct * 100.0))
        }
        EffectKind::HEAL_SELF => {
            let mut s = if spec.use_missing_hp && spec.value_pct > 0.0 {
                format!("heal {}% of missing HP", fmt_num(spec.value_pct * 100.0))
            } else if spec.value_pct > 0.0 {
                format!("heal {}% of max HP", fmt_num(spec.value_pct * 100.0))
            } else {
                format!("heal {}", fmt_num(spec.value))
            };
            s.push_str(&tgt);
            s
        }
        EffectKind::SHIELD_SELF => {
            let mut s = if spec.value_pct > 0.0 {
                format!("gain a shield of {}% of max HP", fmt_num(spec.value_pct * 100.0))
            } else {
                format!("gain a {} shield", fmt_num(spec.value))
            };
            if spec.duration_secs > 0.0 {
                if spec.decay {
                    s.push_str(&format!(" decaying over {}s", fmt_num(spec.duration_secs)));
                } else {
                    s.push_str(&format!(" for {}s", fmt_num(spec.duration_secs)));
                }
            }
            s.push_str(&tgt);
            s
        }
        EffectKind::DAMAGE_TARGET => {
            let who = match spec.target {
                EffectTarget::NEAREST_ENEMY => "nearest enemy".to_string(),
                EffectTarget::LOWEST_ALLY => "lowest ally".to_string(),
                EffectTarget::ENEMIES_IN_AURA => {
                    format!("enemies within {} hexes", fmt_num(spec.aura_range))
                }
                EffectTarget::NEAREST_ENEMY_IN_AURA => {
                    format!("an enemy within {} hexes", fmt_num(spec.aura_range))
                }
                _ => "target".to_string(),
            };
            if spec.use_mana_spent {
                return format!("deal {}% of mana spent to {who}", fmt_num(spec.value * 100.0));
            }
            if spec.use_damage_taken {
                return if cause_kind == CauseKind::ENEMY_SPELL_CAST {
                    format!("deal {}% of mana spent to {who}", fmt_num(spec.value * 100.0))
                } else if cause_kind == CauseKind::BASIC_ATTACK_HIT {
                    format!("deal bonus damage equal to {}% of damage dealt to {who}", fmt_num(spec.value * 100.0))
                } else {
                    format!("reflect {}% of damage taken to {who}", fmt_num(spec.value * 100.0))
                };
            }
            let mut parts: Vec<String> = Vec::new();
            {
                if spec.value != 0.0 {
                    parts.push(fmt_num(spec.value));
                }
                if spec.value_pct > 0.0 {
                    if spec.use_current_hp {
                        parts.push(format!("{}% of target's current HP", fmt_num(spec.value_pct * 100.0)));
                    } else {
                        parts.push(format!("{}% of target's max HP", fmt_num(spec.value_pct * 100.0)));
                    }
                }
            }
            let who = match spec.target {
                EffectTarget::NEAREST_ENEMY => "nearest enemy".to_string(),
                EffectTarget::LOWEST_ALLY => "lowest ally".to_string(),
                EffectTarget::ENEMIES_IN_AURA => {
                    format!("enemies within {} hexes", fmt_num(spec.aura_range))
                }
                EffectTarget::NEAREST_ENEMY_IN_AURA => {
                    format!("an enemy within {} hexes", fmt_num(spec.aura_range))
                }
                _ => "target".to_string(),
            };
            let damage_kind = match spec.damage_type.unwrap_or(DamageType::MAGICAL) {
                DamageType::PHYSICAL => "physical",
                DamageType::MAGICAL => "magic",
                DamageType::TRUE => "true",
            };
            format!("deal {} {damage_kind} damage to {who}", parts.join(" + "))
        }
        EffectKind::APPLY_STATUS => {
            let who = target_noun(spec);
            match spec.status.as_deref() {
                Some("burn") => format!(
                    "burn {who} for {}% of max HP per second for {}s",
                    fmt_num(spec.value_pct * 100.0),
                    fmt_num(if spec.duration_secs > 0.0 { spec.duration_secs } else { 5.0 })
                ),
                Some("stun") => format!(
                    "stun {who} for {}s",
                    fmt_num(if spec.duration_secs > 0.0 { spec.duration_secs } else { 1.5 })
                ),
                Some("wound") => format!(
                    "wound {who} ({}% healing reduced) for {}s",
                    fmt_num(spec.value_pct * 100.0),
                    fmt_num(if spec.duration_secs > 0.0 { spec.duration_secs } else { 5.0 })
                ),
                _ => String::new(),
            }
        }
        EffectKind::CLEANSE => format!("shed negative effects{tgt}"),
        EffectKind::REVIVE => format!("revive at {}% HP{tgt}", fmt_num(spec.value_pct * 100.0)),
        EffectKind::GAIN_MANA => format!("gain {} mana{tgt}", fmt_num(spec.value)),
        EffectKind::ENABLE_SPELL_CRIT => {
            if spec.value > 0.0 {
                format!(
                    "spells can critically strike (+{}% Crit Damage with another spell-crit source)",
                    fmt_num(spec.value * 100.0)
                )
            } else {
                "spells can critically strike".to_string()
            }
        }
        EffectKind::CC_IMMUNE => {
            let dur = if spec.duration_secs > 0.0 {
                format!(" for {}s", fmt_num(spec.duration_secs))
            } else {
                String::new()
            };
            format!("become unstoppable{dur}{tgt}")
        }
        EffectKind::UNTARGETABLE => {
            let dur = if spec.duration_secs > 0.0 {
                format!(" for {}s", fmt_num(spec.duration_secs))
            } else {
                String::new()
            };
            format!("become untargetable{dur}{tgt}")
        }
        EffectKind::INVULNERABLE => {
            let dur = if spec.duration_secs > 0.0 {
                format!(" for {}s", fmt_num(spec.duration_secs))
            } else {
                String::new()
            };
            format!("become invulnerable{dur}{tgt}")
        }
        EffectKind::EQUIP_RANDOM_ITEMS => format!("equip {} random items", fmt_num(spec.value)),
        EffectKind::REPOSITION_NEARBY => "reposition to an adjacent hex".to_string(),
        EffectKind::DASH_TO_TARGET => "dash to the target".to_string(),
        EffectKind::CONVERT_STAT => "convert bonus stat into another stat".to_string(),
        EffectKind::SWITCH_FORM => format!("transform into {}", spec.form_key.as_deref().unwrap_or("alternate form")),
        EffectKind::SUMMON_UNIT => format!("summon {} {}", (spec.summon_count.at_level(1) as i32).max(1), spec.summon_unit_type.as_deref().unwrap_or("unit")),
        EffectKind::EMIT_META => format!("grant {}", spec.meta_kind.as_deref().unwrap_or("meta reward")),
        EffectKind::STEAL_STAT => "steal stat from target".to_string(),
        EffectKind::LINK_ALLY => format!("link with strongest {}", spec.link_target_unit_type.as_deref().unwrap_or("ally")),
        EffectKind::EXECUTE_TARGET => "execute the target".to_string(),
        EffectKind::ASCEND_STAR => format!("ascend to {}-star", spec.ascend_level.max(4)),
    }
}

/// Human-readable one-line description of a single cause/effect special
/// effect (shared by items, traits, and spell-granted cause effects).
pub fn describe_special_effect(fx: &ItemSpecialEffect) -> String {
    let cause = match fx.cause.kind {
        CauseKind::PASSIVE => "Passive".to_string(),
        CauseKind::EVERY_FRAME => "Each frame".to_string(),
        CauseKind::AURA => "Aura".to_string(),
        CauseKind::COMBAT_START => "At combat start".to_string(),
        CauseKind::BASIC_ATTACK => {
            if fx.cause.count > 1 {
                format!("Every {} basic attack", ordinal(fx.cause.count))
            } else {
                "On basic attack".to_string()
            }
        }
        CauseKind::BASIC_ATTACK_HIT => "On basic attack hit".to_string(),
        CauseKind::BASIC_ATTACK_CRIT => "On basic attack crit".to_string(),
        CauseKind::SPELL_CAST => {
            if fx.cause.count > 1 {
                format!("Every {} spell cast", ordinal(fx.cause.count))
            } else {
                "On spell cast".to_string()
            }
        }
        CauseKind::TAKE_DAMAGE => {
            if let Some(b) = &fx.cause.below {
                format!(
                    "When damaged below {}% {}",
                    fmt_num(b.pct * 100.0),
                    stat_label(b.stat)
                )
            } else {
                "When damaged".to_string()
            }
        }
        CauseKind::DEATH => "On death".to_string(),
        CauseKind::EVERY_N_SECONDS => format!("Every {}s", fmt_num(fx.cause.interval_secs)),
        CauseKind::ENEMY_SPELL_CAST => "When an enemy casts".to_string(),
        CauseKind::STRUCK_BY_ATTACK => "When struck by an attack".to_string(),
        CauseKind::DEAL_DAMAGE => "On dealing damage".to_string(),
        CauseKind::ON_KILL => "On kill".to_string(),
        CauseKind::ALLY_DIED => match &fx.cause.unit_type {
            Some(ut) => format!("When an allied {ut} dies"),
            None => "When an ally dies".to_string(),
        },
        CauseKind::ENEMY_DIED => "When an enemy dies".to_string(),
        CauseKind::ENEMY_BELOW_HP => "When an enemy drops below HP threshold".to_string(),
        CauseKind::AT_SECONDS => format!("At {}s", fmt_num(fx.cause.at_secs)),
        CauseKind::DAMAGE_TAKEN_OR_DEALT => "On taking or dealing damage".to_string(),
        CauseKind::COMBAT_WON => "On winning combat".to_string(),
    };
    let effs: Vec<String> = fx
        .effects
        .iter()
        .map(|e| {
            let resolved = fx.resolve_effect(e);
            let mut s = describe_effect(&resolved, fx.cause.kind);
            if !s.is_empty() && !resolved.roles.is_empty() {
                s.push_str(&format!(" (requires role: {})", resolved.roles.join(" or ")));
            }
            if !s.is_empty() && !resolved.exclude_roles.is_empty() {
                s.push_str(&format!(" (excluding role: {})", resolved.exclude_roles.join(", ")));
            }
            s
        })
        .filter(|s| !s.is_empty())
        .collect();
    let mut s = format!("{cause}: {}", effs.join("; "));
    if fx.once_per_combat {
        s.push_str(" (once per combat)");
    }
    if fx.cooldown_secs > 0.0 {
        s.push_str(&format!(" ({}s cooldown)", fmt_num(fx.cooldown_secs)));
    }
    s
}

/// Human-readable one-line descriptions of an item's special effects,
/// for hover tooltips: e.g. "On basic attack: gain +3 Attack (max 15
/// stacks)". Empty when the item has no special effects.
pub fn describe_special_effects(def: &ItemDefinition) -> Vec<String> {
    let mut out: Vec<String> = def
        .conditional_bonuses
        .iter()
        .map(describe_conditional_bonus)
        .collect();
    out.extend(def.special_effects.iter().map(describe_special_effect));
    out
}

/// Validate a shared cause/effect special effect block for any source
/// (item, trait, or spell). `path` is the full config path for error messages.
pub fn validate_special_effect(fx: &ItemSpecialEffect, path: &str) -> Result<(), String> {
    let validate_threshold = |suffix: &str, th: &PercentThreshold| -> Result<(), String> {
        if th.stat != StatType::HEALTH {
            return Err(format!(
                "{path}.{suffix}: only HEALTH thresholds are supported, got {:?}",
                th.stat
            ));
        }
        if !(0.0..=1.0).contains(&th.pct) {
            return Err(format!(
                "{path}.{suffix}: pct must be within 0..=1, got {}",
                th.pct
            ));
        }
        Ok(())
    };
    if let Some(below) = &fx.cause.below {
        validate_threshold("cause.below", below)?;
    }
    for (eff_idx, eff) in fx.effects.iter().enumerate() {
        if eff.aura_range < 0.0 {
            return Err(format!(
                "{path}.effects[{eff_idx}]: auraRange must be >= 0"
            ));
        }
        if matches!(
            eff.target,
            EffectTarget::ENEMIES_IN_AURA | EffectTarget::NEAREST_ENEMY_IN_AURA
        ) && eff.aura_range <= 0.0
        {
            return Err(format!(
                "{path}.effects[{eff_idx}]: auraRange must be > 0 for aura targets"
            ));
        }
        for role in eff.roles.iter().chain(eff.exclude_roles.iter()) {
            if role.trim().is_empty() {
                return Err(format!(
                    "{path}.effects[{eff_idx}]: role names must not be empty"
                ));
            }
        }
    }
    Ok(())
}

fn b(stat: StatType, value: f64) -> ItemStatBonus {
    ItemStatBonus { stat, value, is_multiplicative: false }
}
fn bm(stat: StatType, value: f64) -> ItemStatBonus {
    ItemStatBonus { stat, value, is_multiplicative: true }
}
/// Default item definitions loaded from the embedded config.
pub fn registry_definitions() -> &'static HashMap<ItemType, ItemDefinition> {
    static DEFS: OnceLock<HashMap<ItemType, ItemDefinition>> = OnceLock::new();
    DEFS.get_or_init(|| crate::params::default_params().item_definitions.clone())
}

#[cfg(test)]
mod tests;
