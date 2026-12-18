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

/// Semantic color category for rich spell description spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanKind {
    Plain,
    Physical,
    Magic,
    True,
    Heal,
    Buff,
}

/// One styled run of text inside a rich spell description.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichSpan {
    pub text: String,
    pub kind: SpanKind,
    pub bold: bool,
}

fn is_pct_stat(stat: StatType) -> bool {
    matches!(
        stat,
        StatType::ATTACK_SPEED
            | StatType::CRIT_RATE
            | StatType::CRIT_DMG
            | StatType::DAMAGE_AMP
            | StatType::DAMAGE_REDUCTION
            | StatType::LIFE_STEAL
            | StatType::HEAL_AMP
            | StatType::MOVE_SPEED
            | StatType::MAX_MANA_PCT
            | StatType::ABILITY_DAMAGE_REDUCTION
            | StatType::DAMAGE_DEALT_REDUCTION
            | StatType::WOUND
            | StatType::ATTACK_DAMAGE_REDUCTION
            | StatType::DAMAGE_AMP_VS_TANK
            | StatType::MANA_AMP
            | StatType::ECHO_SPELL_SCALE
    )
}

fn format_spec_template_value(spec: &crate::items::EffectSpec, v: f64) -> String {
    if spec.kind == crate::items::EffectKind::GAIN_STAT
        && (spec.is_multiplicative
            || spec.pct_of_stat
            || spec.stat.map(is_pct_stat).unwrap_or(false))
    {
        format!("{}%", (v * 100.0).round() as i32)
    } else {
        (v.round() as i32).to_string()
    }
}

fn damage_type_span_kind(dt: Option<DamageType>) -> SpanKind {
    match dt {
        Some(DamageType::PHYSICAL) => SpanKind::Physical,
        Some(DamageType::TRUE) => SpanKind::True,
        Some(DamageType::MAGICAL) | None => SpanKind::Magic,
    }
}

fn stat_label(stat: StatType) -> &'static str {
    match stat {
        StatType::AD => "AD",
        StatType::DEFENSE => "Armor",
        StatType::RESISTANCE => "Magic Resist",
        StatType::ATTACK_SPEED => "Attack Speed",
        StatType::SPELL_POWER => "Spell Power",
        StatType::HEALTH => "Health",
        StatType::MANA_REGEN => "Mana Regen",
        StatType::LIFE_STEAL => "Omnivamp",
        StatType::CRIT_RATE => "Crit Chance",
        StatType::CRIT_DMG => "Crit Damage",
        StatType::DAMAGE_REDUCTION => "Durability",
        StatType::DAMAGE_AMP => "Damage Amp",
        StatType::MANA_AMP => "Mana Amp",
        StatType::HEAL_AMP => "Heal Amp",
        StatType::WOUND => "Wound",
        StatType::ATTACK_DAMAGE_REDUCTION => "AD Reduction",
        StatType::DAMAGE_AMP_VS_TANK => "Damage Amp vs Tank",
        StatType::FLAT_DAMAGE_REDUCTION => "Flat Damage Reduction",
        StatType::ATTACK_RANGE => "Attack Range",
        StatType::MOVE_SPEED => "Move Speed",
        StatType::MAX_MANA_PCT => "Max Mana",
        StatType::ABILITY_DAMAGE_REDUCTION => "Ability DR",
        StatType::DAMAGE_DEALT_REDUCTION => "Damage Reduction",
        StatType::ECHO_SPELL_SCALE => "Echo Scale",
    }
}

fn scaling_has_value(sv: &crate::params::ScalingValue) -> bool {
    sv.values().iter().any(|&v| v.abs() > 1e-9)
}

fn scaling_star_count(sv: &crate::params::ScalingValue, min_stars: usize) -> usize {
    sv.values().len().max(min_stars)
}

fn push_plain_span(out: &mut Vec<RichSpan>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.kind == SpanKind::Plain && !last.bold {
            last.text.push_str(text);
            return;
        }
    }
    out.push(RichSpan {
        text: text.to_string(),
        kind: SpanKind::Plain,
        bold: false,
    });
}

