use std::collections::BTreeMap;
use std::rc::Rc;

use crate::board::{Board, BoardKind};
use crate::params::GameParams;
use crate::types::{Team, UnitRarity, UnitType};
use crate::{BoardRef, PlayerRef, Pos, UnitRef};

#[derive(Clone, Debug)]
pub struct LevelConfig {
    pub board_size: Pos,
    pub board_type: String,
    pub units: BTreeMap<Pos, UnitType>,
    pub budget_inc: i32,
}

impl LevelConfig {
    pub fn new(board_size: Pos, units: BTreeMap<Pos, UnitType>, budget_inc: i32, board_type: &str) -> Self {
        Self { board_size, board_type: board_type.to_string(), units, budget_inc }
    }
}

fn units_map(pairs: &[(Pos, UnitType)]) -> BTreeMap<Pos, UnitType> {
    pairs.iter().copied().collect()
}

fn tank_grid(width: i32, rows: i32) -> BTreeMap<Pos, UnitType> {
    let mut d = BTreeMap::new();
    for i in 0..width {
        for j in 0..rows {
            d.insert((i, j), UnitType::new("tank"));
        }
    }
    d
}

pub fn level1() -> LevelConfig {
    LevelConfig::new((7, 8), units_map(&[((3, 3), UnitType::new("tank")), ((2, 1), UnitType::new("archer"))]), 3, "hex")
}
pub fn level2() -> LevelConfig {
    LevelConfig::new((7, 8), units_map(&[((3, 3), UnitType::new("tank")), ((2, 1), UnitType::new("mage")), ((2, 3), UnitType::new("warrior"))]), 0, "hex")
}
pub fn level3() -> LevelConfig {
    LevelConfig::new((7, 8), units_map(&[((3, 3), UnitType::new("tank")), ((0, 0), UnitType::new("archer")), ((1, 0), UnitType::new("archer"))]), 1, "hex")
}
pub fn level4() -> LevelConfig {
    LevelConfig::new((7, 8), units_map(&[((3, 3), UnitType::new("tank")), ((2, 3), UnitType::new("warrior")), ((0, 0), UnitType::new("archer")), ((1, 0), UnitType::new("archer"))]), 0, "hex")
}
pub fn level5() -> LevelConfig {
    LevelConfig::new((7, 8), units_map(&[
        ((3, 3), UnitType::new("tank")), ((2, 3), UnitType::new("tank")),
        ((0, 2), UnitType::new("assassin")), ((1, 2), UnitType::new("assassin")), ((2, 2), UnitType::new("assassin")),
    ]), 1, "hex")
}
pub fn level6() -> LevelConfig {
    LevelConfig::new((7, 8), (0..7).map(|x| ((x, 0), UnitType::new("archer"))).collect(), 0, "hex")
}
pub fn level7() -> LevelConfig {
    LevelConfig::new((7, 8), (0..6).map(|x| ((x, 3), UnitType::new("tank"))).collect(), 0, "hex")
}
pub fn level8() -> LevelConfig {
    LevelConfig::new((7, 8), (0..7).map(|x| ((x, 3), UnitType::new("warrior"))).collect(), 1, "hex")
}
pub fn level9() -> LevelConfig {
    let mut m: BTreeMap<Pos, UnitType> = (0..7).map(|x| ((x, 0), UnitType::new("mage"))).collect();
    m.insert((3, 3), UnitType::new("tank"));
    LevelConfig::new((7, 8), m, 1, "hex")
}
pub fn level_tanks_test() -> LevelConfig {
    LevelConfig::new((7, 8), tank_grid(7, 4), 9, "hex")
}
pub fn level_tanks() -> LevelConfig {
    LevelConfig::new((7, 8), tank_grid(7, 4), 2, "hex")
}
pub fn tanks_solution() -> LevelConfig {
    LevelConfig::new((7, 8), units_map(&[
        ((1, 4), UnitType::new("tank")), ((2, 4), UnitType::new("tank")), ((3, 4), UnitType::new("tank")),
        ((4, 4), UnitType::new("tank")), ((5, 4), UnitType::new("tank")), ((6, 4), UnitType::new("tank")),
        ((6, 6), UnitType::new("archer")), ((5, 7), UnitType::new("archer")), ((6, 7), UnitType::new("archer")),
    ]), 9, "hex")
}
pub fn tanks_solution_mirror() -> LevelConfig {
    LevelConfig::new((7, 8), units_map(&[
        ((1, 3), UnitType::new("tank")), ((2, 3), UnitType::new("tank")), ((3, 3), UnitType::new("tank")),
        ((4, 3), UnitType::new("tank")), ((5, 3), UnitType::new("tank")), ((0, 3), UnitType::new("tank")),
        ((0, 1), UnitType::new("archer")), ((1, 0), UnitType::new("archer")), ((0, 0), UnitType::new("archer")),
    ]), 9, "hex")
}

