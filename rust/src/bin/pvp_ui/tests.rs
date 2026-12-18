use super::*;

#[test]
fn bench_stays_below_board_when_mirrored() {
    let avail = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(980.0, 640.0));
    for mirror in [false, true] {
        let layout = compute_layout(avail, (7, 8), 9, mirror);
        let max_cy = layout.centers.iter().map(|c| c.1.y).fold(f32::NEG_INFINITY, f32::max);
        let min_cy = layout.centers.iter().map(|c| c.1.y).fold(f32::INFINITY, f32::min);
        // Opponent bench row above the board (C# draws both benches).
        assert_eq!(layout.enemy_bench_rects.len(), 9);
        for (_, rect) in &layout.enemy_bench_rects {
            assert!(rect.max.y < min_cy, "mirror={mirror} enemy bench must be above every board cell");
            assert!(rect.min.y >= avail.min.y - 0.01, "mirror={mirror} enemy bench above panel");
        }
        if mirror {
            assert!(layout.enemy_bench_rects[0].1.center().x > layout.enemy_bench_rects[8].1.center().x);
            assert_eq!(enemy_bench_at(&layout, layout.enemy_bench_rects[0].1.center()), Some(0));
        }
        assert_eq!(layout.bench_rects.len(), 9);
        for (i, (_, rect)) in layout.bench_rects.iter().enumerate() {
            assert!(
                rect.min.y > max_cy,
                "mirror={mirror} bench slot {i} must be below every board cell (top {} <= board bottom {max_cy})",
                rect.min.y
            );
            assert!(rect.max.y <= avail.max.y + 1.0, "mirror={mirror} bench slot {i} overflows panel");
            assert!(rect.min.y >= avail.min.y - 0.01, "mirror={mirror} bench slot {i} above panel");
        }
        if mirror {
            // Columns reverse (C# displayCol), Y unchanged vs unmirrored.
            let plain = compute_layout(avail, (7, 8), 9, false);
            assert!(layout.bench_rects[0].1.center().x > layout.bench_rects[8].1.center().x);
            assert!((layout.bench_rects[0].1.center().y - plain.bench_rects[0].1.center().y).abs() < 0.01);
            assert!((layout.bench_rects[0].1.center().x - plain.bench_rects[8].1.center().x).abs() < 0.01);
            // Hit-testing still resolves the displayed rect to its logical slot.
            assert_eq!(bench_at(&layout, layout.bench_rects[0].1.center()), Some(0));
            assert_eq!(bench_at(&layout, layout.bench_rects[8].1.center()), Some(8));
        } else {
            assert!(layout.bench_rects[0].1.center().x < layout.bench_rects[8].1.center().x);
        }
    }
}

#[test]
fn start_game_views_first_human_seat() {
    let mut ui = PvPUi::new();
    ui.start_game();
    assert_eq!(ui.active_seat, 1);
    assert_eq!(ui.view_seat, ui.active_seat);
    assert!(ui.human_seats.contains(&ui.view_seat));
}

#[test]
fn start_combat_views_watched_players_combat() {
    let mut ui = PvPUi::new();
    ui.start_game();
    // Inspect P3, then press Start: combat must open on P3's fight,
    // not jump to the first pairing.
    ui.view_seat = 3;
    ui.start_combat_now();
    assert_eq!(ui.phase(), PvPGamePhase::COMBAT);
    let expected = ui
        .manager()
        .borrow()
        .get_combat_host_for_player(3)
        .expect("P3 must be in a pairing");
    assert_eq!(ui.view_host, expected);
}

fn finish_round(ui: &mut PvPUi) {
    let mut guard = 0;
    while ui.manager().borrow_mut().step_all_combats() {
        guard += 1;
        assert!(guard < 100000, "combat never finished");
    }
    if let Some(m) = ui.match_.as_mut() {
        m.complete_combat_and_end_round().expect("round completes");
    }
}

fn force_bench_units(mgr: &Rc<RefCell<microautochess::manager::PvPGameManager>>, pid: i32, count: i32) {
    let p = mgr.borrow().get_player(pid);
    let team = p.borrow().team;
    let params = mgr.borrow().params.clone();
    for idx in 0..count {
        let u = microautochess::unit::Unit::new(
            UnitType::new("warrior"),
            microautochess::types::UnitRarity::COMMON,
            team,
            params.clone(),
        );
        u.borrow_mut().position = Some((-(team as i32), idx));
        p.borrow_mut().bench.insert(idx, Some(u));
    }
}

