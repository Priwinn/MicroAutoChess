use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use crate::items::{ItemDefinition, ItemSpecialEffect, ItemType};
use crate::roles::RoleDefinition;
use crate::traits::{TraitDefinition, TraitType};
use crate::types::{
    DamageType, StatType, StatusEffectType, StatusTag, UnitRarity, UnitType,
};

/// Base combat simulation rate used by default and as a fallback when no
/// `GameParams` are supplied. Configurable through `engineFps`.
pub const DEFAULT_ENGINE_FPS: f64 = 10.0;

/// Convert a duration/delay in seconds to whole engine frames at `engine_fps`.
/// Positive values round to at least one frame; zero or negative values map
/// to 0 frames.
pub fn seconds_to_frames_at_fps(seconds: f64, engine_fps: f64) -> i32 {
    if !seconds.is_finite()
        || seconds <= 0.0
        || !engine_fps.is_finite()
        || engine_fps <= 0.0
    {
        return 0;
    }
    let frames = (seconds * engine_fps).round();
    if frames.is_finite() && frames >= 1.0 {
        frames.min(i32::MAX as f64) as i32
    } else {
        1
    }
}

/// Convert an authored duration in seconds to frames using the engine
/// convention that non-positive durations mean permanent.
pub fn duration_seconds_to_frames_at_fps(seconds: f64, engine_fps: f64) -> i32 {
    if seconds > 0.0 {
        seconds_to_frames_at_fps(seconds, engine_fps)
    } else {
        crate::status::StatusEffect::PERMANENT_DURATION
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UnitBaseStatsConfig {
    pub health: f64,
    /// Unit base attack damage (star-scaled); AD then modifies this.
    #[serde(rename = "basicAD")]
    pub basic_ad: f64,
    /// AD stat on the 100 scale (100 = 100%), increased by items/buffs.
    pub ad: f64,
    pub spell_power: f64,
    pub defense: f64,
    pub resistance: f64,
    pub range: f64,
    pub crit_rate: f64,
    pub crit_dmg: f64,
    pub max_mana: f64,
    /// Base basic-attack rate in attacks per second (before item/status bonuses).
    #[serde(alias = "attackSpeed")]
    pub base_attack_speed: f64,
    /// Base movement rate in cells per second.
    #[serde(alias = "moveSpeed")]
    pub base_move_speed: f64,
    pub initial_mana: f64,
    pub spell_name: String,
}

impl Default for UnitBaseStatsConfig {
    fn default() -> Self {
        Self {
            health: 0.0,
            basic_ad: 0.0,
            ad: 100.0,
            spell_power: 100.0,
            defense: 0.0,
            resistance: 0.0,
            range: 0.0,
            crit_rate: 0.25,
            crit_dmg: 1.5,
            max_mana: 100.0,
            base_attack_speed: 1.0,
            base_move_speed: 2.5,
            initial_mana: 0.0,
            spell_name: String::new(),
        }
    }
}

fn default_true() -> bool {
    true
}

/// Alternate combat form definition for transforming / multi-form units.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UnitFormConfig {
    pub health_bonus: f64,
    pub ad_bonus: f64,
    pub spell_power_bonus: f64,
    pub attack_speed_bonus: f64,
    pub defense_bonus: f64,
    pub resistance_bonus: f64,
    pub omnivamp_bonus: f64,
    pub damage_reduction_bonus: f64,
    /// Additive change to `base_stats.max_mana` while in this form (e.g. `-45` for mounted form).
    pub max_mana_bonus: f64,
    pub range: Option<f64>,
    pub spell_name: Option<String>,
    pub can_attack: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_passives: Vec<ItemSpecialEffect>,
}

/// One entry of the unified unit registry (`units.<UNIT_TYPE>.yaml`):
/// base stats, traits, shop rarity, display name/symbol, gameplay roles, and
/// optional shop ordering in a single per-unit config file.
/// One declarative unlock predicate on a shoppable unit (`UnitRegistryEntry.unlock_conditions`).
/// A unit with `unlockable: true` unlocks once ALL configured conditions hold for a player.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", rename_all_fields = "camelCase")]
pub enum UnlockCondition {
    MinLevel { level: i32 },
    FieldTraitCount {
        traits: Vec<String>,
        min_count: i32,
        #[serde(default)]
        by_stars: bool,
        #[serde(default)]
        in_combat_only: bool,
    },
    MinNonUniqueTraits {
        count: i32,
        #[serde(default)]
        in_combat_only: bool,
    },
    FieldUnit {
        unit_types: Vec<String>,
        #[serde(default = "default_one")]
        min_star: i32,
        #[serde(default)]
        min_items: i32,
        #[serde(default)]
        in_combat_only: bool,
    },
    FieldUnitWithItems {
        #[serde(default)]
        traits: Vec<String>,
        #[serde(default)]
        roles: Vec<String>,
        #[serde(default)]
        min_items: i32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        require_item_type: Option<String>,
        #[serde(default)]
        in_combat_only: bool,
    },
    MinEndCombatGold { gold: i32 },
    Streak {
        #[serde(default)]
        min_win_streak: i32,
        #[serde(default)]
        min_loss_streak: i32,
        #[serde(default)]
        in_combat_only: bool,
    },
    PlayerCounterAtLeast { key: String, value: f64 },
    NotUnlocked { unit_type: String },
    ExactFrontRowCount {
        #[serde(default = "default_two")]
        rows: i32,
        count: i32,
        #[serde(default)]
        in_combat_only: bool,
    },
    EachCostAdjacentToToken {
        token_unit_type: String,
        #[serde(default = "default_one")]
        min_cost: i32,
        #[serde(default = "default_five")]
        max_cost: i32,
    },
}

fn default_two() -> i32 {
    2
}

fn default_five() -> i32 {
    5
}

/// Movement strategy during combat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MovementMode {
    #[default]
    Standard,
    /// Move in a straight line ghosting through occupied cells, bouncing off board
    /// walls toward the least-hit living enemy, and keep moving even in attack range.
    BounceLine,
}

/// Destination strategy for dashes (`REPOSITION_NEARBY` / `DASH_TO_TARGET`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DashMode {
    #[default]
    Auto,
    FarthestFromEnemies,
    AroundTarget,
    MaximizeTargetsHit,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UnitRegistryEntry {
    /// Display name shown in UIs (falls back to the unit key when empty).
    pub name: String,
    /// Short glyph shown on board/bench tokens (falls back to the unit key).
    pub symbol: String,
    /// Gameplay roles (auto-battler wiki team roles, e.g. TANK, FIGHTER, CARRY,
    /// REAPER) used for primary combat mechanics and item/ability gates.
    pub roles: Vec<String>,
    /// Optional deterministic shop ordering; unordered units sort after
    /// ordered ones by unit key.
    pub shop_order: Option<i32>,
    pub base_stats: UnitBaseStatsConfig,
    pub traits: Vec<TraitType>,
    /// Inherent unit passive cause/effect triggers (installed as permanent
    /// combat-start listeners, e.g. on-attack/periodic unit passives).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub special_effects: Vec<ItemSpecialEffect>,
    /// When false, this unit never issues basic attacks or moves to attack; it
    /// only casts spells and runs periodic/passive listeners (e.g. support casters/placeables).
    #[serde(default = "default_true")]
    pub can_attack: bool,
    /// When true, spawned summons of this unit start permanently untargetable and invulnerable.
    #[serde(default)]
    pub untargetable: bool,
    /// Named alternate combat forms reachable via `SWITCH_FORM`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub forms: BTreeMap<String, UnitFormConfig>,
    /// Optional 1-star shop cost override (e.g. `7` for tier-6 units).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_override: Option<i32>,
    /// Whether this unit requires unlocking before appearing in the shop (when `enforceUnitUnlocks` is true).
    #[serde(default)]
    pub unlockable: bool,
    /// Declarative predicates that must ALL be satisfied to unlock this unit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unlock_conditions: Vec<UnlockCondition>,
    /// Board slots consumed by this unit (default `1`; e.g. `2` for colossus units, `0` for placeable tokens).
    #[serde(default = "default_one")]
    pub board_slots: i32,
    /// When true, this unit is a draggable, non-sellable, untargetable 0-slot board token (excluded from combat victory, traits, and targeting).
    #[serde(default)]
    pub is_placeable_token: bool,
    /// When false, the player cannot drag or swap this unit/token during preparation (e.g. a fixed corner Spotlight Hex).
    #[serde(default = "default_true")]
    pub movable: bool,
    /// When true, at combat start if the player rerolled this round, draw 1 loot card per unit currently in their shop.
    #[serde(default)]
    pub shop_card_draw: bool,
    /// Combat movement mode (default `STANDARD`; `BOUNCE_LINE` moves in straight lines ignoring cell occupancy and bouncing off walls).
    #[serde(default)]
    pub movement_mode: MovementMode,
    pub rarity: Option<UnitRarity>,
}

fn default_one() -> i32 {
    1
}

fn default_max_star_level() -> i32 {
    3
}

fn default_star_health_fallback() -> f64 {
    1.8
}

fn default_star_attack_fallback() -> f64 {
    1.5
}

fn default_star_spell_fallback() -> f64 {
    1.5
}

impl Default for UnitRegistryEntry {
    fn default() -> Self {
        Self {
            name: String::new(),
            symbol: String::new(),
            roles: Vec::new(),
            shop_order: None,
            base_stats: UnitBaseStatsConfig::default(),
            traits: Vec::new(),
            special_effects: Vec::new(),
            can_attack: true,
            untargetable: false,
            forms: BTreeMap::new(),
            cost_override: None,
            unlockable: false,
            unlock_conditions: Vec::new(),
            board_slots: 1,
            is_placeable_token: false,
            movable: true,
            shop_card_draw: false,
            movement_mode: MovementMode::Standard,
            rarity: None,
        }
    }
}

/// How a spell chooses its primary target at cast time (prepare).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpellTargetKind {
    #[default]
    SELF,
    CURRENT_TARGET,
    LOWEST_HEALTH_ENEMY_IN_RANGE,
    FIRST_ENEMY_WITHOUT_EFFECT,
    /// Living enemy that has dealt the most damage during the current combat.
    HIGHEST_DAMAGE_DEALT_ENEMY,
    /// Farthest living enemy within `target.initialRange` hexes of the caster (falls back to farthest on board if none in range).
    FARTHEST_ENEMY_IN_RANGE,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SpellTargetConfig {
    pub kind: SpellTargetKind,
    /// Initial range (hex cells) for in-range target kinds.
    pub initial_range: i32,
    /// Added to the dynamic target range after each cast (reset per round).
    pub range_increase_per_cast: i32,
    /// Restore the caster's previous current target after casting.
    pub restore_target: bool,
    /// For FIRST_ENEMY_WITHOUT_EFFECT: prefer enemies lacking this status effect.
    pub avoid_status_effect: Option<StatusEffectType>,
}

