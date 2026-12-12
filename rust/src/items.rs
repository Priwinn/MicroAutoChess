use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::OnceLock;

use crate::types::StatType;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum ItemType {
    WARRIORS_BLADE,
    LINKED_MAIL,
    WARDING_CLOAK,
    OGRE_BELT,
    HUNTSMAN_BOW,
    ARCHMAGE_ROD,
    LIMITLESS_EDGE,
    REBIRTH_PLATE,
    RUNEBLADE_HARVESTER,
    CRIMSON_LIFEBLADE,
    BONEBREAKER_BLADE,
    SPELL_EDGE,
    THORNPLATE,
    STONEWARD_AEGIS,
    MOUNTAINHEART,
    EVASION_CLOAK,
    STORM_IDOL,
    WYRMCLAW_MANTLE,
    GALE_CHARM,
    WARDING_BLADE,
    DOOMSPIRE_CROWN,
    BULWARK_VALOR,
    RALLY_HORN,
    BLIGHT_TOME,
    TWIN_SHOT_BOW,
    FURYBRAND,
    ARCHONS_STAFF,
}

impl ItemType {
    pub fn all() -> [ItemType; 27] {
        use ItemType::*;
        [
            WARRIORS_BLADE, LINKED_MAIL, WARDING_CLOAK, OGRE_BELT, HUNTSMAN_BOW,
            ARCHMAGE_ROD, LIMITLESS_EDGE, REBIRTH_PLATE, RUNEBLADE_HARVESTER,
            CRIMSON_LIFEBLADE, BONEBREAKER_BLADE, SPELL_EDGE, THORNPLATE,
            STONEWARD_AEGIS, MOUNTAINHEART, EVASION_CLOAK, STORM_IDOL,
            WYRMCLAW_MANTLE, GALE_CHARM, WARDING_BLADE, DOOMSPIRE_CROWN, BULWARK_VALOR,
            RALLY_HORN, BLIGHT_TOME, TWIN_SHOT_BOW, FURYBRAND,
            ARCHONS_STAFF,
        ]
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemDefinition {
    pub item_type: ItemType,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_symbol")]
    pub symbol: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub bonuses: Vec<ItemStatBonus>,
    #[serde(default)]
    pub is_combined: bool,
}

fn default_symbol() -> String {
    "?".to_string()
}

#[derive(Debug)]
pub struct Item {
    pub id: i32,
    pub item_type: ItemType,
}

static ITEM_COUNTER: AtomicI32 = AtomicI32::new(0);

impl Item {
    pub fn new(item_type: ItemType) -> Self {
        Self {
            id: ITEM_COUNTER.fetch_add(1, Ordering::Relaxed),
            item_type,
        }
    }

    pub fn clone_item(&self) -> Self {
        Self::new(self.item_type)
    }

    pub fn get_definition(&self, gp: Option<&crate::params::GameParams>) -> ItemDefinition {
        if let Some(gp) = gp {
            if let Some(d) = gp.item_definitions.get(&self.item_type) {
                return d.clone();
            }
        }
        registry_definitions()
            .get(&self.item_type)
            .cloned()
            .unwrap_or(ItemDefinition {
                item_type: self.item_type,
                name: String::new(),
                symbol: "?".into(),
                description: String::new(),
                bonuses: vec![],
                is_combined: false,
            })
    }
}

pub fn basic_item_types() -> [ItemType; 6] {
    use ItemType::*;
    [WARRIORS_BLADE, LINKED_MAIL, WARDING_CLOAK, OGRE_BELT, HUNTSMAN_BOW, ARCHMAGE_ROD]
}

pub fn get_recipe(a: ItemType, b: ItemType) -> Option<ItemType> {
    recipe_direct(a, b).or_else(|| recipe_direct(b, a))
}

fn recipe_direct(a: ItemType, b: ItemType) -> Option<ItemType> {
    use ItemType::*;
    match (a, b) {
        (WARRIORS_BLADE, WARRIORS_BLADE) => Some(LIMITLESS_EDGE),
        (WARRIORS_BLADE, LINKED_MAIL) => Some(REBIRTH_PLATE),
        (WARRIORS_BLADE, WARDING_CLOAK) => Some(RUNEBLADE_HARVESTER),
        (WARRIORS_BLADE, OGRE_BELT) => Some(CRIMSON_LIFEBLADE),
        (WARRIORS_BLADE, HUNTSMAN_BOW) => Some(BONEBREAKER_BLADE),
        (WARRIORS_BLADE, ARCHMAGE_ROD) => Some(SPELL_EDGE),
        (LINKED_MAIL, LINKED_MAIL) => Some(THORNPLATE),
        (LINKED_MAIL, WARDING_CLOAK) => Some(STONEWARD_AEGIS),
        (LINKED_MAIL, OGRE_BELT) => Some(MOUNTAINHEART),
        (LINKED_MAIL, HUNTSMAN_BOW) => Some(EVASION_CLOAK),
        (LINKED_MAIL, ARCHMAGE_ROD) => Some(STORM_IDOL),
        (WARDING_CLOAK, WARDING_CLOAK) => Some(WYRMCLAW_MANTLE),
        (WARDING_CLOAK, OGRE_BELT) => Some(GALE_CHARM),
        (WARDING_CLOAK, HUNTSMAN_BOW) => Some(WARDING_BLADE),
        (WARDING_CLOAK, ARCHMAGE_ROD) => Some(DOOMSPIRE_CROWN),
        (OGRE_BELT, OGRE_BELT) => Some(BULWARK_VALOR),
        (OGRE_BELT, HUNTSMAN_BOW) => Some(RALLY_HORN),
        (OGRE_BELT, ARCHMAGE_ROD) => Some(BLIGHT_TOME),
        (HUNTSMAN_BOW, HUNTSMAN_BOW) => Some(TWIN_SHOT_BOW),
        (HUNTSMAN_BOW, ARCHMAGE_ROD) => Some(FURYBRAND),
        (ARCHMAGE_ROD, ARCHMAGE_ROD) => Some(ARCHONS_STAFF),
        _ => None,
    }
}

fn b(stat: StatType, value: f64) -> ItemStatBonus {
    ItemStatBonus { stat, value, is_multiplicative: false }
}
fn bm(stat: StatType, value: f64) -> ItemStatBonus {
    ItemStatBonus { stat, value, is_multiplicative: true }
}
fn def(
    item_type: ItemType,
    name: &str,
    symbol: &str,
    description: &str,
    combined: bool,
    bonuses: Vec<ItemStatBonus>,
) -> (ItemType, ItemDefinition) {
    (
        item_type,
        ItemDefinition {
            item_type,
            name: name.to_string(),
            symbol: symbol.to_string(),
            description: description.to_string(),
            bonuses,
            is_combined: combined,
        },
    )
}

pub fn registry_definitions() -> &'static HashMap<ItemType, ItemDefinition> {
    static DEFS: OnceLock<HashMap<ItemType, ItemDefinition>> = OnceLock::new();
    DEFS.get_or_init(|| {
        use ItemType::*;
        use StatType::*;
        [
            def(WARRIORS_BLADE, "Warrior's Blade", "LS", "+15 Attack", false, vec![b(ATTACK, 15.0)]),
            def(LINKED_MAIL, "Linked Mail", "CV", "+20 Defense", false, vec![b(DEFENSE, 20.0)]),
            def(WARDING_CLOAK, "Warding Cloak", "NC", "+20 Resistance", false, vec![b(RESISTANCE, 20.0)]),
            def(OGRE_BELT, "Ogre Belt", "GB", "+150 Health", false, vec![b(HEALTH, 150.0)]),
            def(HUNTSMAN_BOW, "Huntsman Bow", "RB", "+15% Attack Speed", false, vec![bm(ATTACK_SPEED, 0.15)]),
            def(ARCHMAGE_ROD, "Archmage Rod", "NR", "+20% Spell Power", false, vec![bm(SPELL_POWER, 0.20)]),
            def(LIMITLESS_EDGE, "Limitless Edge", "IE", "+35 Attack", true, vec![b(ATTACK, 35.0)]),
            def(REBIRTH_PLATE, "Rebirth Plate", "GA", "+15 Attack, +20 Defense, +50 Health", true,
                vec![b(ATTACK, 15.0), b(DEFENSE, 20.0), b(HEALTH, 50.0)]),
            def(RUNEBLADE_HARVESTER, "Runeblade Harvester", "HG", "+15 Attack, +20 Resistance, +10% Life Steal", true,
                vec![b(ATTACK, 15.0), b(RESISTANCE, 20.0), b(LIFE_STEAL, 0.10)]),
            def(CRIMSON_LIFEBLADE, "Crimson Lifeblade", "BT", "+15 Attack, +150 Health, +15% Life Steal", true,
                vec![b(ATTACK, 15.0), b(HEALTH, 150.0), b(LIFE_STEAL, 0.15)]),
            def(BONEBREAKER_BLADE, "Bonebreaker Blade", "BK", "+20 Attack, +20% Attack Speed", true,
                vec![b(ATTACK, 20.0), bm(ATTACK_SPEED, 0.20)]),
            def(SPELL_EDGE, "Spellblade", "SB", "+20 Attack, +25% Spell Power", true,
                vec![b(ATTACK, 20.0), bm(SPELL_POWER, 0.25)]),
            def(THORNPLATE, "Thornplate", "BV", "+45 Defense", true, vec![b(DEFENSE, 45.0)]),
            def(STONEWARD_AEGIS, "Stoneward Aegis", "GS", "+25 Defense, +25 Resistance", true,
                vec![b(DEFENSE, 25.0), b(RESISTANCE, 25.0)]),
            def(MOUNTAINHEART, "Mountainheart", "WA", "+20 Defense, +200 Health", true,
                vec![b(DEFENSE, 20.0), b(HEALTH, 200.0)]),
            def(EVASION_CLOAK, "Evasion Cloak", "PD", "+20 Defense, +15% Attack Speed, +50 Health", true,
                vec![b(DEFENSE, 20.0), bm(ATTACK_SPEED, 0.15), b(HEALTH, 50.0)]),
            def(STORM_IDOL, "Storm Idol", "IS", "+20 Defense, +25% Spell Power", true,
                vec![b(DEFENSE, 20.0), bm(SPELL_POWER, 0.25)]),
            def(WYRMCLAW_MANTLE, "Wyrmclaw Mantle", "DC", "+45 Resistance", true, vec![b(RESISTANCE, 45.0)]),
            def(GALE_CHARM, "Zephyr", "ZP", "+20 Resistance, +200 Health", true,
                vec![b(RESISTANCE, 20.0), b(HEALTH, 200.0)]),
            def(WARDING_BLADE, "Warding Blade", "WE", "+20 Resistance, +15% Attack Speed, +5 Mana Regen", true,
                vec![b(RESISTANCE, 20.0), bm(ATTACK_SPEED, 0.15), b(MANA_REGEN, 5.0)]),
            def(DOOMSPIRE_CROWN, "Doomspire Crown", "RD", "+25 Resistance, +30% Spell Power", true,
                vec![b(RESISTANCE, 25.0), bm(SPELL_POWER, 0.30)]),
            def(BULWARK_VALOR, "Bulwark Valor", "TR", "+350 Health", true, vec![b(HEALTH, 350.0)]),
            def(RALLY_HORN, "Rally Horn", "ZH", "+150 Health, +15% Attack Speed, +10% Life Steal", true,
                vec![b(HEALTH, 150.0), bm(ATTACK_SPEED, 0.15), b(LIFE_STEAL, 0.10)]),
            def(BLIGHT_TOME, "Blight Tome", "MN", "+150 Health, +25% Spell Power", true,
                vec![b(HEALTH, 150.0), bm(SPELL_POWER, 0.25)]),
            def(TWIN_SHOT_BOW, "Twin Shot Bow", "RH", "+35% Attack Speed", true,
                vec![bm(ATTACK_SPEED, 0.35)]),
            def(FURYBRAND, "Furybrand", "GR", "+20% Attack Speed, +25% Spell Power", true,
                vec![bm(ATTACK_SPEED, 0.20), bm(SPELL_POWER, 0.25)]),
            def(ARCHONS_STAFF, "Archon's Staff", "AR", "+45% Spell Power, +5 Mana Regen", true,
                vec![bm(SPELL_POWER, 0.45), b(MANA_REGEN, 5.0)]),
        ]
        .into_iter()
        .collect()
    })
}