pub fn levels() -> Vec<LevelConfig> {
    vec![
        level_tanks_test(),
        level1(),
        level2(),
        level3(),
        level4(),
        level5(),
        level6(),
        level7(),
        level8(),
        level9(),
        level_tanks(),
    ]
}

/// Fresh boards carry default players capped at the starting level (3), so
/// placing a full enemy formation through PlaceBoardUnit silently fails for
/// every unit past the third — those units have no board cell, pathfinding
/// sees empty space where they stand, and their moves always fail. Raise
/// the throwaway default players' capacity during PvE setup (real rosters
/// are tracked by the PvEGame's own Player objects afterwards).
fn raise_board_capacity(board: &BoardRef) {
    let players: Vec<PlayerRef> = board.borrow().players.values().cloned().collect();
    for p in players {
        p.borrow_mut().max_units_on_board = 99;
    }
}

/// Raise one team's board-player capacity (enemy formations exceed level
/// caps by design; the human player's cap must stay level-based).
fn raise_team_capacity(board: &BoardRef, team: Team) {
    if let Some(p) = board.borrow().players.get(&team).cloned() {
        p.borrow_mut().max_units_on_board = 99;
    }
}

/// Place formation units without triggering star-up merges (the C# board
/// dummy for TEAM_1 has UnitLevelUp=false, so initial setup never merges;
/// round transitions re-place through the real enemy player whose params
/// have merging on — suppress it just for the placement, then restore).
fn with_levelup_suppressed(player: &PlayerRef, f: impl FnOnce()) {
    let old = player.borrow().params.clone();
    let mut np = old.clone_params();
    np.unit_level_up = false;
    player.borrow_mut().params = Rc::new(np);
    f();
    player.borrow_mut().params = old;
}

#[derive(Clone)]
pub enum PvEConfig {
    Level(LevelConfig),
    Units(Vec<UnitRef>),
}

pub struct PvERoundManager {
    configs: Vec<PvEConfig>,
    pub initial_budget: i32,
    pub player_budget: i32,
    pub params: Option<Rc<GameParams>>,
    round_index: usize,
}

impl PvERoundManager {
    pub fn new(configs: Vec<PvEConfig>, initial_budget: i32, params: Option<Rc<GameParams>>) -> Self {
        let first_inc = match configs.first() {
            Some(PvEConfig::Level(lc)) => lc.budget_inc,
            _ => 0,
        };
        let initial = initial_budget + first_inc;
        Self {
            configs,
            initial_budget: initial,
            player_budget: initial,
            params,
            round_index: 0,
        }
    }

    pub fn from_levels(levels: Vec<LevelConfig>, initial_budget: i32, params: Option<Rc<GameParams>>) -> Self {
        Self::new(levels.into_iter().map(PvEConfig::Level).collect(), initial_budget, params)
    }

    fn unit_params(&self) -> Rc<GameParams> {
        self.params.clone().unwrap_or_else(crate::params::default_params)
    }

    fn clone_unit_list(units: &[UnitRef]) -> Vec<UnitRef> {
        units
            .iter()
            .map(|u| {
                let c = crate::unit::Unit::clone_one(u);
                c.borrow_mut().position = None;
                c
            })
            .collect()
    }

    pub fn add_config(&mut self, units: Vec<UnitRef>) {
        self.configs.push(PvEConfig::Units(Self::clone_unit_list(&units)));
    }

    pub fn current_round(&self) -> usize {
        self.round_index
    }
    pub fn num_rounds(&self) -> usize {
        self.configs.len()
    }

    pub fn advance_round(&mut self) -> bool {
        if self.round_index + 1 < self.configs.len() {
            self.round_index += 1;
            if let PvEConfig::Level(lc) = &self.configs[self.round_index] {
                self.player_budget += lc.budget_inc;
            }
            true
        } else {
            false
        }
    }

    pub fn reset_to_start(&mut self) {
        self.round_index = 0;
        self.player_budget = self.initial_budget;
    }