impl Default for SpellTargetConfig {
    fn default() -> Self {
        Self {
            kind: SpellTargetKind::SELF,
            initial_range: 3,
            range_increase_per_cast: 0,
            restore_target: false,
            avoid_status_effect: None,
        }
    }
}

/// Which units an individual spell effect applies to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpellEffectTarget {
    #[default]
    TARGET,
    CASTER,
    ENEMIES_ADJACENT_TO_CASTER,
    ENEMIES_ADJACENT_TO_TARGET,
    ENEMIES_IN_RANGE_OF_CASTER,
    ENEMIES_IN_RANGE_OF_TARGET,
    LOWEST_HEALTH_ALLY_IN_RANGE,
    /// Up to `maxTargets` nearest living enemies to the caster (optional `radius > 0` cap, `excludePrimary`).
    N_NEAREST_ENEMIES,
    /// All living enemies on the board.
    ALL_ENEMIES,
    /// Up to `maxTargets` nearest living allies to the caster (`includeCaster` toggles self).
    N_NEAREST_ALLIES,
    /// Living enemies in a cone of half-angle `coneAngleDeg / 2` and `radius` hexes aimed from caster toward target.
    ENEMIES_IN_CONE,
    /// Living enemies within `lineWidth` of the ray from caster toward target up to `radius` hexes.
    ENEMIES_IN_LINE,
    /// Living enemies in the line from caster that hits the most enemies, sorted by highest current Health (supports `maxTargets` / `skipTargets`).
    ENEMIES_IN_BEST_LINE,
    /// Living enemies on the 4 diagonal arms around the target within `radius` hexes.
    ENEMIES_IN_X_SHAPE,
    /// Living enemy behind the primary target (or any other living enemy) with the fewest equipped items.
    ENEMY_BEHIND_LEAST_ITEMS,
    /// All living enemies currently carrying an active mark with `markKey`.
    ENEMIES_WITH_MARK,
    /// All living allies on the caster's team (includeCaster controls whether self is included; default true if unset via `includeCaster`).
    ALL_ALLIES,
    /// All living enemies on the same horizontal row as the primary target (or caster if no target).
    ENEMIES_IN_ROW,
}

/// Extra hits granted per threshold of a bonus stat (e.g. +1 missile per 35% bonus Attack Speed).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatHitBonus {
    pub stat: StatType,
    pub step: f64,
}

/// Configurable spell effect primitives (no spell names in code).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpellEffectKind {
    #[default]
    DAMAGE,
    SHIELD,
    HEAL,
    STUN,
    STAT_BUFF,
    DOT,
    BLINK_TO_TARGET,
    SET_CASTER_TARGET,
    /// Grant cause/effect trigger listeners (status effects that tick down
    /// like buffs; `durationSecs`/`durationPerLevelSecs` seconds, 0 = permanent).
    GRANT_CAUSE_EFFECTS,
    /// Apply or stack a named mark debuff (`markKey`, `amount` stacks, `maxStacks`, `durationSecs`).
    APPLY_MARK,
    /// Grant flat mana (`amount`, `valuesByStar`) to each resolved target.
    GAIN_MANA,
    /// Reposition caster to an adjacent empty hex.
    REPOSITION_NEARBY,
    /// Push resolved target(s) 1 hex away from caster into an empty cell if available.
    PUSH_TARGET,
    /// Force resolved living enemies to target the caster.
    TAUNT,
    /// Steal `amount` / `valuesByStar` of `stat` from each resolved living target and grant total to caster.
    STEAL_STAT,
    /// Switch the caster into a configured combat form (`formKey`; empty / `"base"` reverts to base form).
    SWITCH_FORM,
    /// Summon temporary combat unit(s) near caster or target.
    SUMMON_UNIT,
    /// Emit a combat-to-match meta event (gold, player HP, XP, component, or persistent unit stack).
    EMIT_META,
}

/// A spell/effect scaling coefficient that can be a single value or a per-star
/// table indexed by the caster's star level (1-based; last entry clamps).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ScalingValue {
    Scalar(f64),
    PerStar(Vec<f64>),
}

impl Default for ScalingValue {
    fn default() -> Self {
        Self::Scalar(0.0)
    }
}

impl ScalingValue {
    pub fn at_level(&self, level: i32) -> f64 {
        match self {
            Self::Scalar(v) => *v,
            Self::PerStar(values) => {
                if values.is_empty() {
                    0.0
                } else {
                    let idx = (level.max(1) - 1) as usize;
                    values[idx.min(values.len() - 1)]
                }
            }
        }
    }

    /// Like `at_level`, but when `level > values.len()` and the table actually
    /// varies across star levels (and `no_extrapolate` is false), extrapolates
    /// by multiplying `last * mult^(level - len)`. `Scalar` and constant
    /// `PerStar` tables (e.g. `[2, 2, 2]`) remain clamped.
    pub fn at_level_with_fallback(&self, level: i32, mult: f64, no_extrapolate: bool) -> f64 {
        match self {
            Self::Scalar(v) => *v,
            Self::PerStar(values) => {
                if values.is_empty() {
                    return 0.0;
                }
                let idx = (level.max(1) - 1) as usize;
                if idx < values.len() {
                    return values[idx];
                }
                let last = *values.last().unwrap();
                if no_extrapolate || mult <= 0.0 || !mult.is_finite() {
                    return last;
                }
                let first = values[0];
                if values.iter().all(|v| (*v - first).abs() < 1e-9) {
                    return last;
                }
                let extra = (idx + 1 - values.len()) as i32;
                last * mult.powi(extra)
            }
        }
    }

    pub fn values(&self) -> Vec<f64> {
        match self {
            Self::Scalar(v) => vec![*v],
            Self::PerStar(vs) => vs.clone(),
        }
    }
}