#[test]
fn combat_benches_carry_both_teams_units() {
    let mut ui = PvPUi::new();
    ui.start_game();
    // Give P1 and its preview opponent bench units before combat setup.
    let preview = ui.manager().borrow().preview_pairings();
    let opp = preview
        .iter()
        .find(|p| p.player1_id == 1 || p.player2_id == 1)
        .map(|p| if p.player1_id == 1 { p.player2_id } else { p.player1_id })
        .expect("P1 has a preview opponent");
    // Force benches after prep-to-end (bots would place them otherwise),
    // then begin combat directly so setup clones them.
    let mut m = ui.match_.take().expect("match started");
    m.run_preparation_to_end(None, 10000).unwrap();
    let mgr = m.manager();
    // Jump to round 5 (first PvP round; rounds 1-4 are PvE monster fights).
    mgr.borrow_mut().current_round = 5;
    force_bench_units(&mgr, 1, 2);
    force_bench_units(&mgr, opp, 2);
    m.begin_combat_phase_only().unwrap();
    ui.match_ = Some(m);
    assert_eq!(ui.phase(), PvPGamePhase::COMBAT);
    let host = ui.manager().borrow().get_combat_host_for_player(1).expect("P1 in a pairing");
    let board = ui.manager().borrow().get_board(host);
    for team in [Team::TEAM_1, Team::TEAM_2] {
        let n = (0..9).filter(|i| board_bench_unit(&board, team, *i).is_some()).count();
        assert!(n >= 2, "combat board bench for {team:?} must carry both teams' benched units, got {n}");
    }
}

#[test]
fn preview_pairings_match_actual_combat_pairings() {
    let mut ui = PvPUi::new();
    ui.start_game();
    let key = |ps: &[microautochess::bag::MatchPairing]| -> Vec<(i32, i32, bool)> {
        ps.iter().map(|p| (p.player1_id, p.player2_id, p.is_ghost_match)).collect()
    };
    // Round 1 is a PvE round (synthetic pairings); previewing applies to
    // PvP rounds, so jump to round 5 (first PvP round).
    ui.manager().borrow_mut().current_round = 5;
    let preview = key(&ui.manager().borrow().preview_pairings());
    assert!(!preview.is_empty());
    // Previewing again must not advance matchmaker state.
    assert_eq!(preview, key(&ui.manager().borrow().preview_pairings()));
    ui.start_combat_now();
    assert_eq!(ui.phase(), PvPGamePhase::COMBAT);
    assert_eq!(preview, key(ui.manager().borrow().current_pairings()));
}

#[test]
fn idle_human_loses_health_on_combat_losses() {
    let mut ui = PvPUi::new();
    ui.start_game();
    // Rounds 1-4 are PvE monster fights: losses deal NO player damage.
    // From round 5 (first PvP round) the idle P1 (empty board) loses
    // every PvP round and must take damage each time.
    let mut prev = ui.manager().borrow().get_player(1).borrow().health;
    for round in 1..=7 {
        ui.start_combat_now();
        assert_eq!(ui.phase(), PvPGamePhase::COMBAT);
        finish_round(&mut ui);
        let hp = ui.manager().borrow().get_player(1).borrow().health;
        if round <= 4 {
            assert_eq!(hp, prev, "PvE round {round} must deal no player damage: {prev} -> {hp}");
        } else {
            assert!(hp < prev, "round {round}: P1 health must drop after losing: {prev} -> {hp}");
        }
        prev = hp;
    }
}

