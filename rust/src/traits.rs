use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

use crate::types::{StatType, Team};
use crate::{PlayerRef, UnitRef};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum TraitType {
    Bulwark,
    Quickblade,
    Farshot,
    Spellweave,
    Vitality,
    Aegis Aura,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum TraitBonusStat {
    ATTACK,
    DEFENSE,
    RESISTANCE,
    ATTACK_SPEED,
    SPELL_POWER,
    HEALTH,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum TraitBonusScope {
    TRAIT_OWNERS,
    ALL_TEAM,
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
}

fn default_scope() -> TraitBonusScope {
    TraitBonusScope::TRAIT_OWNERS
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraitBreakpoint {
    pub required_count: i32,
    #[serde(default)]
    pub bonuses: Vec<TraitBonus>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraitDefinition {
    pub trait_type: TraitType,
    #[serde(default)]
    pub name: String,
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

/// C# BuildTraitTooltip bonus formatting: multiplicative or sub-1 values as
/// percent, whole values as integers, ALL_TEAM scope suffixed "(team)".
pub fn format_trait_bonus(b: &TraitBonus) -> String {
    let stat_name = format!("{:?}", b.stat).replace('_', " ");
    let val = if b.is_multiplicative || (b.value != 0.0 && b.value.abs() < 1.0) {
        format!("+{:.0}%", b.value * 100.0)
    } else {
        format!("+{:.0}", b.value)
    };
    let scope = if b.scope == TraitBonusScope::ALL_TEAM { " (team)" } else { "" };
    format!("{val} {stat_name}{scope}")
}

/// Breakpoint lines for a trait-summary hover tooltip (C# BuildTraitTooltip):
/// "✔ (2) +15 DEFENSE, +15 RESISTANCE" / "○ (4) ...".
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
            let parts: Vec<String> = bp.bonuses.iter().map(format_trait_bonus).collect();
            format!("{prefix}({}) {}", bp.required_count, parts.join(", "))
        })
        .collect()
}

pub fn map_bonus_stat(stat: TraitBonusStat) -> StatType {
    match stat {
        TraitBonusStat::ATTACK => StatType::ATTACK,
        TraitBonusStat::DEFENSE => StatType::DEFENSE,
        TraitBonusStat::RESISTANCE => StatType::RESISTANCE,
        TraitBonusStat::ATTACK_SPEED => StatType::ATTACK_SPEED,
        TraitBonusStat::SPELL_POWER => StatType::SPELL_POWER,
        TraitBonusStat::HEALTH => StatType::HEALTH,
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

pub fn count_traits(
    board_units: &[UnitRef],
    gp: Option<&crate::params::GameParams>,
) -> HashMap<TraitType, i32> {
    let mut counts: HashMap<TraitType, i32> = HashMap::new();
    let mut seen: HashSet<crate::types::UnitType> = HashSet::new();
    for u in board_units {
        let (alive, ut) = {
            let b = u.borrow();
            (b.is_alive(), b.unit_type)
        };
        if !alive || !seen.insert(ut) {
            continue;
        }
        for t in crate::unit::Unit::get_traits(ut, gp) {
            *counts.entry(t).or_insert(0) += 1;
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
    // Deterministic order (enum discriminant): effect application order
    // must not depend on per-process HashMap iteration order.
    let mut ordered: Vec<(&TraitType, &i32)> = counts.iter().collect();
    ordered.sort_by_key(|(tt, _)| **tt as i32);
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
        let (id, ut) = {
            let b = u.borrow();
            (b.id, b.unit_type)
        };
        unit_traits.insert(id, crate::unit::Unit::get_traits(ut, gp).into_iter().collect());
    }

    for (trait_type, (def, breakpoint)) in &active {
        for bonus in &breakpoint.bonuses {
            for u in &unit_list {
                let id = u.borrow().id;
                let should_apply = bonus.scope == TraitBonusScope::ALL_TEAM
                    || unit_traits.get(&id).map(|s| s.contains(trait_type)).unwrap_or(false);
                if !should_apply {
                    continue;
                }
                let effect = crate::status::StatusEffect::create_stat_buff(
                    &format!("Trait:{}", def.name),
                    -1,
                    team,
                    map_bonus_stat(bonus.stat),
                    bonus.value,
                    999999,
                    bonus.is_multiplicative,
                    false,
                );
                u.borrow_mut().active_status_effects.push(effect);
            }
        }
    }
}

pub fn remove_trait_effects(units: &[UnitRef]) {
    for u in units {
        u.borrow_mut()
            .active_status_effects
            .retain(|e| !e.name.starts_with("Trait:"));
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
    }
    for u in &all_units {
        let mh = u.borrow().get_max_health();
        u.borrow_mut().current_health = mh;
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
    ordered_counts.sort_by_key(|(tt, _)| **tt as i32);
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