/// One configurable effect in a spell definition.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SpellEffectConfig {
    pub kind: SpellEffectKind,
    pub target: SpellEffectTarget,
    pub damage_type: Option<DamageType>,
    // DAMAGE
    pub base_damage: f64,
    pub damage_per_level: f64,
    /// Optional explicit per-star base values (level 1, 2, 3, ...). When
    /// non-empty this overrides baseDamage/damagePerLevel (or amount/amountPerLevel,
    /// or damagePerTick/damagePerTickPerLevel depending on effect kind).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub values_by_star: Vec<f64>,
    /// Base-value contributions scaled by caster AD / 100. Each value is on
    /// the same percentage-point scale as AD (e.g. 150 = 150% AD). Scalar or
    /// per-star table.
    pub attack_damage_base: ScalingValue,
    /// Base-value contributions scaled by caster SP / 100 (e.g. 275 = 275% SP).
    /// Scalar or per-star table.
    pub spell_power_base: ScalingValue,
    /// Ratios of caster max HP / Armor / MR.
    pub max_health_ratio: ScalingValue,
    pub defense_ratio: ScalingValue,
    pub resistance_ratio: ScalingValue,
    /// Adjacent enemies of the primary target take damage × this ratio.
    pub splash_ratio: f64,
    /// Chain bounces to nearby enemies after the primary hit (0 = no chain).
    pub chain_bounces: i32,
    pub chain_bounces_per_level: i32,
    pub chain_damage_reduction: f64,
    /// Optional floor for chained bounce damage as a fraction of the initial
    /// hit (0 = no floor; e.g. 0.2 = minimum 20%).
    pub min_damage_ratio: f64,
    /// Whether this effect can critically strike.
    pub can_crit: bool,
    // SHIELD / HEAL / STAT_BUFF
    pub amount: f64,
    pub amount_per_level: f64,
    /// HEAL/SHIELD bonus scaling based on missing Health: amount ×
    /// (1 + missing_health_scale × missing_health_fraction). 0 = none,
    /// 1.0 = up to +100% at zero Health.
    pub missing_health_scale: f64,
    // SHIELD / STUN / STAT_BUFF / DOT / GRANT_CAUSE_EFFECTS (seconds; 0 = permanent)
    pub duration_secs: f64,
    pub duration_per_level_secs: f64,
    // DOT
    pub damage_per_tick: f64,
    pub damage_per_tick_per_level: f64,
    pub tick_interval_secs: f64,
    // STAT_BUFF
    pub stat: Option<StatType>,
    pub stacking: bool,
    pub is_multiplicative: bool,
    // ENEMIES_IN_RANGE_OF_CASTER / ENEMIES_IN_RANGE_OF_TARGET / LOWEST_HEALTH_ALLY_IN_RANGE / N_NEAREST_*
    pub radius: i32,
    /// Max targets for `N_NEAREST_ENEMIES` / `N_NEAREST_ALLIES` / `ENEMIES_IN_BEST_LINE` (0 = unlimited).
    pub max_targets: i32,
    /// Skip the first `skipTargets` entries of a sorted target list (e.g. "all other enemies in best line").
    pub skip_targets: i32,
    /// Full cone angle in degrees for `ENEMIES_IN_CONE` (default 90.0; 180.0 = semicircle).
    pub cone_angle_deg: f64,
    /// Perpendicular half-width for `ENEMIES_IN_LINE` / `ENEMIES_IN_BEST_LINE` (default 0.85).
    pub line_width: f64,
    /// Ignore fraction of target Armor (0..1) on PHYSICAL DAMAGE effects.
    pub armor_pen_pct: f64,
    /// Ignore fraction of target Magic Resist (0..1) on MAGICAL DAMAGE effects.
    pub mr_pen_pct: f64,
    /// Target max Health ratio added to DAMAGE or DOT tick damage (optionally scaled by caster SP/100 if `scaleTargetHpBySp`).
    pub target_max_health_ratio: ScalingValue,
    pub scale_target_hp_by_sp: bool,
    /// Execute living targets whose remaining HP fraction falls at/below `executeThresholdPct + executeThresholdSpScale * SP / 100`.
    pub execute_threshold_pct: ScalingValue,
    pub execute_threshold_sp_scale: ScalingValue,
    /// Cast-sequence gating: if > 0, this effect only runs when `cast_count % everyNthCast == 0`.
    pub every_nth_cast: i32,
    /// If true, this effect is skipped on casts where `cast_count % skipOnNthCast == 0` (for "every Nth cast, do X instead").
    pub skip_on_nth_cast: i32,
    /// Only run on the very first cast of the round (`cast_count == 1`).
    pub only_first_cast: bool,
    /// Only run on casts after the first (`cast_count > 1`).
    pub only_after_first_cast: bool,
    /// Minimum cast count required (`0` = no minimum).
    pub min_cast_count: i32,
    /// Maximum cast count allowed (`0` = no maximum).
    pub max_cast_count: i32,
    /// Cast parity filter: `0` = all, `1` = odd casts (1,3,5...), `2` = even casts (2,4,6...).
    pub cast_parity: i32,
    /// Extra hits added per prior cast (`(cast_count - 1) * bonusHitsPerCast`), capped by `maxHitCount` if > 0.
    pub bonus_hits_per_cast: i32,
    pub max_hit_count: i32,
    /// Fractional damage reduction per hex distance from the target/epicenter (e.g. 0.10 = -10% per hex, floor 10%).
    pub damage_falloff_per_hex: f64,
    /// Allow chain bounces to revisit previously hit enemies (preferring targets other than the immediately preceding one).
    pub chain_allow_repeat: bool,
    /// Prioritize valid chain bounce targets with the fewest combat hits taken from the caster so far.
    #[serde(default)]
    pub chain_prioritize_least_hit: bool,
    /// Continue ricocheting excess overkill damage if a spillover hit also kills its target.
    pub excess_damage_chain: bool,
    /// For `HEAL`: add this fraction of actual damage taken by the caster within the last `recentDamageWindowSecs` seconds.
    pub recent_damage_ratio: f64,
    pub recent_damage_window_secs: f64,
    /// Scale damage from `adaptiveBase` using whichever is higher of caster's AD or SP, matching damage type (PHYSICAL vs MAGICAL).
    pub adaptive_higher_stat: bool,
    pub adaptive_base: ScalingValue,
    /// Prioritize enemies lacking this mark key when picking `N_NEAREST_ENEMIES` or `ENEMIES_IN_BEST_LINE`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefer_without_mark_key: Option<String>,
    /// Bonus damage multiplier (e.g. 0.50 = +50%) against targets carrying this role key (e.g. "tank").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vs_role_amp_role: Option<String>,
    pub vs_role_amp: f64,
    /// Optional longer duration (seconds) when applying a mark/debuff to a lower-star target.
    pub low_star_duration_secs: f64,
    /// For `APPLY_MARK`: if stacks reach this threshold (> 0), consume the mark and execute `onThresholdEffects`.
    pub mark_threshold_stacks: i32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_threshold_effects: Vec<SpellEffectConfig>,
    /// For `APPLY_MARK`: transfer mark stacks to nearest living ally on death, and/or explode on death.
    pub transfer_on_death: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_death_explode_effects: Vec<crate::items::EffectSpec>,
    /// For `N_NEAREST_ENEMIES`: skip the spell's primary selected target.
    pub exclude_primary: bool,
    /// For `N_NEAREST_ALLIES`: include the caster as a candidate ally.
    pub include_caster: bool,
    /// For LOWEST_HEALTH_ALLY_IN_RANGE: only consider allies below max Health.
    pub damaged_only: bool,
    // Multi-hit / distribution / split / lifesteal (DAMAGE)
    /// Number of hits/projectiles per cast (<= 1 = single hit).
    pub hit_count: ScalingValue,
    /// Optional bonus hits per step of a caster bonus stat (e.g. bonus Attack Speed).
    pub hits_per_bonus_stat: Option<StatHitBonus>,
    /// Divide damage equally across resolved targets (e.g. split damage).
    pub split_damage: bool,
    /// Multiplier on the final hit of a multi-hit DAMAGE effect (default 1.0).
    pub final_hit_multiplier: f64,
    /// Spread `hitCount` hits round-robin across resolved living targets instead of hitting each target `hitCount` times.
    pub distribute_across_targets: bool,
    /// Heal the caster for this fraction of total post-mitigation spell damage dealt by this effect.
    pub heal_pct_of_damage: f64,
    // Named mark interactions (APPLY_MARK / DAMAGE)
    /// Named mark key to apply, inspect, or detonate.
    pub mark_key: Option<String>,
    /// Stack cap for `APPLY_MARK` (0 = uncapped).
    pub max_stacks: i32,
    /// If > 0 and `markKey` is set on a DAMAGE effect: if target has the mark,
    /// consume it and multiply hit damage by this value; otherwise apply 1 stack of the mark.
    pub mark_detonate_multiplier: f64,
    /// Bonus damage multiplier per `markStackStep` stacks of `markKey` on the target (e.g. 0.05 per 3 stacks).
    pub damage_amp_per_mark_stacks: f64,
    pub mark_stack_step: i32,
    /// For nested `onKillEffects`: only fire if the lethal hit detonated `markKey`.
    pub require_mark_detonated: bool,
    /// Nested spell effects applied to each hit unit on every hit of a DAMAGE effect.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_hit_effects: Vec<SpellEffectConfig>,
    /// Nested spell effects applied when a DAMAGE hit detonates `markKey`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_detonate_effects: Vec<SpellEffectConfig>,
    /// Nested spell effects applied when a DAMAGE hit kills a target.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_kill_effects: Vec<SpellEffectConfig>,
    /// If > 0 and the primary target dies during this spell cast, recast the spell at this effectiveness scale.
    pub on_kill_recast_scale: f64,
    /// If > 0 and a DAMAGE hit kills a target, split overkill damage among up to this many nearest living enemies.
    pub excess_damage_targets: i32,
    /// GRANT_CAUSE_EFFECTS: cause/effect listener definitions granted to
    /// each resolved target (shared schema with item special effects).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub special_effects: Vec<ItemSpecialEffect>,
    /// Extra tags merged into status effects created by this effect.
    pub tags: Vec<StatusTag>,
    // Form / summon / Wave 4 fields
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_form: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_not_form: Option<String>,
    pub require_summon: bool,
    pub require_not_summon: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form_key: Option<String>,
    /// For `PUSH_TARGET`: pull target 1 hex toward caster instead of pushing away.
    pub pull_toward_caster: bool,
    /// For `STAT_BUFF`: decay linearly from full to 0 over duration.
    pub decay: bool,
    /// Optional shared stack/refresh key for `STAT_BUFF`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack_key: Option<String>,
    /// For multi-hit `DAMAGE`: additive multiplier increase per hit index (e.g. 0.40 = 1.0, 1.4, 1.8, 2.2).
    pub damage_increase_per_hit: f64,
    /// If > 0 and this `DAMAGE` effect resolved `<= refundManaIfHitsLte` targets, grant `refundManaAmount` Mana to caster.
    pub refund_mana_if_hits_lte: i32,
    pub refund_mana_amount: f64,
    // SUMMON_UNIT fields
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summon_unit_type: Option<String>,
    pub summon_count: i32,
    pub summon_duration_secs: f64,
    pub summon_max_attacks: i32,
    pub summon_inherit_owner_stats: bool,
    #[serde(default)]
    pub summon_ad_scale: ScalingValue,
    #[serde(default)]
    pub summon_sp_scale: ScalingValue,
    #[serde(default)]
    pub summon_hp_scale: ScalingValue,
    pub summon_near_target: bool,
    // Wave 5 trait-gating, cycling, persistent stacks & meta bridge
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_trait: Option<String>,
    pub require_trait_tier: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forbid_trait: Option<String>,
    /// Run only when `cast_mod > 0 && (cast_count - 1) % cast_mod == cast_mod_rem`.
    pub cast_mod: i32,
    pub cast_mod_rem: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bonus_hits_per_stack_key: Option<String>,
    pub bonus_hits_stack_step: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage_per_stack_key: Option<String>,
    #[serde(default)]
    pub damage_per_stack_ad_base: ScalingValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_key: Option<String>,
    pub meta_amount: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meta_amount_by_star: Vec<f64>,
    pub meta_amount_random_max: i32,
    pub meta_per_gold_step: i32,
    pub meta_max_gold_steps: i32,
    pub meta_require_rerolled: bool,
    pub meta_require_pvp: bool,
    /// Optional unit-type key override for `unit_stack` meta events (e.g. a contract item's kills feeding another unit's stack).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_target_unit_type: Option<String>,
    /// Optional round-interval gate for `item` meta events (fires when `(round - 1) % n == 0`).
    pub meta_interval_rounds: i32,
    /// Optional persistent tag gates on the caster (`Unit.persistent_tags`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_unit_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forbid_unit_tag: Option<String>,
    /// Optional player flag gates (`Player.flags` copied into `Unit.active_player_flags`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_player_flag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forbid_player_flag: Option<String>,
    /// Only run when the caster's current HP fraction is strictly above this threshold (`0.0` = disabled).
    pub require_hp_above_pct: f64,
    pub meta_threshold_value: f64,
    pub meta_threshold_step: f64,
    pub meta_threshold_consume: bool,
    pub meta_on_threshold_gold: i32,
    pub meta_on_threshold_component: i32,
    pub meta_on_threshold_emblem: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_on_threshold_form: Option<String>,
    /// When true, prevents `ScalingValue` magnitude fields from extrapolating beyond their authored star table.
    #[serde(default)]
    pub no_star_extrapolate: bool,
    /// Destination strategy for `REPOSITION_NEARBY` dashes.
    #[serde(default)]
    pub dash_mode: DashMode,
    /// Fixed number of steps for dashes (default `1`).
    #[serde(default = "default_one")]
    pub dash_steps: i32,
    /// Optional number of closest enemies used for the centroid when dashing away from enemies (`None` = all enemies).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dash_closest_enemies: Option<usize>,
}

