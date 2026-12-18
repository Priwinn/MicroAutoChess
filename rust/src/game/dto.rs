use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::params::GameParams;
use crate::{BoardRef, ItemRef, PlayerRef, Pos, UnitRef};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchPairingDto {
    pub player1_id: i32,
    pub player2_id: i32,
    pub is_ghost_match: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CombatResult {
    pub player1_id: i32,
    pub player2_id: i32,
    /// 1 = Player1 won, 2 = Player2 won, 0 = draw.
    pub winner: i32,
    pub damage_to_loser: i32,
    pub surviving_units: i32,
    pub is_ghost_match: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayerActionType {
    BUY_UNIT,
    SELL_UNIT,
    REROLL_SHOP,
    MOVE_UNIT,
    BUY_EXPERIENCE,
    LOCK_SHOP,
    EQUIP_ITEM,
    PICK_CHOICE,
    SET_MIXER,
}

#[derive(Debug)]
pub struct PlayerAction {
    pub player_id: i32,
    pub action_type: PlayerActionType,
    pub shop_index: Option<i32>,
    pub target_unit: Option<UnitRef>,
    pub from_position: Option<Pos>,
    pub to_position: Option<Pos>,
    pub equip_item: Option<ItemRef>,
    pub equip_target_unit: Option<UnitRef>,
    pub choice_index: Option<usize>,
    pub mixer_allocation: Option<[i32; 4]>,
}

impl PlayerAction {
    pub fn new(player_id: i32, action_type: PlayerActionType) -> Self {
        Self {
            player_id,
            action_type,
            shop_index: None,
            target_unit: None,
            from_position: None,
            to_position: None,
            equip_item: None,
            equip_target_unit: None,
            choice_index: None,
            mixer_allocation: None,
        }
    }

    pub fn pick_choice(player_id: i32, choice_index: usize) -> Self {
        let mut a = Self::new(player_id, PlayerActionType::PICK_CHOICE);
        a.choice_index = Some(choice_index);
        a
    }

    pub fn set_mixer(player_id: i32, mixer_allocation: [i32; 4]) -> Self {
        let mut a = Self::new(player_id, PlayerActionType::SET_MIXER);
        a.mixer_allocation = Some(mixer_allocation);
        a
    }
}

#[derive(Clone, Debug)]
pub struct PlayerActionResult {
    pub success: bool,
    pub message: String,
}

impl PlayerActionResult {
    pub fn ok(msg: &str) -> Self {
        Self { success: true, message: msg.to_string() }
    }
    pub fn fail(msg: &str) -> Self {
        Self { success: false, message: msg.to_string() }
    }
}

/// Serializable action types for external agents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DtoActionType {
    DONE,
    BUY_UNIT,
    SELL_UNIT,
    REROLL_SHOP,
    MOVE_UNIT,
    BUY_EXPERIENCE,
    LOCK_SHOP,
    EQUIP_ITEM,
    PICK_CHOICE,
    SET_MIXER,
}

/// Serializable player action: units by position [x,y] (bench [-team, idx]),
/// items by inventory index. Never live object references.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerActionDto {
    pub player_id: i32,
    #[serde(rename = "type")]
    pub action_type: DtoActionType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shop_index: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<[i32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<[i32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_index: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mixer_allocation: Option<[i32; 4]>,
}

impl PlayerActionDto {
    pub fn done(player_id: i32) -> Self {
        Self { player_id, action_type: DtoActionType::DONE, shop_index: None, from: None, to: None, item_index: None, choice_index: None, mixer_allocation: None }
    }
    pub fn buy(player_id: i32, shop_index: i32) -> Self {
        Self { player_id, action_type: DtoActionType::BUY_UNIT, shop_index: Some(shop_index), from: None, to: None, item_index: None, choice_index: None, mixer_allocation: None }
    }
    pub fn reroll(player_id: i32) -> Self {
        Self { player_id, action_type: DtoActionType::REROLL_SHOP, shop_index: None, from: None, to: None, item_index: None, choice_index: None, mixer_allocation: None }
    }
    pub fn buy_experience(player_id: i32) -> Self {
        Self { player_id, action_type: DtoActionType::BUY_EXPERIENCE, shop_index: None, from: None, to: None, item_index: None, choice_index: None, mixer_allocation: None }
    }
    pub fn lock_shop(player_id: i32) -> Self {
        Self { player_id, action_type: DtoActionType::LOCK_SHOP, shop_index: None, from: None, to: None, item_index: None, choice_index: None, mixer_allocation: None }
    }
    pub fn sell(player_id: i32, unit_pos: Pos) -> Self {
        Self { player_id, action_type: DtoActionType::SELL_UNIT, shop_index: None, from: Some([unit_pos.0, unit_pos.1]), to: None, item_index: None, choice_index: None, mixer_allocation: None }
    }
    pub fn move_unit(player_id: i32, from: Pos, to: Pos) -> Self {
        Self { player_id, action_type: DtoActionType::MOVE_UNIT, shop_index: None, from: Some([from.0, from.1]), to: Some([to.0, to.1]), item_index: None, choice_index: None, mixer_allocation: None }
    }
    pub fn equip(player_id: i32, inventory_index: i32, unit_pos: Pos) -> Self {
        Self { player_id, action_type: DtoActionType::EQUIP_ITEM, shop_index: None, from: Some([unit_pos.0, unit_pos.1]), to: None, item_index: Some(inventory_index), choice_index: None, mixer_allocation: None }
    }
    pub fn pick_choice(player_id: i32, choice_index: usize) -> Self {
        Self { player_id, action_type: DtoActionType::PICK_CHOICE, shop_index: None, from: None, to: None, item_index: None, choice_index: Some(choice_index), mixer_allocation: None }
    }
    pub fn set_mixer(player_id: i32, allocation: [i32; 4]) -> Self {
        Self { player_id, action_type: DtoActionType::SET_MIXER, shop_index: None, from: None, to: None, item_index: None, choice_index: None, mixer_allocation: Some(allocation) }
    }
}

/// Outcome of picking one option inside an Armory/choice modal (`PendingChoice`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE", rename_all_fields = "camelCase")]
pub enum ChoiceOptionKind {
    CashoutCounter {
        counter_key: String,
        gold_per_unit: f64,
        bonus_components: i32,
    },
    KeepRising,
    GrantItem { item_type: String },
    SelectFeaturedTrait { trait_key: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChoiceOption {
    pub label: String,
    pub description: String,
    pub kind: ChoiceOptionKind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingChoice {
    pub id: String,
    pub title: String,
    pub options: Vec<ChoiceOption>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HexOverlaySnapshot {
    pub position: [i32; 2],
    pub tag: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitSnapshot {
    pub unit_id: i32,
    pub unit_type: String,
    pub level: i32,
    pub rarity: String,
    pub position: Option<[i32; 2]>,
    pub on_bench: bool,
    pub bench_index: Option<i32>,
    pub items: Vec<String>,
    pub cost: i32,
    pub sell_value: i32,
    pub spell_name: Option<String>,
    pub current_health: f64,
    pub max_health: f64,
    /// Trait keys (e.g. "bulwark").
    pub traits: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShopSlotSnapshot {
    pub index: i32,
    pub is_empty: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_name: Option<String>,
    pub level: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rarity: Option<String>,
    pub cost: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpponentSnapshot {
    pub player_id: i32,
    pub is_alive: bool,
    pub health: i32,
    pub level: i32,
    pub board_count: i32,
    pub total_board_level: i32,
    pub board_units: Vec<UnitSnapshot>,
    /// Bench slots (same shape as the observing player's own bench).
    pub bench: Vec<Option<UnitSnapshot>>,
    /// Unequipped items held by this opponent (enum-name strings).
    pub item_inventory: Vec<String>,
}

/// One remaining carousel draft entry (champion + held item).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CarouselEntrySnapshot {
    pub unit_type: String,
    pub rarity: String,
    pub cost: i32,
    pub item: Option<String>,
}

/// A completed carousel pick, in pick order.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CarouselPickSnapshot {
    pub player_id: i32,
    pub entry: CarouselEntrySnapshot,
}

/// Carousel draft state; present in `Observation` only during the
/// CAROUSEL phase.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CarouselSnapshot {
    pub entries: Vec<CarouselEntrySnapshot>,
    /// Pick order (player ids, lowest HP first).
    pub order: Vec<i32>,
    pub next_index: usize,
    pub current_picker: Option<i32>,
    pub picks: Vec<CarouselPickSnapshot>,
    /// Seconds elapsed in the current turn (0 when the timer is unlimited).
    pub turn_elapsed: f64,
    /// Seconds per turn (0 = unlimited).
    pub turn_duration: f64,
    pub picked_this_turn: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Observation {
    pub player_id: i32,
    pub round: i32,
    pub phase: String,
    pub gold: i32,
    pub health: i32,
    pub level: i32,
    pub experience: i32,
    pub xp_to_next_level: i32,
    pub max_level: i32,
    pub max_units_on_board: i32,
    pub shop_locked: bool,
    pub is_alive: bool,
    pub alive_count: i32,
    pub player_count: i32,
    pub bench: Vec<Option<UnitSnapshot>>,
    pub board_units: Vec<UnitSnapshot>,
    pub shop: Vec<ShopSlotSnapshot>,
    pub item_inventory: Vec<String>,
    pub bag_remaining: BTreeMap<String, i32>,
    pub opponents: Vec<OpponentSnapshot>,
    /// Carousel draft state; only present during the CAROUSEL phase.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carousel: Option<CarouselSnapshot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_choices: Vec<PendingChoice>,
    #[serde(default)]
    pub mixer_allocation: [i32; 4],
    #[serde(default)]
    pub mixer_budget: i32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hex_overlays: Vec<HexOverlaySnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub featured_band: Option<String>,
}

/// Live view handed to in-engine AI players (C# PlayerGameState equivalent).
pub struct PlayerGameState {
    pub player_id: i32,
    pub player: PlayerRef,
    pub board: BoardRef,
    pub params: Rc<GameParams>,
    pub current_round: i32,
}
