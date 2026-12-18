use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::{Mutex, OnceLock};

use crate::items::ItemSpecialEffect;
use crate::types::{StatType, StatusTag, Team};
use crate::{PlayerRef, UnitRef};

/// Config-backed trait identifier. Any string key in the `traitDefinitions`
/// registry is a valid trait type; no trait names are compiled into the
/// engine. Strings are interned to `&'static str` so `TraitType` stays cheap
/// (`Copy`) and debug/logging formats match the old enum names
/// (`BULWARK`, `QUICKBLADE`, ...).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TraitType(&'static str);

fn intern_trait_type(name: &str) -> &'static str {
    static INTERNED: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut set = INTERNED.get_or_init(|| Mutex::new(HashSet::new())).lock().unwrap();
    if let Some(existing) = set.iter().copied().find(|s| *s == name) {
        return existing;
    }
    let leaked: &'static str = Box::leak(name.to_string().into_boxed_str());
    set.insert(leaked);
    leaked
}

impl TraitType {
    pub fn new(name: impl AsRef<str>) -> Self {
        Self(intern_trait_type(name.as_ref()))
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }
}

impl Default for TraitType {
    fn default() -> Self {
        Self("")
    }
}

impl fmt::Display for TraitType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl fmt::Debug for TraitType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl From<&str> for TraitType {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for TraitType {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl PartialEq<str> for TraitType {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for TraitType {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl Serialize for TraitType {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for TraitType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        Ok(Self::new(name))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum TraitBonusStat {
    AD,
    DEFENSE,
    RESISTANCE,
    ATTACK_SPEED,
    SPELL_POWER,
    HEALTH,
    CRIT_RATE,
    LIFE_STEAL,
    DAMAGE_REDUCTION,
    HEAL_AMP,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum TraitBonusScope {
    TRAIT_OWNERS,
    ALL_TEAM,
    /// Only the top `TraitBonus.top_n` trait owners ranked by equipped item count desc, then unit ID asc.
    TOP_N_ITEMS_OWNERS,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraitBonus {
    pub stat: TraitBonusStat,
    pub value: f64,
    #[serde(default)]
    pub is_multiplicative: bool,
    #[serde(default = "default_scope")]
    pub scope: TraitBonusScope,
    /// Extra unified buff/debuff tags attached to this trait's status effect.
    #[serde(default)]
    pub tags: Vec<StatusTag>,
    /// For `TraitBonusScope::TOP_N_ITEMS_OWNERS`: how many top-equipped owners receive this bonus.
    #[serde(default)]
    pub top_n: usize,
}

fn default_scope() -> TraitBonusScope {
    TraitBonusScope::TRAIT_OWNERS
}

/// A cause/effect trigger listener granted by a trait breakpoint. The
/// flattened `effect` uses the same schema as item special effects. The
/// listener is applied as a `CAUSE_EFFECTS` status effect that expires like
/// a buff; `grant_duration_secs <= 0` means permanent for the combat/while
/// the trait remains active.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraitSpecialEffect {
    #[serde(default = "default_scope")]
    pub scope: TraitBonusScope,
    #[serde(default)]
    pub grant_duration_secs: f64,
    #[serde(flatten)]
    pub effect: ItemSpecialEffect,
}

/// Reusable trait-bound selector item granted while a breakpoint is active.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraitGrantedSelector {
    pub item_type: crate::items::ItemType,
    #[serde(default = "default_one_i32")]
    pub count: i32,
}

fn default_one_i32() -> i32 {
    1
}

/// Spawn-placement policy for a trait-granted 0-slot board token.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TokenPlacement {
    /// First empty hex on the player's half of the board (row-major).
    #[default]
    FirstEmpty,
    /// Randomly choose one of the two back-row corners of the player's half
    /// (falling back to the other corner, then back row, then first empty hex).
    RandomBackCorner,
}

/// 0-slot board token maintained on `Player.units_on_board` while this breakpoint is active.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraitGrantedToken {
    pub unit_type: crate::types::UnitType,
    #[serde(default = "default_one_i32")]
    pub count: i32,
    #[serde(default)]
    pub placement: TokenPlacement,
}

/// Cell-level hex overlay marker maintained in `Player.hex_overlays` while this breakpoint is active.
/// Unlike tokens, units can be placed directly *on* the hex overlay.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraitGrantedHexOverlay {
    pub tag: String,
    #[serde(default = "default_one_i32")]
    pub count: i32,
    #[serde(default)]
    pub placement: TokenPlacement,
}

/// One reward threshold step on a trait's persistent `Player.trait_counters` track.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RewardTrackStep {
    pub value: f64,
    pub gold: i32,
    pub xp: i32,
    pub player_hp: i32,
    pub components: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_type: Option<crate::items::ItemType>,
    /// Optional trait key; empty = any shoppable unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub random_unit_trait: Option<String>,
    pub random_unit_count: i32,
}

/// Config-defined progression track driven by `Player.trait_counters[counter_key]`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RewardTrackDefinition {
    pub counter_key: String,
    /// When true, once the last threshold is crossed, subtract it and repeat.
    pub repeatable: bool,
    pub thresholds: Vec<RewardTrackStep>,
    /// Optional post-combat PvP delta added to `counter_key` on win / loss (filtered by flag if set).
    pub on_win_delta: f64,
    pub on_loss_delta: f64,
    /// Optional flag gate for win/loss delta (e.g. `record_side_b`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub win_loss_require_flag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub win_loss_forbid_flag: Option<String>,
    /// Optional: after PvP combat, add total team damage dealt (plus `damageBonusMult - 1` extra for `damageBonusUnitType`).
    pub add_team_damage_dealt: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage_bonus_unit_type: Option<crate::types::UnitType>,
    pub damage_bonus_mult: f64,
    /// Optional: require a specific player counter threshold to raise this trait's effective tier (e.g. `[1.0, 4.0]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tier_override_thresholds: Vec<f64>,
    /// Optional alternate-side (when `win_loss_forbid_flag` is SET) flat delta on loss, plus per-loss streak bonus.
    pub alt_side_on_loss_delta: f64,
    pub alt_side_loss_streak_bonus: f64,
    /// Optional alternate-side fractional decay applied to the counter on win (e.g. `0.20` loses 20%).
    pub alt_side_win_pct_decay: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraitBreakpoint {
    pub required_count: i32,
    #[serde(default)]
    pub bonuses: Vec<TraitBonus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub special_effects: Vec<TraitSpecialEffect>,
    /// When `> 0`, applies `TraitDefinition.per_member_bonuses` of each unique fielded trait unit
    /// to `ALL_TEAM` scaled by this multiplier (e.g. `1.0` at tier 1).
    #[serde(default)]
    pub per_member_bonus_mult: f64,
    /// Optional extra multiplier on `per_member_bonuses` granted only to `TRAIT_OWNERS` (e.g. `1.5` at max tier).
    #[serde(default)]
    pub per_member_owner_extra_mult: f64,
    /// Reusable selector tokens maintained in `Player.item_inventory` while this breakpoint is active.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_selectors: Vec<TraitGrantedSelector>,
    /// Draggable 0-slot board tokens maintained on the board while this breakpoint is active.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_tokens: Vec<TraitGrantedToken>,
    /// Cell-level hex overlay markers maintained in `Player.hex_overlays` while this breakpoint is active.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub granted_hex_overlays: Vec<TraitGrantedHexOverlay>,
    /// Optional Decibel mixer point budget (e.g. `10/16/18`) and multiplier (e.g. `1.0/1.0/1.5`).
    #[serde(default)]
    pub mixer_budget: i32,
    #[serde(default)]
    pub mixer_mult: f64,
    /// Optional one-time Armory choice prompt ID triggered when this breakpoint activates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant_choice_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraitDefinition {
    #[serde(default)]
    pub trait_type: TraitType,
    #[serde(default)]
    pub name: String,
    /// When true, `count_traits` sums the star level of each unique unit instead of counting 1 each.
    #[serde(default)]
    pub count_by_stars: bool,
    /// Marks a 1-unit unique trait (excluded from "per active non-unique trait" scaling).
    #[serde(default)]
    pub is_unique: bool,
    /// When true, teamwide `Trait:<name>` buffs are removed dynamically if the last living trait owner dies.
    #[serde(default)]
    pub require_living_owner: bool,
    /// Optional per-member unique bonuses contributed when that unit is fielded.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub per_member_bonuses: std::collections::BTreeMap<crate::types::UnitType, Vec<TraitBonus>>,
    /// Optional per-emblem bonuses contributed by each equipped emblem granting this trait.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emblem_bonuses: Vec<TraitBonus>,
    /// Optional persistent player reward track associated with this trait.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reward_track: Option<RewardTrackDefinition>,
    /// Optional counter-driven effective tier override (e.g. Indie Pop Rising Star / Superstar at 1 / 4 three-stars).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier_override_counter_key: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tier_override_thresholds: Vec<f64>,
    #[serde(default)]
    pub breakpoints: Vec<TraitBreakpoint>,
}

#[derive(Clone, Debug)]
pub struct TraitSummary {
    pub trait_type: TraitType,
    pub name: String,
    pub current_count: i32,
    pub active_breakpoint: Option<i32>,
    pub next_breakpoint: Option<i32>,
    pub breakpoints: Vec<i32>,
    pub is_active: bool,
}

/// C# BuildTraitTooltip bonus formatting: AD/SP are 100-scale point stats
/// rendered without `%`; other fractional stats render as percent, flat stats
/// as integers, and ALL_TEAM scope is suffixed "(team)".
pub fn format_trait_bonus(b: &TraitBonus) -> String {
    let stat_name = match b.stat {
        TraitBonusStat::AD => "AD".to_string(),
        TraitBonusStat::SPELL_POWER => "SP".to_string(),
        TraitBonusStat::DEFENSE => "DEFENSE".to_string(),
        TraitBonusStat::RESISTANCE => "RESISTANCE".to_string(),
        TraitBonusStat::ATTACK_SPEED => "ATTACK SPEED".to_string(),
        TraitBonusStat::HEALTH => "HEALTH".to_string(),
        TraitBonusStat::CRIT_RATE => "CRIT".to_string(),
        TraitBonusStat::LIFE_STEAL => "OMNIVAMP".to_string(),
        TraitBonusStat::DAMAGE_REDUCTION => "DR".to_string(),
        TraitBonusStat::HEAL_AMP => "HEAL/SHIELD".to_string(),
    };
    let val = if matches!(b.stat, TraitBonusStat::AD | TraitBonusStat::SPELL_POWER) {
        format!("{:+.0}", b.value)
    } else if b.is_multiplicative || (b.value != 0.0 && b.value.abs() < 1.0) {
        format!("+{:.0}%", b.value * 100.0)
    } else {
        format!("+{:.0}", b.value)
    };
    let scope = if b.scope == TraitBonusScope::ALL_TEAM { " (team)" } else { "" };
    format!("{val} {stat_name}{scope}")
}

/// Breakpoint lines for a trait-summary hover tooltip (C# BuildTraitTooltip):
/// "✔ (2) +15 DEFENSE, +15 RESISTANCE" / "○ (4) ...".
pub fn describe_trait_special_effect(se: &TraitSpecialEffect) -> String {
    let mut s = crate::items::describe_special_effect(&se.effect);
    if se.scope == TraitBonusScope::ALL_TEAM {
        s.push_str(" (team)");
    }
    if se.grant_duration_secs > 0.0 {
        let secs = if se.grant_duration_secs.fract() == 0.0 {
            format!("{}", se.grant_duration_secs as i64)
        } else {
            format!("{:.2}", se.grant_duration_secs)
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        };
        s.push_str(&format!(" (for {secs}s)"));
    }
    s
}

pub fn trait_tooltip_lines(
    summary: &TraitSummary,
    gp: Option<&crate::params::GameParams>,
) -> Vec<String> {
    let defs = get_definitions(gp);
    let Some(def) = defs.get(&summary.trait_type) else { return Vec::new() };
    def.breakpoints
        .iter()
        .map(|bp| {
            let active = summary.current_count >= bp.required_count;
            let prefix = if active { "✔ " } else { "○ " };
            let mut parts: Vec<String> = bp.bonuses.iter().map(format_trait_bonus).collect();
            parts.extend(bp.special_effects.iter().map(describe_trait_special_effect));
            format!("{prefix}({}) {}", bp.required_count, parts.join(", "))
        })
        .collect()
}

pub fn map_bonus_stat(stat: TraitBonusStat) -> StatType {
    match stat {
        TraitBonusStat::AD => StatType::AD,
        TraitBonusStat::DEFENSE => StatType::DEFENSE,
        TraitBonusStat::RESISTANCE => StatType::RESISTANCE,
        TraitBonusStat::ATTACK_SPEED => StatType::ATTACK_SPEED,
        TraitBonusStat::SPELL_POWER => StatType::SPELL_POWER,
        TraitBonusStat::HEALTH => StatType::HEALTH,
        TraitBonusStat::CRIT_RATE => StatType::CRIT_RATE,
        TraitBonusStat::LIFE_STEAL => StatType::LIFE_STEAL,
        TraitBonusStat::DAMAGE_REDUCTION => StatType::DAMAGE_REDUCTION,
        TraitBonusStat::HEAL_AMP => StatType::HEAL_AMP,
    }
}

/// Resolve definitions: GameParams entries win per-key over defaults (which
/// are the embedded default GameParams), matching C# TraitManager.
pub fn get_definitions(
    gp: Option<&crate::params::GameParams>,
) -> HashMap<TraitType, TraitDefinition> {
    let mut merged = crate::params::default_params().trait_definitions.clone();
    if let Some(gp) = gp {
        for (k, v) in &gp.trait_definitions {
            merged.insert(*k, v.clone());
        }
    }
    merged
}

/// All traits of a unit including traits granted by equipped emblem items (deduplicated).
pub fn unit_traits_with_items(u: &UnitRef, gp: Option<&crate::params::GameParams>) -> Vec<TraitType> {
    let b = u.borrow();
    let mut out = crate::unit::Unit::get_traits(b.unit_type, gp);
    for it in &b.equipped_items {
        if let Some(gt) = it.borrow().definition_ref(gp).and_then(|d| d.grants_trait) {
            if !out.contains(&gt) {
                out.push(gt);
            }
        }
    }
    for bt in &b.bonus_traits {
        if !out.contains(bt) {
            out.push(*bt);
        }
    }
    out
}

pub fn count_traits(
    board_units: &[UnitRef],
    gp: Option<&crate::params::GameParams>,
) -> HashMap<TraitType, i32> {
    let defs = get_definitions(gp);
    let mut counts: HashMap<TraitType, i32> = HashMap::new();
    let mut seen: HashSet<crate::types::UnitType> = HashSet::new();
    let mut seen_unit_trait: HashSet<(crate::types::UnitType, TraitType)> = HashSet::new();
    for u in board_units {
        let (alive, ut, level, is_token) = {
            let b = u.borrow();
            (b.is_alive(), b.unit_type, b.level.max(1), b.is_placeable_token())
        };
        if !alive || is_token {
            continue;
        }
        let is_first_copy = seen.insert(ut);
        for t in unit_traits_with_items(u, gp) {
            if !seen_unit_trait.insert((ut, t)) {
                continue;
            }
            if !is_first_copy && crate::unit::Unit::get_traits(ut, gp).contains(&t) {
                continue;
            }
            let add = if defs.get(&t).map(|d| d.count_by_stars).unwrap_or(false) {
                level
            } else {
                1
            };
            *counts.entry(t).or_insert(0) += add;
        }
    }
    counts
}

pub fn get_active_breakpoints(
    counts: &HashMap<TraitType, i32>,
    gp: Option<&crate::params::GameParams>,
) -> Vec<(TraitType, (TraitDefinition, TraitBreakpoint))> {
    let defs = get_definitions(gp);
    let mut active: Vec<(TraitType, (TraitDefinition, TraitBreakpoint))> = Vec::new();
    // Deterministic trait-key order: effect application order must not depend
    // on per-process HashMap iteration order.
    let mut ordered: Vec<(&TraitType, &i32)> = counts.iter().collect();
    ordered.sort_by_key(|(tt, _)| **tt);
    for (tt, count) in ordered {
        let Some(def) = defs.get(tt) else { continue };
        let mut best: Option<TraitBreakpoint> = None;
        for bp in &def.breakpoints {
            if *count >= bp.required_count {
                best = Some(bp.clone());
            }
        }
        if let Some(b) = best {
            active.push((*tt, (def.clone(), b)));
        }
    }
    active
}

pub fn apply_trait_bonuses(
    board_units: &[UnitRef],
    team: Team,
    gp: Option<&crate::params::GameParams>,
) {
    let unit_list: Vec<UnitRef> = board_units
        .iter()
        .filter(|u| u.borrow().is_alive())
        .cloned()
        .collect();
    let counts = count_traits(&unit_list, gp);
    let active = get_active_breakpoints(&counts, gp);

    let mut unit_traits: HashMap<i32, HashSet<TraitType>> = HashMap::new();
    for u in &unit_list {
        let id = u.borrow().id;
        unit_traits.insert(id, unit_traits_with_items(u, gp).into_iter().collect());
    }

    for (trait_type, (def, breakpoint)) in &active {
        for bonus in &breakpoint.bonuses {
            let top_ids: Option<HashSet<i32>> = if bonus.scope == TraitBonusScope::TOP_N_ITEMS_OWNERS {
                let mut owners: Vec<(usize, i32)> = unit_list
                    .iter()
                    .filter(|u| {
                        let id = u.borrow().id;
                        unit_traits.get(&id).map(|s| s.contains(trait_type)).unwrap_or(false)
                    })
                    .map(|u| {
                        let b = u.borrow();
                        (b.equipped_items.len(), b.id)
                    })
                    .collect();
                owners.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
                let n = bonus.top_n.max(1);
                Some(owners.into_iter().take(n).map(|(_, id)| id).collect())
            } else {
                None
            };
            for u in &unit_list {
                let id = u.borrow().id;
                let should_apply = match bonus.scope {
                    TraitBonusScope::ALL_TEAM => true,
                    TraitBonusScope::TRAIT_OWNERS => {
                        unit_traits.get(&id).map(|s| s.contains(trait_type)).unwrap_or(false)
                    }
                    TraitBonusScope::TOP_N_ITEMS_OWNERS => {
                        top_ids.as_ref().map(|s| s.contains(&id)).unwrap_or(false)
                    }
                };
                if !should_apply {
                    continue;
                }
                let mut tags = vec![StatusTag::Trait];
                tags.extend(bonus.tags.iter().copied());
                let effect = crate::status::StatusEffect::create_stat_buff(
                    &format!("Trait:{}", def.name),
                    -1,
                    team,
                    map_bonus_stat(bonus.stat),
                    bonus.value,
                    crate::status::StatusEffect::PERMANENT_DURATION,
                    bonus.is_multiplicative,
                    false,
                )
                .with_tags(&tags);
                u.borrow_mut().active_status_effects.push(effect);
            }
        }
        if breakpoint.per_member_bonus_mult > 0.0 && (!def.per_member_bonuses.is_empty() || !def.emblem_bonuses.is_empty()) {
            let mut seen_members: HashSet<crate::types::UnitType> = HashSet::new();
            let mut emblem_count = 0usize;
            for u in &unit_list {
                let b = u.borrow();
                seen_members.insert(b.unit_type);
                for it in &b.equipped_items {
                    if it.borrow().definition_ref(gp).and_then(|d| d.grants_trait) == Some(*trait_type) {
                        emblem_count += 1;
                    }
                }
            }
            let mut member_bonuses: Vec<TraitBonus> = Vec::new();
            for (mut_ut, blist) in &def.per_member_bonuses {
                if seen_members.contains(mut_ut) {
                    member_bonuses.extend(blist.iter().cloned());
                }
            }
            for _ in 0..emblem_count {
                member_bonuses.extend(def.emblem_bonuses.iter().cloned());
            }
            for bonus in &member_bonuses {
                for u in &unit_list {
                    let id = u.borrow().id;
                    let is_owner = unit_traits.get(&id).map(|s| s.contains(trait_type)).unwrap_or(false);
                    let total_mult = breakpoint.per_member_bonus_mult
                        + if is_owner { breakpoint.per_member_owner_extra_mult } else { 0.0 };
                    if total_mult <= 0.0 {
                        continue;
                    }
                    let mut tags = vec![StatusTag::Trait];
                    tags.extend(bonus.tags.iter().copied());
                    let effect = crate::status::StatusEffect::create_stat_buff(
                        &format!("Trait:{}", def.name),
                        -1,
                        team,
                        map_bonus_stat(bonus.stat),
                        bonus.value * total_mult,
                        crate::status::StatusEffect::PERMANENT_DURATION,
                        bonus.is_multiplicative,
                        false,
                    )
                    .with_tags(&tags);
                    u.borrow_mut().active_status_effects.push(effect);
                }
            }
        }
        for (fx_idx, special) in breakpoint.special_effects.iter().enumerate() {
            let engine_fps = gp
                .map(|g| g.engine_fps)
                .unwrap_or(crate::params::DEFAULT_ENGINE_FPS);
            let duration_frames = if special.grant_duration_secs > 0.0 {
                crate::params::seconds_to_frames_at_fps(special.grant_duration_secs, engine_fps)
            } else {
                0
            };
            for u in &unit_list {
                let id = u.borrow().id;
                let should_apply = special.scope == TraitBonusScope::ALL_TEAM
                    || unit_traits.get(&id).map(|s| s.contains(trait_type)).unwrap_or(false);
                if !should_apply {
                    continue;
                }
                let listener_name = format!("Trait:{}:special:{}", def.name, fx_idx);
                let listener = crate::status::StatusEffect::create_cause_effects(
                    &listener_name,
                    -1,
                    team,
                    format!("Trait:{}", def.name),
                    StatusTag::Trait,
                    fx_idx as i32,
                    vec![special.effect.clone()],
                    duration_frames,
                );
                crate::unit::Unit::upsert_cause_effect(u, listener, 0);
            }
        }
    }
}

pub fn remove_trait_effects(units: &[UnitRef]) {
    for u in units {
        u.borrow_mut()
            .active_status_effects
            .retain(|e| !e.has_tag(StatusTag::Trait));
    }
}

pub fn recalculate_trait_bonuses(player: &PlayerRef) {
    let (all_units, board_units, team, gp) = {
        let p = player.borrow();
        let mut all: Vec<UnitRef> = Vec::new();
        all.extend(p.units_on_board.values().flatten().cloned());
        all.extend(p.bench.values().flatten().cloned());
        let bu: Vec<UnitRef> = p.units_on_board.values().flatten().cloned().collect();
        (all, bu, p.team, p.params.clone())
    };
    remove_trait_effects(&all_units);
    if !board_units.is_empty() {
        apply_trait_bonuses(&board_units, team, Some(&gp));
        apply_mixer_bonuses(player);
    }
    for u in &all_units {
        let mh = u.borrow().get_max_health();
        u.borrow_mut().current_health = mh;
    }
    reconcile_trait_selectors(player);
}

/// Synchronize reusable trait-bound selector items in `player.item_inventory`
/// with currently active trait breakpoints. Removes tokens whose breakpoint is
/// no longer met (stripping their `consumeGrantTag` from `selected_unit_id`)
/// and adds missing tokens.
pub fn reconcile_trait_selectors(player: &PlayerRef) {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    let (board_units, all_units, gp) = {
        let p = player.borrow();
        let bu: Vec<UnitRef> = p.units_on_board.values().flatten().cloned().collect();
        let mut all = bu.clone();
        all.extend(p.bench.values().flatten().cloned());
        (bu, all, p.params.clone())
    };
    let counts = count_traits(&board_units, Some(&gp));
    let active = get_active_breakpoints(&counts, Some(&gp));

    // Desired count per (item_type, trait_type, required_count).
    let mut desired: BTreeMap<(crate::items::ItemType, TraitType), (i32, i32)> = BTreeMap::new();
    for (tt, (_, bp)) in &active {
        for gs in &bp.granted_selectors {
            desired
                .entry((gs.item_type, *tt))
                .and_modify(|(c, req)| {
                    *c = (*c).max(gs.count);
                    *req = bp.required_count;
                })
                .or_insert((gs.count, bp.required_count));
        }
    }

    let mut existing_counts: BTreeMap<(crate::items::ItemType, TraitType), i32> = BTreeMap::new();
    let mut removed_tags: Vec<(i32, String)> = Vec::new();
    let owned_ids: HashSet<i32> = all_units.iter().map(|u| u.borrow().id).collect();
    {
        let mut pb = player.borrow_mut();
        let mut keep = Vec::with_capacity(pb.item_inventory.len());
        for it in pb.item_inventory.drain(..) {
            let (itype, bt, sel) = {
                let ib = it.borrow();
                (ib.item_type, ib.bound_trait, ib.selected_unit_id)
            };
            let Some((tt, _)) = bt else {
                keep.push(it);
                continue;
            };
            let want = desired.get(&(itype, tt)).map(|(c, _)| *c).unwrap_or(0);
            let cur = existing_counts.entry((itype, tt)).or_insert(0);
            if *cur < want {
                *cur += 1;
                if let Some(sid) = sel {
                    if !owned_ids.contains(&sid) {
                        it.borrow_mut().selected_unit_id = None;
                    }
                }
                keep.push(it);
            } else if let Some(sid) = sel {
                if let Some(tag) = gp.item_definitions.get(&itype).and_then(|d| d.consume_grant_tag.clone()) {
                    removed_tags.push((sid, tag));
                }
            }
        }
        pb.item_inventory = keep;
        for ((itype, tt), (want, req)) in &desired {
            let cur = existing_counts.get(&(*itype, *tt)).copied().unwrap_or(0);
            for _ in cur..*want {
                let mut item = crate::items::Item::new(*itype);
                item.bound_trait = Some((*tt, *req));
                pb.item_inventory.push(Rc::new(RefCell::new(item)));
            }
        }
    }
    for (sid, tag) in removed_tags {
        if let Some(u) = all_units.iter().find(|u| u.borrow().id == sid) {
            u.borrow_mut().persistent_tags.remove(&tag);
        }
    }
}

pub fn get_trait_summary(
    board_units: &[UnitRef],
    gp: Option<&crate::params::GameParams>,
) -> Vec<TraitSummary> {
    let counts = count_traits(board_units, gp);
    let defs = get_definitions(gp);
    let mut summaries = Vec::new();
    let mut ordered_counts: Vec<(&TraitType, &i32)> = counts.iter().collect();
    ordered_counts.sort_by_key(|(tt, _)| **tt);
    for (tt, count) in ordered_counts {
        let Some(def) = defs.get(tt) else { continue };
        let mut active_bp: Option<i32> = None;
        let mut next_bp: Option<i32> = None;
        for bp in &def.breakpoints {
            if *count >= bp.required_count {
                active_bp = Some(bp.required_count);
            } else if next_bp.is_none() {
                next_bp = Some(bp.required_count);
            }
        }
        summaries.push(TraitSummary {
            trait_type: *tt,
            name: def.name.clone(),
            current_count: *count,
            active_breakpoint: active_bp,
            next_breakpoint: next_bp,
            breakpoints: def.breakpoints.iter().map(|b| b.required_count).collect(),
            is_active: active_bp.is_some(),
        });
    }
    summaries.sort_by(|a, b| {
        b.is_active
            .cmp(&a.is_active)
            .then_with(|| b.current_count.cmp(&a.current_count))
    });
    summaries
}

/// Synchronize 0-slot board tokens (`TraitBreakpoint.granted_tokens`)
/// with the player's currently active trait breakpoints.
pub fn reconcile_trait_tokens(
    player: &PlayerRef,
    board: &crate::BoardRef,
    mut rng: Option<&mut crate::rng::DeterministicRandom>,
) {
    let (gp, team, board_units) = {
        let p = player.borrow();
        let units: Vec<UnitRef> = p.units_on_board.values().flatten().cloned().collect();
        (p.params.clone(), p.team, units)
    };
    let counts = count_traits(&board_units, Some(&gp));
    let active = get_active_breakpoints(&counts, Some(&gp));
    let mut desired: std::collections::BTreeMap<(TraitType, crate::types::UnitType), (i32, TokenPlacement)> =
        std::collections::BTreeMap::new();
    for (tt, (_, bp)) in &active {
        for gt in &bp.granted_tokens {
            if gt.count > 0 {
                let entry = desired.entry((*tt, gt.unit_type)).or_insert((0, gt.placement));
                entry.0 += gt.count;
                entry.1 = gt.placement;
            }
        }
    }
    // Remove excess or inactive tokens (board).
    let mut existing: std::collections::BTreeMap<(TraitType, crate::types::UnitType), Vec<UnitRef>> =
        std::collections::BTreeMap::new();
    for u in &board_units {
        let b = u.borrow();
        if let Some(bt) = b.bound_token_trait {
            existing.entry((bt, b.unit_type)).or_default().push(u.clone());
        }
    }
    let mut to_remove: Vec<UnitRef> = Vec::new();
    for (key, list) in existing.iter_mut() {
        list.sort_by_key(|u| u.borrow().id);
        let want = desired.get(key).map(|(c, _)| *c).unwrap_or(0).max(0) as usize;
        while list.len() > want {
            if let Some(extra) = list.pop() {
                to_remove.push(extra);
            }
        }
    }
    for extra in to_remove {
        let pos_opt = extra.borrow().position;
        if let Some(pos) = pos_opt {
            board.borrow_mut().remove_unit_from_cell(pos);
        }
        player.borrow_mut().remove_unit(&extra);
    }
    // Spawn missing tokens on the player's half of the board.
    for ((tt, ut), (want, placement)) in desired {
        let have = existing.get(&(tt, ut)).map(|v| v.len() as i32).unwrap_or(0);
        if have >= want {
            continue;
        }
        let (width, height, owned_positions) = {
            let b = board.borrow();
            (b.width, b.height, b.get_initial_positions(team))
        };
        let back_row = if team == Team::TEAM_1 { 0 } else { (height - 1).max(0) };
        let mut fallback: Vec<crate::Pos> = owned_positions;
        fallback.sort_by_key(|&(col, row)| ((row - back_row).abs(), col));
        for _ in have..want {
            let mut order: Vec<crate::Pos> = Vec::new();
            if placement == TokenPlacement::RandomBackCorner && width > 0 {
                let left = (0, back_row);
                let right = ((width - 1).max(0), back_row);
                let pick_right = match rng.as_deref_mut() {
                    Some(r) => r.next_int(2) == 1,
                    None => (player.borrow().player_id.unsigned_abs() % 2) == 1,
                };
                if pick_right {
                    order.push(right);
                    order.push(left);
                } else {
                    order.push(left);
                    order.push(right);
                }
            }
            for &p in &fallback {
                if !order.contains(&p) {
                    order.push(p);
                }
            }
            let tok = crate::unit::Unit::new(ut, crate::types::UnitRarity::COMMON, team, gp.clone());
            tok.borrow_mut().bound_token_trait = Some(tt);
            let mut placed = false;
            for pos in order {
                let empty = {
                    let b = board.borrow();
                    b.is_empty_cell(pos) && !b.is_planned_cell(pos)
                };
                if empty && board.borrow_mut().place_board_unit(&tok, pos) {
                    placed = true;
                    break;
                }
            }
            if !placed {
                break;
            }
        }
    }
}

/// Active Decibel mixer budget & multiplier for `player` (0 if no mixer trait is active).
pub fn active_mixer_budget(player: &PlayerRef) -> (i32, f64, Option<TraitType>) {
    let (gp, board_units) = {
        let p = player.borrow();
        (p.params.clone(), p.units_on_board.values().flatten().cloned().collect::<Vec<_>>())
    };
    let counts = count_traits(&board_units, Some(&gp));
    let active = get_active_breakpoints(&counts, Some(&gp));
    for (tt, (_, bp)) in active {
        if bp.mixer_budget > 0 {
            let mult = if bp.mixer_mult > 0.0 { bp.mixer_mult } else { 1.0 };
            return (bp.mixer_budget, mult, Some(tt));
        }
    }
    (0, 1.0, None)
}

/// Apply `Player.mixer_allocation` (`[AD, SP, AS%, Armor/MR]`) for any active mixer trait breakpoint.
/// Trait owners receive 100% × `mixer_mult`; all other allies receive 50% × `mixer_mult`.
pub fn apply_mixer_bonuses(player: &PlayerRef) {
    let board_units: Vec<UnitRef> = player
        .borrow()
        .units_on_board
        .values()
        .flatten()
        .cloned()
        .collect();
    // Always clear previous mixer buffs first so calling from CombatEngine::new is idempotent.
    for u in &board_units {
        u.borrow_mut().active_status_effects.retain(|e| e.name != "Trait:Mixer");
    }
    let (budget, mult, Some(mixer_tt)) = active_mixer_budget(player) else { return };
    let (gp, team, mut alloc) = {
        let p = player.borrow();
        (p.params.clone(), p.team, p.mixer_allocation)
    };
    for v in &mut alloc {
        *v = (*v).max(0);
    }
    let sum: i32 = alloc.iter().sum();
    if sum == 0 || sum > budget {
        // Default balanced split when unset or over-budget after dropping a tier.
        let base = budget / 4;
        let rem = budget % 4;
        alloc = [base, base, base, base];
        for i in 0..(rem as usize) {
            alloc[i] += 1;
        }
    }
    let channels: [(StatType, f64); 5] = [
        (StatType::AD, alloc[0] as f64),
        (StatType::SPELL_POWER, alloc[1] as f64),
        (StatType::ATTACK_SPEED, alloc[2] as f64 * 0.01),
        (StatType::DEFENSE, alloc[3] as f64),
        (StatType::RESISTANCE, alloc[3] as f64),
    ];
    for u in &board_units {
        if !u.borrow().is_alive() || u.borrow().is_placeable_token() {
            continue;
        }
        let is_owner = unit_traits_with_items(u, Some(&gp)).contains(&mixer_tt);
        let scale = mult * if is_owner { 1.0 } else { 0.5 };
        for (stat, val) in channels {
            if val <= 0.0 {
                continue;
            }
            let eff = crate::status::StatusEffect::create_stat_buff(
                "Trait:Mixer",
                -1,
                team,
                stat,
                val * scale,
                crate::status::StatusEffect::PERMANENT_DURATION,
                false,
                false,
            )
            .with_tags(&[StatusTag::Trait]);
            u.borrow_mut().active_status_effects.push(eff);
        }
    }
}

/// Synchronize cell-level hex overlay markers (`TraitBreakpoint.granted_hex_overlays`)
/// in `Player.hex_overlays`. Units can stand directly on these hexes.
pub fn reconcile_trait_hex_overlays(
    player: &PlayerRef,
    board: &crate::BoardRef,
    mut rng: Option<&mut crate::rng::DeterministicRandom>,
) {
    let (gp, team, board_units) = {
        let p = player.borrow();
        (p.params.clone(), p.team, p.units_on_board.values().flatten().cloned().collect::<Vec<_>>())
    };
    let counts = count_traits(&board_units, Some(&gp));
    let active = get_active_breakpoints(&counts, Some(&gp));
    let mut desired: std::collections::BTreeMap<String, (i32, TokenPlacement)> =
        std::collections::BTreeMap::new();
    for (_, (_, bp)) in &active {
        for go in &bp.granted_hex_overlays {
            if go.count > 0 {
                let e = desired.entry(go.tag.clone()).or_insert((0, go.placement));
                e.0 += go.count;
                e.1 = go.placement;
            }
        }
    }
    let mut existing: std::collections::BTreeMap<String, Vec<crate::Pos>> =
        std::collections::BTreeMap::new();
    for (&pos, tag) in &player.borrow().hex_overlays {
        existing.entry(tag.clone()).or_default().push(pos);
    }
    {
        let mut pb = player.borrow_mut();
        for (tag, list) in existing.iter_mut() {
            list.sort();
            let want = desired.get(tag).map(|(c, _)| *c).unwrap_or(0).max(0) as usize;
            while list.len() > want {
                if let Some(pos) = list.pop() {
                    pb.hex_overlays.remove(&pos);
                }
            }
        }
    }
    let (width, height, owned_positions) = {
        let b = board.borrow();
        (b.width, b.height, b.get_initial_positions(team))
    };
    let back_row = if team == Team::TEAM_1 { 0 } else { (height - 1).max(0) };
    let mut fallback = owned_positions;
    fallback.sort_by_key(|&(col, row)| ((row - back_row).abs(), col));
    for (tag, (want, placement)) in desired {
        let have = existing.get(&tag).map(|v| v.len() as i32).unwrap_or(0);
        if have >= want {
            continue;
        }
        for _ in have..want {
            let mut order: Vec<crate::Pos> = Vec::new();
            if placement == TokenPlacement::RandomBackCorner && width > 0 {
                let left = (0, back_row);
                let right = ((width - 1).max(0), back_row);
                let pick_right = match rng.as_deref_mut() {
                    Some(r) => r.next_int(2) == 1,
                    None => (player.borrow().player_id.unsigned_abs() % 2) == 1,
                };
                if pick_right {
                    order.push(right);
                    order.push(left);
                } else {
                    order.push(left);
                    order.push(right);
                }
            }
            for &p in &fallback {
                if !order.contains(&p) {
                    order.push(p);
                }
            }
            let mut pb = player.borrow_mut();
            for pos in order {
                if !pb.hex_overlays.contains_key(&pos) {
                    pb.hex_overlays.insert(pos, tag.clone());
                    break;
                }
            }
        }
    }
}