impl Default for SpellEffectConfig {
    fn default() -> Self {
        Self {
            kind: SpellEffectKind::DAMAGE,
            target: SpellEffectTarget::TARGET,
            damage_type: None,
            base_damage: 0.0,
            damage_per_level: 0.0,
            values_by_star: Vec::new(),
            attack_damage_base: ScalingValue::default(),
            spell_power_base: ScalingValue::default(),
            max_health_ratio: ScalingValue::default(),
            defense_ratio: ScalingValue::default(),
            resistance_ratio: ScalingValue::default(),
            splash_ratio: 0.0,
            chain_bounces: 0,
            chain_bounces_per_level: 0,
            chain_damage_reduction: 0.0,
            min_damage_ratio: 0.0,
            can_crit: true,
            amount: 0.0,
            amount_per_level: 0.0,
            missing_health_scale: 0.0,
            duration_secs: 0.0,
            duration_per_level_secs: 0.0,
            damage_per_tick: 0.0,
            damage_per_tick_per_level: 0.0,
            tick_interval_secs: 0.5,
            stat: None,
            stacking: false,
            is_multiplicative: false,
            radius: 1,
            max_targets: 0,
            skip_targets: 0,
            cone_angle_deg: 90.0,
            line_width: 0.85,
            armor_pen_pct: 0.0,
            mr_pen_pct: 0.0,
            target_max_health_ratio: ScalingValue::default(),
            scale_target_hp_by_sp: false,
            execute_threshold_pct: ScalingValue::default(),
            execute_threshold_sp_scale: ScalingValue::default(),
            every_nth_cast: 0,
            skip_on_nth_cast: 0,
            only_first_cast: false,
            only_after_first_cast: false,
            min_cast_count: 0,
            max_cast_count: 0,
            cast_parity: 0,
            bonus_hits_per_cast: 0,
            max_hit_count: 0,
            damage_falloff_per_hex: 0.0,
            chain_allow_repeat: false,
            chain_prioritize_least_hit: false,
            excess_damage_chain: false,
            recent_damage_ratio: 0.0,
            recent_damage_window_secs: 0.0,
            adaptive_higher_stat: false,
            adaptive_base: ScalingValue::default(),
            prefer_without_mark_key: None,
            vs_role_amp_role: None,
            vs_role_amp: 0.0,
            low_star_duration_secs: 0.0,
            mark_threshold_stacks: 0,
            on_threshold_effects: Vec::new(),
            transfer_on_death: false,
            on_death_explode_effects: Vec::new(),
            exclude_primary: false,
            include_caster: false,
            damaged_only: false,
            hit_count: ScalingValue::default(),
            hits_per_bonus_stat: None,
            split_damage: false,
            final_hit_multiplier: 1.0,
            distribute_across_targets: false,
            heal_pct_of_damage: 0.0,
            mark_key: None,
            max_stacks: 0,
            mark_detonate_multiplier: 0.0,
            damage_amp_per_mark_stacks: 0.0,
            mark_stack_step: 1,
            require_mark_detonated: false,
            on_hit_effects: Vec::new(),
            on_detonate_effects: Vec::new(),
            on_kill_effects: Vec::new(),
            on_kill_recast_scale: 0.0,
            excess_damage_targets: 0,
            special_effects: Vec::new(),
            tags: Vec::new(),
            require_form: None,
            require_not_form: None,
            require_summon: false,
            require_not_summon: false,
            form_key: None,
            pull_toward_caster: false,
            decay: false,
            stack_key: None,
            damage_increase_per_hit: 0.0,
            refund_mana_if_hits_lte: 0,
            refund_mana_amount: 0.0,
            summon_unit_type: None,
            summon_count: 1,
            summon_duration_secs: 0.0,
            summon_max_attacks: 0,
            summon_inherit_owner_stats: false,
            summon_ad_scale: ScalingValue::default(),
            summon_sp_scale: ScalingValue::default(),
            summon_hp_scale: ScalingValue::default(),
            summon_near_target: false,
            require_trait: None,
            require_trait_tier: 1,
            forbid_trait: None,
            cast_mod: 0,
            cast_mod_rem: 0,
            bonus_hits_per_stack_key: None,
            bonus_hits_stack_step: 1,
            damage_per_stack_key: None,
            damage_per_stack_ad_base: ScalingValue::default(),
            meta_kind: None,
            meta_key: None,
            meta_amount: 0.0,
            meta_amount_by_star: Vec::new(),
            meta_amount_random_max: 0,
            meta_per_gold_step: 0,
            meta_max_gold_steps: 0,
            meta_require_rerolled: false,
            meta_require_pvp: false,
            meta_target_unit_type: None,
            meta_interval_rounds: 0,
            require_unit_tag: None,
            forbid_unit_tag: None,
            require_player_flag: None,
            forbid_player_flag: None,
            require_hp_above_pct: 0.0,
            meta_threshold_value: 0.0,
            meta_threshold_step: 0.0,
            meta_threshold_consume: false,
            meta_on_threshold_gold: 0,
            meta_on_threshold_component: 0,
            meta_on_threshold_emblem: 0,
            meta_on_threshold_form: None,
            no_star_extrapolate: false,
            dash_mode: DashMode::Auto,
            dash_steps: 1,
            dash_closest_enemies: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpellVisualAnchor {
    #[default]
    SOURCE,
    TARGET,
}

/// UI animation hints configured per spell (no spell-name checks in UI).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SpellVisualConfig {
    pub projectile: bool,
    pub show_burst: bool,
    pub burst_anchor: SpellVisualAnchor,
    pub burst_radius: f64,
    pub burst_alpha: f64,
    pub color: [u8; 3],
}

impl Default for SpellVisualConfig {
    fn default() -> Self {
        Self {
            projectile: false,
            show_burst: false,
            burst_anchor: SpellVisualAnchor::SOURCE,
            burst_radius: 1.0,
            burst_alpha: 0.5,
            color: [200, 200, 200],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ManaLockMode {
    #[default]
    Timed,
    WhileSelfShieldHolds,
    EffectDuration,
}

/// Complete config-defined spell: targeting, effects, scaling, description,
/// and visuals. Stored in `spellParams.<SPELL_NAME>.yaml`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SpellDefinition {
    /// Display name; defaults to the registry key when empty.
    pub name: String,
    /// Description template with `{placeholder}` values expanded from the
    /// spell's current (level- and caster-scaled) effect values.
    pub description: String,
    /// Optional passive description template (expanded with the same live
    /// `{placeholder}` engine and rendered above the active description in UI).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub passive_description: String,
    /// Passive cause/effect listeners attached to this spell (installed at
    /// combat start on any unit wielding this spell).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passives: Vec<ItemSpecialEffect>,
    pub spell_delay_secs: f64,
    /// Optional delay from cast start (`ACTION_PLANNED`) until `Spell::execute` fires.
    /// Defaults to `spell_delay_secs` when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cast_impact_secs: Option<f64>,
    /// Optional busy/cannot-attack cast animation window from cast start.
    /// Defaults to effective impact delay when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cast_animation_secs: Option<f64>,
    /// Extra busy + mana-locked time after `cast_animation_secs`.
    #[serde(default)]
    pub channel_secs: f64,
    /// Optional mana-lock duration from cast start.
    /// Defaults to `effective_cast_animation_secs + channel_secs` when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mana_lock_secs: Option<f64>,
    /// Mana-lock behavior for this spell once cast begins.
    #[serde(default)]
    pub mana_lock_mode: ManaLockMode,
    pub range: f64,
    pub ranged: bool,
    /// Extra unified buff/debuff tags applied to this spell's status effects.
    pub tags: Vec<StatusTag>,
    pub target: SpellTargetConfig,
    pub effects: Vec<SpellEffectConfig>,
    pub visual: SpellVisualConfig,
}

impl SpellDefinition {
    pub fn effective_cast_impact_secs(&self) -> f64 {
        self.cast_impact_secs.unwrap_or(self.spell_delay_secs)
    }

    pub fn effective_cast_animation_secs(&self) -> f64 {
        self.cast_animation_secs
            .unwrap_or_else(|| self.effective_cast_impact_secs())
    }

    pub fn effective_cast_busy_secs(&self) -> f64 {
        self.effective_cast_animation_secs() + self.channel_secs
    }

    pub fn effective_mana_lock_secs(&self) -> f64 {
        self.mana_lock_secs
            .unwrap_or_else(|| self.effective_cast_busy_secs())
    }
}

impl Default for SpellDefinition {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            passive_description: String::new(),
            passives: Vec::new(),
            spell_delay_secs: 0.2,
            cast_impact_secs: None,
            cast_animation_secs: None,
            channel_secs: 0.0,
            mana_lock_secs: None,
            mana_lock_mode: ManaLockMode::Timed,
            range: 1.0,
            ranged: false,
            tags: Vec::new(),
            target: SpellTargetConfig::default(),
            effects: Vec::new(),
            visual: SpellVisualConfig::default(),
        }
    }
}

/// Backwards-compatible alias for the former params-only spell struct.
pub type SpellParamsConfig = SpellDefinition;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PveMonsterSpawn {
    pub unit_type: UnitType,
    pub count: i32,
    pub level: i32,
}

impl Default for PveMonsterSpawn {
    fn default() -> Self {
        Self { unit_type: UnitType::default(), count: 0, level: 1 }
    }
}

/// One PvE round tier (auto-battler monster rounds): formation + auto-granted loot on
/// victory (gold + component items; no orbs in this implementation).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PveRoundConfig {
    pub name: String,
    pub monsters: Vec<PveMonsterSpawn>,
    pub gold: i32,
    pub components: i32,
}

/// Per-match random trait assignment (e.g. assigning `guest_feature` to 5 random champions per match).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RandomTraitAssignment {
    pub trait_key: String,
    pub count: usize,
}

fn default_xp_for_level_11() -> i32 {
    84
}