#[test]
fn pvp_units_return_after_combat() {
    let mut ui = PvPUi::new();
    ui.start_game();
    // Place 3 mixed units for P1 (TEAM_1 home rows 0..3).
    let mgr_rc = ui.manager();
    let (board, params_rc) = {
        let mgr = mgr_rc.borrow();
        (mgr.get_board(1), mgr.params.clone())
    };
    for (ut, pos) in [
        (UnitType::new("warrior"), (1, 1)),
        (UnitType::new("archer"), (3, 2)),
        (UnitType::new("tank"), (5, 1)),
    ] {
        let u = microautochess::unit::Unit::new(ut, microautochess::types::UnitRarity::COMMON, Team::TEAM_1, params_rc.clone());
        u.borrow_mut().position = Some(pos);
        mgr_rc.borrow().get_player(1).borrow_mut().units_on_board.insert(pos, Some(u.clone()));
        board.borrow_mut().place_board_unit(&u, pos);
    }
    for round in 1..=5 {
        ui.start_combat_now();
        finish_round(&mut ui);
        let mgr_rc = ui.manager();
        let mgr = mgr_rc.borrow();
        let p1 = mgr.get_player(1);
        let pb = p1.borrow();
        let board1 = mgr.get_board(1);
        let bb = board1.borrow();
        assert_eq!(mgr.phase, PvPGamePhase::PREPARATION, "round {round} must end in prep");
        assert_eq!(pb.units_on_board.values().flatten().count(), 3, "round {round}: P1 roster restored");
        assert_eq!(bb.get_units_by_team(Team::TEAM_1).len(), 3, "round {round}: P1 units back on board");
    }
}

#[test]
fn combat_finish_returns_view_to_active_seat() {
    let mut ui = PvPUi::new();
    ui.start_game();
    // Spectate P3 (AI) into combat, then finish via the UI combat step:
    // prep must show the controlled seat (P1) again, with its units.
    ui.view_seat = 3;
    ui.start_combat_now();
    assert_eq!(ui.phase(), PvPGamePhase::COMBAT);
    assert_eq!(ui.view_seat, 3, "spectating during combat");
    ui.combat_step(1000.0);
    assert_eq!(ui.phase(), PvPGamePhase::PREPARATION);
    assert_eq!(ui.view_seat, ui.active_seat, "view returns home for planning");
}

#[test]
fn item_drop_onto_unit_equips_it() {
    let mut ui = PvPUi::new();
    ui.start_game();
    // Place a Warrior for P1 (TEAM_1) at (1,1) and give P1 a Warrior's Blade.
    let (board, params_rc) = {
        let mgr_rc = ui.manager();
        let mgr = mgr_rc.borrow();
        (mgr.get_board(1), mgr.params.clone())
    };
    let warrior = microautochess::unit::Unit::new(UnitType::new("warrior"), microautochess::types::UnitRarity::COMMON, Team::TEAM_1, params_rc.clone());
    warrior.borrow_mut().position = Some((1, 1));
    board.borrow_mut().place_board_unit(&warrior, (1, 1));
    {
        let mgr_rc = ui.manager();
        let mgr = mgr_rc.borrow();
        mgr.get_player(1).borrow_mut().item_inventory.push(Rc::new(RefCell::new(
            microautochess::items::Item::new(microautochess::items::ItemType::new("warriors_blade")),
        )));
    }
    // Fake previous-frame layout; drop the item on the Warrior's cell.
    let layout = compute_layout(
        egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(980.0, 640.0)),
        (7, 8),
        9,
        false,
    );
    let center = layout.centers.iter().find(|(p, _, _)| *p == (1, 1)).unwrap().1;
    ui.prev_layout = Some(layout);
    ui.resolve_item_drop(0, center);
    assert_eq!(warrior.borrow().equipped_items.len(), 1, "dropped item equips onto unit");
    let inv_len = {
        let mgr_rc = ui.manager();
        let p = mgr_rc.borrow().get_player(1);
        let n = p.borrow().item_inventory.len();
        n
    };
    assert_eq!(inv_len, 0, "item consumed from inventory");
}

#[test]
fn carousel_draft_flow_completes_round() {
    let mut ui = PvPUi::new();
    ui.start_game();
    // Jump to round 8 (stage 2 carousel): Start enters the draft; P1 is
    // first picker (all at 100 HP, id tiebreak) so the draft waits.
    ui.manager().borrow_mut().current_round = 8;
    ui.start_combat_now();
    assert_eq!(ui.phase(), PvPGamePhase::CAROUSEL);
    let (entries, order, next, picks0) = {
        let mgr_rc = ui.manager();
        let snap = mgr_rc.borrow().carousel_snapshot();
        snap
    };
    assert_eq!(entries.len(), 4);
    assert_eq!(order[next], 1);
    assert_eq!(ui.view_seat, 1);
    assert!(picks0.is_empty());
    ui.claim_carousel_ui(0);
    // Remaining bot picks reveal one per timed tick, then the round finishes.
    for _ in 0..4 {
        ui.carousel_tick(0.8);
    }
    assert_eq!(ui.phase(), PvPGamePhase::PREPARATION);
    let (_e, _o, _n, picks) = {
        let mgr_rc = ui.manager();
        let snap = mgr_rc.borrow().carousel_snapshot();
        snap
    };
    assert_eq!(picks.len(), 4, "all picks recorded for display");
    assert_eq!(picks[0].0, 1, "human picked first");
    assert_eq!(ui.manager().borrow().current_round, 9);
    assert_eq!(ui.view_seat, ui.active_seat);
}

