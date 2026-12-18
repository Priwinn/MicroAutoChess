use std::cell::RefCell;
use std::rc::Rc;

use microautochess::board::{find_dash_destination, Board, BoardKind, DashQuery};
use microautochess::combat::CombatEngine;
use microautochess::params::{DashMode, GameParams, MovementMode};
use microautochess::player::Player;
use microautochess::pve_game::unit_detail_for;
use microautochess::spells::SpanKind;
use microautochess::types::{CombatAction, Team, UnitRarity, UnitType};
use microautochess::unit::Unit;

fn load_19_2() -> Rc<GameParams> {
    Rc::new(GameParams::with_roster_overlay("19_2").unwrap())
}

fn place_on_player_board(
    board: &Rc<RefCell<Board>>,
    player: &Rc<RefCell<Player>>,
    unit: &microautochess::UnitRef,
    pos: microautochess::Pos,
) {
    unit.borrow_mut().position = Some(pos);
    unit.borrow_mut().initial_position = Some(pos);
    board.borrow_mut().cells.get_mut(&pos).unwrap().place_unit(unit);
    player.borrow_mut().units_on_board.insert(pos, Some(unit.clone()));
}

#[test]
fn boulder_thrower_passive_formats_and_applies_attack_speed() {
    let gp = load_19_2();
    let bt = Unit::new(UnitType::new("boulder_thrower"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    bt.borrow_mut().base_stats.health = 50_000.0;
    bt.borrow_mut().current_health = 50_000.0;
    let detail = unit_detail_for(&gp, &bt);
    assert!(
        detail.spell_description.contains("9%"),
        "expected Boulder Thrower passive to display 9% AS, got: {}",
        detail.spell_description
    );
    assert!(
        !detail.spell_description.contains('{') && !detail.spell_description.contains('}'),
        "unexpanded placeholder in: {}",
        detail.spell_description
    );

    // Verify GAIN_STAT applies +0.09 AS per stack at 100 SP after 3 basic attacks.
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let dummy = Unit::new(UnitType::new("boulder_thrower"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    dummy.borrow_mut().base_stats.health = 50_000.0;
    dummy.borrow_mut().current_health = 50_000.0;
    place_on_player_board(&board, &p1, &bt, (0, 0));
    place_on_player_board(&board, &p2, &dummy, (2, 0));
    let base_as = bt.borrow().get_attack_speed();

    let mut engine = CombatEngine::new(board, p1, p2, Some(42), None, Some(gp));
    engine.simulate_combat_max(600);

    let after_as = bt.borrow().get_attack_speed();
    assert!(
        after_as >= base_as * 1.09 - 1e-6,
        "expected AS to increase by at least 9% (base={base_as}, after={after_as})"
    );
}

#[test]
fn rich_spell_descriptions_color_and_bold_current_star() {
    let gp = load_19_2();
    let ag = Unit::new(UnitType::new("arcade_gunner"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());

    let d1 = unit_detail_for(&gp, &ag);
    assert!(
        d1.spell_rich_description
            .iter()
            .any(|s| s.kind == SpanKind::Physical),
        "expected physical damage span in arcade_gunner rich description: {:?}",
        d1.spell_rich_description
    );
    assert!(
        d1.spell_rich_description
            .iter()
            .any(|s| s.bold && s.text == "150" && s.kind == SpanKind::Physical),
        "expected 1-star value 150 bolded: {:?}",
        d1.spell_rich_description
    );
    assert!(
        d1.spell_rich_description
            .iter()
            .any(|s| s.text.contains("Single Target Damage = (")),
        "expected star breakdown line: {:?}",
        d1.spell_rich_description
    );

    ag.borrow_mut().level = 2;
    let d2 = unit_detail_for(&gp, &ag);
    assert!(
        d2.spell_rich_description
            .iter()
            .any(|s| s.bold && s.text == "225" && s.kind == SpanKind::Physical),
        "expected 2-star value 225 bolded: {:?}",
        d2.spell_rich_description
    );
    assert!(
        !d2.spell_rich_description
            .iter()
            .any(|s| s.bold && s.text == "150"),
        "1-star value should no longer be bolded at 2-star: {:?}",
        d2.spell_rich_description
    );

    // Disco Rider has Buff (yellow) and Magic (cyan) spans.
    let dr = Unit::new(UnitType::new("disco_rider"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    let ddr = unit_detail_for(&gp, &dr);
    assert!(
        ddr.spell_rich_description.iter().any(|s| s.kind == SpanKind::Buff),
        "expected buff span in disco_rider: {:?}",
        ddr.spell_rich_description
    );
    assert!(
        ddr.spell_rich_description.iter().any(|s| s.kind == SpanKind::Magic),
        "expected magic span in disco_rider: {:?}",
        ddr.spell_rich_description
    );

    // Boulder Thrower has Physical and Buff (AS%) spans.
    let bt = Unit::new(UnitType::new("boulder_thrower"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let dbt = unit_detail_for(&gp, &bt);
    assert!(
        dbt.spell_rich_description.iter().any(|s| s.kind == SpanKind::Buff && s.text == "9%"),
        "expected 9% Buff span in boulder_thrower: {:?}",
        dbt.spell_rich_description
    );

    // Headless font registration + LayoutJob construction must never panic.
    let ctx = eframe::egui::Context::default();
    microautochess::rich_text::install_bold_font(&ctx);
    let job = microautochess::rich_text::build_layout_job(&d2.spell_rich_description, 12.0, 280.0);
    assert!(!job.sections.is_empty());
}

#[test]
fn arcade_gunner_bounces_prioritize_least_hit_enemy() {
    let gp = load_19_2();
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let ag = Unit::new(UnitType::new("arcade_gunner"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    ag.borrow_mut().current_health = 500.0;
    let e_primary = Unit::new(UnitType::new("boulder_thrower"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    let e_close_many_hits = Unit::new(UnitType::new("boulder_thrower"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    let e_far_unhit = Unit::new(UnitType::new("boulder_thrower"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    for e in [&e_primary, &e_close_many_hits, &e_far_unhit] {
        e.borrow_mut().base_stats.health = 50_000.0;
        e.borrow_mut().current_health = 50_000.0;
    }
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    place_on_player_board(&board, &p1, &ag, (0, 0));
    place_on_player_board(&board, &p2, &e_primary, (2, 0));
    place_on_player_board(&board, &p2, &e_close_many_hits, (3, 0));
    place_on_player_board(&board, &p2, &e_far_unhit, (6, 0));

    let spell = ag.borrow().base_stats.spell.clone().unwrap();
    assert!(spell.borrow().definition.effects[0].chain_prioritize_least_hit);

    // Pre-seed hit counts: e_close_many_hits has 5 hits, e_far_unhit has 0 hits.
    ag.borrow_mut().combat_hit_counts.insert(e_close_many_hits.borrow().id, 5);
    ag.borrow_mut().combat_hit_counts.insert(e_far_unhit.borrow().id, 0);

    spell.borrow_mut().set_target(Some(e_primary.clone()));
    spell.borrow_mut().execute(&ag, &board, 1, 0.0, 1.4, false, 1.0);

    let hits_close = ag.borrow().combat_hit_counts.get(&e_close_many_hits.borrow().id).copied().unwrap_or(0);
    let hits_far = ag.borrow().combat_hit_counts.get(&e_far_unhit.borrow().id).copied().unwrap_or(0);
    // Starting from (0, 5), least-hit bounces should hit e_far_unhit repeatedly before catching up to e_close_many_hits.
    assert!(hits_far >= 4, "expected far unhit enemy to receive least-hit bounces (far={hits_far}, close={hits_close})");
    assert!(hits_far + hits_close > 5);
}

#[test]
fn disco_rider_bounce_line_moves_ghosts_bounces_and_resets() {
    let gp = load_19_2();
    let dr_entry = gp.units.get(&UnitType::new("disco_rider")).unwrap();
    assert_eq!(dr_entry.movement_mode, MovementMode::BounceLine);
    let dr_spell = gp.spell_params.get("disco_roll").unwrap();
    assert!(
        dr_spell.passives.iter().all(|p| p.effects.iter().all(|e| e.kind != microautochess::items::EffectKind::REPOSITION_NEARBY)),
        "disco_roll should no longer contain REPOSITION_NEARBY"
    );

    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, (7, 7))));
    let dr = Unit::new(UnitType::new("disco_rider"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    // Enemy right next to Disco Rider (in melee attack range!).
    let e_adj = Unit::new(UnitType::new("boulder_thrower"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    let e_far = Unit::new(UnitType::new("boulder_thrower"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    dr.borrow_mut().current_health = 5000.0;
    dr.borrow_mut().current_mana = 0.0;
    e_adj.borrow_mut().base_stats.health = 50_000.0;
    e_adj.borrow_mut().current_health = 50_000.0;
    e_far.borrow_mut().base_stats.health = 50_000.0;
    e_far.borrow_mut().current_health = 50_000.0;

    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    place_on_player_board(&board, &p1, &dr, (2, 0));
    place_on_player_board(&board, &p2, &e_adj, (3, 0));
    place_on_player_board(&board, &p2, &e_far, (6, 0));

    let mut engine = CombatEngine::new(board.clone(), p1, p2, Some(7), None, Some(gp.clone()));
    engine.simulate_combat_max(1);
    let dr_move = engine.action_queue.iter().find(|a| a.unit.borrow().id == dr.borrow().id);
    assert!(dr_move.is_some(), "disco rider should plan an action");
    let dr_act = dr_move.unwrap();
    assert_eq!(
        dr_act.action_type,
        CombatAction::MOVE,
        "BounceLine unit must keep moving even when an enemy is in attack range"
    );
    // Ghosted past occupied (3, 0) along +x ray!
    assert_eq!(dr_act.target_position, Some((4, 0)));

    // Wall bounce: place at right wall facing +x, confirm it bounces back inward.
    let board2 = Rc::new(RefCell::new(Board::new(BoardKind::Hex, (7, 7))));
    let dr2 = Unit::new(UnitType::new("disco_rider"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    let e_wall = Unit::new(UnitType::new("boulder_thrower"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    dr2.borrow_mut().current_mana = 0.0;
    dr2.borrow_mut().move_dir = Some((1.0, 0.0));
    e_wall.borrow_mut().base_stats.health = 50_000.0;
    e_wall.borrow_mut().current_health = 50_000.0;
    let p1b = Player::new(1, Team::TEAM_1, gp.clone());
    let p2b = Player::new(2, Team::TEAM_2, gp.clone());
    place_on_player_board(&board2, &p1b, &dr2, (6, 2));
    place_on_player_board(&board2, &p2b, &e_wall, (1, 2));
    let mut engine2 = CombatEngine::new(board2, p1b, p2b, Some(9), None, Some(gp));
    engine2.simulate_combat_max(1);
    let act2 = engine2.action_queue.iter().find(|a| a.unit.borrow().id == dr2.borrow().id).unwrap();
    assert_eq!(act2.action_type, CombatAction::MOVE);
    let dest2 = act2.target_position.unwrap();
    assert!(dest2.0 < 6, "expected bounce off right wall inward, got {dest2:?}");
    assert!(dr2.borrow().move_dir.unwrap().0 < 0.0, "expected bounced move_dir.x < 0");

    // Verify clone_set copies move_dir + combat_hit_counts and round_reset clears both.
    dr2.borrow_mut().combat_hit_counts.insert(99, 3);
    let mut um = std::collections::HashMap::new();
    let mut im = std::collections::HashMap::new();
    let cloned = Unit::clone_set(&[dr2.clone()], &mut um, &mut im);
    assert_eq!(cloned[0].borrow().move_dir, dr2.borrow().move_dir);
    assert_eq!(cloned[0].borrow().combat_hit_counts.get(&99), Some(&3));
    dr2.borrow_mut().round_reset();
    assert!(dr2.borrow().move_dir.is_none());
    assert!(dr2.borrow().combat_hit_counts.is_empty());
}

#[test]
fn default_dash_rules_ranged_and_melee() {
    let board = Board::new(BoardKind::Hex, (7, 7));

    // Ranged Auto: dashes exactly N steps farthest from enemy centroid while staying in range of target.
    let ranged_dest = find_dash_destination(
        &board,
        &DashQuery {
            origin: (3, 3),
            target_pos: Some((3, 5)),
            attack_range: 4.0,
            is_ranged: true,
            mode: DashMode::Auto,
            steps: 2,
            closest_enemies: None,
            aoe_radius: 0.0,
            allow_stay: false,
            enemies: &[(1, (3, 5)), (2, (4, 5)), (3, (2, 5))],
        },
    )
    .expect("ranged dash should find a destination");
    assert_eq!(board.l1_distance((3, 3), ranged_dest), 2.0, "must dash exact 2 steps");
    assert!(
        board.l2_distance(ranged_dest, (3, 5)) <= 4.0 + board.range_offset * 4.0 + 1e-9,
        "must stay in attack range of target"
    );
    assert!(ranged_dest.1 < 3, "should dash away (lower y) from enemies at y=5, got {ranged_dest:?}");

    // Ranged Auto with closest_enemies = Some(1): flees away from the closest enemy (at (3, 2)) rather than far cluster (at (3, 6)).
    let closest_dest = find_dash_destination(
        &board,
        &DashQuery {
            origin: (3, 3),
            target_pos: Some((3, 6)),
            attack_range: 6.0,
            is_ranged: true,
            mode: DashMode::Auto,
            steps: 1,
            closest_enemies: Some(1),
            aoe_radius: 0.0,
            allow_stay: false,
            enemies: &[(1, (3, 2)), (2, (2, 6)), (3, (4, 6)), (4, (3, 6))],
        },
    )
    .expect("closest-enemy dash should find a destination");
    assert!(closest_dest.1 >= 3, "should move away from closest enemy at (3, 2), got {closest_dest:?}");

    // Melee Auto with AoE radius: maximizes targets hit among occupied enemies.
    let gp = load_19_2();
    let melee_board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, (7, 7))));
    let p1m = Player::new(1, Team::TEAM_1, gp.clone());
    let p2m = Player::new(2, Team::TEAM_2, gp.clone());
    let m_unit = Unit::new(UnitType::new("disco_rider"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    let e1 = Unit::new(UnitType::new("boulder_thrower"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    let e2 = Unit::new(UnitType::new("boulder_thrower"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    let e3 = Unit::new(UnitType::new("boulder_thrower"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    place_on_player_board(&melee_board, &p1m, &m_unit, (3, 3));
    // Around (4, 3) on an odd-r hex board, valid adjacent cells include (4, 2), (5, 3), and (4, 4).
    place_on_player_board(&melee_board, &p2m, &e1, (4, 2));
    place_on_player_board(&melee_board, &p2m, &e2, (5, 3));
    place_on_player_board(&melee_board, &p2m, &e3, (4, 4));
    let e_list = vec![
        (e1.borrow().id, (4, 2)),
        (e2.borrow().id, (5, 3)),
        (e3.borrow().id, (4, 4)),
    ];
    let mb = melee_board.borrow();
    let melee_aoe_dest = find_dash_destination(
        &mb,
        &DashQuery {
            origin: (3, 3),
            target_pos: Some((3, 4)),
            attack_range: 1.0,
            is_ranged: false,
            mode: DashMode::Auto,
            steps: 1,
            closest_enemies: None,
            aoe_radius: 1.0,
            allow_stay: false,
            enemies: &e_list,
        },
    )
    .expect("melee AoE dash should find a destination");
    let hits = e_list
        .iter()
        .filter(|&&(_, ep)| mb.l1_distance(melee_aoe_dest, ep) <= 1.0 + 1e-9)
        .count();
    assert_eq!(hits, 3, "expected melee AoE dash to hit all 3 enemies, got {melee_aoe_dest:?} hitting {hits}");

    // Melee Auto without AoE: dashes AroundTarget (adjacent to distant target).
    let melee_around_dest = find_dash_destination(
        &mb,
        &DashQuery {
            origin: (0, 0),
            target_pos: Some((5, 3)),
            attack_range: 1.0,
            is_ranged: false,
            mode: DashMode::Auto,
            steps: 1,
            closest_enemies: None,
            aoe_radius: 0.0,
            allow_stay: false,
            enemies: &e_list,
        },
    )
    .expect("melee AroundTarget dash should find a destination");
    assert_eq!(
        mb.l1_distance(melee_around_dest, (5, 3)),
        1.0,
        "expected melee AroundTarget dash adjacent to target, got {melee_around_dest:?}"
    );
}