/// Mirrors the C# `GameParams` config schema (camelCase JSON keys, enum
/// names as strings, `boardSize: [width, height]`). Defaults are composed at
/// build time from the canonical Hydra YAML under `configs/conf/game/**`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameParams {
    pub version: i32,
    pub max_rounds: i32,
    pub initial_player_health: i32,
    pub initial_player_gold: i32,
    pub initial_player_level: i32,
    pub board_type: String,
    pub board_size: (i32, i32),
    pub bench_size: i32,
    pub unit_level_up: bool,
    pub player_count: i32,
    pub shop_size: i32,
    pub reroll_cost: i32,
    pub base_gold_income: i32,
    pub interest_per_gold: i32,
    pub interest_cap: i32,
    pub xp_per_round: i32,
    pub buy_xp_cost: i32,
    pub buy_xp_amount: i32,
    /// Rounds per stage after stage 1 (auto-battler stages 2+ have 7 rounds).
    pub rounds_per_stage: i32,
    /// Rounds in stage 1 (auto-battler: 1-1..1-4).
    pub stage1_rounds: i32,
    /// Base player damage taken on a loss, indexed by stage-1 (auto-battler current:
    /// 0/2/6/7/10/12/17/150 for stages 1–8; later stages clamp to the last).
    pub player_damage_by_stage: Vec<i32>,
    /// Extra player damage per surviving enemy unit (auto-battler current: 1).
    pub survivor_damage_per_unit: i32,
    /// Gold for winning a PvP round (auto-battler: 1).
    pub win_bonus_gold: i32,
    /// [min_streak, gold] thresholds, ascending (auto-battler: [[2,1],[5,2],[6,3]]).
    pub streak_bonuses: Vec<[i32; 2]>,
    /// Stat multiplier by unit star level (index = level-1): auto-battler HP
    /// 100/180/324% and AD 100/150/225% at 1/2/3 stars.
    pub star_health_multipliers: Vec<f64>,
    pub star_attack_multipliers: Vec<f64>,
    /// Fallback per-star ratio used when a unit's star level exceeds `star_health_multipliers.len()` (default `1.8`).
    #[serde(default = "default_star_health_fallback")]
    pub star_health_fallback_ratio: f64,
    /// Fallback per-star ratio used when a unit's star level exceeds `star_attack_multipliers.len()` (default `1.5`).
    #[serde(default = "default_star_attack_fallback")]
    pub star_attack_fallback_ratio: f64,
    /// Fallback per-star multiplier for varying spell/effect magnitude tables above their authored length (default `1.5`).
    #[serde(default = "default_star_spell_fallback")]
    pub star_spell_fallback_multiplier: f64,
    /// Cost multiplier per star above 1 (3 copies combine; auto-battler: 3).
    pub star_cost_multiplier: i32,
    /// XP required to advance from level 10 to level 11 when a player has `bonus_max_level >= 1`.
    #[serde(default = "default_xp_for_level_11")]
    pub xp_for_level_11: i32,
    /// Optional per-match random trait assignment applied in `PvPGameManager::new`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub random_trait_assignment: Option<RandomTraitAssignment>,
    /// Maximum star level a unit can merge up to (default `3`; set `4` for 4-star ascension).
    #[serde(default = "default_max_star_level")]
    pub max_star_level: i32,
    /// When true, `unlockable: true` units only appear in shops after being added to `Player.unlocked_units`.
    #[serde(default)]
    pub enforce_unit_unlocks: bool,
    /// Gold lost on sellback of a combined unit (auto-battler: 1).
    pub sellback_penalty: i32,
    /// Base combat simulation frames per second used to convert all
    /// second-based config values into engine frames.
    pub engine_fps: f64,
    pub pre_mitigation_mana_rate: f64,
    pub post_mitigation_mana_rate: f64,
    /// Fallback mana per basic attack for units without a configured role.
    pub default_basic_attack_mana: f64,
    pub mana_regen_tick_interval_secs: f64,
    pub xp_per_level: Vec<i32>,
    pub preparation_timer_secs: f64,
    pub combat_timer_secs: f64,
    pub max_combat_secs: f64,
    pub wait_delay_secs: f64,
    pub armor_constant: f64,
    pub min_mitigated_damage: f64,
    /// Configurable role mechanics registry (`roleDefinitions.<ROLE>.yaml`).
    #[serde(default)]
    pub role_definitions: HashMap<String, RoleDefinition>,
    /// Unified unit registry: base stats + traits + rarity per unit type.
    pub units: HashMap<UnitType, UnitRegistryEntry>,
    /// Config-defined spell registry (`spellParams.<SPELL_NAME>.yaml`).
    pub spell_params: HashMap<String, SpellDefinition>,
    pub trait_definitions: HashMap<TraitType, TraitDefinition>,
    pub pool_sizes: HashMap<UnitRarity, i32>,
    pub rarity_probabilities: Vec<Vec<f64>>,
    pub max_item_slots: i32,
    pub max_item_inventory: i32,
    /// PvE round tiers (stage-1 early/late, then Stone Golems/Wolves/Raptors/Drake/
    /// Herald by stage); index via `pve_tier_for_round`.
    pub pve_rounds: Vec<PveRoundConfig>,
    /// Gold granted per PvE component that no longer fits the item inventory.
    pub pve_overflow_gold_per_component: i32,
    /// Starting copies of every basic component in each player's component
    /// bag. PvE component loot pulls from this bag; each completed carousel
    /// round adds one more copy of every basic component.
    pub initial_component_bag_count: i32,
    /// Carousel entry cost ranges [min,max] by stage-1 index (stage 1 unused;
    /// carousel rounds are stage ≥2 position 4). Clamped to the last entry.
    pub carousel_cost_ranges: Vec<[i32; 2]>,
    /// Chance a stage ≥5 carousel entry holds a full (combined) item
    /// instead of a component.
    pub carousel_full_item_chance: f64,
    /// Total carousel round time in seconds, split evenly across picking
    /// turns (engine-enforced). 0 = unlimited: turns advance on claim.
    /// Finite: each turn lasts its full slot even if the player already
    /// picked; unpicked turns auto-pick the best entry on expiry.
    pub carousel_timer_secs: f64,
    pub item_definitions: HashMap<ItemType, ItemDefinition>,
}

// Generated by rust/build.rs: top-level game fragments plus one YAML
// fragment per registry entry (items, traits, units) from
// configs/conf/game/*/default/*.yaml.
include!(concat!(env!("OUT_DIR"), "/config_fragments.rs"));

pub(crate) fn embedded_default_value() -> serde_json::Value {
    let mut merged = serde_json::Map::new();
    for (path, yaml) in CONFIG_TOP_LEVEL_FRAGMENTS {
        let v = crate::yaml::parse_yaml_value(yaml)
            .unwrap_or_else(|e| panic!("embedded Hydra YAML fragment {path} must parse: {e}"));
        let serde_json::Value::Object(map) = v else {
            panic!("embedded Hydra YAML fragment {path} must be a mapping");
        };
        for (k, val) in map {
            assert!(merged.insert(k.clone(), val).is_none(), "duplicate config key {k} in {path}");
        }
    }
    let mut add_registry = |registry_key: &str, id_field: Option<&str>, fragments: &[(&str, &str)]| {
        let mut reg = serde_json::Map::new();
        for (entry_key, yaml) in fragments.iter() {
            let mut v = crate::yaml::parse_yaml_value(yaml).unwrap_or_else(|e| {
                panic!("embedded registry fragment {registry_key}.{entry_key} must parse: {e}")
            });
            if let (Some(field), serde_json::Value::Object(map)) = (id_field, &mut v) {
                if !map.contains_key(field) {
                    map.insert(field.to_string(), serde_json::Value::String((*entry_key).to_string()));
                }
            }
            assert!(
                reg.insert((*entry_key).to_string(), v).is_none(),
                "duplicate registry key {registry_key}.{entry_key}"
            );
        }
        assert!(
            merged.insert(registry_key.to_string(), serde_json::Value::Object(reg)).is_none(),
            "duplicate registry section {registry_key}"
        );
    };
    add_registry("itemDefinitions", Some("itemType"), ITEM_DEFINITION_FRAGMENTS);
    add_registry("traitDefinitions", Some("traitType"), TRAIT_DEFINITION_FRAGMENTS);
    add_registry("roleDefinitions", None, ROLE_DEFINITION_FRAGMENTS);
    add_registry("units", None, UNIT_FRAGMENTS);
    add_registry("spellParams", None, SPELL_DEFINITION_FRAGMENTS);
    serde_json::Value::Object(merged)
}

impl Default for GameParams {
    fn default() -> Self {
        serde_json::from_value(embedded_default_value()).expect("embedded default GameParams must deserialize")
    }
}

/// Shared immutable default params (like C#'s fallback GameParams).
/// `Rc` is not Sync, so the static stores the owned value and callers clone
/// it into a fresh `Rc` (config structs are small).
pub fn default_params() -> std::rc::Rc<GameParams> {
    static DEFAULT: OnceLock<GameParams> = OnceLock::new();
    std::rc::Rc::new(DEFAULT.get_or_init(GameParams::default).clone())
}

