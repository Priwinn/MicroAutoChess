use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};
use std::rc::Rc;

use crate::player::Player;
use crate::types::{CellType, Team};
use crate::{ItemRef, PlayerRef, Pos, UnitRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardKind {
    Base,
    Square,
    Hex,
    DiagonalSquare,
}

impl BoardKind {
    pub fn from_name(name: &str) -> BoardKind {
        match name {
            "square" => BoardKind::Square,
            "diagonal_square" => BoardKind::DiagonalSquare,
            "hex" => BoardKind::Hex,
            _ => BoardKind::Hex,
        }
    }
    pub fn range_offset(self) -> f64 {
        match self {
            BoardKind::Square | BoardKind::DiagonalSquare => 0.25,
            BoardKind::Hex => 1.0 / 6.0,
            BoardKind::Base => 0.0,
        }
    }
}

#[derive(Debug)]
pub struct BoardCell {
    pub position: Pos,
    pub unit: Option<UnitRef>,
    pub cell_type: CellType,
}

impl BoardCell {
    pub fn new(position: Pos) -> Self {
        Self { position, unit: None, cell_type: CellType::EMPTY }
    }
    pub fn is_empty(&self) -> bool {
        self.unit.is_none() && self.cell_type == CellType::EMPTY
    }
    pub fn is_planned(&self) -> bool {
        self.cell_type == CellType::PLANNED
    }
    pub fn is_occupied(&self) -> bool {
        self.cell_type == CellType::UNIT
    }
    pub fn place_unit(&mut self, unit: &UnitRef) {
        assert!(self.is_empty() || self.is_planned(), "cell {:?} is not empty or planned", self.position);
        self.unit = Some(unit.clone());
        self.cell_type = CellType::UNIT;
        unit.borrow_mut().position = Some(self.position);
    }
    pub fn remove_unit(&mut self) -> UnitRef {
        let u = self.unit.take().expect("tried to remove unit from empty cell");
        self.cell_type = CellType::EMPTY;
        u
    }
    pub fn set_planned(&mut self) {
        assert!(self.is_empty(), "cell {:?} is not empty", self.position);
        self.cell_type = CellType::PLANNED;
    }
}

#[derive(Debug)]
pub struct Board {
    pub kind: BoardKind,
    pub width: i32,
    pub height: i32,
    pub size: (i32, i32),
    pub bench_size: i32,
    pub cells: BTreeMap<Pos, BoardCell>,
    pub range_offset: f64,
    pub players: HashMap<Team, PlayerRef>,
}

fn oddr_to_axial(pos: Pos) -> Pos {
    let (x, y) = pos;
    (x - (y - (y & 1)) / 2, y)
}
fn axial_to_oddr(pos: Pos) -> Pos {
    let (q, r) = pos;
    (q + (r - (r & 1)) / 2, r)
}

impl Board {
    pub fn new(kind: BoardKind, size: (i32, i32)) -> Board {
        let (w, h) = size;
        let mut cells = BTreeMap::new();
        for x in 0..w {
            for y in 0..h {
                cells.insert((x, y), BoardCell::new((x, y)));
            }
        }
        // C# base ctor quirk: TEAM_1 dummy player has UnitLevelUp=false.
        let mut p1_params = crate::params::default_params().clone_params();
        p1_params.unit_level_up = false;
        let p1 = Player::new(1, Team::TEAM_1, Rc::new(p1_params));
        let p2 = Player::new(2, Team::TEAM_2, crate::params::default_params());
        let mut players = HashMap::new();
        players.insert(Team::TEAM_1, p1);
        players.insert(Team::TEAM_2, p2);
        Board {
            kind,
            width: w,
            height: h,
            size,
            bench_size: 9,
            cells,
            range_offset: kind.range_offset(),
            players,
        }
    }

    pub fn is_valid_position(&self, pos: Pos) -> bool {
        pos.0 >= 0 && pos.0 < self.width && pos.1 >= 0 && pos.1 < self.height
    }

    pub fn is_valid_initial_position(&self, pos: Pos, team: Team) -> bool {
        if !self.is_valid_position(pos) {
            return false;
        }
        match team {
            Team::TEAM_1 => pos.1 < self.height / 2,
            Team::TEAM_2 => pos.1 >= self.height / 2,
            _ => false,
        }
    }

    pub fn get_cell(&self, pos: Pos) -> &BoardCell {
        self.cells.get(&pos).expect("position out of bounds")
    }

    pub fn is_empty_cell(&self, pos: Pos) -> bool {
        self.cells.get(&pos).map(|c| c.is_empty()).unwrap_or(false)
    }

    pub fn is_planned_cell(&self, pos: Pos) -> bool {
        self.cells.get(&pos).map(|c| c.is_planned()).unwrap_or(false)
    }

    pub fn cell_unit(&self, pos: Pos) -> Option<UnitRef> {
        self.cells.get(&pos).and_then(|c| c.unit.clone())
    }

    pub fn get_units(&self) -> Vec<UnitRef> {
        self.cells.values().filter_map(|c| c.unit.clone()).collect()
    }

    pub fn all_units(&self) -> Vec<UnitRef> {
        self.get_units()
    }

    pub fn get_units_by_team(&self, team: Team) -> Vec<UnitRef> {
        self.get_units()
            .into_iter()
            .filter(|u| u.borrow().team == team)
            .collect()
    }

    pub fn get_bench_unit(&self, team: Team, bench_index: i32) -> Option<UnitRef> {
        self.players.get(&team)?.borrow().bench.get(&bench_index).cloned().flatten()
    }

    pub fn remove_bench_unit(&mut self, team: Team, bench_index: i32) -> Option<UnitRef> {
        let player = self.players.get(&team)?.clone();
        let mut p = player.borrow_mut();
        let u = p.bench.get(&bench_index).cloned().flatten();
        if u.is_some() {
            p.bench.insert(bench_index, None);
        }
        u
    }

    pub fn add_bench_unit(&mut self, team: Team, unit: &UnitRef, bench_index: i32) -> bool {
        let player = match self.players.get(&team) {
            Some(p) => p.clone(),
            None => return false,
        };
        let added = player.borrow_mut().add_unit_to_bench(unit, bench_index);
        if added && player.borrow().params.unit_level_up {
            self.check_unit_level_up(unit);
        }
        added
    }

    pub fn place_board_unit(&mut self, unit: &UnitRef, position: Pos) -> bool {
        if !self.cells.contains_key(&position) {
            return false;
        }
        if !self.is_empty_cell(position) {
            return false;
        }
        let team = unit.borrow().team;
        let Some(player) = self.players.get(&team).cloned() else { return false };
        if !player.borrow_mut().add_unit_to_board(unit, position) {
            return false;
        }
        self.cells.get_mut(&position).unwrap().place_unit(unit);
        if player.borrow().params.unit_level_up {
            self.check_unit_level_up(unit);
        }
        true
    }

    pub fn place_unit(&mut self, unit: &UnitRef, position: Pos) -> bool {
        if position.0 < 0 {
            let team = unit.borrow().team;
            return self.add_bench_unit(team, unit, position.1);
        }
        if !self.cells.contains_key(&position) {
            return false;
        }
        if !self.is_empty_cell(position) {
            return false;
        }
        let team = unit.borrow().team;
        let Some(player) = self.players.get(&team).cloned() else { return false };
        if !player.borrow_mut().add_unit_to_board(unit, position) {
            return false;
        }
        self.cells.get_mut(&position).unwrap().place_unit(unit);
        if player.borrow().params.unit_level_up {
            self.check_unit_level_up(unit);
        }
        true
    }

    /// Combat cell move (does not update player dictionaries, like C#).
    pub fn move_unit(&mut self, from_pos: Pos, to_pos: Pos) -> bool {
        if !self.cells.contains_key(&from_pos) || !self.cells.contains_key(&to_pos) {
            return false;
        }
        let from_unit = match self.cell_unit(from_pos) {
            Some(u) => u,
            None => return false,
        };
        from_unit.borrow_mut().planned_position = None;
        {
            let to_cell = self.cells.get(&to_pos).unwrap();
            let blocked = (to_cell.is_planned()
                && to_cell.unit.as_ref().map(|u| !Rc::ptr_eq(u, &from_unit)).unwrap_or(false))
                || to_cell.is_occupied();
            if blocked {
                return false;
            }
        }
        let unit = self.cells.get_mut(&from_pos).unwrap().remove_unit();
        self.cells.get_mut(&to_pos).unwrap().place_unit(&unit);
        true
    }

    pub fn remove_unit(&mut self, position: Pos) -> UnitRef {
        let u = self.cells.get_mut(&position).expect("remove from missing cell").remove_unit();
        let team = u.borrow().team;
        if let Some(p) = self.players.get(&team).cloned() {
            p.borrow_mut().remove_unit(&u);
        }
        u
    }

    pub fn remove_unit_from_cell(&mut self, position: Pos) -> Option<UnitRef> {
        let cell = self.cells.get_mut(&position)?;
        if cell.is_empty() {
            return None;
        }
        Some(cell.remove_unit())
    }

    pub fn set_planned(&mut self, position: Pos, unit: &UnitRef) -> Result<(), String> {
        let cell = self.cells.get_mut(&position).ok_or("cell missing")?;
        if cell.is_empty() {
            cell.set_planned();
            cell.unit = Some(unit.clone());
            Ok(())
        } else {
            Err(format!("Cell {position:?} is not empty or already planned"))
        }
    }

    pub fn reset_board(&mut self) {
        for cell in self.cells.values_mut() {
            cell.unit = None;
            cell.cell_type = CellType::EMPTY;
        }
    }

    pub fn check_unit_level_up(&mut self, unit: &UnitRef) {
        let (team, ut, lvl, max_star, is_token) = {
            let b = unit.borrow();
            (b.team, b.unit_type, b.level, b.params.max_star_level.max(1), b.is_placeable_token())
        };
        if is_token || lvl >= max_star {
            return;
        }
        let mut same: Vec<UnitRef> = Vec::new();
        if let Some(p) = self.players.get(&team).cloned() {
            let pb = p.borrow();
            for u in pb.bench.values().flatten() {
                let b = u.borrow();
                if b.unit_type == ut && b.level == lvl {
                    same.push(u.clone());
                }
            }
            for u in pb.units_on_board.values().flatten() {
                let b = u.borrow();
                if b.unit_type == ut && b.level == lvl {
                    same.push(u.clone());
                }
            }
        }
        if same.len() < 3 {
            return;
        }
        let leveled = crate::unit::Unit::clone_one(&same[0]);
        {
            let mut lb = leveled.borrow_mut();
            lb.level_up();
            // Combine persistent cross-round stacks and tags across the two consumed copies.
            for u in &same[1..3] {
                let ub = u.borrow();
                for (k, v) in &ub.persistent_stacks {
                    *lb.persistent_stacks.entry(k.clone()).or_insert(0.0) += v;
                }
                for tag in &ub.persistent_tags {
                    lb.persistent_tags.insert(tag.clone());
                }
            }
        }
        // Remap reusable selector `selected_unit_id` from any consumed copy onto the leveled unit.
        let consumed_ids: [i32; 3] = [same[0].borrow().id, same[1].borrow().id, same[2].borrow().id];
        let leveled_id = leveled.borrow().id;
        let new_level = leveled.borrow().level;
        if let Some(p) = self.players.get(&team).cloned() {
            if new_level == 3 {
                *p.borrow_mut()
                    .trait_counters
                    .entry("three_star_count".to_string())
                    .or_insert(0.0) += 1.0;
            }
            for it in &p.borrow().item_inventory {
                let mut ib = it.borrow_mut();
                if let Some(sid) = ib.selected_unit_id {
                    if consumed_ids.contains(&sid) {
                        ib.selected_unit_id = Some(leveled_id);
                    }
                }
            }
        }
        // Items on the two consumed copies must not disappear: keep the
        // first copy's items on the leveled clone, then transfer the other
        // copies' items onto the combined unit (up to max item slots) or
        // back to the player's item inventory.
        let extra_items: Vec<ItemRef> = same[1..3]
            .iter()
            .flat_map(|u| u.borrow().equipped_items.clone())
            .collect();
        if !extra_items.is_empty() {
            if let Some(p) = self.players.get(&team).cloned() {
                let mut pb = p.borrow_mut();
                let mut lb = leveled.borrow_mut();
                for item in extra_items {
                    if (lb.equipped_items.len() as i32) < pb.params.max_item_slots {
                        lb.equipped_items.push(item);
                    } else if (pb.item_inventory.len() as i32) < pb.params.max_item_inventory {
                        pb.item_inventory.push(item);
                    } else {
                        // Never destroy an item if both unit slots and item
                        // inventory are full.
                        lb.equipped_items.push(item);
                    }
                }
            }
        }
        let mut board_pos: Option<Pos> = None;
        for u in same.iter().take(3) {
            if let Some(pos) = u.borrow().position {
                if pos.0 >= 0 {
                    if board_pos.is_none() {
                        board_pos = Some(pos);
                    }
                    let _ = self.remove_unit(pos);
                } else {
                    let _ = self.remove_bench_unit(team, pos.1);
                }
            }
            if let Some(p) = self.players.get(&team).cloned() {
                p.borrow_mut().remove_unit(u);
            }
        }
        if let Some(bp) = board_pos {
            leveled.borrow_mut().position = Some(bp);
            self.place_board_unit(&leveled, bp);
        } else {
            self.add_bench_unit(team, &leveled, -1);
        }
    }

    pub fn player_move_unit(&mut self, from_pos: Pos, to_pos: Pos, team: Team) -> bool {
        if from_pos == to_pos {
            return false;
        }
        if (from_pos.0 == -1 || to_pos.0 == -1) && team != Team::TEAM_1 {
            return false;
        }
        if (from_pos.0 == -2 || to_pos.0 == -2) && team != Team::TEAM_2 {
            return false;
        }
        let valid = self.get_initial_positions(team);
        if (from_pos.0 >= 0 && !valid.contains(&from_pos)) || (to_pos.0 >= 0 && !valid.contains(&to_pos)) {
            return false;
        }
        // Immovable tokens/units cannot be moved or swapped during preparation.
        if from_pos.0 >= 0 {
            if let Some(fu) = self.cell_unit(from_pos) {
                if !fu.borrow().is_movable() {
                    return false;
                }
            }
        }
        if to_pos.0 >= 0 {
            if let Some(tu) = self.cell_unit(to_pos) {
                if !tu.borrow().is_movable() {
                    return false;
                }
            }
        }

        // bench -> board
        if from_pos.0 < 0 && to_pos.0 >= 0 {
            let to_unit = self.cell_unit(to_pos);
            let to_is_friendly = to_unit
                .as_ref()
                .map(|u| u.borrow().team == team)
                .unwrap_or(false);
            if to_is_friendly
                && to_unit
                    .as_ref()
                    .map(|u| u.borrow().is_placeable_token())
                    .unwrap_or(false)
            {
                return false;
            }
            let Some(bench_unit) = self.remove_bench_unit(team, from_pos.1) else { return false };
            if to_is_friendly {
                let _ = self.remove_unit(to_pos);
            }
            if !self.place_board_unit(&bench_unit, to_pos) {
                self.add_bench_unit(team, &bench_unit, from_pos.1);
                if to_is_friendly {
                    if let Some(u) = &to_unit {
                        self.place_board_unit(u, to_pos);
                    }
                }
                return false;
            }
            if let Some(p) = self.players.get(&team).cloned() {
                p.borrow_mut().record_placed_from_bench(&bench_unit);
            }
            if to_is_friendly {
                if let Some(u) = &to_unit {
                    self.add_bench_unit(team, u, from_pos.1);
                }
            }
            return true;
        }

        // board -> bench
        if from_pos.0 >= 0 && to_pos.0 < 0 {
            let Some(from_unit) = self.cell_unit(from_pos) else { return false };
            if from_unit.borrow().is_placeable_token() {
                return false;
            }
            let _ = self.remove_unit(from_pos);
            if let Some(to_unit) = self.get_bench_unit(team, to_pos.1) {
                let _ = self.remove_bench_unit(team, to_pos.1);
                if !self.place_board_unit(&to_unit, from_pos) {
                    self.add_bench_unit(team, &to_unit, to_pos.1);
                    self.place_board_unit(&from_unit, from_pos);
                    return false;
                }
                if let Some(p) = self.players.get(&team).cloned() {
                    p.borrow_mut().record_placed_from_bench(&to_unit);
                }
            }
            return self.add_bench_unit(team, &from_unit, to_pos.1);
        }

        // board -> board
        if from_pos.0 >= 0 && to_pos.0 >= 0 {
            let to_unit = self.cell_unit(to_pos);
            let from_unit = self.cell_unit(from_pos);
            let Some(from_unit) = from_unit else { return false };
            if let Some(tu) = &to_unit {
                if tu.borrow().team != team {
                    return false;
                }
                // swap at cell level
                let removed_to = self.cells.get_mut(&to_pos).unwrap().remove_unit();
                let removed_from = self.cells.get_mut(&from_pos).unwrap().remove_unit();
                self.cells.get_mut(&to_pos).unwrap().place_unit(&removed_from);
                self.cells.get_mut(&from_pos).unwrap().place_unit(&removed_to);
                if let Some(p) = self.players.get(&team).cloned() {
                    let mut pb = p.borrow_mut();
                    pb.units_on_board.remove(&from_pos);
                    pb.units_on_board.remove(&to_pos);
                    removed_from.borrow_mut().position = Some(to_pos);
                    removed_to.borrow_mut().position = Some(from_pos);
                    pb.units_on_board.insert(to_pos, Some(removed_from));
                    pb.units_on_board.insert(from_pos, Some(removed_to));
                }
                return true;
            } else {
                if let Some(p) = self.players.get(&team).cloned() {
                    p.borrow_mut().units_on_board.remove(&from_pos);
                }
                let moved = self.move_unit(from_pos, to_pos);
                if moved {
                    from_unit.borrow_mut().position = Some(to_pos);
                    if let Some(p) = self.players.get(&team).cloned() {
                        p.borrow_mut().units_on_board.insert(to_pos, Some(from_unit.clone()));
                    }
                } else if let Some(p) = self.players.get(&team).cloned() {
                    p.borrow_mut().units_on_board.insert(from_pos, Some(from_unit.clone()));
                }
                return moved;
            }
        }

        // bench -> bench
        if from_pos.0 < 0 && to_pos.0 < 0 {
            let from_bench = self.get_bench_unit(team, from_pos.1);
            let to_bench = self.get_bench_unit(team, to_pos.1);
            let Some(from_bench) = from_bench else { return false };
            if let Some(tb) = &to_bench {
                if tb.borrow().team != team {
                    return false;
                }
                let _ = self.remove_bench_unit(team, from_pos.1);
                let _ = self.remove_bench_unit(team, to_pos.1);
                self.add_bench_unit(team, &from_bench, to_pos.1);
                self.add_bench_unit(team, tb, from_pos.1);
                return true;
            } else {
                let _ = self.remove_bench_unit(team, from_pos.1);
                return self.add_bench_unit(team, &from_bench, to_pos.1);
            }
        }
        false
    }

    pub fn get_initial_positions(&self, team: Team) -> Vec<Pos> {
        let mid = self.height / 2;
        let mut out = Vec::new();
        if team == Team::TEAM_1 {
            for x in 0..self.width {
                for y in 0..mid {
                    out.push((x, y));
                }
            }
        } else {
            for x in 0..self.width {
                for y in mid..self.height {
                    out.push((x, y));
                }
            }
        }
        out
    }

    pub fn mirror_position(&self, pos: Pos) -> Pos {
        (self.width - 1 - pos.0, self.height - 1 - pos.1)
    }

    // ── Geometry per kind ──

    pub fn l1_distance(&self, a: Pos, b: Pos) -> f64 {
        match self.kind {
            BoardKind::Hex => {
                let (q1, r1) = oddr_to_axial(a);
                let (q2, r2) = oddr_to_axial(b);
                ((q1 - q2).abs() + (q1 + r1 - q2 - r2).abs() + (r1 - r2).abs()) as f64 / 2.0
            }
            _ => (a.0 - b.0).abs() as f64 + (a.1 - b.1).abs() as f64,
        }
    }

    /// Continuous 2D coordinates matching `l2_distance` geometry.
    pub fn pos_to_xy(&self, pos: Pos) -> (f64, f64) {
        match self.kind {
            BoardKind::Hex => {
                let (ax, ay) = oddr_to_axial(pos);
                (ax as f64 + ay as f64 / 2.0, ay as f64 * (3f64.sqrt() / 2.0))
            }
            _ => (pos.0 as f64, pos.1 as f64),
        }
    }

    pub fn l2_distance(&self, a: Pos, b: Pos) -> f64 {
        match self.kind {
            BoardKind::Hex => {
                let (ax1, ay1) = oddr_to_axial(a);
                let (ax2, ay2) = oddr_to_axial(b);
                let px1 = ax1 as f64 + ay1 as f64 / 2.0;
                let py1 = ay1 as f64 * (3f64.sqrt() / 2.0);
                let px2 = ax2 as f64 + ay2 as f64 / 2.0;
                let py2 = ay2 as f64 * (3f64.sqrt() / 2.0);
                ((px1 - px2).powi(2) + (py1 - py2).powi(2)).sqrt()
            }
            BoardKind::DiagonalSquare => {
                ((a.0 - b.0).abs().max((a.1 - b.1).abs())) as f64
            }
            _ => {
                let dx = (a.0 - b.0) as f64;
                let dy = (a.1 - b.1) as f64;
                (dx * dx + dy * dy).sqrt()
            }
        }
    }

    /// Fill `out` with valid adjacent positions in deterministic order and
    /// return how many entries were written (allocation-free neighbor scan).
    fn adjacent_positions_into(&self, pos: Pos, out: &mut [Pos; 8]) -> usize {
        let (x, y) = pos;
        let mut cand = [(0, 0); 8];
        let cand_len = match self.kind {
            BoardKind::Hex => {
                if y % 2 == 1 {
                    let list = [
                        (x, y - 1),
                        (x + 1, y - 1),
                        (x + 1, y),
                        (x + 1, y + 1),
                        (x, y + 1),
                        (x - 1, y),
                    ];
                    cand[..list.len()].copy_from_slice(&list);
                    list.len()
                } else {
                    let list = [
                        (x - 1, y - 1),
                        (x, y - 1),
                        (x + 1, y),
                        (x, y + 1),
                        (x - 1, y + 1),
                        (x - 1, y),
                    ];
                    cand[..list.len()].copy_from_slice(&list);
                    list.len()
                }
            }
            BoardKind::DiagonalSquare => {
                let list = [
                    (x + 1, y),
                    (x - 1, y),
                    (x, y + 1),
                    (x, y - 1),
                    (x + 1, y + 1),
                    (x + 1, y - 1),
                    (x - 1, y + 1),
                    (x - 1, y - 1),
                ];
                cand[..list.len()].copy_from_slice(&list);
                list.len()
            }
            _ => {
                let list = [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)];
                cand[..list.len()].copy_from_slice(&list);
                list.len()
            }
        };
        let mut len = 0usize;
        for &p in &cand[..cand_len] {
            if self.is_valid_position(p) {
                out[len] = p;
                len += 1;
            }
        }
        len
    }

    pub fn adjacent_positions(&self, pos: Pos) -> Vec<Pos> {
        let mut buf = [(0, 0); 8];
        let len = self.adjacent_positions_into(pos, &mut buf);
        buf[..len].to_vec()
    }

    pub fn adjacent_units(&self, pos: Pos) -> Vec<UnitRef> {
        self.adjacent_positions(pos)
            .into_iter()
            .filter_map(|p| self.cell_unit(p))
            .collect()
    }

    pub fn positions_in_l1_range(&self, position: Pos, l1_range: i32) -> Vec<Pos> {
        let mut out = Vec::new();
        match self.kind {
            BoardKind::Hex => {
                let (aq, ar) = oddr_to_axial(position);
                for q in -l1_range..=l1_range {
                    let r_lo = (-l1_range).max(-q - l1_range);
                    let r_hi = l1_range.min(-q + l1_range);
                    for r in r_lo..=r_hi {
                        let od = axial_to_oddr((aq + q, ar + r));
                        if self.is_valid_position(od) {
                            out.push(od);
                        }
                    }
                }
            }
            BoardKind::DiagonalSquare => {
                for dx in -l1_range..=l1_range {
                    for dy in -l1_range..=l1_range {
                        let np = (position.0 + dx, position.1 + dy);
                        if self.is_valid_position(np) {
                            out.push(np);
                        }
                    }
                }
            }
            _ => {
                for dx in -l1_range..=l1_range {
                    let dy_lo = -l1_range + dx.abs();
                    let dy_hi = l1_range - dx.abs();
                    for dy in dy_lo..=dy_hi {
                        let np = (position.0 + dx, position.1 + dy);
                        if self.is_valid_position(np) {
                            out.push(np);
                        }
                    }
                }
            }
        }
        out
    }

    pub fn units_in_l1_range(&self, position: Pos, l1_range: i32) -> Vec<UnitRef> {
        self.positions_in_l1_range(position, l1_range)
            .into_iter()
            .filter_map(|p| self.cell_unit(p))
            .collect()
    }

    pub fn positions_in_l2_range(&self, position: Pos, l2_range: f64) -> Vec<Pos> {
        let mut out = Vec::new();
        match self.kind {
            BoardKind::Hex => {
                let (aq, ar) = oddr_to_axial(position);
                let max_range = (l2_range * 2.0) as i32 + 1;
                for q in -max_range..=max_range {
                    let r_lo = (-max_range).max(-q - max_range);
                    let r_hi = max_range.min(-q + max_range);
                    for r in r_lo..=r_hi {
                        let od = axial_to_oddr((aq + q, ar + r));
                        if self.is_valid_position(od) && self.l2_distance(position, od) <= l2_range {
                            out.push(od);
                        }
                    }
                }
            }
            _ => {
                let min_x = (0).max(position.0 - l2_range as i32 - if l2_range.fract() > 0.0 { 1 } else { 0 });
                let max_x = (self.width - 1).min(position.0 + l2_range as i32 + if l2_range.fract() > 0.0 { 1 } else { 0 });
                let min_y = (0).max(position.1 - l2_range as i32 - if l2_range.fract() > 0.0 { 1 } else { 0 });
                let max_y = (self.height - 1).min(position.1 + l2_range as i32 + if l2_range.fract() > 0.0 { 1 } else { 0 });
                // C# casts (int)(coord - range) truncating toward zero; the
                // bounding box only needs to be a superset — filtering by
                // true L2 below keeps results identical.
                let _ = (min_x, max_x, min_y, max_y);
                for x in 0..self.width {
                    for y in 0..self.height {
                        if self.l2_distance(position, (x, y)) <= l2_range {
                            out.push((x, y));
                        }
                    }
                }
            }
        }
        out
    }

    pub fn positions_at_l2_distance(&self, position: Pos, l2_distance_v: f64) -> Vec<Pos> {
        let mut out = Vec::new();
        match self.kind {
            BoardKind::Hex => {
                let (aq, ar) = oddr_to_axial(position);
                let max_range = (l2_distance_v * 2.0) as i32 + 1;
                for q in -max_range..=max_range {
                    let r_lo = (-max_range).max(-q - max_range);
                    let r_hi = max_range.min(-q + max_range);
                    for r in r_lo..=r_hi {
                        let od = axial_to_oddr((aq + q, ar + r));
                        if self.is_valid_position(od) {
                            let d = self.l2_distance(position, od);
                            if l2_distance_v - d < 1.0 + 1e-9 && (d - l2_distance_v) < 1e-9 {
                                out.push(od);
                            }
                        }
                    }
                }
            }
            _ => {
                for x in 0..self.width {
                    for y in 0..self.height {
                        let d = self.l2_distance(position, (x, y));
                        if l2_distance_v - d < 1.0 + 1e-9 && (d - l2_distance_v) < 1e-9 {
                            out.push((x, y));
                        }
                    }
                }
            }
        }
        out
    }

    // ── Pathfinding (A*, ported) ──

    fn cell_index(&self, pos: Pos) -> Option<usize> {
        if self.is_valid_position(pos) {
            Some((pos.1 as usize) * (self.width as usize) + (pos.0 as usize))
        } else {
            None
        }
    }

    /// BFS step distances from `start` through empty cells. The start cell is
    /// always treated as passable (a unit occupies it); unreachable cells
    /// remain `u32::MAX`. Distances equal unguided A* path lengths on boards
    /// whose heuristic is admissible (Hex/Square/Base).
    fn bfs_empty_distances(&self, start: Pos) -> Vec<u32> {
        let w = self.width as usize;
        let h = self.height as usize;
        let mut dist = vec![u32::MAX; w * h];
        let Some(start_idx) = self.cell_index(start) else {
            return dist;
        };
        let mut queue: Vec<usize> = Vec::with_capacity(w * h);
        dist[start_idx] = 0;
        queue.push(start_idx);
        let mut head = 0usize;
        let mut neighbors = [(0, 0); 8];
        while head < queue.len() {
            let cur = queue[head];
            head += 1;
            let cur_pos = ((cur % w) as i32, (cur / w) as i32);
            let next_dist = dist[cur] + 1;
            let count = self.adjacent_positions_into(cur_pos, &mut neighbors);
            for &np in &neighbors[..count] {
                if !self.is_empty_cell(np) {
                    continue;
                }
                let nidx = (np.1 as usize) * w + (np.0 as usize);
                if dist[nidx] == u32::MAX {
                    dist[nidx] = next_dist;
                    queue.push(nidx);
                }
            }
        }
        dist
    }

    fn astar(&self, start: Pos, target: Pos, guided: bool) -> Vec<Pos> {
        #[derive(PartialEq)]
        struct Entry(f64, Pos);
        impl Eq for Entry {}
        impl Ord for Entry {
            fn cmp(&self, other: &Self) -> Ordering {
                other.0.partial_cmp(&self.0).unwrap_or(Ordering::Equal)
            }
        }
        impl PartialOrd for Entry {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }
        let w = self.width as usize;
        let Some(start_idx) = self.cell_index(start) else { return Vec::new() };
        if self.cell_index(target).is_none() {
            return Vec::new();
        }
        let n = w * self.height as usize;
        let mut open: BinaryHeap<Entry> = BinaryHeap::new();
        let mut came_from: Vec<i32> = vec![-1; n];
        let mut g_score: Vec<f64> = vec![f64::INFINITY; n];
        let mut neighbors = [(0, 0); 8];
        open.push(Entry(0.0, start));
        g_score[start_idx] = 0.0;
        while let Some(Entry(_, current)) = open.pop() {
            if current == target {
                let mut total = vec![current];
                let mut cur = current;
                loop {
                    let cur_idx = (cur.1 as usize) * w + (cur.0 as usize);
                    let prev = came_from[cur_idx];
                    if prev < 0 {
                        break;
                    }
                    let prev_idx = prev as usize;
                    let prev_pos = ((prev_idx % w) as i32, (prev_idx / w) as i32);
                    total.push(prev_pos);
                    cur = prev_pos;
                }
                total.reverse();
                return total;
            }
            let cur_idx = (current.1 as usize) * w + (current.0 as usize);
            let cur_g = g_score[cur_idx];
            let count = self.adjacent_positions_into(current, &mut neighbors);
            for &neighbor in &neighbors[..count] {
                if !self.is_empty_cell(neighbor) && neighbor != target {
                    continue;
                }
                let mut tentative = cur_g + 1.0;
                if guided {
                    let dl2 = (self.l2_distance(current, target) - self.l2_distance(neighbor, target)).max(0.0);
                    tentative -= dl2 / 100.0;
                    if (neighbor.0 - current.0).abs() > (neighbor.1 - current.1).abs() {
                        tentative -= 0.02;
                    }
                }
                let n_idx = (neighbor.1 as usize) * w + (neighbor.0 as usize);
                if tentative < g_score[n_idx] {
                    came_from[n_idx] = cur_idx as i32;
                    g_score[n_idx] = tentative;
                    let f = tentative + self.l1_distance(neighbor, target);
                    open.push(Entry(f, neighbor));
                }
            }
        }
        Vec::new()
    }

    pub fn find_path(&self, start: Pos, target: Pos) -> Vec<Pos> {
        self.astar(start, target, false)
    }

    pub fn find_path_guided(&self, start: Pos, target: Pos) -> Vec<Pos> {
        self.astar(start, target, true)
    }

    pub fn pathfind_distance(&self, start: Pos, target: Pos) -> f64 {
        let path = self.find_path(start, target);
        if path.is_empty() {
            f64::INFINITY
        } else {
            (path.len() - 1) as f64
        }
    }

    pub fn pathfind_distance_to_range(&self, start: Pos, target: Pos, attack_range: f64) -> f64 {
        if self.l2_distance(start, target) <= attack_range + attack_range * self.range_offset {
            return 0.0;
        }
        let targets: Vec<Pos> = self
            .positions_at_l2_distance(target, attack_range)
            .into_iter()
            .filter(|p| self.is_empty_cell(*p))
            .collect();
        // DiagonalSquare's Manhattan heuristic is inadmissible with diagonal
        // moves, so A* path lengths can differ from BFS; keep the reference
        // per-target search there.
        if self.kind == BoardKind::DiagonalSquare {
            let mut min_dist = f64::INFINITY;
            for p in targets {
                let d = self.pathfind_distance(start, p);
                if d < min_dist {
                    min_dist = d;
                }
            }
            return min_dist;
        }
        if targets.is_empty() {
            return f64::INFINITY;
        }
        let dist = self.bfs_empty_distances(start);
        let mut min_dist = f64::INFINITY;
        for p in targets {
            let Some(idx) = self.cell_index(p) else { continue };
            let d = dist[idx];
            if d != u32::MAX {
                let d = d as f64;
                if d < min_dist {
                    min_dist = d;
                }
            }
        }
        min_dist
    }

    pub fn find_path_to_range_guided(&self, start: Pos, target: Pos, attack_range: f64) -> Vec<Pos> {
        let mut targets: Vec<Pos> = self
            .positions_in_l2_range(target, attack_range)
            .into_iter()
            .filter(|p| self.is_empty_cell(*p) || *p == start)
            .collect();
        targets.sort_by_key(|p| (p.1 - start.1).abs());
        let mut shortest: Vec<Pos> = Vec::new();
        let mut min_len = usize::MAX;
        if self.kind == BoardKind::DiagonalSquare {
            for pos in targets {
                let path = self.find_path_guided(start, pos);
                if !path.is_empty() && path.len() < min_len {
                    min_len = path.len();
                    shortest = path;
                }
            }
            return shortest;
        }
        let bfs = self.bfs_empty_distances(start);
        for pos in targets {
            let Some(idx) = self.cell_index(pos) else { continue };
            let bd = bfs[idx];
            // A path to `pos` has `bd + 1` vertices at minimum, so it can
            // only strictly improve on `min_len` when `bd + 1 < min_len`.
            if bd == u32::MAX || bd as usize + 1 >= min_len {
                continue;
            }
            let path = self.find_path_guided(start, pos);
            if !path.is_empty() && path.len() < min_len {
                min_len = path.len();
                shortest = path;
            }
        }
        shortest
    }

    // ── Clone (fork support) ──

    pub fn clone_with_maps(
        &self,
        player_map: &HashMap<usize, PlayerRef>,
        unit_map: &mut HashMap<usize, UnitRef>,
        item_map: &mut HashMap<usize, ItemRef>,
    ) -> Board {
        let mut nb = Board::new(self.kind, self.size);
        nb.bench_size = self.bench_size;
        nb.range_offset = self.range_offset;
        nb.players.clear();
        for (team, p) in &self.players {
            let key = Rc::as_ptr(p) as usize;
            let cloned = match player_map.get(&key) {
                Some(c) => c.clone(),
                None => Player::clone_with_maps(p, unit_map, item_map),
            };
            nb.players.insert(*team, cloned);
        }
        for (pos, src) in &self.cells {
            let dst = nb.cells.get_mut(pos).unwrap();
            dst.cell_type = src.cell_type;
            if let Some(u) = &src.unit {
                let cu = match unit_map.get(&(Rc::as_ptr(u) as usize)) {
                    Some(c) => c.clone(),
                    None => {
                        let clones = crate::unit::Unit::clone_set(
                            std::slice::from_ref(u),
                            unit_map,
                            item_map,
                        );
                        clones[0].clone()
                    }
                };
                dst.unit = Some(cu.clone());
                cu.borrow_mut().position = Some(*pos);
                if src.cell_type == CellType::PLANNED {
                    cu.borrow_mut().planned_position = Some(*pos);
                }
            }
        }
        nb
    }

    pub fn clone_board(&self) -> Board {
        let mut um = HashMap::new();
        let mut im = HashMap::new();
        let empty: HashMap<usize, PlayerRef> = HashMap::new();
        self.clone_with_maps(&empty, &mut um, &mut im)
    }

    pub fn add_player_by_ref(&mut self, player: &PlayerRef, team: Team) {
        self.players.insert(team, player.clone());
        let existing = self.get_units_by_team(team);
        for u in existing {
            if let Some(pos) = u.borrow().position {
                let _ = self.remove_unit(pos);
            }
        }
        let placements: Vec<(Pos, UnitRef)> = player
            .borrow()
            .units_on_board
            .iter()
            .filter_map(|(pos, u)| u.as_ref().map(|x| (*pos, x.clone())))
            .collect();
        for (pos, u) in placements {
            self.place_board_unit(&u, pos);
        }
    }

    // Silence unused warnings for sets kept for parity with C# helpers.
    #[allow(dead_code)]
    fn _unused(_: &HashSet<i32>) {}
}

