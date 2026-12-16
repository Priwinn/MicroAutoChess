//! MicroAutoChess engine — Rust port of `csharp/MicroAutoChess.Core`.
//!
//! Behavioral parity with the C# engine (same mechanics, numbers, config
//! schema and RL-host protocol), not bit-exact seeded traces. See
//! `docs/agents/CONTEXT.md` in the repo root for the C# architecture this
//! mirrors. Rendering-only APIs (PrintBoard/CoordToPixel) are omitted.
#![allow(non_camel_case_types, dead_code)]

use std::cell::RefCell;
use std::rc::Rc;

pub mod agent_api;
pub mod agents;
pub mod bag;
pub mod board;
pub mod combat;
pub mod dto;
pub mod headless;
pub mod icons;
pub mod items;
pub mod manager;
pub mod params;
pub mod player;
pub mod pve;
pub mod pve_game;
pub mod replay;
pub mod rng;
pub mod roles;
pub mod spells;
pub mod status;
pub mod traits;
pub mod types;
pub mod unit;
pub mod yaml;

pub type UnitRef = Rc<RefCell<unit::Unit>>;
pub type PlayerRef = Rc<RefCell<player::Player>>;
pub type BoardRef = Rc<RefCell<board::Board>>;
pub type ItemRef = Rc<RefCell<items::Item>>;
pub type SpellRef = Rc<RefCell<spells::Spell>>;
pub type LogRef = Rc<RefCell<Vec<combat::CombatEvent>>>;
pub type Pos = (i32, i32);