#[test]
fn pending_range_clamps_stale_markers() {
    // Regression: switching combat views set usize::MAX/2 and the next
    // consume_events sliced log[MAX/2..] -> panic on a 62-event log.
    assert_eq!(pending_range(usize::MAX / 2, 62), 62..62);
    assert_eq!(pending_range(usize::MAX, 62), 62..62);
    assert_eq!(pending_range(999, 62), 62..62);
    assert_eq!(pending_range(10, 62), 10..62);
    assert_eq!(pending_range(62, 62), 62..62);
    assert_eq!(pending_range(0, 0), 0..0);
}

#[test]
fn bench_cell_rows_always_rendered() {
    // Both bench cell rows are always reserved/rendered so the board
    // size is stable across views; units are gated at draw time.
    let avail = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(980.0, 640.0));
    for mirror in [false, true] {
        let layout = compute_layout(avail, (7, 8), 9, mirror);
        assert_eq!(layout.bench_rects.len(), 9, "mirror={mirror}: bottom bench cells");
        assert_eq!(layout.enemy_bench_rects.len(), 9, "mirror={mirror}: top bench cells");
    }
}

#[test]
fn player_rows_sort_by_health_desc_then_id() {
    let row = |id, health| PlayerRow {
        id,
        health,
        max_health: 100,
        level: 1,
        alive: health > 0,
        outcome: None,
        any_outcome: false,
    };
    let mut rows = vec![row(3, 50), row(1, 80), row(2, 80), row(4, 0)];
    sort_player_rows(&mut rows);
    assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2, 3, 4]);
}

#[test]
fn shop_label_shows_display_name_cost_and_traits() {
    let params = GameParams::default();
    let slot = microautochess::dto::ShopSlotSnapshot {
        index: 0,
        is_empty: false,
        unit_type: Some("warrior".to_string()),
        item_type: None,
        item_name: None,
        level: 1,
        rarity: None,
        cost: 3,
    };
    assert_eq!(shop_slot_label(&slot, &params), "Warrior\n3g\nBulwark\nQuickblade");
    let empty = microautochess::dto::ShopSlotSnapshot {
        index: 0,
        is_empty: true,
        unit_type: None,
        item_type: None,
        item_name: None,
        level: 0,
        rarity: None,
        cost: 0,
    };
    assert_eq!(shop_slot_label(&empty, &params), "—");
}

#[test]
fn round_label_shows_round_stage_and_type() {
    let gp = GameParams::default();
    assert_eq!(round_label(&gp, 1), "Round 1 · Stage 1 · PvE — Minions I");
    assert_eq!(round_label(&gp, 5), "Round 5 · Stage 2 · PvP");
    assert_eq!(round_label(&gp, 11), "Round 11 · Stage 2 · PvE — Stone Golems");
    assert_eq!(round_label(&gp, 18), "Round 18 · Stage 3 · PvE — Wolves");
}

#[test]
fn perspective_follows_spectated_seat_in_pairing() {
    let pairings = [(1, 2), (3, 4)];
    // Spectating the non-host fighter: perspective is theirs (bottom/blue,
    // opponent top/red after mirroring for their team).
    assert_eq!(perspective_seat(4, 3, &pairings), 4);
    assert_eq!(perspective_seat(2, 1, &pairings), 2);
    assert_eq!(perspective_seat(3, 3, &pairings), 3);
    // Spectated seat not in the viewed pairing: fall back to host.
    assert_eq!(perspective_seat(2, 3, &pairings), 3);
    assert_eq!(perspective_seat(9, 3, &pairings), 3);
    assert_eq!(perspective_seat(4, 0, &pairings), 0);
}