fn format_compact_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-6 {
        format!("{}", v.round() as i32)
    } else {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn push_star_breakdown_line(
    out: &mut Vec<RichSpan>,
    label: &str,
    values: &[f64],
    unit_suffix: &str,
    kind: SpanKind,
    current_star: usize,
    as_percent: bool,
) {
    if values.is_empty() {
        return;
    }
    push_plain_span(out, &format!("\n{label} = ("));
    for (i, &val) in values.iter().enumerate() {
        if i > 0 {
            push_plain_span(out, "/");
        }
        let formatted = if as_percent {
            format!("{}%", (val * 100.0).round() as i32)
        } else {
            format_compact_num(val)
        };
        out.push(RichSpan {
            text: formatted,
            kind,
            bold: i + 1 == current_star,
        });
    }
    push_plain_span(out, &format!("){unit_suffix}"));
}

/// Engine-level side effects requested during a spell cast and executed
/// immediately afterward by `CombatEngine::execute_spells` (keeps `Spell`
/// decoupled from `CombatEngine` summon/player ownership).
#[derive(Clone, Debug)]
pub enum PostSpellAction {
    SwitchForm {
        unit: UnitRef,
        form_key: Option<String>,
    },
    SummonUnit {
        owner: UnitRef,
        anchor: Option<Pos>,
        unit_type: String,
        count: i32,
        duration_secs: f64,
        max_attacks: i32,
        inherit_owner_stats: bool,
        ad_scale: f64,
        sp_scale: f64,
        hp_scale: f64,
    },
    EmitMeta {
        source: UnitRef,
        meta_kind: String,
        meta_key: Option<String>,
        meta_amount: f64,
        meta_amount_random_max: i32,
        meta_per_gold_step: i32,
        meta_max_gold_steps: i32,
        meta_require_rerolled: bool,
        meta_require_pvp: bool,
        meta_target_unit_type: Option<String>,
        meta_interval_rounds: i32,
        meta_threshold_value: f64,
        meta_threshold_step: f64,
        meta_threshold_consume: bool,
        meta_on_threshold_gold: i32,
        meta_on_threshold_component: i32,
        meta_on_threshold_emblem: i32,
        meta_on_threshold_form: Option<String>,
    },
}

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
    /// Number of top-level casts executed during the current round (reset on round_reset).
    pub cast_count: i32,
    /// Deferred engine-level actions (form switch, summons) drained by `CombatEngine`.
    pub pending_actions: Vec<PostSpellAction>,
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
            cast_count: 0,
            pending_actions: Vec::new(),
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
        let mult = b.params.star_spell_fallback_multiplier;
        let no_ext = effect.no_star_extrapolate;
        let stack_bonus = effect
            .damage_per_stack_key
            .as_deref()
            .and_then(|k| b.persistent_stacks.get(k).copied())
            .map(|stacks| stacks * effect.damage_per_stack_ad_base.at_level_with_fallback(self.level, mult, no_ext) * b.get_attack_damage() / 100.0)
            .unwrap_or(0.0);
        effect.attack_damage_base.at_level_with_fallback(self.level, mult, no_ext) * b.get_attack_damage() / 100.0
            + effect.spell_power_base.at_level_with_fallback(self.level, mult, no_ext) * b.get_spell_power() / 100.0
            + effect.max_health_ratio.at_level_with_fallback(self.level, mult, no_ext) * b.get_max_health()
            + effect.defense_ratio.at_level_with_fallback(self.level, mult, no_ext) * b.get_defense()
            + effect.resistance_ratio.at_level_with_fallback(self.level, mult, no_ext) * b.get_resistance()
            + stack_bonus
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

    fn nth_effect(&self, kind: SpellEffectKind, one_based: usize) -> Option<&SpellEffectConfig> {
        if one_based == 0 {
            return None;
        }
        self.definition
            .effects
            .iter()
            .filter(|e| e.kind == kind)
            .nth(one_based - 1)
    }

    fn effective_level(&self, unit: Option<&crate::unit::Unit>) -> i32 {
        unit.map(|u| u.level.max(1)).unwrap_or(self.level.max(1))
    }

    fn scaled_value_at(
        values_by_star: &[f64],
        base: f64,
        per_level: f64,
        level: i32,
    ) -> f64 {
        if values_by_star.is_empty() {
            Self::scaled_f(base, per_level, level)
        } else {
            let idx = (level.max(1) - 1) as usize;
            values_by_star[idx.min(values_by_star.len() - 1)]
        }
    }

    fn caster_ratio_bonus_for_unit(
        effect: &SpellEffectConfig,
        unit: Option<&crate::unit::Unit>,
        level: i32,
    ) -> f64 {
        let no_ext = effect.no_star_extrapolate;
        match unit {
            Some(u) => {
                let mult = u.params.star_spell_fallback_multiplier;
                let mut total = effect.attack_damage_base.at_level_with_fallback(level, mult, no_ext) * u.get_attack_damage() / 100.0
                    + effect.spell_power_base.at_level_with_fallback(level, mult, no_ext) * u.get_spell_power() / 100.0
                    + effect.max_health_ratio.at_level_with_fallback(level, mult, no_ext) * u.get_max_health()
                    + effect.defense_ratio.at_level_with_fallback(level, mult, no_ext) * u.get_defense()
                    + effect.resistance_ratio.at_level_with_fallback(level, mult, no_ext) * u.get_resistance();
                if effect.adaptive_higher_stat {
                    let ab = effect.adaptive_base.at_level_with_fallback(level, mult, no_ext);
                    if u.get_ad() >= u.get_spell_power() {
                        total += ab * u.get_attack_damage() / 100.0;
                    } else {
                        total += ab * u.get_spell_power() / 100.0;
                    }
                }
                total
            }
            None => {
                effect.attack_damage_base.at_level(level)
                    + effect.spell_power_base.at_level(level)
                    + if effect.adaptive_higher_stat {
                        effect.adaptive_base.at_level(level)
                    } else {
                        0.0
                    }
            }
        }
    }

    fn spec_scaled_value_for_unit(
        spec: &crate::items::EffectSpec,
        unit: Option<&crate::unit::Unit>,
        level: i32,
    ) -> f64 {
        let base = if spec.values_by_star.is_empty() {
            spec.value
        } else {
            let idx = (level.max(1) - 1) as usize;
            spec.values_by_star[idx.min(spec.values_by_star.len() - 1)]
        };
        match unit {
            Some(u) => {
                let caster_bonus = spec.attack_damage_base.at_level(level) * u.get_attack_damage() / 100.0
                    + spec.spell_power_base.at_level(level) * u.get_spell_power() / 100.0
                    + spec.max_health_ratio.at_level(level) * u.get_max_health()
                    + spec.defense_ratio.at_level(level) * u.get_defense()
                    + spec.resistance_ratio.at_level(level) * u.get_resistance();
                let pct_part = if spec.value_pct > 0.0
                    && matches!(
                        spec.kind,
                        crate::items::EffectKind::HEAL_SELF
                            | crate::items::EffectKind::SHIELD_SELF
                            | crate::items::EffectKind::DAMAGE_TARGET
                    )
                {
                    spec.value_pct * u.get_max_health()
                } else {
                    0.0
                };
                base + caster_bonus + pct_part
            }
            None => {
                base + spec.attack_damage_base.at_level(level)
                    + spec.spell_power_base.at_level(level)
            }
        }
    }

    fn effect_numeric_value(
        &self,
        e: &SpellEffectConfig,
        unit: Option<&crate::unit::Unit>,
        level: i32,
    ) -> f64 {
        let (base_field, per_level_field) = match e.kind {
            SpellEffectKind::DAMAGE => (e.base_damage, e.damage_per_level),
            SpellEffectKind::DOT => (e.damage_per_tick, e.damage_per_tick_per_level),
            _ => (e.amount, e.amount_per_level),
        };
        let raw = Self::scaled_value_at(&e.values_by_star, base_field, per_level_field, level)
            * self.spell_power
            + Self::caster_ratio_bonus_for_unit(e, unit, level);
        if e.kind == SpellEffectKind::SHIELD {
            let amp = unit.map(|u| 1.0 + u.get_heal_amp()).unwrap_or(1.0);
            raw.max(0.0) * amp
        } else {
            raw
        }
    }

    fn bonus_stat_hits_for_unit(
        effect: &SpellEffectConfig,
        unit: Option<&crate::unit::Unit>,
    ) -> i32 {
        let (Some(bonus), Some(b)) = (&effect.hits_per_bonus_stat, unit) else {
            return 0;
        };
        if bonus.step <= 0.0 || !bonus.step.is_finite() {
            return 0;
        }
        let bonus_val = match bonus.stat {
            StatType::ATTACK_SPEED => {
                let base = b.get_base_attack_speed().max(1e-6);
                (b.get_attack_speed() / base - 1.0).max(0.0)
            }
            StatType::AD => (b.get_ad() - b.base_stats.ad).max(0.0),
            StatType::SPELL_POWER => (b.get_spell_power() - b.base_stats.spell_power).max(0.0),
            StatType::DEFENSE => (b.get_defense() - b.base_stats.defense).max(0.0),
            StatType::RESISTANCE => (b.get_resistance() - b.base_stats.resistance).max(0.0),
            StatType::HEALTH => (b.get_max_health() - b.base_stats.health).max(0.0),
            _ => 0.0,
        };
        (bonus_val / bonus.step).floor().max(0.0) as i32
    }

    fn template_value(&self, key: &str, unit: Option<&crate::unit::Unit>) -> Option<String> {
        let level = self.effective_level(unit);
        if let Some(rest) = key.strip_prefix("damage_") {
            if let Ok(n) = rest.parse::<usize>() {
                let e = self.nth_effect(SpellEffectKind::DAMAGE, n)?;
                let v = self.effect_numeric_value(e, unit, level).max(0.0);
                return Some((v.round() as i32).to_string());
            }
        }
        if let Some(rest) = key.strip_prefix("effect_") {
            if let Ok(n) = rest.parse::<usize>() {
                if n >= 1 {
                    let e = self.definition.effects.get(n - 1)?;
                    let v = self.effect_numeric_value(e, unit, level);
                    return Some((v.round() as i32).to_string());
                }
            }
        }
        if let Some(rest) = key.strip_prefix("passive_") {
            let parts: Vec<&str> = rest.split('_').collect();
            let p_idx = parts.first().and_then(|s| s.parse::<usize>().ok())?;
            let e_idx = parts
                .get(1)
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(1);
            if p_idx >= 1 && e_idx >= 1 {
                let spec = self
                    .definition
                    .passives
                    .get(p_idx - 1)?
                    .effects
                    .get(e_idx - 1)?;
                let v = Self::spec_scaled_value_for_unit(spec, unit, level);
                return Some(format_spec_template_value(spec, v));
            }
        }
        if let Some(rest) = key.strip_prefix("grant_") {
            if let Ok(e_idx) = rest.parse::<usize>() {
                if e_idx >= 1 {
                    let grant = self.first_effect(SpellEffectKind::GRANT_CAUSE_EFFECTS)?;
                    let spec = grant.special_effects.first()?.effects.get(e_idx - 1)?;
                    let v = Self::spec_scaled_value_for_unit(spec, unit, level);
                    return Some(format_spec_template_value(spec, v));
                }
            }
        }
        match key {
            "damage" => {
                let e = self.first_effect(SpellEffectKind::DAMAGE)?;
                let v = self.effect_numeric_value(e, unit, level).max(0.0);
                Some((v.round() as i32).to_string())
            }
            "splash_damage" => {
                let e = self
                    .definition
                    .effects
                    .iter()
                    .find(|e| e.kind == SpellEffectKind::DAMAGE && e.splash_ratio > 0.0)?;
                let v = self.effect_numeric_value(e, unit, level).max(0.0) * e.splash_ratio;
                Some((v.round() as i32).to_string())
            }
            "hit_count" => {
                let e = self.first_effect(SpellEffectKind::DAMAGE)?;
                let hits = ((e.hit_count.at_level(level).round() as i32).max(1)
                    + Self::bonus_stat_hits_for_unit(e, unit))
                .max(1);
                Some(hits.to_string())
            }
            "bounces" => {
                let e = self
                    .definition
                    .effects
                    .iter()
                    .find(|e| e.kind == SpellEffectKind::DAMAGE && e.chain_bounces > 0)?;
                Some(Self::scaled_i(e.chain_bounces, e.chain_bounces_per_level, level).to_string())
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
                let v = self.effect_numeric_value(e, unit, level).max(0.0);
                Some((v.round() as i32).to_string())
            }
            "shield_duration" => {
                let e = self.first_effect(SpellEffectKind::SHIELD)?;
                let secs = Self::scaled_f(
                    e.duration_secs,
                    e.duration_per_level_secs,
                    level,
                );
                Some(Self::fmt_seconds(secs))
            }
            "heal_amount" => {
                let e = self.first_effect(SpellEffectKind::HEAL)?;
                let v = self.effect_numeric_value(e, unit, level).max(0.0);
                Some((v.round() as i32).to_string())
            }
            "buff_pct" => {
                let e = self.first_effect(SpellEffectKind::STAT_BUFF)?;
                let v = Self::scaled_value_at(
                    &e.values_by_star,
                    e.amount,
                    e.amount_per_level,
                    level,
                ) * 100.0;
                Some(format!("{v:.1}"))
            }
            "stun_duration" => {
                let e = self.first_effect(SpellEffectKind::STUN)?;
                let secs = Self::scaled_f(
                    e.duration_secs,
                    e.duration_per_level_secs,
                    level,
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
                let v = self.effect_numeric_value(e, unit, level).max(0.0);
                Some((v.round() as i32).to_string())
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
                    level,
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

    fn expand_template(&self, template: &str, unit: Option<&crate::unit::Unit>) -> String {
        let mut out = String::new();
        let mut rest = template;
        while let Some(start) = rest.find('{') {
            out.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            let Some(end) = after.find('}') else {
                out.push('{');
                rest = after;
                continue;
            };
            let key = &after[..end];
            if let Some(v) = self.template_value(key, unit) {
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

    /// Description generated from the spell's configured passive/active
    /// templates with live level-scaled effect values substituted.
    pub fn description(&self) -> String {
        self.render_description(None)
    }

    /// Description generated with live caster-stat scaling (AD, SP, max HP,
    /// Armor, MR, bonus AS, star level) substituted into `{placeholder}` fields.
    pub fn description_for_unit(&self, unit: &crate::unit::Unit) -> String {
        self.render_description(Some(unit))
    }

    fn template_span_kind(&self, key: &str, unit: Option<&crate::unit::Unit>) -> SpanKind {
        let adaptive_kind = |e: &SpellEffectConfig| -> SpanKind {
            if e.adaptive_higher_stat {
                if let Some(u) = unit {
                    if u.get_spell_power() > u.get_ad() {
                        return SpanKind::Magic;
                    }
                    return SpanKind::Physical;
                }
            }
            damage_type_span_kind(e.damage_type)
        };
        if let Some(rest) = key.strip_prefix("damage_") {
            if let Ok(n) = rest.parse::<usize>() {
                if let Some(e) = self.nth_effect(SpellEffectKind::DAMAGE, n) {
                    return adaptive_kind(e);
                }
            }
        }
        if let Some(rest) = key.strip_prefix("effect_") {
            if let Ok(n) = rest.parse::<usize>() {
                if n >= 1 {
                    if let Some(e) = self.definition.effects.get(n - 1) {
                        return match e.kind {
                            SpellEffectKind::DAMAGE => adaptive_kind(e),
                            SpellEffectKind::DOT => damage_type_span_kind(e.damage_type),
                            SpellEffectKind::HEAL => SpanKind::Heal,
                            SpellEffectKind::SHIELD
                            | SpellEffectKind::STAT_BUFF
                            | SpellEffectKind::GAIN_MANA => SpanKind::Buff,
                            _ => SpanKind::Plain,
                        };
                    }
                }
            }
        }
        if let Some(rest) = key.strip_prefix("passive_") {
            let parts: Vec<&str> = rest.split('_').collect();
            if let Some(p_idx) = parts.first().and_then(|s| s.parse::<usize>().ok()) {
                let e_idx = parts
                    .get(1)
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(1);
                if p_idx >= 1 && e_idx >= 1 {
                    if let Some(spec) = self
                        .definition
                        .passives
                        .get(p_idx - 1)
                        .and_then(|p| p.effects.get(e_idx - 1))
                    {
                        return match spec.kind {
                            crate::items::EffectKind::DAMAGE_TARGET => {
                                damage_type_span_kind(spec.damage_type)
                            }
                            crate::items::EffectKind::HEAL_SELF
                            | crate::items::EffectKind::HEAL_LOWEST_ALLY_PCT_DAMAGE => SpanKind::Heal,
                            crate::items::EffectKind::SHIELD_SELF
                            | crate::items::EffectKind::GAIN_STAT
                            | crate::items::EffectKind::GAIN_RANDOM_STAT
                            | crate::items::EffectKind::GAIN_MANA
                            | crate::items::EffectKind::GAIN_STAT_PER_ENEMY
                            | crate::items::EffectKind::GAIN_STAT_PER_TARGETING_ENEMY => {
                                SpanKind::Buff
                            }
                            _ => SpanKind::Plain,
                        };
                    }
                }
            }
        }
        if let Some(rest) = key.strip_prefix("grant_") {
            if let Ok(e_idx) = rest.parse::<usize>() {
                if e_idx >= 1 {
                    if let Some(spec) = self
                        .first_effect(SpellEffectKind::GRANT_CAUSE_EFFECTS)
                        .and_then(|g| g.special_effects.first())
                        .and_then(|fx| fx.effects.get(e_idx - 1))
                    {
                        return match spec.kind {
                            crate::items::EffectKind::DAMAGE_TARGET => {
                                damage_type_span_kind(spec.damage_type)
                            }
                            crate::items::EffectKind::HEAL_SELF
                            | crate::items::EffectKind::HEAL_LOWEST_ALLY_PCT_DAMAGE => SpanKind::Heal,
                            crate::items::EffectKind::SHIELD_SELF
                            | crate::items::EffectKind::GAIN_STAT
                            | crate::items::EffectKind::GAIN_RANDOM_STAT
                            | crate::items::EffectKind::GAIN_MANA
                            | crate::items::EffectKind::GAIN_STAT_PER_ENEMY
                            | crate::items::EffectKind::GAIN_STAT_PER_TARGETING_ENEMY => {
                                SpanKind::Buff
                            }
                            _ => SpanKind::Plain,
                        };
                    }
                }
            }
        }
        match key {
            "damage" => self
                .first_effect(SpellEffectKind::DAMAGE)
                .map(adaptive_kind)
                .unwrap_or(SpanKind::Magic),
            "splash_damage" => self
                .definition
                .effects
                .iter()
                .find(|e| e.kind == SpellEffectKind::DAMAGE && e.splash_ratio > 0.0)
                .map(adaptive_kind)
                .unwrap_or(SpanKind::Magic),
            "dot_damage" => self
                .first_effect(SpellEffectKind::DOT)
                .map(|e| damage_type_span_kind(e.damage_type))
                .unwrap_or(SpanKind::Magic),
            "heal_amount" => SpanKind::Heal,
            "shield_amount" | "buff_pct" | "shield_duration" | "bounces" | "hit_count" => {
                SpanKind::Buff
            }
            _ => SpanKind::Plain,
        }
    }

    fn expand_template_spans(
        &self,
        template: &str,
        unit: Option<&crate::unit::Unit>,
        out: &mut Vec<RichSpan>,
    ) {
        let mut rest = template;
        while let Some(start) = rest.find('{') {
            push_plain_span(out, &rest[..start]);
            let after = &rest[start + 1..];
            let Some(end) = after.find('}') else {
                push_plain_span(out, "{");
                rest = after;
                continue;
            };
            let key = &after[..end];
            if let Some(v) = self.template_value(key, unit) {
                let kind = self.template_span_kind(key, unit);
                out.push(RichSpan {
                    text: v,
                    kind,
                    bold: false,
                });
            } else {
                push_plain_span(out, "{");
                push_plain_span(out, key);
                push_plain_span(out, "}");
            }
            rest = &after[end + 1..];
        }
        push_plain_span(out, rest);
    }

    fn append_star_breakdowns(&self, unit: &crate::unit::Unit, out: &mut Vec<RichSpan>) {
        let cur_star = unit.level.max(1) as usize;
        let base_stars = unit.params.max_star_level.max(3) as usize;
        let fallback_mult = unit.params.star_spell_fallback_multiplier;

        let sample_scaling = |sv: &crate::params::ScalingValue, no_ext: bool| -> Vec<f64> {
            let n = scaling_star_count(sv, base_stars).max(cur_star);
            (1..=n)
                .map(|s| sv.at_level_with_fallback(s as i32, fallback_mult, no_ext))
                .collect()
        };

        // Passive breakdowns
        for p in &self.definition.passives {
            for spec in &p.effects {
                let (label, kind, as_pct_scalar) = match spec.kind {
                    crate::items::EffectKind::DAMAGE_TARGET => (
                        "Passive Damage".to_string(),
                        damage_type_span_kind(spec.damage_type),
                        false,
                    ),
                    crate::items::EffectKind::HEAL_SELF
                    | crate::items::EffectKind::HEAL_LOWEST_ALLY_PCT_DAMAGE => {
                        ("Passive Heal".to_string(), SpanKind::Heal, false)
                    }
                    crate::items::EffectKind::SHIELD_SELF => {
                        ("Passive Shield".to_string(), SpanKind::Buff, false)
                    }
                    crate::items::EffectKind::GAIN_STAT => {
                        let st = spec.stat.unwrap_or(StatType::AD);
                        let is_pct = spec.is_multiplicative || spec.pct_of_stat || is_pct_stat(st);
                        (format!("Passive {}", stat_label(st)), SpanKind::Buff, is_pct)
                    }
                    crate::items::EffectKind::GAIN_MANA => {
                        ("Passive Mana".to_string(), SpanKind::Buff, false)
                    }
                    _ => continue,
                };
                if scaling_has_value(&spec.attack_damage_base) {
                    let vals = sample_scaling(&spec.attack_damage_base, spec.no_star_extrapolate);
                    push_star_breakdown_line(out, &label, &vals, " AD", kind, cur_star, as_pct_scalar);
                }
                if scaling_has_value(&spec.spell_power_base) {
                    let vals = sample_scaling(&spec.spell_power_base, spec.no_star_extrapolate);
                    push_star_breakdown_line(out, &label, &vals, " SP", kind, cur_star, as_pct_scalar);
                }
                if scaling_has_value(&spec.max_health_ratio) {
                    let vals = sample_scaling(&spec.max_health_ratio, spec.no_star_extrapolate);
                    push_star_breakdown_line(out, &label, &vals, " Max HP", kind, cur_star, true);
                }
                if scaling_has_value(&spec.defense_ratio) {
                    let vals = sample_scaling(&spec.defense_ratio, spec.no_star_extrapolate);
                    push_star_breakdown_line(out, &label, &vals, " Armor", kind, cur_star, true);
                }
                if scaling_has_value(&spec.resistance_ratio) {
                    let vals = sample_scaling(&spec.resistance_ratio, spec.no_star_extrapolate);
                    push_star_breakdown_line(out, &label, &vals, " MR", kind, cur_star, true);
                }
                if !spec.values_by_star.is_empty() {
                    let n = spec.values_by_star.len().max(base_stars).max(cur_star);
                    let vals: Vec<f64> = (1..=n)
                        .map(|s| Self::scaled_value_at(&spec.values_by_star, spec.value, 0.0, s as i32))
                        .collect();
                    push_star_breakdown_line(out, &label, &vals, "", kind, cur_star, as_pct_scalar);
                }
            }
        }

        // Active spell effect breakdowns
        for e in &self.definition.effects {
            let (label, kind, as_pct_scalar) = match e.kind {
                SpellEffectKind::DAMAGE => {
                    let lbl = match e.target {
                        SpellEffectTarget::TARGET => "Single Target Damage",
                        _ => "Area Damage",
                    };
                    let k = if e.adaptive_higher_stat {
                        if unit.get_spell_power() > unit.get_ad() {
                            SpanKind::Magic
                        } else {
                            SpanKind::Physical
                        }
                    } else {
                        damage_type_span_kind(e.damage_type)
                    };
                    (lbl.to_string(), k, false)
                }
                SpellEffectKind::DOT => (
                    "Damage Over Time".to_string(),
                    damage_type_span_kind(e.damage_type),
                    false,
                ),
                SpellEffectKind::HEAL => ("Heal".to_string(), SpanKind::Heal, false),
                SpellEffectKind::SHIELD => ("Shield".to_string(), SpanKind::Buff, false),
                SpellEffectKind::STAT_BUFF => {
                    let st = e.stat.unwrap_or(StatType::AD);
                    let is_pct = e.is_multiplicative || is_pct_stat(st);
                    (stat_label(st).to_string(), SpanKind::Buff, is_pct)
                }
                _ => continue,
            };
            if scaling_has_value(&e.attack_damage_base) {
                let vals = sample_scaling(&e.attack_damage_base, e.no_star_extrapolate);
                push_star_breakdown_line(out, &label, &vals, " AD", kind, cur_star, as_pct_scalar);
            }
            if scaling_has_value(&e.spell_power_base) {
                let vals = sample_scaling(&e.spell_power_base, e.no_star_extrapolate);
                push_star_breakdown_line(out, &label, &vals, " SP", kind, cur_star, as_pct_scalar);
            }
            if e.adaptive_higher_stat && scaling_has_value(&e.adaptive_base) {
                let vals = sample_scaling(&e.adaptive_base, e.no_star_extrapolate);
                push_star_breakdown_line(out, &label, &vals, " AD/SP", kind, cur_star, false);
            }
            if scaling_has_value(&e.max_health_ratio) {
                let vals = sample_scaling(&e.max_health_ratio, e.no_star_extrapolate);
                push_star_breakdown_line(out, &label, &vals, " Max HP", kind, cur_star, true);
            }
            if scaling_has_value(&e.defense_ratio) {
                let vals = sample_scaling(&e.defense_ratio, e.no_star_extrapolate);
                push_star_breakdown_line(out, &label, &vals, " Armor", kind, cur_star, true);
            }
            if scaling_has_value(&e.resistance_ratio) {
                let vals = sample_scaling(&e.resistance_ratio, e.no_star_extrapolate);
                push_star_breakdown_line(out, &label, &vals, " MR", kind, cur_star, true);
            }
            if scaling_has_value(&e.target_max_health_ratio) {
                let vals = sample_scaling(&e.target_max_health_ratio, e.no_star_extrapolate);
                push_star_breakdown_line(out, &label, &vals, " Target Max HP", kind, cur_star, true);
            }
            if !e.values_by_star.is_empty() {
                let n = e.values_by_star.len().max(base_stars).max(cur_star);
                let vals: Vec<f64> = (1..=n)
                    .map(|s| Self::scaled_value_at(&e.values_by_star, 0.0, 0.0, s as i32))
                    .collect();
                push_star_breakdown_line(out, &label, &vals, "", kind, cur_star, as_pct_scalar);
            }
        }
    }

    /// Rich styled spell description with semantic colors on numeric values and
    /// per-stat star-level breakdown lines below the description (current star bolded).
    pub fn rich_description_for_unit(&self, unit: &crate::unit::Unit) -> Vec<RichSpan> {
        let mut out = Vec::new();
        let passive_tpl = self.definition.passive_description.trim();
        let active_tpl = self.definition.description.trim();
        match (passive_tpl.is_empty(), active_tpl.is_empty()) {
            (true, true) => push_plain_span(&mut out, &format!("Casts {}.", self.name)),
            (true, false) => self.expand_template_spans(active_tpl, Some(unit), &mut out),
            (false, true) => {
                push_plain_span(&mut out, "Passive: ");
                self.expand_template_spans(passive_tpl, Some(unit), &mut out);
            }
            (false, false) => {
                push_plain_span(&mut out, "Passive: ");
                self.expand_template_spans(passive_tpl, Some(unit), &mut out);
                push_plain_span(&mut out, "\nActive: ");
                self.expand_template_spans(active_tpl, Some(unit), &mut out);
            }
        }
        self.append_star_breakdowns(unit, &mut out);
        out
    }

    fn render_description(&self, unit: Option<&crate::unit::Unit>) -> String {
        let passive_tpl = self.definition.passive_description.trim();
        let active_tpl = self.definition.description.trim();
        match (passive_tpl.is_empty(), active_tpl.is_empty()) {
            (true, true) => format!("Casts {}.", self.name),
            (true, false) => self.expand_template(active_tpl, unit),
            (false, true) => format!("Passive: {}", self.expand_template(passive_tpl, unit)),
            (false, false) => format!(
                "Passive: {}\nActive: {}",
                self.expand_template(passive_tpl, unit),
                self.expand_template(active_tpl, unit)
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
            cast_count: self.cast_count,
            pending_actions: Vec::new(),
        }))
    }

    pub fn round_reset(&mut self) {
        self.target = None;
        self.target_position = None;
        self.target_range = self.definition.target.initial_range;
        self.last_chain_positions.clear();
        self.original_target = None;
        self.cast_count = 0;
        self.pending_actions.clear();
    }

    pub fn effective_cast_impact_secs(&self) -> f64 {
        self.definition.cast_impact_secs.unwrap_or(self.spell_delay_secs)
    }

    pub fn effective_cast_animation_secs(&self) -> f64 {
        self.definition
            .cast_animation_secs
            .unwrap_or_else(|| self.effective_cast_impact_secs())
    }

    pub fn effective_cast_busy_secs(&self) -> f64 {
        self.effective_cast_animation_secs() + self.definition.channel_secs
    }

    pub fn effective_mana_lock_secs(&self) -> f64 {
        self.definition
            .mana_lock_secs
            .unwrap_or_else(|| self.effective_cast_busy_secs())
    }

    pub fn mana_lock_mode(&self) -> crate::params::ManaLockMode {
        self.definition.mana_lock_mode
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
            SpellTargetKind::HIGHEST_DAMAGE_DEALT_ENEMY => {
                let st = source.borrow().team;
                let mut best: Option<(f64, i32, UnitRef)> = None;
                for u in board.borrow().all_units() {
                    let (alive, team, id, dealt) = {
                        let b = u.borrow();
                        (b.is_alive(), b.team, b.id, b.damage_dealt_this_combat)
                    };
                    if !alive || team == st {
                        continue;
                    }
                    let better = match &best {
                        None => true,
                        Some((bd, bid, _)) => {
                            dealt > *bd + 1e-9 || ((dealt - *bd).abs() <= 1e-9 && id < *bid)
                        }
                    };
                    if better {
                        best = Some((dealt, id, u));
                    }
                }
                let pick = best.map(|(_, _, u)| u);
                let ok = pick.is_some();
                self.set_target(pick);
                ok
            }
            SpellTargetKind::FARTHEST_ENEMY_IN_RANGE => {
                let Some(sp) = source.borrow().position else { return false };
                let st = source.borrow().team;
                let max_r = self.target_range.max(0) as f64;
                let mut best_in_range: Option<(f64, i32, UnitRef)> = None;
                let mut best_any: Option<(f64, i32, UnitRef)> = None;
                for u in board.borrow().all_units() {
                    let (alive, team, id, pos) = {
                        let b = u.borrow();
                        (b.is_alive(), b.team, b.id, b.position)
                    };
                    if !alive || team == st {
                        continue;
                    }
                    let Some(up) = pos else { continue };
                    let d = board.borrow().l1_distance(sp, up);
                    let better_any = match &best_any {
                        None => true,
                        Some((bd, bid, _)) => d > *bd + 1e-9 || ((d - *bd).abs() <= 1e-9 && id < *bid),
                    };
                    if better_any {
                        best_any = Some((d, id, u.clone()));
                    }
                    if max_r <= 0.0 || d <= max_r + 1e-9 {
                        let better = match &best_in_range {
                            None => true,
                            Some((bd, bid, _)) => d > *bd + 1e-9 || ((d - *bd).abs() <= 1e-9 && id < *bid),
                        };
                        if better {
                            best_in_range = Some((d, id, u));
                        }
                    }
                }
                let pick = best_in_range.or(best_any).map(|(_, _, u)| u);
                let ok = pick.is_some();
                self.set_target(pick);
                ok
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
                let primary_id = if effect.exclude_primary { Some(t.borrow().id) } else { None };
                let st = source.borrow().team;
                board
                    .borrow()
                    .units_in_l1_range(tp, effect.radius.max(0))
                    .into_iter()
                    .filter(|u| {
                        let b = u.borrow();
                        b.is_alive() && b.team != st && primary_id != Some(b.id)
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
            SpellEffectTarget::N_NEAREST_ENEMIES => {
                let Some(sp) = source.borrow().position else { return Vec::new() };
                let st = source.borrow().team;
                let primary_id = if effect.exclude_primary {
                    selected.map(|u| u.borrow().id)
                } else {
                    None
                };
                let mut candidates: Vec<(i32, f64, i32, UnitRef)> = Vec::new();
                for u in board.borrow().all_units() {
                    let (alive, team, id, pos, has_pref_mark) = {
                        let b = u.borrow();
                        let hm = effect
                            .prefer_without_mark_key
                            .as_deref()
                            .map(|k| {
                                b.active_status_effects.iter().any(|e| {
                                    e.effect_type == StatusEffectType::MARK
                                        && e.mark_key.as_deref() == Some(k)
                                        && !e.is_expired()
                                })
                            })
                            .unwrap_or(false);
                        (b.is_alive() && !(b.is_summon && b.is_untargetable()), b.team, b.id, b.position, hm)
                    };
                    if !alive || team == st || primary_id == Some(id) {
                        continue;
                    }
                    let Some(up) = pos else { continue };
                    let d = board.borrow().l1_distance(sp, up);
                    candidates.push((if has_pref_mark { 1 } else { 0 }, d, id, u));
                }
                candidates.sort_by(|a, b| {
                    a.0.cmp(&b.0)
                        .then_with(|| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                        .then_with(|| a.2.cmp(&b.2))
                });
                if effect.max_targets > 0 {
                    candidates.truncate(effect.max_targets as usize);
                }
                candidates.into_iter().map(|(_, _, _, u)| u).collect()
            }
            SpellEffectTarget::ALL_ENEMIES => {
                let st = source.borrow().team;
                let mut enemies: Vec<(i32, UnitRef)> = board
                    .borrow()
                    .all_units()
                    .into_iter()
                    .filter_map(|u| {
                        let (alive, team, id) = {
                            let b = u.borrow();
                            (b.is_alive() && !(b.is_summon && b.is_untargetable()), b.team, b.id)
                        };
                        if alive && team != st {
                            Some((id, u))
                        } else {
                            None
                        }
                    })
                    .collect();
                enemies.sort_by_key(|(id, _)| *id);
                enemies.into_iter().map(|(_, u)| u).collect()
            }
            SpellEffectTarget::N_NEAREST_ALLIES => {
                let Some(sp) = source.borrow().position else { return Vec::new() };
                let (st, sid) = {
                    let b = source.borrow();
                    (b.team, b.id)
                };
                let mut candidates: Vec<(f64, i32, UnitRef)> = Vec::new();
                for u in board.borrow().all_units() {
                    let (alive, team, id, pos) = {
                        let b = u.borrow();
                        (b.is_alive(), b.team, b.id, b.position)
                    };
                    if !alive || team != st || (!effect.include_caster && id == sid) {
                        continue;
                    }
                    let Some(up) = pos else { continue };
                    let d = board.borrow().l1_distance(sp, up);
                    candidates.push((d, id, u));
                }
                candidates.sort_by(|a, b| {
                    a.0.partial_cmp(&b.0)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.1.cmp(&b.1))
                });
                if effect.max_targets > 0 {
                    candidates.truncate(effect.max_targets as usize);
                }
                candidates.into_iter().map(|(_, _, u)| u).collect()
            }
            SpellEffectTarget::ENEMIES_IN_CONE => {
                let Some(sp) = source.borrow().position else { return Vec::new() };
                let st = source.borrow().team;
                let primary_id = if effect.exclude_primary {
                    selected.map(|u| u.borrow().id)
                } else {
                    None
                };
                let (dx, dy) = selected
                    .and_then(|t| t.borrow().position)
                    .map(|tp| ((tp.0 - sp.0) as f64, (tp.1 - sp.1) as f64))
                    .unwrap_or((1.0, 0.0));
                let dir_len = (dx * dx + dy * dy).sqrt().max(1e-6);
                let (ux, uy) = (dx / dir_len, dy / dir_len);
                let half_angle_rad = (effect.cone_angle_deg.clamp(1.0, 360.0) * 0.5).to_radians();
                let cos_lim = half_angle_rad.cos();
                let max_r = effect.radius.max(1) as f64;
                let mut out: Vec<(i32, UnitRef)> = Vec::new();
                for u in board.borrow().all_units() {
                    let (alive, team, id, pos) = {
                        let b = u.borrow();
                        (b.is_alive(), b.team, b.id, b.position)
                    };
                    if !alive || team == st || primary_id == Some(id) {
                        continue;
                    }
                    let Some(up) = pos else { continue };
                    let d = board.borrow().l1_distance(sp, up);
                    if d > max_r + 1e-9 {
                        continue;
                    }
                    let (vx, vy) = ((up.0 - sp.0) as f64, (up.1 - sp.1) as f64);
                    let vlen = (vx * vx + vy * vy).sqrt();
                    if vlen < 1e-6 || (vx * ux + vy * uy) / vlen >= cos_lim - 1e-6 {
                        out.push((id, u));
                    }
                }
                out.sort_by_key(|(id, _)| *id);
                out.into_iter().map(|(_, u)| u).collect()
            }
            SpellEffectTarget::ENEMIES_IN_LINE => {
                let Some(sp) = source.borrow().position else { return Vec::new() };
                let st = source.borrow().team;
                let (dx, dy) = selected
                    .and_then(|t| t.borrow().position)
                    .map(|tp| ((tp.0 - sp.0) as f64, (tp.1 - sp.1) as f64))
                    .unwrap_or((1.0, 0.0));
                let dir_len = (dx * dx + dy * dy).sqrt().max(1e-6);
                let (ux, uy) = (dx / dir_len, dy / dir_len);
                let max_r = if effect.radius > 0 { effect.radius as f64 } else { 12.0 };
                let width = effect.line_width.max(0.5);
                let mut out: Vec<(f64, i32, UnitRef)> = Vec::new();
                for u in board.borrow().all_units() {
                    let (alive, team, id, pos) = {
                        let b = u.borrow();
                        (b.is_alive(), b.team, b.id, b.position)
                    };
                    if !alive || team == st {
                        continue;
                    }
                    let Some(up) = pos else { continue };
                    let (vx, vy) = ((up.0 - sp.0) as f64, (up.1 - sp.1) as f64);
                    let proj = vx * ux + vy * uy;
                    let perp = (vx * uy - vy * ux).abs();
                    if proj >= -0.1 && proj <= max_r + 0.5 && perp <= width {
                        out.push((proj, id, u));
                    }
                }
                out.sort_by(|a, b| {
                    a.0.partial_cmp(&b.0)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.1.cmp(&b.1))
                });
                out.into_iter().map(|(_, _, u)| u).collect()
            }
            SpellEffectTarget::ENEMIES_IN_BEST_LINE => {
                let Some(sp) = source.borrow().position else { return Vec::new() };
                let st = source.borrow().team;
                let enemies: Vec<(i32, Pos, f64, UnitRef)> = board
                    .borrow()
                    .all_units()
                    .into_iter()
                    .filter_map(|u| {
                        let b = u.borrow();
                        if b.is_alive() && b.team != st {
                            b.position.map(|p| (b.id, p, b.current_health, u.clone()))
                        } else {
                            None
                        }
                    })
                    .collect();
                if enemies.is_empty() {
                    return Vec::new();
                }
                let max_r = if effect.radius > 0 { effect.radius as f64 } else { 12.0 };
                let width = effect.line_width.max(0.85);
                let mut best_hits: Vec<(f64, i32, UnitRef)> = Vec::new();
                let mut best_key: (usize, i32) = (0, i32::MAX);
                for &(cand_id, cand_pos, _, _) in &enemies {
                    let (dx, dy) = ((cand_pos.0 - sp.0) as f64, (cand_pos.1 - sp.1) as f64);
                    let dlen = (dx * dx + dy * dy).sqrt().max(1e-6);
                    let (ux, uy) = (dx / dlen, dy / dlen);
                    let mut hits: Vec<(f64, i32, UnitRef)> = Vec::new();
                    for (eid, epos, ehp, eu) in &enemies {
                        let (vx, vy) = ((epos.0 - sp.0) as f64, (epos.1 - sp.1) as f64);
                        let proj = vx * ux + vy * uy;
                        let perp = (vx * uy - vy * ux).abs();
                        if proj >= -0.1 && proj <= max_r + 0.5 && perp <= width {
                            hits.push((*ehp, *eid, eu.clone()));
                        }
                    }
                    let key = (hits.len(), cand_id);
                    if key.0 > best_key.0 || (key.0 == best_key.0 && key.1 < best_key.1) {
                        best_key = key;
                        best_hits = hits;
                    }
                }
                // Sort by highest current health desc, then id asc for deterministic top-N/skip-N splits.
                best_hits.sort_by(|a, b| {
                    b.0.partial_cmp(&a.0)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.1.cmp(&b.1))
                });
                let skip = effect.skip_targets.max(0) as usize;
                let mut sliced: Vec<UnitRef> = best_hits.into_iter().skip(skip).map(|(_, _, u)| u).collect();
                if effect.max_targets > 0 {
                    sliced.truncate(effect.max_targets as usize);
                }
                sliced
            }
            SpellEffectTarget::ENEMIES_IN_X_SHAPE => {
                let Some(t) = selected else { return Vec::new() };
                let Some(tp) = t.borrow().position else { return Vec::new() };
                let st = source.borrow().team;
                let primary_id = if effect.exclude_primary { Some(t.borrow().id) } else { None };
                let max_r = effect.radius.max(2);
                let mut out: Vec<(i32, UnitRef)> = Vec::new();
                for u in board.borrow().all_units() {
                    let (alive, team, id, pos) = {
                        let b = u.borrow();
                        (b.is_alive(), b.team, b.id, b.position)
                    };
                    if !alive || team == st || primary_id == Some(id) {
                        continue;
                    }
                    let Some(up) = pos else { continue };
                    let dr = (up.0 - tp.0).abs();
                    let dc = (up.1 - tp.1).abs();
                    // Diagonal arms (dr == dc) or immediate cross within arm length.
                    if dr <= max_r && dc <= max_r && (dr == dc || (dr == 0 && dc <= 1) || (dc == 0 && dr <= 1)) {
                        out.push((id, u));
                    }
                }
                out.sort_by_key(|(id, _)| *id);
                out.into_iter().map(|(_, u)| u).collect()
            }
            SpellEffectTarget::ENEMY_BEHIND_LEAST_ITEMS => {
                let Some(sp) = source.borrow().position else { return Vec::new() };
                let st = source.borrow().team;
                let (primary_id, primary_dist) = selected
                    .and_then(|t| {
                        let b = t.borrow();
                        b.position.map(|tp| (Some(b.id), board.borrow().l1_distance(sp, tp)))
                    })
                    .unwrap_or((None, 0.0));
                let mut behind: Vec<(usize, f64, i32, UnitRef)> = Vec::new();
                let mut fallback: Vec<(usize, f64, i32, UnitRef)> = Vec::new();
                for u in board.borrow().all_units() {
                    let (alive, team, id, pos, items) = {
                        let b = u.borrow();
                        (b.is_alive(), b.team, b.id, b.position, b.equipped_items.len())
                    };
                    if !alive || team == st || primary_id == Some(id) {
                        continue;
                    }
                    let Some(up) = pos else { continue };
                    let d = board.borrow().l1_distance(sp, up);
                    if d > primary_dist + 1e-9 {
                        behind.push((items, d, id, u));
                    } else {
                        fallback.push((items, d, id, u));
                    }
                }
                let pool = if !behind.is_empty() { &mut behind } else { &mut fallback };
                pool.sort_by(|a, b| {
                    a.0.cmp(&b.0)
                        .then_with(|| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                        .then_with(|| a.2.cmp(&b.2))
                });
                pool.first().map(|(_, _, _, u)| vec![u.clone()]).unwrap_or_default()
            }
            SpellEffectTarget::ENEMIES_WITH_MARK => {
                let Some(key) = effect.mark_key.as_deref() else { return Vec::new() };
                let st = source.borrow().team;
                let mut out: Vec<(i32, UnitRef)> = board
                    .borrow()
                    .all_units()
                    .into_iter()
                    .filter_map(|u| {
                        let b = u.borrow();
                        let has = b.active_status_effects.iter().any(|e| {
                            e.effect_type == StatusEffectType::MARK
                                && e.mark_key.as_deref() == Some(key)
                                && !e.is_expired()
                        });
                        if b.is_alive() && b.team != st && has {
                            Some((b.id, u.clone()))
                        } else {
                            None
                        }
                    })
                    .collect();
                out.sort_by_key(|(id, _)| *id);
                out.into_iter().map(|(_, u)| u).collect()
            }
            SpellEffectTarget::ALL_ALLIES => {
                let (st, sid) = {
                    let b = source.borrow();
                    (b.team, b.id)
                };
                let mut allies: Vec<(i32, UnitRef)> = board
                    .borrow()
                    .all_units()
                    .into_iter()
                    .filter_map(|u| {
                        let b = u.borrow();
                        if b.is_alive()
                            && !(b.is_summon && b.is_untargetable())
                            && b.team == st
                            && (effect.include_caster || b.id != sid)
                        {
                            Some((b.id, u.clone()))
                        } else {
                            None
                        }
                    })
                    .collect();
                allies.sort_by_key(|(id, _)| *id);
                allies.into_iter().map(|(_, u)| u).collect()
            }
            SpellEffectTarget::ENEMIES_IN_ROW => {
                let st = source.borrow().team;
                let anchor_row = selected
                    .and_then(|u| u.borrow().position)
                    .or_else(|| source.borrow().position)
                    .map(|p| p.0);
                let Some(row) = anchor_row else { return Vec::new() };
                let mut enemies: Vec<(i32, i32, UnitRef)> = board
                    .borrow()
                    .all_units()
                    .into_iter()
                    .filter_map(|u| {
                        let b = u.borrow();
                        let pos = b.position?;
                        if b.is_alive()
                            && !(b.is_summon && b.is_untargetable())
                            && b.team != st
                            && pos.0 == row
                        {
                            Some((pos.1, b.id, u.clone()))
                        } else {
                            None
                        }
                    })
                    .collect();
                enemies.sort_by_key(|(col, id, _)| (*col, *id));
                enemies.into_iter().map(|(_, _, u)| u).collect()
            }
        }
    }

    fn bonus_stat_hits(effect: &SpellEffectConfig, source: &UnitRef) -> i32 {
        let Some(bonus) = &effect.hits_per_bonus_stat else {
            return 0;
        };
        if bonus.step <= 0.0 || !bonus.step.is_finite() {
            return 0;
        }
        let b = source.borrow();
        let bonus_val = match bonus.stat {
            StatType::ATTACK_SPEED => {
                let base = b.get_base_attack_speed().max(1e-6);
                (b.get_attack_speed() / base - 1.0).max(0.0)
            }
            StatType::AD => (b.get_ad() - b.base_stats.ad).max(0.0),
            StatType::SPELL_POWER => (b.get_spell_power() - b.base_stats.spell_power).max(0.0),
            StatType::DEFENSE => (b.get_defense() - b.base_stats.defense).max(0.0),
            StatType::RESISTANCE => (b.get_resistance() - b.base_stats.resistance).max(0.0),
            StatType::HEALTH => (b.get_max_health() - b.base_stats.health).max(0.0),
            _ => 0.0,
        };
        (bonus_val / bonus.step).floor().max(0.0) as i32
    }

    fn apply_mark_to_unit(
        &self,
        unit: &UnitRef,
        spell_name: &str,
        mark_key: &str,
        src_id: i32,
        src_team: crate::types::Team,
        duration: i32,
        add_stacks: i32,
        max_stacks: i32,
        stacking: bool,
        tags: &[StatusTag],
        frame_number: i32,
    ) {
        if !unit.borrow().is_alive() {
            return;
        }
        let mut u = unit.borrow_mut();
        if let Some(existing) = u.active_status_effects.iter_mut().find(|e| {
            e.effect_type == StatusEffectType::MARK
                && e.mark_key.as_deref() == Some(mark_key)
                && e.source_unit_id == src_id
        }) {
            if stacking {
                let next = existing.stack_count + add_stacks.max(1);
                existing.stack_count = if max_stacks > 0 {
                    next.min(max_stacks)
                } else {
                    next
                };
            } else {
                existing.stack_count = add_stacks.max(1);
            }
            existing.set_duration(duration);
            existing.applied_frame = frame_number;
            existing.add_tags(tags);
            return;
        }
        let stacks = if max_stacks > 0 {
            add_stacks.max(1).min(max_stacks)
        } else {
            add_stacks.max(1)
        };
        let mut mark = StatusEffect::create_mark(
            spell_name, mark_key, src_id, src_team, duration, stacks,
        )
        .with_tags(tags);
        mark.applied_frame = frame_number;
        u.active_status_effects.push(mark);
    }

    #[allow(clippy::too_many_arguments)]
    fn deal_damage_hit(
        &mut self,
        effect: &SpellEffectConfig,
        target: &UnitRef,
        mut hit_damage: f64,
        dmg_type: DamageType,
        crit: bool,
        source: &UnitRef,
        board: &BoardRef,
        selected: Option<&UnitRef>,
        frame_number: i32,
        crit_rate: f64,
        crit_dmg: f64,
        can_crit: bool,
        is_crit_roll: bool,
        scale: f64,
        grant_fx_cursor: &mut i32,
        killed_primary: &mut bool,
    ) -> f64 {
        let (src_id, src_team, engine_fps) = {
            let b = source.borrow();
            (b.id, b.team, b.params.engine_fps)
        };
        let spell_name = self.name.clone();
        // 1. Optional mark-stack damage amplification.
        if effect.damage_amp_per_mark_stacks > 0.0 {
            if let Some(key) = effect.mark_key.as_deref() {
                let stacks: i32 = target
                    .borrow()
                    .active_status_effects
                    .iter()
                    .filter(|e| {
                        e.effect_type == StatusEffectType::MARK
                            && e.mark_key.as_deref() == Some(key)
                            && !e.is_expired()
                    })
                    .map(|e| e.stack_count)
                    .sum();
                let step = effect.mark_stack_step.max(1);
                let steps = (stacks / step) as f64;
                if steps > 0.0 {
                    hit_damage *= 1.0 + steps * effect.damage_amp_per_mark_stacks;
                }
            }
        }
        // 2. Optional mark detonation (consume mark for bonus damage; else apply mark).
        let mut detonated = false;
        if effect.mark_detonate_multiplier > 0.0 {
            if let Some(key) = effect.mark_key.as_deref() {
                let had_mark = {
                    let mut tb = target.borrow_mut();
                    let before = tb.active_status_effects.len();
                    tb.active_status_effects.retain(|e| {
                        !(e.effect_type == StatusEffectType::MARK
                            && e.mark_key.as_deref() == Some(key)
                            && !e.is_expired())
                    });
                    tb.active_status_effects.len() < before
                };
                if had_mark {
                    hit_damage *= effect.mark_detonate_multiplier;
                    detonated = true;
                } else {
                    let duration_secs = Self::scaled_f(
                        effect.duration_secs,
                        effect.duration_per_level_secs,
                        self.level,
                    );
                    let duration = crate::params::duration_seconds_to_frames_at_fps(
                        duration_secs,
                        engine_fps,
                    );
                    let tags = self.effect_tags(&[StatusTag::Debuff, StatusTag::Mark], &effect.tags);
                    self.apply_mark_to_unit(
                        target, &spell_name, key, src_id, src_team, duration, 1,
                        effect.max_stacks, false, &tags, frame_number,
                    );
                }
            }
        }

        let was_alive = target.borrow().is_alive();
        let target_pos = target.borrow().position;
        if effect.damage_falloff_per_hex > 0.0 {
            let epicenter = selected
                .and_then(|s| s.borrow().position)
                .or_else(|| source.borrow().position);
            if let (Some(ep), Some(tp)) = (epicenter, target_pos) {
                let dist = board.borrow().l1_distance(ep, tp);
                let mult = (1.0 - dist * effect.damage_falloff_per_hex).max(0.10);
                hit_damage *= mult;
            }
        }
        if effect.vs_role_amp > 0.0 {
            if let Some(role) = effect.vs_role_amp_role.as_deref() {
                let tb = target.borrow();
                if tb.params.unit_has_role(&tb.unit_type, role) {
                    hit_damage *= 1.0 + effect.vs_role_amp;
                }
            }
        }
        let hp_ratio = effect.target_max_health_ratio.at_level(self.level);
        if hp_ratio > 0.0 {
            let sp_mult = if effect.scale_target_hp_by_sp {
                source.borrow().get_spell_power() / 100.0
            } else {
                1.0
            };
            hit_damage += hp_ratio * target.borrow().get_max_health() * sp_mult * scale;
        }
        let dmg = Damage {
            value: hit_damage,
            frame_number,
            dmg_type: Some(dmg_type),
            crit,
            spell_name: Some(spell_name.clone()),
            origin: DamageOrigin::Spell,
            armor_pen_pct: effect.armor_pen_pct,
            mr_pen_pct: effect.mr_pen_pct,
            ..Damage::new(hit_damage, frame_number)
        };
        let mut actual = crate::unit::Unit::take_damage(target, dmg, Some(source), &spell_name);

        // Optional execute threshold check after hit damage.
        let exec_base = effect.execute_threshold_pct.at_level(self.level);
        let exec_sp = effect.execute_threshold_sp_scale.at_level(self.level);
        if (exec_base > 0.0 || exec_sp > 0.0) && target.borrow().is_alive() {
            let thresh = (exec_base + exec_sp * source.borrow().get_spell_power() / 100.0).clamp(0.0, 0.99);
            let (cur, max_hp) = {
                let tb = target.borrow();
                (tb.current_health, tb.get_max_health())
            };
            if max_hp > 0.0 && cur / max_hp <= thresh {
                let exec_dmg = Damage {
                    value: cur + 1.0,
                    frame_number,
                    dmg_type: Some(DamageType::TRUE),
                    spell_name: Some(spell_name.clone()),
                    origin: DamageOrigin::Spell,
                    ..Damage::new(cur + 1.0, frame_number)
                };
                actual += crate::unit::Unit::take_damage(target, exec_dmg, Some(source), &spell_name);
            }
        }

        // 3. Per-hit nested effects (e.g. Armor/MR shred per hit, or applying a mark stack per missile).
        for sub in &effect.on_hit_effects {
            self.apply_single_effect(
                sub, source, board, Some(target), frame_number,
                crit_rate, crit_dmg, can_crit, is_crit_roll, scale,
                grant_fx_cursor, killed_primary,
            );
        }
        // 4. Detonation nested effects.
        if detonated {
            for sub in &effect.on_detonate_effects {
                self.apply_single_effect(
                    sub, source, board, Some(target), frame_number,
                    crit_rate, crit_dmg, can_crit, is_crit_roll, scale,
                    grant_fx_cursor, killed_primary,
                );
            }
        }
        // 5. On-kill effects & overkill spillover.
        if was_alive && !target.borrow().is_alive() {
            if selected.is_some_and(|s| Rc::ptr_eq(s, target)) {
                *killed_primary = true;
            }
            for sub in &effect.on_kill_effects {
                if sub.require_mark_detonated && !detonated {
                    continue;
                }
                self.apply_single_effect(
                    sub, source, board, Some(target), frame_number,
                    crit_rate, crit_dmg, can_crit, is_crit_roll, scale,
                    grant_fx_cursor, killed_primary,
                );
            }
            if effect.excess_damage_targets > 0 {
                let excess = (hit_damage - actual).max(0.0);
                if excess > 0.0 {
                    if let Some(tp) = target_pos {
                        let st = source.borrow().team;
                        let mut spill: Vec<(f64, i32, UnitRef)> = Vec::new();
                        for u in board.borrow().all_units() {
                            let (alive, team, id, pos) = {
                                let b = u.borrow();
                                (b.is_alive(), b.team, b.id, b.position)
                            };
                            if !alive || team == st {
                                continue;
                            }
                            let Some(up) = pos else { continue };
                            let d = board.borrow().l1_distance(tp, up);
                            spill.push((d, id, u));
                        }
                        spill.sort_by(|a, b| {
                            a.0.partial_cmp(&b.0)
                                .unwrap_or(std::cmp::Ordering::Equal)
                                .then_with(|| a.1.cmp(&b.1))
                        });
                        spill.truncate(effect.excess_damage_targets as usize);
                        if !spill.is_empty() {
                            let share = excess / spill.len() as f64;
                            for (_, _, su) in spill {
                                if !su.borrow().is_alive() {
                                    continue;
                                }
                                let mut rem_excess = share;
                                let mut cur_target = su;
                                for _chain_step in 0..8 {
                                    if !cur_target.borrow().is_alive() || rem_excess <= 0.0 {
                                        break;
                                    }
                                    let cpos = cur_target.borrow().position;
                                    let sdmg = Damage {
                                        value: rem_excess,
                                        frame_number,
                                        dmg_type: Some(dmg_type),
                                        crit,
                                        spell_name: Some(spell_name.clone()),
                                        origin: DamageOrigin::Spell,
                                        ..Damage::new(rem_excess, frame_number)
                                    };
                                    let dealt = crate::unit::Unit::take_damage(&cur_target, sdmg, Some(source), &spell_name);
                                    if !effect.excess_damage_chain || cur_target.borrow().is_alive() {
                                        break;
                                    }
                                    rem_excess = (rem_excess - dealt).max(0.0);
                                    let Some(cp) = cpos else { break };
                                    let next = board
                                        .borrow()
                                        .all_units()
                                        .into_iter()
                                        .filter_map(|u| {
                                            let b = u.borrow();
                                            if b.is_alive() && b.team != st {
                                                b.position.map(|p| (board.borrow().l1_distance(cp, p), b.id, u.clone()))
                                            } else {
                                                None
                                            }
                                        })
                                        .min_by(|a, b| {
                                            a.0.partial_cmp(&b.0)
                                                .unwrap_or(std::cmp::Ordering::Equal)
                                                .then_with(|| a.1.cmp(&b.1))
                                        })
                                        .map(|(_, _, u)| u);
                                    let Some(nu) = next else { break };
                                    cur_target = nu;
                                }
                            }
                        }
                    }
                }
            }
        }
        actual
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
        self.execute_with_scale(
            source,
            board,
            frame_number,
            crit_rate,
            crit_dmg,
            can_crit,
            crit_roll,
            1.0,
            0,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_with_scale(
        &mut self,
        source: &UnitRef,
        board: &BoardRef,
        frame_number: i32,
        crit_rate: f64,
        crit_dmg: f64,
        can_crit: bool,
        crit_roll: f64,
        scale: f64,
        recast_depth: i32,
    ) {
        let is_crit_roll = can_crit && crit_roll < crit_rate;
        let selected = self.target_unit();
        let effects = self.definition.effects.clone();
        let has_chain = effects
            .iter()
            .any(|e| e.kind == SpellEffectKind::DAMAGE && (e.chain_bounces > 0 || e.chain_bounces_per_level > 0));
        if has_chain {
            self.last_chain_positions.clear();
        }

        if recast_depth == 0 {
            self.cast_count += 1;
        }
        let mut grant_fx_cursor: i32 = 0;
        let mut killed_primary = false;
        let mut recast_scale = 0.0_f64;
        for effect in &effects {
            if effect.only_first_cast && self.cast_count != 1 {
                continue;
            }
            if effect.only_after_first_cast && self.cast_count <= 1 {
                continue;
            }
            if effect.min_cast_count > 0 && self.cast_count < effect.min_cast_count {
                continue;
            }
            if effect.max_cast_count > 0 && self.cast_count > effect.max_cast_count {
                continue;
            }
            if effect.cast_parity == 1 && self.cast_count % 2 == 0 {
                continue;
            }
            if effect.cast_parity == 2 && self.cast_count % 2 != 0 {
                continue;
            }
            if effect.every_nth_cast > 0 && self.cast_count % effect.every_nth_cast != 0 {
                continue;
            }
            if effect.skip_on_nth_cast > 0 && self.cast_count % effect.skip_on_nth_cast == 0 {
                continue;
            }
            {
                let sb = source.borrow();
                if let Some(req) = &effect.require_form {
                    if sb.active_form.as_deref() != Some(req.as_str()) {
                        continue;
                    }
                }
                if let Some(forbid) = &effect.require_not_form {
                    if sb.active_form.as_deref() == Some(forbid.as_str()) {
                        continue;
                    }
                }
                if effect.require_summon && !sb.is_summon {
                    continue;
                }
                if effect.require_not_summon && sb.is_summon {
                    continue;
                }
                if let Some(req_trait) = &effect.require_trait {
                    let tier = sb.active_trait_tiers.get(req_trait.as_str()).copied().unwrap_or(0);
                    let min_tier = effect.require_trait_tier.max(1);
                    if tier < min_tier {
                        continue;
                    }
                }
                if let Some(forbid_trait) = &effect.forbid_trait {
                    let tier = sb.active_trait_tiers.get(forbid_trait.as_str()).copied().unwrap_or(0);
                    if tier >= 1 {
                        continue;
                    }
                }
                if let Some(req_tag) = &effect.require_unit_tag {
                    if !sb.persistent_tags.contains(req_tag.as_str()) {
                        continue;
                    }
                }
                if let Some(forbid_tag) = &effect.forbid_unit_tag {
                    if sb.persistent_tags.contains(forbid_tag.as_str()) {
                        continue;
                    }
                }
                if let Some(req_flag) = &effect.require_player_flag {
                    if !sb.active_player_flags.contains(req_flag.as_str()) {
                        continue;
                    }
                }
                if let Some(forbid_flag) = &effect.forbid_player_flag {
                    if sb.active_player_flags.contains(forbid_flag.as_str()) {
                        continue;
                    }
                }
                if effect.require_hp_above_pct > 0.0 {
                    let mh = sb.get_max_health().max(1.0);
                    if sb.current_health / mh <= effect.require_hp_above_pct {
                        continue;
                    }
                }
            }
            if effect.cast_mod > 0 {
                let rem = (self.cast_count.saturating_sub(1)) % effect.cast_mod;
                if rem != effect.cast_mod_rem {
                    continue;
                }
            }
            if effect.on_kill_recast_scale > 0.0 {
                recast_scale = effect.on_kill_recast_scale;
            }
            self.apply_single_effect(
                effect,
                source,
                board,
                selected.as_ref(),
                frame_number,
                crit_rate,
                crit_dmg,
                can_crit,
                is_crit_roll,
                scale,
                &mut grant_fx_cursor,
                &mut killed_primary,
            );
        }

        if recast_depth == 0 {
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

        if recast_scale > 0.0
            && killed_primary
            && recast_depth < 8
            && source.borrow().is_alive()
            && self.prepare(source, board)
        {
            self.execute_with_scale(
                source,
                board,
                frame_number,
                crit_rate,
                crit_dmg,
                can_crit,
                crit_roll,
                scale * recast_scale,
                recast_depth + 1,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_single_effect(
        &mut self,
        effect: &SpellEffectConfig,
        source: &UnitRef,
        board: &BoardRef,
        selected: Option<&UnitRef>,
        frame_number: i32,
        crit_rate: f64,
        crit_dmg: f64,
        can_crit: bool,
        is_crit_roll: bool,
        scale: f64,
        grant_fx_cursor: &mut i32,
        killed_primary: &mut bool,
    ) {
        let (src_id, src_team, src_pos, engine_fps) = {
            let b = source.borrow();
            (b.id, b.team, b.position, b.params.engine_fps)
        };
        let spell_name = self.name.clone();
        let crit = effect.can_crit && is_crit_roll;
        match effect.kind {
            SpellEffectKind::DAMAGE => {
                let dmg_type = if effect.adaptive_higher_stat {
                    let sb = source.borrow();
                    if sb.get_spell_power() > sb.get_ad() {
                        DamageType::MAGICAL
                    } else {
                        DamageType::PHYSICAL
                    }
                } else {
                    effect.damage_type.unwrap_or(DamageType::MAGICAL)
                };
                let adaptive_bonus = if effect.adaptive_higher_stat {
                    let sb = source.borrow();
                    let ab = effect.adaptive_base.at_level_with_fallback(
                        self.level,
                        source.borrow().params.star_spell_fallback_multiplier,
                        effect.no_star_extrapolate,
                    );
                    if sb.get_spell_power() > sb.get_ad() {
                        ab * sb.get_spell_power() / 100.0
                    } else {
                        ab * sb.get_attack_damage() / 100.0
                    }
                } else {
                    0.0
                };
                let mut base_damage =
                    (Self::scaled_value(self, &effect.values_by_star, effect.base_damage, effect.damage_per_level)
                        * self.spell_power
                        + self.caster_ratio_bonus(effect, source)
                        + adaptive_bonus)
                        .max(0.0)
                        * scale;
                if crit {
                    base_damage *= crit_dmg;
                }
                let mut total_damage_dealt = 0.0;
                if effect.chain_bounces > 0 || effect.chain_bounces_per_level > 0 {
                    let Some(tgt) = selected.cloned() else { return };
                    if !tgt.borrow().is_alive() {
                        return;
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
                    total_damage_dealt += self.deal_damage_hit(
                        effect, &tgt, current_damage, dmg_type, crit, source, board,
                        selected, frame_number, crit_rate, crit_dmg, can_crit, is_crit_roll,
                        scale, grant_fx_cursor, killed_primary,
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
                        let last_id = last_hit.borrow().id;
                        let mut next: Option<UnitRef> = None;
                        let mut best_key: Option<(i32, u64, i32)> = None;
                        for u in &enemies {
                            let (alive, id, pos) = {
                                let b = u.borrow();
                                (b.is_alive(), b.id, b.position)
                            };
                            if !alive {
                                continue;
                            }
                            if effect.chain_allow_repeat {
                                if id == last_id {
                                    continue;
                                }
                            } else if hit.contains(&id) {
                                continue;
                            }
                            let Some(pos) = pos else { continue };
                            let d = board.borrow().l1_distance(last_pos, pos);
                            let hits_so_far = if effect.chain_prioritize_least_hit {
                                source
                                    .borrow()
                                    .combat_hit_counts
                                    .get(&id)
                                    .copied()
                                    .unwrap_or(0)
                            } else {
                                0
                            };
                            let key = (hits_so_far, d.to_bits(), id);
                            if best_key.map(|bk| key < bk).unwrap_or(true) {
                                best_key = Some(key);
                                next = Some(u.clone());
                            }
                        }
                        if next.is_none() && effect.chain_allow_repeat && last_hit.borrow().is_alive() {
                            next = Some(last_hit.clone());
                        }
                        let Some(next) = next else { break };
                        total_damage_dealt += self.deal_damage_hit(
                            effect, &next, current_damage, dmg_type, crit, source, board,
                            selected, frame_number, crit_rate, crit_dmg, can_crit, is_crit_roll,
                            scale, grant_fx_cursor, killed_primary,
                        );
                        hit.insert(next.borrow().id);
                        if let Some(p) = next.borrow().position {
                            chain.push(p);
                        }
                        last_hit = next;
                    }
                    self.last_chain_positions = chain;
                } else if effect.splash_ratio > 0.0 {
                    let Some(tgt) = selected.cloned() else { return };
                    if !tgt.borrow().is_alive() {
                        return;
                    }
                    total_damage_dealt += self.deal_damage_hit(
                        effect, &tgt, base_damage, dmg_type, crit, source, board,
                        selected, frame_number, crit_rate, crit_dmg, can_crit, is_crit_roll,
                        scale, grant_fx_cursor, killed_primary,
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
                                total_damage_dealt += self.deal_damage_hit(
                                    effect, &u, base_damage * effect.splash_ratio, dmg_type, crit,
                                    source, board, selected, frame_number, crit_rate, crit_dmg,
                                    can_crit, is_crit_roll, scale, grant_fx_cursor, killed_primary,
                                );
                            }
                        }
                    }
                } else {
                    let targets: Vec<UnitRef> = self
                        .effect_targets(effect, source, board, selected)
                        .into_iter()
                        .filter(|u| u.borrow().is_alive())
                        .collect();
                    if effect.refund_mana_if_hits_lte > 0
                        && targets.len() as i32 <= effect.refund_mana_if_hits_lte
                        && effect.refund_mana_amount > 0.0
                    {
                        let mut sb = source.borrow_mut();
                        let mm = sb.get_max_mana();
                        if mm > 0.0 {
                            sb.current_mana = (sb.current_mana + effect.refund_mana_amount).min(mm);
                        }
                    }
                    if targets.is_empty() {
                        return;
                    }
                    let persistent_bonus_hits = effect
                        .bonus_hits_per_stack_key
                        .as_deref()
                        .and_then(|k| source.borrow().persistent_stacks.get(k).copied())
                        .map(|s| (s / effect.bonus_hits_stack_step.max(1) as f64).floor() as i32)
                        .unwrap_or(0);
                    let mut hits = ((effect.hit_count.at_level(self.level).round() as i32).max(1)
                        + Self::bonus_stat_hits(effect, source)
                        + (self.cast_count.saturating_sub(1)) * effect.bonus_hits_per_cast
                        + persistent_bonus_hits)
                        .max(1);
                    if effect.max_hit_count > 0 {
                        hits = hits.min(effect.max_hit_count);
                    }
                    let per_hit_damage = if effect.split_damage
                        && !effect.distribute_across_targets
                        && targets.len() > 1
                    {
                        base_damage / targets.len() as f64
                    } else {
                        base_damage
                    };
                    if effect.distribute_across_targets {
                        let mut rr_idx = 0usize;
                        for h in 0..hits {
                            let alive: Vec<UnitRef> = targets
                                .iter()
                                .filter(|u| u.borrow().is_alive())
                                .cloned()
                                .collect();
                            if alive.is_empty() {
                                break;
                            }
                            let tgt = &alive[rr_idx % alive.len()];
                            rr_idx += 1;
                            let mut mult = if hits > 1 && h == hits - 1 {
                                effect.final_hit_multiplier
                            } else {
                                1.0
                            };
                            if effect.damage_increase_per_hit != 0.0 {
                                mult *= 1.0 + h as f64 * effect.damage_increase_per_hit;
                            }
                            total_damage_dealt += self.deal_damage_hit(
                                effect, tgt, per_hit_damage * mult, dmg_type, crit,
                                source, board, selected, frame_number, crit_rate, crit_dmg,
                                can_crit, is_crit_roll, scale, grant_fx_cursor, killed_primary,
                            );
                        }
                    } else {
                        for h in 0..hits {
                            let mut mult = if hits > 1 && h == hits - 1 {
                                effect.final_hit_multiplier
                            } else {
                                1.0
                            };
                            if effect.damage_increase_per_hit != 0.0 {
                                mult *= 1.0 + h as f64 * effect.damage_increase_per_hit;
                            }
                            for u in &targets {
                                if !u.borrow().is_alive() {
                                    continue;
                                }
                                total_damage_dealt += self.deal_damage_hit(
                                    effect, u, per_hit_damage * mult, dmg_type, crit,
                                    source, board, selected, frame_number, crit_rate, crit_dmg,
                                    can_crit, is_crit_roll, scale, grant_fx_cursor, killed_primary,
                                );
                            }
                        }
                    }
                }
                if effect.heal_pct_of_damage > 0.0
                    && total_damage_dealt > 0.0
                    && source.borrow().is_alive()
                {
                    let heal_amt = total_damage_dealt * effect.heal_pct_of_damage;
                    let dmg = Damage {
                        value: heal_amt,
                        frame_number,
                        heal: true,
                        spell_name: Some(spell_name.clone()),
                        origin: DamageOrigin::Spell,
                        ..Damage::new(heal_amt, frame_number)
                    };
                    crate::unit::Unit::heal(source, dmg, Some(source), &spell_name);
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
                    * scale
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
                let targets = self.effect_targets(effect, source, board, selected);
                let alive_targets: Vec<UnitRef> = targets
                    .into_iter()
                    .filter(|u| u.borrow().is_alive())
                    .collect();
                let per_target_amount = if effect.split_damage && alive_targets.len() > 1 {
                    amount / alive_targets.len() as f64
                } else {
                    amount
                };
                for u in alive_targets {
                    let shield = StatusEffect::create_shield(
                        &spell_name, src_id, src_team, per_target_amount, duration,
                    )
                    .with_tags(&tags);
                    crate::unit::Unit::apply_status_effect(&u, shield, frame_number);
                    if per_target_amount > 0.0 {
                        u.borrow_mut().healing_and_shielding_received += per_target_amount;
                    }
                }
            }
            SpellEffectKind::HEAL => {
                let recent_bonus = if effect.recent_damage_ratio > 0.0 && effect.recent_damage_window_secs > 0.0 {
                    let wf = crate::params::seconds_to_frames_at_fps(effect.recent_damage_window_secs, engine_fps);
                    source.borrow().recent_damage_in_window(frame_number, wf) * effect.recent_damage_ratio
                } else {
                    0.0
                };
                let amount = (Self::scaled_value(
                    self,
                    &effect.values_by_star,
                    effect.amount,
                    effect.amount_per_level,
                ) * self.spell_power
                    + self.caster_ratio_bonus(effect, source)
                    + recent_bonus)
                .max(0.0)
                    * scale
                    * self.missing_health_multiplier(effect, source);
                let targets = self.effect_targets(effect, source, board, selected);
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
                let targets = self.effect_targets(effect, source, board, selected);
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
                let amount = (Self::scaled_value(
                    self,
                    &effect.values_by_star,
                    effect.amount,
                    effect.amount_per_level,
                ) * self.spell_power
                    + self.caster_ratio_bonus(effect, source))
                    * scale;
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
                let targets = self.effect_targets(effect, source, board, selected);
                for t in targets {
                    if !t.borrow().is_alive() {
                        continue;
                    }
                    let mut u = t.borrow_mut();
                    if let Some(sk) = &effect.stack_key {
                        let suffix = format!(":sk:{sk}");
                        if let Some(existing) = u.active_status_effects.iter_mut().find(|e| {
                            e.effect_type == StatusEffectType::STAT_BUFF
                                && e.buff_stat == stat
                                && e.source_unit_id == src_id
                                && (e.name == *sk || e.name.ends_with(&suffix))
                        }) {
                            existing.buff_value = amount;
                            existing.initial_buff_value = amount;
                            existing.buff_decays = effect.decay;
                            existing.set_duration(duration);
                            existing.add_tags(&tags);
                            continue;
                        }
                    }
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
                    let buff_label = effect.stack_key.as_deref().unwrap_or(&spell_name);
                    let mut e = StatusEffect::create_stat_buff(
                        buff_label,
                        src_id,
                        src_team,
                        stat,
                        amount,
                        duration,
                        effect.is_multiplicative,
                        amount < 0.0,
                    )
                    .with_tags(&tags);
                    if effect.decay {
                        e.buff_decays = true;
                        e.initial_buff_value = amount;
                    }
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
                .max(0.0)
                    * scale;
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
                let targets = self.effect_targets(effect, source, board, selected);
                let hp_ratio = effect.target_max_health_ratio.at_level_with_fallback(
                    self.level,
                    source.borrow().params.star_spell_fallback_multiplier,
                    effect.no_star_extrapolate,
                );
                for t in targets {
                    if !t.borrow().is_alive() {
                        continue;
                    }
                    let tick_val = dmg_per_tick + hp_ratio * t.borrow().get_max_health();
                    let dot = StatusEffect::create_do_t(
                        &spell_name,
                        src_id,
                        src_team,
                        tick_val,
                        dmg_type,
                        duration,
                        tick_interval,
                        Some(source),
                        can_crit && effect.can_crit,
                        crit_rate,
                        crit_dmg,
                    )
                    .with_damage_origin(if effect.tags.contains(&StatusTag::Burn) {
                        DamageOrigin::Burn
                    } else {
                        DamageOrigin::Spell
                    })
                    .with_tags(&tags);
                    crate::unit::Unit::apply_status_effect(&t, dot, frame_number);
                }
            }
            SpellEffectKind::BLINK_TO_TARGET => {
                let Some(tgt) = selected.cloned() else { return };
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
                let targets = self.effect_targets(effect, source, board, selected);
                if let Some(t) = targets.first() {
                    source.borrow_mut().current_target = Some(Rc::downgrade(t));
                }
            }
            SpellEffectKind::GRANT_CAUSE_EFFECTS => {
                if effect.special_effects.is_empty() {
                    return;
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
                let targets = self.effect_targets(effect, source, board, selected);
                for special in &effect.special_effects {
                    let fx_idx = *grant_fx_cursor;
                    *grant_fx_cursor += 1;
                    let base_name = format!("Spell:{spell_name}:grant:{fx_idx}");
                    for u in &targets {
                        if !u.borrow().is_alive() {
                            continue;
                        }
                        let listener_name = if effect.stacking {
                            let existing = u
                                .borrow()
                                .active_status_effects
                                .iter()
                                .filter(|e| {
                                    e.effect_type == StatusEffectType::CAUSE_EFFECTS
                                        && e.name.starts_with(&base_name)
                                        && e.source_unit_id == src_id
                                })
                                .count();
                            format!("{base_name}:s{existing}")
                        } else {
                            base_name.clone()
                        };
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
                        if let Some(bstat) = special.bonus_stat {
                            let sp = source.borrow().get_spell_power();
                            let bval = special.bonus_stat_value
                                + special.bonus_stat_spell_power_base.at_level(self.level) * sp / 100.0;
                            listener.buff_stat = bstat;
                            listener.buff_value = bval;
                        }
                        if effect.stacking {
                            crate::unit::Unit::apply_status_effect(u, listener, frame_number);
                        } else {
                            crate::unit::Unit::upsert_cause_effect(u, listener, frame_number);
                        }
                    }
                }
            }
            SpellEffectKind::APPLY_MARK => {
                let Some(key) = effect.mark_key.as_deref() else { return };
                let add_stacks = (Self::scaled_value(
                    self,
                    &effect.values_by_star,
                    effect.amount,
                    effect.amount_per_level,
                )
                .round() as i32)
                    .max(1);
                let duration_secs = Self::scaled_f(
                    effect.duration_secs,
                    effect.duration_per_level_secs,
                    self.level,
                );
                let duration = crate::params::duration_seconds_to_frames_at_fps(
                    duration_secs,
                    engine_fps,
                );
                let tags = self.effect_tags(&[StatusTag::Debuff, StatusTag::Mark], &effect.tags);
                let targets = self.effect_targets(effect, source, board, selected);
                let src_level = source.borrow().level.max(1);
                for t in targets {
                    let dur_for_t = if effect.low_star_duration_secs > 0.0 && t.borrow().level < src_level {
                        crate::params::duration_seconds_to_frames_at_fps(effect.low_star_duration_secs, engine_fps)
                    } else {
                        duration
                    };
                    self.apply_mark_to_unit(
                        &t, &spell_name, key, src_id, src_team, dur_for_t, add_stacks,
                        effect.max_stacks, effect.stacking, &tags, frame_number,
                    );
                    let mut reached_threshold = false;
                    {
                        let mut tb = t.borrow_mut();
                        if let Some(m) = tb.active_status_effects.iter_mut().find(|e| {
                            e.effect_type == StatusEffectType::MARK
                                && e.mark_key.as_deref() == Some(key)
                                && e.source_unit_id == src_id
                        }) {
                            if effect.damage_amp_per_mark_stacks > 0.0 {
                                m.mark_damage_amp_per_stack = effect.damage_amp_per_mark_stacks;
                            }
                            if effect.transfer_on_death {
                                m.transfer_on_death = true;
                            }
                            if !effect.on_death_explode_effects.is_empty() {
                                m.on_death_explode_effects = effect.on_death_explode_effects.clone();
                                m.source_unit = Some(Rc::downgrade(source));
                            }
                            if effect.mark_threshold_stacks > 0 && m.stack_count >= effect.mark_threshold_stacks {
                                reached_threshold = true;
                            }
                        }
                        if reached_threshold {
                            tb.active_status_effects.retain(|e| {
                                !(e.effect_type == StatusEffectType::MARK
                                    && e.mark_key.as_deref() == Some(key)
                                    && e.source_unit_id == src_id)
                            });
                        }
                    }
                    if reached_threshold {
                        for sub in &effect.on_threshold_effects {
                            self.apply_single_effect(
                                sub, source, board, Some(&t), frame_number,
                                crit_rate, crit_dmg, can_crit, is_crit_roll, scale,
                                grant_fx_cursor, killed_primary,
                            );
                        }
                    }
                }
            }
            SpellEffectKind::GAIN_MANA => {
                let amount = (Self::scaled_value(
                    self,
                    &effect.values_by_star,
                    effect.amount,
                    effect.amount_per_level,
                ) * self.spell_power
                    + self.caster_ratio_bonus(effect, source))
                .max(0.0)
                    * scale;
                let targets = self.effect_targets(effect, source, board, selected);
                for t in targets {
                    if !t.borrow().is_alive() {
                        continue;
                    }
                    let mut tb = t.borrow_mut();
                    let amp = 1.0 + tb.get_mana_amp();
                    let mm = tb.get_max_mana();
                    tb.current_mana = (tb.current_mana + amount * amp).min(mm);
                }
            }
            SpellEffectKind::REPOSITION_NEARBY => {
                if let Some(sp) = src_pos {
                    let (src_team, attack_range, is_ranged) = {
                        let sb = source.borrow();
                        (sb.team, sb.get_range(), self.ranged || sb.get_range() > 1.5)
                    };
                    let enemies: Vec<(i32, Pos)> = board
                        .borrow()
                        .get_units()
                        .into_iter()
                        .filter_map(|u| {
                            let b = u.borrow();
                            if b.is_alive() && !b.is_untargetable() && b.team != src_team {
                                b.position.map(|p| (b.id, p))
                            } else {
                                None
                            }
                        })
                        .collect();
                    let target_pos = selected
                        .and_then(|t| t.borrow().position)
                        .or_else(|| source.borrow().current_target().and_then(|t| t.borrow().position));
                    let aoe_radius = if effect.radius > 0 {
                        effect.radius as f64
                    } else {
                        self.definition
                            .effects
                            .iter()
                            .filter(|e| e.kind == SpellEffectKind::DAMAGE && e.radius > 0)
                            .map(|e| e.radius as f64)
                            .fold(0.0f64, f64::max)
                    };
                    let dest = {
                        let bb = board.borrow();
                        crate::board::find_dash_destination(
                            &bb,
                            &crate::board::DashQuery {
                                origin: sp,
                                target_pos,
                                attack_range,
                                is_ranged,
                                mode: effect.dash_mode,
                                steps: effect.dash_steps,
                                closest_enemies: effect.dash_closest_enemies,
                                aoe_radius,
                                allow_stay: false,
                                enemies: &enemies,
                            },
                        )
                    };
                    if let Some(dest) = dest {
                        board.borrow_mut().move_unit(sp, dest);
                    }
                }
            }
            SpellEffectKind::PUSH_TARGET => {
                let Some(sp) = src_pos else { return };
                let targets = self.effect_targets(effect, source, board, selected);
                for t in targets {
                    let Some(tp) = t.borrow().position else { continue };
                    let (dx, dy) = ((tp.0 - sp.0) as f64, (tp.1 - sp.1) as f64);
                    let mut best: Option<(f64, Pos)> = None;
                    for adj in board.borrow().adjacent_positions(tp) {
                        let ok = {
                            let b = board.borrow();
                            b.is_empty_cell(adj) && !b.is_planned_cell(adj)
                        };
                        if !ok {
                            continue;
                        }
                        let dot = (adj.0 - tp.0) as f64 * dx + (adj.1 - tp.1) as f64 * dy;
                        let score = if effect.pull_toward_caster { -dot } else { dot };
                        if score > 0.0 && best.map(|(bd, _)| score > bd).unwrap_or(true) {
                            best = Some((score, adj));
                        }
                    }
                    if let Some((_, dest)) = best {
                        board.borrow_mut().move_unit(tp, dest);
                    }
                }
            }
            SpellEffectKind::TAUNT => {
                let targets = self.effect_targets(effect, source, board, selected);
                for t in targets {
                    if t.borrow().is_alive() {
                        t.borrow_mut().current_target = Some(Rc::downgrade(source));
                    }
                }
            }
            SpellEffectKind::STEAL_STAT => {
                let Some(stat) = effect.stat else { return };
                let amount = (Self::scaled_value(
                    self,
                    &effect.values_by_star,
                    effect.amount,
                    effect.amount_per_level,
                ) * self.spell_power
                    + self.caster_ratio_bonus(effect, source))
                .max(0.0)
                    * scale;
                let duration_secs = Self::scaled_f(
                    effect.duration_secs,
                    effect.duration_per_level_secs,
                    self.level,
                );
                let duration = crate::params::duration_seconds_to_frames_at_fps(duration_secs, engine_fps);
                let targets = self.effect_targets(effect, source, board, selected);
                let mut total_stolen = 0.0;
                for t in targets {
                    if !t.borrow().is_alive() {
                        continue;
                    }
                    let cur = {
                        let tb = t.borrow();
                        match stat {
                            StatType::DEFENSE => tb.get_defense(),
                            StatType::RESISTANCE => tb.get_resistance(),
                            StatType::AD => tb.get_ad(),
                            StatType::SPELL_POWER => tb.get_spell_power(),
                            StatType::ATTACK_SPEED => tb.get_attack_speed(),
                            _ => amount,
                        }
                    };
                    let stolen = amount.min(cur.max(0.0));
                    if stolen <= 0.0 {
                        continue;
                    }
                    total_stolen += stolen;
                    let mut tb = t.borrow_mut();
                    let debuff_name = format!("{spell_name}:steal_debuff");
                    if let Some(ex) = tb.active_status_effects.iter_mut().find(|e| {
                        e.effect_type == StatusEffectType::STAT_BUFF
                            && e.name == debuff_name
                            && e.buff_stat == stat
                            && e.source_unit_id == src_id
                    }) {
                        ex.buff_value -= stolen;
                        ex.stack_count += 1;
                        ex.set_duration(duration);
                    } else {
                        tb.active_status_effects.push(StatusEffect::create_stat_buff(
                            &debuff_name, src_id, src_team, stat, -stolen, duration, false, true,
                        ));
                    }
                }
                if total_stolen > 0.0 && source.borrow().is_alive() {
                    let mut sb = source.borrow_mut();
                    let buff_name = format!("{spell_name}:steal_buff");
                    if let Some(ex) = sb.active_status_effects.iter_mut().find(|e| {
                        e.effect_type == StatusEffectType::STAT_BUFF
                            && e.name == buff_name
                            && e.buff_stat == stat
                            && e.source_unit_id == src_id
                    }) {
                        ex.buff_value += total_stolen;
                        ex.stack_count += 1;
                        ex.set_duration(duration);
                    } else {
                        sb.active_status_effects.push(StatusEffect::create_stat_buff(
                            &buff_name, src_id, src_team, stat, total_stolen, duration, false, false,
                        ));
                    }
                }
            }
            SpellEffectKind::SWITCH_FORM => {
                self.pending_actions.push(PostSpellAction::SwitchForm {
                    unit: source.clone(),
                    form_key: effect.form_key.clone(),
                });
            }
            SpellEffectKind::SUMMON_UNIT => {
                let Some(ut) = effect.summon_unit_type.clone() else { return };
                let anchor = if effect.summon_near_target {
                    selected.and_then(|u| u.borrow().position).or(src_pos)
                } else {
                    src_pos
                };
                self.pending_actions.push(PostSpellAction::SummonUnit {
                    owner: source.clone(),
                    anchor,
                    unit_type: ut,
                    count: effect.summon_count.max(1),
                    duration_secs: effect.summon_duration_secs,
                    max_attacks: effect.summon_max_attacks,
                    inherit_owner_stats: effect.summon_inherit_owner_stats,
                    ad_scale: effect.summon_ad_scale.at_level(self.level),
                    sp_scale: effect.summon_sp_scale.at_level(self.level),
                    hp_scale: effect.summon_hp_scale.at_level(self.level),
                });
            }
            SpellEffectKind::EMIT_META => {
                let Some(mk) = effect.meta_kind.clone() else { return };
                let amt = if effect.meta_amount_by_star.is_empty() {
                    effect.meta_amount
                } else {
                    let idx = (self.level.max(1) - 1) as usize;
                    effect.meta_amount_by_star[idx.min(effect.meta_amount_by_star.len() - 1)]
                };
                self.pending_actions.push(PostSpellAction::EmitMeta {
                    source: source.clone(),
                    meta_kind: mk,
                    meta_key: effect.meta_key.clone(),
                    meta_amount: amt,
                    meta_amount_random_max: effect.meta_amount_random_max,
                    meta_per_gold_step: effect.meta_per_gold_step,
                    meta_max_gold_steps: effect.meta_max_gold_steps,
                    meta_require_rerolled: effect.meta_require_rerolled,
                    meta_require_pvp: effect.meta_require_pvp,
                    meta_target_unit_type: effect.meta_target_unit_type.clone(),
                    meta_interval_rounds: effect.meta_interval_rounds,
                    meta_threshold_value: effect.meta_threshold_value,
                    meta_threshold_step: effect.meta_threshold_step,
                    meta_threshold_consume: effect.meta_threshold_consume,
                    meta_on_threshold_gold: effect.meta_on_threshold_gold,
                    meta_on_threshold_component: effect.meta_on_threshold_component,
                    meta_on_threshold_emblem: effect.meta_on_threshold_emblem,
                    meta_on_threshold_form: effect.meta_on_threshold_form.clone(),
                });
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
