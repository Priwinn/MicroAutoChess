use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Team {
    TEAM_1 = 1,
    TEAM_2 = 2,
    NEUTRAL = 0,
}

impl Team {
    pub fn opposite(self) -> Team {
        match self {
            Team::TEAM_1 => Team::TEAM_2,
            _ => Team::TEAM_1,
        }
    }
    pub fn as_int(self) -> i32 {
        self as i32
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize, PartialOrd, Ord)]
pub enum UnitType {
    WARRIOR,
    ARCHER,
    MAGE,
    TANK,
    ASSASSIN,
    LIGHTNING_MAGE,
    ICE_TANK,
    EARTH_TANK,
    FOREST_ARCHER,
    NONE,
}

impl UnitType {
    pub fn all_shoppable() -> [UnitType; 9] {
        [
            UnitType::WARRIOR,
            UnitType::ARCHER,
            UnitType::MAGE,
            UnitType::TANK,
            UnitType::ASSASSIN,
            UnitType::LIGHTNING_MAGE,
            UnitType::ICE_TANK,
            UnitType::EARTH_TANK,
            UnitType::FOREST_ARCHER,
        ]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize, PartialOrd, Ord)]
pub enum UnitRarity {
    COMMON = 1,
    UNCOMMON = 2,
    RARE = 3,
    EPIC = 4,
    LEGENDARY = 5,
}

impl UnitRarity {
    pub fn from_index(i: usize) -> UnitRarity {
        match i {
            0 => UnitRarity::COMMON,
            1 => UnitRarity::UNCOMMON,
            2 => UnitRarity::RARE,
            3 => UnitRarity::EPIC,
            _ => UnitRarity::LEGENDARY,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum DamageType {
    PHYSICAL,
    MAGICAL,
    TRUE,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum CombatAction {
    MOVE,
    ATTACK,
    CAST_SPELL,
    WAIT,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum CombatEventType {
    START_EVENT,
    END_EVENT,
    OTHER_EVENT,
    FAILED_ATTACK,
    FAILED_MOVE,
    DAMAGE_DEALT,
    HEALING_DONE,
    UNIT_SPAWNED,
    ACTION_PLANNED,
    CONFLICT_RESOLVED,
    UNIT_DIED,
    SPELL_EXECUTED,
    MOVE_EXECUTED,
    STATUS_EFFECT_APPLIED,
    STATUS_EFFECT_REMOVED,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum StatusEffectType {
    DOT,
    STUN,
    SHIELD,
    STAT_BUFF,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum StatType {
    ATTACK,
    DEFENSE,
    RESISTANCE,
    ATTACK_SPEED,
    SPELL_POWER,
    HEALTH,
    MANA_REGEN,
    LIFE_STEAL,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum CellType {
    EMPTY,
    PLANNED,
    UNIT,
    OBSTACLE,
}

impl Default for CellType {
    fn default() -> Self {
        CellType::EMPTY
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum PvPGamePhase {
    PREPARATION,
    COMBAT,
    ROUND_END,
    GAME_OVER,
}