#[test]
fn spectating_puts_viewed_player_red_on_top() {
    // Combat team of the opponent fighter (host keeps prep numbering).
    assert_eq!(combat_team_of(1, 1, Team::TEAM_1), Team::TEAM_1);
    assert_eq!(combat_team_of(3, 1, Team::TEAM_1), Team::TEAM_2);
    assert_eq!(combat_team_of(2, 2, Team::TEAM_2), Team::TEAM_2);
    assert_eq!(combat_team_of(1, 2, Team::TEAM_2), Team::TEAM_1);
    // Spectating someone else: perspective is their opponent's side, so
    // the viewed fighter's combat team colors red and (perspective ==
    // TEAM_1 mirroring) lands on top for a TEAM_2 viewed fighter.
    for (viewed_ct, active) in [(Team::TEAM_1, Team::TEAM_2), (Team::TEAM_2, Team::TEAM_1)] {
        let persp = combat_perspective_team(false, viewed_ct, active);
        assert_eq!(team_color(viewed_ct, persp), egui::Color32::from_rgb(220, 100, 100));
        assert_eq!(team_color(viewed_ct.opposite(), persp), egui::Color32::from_rgb(60, 140, 220));
    }
    // Own fight: perspective is the controlled human (blue, bottom).
    assert_eq!(
        combat_perspective_team(true, Team::TEAM_1, Team::TEAM_1),
        Team::TEAM_1
    );
    // Prep spectating mirrors by viewed_team.opposite(): viewed TEAM_2
    // lands on top (perspective TEAM_1 mirrors), viewed units red.
    for viewed in [Team::TEAM_1, Team::TEAM_2] {
        let persp = viewed.opposite();
        assert_eq!(team_color(viewed, persp), egui::Color32::from_rgb(220, 100, 100));
        assert_eq!(persp == Team::TEAM_1, viewed == Team::TEAM_2);
    }
}

#[test]
fn enemy_bench_units_are_always_red() {
    let red = egui::Color32::from_rgb(220, 100, 100);
    for team in [Team::TEAM_1, Team::TEAM_2] {
        assert_eq!(team_color(team, enemy_bench_viewer(team)), red);
    }
}

#[test]
fn team_color_is_viewer_relative() {
    let blue = egui::Color32::from_rgb(60, 140, 220);
    let red = egui::Color32::from_rgb(220, 100, 100);
    // Player 1 (TEAM_1) viewing: own units blue even though TEAM_1.
    assert_eq!(team_color(Team::TEAM_1, Team::TEAM_1), blue);
    assert_eq!(team_color(Team::TEAM_2, Team::TEAM_1), red);
    // Player 2 (TEAM_2) viewing: own units still blue.
    assert_eq!(team_color(Team::TEAM_2, Team::TEAM_2), blue);
    assert_eq!(team_color(Team::TEAM_1, Team::TEAM_2), red);
}

#[test]
fn symbol_fonts_scale_down_for_three_letter_symbols() {
    let r = 20.0;
    let s1 = unit_symbol_font_size(r, "W");
    let s2 = unit_symbol_font_size(r, "LM");
    let s3 = unit_symbol_font_size(r, "CHA");
    assert!(s1 > s2 && s2 > s3);
    assert!(s3 >= 8.0);
    assert!(carousel_symbol_font_size("LM") > carousel_symbol_font_size("CHA"));
}

#[test]
fn unit_lock_badge_and_shop_label_reflect_unlock_state() {
    let params = GameParams::with_roster_overlay("19_2").unwrap();
    let locked_ut = UnitType::new("ember_bear");
    let open_ut = UnitType::new("gloom_mummy");
    let mut unlocked = std::collections::BTreeSet::new();
    assert_eq!(unit_lock_badge(&params, open_ut, &unlocked), None);
    assert_eq!(unit_lock_badge(&params, locked_ut, &unlocked), Some(("[LOCKED]", true)));
    let slot = microautochess::dto::ShopSlotSnapshot {
        index: 0,
        is_empty: false,
        unit_type: Some("ember_bear".into()),
        rarity: Some("RARE".into()),
        level: 1,
        cost: 3,
        item_type: None,
        item_name: None,
    };
    assert!(shop_slot_label_with_unlocks(&slot, &params, Some(&unlocked))
        .lines()
        .next()
        .unwrap()
        .ends_with(" [L]"));
    unlocked.insert(locked_ut);
    assert_eq!(unit_lock_badge(&params, locked_ut, &unlocked), Some(("[UNLOCKED]", false)));
    assert!(!shop_slot_label_with_unlocks(&slot, &params, Some(&unlocked))
        .lines()
        .next()
        .unwrap()
        .ends_with(" [L]"));
}
