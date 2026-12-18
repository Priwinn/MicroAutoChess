use std::collections::HashSet;
use std::fmt;
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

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

/// Config-backed unit identifier. Any string key in the `units` registry is a
/// valid unit type; no unit names are compiled into the engine. Strings are
/// interned to `&'static str` so `UnitType` stays cheap (`Copy`) and debug/log
/// formatting matches the old enum (`WARRIOR`, etc.).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UnitType(&'static str);

fn intern_unit_type(name: &str) -> &'static str {
    static INTERNED: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut set = INTERNED.get_or_init(|| Mutex::new(HashSet::new())).lock().unwrap();
    if let Some(existing) = set.iter().copied().find(|s| *s == name) {
        return existing;
    }
    let leaked: &'static str = Box::leak(name.to_string().into_boxed_str());
    set.insert(leaked);
    leaked
}

impl UnitType {
    pub fn new(name: impl AsRef<str>) -> Self {
        Self(intern_unit_type(name.as_ref()))
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }
}

impl Default for UnitType {
    fn default() -> Self {
        Self("")
    }
}

impl fmt::Display for UnitType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl fmt::Debug for UnitType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl From<&str> for UnitType {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for UnitType {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl PartialEq<str> for UnitType {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for UnitType {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl Serialize for UnitType {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for UnitType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        Ok(Self::new(name))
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

/// Where a damage instance came from. Used to separate ordinary unit damage
/// (basic attacks/spells) from item, trait, and unit cause/effect procs.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DamageOrigin {
    /// Legacy/direct damage without an explicit source classification.
    #[default]
    Other,
    BasicAttack,
    Spell,
    /// Burn damage from `APPLY_STATUS burn` (behaves like item burns:
    /// no crit, omnivamp, or damage-listener triggers, even if spell-applied).
    Burn,
    Item,
    Trait,
    Unit,
}

impl DamageOrigin {
    pub fn from_status_tag(tag: StatusTag) -> Self {
        match tag {
            StatusTag::Spell => DamageOrigin::Spell,
            StatusTag::Item => DamageOrigin::Item,
            StatusTag::Trait => DamageOrigin::Trait,
            StatusTag::Unit => DamageOrigin::Unit,
            _ => DamageOrigin::Other,
        }
    }

    /// Infer an origin from the engine's conventional source labels.
    pub fn from_source_name(name: &str) -> Self {
        if name == "BasicAttack" {
            DamageOrigin::BasicAttack
        } else if name.starts_with("Spell:") {
            DamageOrigin::Spell
        } else if name.starts_with("Item:") {
            DamageOrigin::Item
        } else if name.starts_with("Trait:") {
            DamageOrigin::Trait
        } else if name.starts_with("Unit:") {
            DamageOrigin::Unit
        } else {
            DamageOrigin::Other
        }
    }

    pub fn is_spell(self) -> bool {
        matches!(self, DamageOrigin::Spell)
    }

    /// Item procs and burns are not empowered by the holder's omnivamp/life
    /// steal. Basic attacks, spells, and spell DOTs retain omnivamp behavior.
    pub fn allows_omnivamp(self) -> bool {
        !matches!(self, DamageOrigin::Item | DamageOrigin::Burn)
    }

    /// Cause/effect-origin damage normally does not retrigger damage
    /// listeners (anti-recursion). Spell-origin damage is the exception:
    /// spell DOT ticks behave like ordinary spell damage and trigger
    /// TAKE_DAMAGE / DEAL_DAMAGE (e.g. Gunblade, Hollowroot Staff, Galepiercer).
    /// Burns do not.
    pub fn triggers_damage_listeners(self) -> bool {
        !matches!(
            self,
            DamageOrigin::Item | DamageOrigin::Burn | DamageOrigin::Trait | DamageOrigin::Unit
        )
    }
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
    /// Granted trigger listeners (cause/effect events); ticks down like a buff.
    CAUSE_EFFECTS,
    /// Named stackable/consumable mark debuff (e.g. detonation or stack-amp).
    MARK,
}

/// Shared effect tags used by spell, item, and trait buffs/debuffs.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusTag {
    Buff,
    Debuff,
    StatBuff,
    Shield,
    Stun,
    CrowdControl,
    Dot,
    Burn,
    Wound,
    Shred,
    Sunder,
    Untargetable,
    Invulnerable,
    Unstoppable,
    Spell,
    Item,
    Trait,
    Unit,
    Aura,
    Trigger,
    Mark,
    /// Unit's basic attacks adapt between physical and magic based on higher AD vs SP.
    AdaptiveAttacks,
    /// Unit's attack speed is locked to base attack speed (used when converting bonus AS to another stat).
    FixedAttackSpeed,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum StatType {
    AD,
    DEFENSE,
    RESISTANCE,
    ATTACK_SPEED,
    SPELL_POWER,
    HEALTH,
    MANA_REGEN,
    LIFE_STEAL,
    CRIT_RATE,
    CRIT_DMG,
    DAMAGE_REDUCTION,
    DAMAGE_AMP,
    MANA_AMP,
    HEAL_AMP,
    WOUND,
    ATTACK_DAMAGE_REDUCTION,
    DAMAGE_AMP_VS_TANK,
    FLAT_DAMAGE_REDUCTION,
    ATTACK_RANGE,
    MOVE_SPEED,
    /// Fractional modifier to `max_mana` (e.g. `-0.08` = 8% less max mana).
    MAX_MANA_PCT,
    /// Fractional reduction to incoming ability (spell) damage (e.g. `0.06` = 6% less).
    ABILITY_DAMAGE_REDUCTION,
    /// Fractional reduction to all outgoing damage dealt (e.g. `0.10` = 10% less).
    DAMAGE_DEALT_REDUCTION,
    /// Scale of echoed projectile spell casts (e.g. `0.25` = 25% effectiveness extra cast).
    ECHO_SPELL_SCALE,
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
    CAROUSEL,
    ROUND_END,
    GAME_OVER,
}
