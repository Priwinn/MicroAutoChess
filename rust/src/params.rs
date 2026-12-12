use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::OnceLock;

use crate::items::{ItemDefinition, ItemType};
use crate::traits::{TraitDefinition, TraitType};
use crate::types::{UnitRarity, UnitType};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UnitBaseStatsConfig {
    pub health: f64,
    pub attack: f64,
    pub spell_power: f64,
    pub defense: f64,
    pub resistance: f64,
    pub range: f64,
    pub crit_rate: f64,
    pub crit_dmg: f64,
    pub max_mana: f64,
    pub attack_speed: f64,
    pub initial_mana: f64,
    pub spell_name: String,
}

impl Default for UnitBaseStatsConfig {
    fn default() -> Self {
        Self {
            health: 0.0,
            attack: 0.0,
            spell_power: 1.0,
            defense: 0.0,
            resistance: 0.0,
            range: 0.0,
            crit_rate: 0.25,
            crit_dmg: 1.5,
            max_mana: 100.0,
            attack_speed: 1.0,
            initial_mana: 0.0,
            spell_name: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SpellParamsConfig {
    pub base_damage: f64,
    pub damage_per_level: f64,
    pub spell_delay: i32,
    pub range: f64,
    pub ranged: bool,
    pub aoe_splash_ratio: f64,
    pub bounces: i32,
    pub bounces_per_level: i32,
    pub damage_reduction: f64,
    pub stun_duration: i32,
    pub stun_duration_per_level: i32,
    pub radius: i32,
    pub shield_amount: f64,
    pub shield_per_level: f64,
    pub shield_duration: i32,
    pub heal_amount: f64,
    pub heal_per_level: f64,
    pub buff_amount: f64,
    pub buff_per_level: f64,
    pub dot_damage_per_tick: f64,
    pub dot_damage_per_level: f64,
    pub dot_duration: i32,
    pub dot_duration_per_level: i32,
    pub tick_interval: i32,
    pub initial_range: i32,
    pub range_increase_per_cast: i32,
}

impl Default for SpellParamsConfig {
    fn default() -> Self {
        Self {
            base_damage: 0.0,
            damage_per_level: 0.0,
            spell_delay: 2,
            range: 1.0,
            ranged: false,
            aoe_splash_ratio: 0.5,
            bounces: 3,
            bounces_per_level: 1,
            damage_reduction: 0.25,
            stun_duration: 0,
            stun_duration_per_level: 3,
            radius: 1,
            shield_amount: 0.0,
            shield_per_level: 0.0,
            shield_duration: 60,
            heal_amount: 0.0,
            heal_per_level: 0.0,
            buff_amount: 0.0,
            buff_per_level: 0.0,
            dot_damage_per_tick: 0.0,
            dot_damage_per_level: 0.0,
            dot_duration: 0,
            dot_duration_per_level: 0,
            tick_interval: 5,
            initial_range: 3,
            range_increase_per_cast: 1,
        }
    }
}

/// Mirrors the C# `GameParams` config schema (camelCase JSON keys, enum
/// names as strings, `boardSize: [width, height]`). Defaults are the repo's
/// `configs/default.json` (embedded), so numbers cannot drift from C#.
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
    pub base_combat_damage: i32,
    pub health_scaling_per_level: f64,
    pub attack_scaling_per_level: f64,
    pub pre_mitigation_mana_rate: f64,
    pub post_mitigation_mana_rate: f64,
    pub default_basic_attack_mana: f64,
    pub mana_regen_tick_interval: i32,
    pub xp_per_level: Vec<i32>,
    pub preparation_timer_seconds: f64,
    pub combat_timer_seconds: f64,
    pub max_combat_frames: i32,
    pub attack_delay: f64,
    pub move_delay: f64,
    pub combat_spell_delay: f64,
    pub wait_delay: f64,
    pub armor_constant: f64,
    pub min_mitigated_damage: f64,
    pub unit_base_stats: HashMap<UnitType, UnitBaseStatsConfig>,
    pub unit_traits: HashMap<UnitType, Vec<TraitType>>,
    pub spell_params: HashMap<String, SpellParamsConfig>,
    pub trait_definitions: HashMap<TraitType, TraitDefinition>,
    pub unit_type_rarities: HashMap<UnitType, UnitRarity>,
    pub pool_sizes: HashMap<UnitRarity, i32>,
    pub rarity_probabilities: Vec<Vec<f64>>,
    pub max_item_slots: i32,
    pub max_item_inventory: i32,
    pub item_drop_chance: f64,
    pub item_definitions: HashMap<ItemType, ItemDefinition>,
}

const DEFAULT_JSON: &str = include_str!("../../configs/default.json");

fn embedded_default_value() -> serde_json::Value {
    serde_json::from_str(DEFAULT_JSON).expect("embedded configs/default.json must parse")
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
    pub fn max_level(&self) -> i32 {
        (self.xp_per_level.len() as i32) - 1
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("GameParams must serialize")
    }

    /// Load with defaults-then-overrides merging (top-level keys present in
    /// the JSON replace defaults wholesale, like the C# loader), then validate.
    pub fn load_from_json_str(json: &str) -> Result<Self, String> {
        let overlay: serde_json::Value =
            serde_json::from_str(json).map_err(|e| format!("invalid config JSON: {e}"))?;
        let mut merged = embedded_default_value();
        if let (serde_json::Value::Object(base), serde_json::Value::Object(over)) = (&mut merged, &overlay) {
            for (k, v) in over {
                base.insert(k.clone(), v.clone());
            }
        } else {
            return Err("config JSON must be an object".to_string());
        }
        let gp: GameParams =
            serde_json::from_value(merged).map_err(|e| format!("invalid config values: {e}"))?;
        gp.validate()?;
        Ok(gp)
    }

    pub fn load_from_file(path: &str) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
        Self::load_from_json_str(&text)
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
        if self.rarity_probabilities.is_empty() {
            return Err("rarityProbabilities: must contain at least one row (higher levels clamp to the last row)".into());
        }
        for (i, row) in self.rarity_probabilities.iter().enumerate() {
            if row.len() != 5 {
                return Err(format!("rarityProbabilities[{i}]: must have exactly 5 entries (COMMON..LEGENDARY)"));
            }
            let sum: f64 = row.iter().sum();
            if (sum - 1.0).abs() > 1e-6 {
                return Err(format!("rarityProbabilities[{i}]: row sums to {sum}, expected 1.0"));
            }
        }
        let used_rarities: std::collections::HashSet<UnitRarity> =
            self.unit_type_rarities.values().copied().collect();
        for r in used_rarities {
            if !self.pool_sizes.contains_key(&r) {
                return Err(format!("poolSizes: missing entry for rarity {r:?} (used by UnitTypeRarities)"));
            }
        }
        for (k, v) in &self.pool_sizes {
            if *v < 0 {
                return Err(format!("poolSizes[{k:?}]: must be >= 0, got {v}"));
            }
        }
        for (ut, cfg) in &self.unit_base_stats {
            if cfg.spell_name.trim().is_empty() {
                return Err(format!("unitBaseStats[{ut:?}].spellName: must not be empty"));
            }
            if !self.spell_params.contains_key(&cfg.spell_name) {
                return Err(format!(
                    "unitBaseStats[{ut:?}].spellName: '{}' not present in spellParams",
                    cfg.spell_name
                ));
            }
            if crate::spells::spell_kind_by_name(&cfg.spell_name).is_none() {
                return Err(format!(
                    "unitBaseStats[{ut:?}].spellName: '{}' has no spell implementation in SpellsFactory",
                    cfg.spell_name
                ));
            }
        }
        for (ut, traits) in &self.unit_traits {
            for t in traits {
                if !self.trait_definitions.contains_key(t) {
                    return Err(format!("unitTraits[{ut:?}]: trait {t:?} has no entry in traitDefinitions"));
                }
            }
        }
        for (tt, def) in &self.trait_definitions {
            for bp in &def.breakpoints {
                if bp.required_count <= 0 {
                    return Err(format!(
                        "traitDefinitions[{tt:?}]: breakpoint RequiredCount must be > 0, got {}",
                        bp.required_count
                    ));
                }
            }
        }
        for it in ItemType::all() {
            if !self.item_definitions.contains_key(&it) {
                return Err(format!("itemDefinitions: missing entry for item type {it:?}"));
            }
        }
        Ok(())
    }
}
