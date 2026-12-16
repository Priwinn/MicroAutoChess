use serde::{Deserialize, Serialize};

/// Configurable auto-battler-style combat role. A unit's `roles` list is matched
/// against `roleDefinitions` (case-insensitive); the first listed role with a
/// definition is its primary combat role.
///
/// All mechanics are config-driven; role names are arbitrary keys.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RoleDefinition {
    /// Display name (falls back to the registry key when empty).
    pub name: String,
    pub description: String,
    /// Mana gained per basic attack.
    pub mana_per_attack: f64,
    /// Passive mana generated per second.
    pub mana_regen_per_second: f64,
    /// Whether taking damage grants mana (Tank role).
    pub mana_from_damage_taken: bool,
    /// Fraction of pre-mitigation incoming damage converted to mana.
    pub pre_mitigation_mana_rate: f64,
    /// Fraction of post-mitigation incoming damage converted to mana.
    pub post_mitigation_mana_rate: f64,
    /// Maximum mana gained from one damage instance (`0` = uncapped).
    pub damage_taken_mana_cap: f64,
    /// Equal-distance targeting tiebreak weight: higher values are chosen when
    /// enemies are equally close (Tank > neutral > Reaper). Observed auto-battler
    /// behavior takes priority over the wiki here: distance always decides
    /// first, and role priority only breaks distance/L2 ties.
    pub targeting_priority: f64,
    /// Contested-movement priority: higher values win when multiple units plan
    /// a move into the same hex (observed auto-battler group A: Fighters/Reapers 1 >
    /// group B: Tanks/Casters/Carries/Specialists 0). Equal priority falls back
    /// to higher effective attack speed, then deterministic RNG.
    pub movement_priority: f64,
    /// Built-in omnivamp (healing fraction of damage dealt).
    pub omnivamp: f64,
}

impl Default for RoleDefinition {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            mana_per_attack: 10.0,
            mana_regen_per_second: 0.0,
            mana_from_damage_taken: false,
            pre_mitigation_mana_rate: 0.0,
            post_mitigation_mana_rate: 0.0,
            damage_taken_mana_cap: 0.0,
            targeting_priority: 0.0,
            movement_priority: 0.0,
            omnivamp: 0.0,
        }
    }
}