impl GameParams {
    /// Available built-in playable roster overlays (`"default"` and `"19_2"`).
    pub fn available_rosters() -> &'static [&'static str] {
        &["default", "19_2"]
    }

    /// Build a validated `GameParams` using a named roster overlay.
    /// `"default"` returns `GameParams::default()`; `"19_2"` merges the
    /// `traits/19_2` stub/set traits and replaces shoppable units with the
    /// `units/19_2` roster while preserving non-shoppable PvE monsters.
    pub fn with_roster_overlay(roster: &str) -> Result<Self, String> {
        if roster == "default" {
            let gp = Self::default();
            gp.validate()?;
            return Ok(gp);
        }
        if roster != "19_2" {
            return Err(format!("unknown roster overlay '{roster}' (expected 'default' or '19_2')"));
        }
        let mut merged = embedded_default_value();
        let serde_json::Value::Object(root) = &mut merged else {
            return Err("embedded default config must be an object".into());
        };
        if let Some(serde_json::Value::Object(traits)) = root.get_mut("traitDefinitions") {
            for (entry_key, yaml) in TRAIT_19_2_FRAGMENTS.iter() {
                let mut v = crate::yaml::parse_yaml_value(yaml)
                    .map_err(|e| format!("trait 19_2.{entry_key}: {e}"))?;
                if let serde_json::Value::Object(map) = &mut v {
                    if !map.contains_key("traitType") {
                        map.insert(
                            "traitType".to_string(),
                            serde_json::Value::String((*entry_key).to_string()),
                        );
                    }
                }
                traits.entry((*entry_key).to_string()).or_insert(v);
            }
        }
        if let Some(serde_json::Value::Object(items)) = root.get_mut("itemDefinitions") {
            for (entry_key, yaml) in ITEM_19_2_FRAGMENTS.iter() {
                let mut v = crate::yaml::parse_yaml_value(yaml)
                    .map_err(|e| format!("item 19_2.{entry_key}: {e}"))?;
                if let serde_json::Value::Object(map) = &mut v {
                    if !map.contains_key("itemType") {
                        map.insert(
                            "itemType".to_string(),
                            serde_json::Value::String((*entry_key).to_string()),
                        );
                    }
                }
                items.entry((*entry_key).to_string()).or_insert(v);
            }
        }
        if let Some(serde_json::Value::Object(units)) = root.get_mut("units") {
            // Keep non-shoppable PvE monsters (rarity: null), replace shoppable units.
            units.retain(|_, val| {
                val.as_object()
                    .and_then(|o| o.get("rarity"))
                    .map(|r| r.is_null())
                    .unwrap_or(false)
            });
            for (entry_key, yaml) in UNIT_19_2_FRAGMENTS.iter() {
                let v = crate::yaml::parse_yaml_value(yaml)
                    .map_err(|e| format!("unit 19_2.{entry_key}: {e}"))?;
                units.insert((*entry_key).to_string(), v);
            }
        }
        root.insert("maxStarLevel".to_string(), serde_json::json!(4));
        root.insert("starHealthMultipliers".to_string(), serde_json::json!([1.0, 1.8, 3.24, 5.83]));
        root.insert("starAttackMultipliers".to_string(), serde_json::json!([1.0, 1.5, 2.25, 3.38]));
        root.insert(
            "randomTraitAssignment".to_string(),
            serde_json::json!({ "traitKey": "guest_feature", "count": 5 }),
        );
        let gp: GameParams =
            serde_json::from_value(merged).map_err(|e| format!("invalid 19_2 roster config: {e}"))?;
        gp.validate()?;
        Ok(gp)
    }

    /// All configured unit type keys, sorted lexicographically.
    pub fn unit_types(&self) -> Vec<UnitType> {
        let mut v: Vec<UnitType> = self.units.keys().copied().collect();
        v.sort();
        v
    }

    /// Highest configured rarity/cost tier in `pool_sizes` (or `rarity_probabilities`),
    /// used to clamp higher-cost units unless explicit entries are supplied.
    pub fn highest_defined_rarity(&self) -> UnitRarity {
        let from_pool = self.pool_sizes.keys().copied().max();
        let from_probs = self
            .rarity_probabilities
            .first()
            .and_then(|r| r.len().checked_sub(1))
            .map(UnitRarity::from_index);
        match (from_pool, from_probs) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => UnitRarity::LEGENDARY,
        }
    }

    /// Effective shop/pool rarity for a unit: any unit whose rarity exceeds the
    /// highest defined probability/pool tier is treated as that highest defined
    /// tier (while keeping its own `costOverride` for buy/sell price).
    pub fn effective_shop_rarity(&self, ut: &UnitType) -> UnitRarity {
        let raw = self.units.get(ut).and_then(|u| u.rarity).unwrap_or(UnitRarity::COMMON);
        let max_r = self.highest_defined_rarity();
        raw.min(max_r)
    }

    /// Configured shared-bag pool size for a shoppable unit, clamping missing
    /// higher-cost tiers down to the highest defined pool entry.
    pub fn pool_size_for_unit(&self, ut: &UnitType) -> i32 {
        let raw = self.units.get(ut).and_then(|u| u.rarity).unwrap_or(UnitRarity::COMMON);
        if let Some(&sz) = self.pool_sizes.get(&raw) {
            return sz;
        }
        self.pool_sizes
            .iter()
            .filter(|(r, _)| **r <= raw)
            .max_by_key(|(r, _)| **r)
            .or_else(|| self.pool_sizes.iter().max_by_key(|(r, _)| **r))
            .map(|(_, &sz)| sz)
            .unwrap_or(0)
    }

    /// Configured board slot cost for a unit (default `1`; `0` for placeables, `2` for colossus units).
    pub fn unit_board_slots(&self, ut: &UnitType) -> i32 {
        self.units.get(ut).map(|u| u.board_slots.max(0)).unwrap_or(1)
    }

    /// Units that appear in the shop/carousel (those with a rarity), ordered
    /// by `shopOrder` then unit key. Fully config-driven: adding a unit YAML
    /// file adds it here without code changes.
    pub fn shoppable_unit_types(&self) -> Vec<UnitType> {
        let mut v: Vec<UnitType> = self
            .units
            .iter()
            .filter(|(_, entry)| entry.rarity.is_some())
            .map(|(ut, _)| *ut)
            .collect();
        v.sort_by(|a, b| {
            let oa = self.units.get(a).and_then(|e| e.shop_order).unwrap_or(i32::MAX);
            let ob = self.units.get(b).and_then(|e| e.shop_order).unwrap_or(i32::MAX);
            oa.cmp(&ob).then_with(|| a.as_str().cmp(b.as_str()))
        });
        v
    }

    /// All configured item types, ordered by config `order` then key.
    pub fn item_types(&self) -> Vec<ItemType> {
        let mut v: Vec<ItemType> = self.item_definitions.keys().copied().collect();
        v.sort_by(|a, b| {
            let oa = self.item_definitions.get(a).and_then(|d| d.order).unwrap_or(i32::MAX);
            let ob = self.item_definitions.get(b).and_then(|d| d.order).unwrap_or(i32::MAX);
            oa.cmp(&ob).then_with(|| a.as_str().cmp(b.as_str()))
        });
        v
    }

    /// All configured trait types, sorted lexicographically by key.
    pub fn trait_types(&self) -> Vec<TraitType> {
        let mut v: Vec<TraitType> = self.trait_definitions.keys().copied().collect();
        v.sort();
        v
    }

    /// Component item types (non-combined entries) in configured order.
    pub fn basic_item_types(&self) -> Vec<ItemType> {
        self.item_types()
            .into_iter()
            .filter(|it| {
                self.item_definitions
                    .get(it)
                    .map(|d| !d.is_combined && !d.is_consumable && !d.is_special)
                    .unwrap_or(false)
            })
            .collect()
    }

    /// Standard component item types eligible for per-player `ComponentBag`
    /// seeding, carousel refills, and PvE component bag draws (excludes
    /// `inComponentBag: false` special crafting components).
    pub fn bag_component_item_types(&self) -> Vec<ItemType> {
        self.item_types()
            .into_iter()
            .filter(|it| {
                self.item_definitions
                    .get(it)
                    .map(|d| !d.is_combined && !d.is_consumable && !d.is_special && d.in_component_bag)
                    .unwrap_or(false)
            })
            .collect()
    }

    /// Combined item types in configured order.
    pub fn combined_item_types(&self) -> Vec<ItemType> {
        self.item_types()
            .into_iter()
            .filter(|it| {
                self.item_definitions
                    .get(it)
                    .map(|d| d.is_combined && !d.is_consumable && !d.is_special)
                    .unwrap_or(false)
            })
            .collect()
    }

    /// Recipe lookup driven entirely by item definitions' `recipe` arrays
    /// (order-insensitive pair match).
    pub fn get_recipe(&self, a: ItemType, b: ItemType) -> Option<ItemType> {
        for it in self.item_types() {
            if let Some(def) = self.item_definitions.get(&it) {
                if def.recipe.len() == 2
                    && ((def.recipe[0] == a && def.recipe[1] == b)
                        || (def.recipe[0] == b && def.recipe[1] == a))
                {
                    return Some(it);
                }
            }
        }
        None
    }

    /// Display name from the unit registry, falling back to the unit key.
    pub fn unit_name(&self, ut: &UnitType) -> &str {
        self.units
            .get(ut)
            .map(|e| e.name.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| ut.as_str())
    }

    /// Token symbol from the unit registry, falling back to the unit key.
    pub fn unit_symbol(&self, ut: &UnitType) -> &str {
        self.units
            .get(ut)
            .map(|e| e.symbol.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| ut.as_str())
    }

    /// Whether a unit registry entry lists `role` (case-insensitive).
    pub fn unit_has_role(&self, ut: &UnitType, role: &str) -> bool {
        self.units
            .get(ut)
            .map(|e| e.roles.iter().any(|r| r.eq_ignore_ascii_case(role)))
            .unwrap_or(false)
    }

    /// Look up a configured role definition by key (case-insensitive).
    pub fn role_definition(&self, role: &str) -> Option<&RoleDefinition> {
        self.role_definitions
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(role))
            .map(|(_, v)| v)
    }

    /// Primary combat role definition for a unit: the first role in its
    /// configured `roles` list that has a `roleDefinitions` entry.
    pub fn primary_role_definition(&self, ut: &UnitType) -> Option<&RoleDefinition> {
        self.units
            .get(ut)?
            .roles
            .iter()
            .find_map(|r| self.role_definition(r))
    }

    pub fn max_level(&self) -> i32 {
        (self.xp_per_level.len() as i32) - 1
    }

    /// auto-battler stage containing a 1-based round: stage 1 spans `stage1_rounds`
    /// rounds, later stages span `rounds_per_stage` rounds each.
    pub fn stage_for_round(&self, round: i32) -> i32 {
        if round <= self.stage1_rounds {
            1
        } else {
            2 + (round - self.stage1_rounds - 1) / self.rounds_per_stage.max(1)
        }
    }

    /// Base player damage on a loss in `stage` (clamped to the table).
    pub fn player_damage_base_for_stage(&self, stage: i32) -> i32 {
        let idx = (stage - 1).clamp(0, self.player_damage_by_stage.len() as i32 - 1);
        self.player_damage_by_stage[idx as usize]
    }

    /// Streak gold for a win/loss streak length (last threshold met wins).
    pub fn streak_bonus_for(&self, streak: i32) -> i32 {
        let mut bonus = 0;
        for [min_streak, gold] in &self.streak_bonuses {
            if streak >= *min_streak {
                bonus = *gold;
            }
        }
        bonus
    }

    /// 1-based position of `round` within its stage.
    pub fn stage_round_position(&self, round: i32) -> i32 {
        let stage = self.stage_for_round(round);
        if stage <= 1 {
            round
        } else {
            round - (self.stage1_rounds + (stage - 2) * self.rounds_per_stage)
        }
    }

    /// auto-battler PvE rounds: all of stage 1, plus the last round of each later
    /// stage (x-7). Other rounds (incl. carousel x-4, not implemented) are PvP.
    pub fn is_pve_round(&self, round: i32) -> bool {
        self.stage_for_round(round) <= 1 || self.stage_round_position(round) >= self.rounds_per_stage
    }

    /// auto-battler carousel rounds: position 4 of stages 2+ (shared draft instead
    /// of a combat; see manager carousel state).
    pub fn is_carousel_round(&self, round: i32) -> bool {
        self.stage_for_round(round) >= 2 && self.stage_round_position(round) == 4
    }

    /// [min,max] champion cost for carousel entries in `stage` (clamped).
    pub fn carousel_cost_range(&self, stage: i32) -> [i32; 2] {
        let idx = (stage - 1).clamp(0, self.carousel_cost_ranges.len() as i32 - 1);
        self.carousel_cost_ranges[idx as usize]
    }

    /// Index into `pve_rounds` for a PvE round: 0/1 stage-1 early/late,
    /// then stage 2..5 tiers, clamped to the last tier for stage 6+.
    pub fn pve_tier_for_round(&self, round: i32) -> usize {
        let stage = self.stage_for_round(round);
        let tier = match stage {
            1 if round <= 2 => 0,
            1 => 1,
            2 => 2,
            3 => 3,
            4 => 4,
            5 => 5,
            _ => 6,
        };
        tier.min(self.pve_rounds.len().saturating_sub(1))
    }

    /// Star stat multiplier for a unit level (clamped to the table).
    pub fn star_multiplier(&self, table: &[f64], level: i32) -> f64 {
        let idx = (level - 1).clamp(0, table.len() as i32 - 1);
        table[idx as usize]
    }

    /// Star stat multiplier for a unit level, extrapolating past `table.len()` via `fallback_ratio`.
    pub fn star_multiplier_with_fallback(&self, table: &[f64], level: i32, fallback_ratio: f64) -> f64 {
        if table.is_empty() {
            return 1.0;
        }
        let idx = (level.max(1) - 1) as usize;
        if idx < table.len() {
            table[idx]
        } else {
            let extra = (idx + 1 - table.len()) as i32;
            let ratio = if fallback_ratio > 0.0 && fallback_ratio.is_finite() {
                fallback_ratio
            } else {
                1.0
            };
            table[table.len() - 1] * ratio.powi(extra)
        }
    }

    pub fn star_health_multiplier(&self, level: i32) -> f64 {
        self.star_multiplier_with_fallback(
            &self.star_health_multipliers,
            level,
            self.star_health_fallback_ratio,
        )
    }

    pub fn star_attack_multiplier(&self, level: i32) -> f64 {
        self.star_multiplier_with_fallback(
            &self.star_attack_multipliers,
            level,
            self.star_attack_fallback_ratio,
        )
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("GameParams must serialize")
    }

    /// Convert seconds to whole frames at this config's `engineFps`.
    pub fn seconds_to_frames(&self, seconds: f64) -> i32 {
        seconds_to_frames_at_fps(seconds, self.engine_fps)
    }

    /// Convert an authored duration in seconds to frames; `<= 0` is permanent.
    pub fn duration_seconds_to_frames(&self, seconds: f64) -> i32 {
        duration_seconds_to_frames_at_fps(seconds, self.engine_fps)
    }

    /// Convert an internal frame count to seconds at this config's `engineFps`.
    pub fn frames_to_seconds(&self, frames: f64) -> f64 {
        if self.engine_fps > 0.0 && self.engine_fps.is_finite() {
            frames / self.engine_fps
        } else {
            0.0
        }
    }

    fn merge_overlay(overlay: serde_json::Value) -> Result<Self, String> {
        let mut merged = embedded_default_value();
        if let (serde_json::Value::Object(base), serde_json::Value::Object(over)) = (&mut merged, &overlay) {
            for (k, v) in over {
                base.insert(k.clone(), v.clone());
            }
        } else {
            return Err("config must be an object".to_string());
        }
        if let serde_json::Value::Object(base) = &mut merged {
            for (reg_key, id_field) in [("itemDefinitions", "itemType"), ("traitDefinitions", "traitType")] {
                if let Some(serde_json::Value::Object(reg)) = base.get_mut(reg_key) {
                    for (entry_key, entry_val) in reg.iter_mut() {
                        if let serde_json::Value::Object(map) = entry_val {
                            if !map.contains_key(id_field) {
                                map.insert(id_field.to_string(), serde_json::Value::String(entry_key.clone()));
                            }
                        }
                    }
                }
            }
        }
        let gp: GameParams =
            serde_json::from_value(merged).map_err(|e| format!("invalid config values: {e}"))?;
        gp.validate()?;
        Ok(gp)
    }

    /// Load with defaults-then-overrides merging (top-level keys present in
    /// the JSON replace defaults wholesale, like the C# loader), then validate.
    pub fn load_from_json_str(json: &str) -> Result<Self, String> {
        let overlay: serde_json::Value =
            serde_json::from_str(json).map_err(|e| format!("invalid config JSON: {e}"))?;
        Self::merge_overlay(overlay)
    }

    /// Load a Hydra YAML config (same schema as JSON; supports partial
    /// overrides merged over the embedded defaults).
    pub fn load_from_yaml_str(yaml: &str) -> Result<Self, String> {
        let overlay = crate::yaml::parse_yaml_value(yaml)
            .map_err(|e| format!("invalid config YAML: {e}"))?;
        Self::merge_overlay(overlay)
    }

    /// Load a config file; `.yaml`/`.yml` parsed as Hydra YAML, other
    /// extensions parsed as JSON.
    pub fn load_from_file(path: &str) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
        let lower = path.to_lowercase();
        if lower.ends_with(".yaml") || lower.ends_with(".yml") {
            Self::load_from_yaml_str(&text)
        } else {
            Self::load_from_json_str(&text)
        }
    }

    pub fn save_to_file(&self, path: &str) -> Result<(), String> {
        std::fs::write(path, self.to_json()).map_err(|e| format!("cannot write {path}: {e}"))
    }

    pub fn clone_params(&self) -> Self {
        Self::load_from_json_str(&self.to_json()).expect("own JSON must reload")
    }

    pub fn compute_hash(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.to_json().as_bytes());
        format!("{:x}", h.finalize())
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version < 1 {
            return Err(format!("version: unsupported config version {}", self.version));
        }
        if !self.engine_fps.is_finite() || self.engine_fps <= 0.0 {
            return Err(format!(
                "engineFps: must be a finite number > 0, got {}",
                self.engine_fps
            ));
        }
        for (name, value) in [
            ("manaRegenTickIntervalSecs", self.mana_regen_tick_interval_secs),
            ("maxCombatSecs", self.max_combat_secs),
            ("waitDelaySecs", self.wait_delay_secs),
        ] {
            if !value.is_finite() || value < 0.0 {
                return Err(format!("{name}: must be a finite number >= 0, got {value}"));
            }
        }
        if self.max_combat_secs <= 0.0 {
            return Err(format!(
                "maxCombatSecs: must be > 0, got {}",
                self.max_combat_secs
            ));
        }
        if self.board_size.0 <= 0 || self.board_size.1 <= 0 {
            return Err(format!("boardSize: must be positive, got {:?}", self.board_size));
        }
        if self.bench_size <= 0 {
            return Err(format!("benchSize: must be positive, got {}", self.bench_size));
        }
        if self.shop_size <= 0 {
            return Err(format!("shopSize: must be positive, got {}", self.shop_size));
        }
        if self.max_rounds <= 0 {
            return Err(format!("maxRounds: must be positive, got {}", self.max_rounds));
        }
        if self.player_count < 2 {
            return Err(format!("playerCount: must be >= 2, got {}", self.player_count));
        }
        if self.xp_per_level.len() < 2 {
            return Err("xpPerLevel: must contain at least the unused index 0 and level 1->2 entry".into());
        }
        if self.xp_per_level.iter().any(|v| *v < 0) {
            return Err("xpPerLevel: values must be >= 0".into());
        }
        if self.rounds_per_stage <= 0 {
            return Err(format!("roundsPerStage: must be positive, got {}", self.rounds_per_stage));
        }
        if self.stage1_rounds <= 0 {
            return Err(format!("stage1Rounds: must be positive, got {}", self.stage1_rounds));
        }
        if self.player_damage_by_stage.is_empty() {
            return Err("playerDamageByStage: must contain at least stage 1".into());
        }
        if self.player_damage_by_stage.iter().any(|v| *v < 0) {
            return Err("playerDamageByStage: values must be >= 0".into());
        }
        if self.survivor_damage_per_unit < 0 {
            return Err(format!("survivorDamagePerUnit: must be >= 0, got {}", self.survivor_damage_per_unit));
        }
        if self.win_bonus_gold < 0 {
            return Err(format!("winBonusGold: must be >= 0, got {}", self.win_bonus_gold));
        }
        let mut last_streak_min = 0;
        for [min_streak, gold] in &self.streak_bonuses {
            if *min_streak <= last_streak_min || *gold < 0 {
                return Err("streakBonuses: thresholds must be positive and strictly ascending, gold >= 0".into());
            }
            last_streak_min = *min_streak;
        }
        for (name, table) in [
            ("starHealthMultipliers", &self.star_health_multipliers),
            ("starAttackMultipliers", &self.star_attack_multipliers),
        ] {
            if table.is_empty() || (table[0] - 1.0).abs() > 1e-9 || table.iter().any(|v| *v <= 0.0) {
                return Err(format!("{name}: must be non-empty, start at 1.0 (1-star), values > 0"));
            }
        }
        if self.star_cost_multiplier < 1 {
            return Err(format!("starCostMultiplier: must be >= 1, got {}", self.star_cost_multiplier));
        }
        if self.sellback_penalty < 0 {
            return Err(format!("sellbackPenalty: must be >= 0, got {}", self.sellback_penalty));
        }
        if self.rarity_probabilities.is_empty() {
            return Err("rarityProbabilities: must contain at least one row (higher levels clamp to the last row)".into());
        }
        let expected_cols = self.rarity_probabilities[0].len();
        if expected_cols == 0 {
            return Err("rarityProbabilities[0]: must contain at least one rarity entry".into());
        }
        for (i, row) in self.rarity_probabilities.iter().enumerate() {
            if row.len() != expected_cols {
                return Err(format!(
                    "rarityProbabilities[{i}]: must have {expected_cols} entries to match row 0, got {}",
                    row.len()
                ));
            }
            let sum: f64 = row.iter().sum();
            if (sum - 1.0).abs() > 1e-6 {
                return Err(format!("rarityProbabilities[{i}]: row sums to {sum}, expected 1.0"));
            }
        }
        let used_rarities: std::collections::HashSet<UnitRarity> =
            self.units.values().filter_map(|u| u.rarity).collect();
        let has_any_pool = !self.pool_sizes.is_empty();
        for r in used_rarities {
            if !self.pool_sizes.contains_key(&r) && !has_any_pool {
                return Err(format!("poolSizes: missing entry for rarity {r:?} (used by units registry)"));
            }
        }
        for (k, v) in &self.pool_sizes {
            if *v < 0 {
                return Err(format!("poolSizes[{k:?}]: must be >= 0, got {v}"));
            }
        }
        for (role_key, role) in &self.role_definitions {
            if role_key.trim().is_empty() {
                return Err("roleDefinitions: role key must not be empty".into());
            }
            for (field, value) in [
                ("manaPerAttack", role.mana_per_attack),
                ("manaRegenPerSecond", role.mana_regen_per_second),
                ("preMitigationManaRate", role.pre_mitigation_mana_rate),
                ("postMitigationManaRate", role.post_mitigation_mana_rate),
                ("damageTakenManaCap", role.damage_taken_mana_cap),
                ("omnivamp", role.omnivamp),
            ] {
                if !value.is_finite() || value < 0.0 {
                    return Err(format!(
                        "roleDefinitions[{role_key}].{field}: must be a finite number >= 0, got {value}"
                    ));
                }
            }
            if !role.targeting_priority.is_finite() {
                return Err(format!(
                    "roleDefinitions[{role_key}].targetingPriority: must be finite"
                ));
            }
            if !role.movement_priority.is_finite() {
                return Err(format!(
                    "roleDefinitions[{role_key}].movementPriority: must be finite"
                ));
            }
        }
        if self.units.is_empty() {
            return Err("units: must define at least one unit".into());
        }
        for (ut, entry) in &self.units {
            if ut.as_str().trim().is_empty() {
                return Err("units: unit type key must not be empty".into());
            }
            if entry.symbol.trim().chars().count() > 3 {
                return Err(format!(
                    "units[{ut:?}].symbol: '{}' must be at most 3 characters",
                    entry.symbol
                ));
            }
            let cfg = &entry.base_stats;
            if cfg.spell_name.trim().is_empty() {
                return Err(format!("units[{ut:?}].baseStats.spellName: must not be empty"));
            }
            if !self.spell_params.contains_key(&cfg.spell_name) {
                return Err(format!(
                    "units[{ut:?}].baseStats.spellName: '{}' not present in spellParams",
                    cfg.spell_name
                ));
            }
            if !cfg.base_attack_speed.is_finite() || cfg.base_attack_speed <= 0.0 {
                return Err(format!(
                    "units[{ut:?}].baseStats.baseAttackSpeed: must be a finite number > 0, got {}",
                    cfg.base_attack_speed
                ));
            }
            if !cfg.base_move_speed.is_finite() || cfg.base_move_speed <= 0.0 {
                return Err(format!(
                    "units[{ut:?}].baseStats.baseMoveSpeed: must be a finite number > 0, got {}",
                    cfg.base_move_speed
                ));
            }
            for (field, value) in [
                ("health", cfg.health),
                ("basicAD", cfg.basic_ad),
                ("ad", cfg.ad),
                ("spellPower", cfg.spell_power),
                ("defense", cfg.defense),
                ("resistance", cfg.resistance),
            ] {
                if !value.is_finite() || value < 0.0 {
                    return Err(format!(
                        "units[{ut:?}].baseStats.{field}: must be a finite number >= 0, got {value}"
                    ));
                }
            }
            for (form_key, form) in &entry.forms {
                if let Some(sn) = &form.spell_name {
                    if !sn.trim().is_empty() && !self.spell_params.contains_key(sn) {
                        return Err(format!(
                            "units[{ut:?}].forms[{form_key}].spellName: '{}' not present in spellParams",
                            sn
                        ));
                    }
                }
            }
            for t in &entry.traits {
                if !self.trait_definitions.contains_key(t) {
                    return Err(format!("units[{ut:?}].traits: trait {t:?} has no entry in traitDefinitions"));
                }
            }
            for (fx_idx, fx) in entry.special_effects.iter().enumerate() {
                crate::items::validate_special_effect(
                    fx,
                    &format!("units[{ut:?}].specialEffects[{fx_idx}]"),
                )?;
            }
        }
        if self.spell_params.is_empty() {
            return Err("spellParams: must define at least one spell".into());
        }
        for (name, def) in &self.spell_params {
            if name.trim().is_empty() {
                return Err("spellParams: spell name key must not be empty".into());
            }
            if !def.spell_delay_secs.is_finite() || def.spell_delay_secs < 0.0 {
                return Err(format!(
                    "spellParams[{name}].spellDelaySecs: must be a finite number >= 0"
                ));
            }
            if let Some(v) = def.cast_impact_secs {
                if !v.is_finite() || v < 0.0 {
                    return Err(format!(
                        "spellParams[{name}].castImpactSecs: must be a finite number >= 0"
                    ));
                }
            }
            if let Some(v) = def.cast_animation_secs {
                if !v.is_finite() || v < 0.0 {
                    return Err(format!(
                        "spellParams[{name}].castAnimationSecs: must be a finite number >= 0"
                    ));
                }
            }
            if !def.channel_secs.is_finite() || def.channel_secs < 0.0 {
                return Err(format!(
                    "spellParams[{name}].channelSecs: must be a finite number >= 0"
                ));
            }
            if let Some(v) = def.mana_lock_secs {
                if !v.is_finite() || v < 0.0 {
                    return Err(format!(
                        "spellParams[{name}].manaLockSecs: must be a finite number >= 0"
                    ));
                }
            }
            if def.range < 0.0 {
                return Err(format!("spellParams[{name}].range: must be >= 0"));
            }
            for (i, eff) in def.effects.iter().enumerate() {
                if !eff.duration_secs.is_finite() || eff.duration_secs < 0.0 {
                    return Err(format!(
                        "spellParams[{name}].effects[{i}]: durationSecs must be a finite number >= 0"
                    ));
                }
                if !eff.duration_per_level_secs.is_finite() {
                    return Err(format!(
                        "spellParams[{name}].effects[{i}]: durationPerLevelSecs must be finite"
                    ));
                }
                if eff.values_by_star.iter().any(|v| !v.is_finite()) {
                    return Err(format!(
                        "spellParams[{name}].effects[{i}]: valuesByStar must contain finite numbers"
                    ));
                }
                for (field, ratio) in [
                    ("attackDamageBase", &eff.attack_damage_base),
                    ("spellPowerBase", &eff.spell_power_base),
                    ("maxHealthRatio", &eff.max_health_ratio),
                    ("defenseRatio", &eff.defense_ratio),
                    ("resistanceRatio", &eff.resistance_ratio),
                ] {
                    if ratio.values().iter().any(|v| !v.is_finite() || *v < 0.0) {
                        return Err(format!(
                            "spellParams[{name}].effects[{i}].{field}: values must be finite and >= 0"
                        ));
                    }
                }
                if !eff.min_damage_ratio.is_finite()
                    || !(0.0..=1.0).contains(&eff.min_damage_ratio)
                {
                    return Err(format!(
                        "spellParams[{name}].effects[{i}].minDamageRatio: must be within 0..=1"
                    ));
                }
                if !eff.missing_health_scale.is_finite() || eff.missing_health_scale < 0.0 {
                    return Err(format!(
                        "spellParams[{name}].effects[{i}].missingHealthScale: must be finite and >= 0"
                    ));
                }
                if eff.kind == SpellEffectKind::STAT_BUFF && eff.stat.is_none() {
                    return Err(format!("spellParams[{name}].effects[{i}]: STAT_BUFF requires stat"));
                }
                if eff.kind == SpellEffectKind::DOT
                    && (!eff.tick_interval_secs.is_finite() || eff.tick_interval_secs <= 0.0)
                {
                    return Err(format!(
                        "spellParams[{name}].effects[{i}]: DOT tickIntervalSecs must be > 0"
                    ));
                }
                if eff.kind == SpellEffectKind::GRANT_CAUSE_EFFECTS {
                    if eff.special_effects.is_empty() {
                        return Err(format!(
                            "spellParams[{name}].effects[{i}]: GRANT_CAUSE_EFFECTS requires at least one specialEffects entry"
                        ));
                    }
                    for (fx_idx, fx) in eff.special_effects.iter().enumerate() {
                        crate::items::validate_special_effect(
                            fx,
                            &format!("spellParams[{name}].effects[{i}].specialEffects[{fx_idx}]"),
                        )?;
                    }
                }
                if def.visual.burst_radius < 0.0 || def.visual.burst_alpha < 0.0 {
                    return Err(format!(
                        "spellParams[{name}].visual: burstRadius/burstAlpha must be >= 0"
                    ));
                }
            }
        }
        for (tt, def) in &self.trait_definitions {
            if tt.as_str().trim().is_empty() {
                return Err("traitDefinitions: trait type key must not be empty".into());
            }
            if def.trait_type != *tt {
                return Err(format!(
                    "traitDefinitions[{tt:?}].traitType: must match key {tt:?}, got {:?}",
                    def.trait_type
                ));
            }
            for (bp_idx, bp) in def.breakpoints.iter().enumerate() {
                if bp.required_count <= 0 {
                    return Err(format!(
                        "traitDefinitions[{tt:?}]: breakpoint RequiredCount must be > 0, got {}",
                        bp.required_count
                    ));
                }
                for (fx_idx, fx) in bp.special_effects.iter().enumerate() {
                    if fx.grant_duration_secs < 0.0 {
                        return Err(format!(
                            "traitDefinitions[{tt:?}].breakpoints[{bp_idx}].specialEffects[{fx_idx}]: grantDurationSecs must be >= 0 (0 = permanent)"
                        ));
                    }
                    crate::items::validate_special_effect(
                        &fx.effect,
                        &format!(
                            "traitDefinitions[{tt:?}].breakpoints[{bp_idx}].specialEffects[{fx_idx}]"
                        ),
                    )?;
                }
            }
        }
        if self.pve_rounds.is_empty() {
            return Err("pveRounds: must contain at least one tier".into());
        }
        for (i, tier) in self.pve_rounds.iter().enumerate() {
            if tier.name.trim().is_empty() || tier.monsters.is_empty() {
                return Err(format!("pveRounds[{i}]: name and at least one monster spawn required"));
            }
            if tier.gold < 0 || tier.components < 0 {
                return Err(format!("pveRounds[{i}]: gold/components must be >= 0"));
            }
            for spawn in &tier.monsters {
                if spawn.count <= 0 || spawn.level < 1 {
                    return Err(format!("pveRounds[{i}]: spawn count must be > 0 and level >= 1"));
                }
            }
        }
        if self.carousel_cost_ranges.is_empty()
            || self.carousel_cost_ranges.iter().any(|[lo, hi]| *lo < 1 || *hi < *lo || *hi > 5)
        {
            return Err("carouselCostRanges: entries must be [min,max] within 1..=5".into());
        }
        if self.carousel_timer_secs < 0.0 {
            return Err(format!("carouselTimerSecs: must be >= 0 (0 = unlimited), got {}", self.carousel_timer_secs));
        }
        if !(0.0..=1.0).contains(&self.carousel_full_item_chance) {
            return Err(format!("carouselFullItemChance: must be within 0..=1, got {}", self.carousel_full_item_chance));
        }
        if self.pve_overflow_gold_per_component < 0 {
            return Err(format!(
                "pveOverflowGoldPerComponent: must be >= 0, got {}",
                self.pve_overflow_gold_per_component
            ));
        }
        if self.initial_component_bag_count < 0 {
            return Err(format!(
                "initialComponentBagCount: must be >= 0, got {}",
                self.initial_component_bag_count
            ));
        }
        if self.item_definitions.is_empty() {
            return Err("itemDefinitions: must define at least one item".into());
        }
        let mut recipe_pairs: std::collections::HashSet<(ItemType, ItemType)> =
            std::collections::HashSet::new();
        for (it, def) in &self.item_definitions {
            if it.as_str().trim().is_empty() {
                return Err("itemDefinitions: item type key must not be empty".into());
            }
            if def.is_combined && def.recipe.len() != 2 {
                return Err(format!(
                    "itemDefinitions[{it}].recipe: combined items need exactly 2 components"
                ));
            }
            if !def.is_combined && !def.recipe.is_empty() {
                return Err(format!(
                    "itemDefinitions[{it}].recipe: component items must have an empty recipe"
                ));
            }
            if !def.recipe.is_empty() {
                for comp in &def.recipe {
                    let Some(comp_def) = self.item_definitions.get(comp) else {
                        return Err(format!(
                            "itemDefinitions[{it}].recipe: unknown component {comp:?}"
                        ));
                    };
                    if comp_def.is_combined {
                        return Err(format!(
                            "itemDefinitions[{it}].recipe: component {comp:?} must not be combined"
                        ));
                    }
                }
                let mut pair = (def.recipe[0], def.recipe[1]);
                if pair.1.as_str() < pair.0.as_str() {
                    pair = (pair.1, pair.0);
                }
                if !recipe_pairs.insert(pair) {
                    return Err(format!(
                        "itemDefinitions[{it}].recipe: duplicate recipe pair {:?}+{:?}",
                        pair.0, pair.1
                    ));
                }
            }
            if def.symbol.trim().chars().count() > 3 {
                return Err(format!(
                    "itemDefinitions[{it}].symbol: '{}' must be at most 3 characters",
                    def.symbol
                ));
            }
            let validate_threshold = |path: &str, th: &crate::items::PercentThreshold| -> Result<(), String> {
                if th.stat != crate::types::StatType::HEALTH {
                    return Err(format!(
                        "itemDefinitions[{it}].{path}: only HEALTH thresholds are supported, got {:?}",
                        th.stat
                    ));
                }
                if !(0.0..=1.0).contains(&th.pct) {
                    return Err(format!(
                        "itemDefinitions[{it}].{path}: pct must be within 0..=1, got {}",
                        th.pct
                    ));
                }
                Ok(())
            };
            for (idx, cb) in def.conditional_bonuses.iter().enumerate() {
                if let Some(above) = &cb.above {
                    validate_threshold(&format!("conditionalBonuses[{idx}].above"), above)?;
                }
                if let Some(below) = &cb.below {
                    validate_threshold(&format!("conditionalBonuses[{idx}].below"), below)?;
                }
            }
            for (fx_idx, fx) in def.special_effects.iter().enumerate() {
                crate::items::validate_special_effect(
                    fx,
                    &format!("itemDefinitions[{it}].specialEffects[{fx_idx}]"),
                )?;
            }
        }
        Ok(())
    }
}