    pub fn setup_round(&self) -> Result<(BoardRef, Vec<UnitRef>, Vec<UnitRef>), String> {
        if self.configs.is_empty() {
            return Err("No configs available".into());
        }
        match &self.configs[self.round_index] {
            PvEConfig::Level(lc) => Ok(self.setup_board_from_config(lc)),
            PvEConfig::Units(units) => {
                let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, (7, 8))));
                raise_board_capacity(&board);
                let mut placed = Vec::new();
                for u in units {
                    let nu = crate::unit::Unit::clone_one(u);
                    let pos = u.borrow().position;
                    nu.borrow_mut().position = pos;
                    if let Some(pos) = pos {
                        if board.borrow().is_valid_position(pos) {
                            board.borrow_mut().place_board_unit(&nu, pos);
                            placed.push(nu);
                        }
                    }
                }
                Ok((board, placed, Vec::new()))
            }
        }
    }

    pub fn apply_round_to_board(&self, board: &BoardRef, player1: &PlayerRef, player2: &PlayerRef) {
        raise_team_capacity(board, Team::TEAM_1);
        board.borrow_mut().reset_board();
        // Snapshot the player's roster, then clear BOTH rosters (and any
        // board-default dicts) before re-placement: stale dict entries at
        // the same positions make PlaceBoardUnit reject every placement
        // (AddUnitToBoard occupied check), leaving cells empty.
        let player_units: Vec<UnitRef> = player2.borrow().units_on_board.values().flatten().cloned().collect();
        player1.borrow_mut().units_on_board.clear();
        player2.borrow_mut().units_on_board.clear();
        {
            let board_players: Vec<PlayerRef> = board.borrow().players.values().cloned().collect();
            for p in board_players {
                p.borrow_mut().units_on_board.clear();
            }
        }
        let mut enemy_units: Vec<UnitRef> = Vec::new();
        match &self.configs[self.round_index] {
            PvEConfig::Level(lc) => {
                enemy_units = self.place_units_from_config(board, lc, Team::TEAM_1);
            }
            PvEConfig::Units(list) => {
                let place_snapshot = |enemy_units: &mut Vec<UnitRef>| {
                    for u in list {
                        let nu = crate::unit::Unit::clone_one(u);
                        nu.borrow_mut().team = Team::TEAM_1;
                        let pos = nu.borrow().position;
                        if let Some(pos) = pos {
                            board.borrow_mut().place_board_unit(&nu, pos);
                            enemy_units.push(nu);
                        }
                    }
                };
                match board.borrow().players.get(&Team::TEAM_1).cloned() {
                    Some(p) => with_levelup_suppressed(&p, || place_snapshot(&mut enemy_units)),
                    None => place_snapshot(&mut enemy_units),
                }
            }
        }
        {
            let mut p1 = player1.borrow_mut();
            for eu in &enemy_units {
                if let Some(pos) = eu.borrow().position {
                    p1.units_on_board.insert(pos, Some(eu.clone()));
                }
            }
        }
        for u in player_units {
            u.borrow_mut().round_reset();
            // Restore at the prep placement captured at combat start, NOT the
            // combat-end position: the freshly placed enemy formation may
            // occupy combat-end cells, and place_board_unit silently rejects
            // occupied cells (which used to lose the unit entirely). Fall
            // back to a free own-half cell, then to the bench.
            let want = u.borrow().initial_position.or_else(|| u.borrow().position);
            let mut placed = false;
            if let Some(pos) = want {
                placed = board.borrow_mut().place_board_unit(&u, pos);
            }
            if !placed {
                let free = {
                    let b = board.borrow();
                    b.get_initial_positions(Team::TEAM_2).into_iter().find(|p| b.is_empty_cell(*p))
                };
                if let Some(pos) = free {
                    placed = board.borrow_mut().place_board_unit(&u, pos);
                }
            }
            if !placed {
                board.borrow_mut().add_bench_unit(Team::TEAM_2, &u, -1);
            }
        }
    }

    fn setup_board_from_config(&self, cfg: &LevelConfig) -> (BoardRef, Vec<UnitRef>, Vec<UnitRef>) {
        let board = Rc::new(std::cell::RefCell::new(Board::new(
            BoardKind::from_name(&cfg.board_type),
            cfg.board_size,
        )));
        raise_board_capacity(&board);
        let enemy = self.place_units_from_config(&board, cfg, Team::TEAM_1);
        (board, enemy, Vec::new())
    }

    fn place_units_from_config(&self, board: &BoardRef, cfg: &LevelConfig, team: Team) -> Vec<UnitRef> {
        raise_team_capacity(board, team);
        let params = self.unit_params();
        let mut placed: Vec<UnitRef> = Vec::new();
        let team_player = board.borrow().players.get(&team).cloned();
        let place_all = |placed: &mut Vec<UnitRef>| {
            for (pos, ut) in &cfg.units {
                if board.borrow().is_valid_position(*pos) && board.borrow().is_empty_cell(*pos) {
                    let u = crate::unit::Unit::new(*ut, UnitRarity::COMMON, team, params.clone());
                    u.borrow_mut().position = Some(*pos);
                    let mh = u.borrow().get_max_health();
                    u.borrow_mut().current_health = mh;
                    board.borrow_mut().place_board_unit(&u, *pos);
                    placed.push(u);
                }
            }
        };
        match &team_player {
            Some(p) => with_levelup_suppressed(p, || place_all(&mut placed)),
            None => place_all(&mut placed),
        }
        placed
    }

    pub fn spend_budget(&mut self, amount: i32) -> bool {
        if amount <= 0 {
            return true;
        }
        if self.player_budget >= amount {
            self.player_budget -= amount;
            true
        } else {
            false
        }
    }

    pub fn add_budget(&mut self, amount: i32) {
        if amount > 0 {
            self.player_budget += amount;
        }
    }
}