/// Parameters for the shared deterministic dash destination resolver.
pub struct DashQuery<'a> {
    pub origin: Pos,
    pub target_pos: Option<Pos>,
    pub attack_range: f64,
    pub is_ranged: bool,
    pub mode: crate::params::DashMode,
    pub steps: i32,
    pub closest_enemies: Option<usize>,
    pub aoe_radius: f64,
    pub allow_stay: bool,
    pub enemies: &'a [(i32, Pos)],
}

/// Shared deterministic dash destination selector for spells and combat effects.
///
/// For `DashMode::Auto`:
/// - Ranged units dash `steps` cells to the farthest empty cell from enemies
///   (centroid of all enemies, or the closest `x` enemies) while staying in
///   attack range of `target_pos` when possible.
/// - Melee units dash around the target (or to maximize targets hit by their
///   ability when `aoe_radius > 0.0`).
pub fn find_dash_destination(board: &Board, q: &DashQuery<'_>) -> Option<Pos> {
    use crate::params::DashMode;

    let steps = q.steps.max(1);
    let eff_range = q.attack_range + board.range_offset * q.attack_range;
    let effective_mode = match q.mode {
        DashMode::Auto => {
            if q.is_ranged {
                DashMode::FarthestFromEnemies
            } else if q.aoe_radius > 0.0 {
                DashMode::MaximizeTargetsHit
            } else {
                DashMode::AroundTarget
            }
        }
        other => other,
    };

    let is_open = |p: Pos| -> bool {
        board.is_valid_position(p)
            && ((board.is_empty_cell(p) && !board.is_planned_cell(p))
                || (q.allow_stay && p == q.origin))
    };

    match effective_mode {
        DashMode::FarthestFromEnemies => {
            let mut candidates: Vec<Pos> = board
                .positions_in_l1_range(q.origin, steps)
                .into_iter()
                .filter(|&p| is_open(p) && (q.allow_stay || p != q.origin))
                .collect();
            if candidates.is_empty() {
                return None;
            }
            // Prefer exact step distance when possible (ranged fixed-N dash).
            let non_origin: Vec<Pos> = candidates.iter().copied().filter(|&p| p != q.origin).collect();
            if !non_origin.is_empty() {
                candidates = non_origin;
            }
            // Stay within attack range of target if any candidate satisfies it.
            if let Some(tp) = q.target_pos {
                let in_range: Vec<Pos> = candidates
                    .iter()
                    .copied()
                    .filter(|&p| board.l2_distance(p, tp) <= eff_range + 1e-9)
                    .collect();
                if !in_range.is_empty() {
                    candidates = in_range;
                }
            }
            let exact_step: Vec<Pos> = candidates
                .iter()
                .copied()
                .filter(|&p| (board.l1_distance(q.origin, p) - steps as f64).abs() < 1e-9)
                .collect();
            if !exact_step.is_empty() {
                candidates = exact_step;
            }
            if q.enemies.is_empty() {
                candidates.sort();
                return candidates.first().copied();
            }
            let mut ref_enemies: Vec<(i32, Pos)> = q.enemies.to_vec();
            if let Some(k) = q.closest_enemies.filter(|&k| k > 0) {
                ref_enemies.sort_by(|a, b| {
                    board
                        .l2_distance(q.origin, a.1)
                        .total_cmp(&board.l2_distance(q.origin, b.1))
                        .then_with(|| a.0.cmp(&b.0))
                });
                ref_enemies.truncate(k);
            }
            let (mut cx, mut cy) = (0.0f64, 0.0f64);
            for &(_, ep) in &ref_enemies {
                let (ex, ey) = board.pos_to_xy(ep);
                cx += ex;
                cy += ey;
            }
            let n = ref_enemies.len() as f64;
            cx /= n;
            cy /= n;
            candidates.sort_by(|&a, &b| {
                let (ax, ay) = board.pos_to_xy(a);
                let (bx, by) = board.pos_to_xy(b);
                let da = (ax - cx).powi(2) + (ay - cy).powi(2);
                let db = (bx - cx).powi(2) + (by - cy).powi(2);
                db.total_cmp(&da).then_with(|| a.cmp(&b))
            });
            candidates.first().copied()
        }
        DashMode::AroundTarget => {
            if let Some(tp) = q.target_pos {
                let mut adj: Vec<Pos> = board
                    .adjacent_positions(tp)
                    .into_iter()
                    .filter(|&p| is_open(p))
                    .collect();
                adj.sort_by(|&a, &b| {
                    board
                        .l1_distance(q.origin, a)
                        .total_cmp(&board.l1_distance(q.origin, b))
                        .then_with(|| a.cmp(&b))
                });
                if let Some(&best) = adj.first() {
                    return Some(best);
                }
            }
            // Fallback: nearest open cell within `steps`.
            let mut local: Vec<Pos> = board
                .positions_in_l1_range(q.origin, steps)
                .into_iter()
                .filter(|&p| is_open(p) && (q.allow_stay || p != q.origin))
                .collect();
            local.sort();
            local.first().copied()
        }
        DashMode::MaximizeTargetsHit => {
            let hit_r = if q.aoe_radius > 0.0 {
                q.aoe_radius
            } else {
                1.0
            };
            let mut candidates: Vec<Pos> = board
                .positions_in_l1_range(q.origin, steps)
                .into_iter()
                .filter(|&p| is_open(p) && (q.allow_stay || p != q.origin))
                .collect();
            if let Some(tp) = q.target_pos {
                for p in board.adjacent_positions(tp) {
                    if is_open(p) && !candidates.contains(&p) {
                        candidates.push(p);
                    }
                }
            }
            if candidates.is_empty() {
                return None;
            }
            candidates.sort_by(|&a, &b| {
                let hits_a = q
                    .enemies
                    .iter()
                    .filter(|&&(_, ep)| board.l1_distance(a, ep) <= hit_r + 1e-9)
                    .count();
                let hits_b = q
                    .enemies
                    .iter()
                    .filter(|&&(_, ep)| board.l1_distance(b, ep) <= hit_r + 1e-9)
                    .count();
                let in_range_a = q
                    .target_pos
                    .map(|tp| board.l2_distance(a, tp) <= eff_range + 1e-9)
                    .unwrap_or(true);
                let in_range_b = q
                    .target_pos
                    .map(|tp| board.l2_distance(b, tp) <= eff_range + 1e-9)
                    .unwrap_or(true);
                let dist_a = q
                    .target_pos
                    .map(|tp| board.l2_distance(a, tp))
                    .unwrap_or_else(|| board.l2_distance(q.origin, a));
                let dist_b = q
                    .target_pos
                    .map(|tp| board.l2_distance(b, tp))
                    .unwrap_or_else(|| board.l2_distance(q.origin, b));
                hits_b
                    .cmp(&hits_a)
                    .then_with(|| in_range_b.cmp(&in_range_a))
                    .then_with(|| dist_a.total_cmp(&dist_b))
                    .then_with(|| a.cmp(&b))
            });
            candidates.first().copied()
        }
        DashMode::Auto => unreachable!(),
    }
}

#[cfg(test)]
mod tests;
