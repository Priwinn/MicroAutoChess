use super::*;

#[test]
fn pve_units_return_after_lost_combat() {
    // Regression: after a lost combat, player units were re-placed at
    // combat-end positions colliding with the freshly placed enemy
    // formation and silently lost. They must return to prep placements.
    let mut game = PvEGame::new();
    // Mixed types so star-up merging doesn't confound the restore check.
    for (ut, pos) in [
        (microautochess::types::UnitType::new("warrior"), (1, 4)),
        (microautochess::types::UnitType::new("archer"), (3, 5)),
        (microautochess::types::UnitType::new("tank"), (5, 4)),
    ] {
        let u = microautochess::unit::Unit::new(
            ut,
            microautochess::types::UnitRarity::COMMON,
            Team::TEAM_2,
            game.params().clone(),
        );
        u.borrow_mut().position = Some(pos);
        game.player.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
        game.board.borrow_mut().place_board_unit(&u, pos);
    }
    game.start_combat();
    let mut iters = 0;
    while game.phase == PvEPhase::Combat && iters < 10000 {
        game.update(0.1);
        iters += 1;
    }
    assert_eq!(game.phase, PvEPhase::Preparation, "lost level 1 retries in prep: {}", game.last_message);
    let (roster_n, bench_n, board_team2) = {
        let pb = game.player.borrow();
        let board_team2 = game.board.borrow().get_units_by_team(Team::TEAM_2).len();
        (pb.units_on_board.values().flatten().count(), pb.bench.values().filter(|u| u.is_some()).count(), board_team2)
    };
    assert_eq!(roster_n + bench_n, 3, "all 3 player units must survive the round transition");
    assert_eq!(board_team2, 3, "all 3 player units must be back on the board in prep");
}

#[test]
fn layout_centers_spread_across_board_area() {
    let avail = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(980.0, 640.0));
    let layout = compute_layout(avail, (7, 8), 9);
    assert_eq!(layout.centers.len(), 56);
    // Every center is distinct (regression: centers used to be computed
    // without the scale factor and all stacked within ~15px).
    let mut pts: Vec<(i32, i32)> = layout
        .centers
        .iter()
        .map(|(_, c, _)| (c.x as i32, c.y as i32))
        .collect();
    pts.sort();
    pts.dedup();
    assert_eq!(pts.len(), 56, "cell centers must be distinct");
    let min_x = layout.centers.iter().map(|c| c.1.x).fold(f32::INFINITY, f32::min);
    let max_x = layout.centers.iter().map(|c| c.1.x).fold(f32::NEG_INFINITY, f32::max);
    let min_y = layout.centers.iter().map(|c| c.1.y).fold(f32::INFINITY, f32::min);
    let max_y = layout.centers.iter().map(|c| c.1.y).fold(f32::NEG_INFINITY, f32::max);
    assert!(max_x - min_x > 400.0, "board width spread too small: {}", max_x - min_x);
    assert!(max_y - min_y > 250.0, "board height spread too small: {}", max_y - min_y);
    assert!(layout.cell_radius > 20.0);
    // Bench slots match C# GetBenchCellCenter/GetBenchCellCorners:
    // columns spaced 1.5R from the board left origin, square side
    // 2*(R/sqrt(2)) ≈ 1.414R, centre 0.5R + 1.5R*Height below row 0.
    assert_eq!(layout.bench_rects.len(), 9);
    let c00 = layout.centers.iter().find(|(p, _, _)| *p == (0, 0)).unwrap().1;
    for (i, (_, rect)) in layout.bench_rects.iter().enumerate() {
        assert!((rect.width() - layout.cell_radius * std::f32::consts::SQRT_2).abs() < 0.01);
        assert!((rect.center().x - (c00.x + i as f32 * 1.5 * layout.cell_radius)).abs() < 0.01);
        assert!((rect.center().y - (c00.y + layout.cell_radius * (0.5 + 1.5 * 8.0))).abs() < 0.01);
        assert!(rect.max.y <= avail.max.y + 1.0);
    }
    // Enemy bench (top, read-only): same columns, centre 2R above row 0.
    assert_eq!(layout.enemy_bench_rects.len(), 9);
    for (i, (_, rect)) in layout.enemy_bench_rects.iter().enumerate() {
        assert!((rect.center().x - (c00.x + i as f32 * 1.5 * layout.cell_radius)).abs() < 0.01);
        assert!((rect.center().y - (c00.y - layout.cell_radius * 2.0)).abs() < 0.01);
        assert!(rect.min.y >= avail.min.y - 0.01);
    }
}

#[test]
fn cell_at_respects_hex_boundaries_at_midline() {
    let avail = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(980.0, 640.0));
    let layout = compute_layout(avail, (7, 8), 9);
    let center_of = |pos: Pos| {
        layout
            .centers
            .iter()
            .find(|(p, _, _)| *p == pos)
            .map(|(_, c, _)| *c)
            .unwrap()
    };
    // Exact centers resolve to their own cells on both sides of the
    // enemy/player midline (rows 3 | 4).
    assert_eq!(cell_at(&layout, center_of((3, 3))), Some((3, 3)));
    assert_eq!(cell_at(&layout, center_of((3, 4))), Some((3, 4)));
    // Along the center line to the neighbouring row, the shared hexagon
    // edge is crossed at 50%: 40% toward (3,3) is still inside (3,4)'s
    // hexagon (own half), 60% is inside (3,3)'s (enemy half).
    let c34 = center_of((3, 4));
    let c33 = center_of((3, 3));
    let probe_own = c34 + (c33 - c34) * 0.40;
    assert_eq!(cell_at(&layout, probe_own), Some((3, 4)), "own-half boundary point misclassified");
    let probe_enemy = c34 + (c33 - c34) * 0.60;
    assert_eq!(cell_at(&layout, probe_enemy), Some((3, 3)), "enemy-half boundary point misclassified");
    // Bench slots resolve as bench, not board cells.
    let bench_center = layout.bench_rects[0].1.center();
    assert_eq!(bench_at(&layout, bench_center), Some(0));
}

#[test]
fn unit_symbol_font_scales_down_for_three_letter_symbols() {
    let r = 20.0;
    let s1 = unit_symbol_font_size(r, "W");
    let s2 = unit_symbol_font_size(r, "LM");
    let s3 = unit_symbol_font_size(r, "CHA");
    assert!(s1 > s2 && s2 > s3);
    assert!(s3 >= 8.0);
}
