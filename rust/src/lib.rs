//! MicroAutoChess engine — Rust port of `csharp/MicroAutoChess.Core`.
//!
//! Behavioral parity with the C# engine (same mechanics, numbers, config
//! schema and RL-host protocol), not bit-exact seeded traces. See
//! `docs/agents/CONTEXT.md` in the repo root for the C# architecture this
//! mirrors. Rendering-only APIs (PrintBoard/CoordToPixel) are omitted.
//!
//! # Layout
//!
//! Modules are grouped into domain directories:
//! - [`foundation`]: primitive enums, IDs, and deterministic RNG.
//! - [`config`]: game/config schema, YAML parser, and role definitions.
//! - [`engine`]: units, board/pathfinding, items, spells, statuses, combat.
//! - [`game`]: match manager, players, agents, DTOs, PvE, headless, replay.
//! - [`ui`]: shared UI controller and icon painters.
//!
//! Flat top-level module paths (`microautochess::params`, `microautochess::combat`,
//! `microautochess::headless`, ...) remain available as compatibility
//! re-exports so existing callers need not change.
#![allow(non_camel_case_types, dead_code)]

use std::cell::RefCell;
use std::rc::Rc;

pub mod config;
pub mod engine;
pub mod foundation;
pub mod game;
pub mod ui;

// Compatibility facade: keep the original flat module names public.
pub use config::{params, roles, yaml};
pub use engine::{board, combat, items, spells, status, traits, unit};
pub use foundation::{rng, types};
pub use game::{agent_api, agents, bag, dto, headless, manager, player, pve, replay, sandbox};
pub use ui::{icons, pve_game, rich_text};

pub type UnitRef = Rc<RefCell<unit::Unit>>;
pub type PlayerRef = Rc<RefCell<player::Player>>;
pub type BoardRef = Rc<RefCell<board::Board>>;
pub type ItemRef = Rc<RefCell<items::Item>>;
pub type SpellRef = Rc<RefCell<spells::Spell>>;
pub type LogRef = Rc<RefCell<Vec<combat::CombatEvent>>>;
pub type Pos = (i32, i32);
