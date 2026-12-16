use microautochess::board::{Board, BoardKind};

#[test]
fn board_geometry() {
    let hex = Board::new(BoardKind::Hex, (7, 8));
    assert_eq!(hex.adjacent_positions((3, 3)).len(), 6);
    assert_eq!(hex.l1_distance((0, 0), (2, 0)), 2.0);
    let sq = Board::new(BoardKind::Square, (7, 8));
    assert_eq!(sq.adjacent_positions((3, 3)).len(), 4);
    assert_eq!(sq.l1_distance((0, 0), (2, 3)), 5.0);
    let diag = Board::new(BoardKind::DiagonalSquare, (7, 8));
    assert_eq!(diag.adjacent_positions((3, 3)).len(), 8);
    assert_eq!(diag.l2_distance((0, 0), (2, 3)), 3.0);
}
