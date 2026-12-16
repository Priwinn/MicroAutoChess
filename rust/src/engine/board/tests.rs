use super::*;
use crate::types::CellType;
use std::collections::{BinaryHeap, HashMap};

fn reference_astar(board: &Board, start: Pos, target: Pos, guided: bool) -> Vec<Pos> {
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
    let mut open = BinaryHeap::new();
    let mut came_from: HashMap<Pos, Option<Pos>> = HashMap::new();
    let mut g_score: HashMap<Pos, f64> = HashMap::new();
    open.push(Entry(0.0, start));
    came_from.insert(start, None);
    g_score.insert(start, 0.0);
    while let Some(Entry(_, current)) = open.pop() {
        if current == target {
            let mut total = vec![current];
            let mut cur = current;
            while let Some(Some(prev)) = came_from.get(&cur) {
                total.push(*prev);
                cur = *prev;
            }
            total.reverse();
            return total;
        }
        let cur_g = *g_score.get(&current).unwrap_or(&f64::INFINITY);
        for neighbor in board.adjacent_positions(current) {
            if !board.is_empty_cell(neighbor) && neighbor != target {
                continue;
            }
            let mut tentative = cur_g + 1.0;
            if guided {
                let dl2 = (board.l2_distance(current, target)
                    - board.l2_distance(neighbor, target))
                .max(0.0);
                tentative -= dl2 / 100.0;
                if (neighbor.0 - current.0).abs() > (neighbor.1 - current.1).abs() {
                    tentative -= 0.02;
                }
            }
            let better = match g_score.get(&neighbor) {
                None => true,
                Some(g) => tentative < *g,
            };
            if better {
                came_from.insert(neighbor, Some(current));
                g_score.insert(neighbor, tentative);
                let f = tentative + board.l1_distance(neighbor, target);
                open.push(Entry(f, neighbor));
            }
        }
    }
    Vec::new()
}

fn obstacle_board(kind: BoardKind) -> Board {
    let mut board = Board::new(kind, (7, 8));
    for &p in &[(3, 3), (3, 4), (2, 4), (4, 2), (1, 5), (5, 5), (2, 1)] {
        board.cells.get_mut(&p).unwrap().cell_type = CellType::UNIT;
    }
    board
}

#[test]
fn flat_array_astar_matches_hashmap_reference_paths() {
    for kind in [BoardKind::Hex, BoardKind::Square, BoardKind::DiagonalSquare] {
        let board = obstacle_board(kind);
        let pairs = [
            ((1, 1), (5, 6)),
            ((0, 7), (6, 0)),
            ((4, 1), (2, 5)),
            ((3, 3), (6, 6)),
            ((1, 1), (1, 1)),
        ];
        for (start, target) in pairs {
            for guided in [false, true] {
                let got = if guided {
                    board.find_path_guided(start, target)
                } else {
                    board.find_path(start, target)
                };
                let want = reference_astar(&board, start, target, guided);
                assert_eq!(
                    got, want,
                    "kind={:?} start={:?} target={:?} guided={}",
                    kind, start, target, guided
                );
            }
        }
    }
}

#[test]
fn range_distance_matches_reference_astar_min() {
    for kind in [BoardKind::Hex, BoardKind::Square, BoardKind::DiagonalSquare] {
        let board = obstacle_board(kind);
        let starts = [(1, 1), (0, 0), (5, 2), (3, 5), (3, 3)];
        let targets = [(5, 6), (6, 7), (4, 3), (0, 6)];
        for &start in &starts {
            for &target in &targets {
                for &range in &[1.0_f64, 1.5, 2.5, 4.0] {
                    let early =
                        board.l2_distance(start, target) <= range + range * board.range_offset;
                    let mut reference = f64::INFINITY;
                    if early {
                        reference = 0.0;
                    } else {
                        for p in board.positions_at_l2_distance(target, range) {
                            if board.is_empty_cell(p) {
                                let d = board.pathfind_distance(start, p);
                                if d < reference {
                                    reference = d;
                                }
                            }
                        }
                    }
                    let got = board.pathfind_distance_to_range(start, target, range);
                    assert_eq!(
                        got, reference,
                        "kind={:?} start={:?} target={:?} range={}",
                        kind, start, target, range
                    );
                }
            }
        }
    }
}

#[test]
fn guided_range_path_pruning_matches_reference() {
    for kind in [BoardKind::Hex, BoardKind::Square, BoardKind::DiagonalSquare] {
        let board = obstacle_board(kind);
        let starts = [(1, 1), (0, 0), (5, 2), (3, 5), (3, 3)];
        let targets = [(5, 6), (6, 7), (4, 3), (0, 6)];
        for &start in &starts {
            for &target in &targets {
                for &range in &[1.0_f64, 1.5, 2.5, 4.0] {
                    let mut candidates: Vec<Pos> = board
                        .positions_in_l2_range(target, range)
                        .into_iter()
                        .filter(|p| board.is_empty_cell(*p) || *p == start)
                        .collect();
                    candidates.sort_by_key(|p| (p.1 - start.1).abs());
                    let mut reference: Vec<Pos> = Vec::new();
                    let mut min_len = usize::MAX;
                    for pos in candidates {
                        let path = board.find_path_guided(start, pos);
                        if !path.is_empty() && path.len() < min_len {
                            min_len = path.len();
                            reference = path;
                        }
                    }
                    let got = board.find_path_to_range_guided(start, target, range);
                    assert_eq!(
                        got, reference,
                        "kind={:?} start={:?} target={:?} range={}",
                        kind, start, target, range
                    );
                }
            }
        }
    }
}
