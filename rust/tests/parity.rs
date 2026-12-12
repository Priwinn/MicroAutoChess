use std::rc::Rc;

use microautochess::board::{Board, BoardKind};
use microautochess::combat::CombatEngine;
use microautochess::dto::{DtoActionType, PlayerActionDto, PlayerActionType};
use microautochess::headless::{HeadlessMatch, SeatSpec};
use microautochess::manager::PvPGameManager;
use microautochess::params::GameParams;
use microautochess::player::Player;
use microautochess::replay;
use microautochess::types::{Team, UnitRarity, UnitType};

fn params() -> Rc<GameParams> {
    Rc::new(GameParams::default())
}

#[test]
fn config_defaults_validate_and_roundtrip() {
    let gp = GameParams::default();
    gp.validate().unwrap();
    assert_eq!(gp.board_size, (7, 8));
    assert_eq!(gp.pool_sizes[&UnitRarity::COMMON], 29);
    let loaded = GameParams::load_from_json_str(&gp.to_json()).unwrap();
    assert_eq!(loaded.max_rounds, gp.max_rounds);
    assert_eq!(loaded.unit_base_stats[&UnitType::WARRIOR].health, 1200.0);
    let mut bad = gp.clone_params();
    bad.rarity_probabilities[0] = vec![0.5, 0.5, 0.5, 0.0, 0.0];
    assert!(bad.validate().is_err());
}

#[test]
fn config_partial_override_keeps_defaults() {
    let gp = GameParams::load_from_json_str(r#"{"version":1,"interestCap":9}"#).unwrap();
    assert_eq!(gp.interest_cap, 9);
    assert_eq!(gp.bench_size, GameParams::default().bench_size);
}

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

#[test]
fn bag_shop_is_seeded_deterministic() {
    let mk = || {
        let mut bag = microautochess::bag::SharedUnitBag::new(params(), Some(42));
        let a: Vec<String> = bag
            .generate_shop(3, Team::TEAM_1, 5)
            .iter()
            .map(|u| format!("{:?}", u.borrow().unit_type))
            .collect();
        let b: Vec<String> = bag
            .generate_shop(3, Team::TEAM_2, 5)
            .iter()
            .map(|u| format!("{:?}", u.borrow().unit_type))
            .collect();
        (a, b)
    };
    assert_eq!(mk(), mk());
}

fn combat_scenario(seed: i32) -> (i32, i32, usize) {
    let gp = params();
    let board = Board::new(BoardKind::Hex, (7, 8));
    let board = Rc::new(std::cell::RefCell::new(board));
    for t in [Team::TEAM_1, Team::TEAM_2] {
        board.borrow_mut().players.get(&t).unwrap().borrow_mut().max_units_on_board = 99;
    }
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    p1.borrow_mut().max_units_on_board = 99;
    p2.borrow_mut().max_units_on_board = 99;
    let placements1 = [
        (UnitType::WARRIOR, (1, 2)),
        (UnitType::ARCHER, (3, 1)),
        (UnitType::TANK, (2, 3)),
        (UnitType::MAGE, (4, 1)),
    ];
    let placements2 = [
        (UnitType::WARRIOR, (1, 5)),
        (UnitType::ARCHER, (3, 6)),
        (UnitType::ASSASSIN, (5, 4)),
        (UnitType::TANK, (2, 4)),
    ];
    for (ut, pos) in placements1 {
        let u = microautochess::unit::Unit::new(ut, UnitRarity::COMMON, Team::TEAM_1, gp.clone());
        p1.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
        board.borrow_mut().place_board_unit(&u, pos);
    }
    for (ut, pos) in placements2 {
        let u = microautochess::unit::Unit::new(ut, UnitRarity::COMMON, Team::TEAM_2, gp.clone());
        p2.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
        board.borrow_mut().place_board_unit(&u, pos);
    }
    // Board default players differ from p1/p2; register scenario players.
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let mut engine = CombatEngine::new(board, p1, p2, Some(seed), None, Some(gp));
    let winner = engine.simulate_combat();
    let frames = engine.frame_number;
    let events = engine.combat_log.borrow().len();
    (winner, frames, events)
}

#[test]
fn combat_is_seeded_deterministic_and_completes() {
    let a = combat_scenario(42);
    let b = combat_scenario(42);
    assert_eq!(a, b);
    assert!(a.1 > 0, "combat should advance frames");
    assert!(a.2 > 0, "combat should log events");
}

#[test]
fn headless_bot_match_reproduces() {
    let run = || {
        let mut m = HeadlessMatch::create_all_bots(4, params(), Some(4242), "Random");
        let standings = m.run_to_completion(1000).unwrap();
        let log = m.manager().borrow().action_log().join("\n");
        (standings, log)
    };
    let (s1, l1) = run();
    let (s2, l2) = run();
    assert_eq!(s1, s2);
    assert_eq!(l1, l2);
    let mut sorted = s1.clone();
    sorted.sort();
    assert_eq!(sorted, vec![1, 2, 3, 4]);
}

#[test]
fn dto_agent_plays_full_match() {
    let mut m = PvPGameManager::new(2, Some(params()), Some(7));
    m.start_game();
    let legal = m.get_legal_actions(1);
    assert!(legal.iter().any(|d| d.action_type == DtoActionType::LOCK_SHOP));
    let bad = m.submit_dto_action(&PlayerActionDto::buy(1, 99));
    assert!(!bad.success);
    m.enqueue_action(microautochess::dto::PlayerAction::new(1, PlayerActionType::LOCK_SHOP));
    m.process_pending_actions();
    assert!(m.get_last_action_result(1).unwrap().success);
}

#[test]
fn manager_fork_isolation() {
    let mut m = PvPGameManager::new(2, Some(params()), Some(23));
    m.start_game();
    let gold_before = m.get_player(1).borrow().gold;
    let fork = m.fork();
    let fork_gold_before = fork.get_player(1).borrow().gold;
    assert_eq!(fork_gold_before, gold_before);
    // Buying on the fork (via its own queue) must not affect the original.
    let mut fork = fork;
    let shop_idx = fork
        .get_player(1)
        .borrow()
        .shop_units
        .iter()
        .position(|u| u.is_some())
        .unwrap() as i32;
    fork.enqueue_action(microautochess::dto::PlayerAction {
        shop_index: Some(shop_idx),
        ..microautochess::dto::PlayerAction::new(1, PlayerActionType::BUY_UNIT)
    });
    fork.process_pending_actions();
    assert_eq!(m.get_player(1).borrow().gold, gold_before);
}

#[test]
fn engine_fork_isolation_and_determinism() {
    let gp = params();
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, (7, 8))));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    for (ut, pos, team, player) in [
        (UnitType::WARRIOR, (3, 3), Team::TEAM_1, &p1),
        (UnitType::ARCHER, (3, 4), Team::TEAM_2, &p2),
    ] {
        let u = microautochess::unit::Unit::new(ut, UnitRarity::COMMON, team, gp.clone());
        player.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
        board.borrow_mut().place_board_unit(&u, pos);
    }
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let mut engine = CombatEngine::new(board, p1, p2, Some(9), None, Some(gp));
    engine.execute_delayed_frame();
    let frames_before = engine.frame_number;
    let log_before = engine.combat_log.borrow().len();

    let mut fork = engine.fork();
    let _ = fork.simulate_combat();
    assert_eq!(engine.frame_number, frames_before);
    assert_eq!(engine.combat_log.borrow().len(), log_before);

    let mut f1 = engine.fork();
    let w1 = f1.simulate_combat();
    let mut f2 = engine.fork();
    let w2 = f2.simulate_combat();
    assert_eq!(w1, w2);
    assert_eq!(f1.frame_number, f2.frame_number);
    assert_eq!(f1.combat_log.borrow().len(), f2.combat_log.borrow().len());
}

#[test]
fn replay_roundtrip_and_tamper() {
    let mut m = HeadlessMatch::create_all_bots(4, params(), Some(2024), "Random");
    let standings = m.run_to_completion(1000).unwrap();
    let path = std::env::temp_dir().join(format!("mac-rs-replay-{}.jsonl", std::process::id()));
    let path_s = path.to_string_lossy().to_string();
    replay::write_replay(&mut m, &path_s).unwrap();
    let v = replay::verify_replay(&path_s);
    assert!(v.success, "verify failed: {}", v.message);
    assert_eq!(v.standings.unwrap(), standings);

    // Tamper: flip a winner in the first round line.
    let text = std::fs::read_to_string(&path_s).unwrap();
    let mut lines: Vec<String> = text.lines().map(|s| s.to_string()).collect();
    let idx = lines.iter().position(|l| l.contains("\"type\":\"round\"")).unwrap();
    let line = &lines[idx];
    let wpos = line.find("\"winner\":").expect("winner field in round line");
    let digit_pos = wpos + "\"winner\":".len();
    let orig = line.as_bytes()[digit_pos];
    let flipped = if orig == b'1' { b'2' } else { b'1' };
    let mut bytes = line.as_bytes().to_vec();
    bytes[digit_pos] = flipped;
    let tampered = String::from_utf8(bytes).unwrap();
    assert_ne!(tampered, lines[idx]);
    lines[idx] = tampered;
    std::fs::write(&path_s, lines.join("\n")).unwrap();
    let v2 = replay::verify_replay(&path_s);
    assert!(!v2.success, "tampered replay must fail verification");
    assert_eq!(v2.diverged_round, Some(1));
    let _ = std::fs::remove_file(&path_s);
}

#[test]
fn replay_partial_verifies() {
    let mut m = HeadlessMatch::create_all_bots(2, params(), Some(99), "Random");
    m.start();
    m.run_round().unwrap();
    let path = std::env::temp_dir().join(format!("mac-rs-partial-{}.jsonl", std::process::id()));
    let path_s = path.to_string_lossy().to_string();
    replay::write_replay(&mut m, &path_s).unwrap();
    let v = replay::verify_replay(&path_s);
    assert!(v.success, "partial verify failed: {}", v.message);
    let _ = std::fs::remove_file(&path_s);
}

#[test]
fn pve_setup_round_places_enemies_and_budgets() {
    let mut mgr = microautochess::pve::PvERoundManager::from_levels(
        microautochess::pve::levels(),
        0,
        Some(params()),
    );
    // First level is LEVELTANKSTEST with budgetInc 9.
    assert_eq!(mgr.initial_budget, 9);
    assert_eq!(mgr.player_budget, 9);
    let (board, enemy, player_units) = mgr.setup_round().unwrap();
    assert_eq!(enemy.len(), 28);
    assert!(player_units.is_empty());
    let occupied = board.borrow().get_units().len();
    assert!(occupied >= 1 && occupied <= 28);
    assert!(mgr.spend_budget(4));
    assert_eq!(mgr.player_budget, 5);
    assert!(!mgr.spend_budget(99));
    assert!(mgr.advance_round());
    assert_eq!(mgr.current_round(), 1);
    mgr.reset_to_start();
    assert_eq!(mgr.current_round(), 0);
    assert_eq!(mgr.player_budget, mgr.initial_budget);
}

#[test]
fn pve_game_buy_place_sell_and_loss_retry() {
    use microautochess::pve::level1;
    use microautochess::pve_game::{PvEGame, PvEPhase, Selection};
    let mut game = PvEGame::new_with_levels(vec![level1()], microautochess::params::GameParams::default());
    let budget0 = game.manager.player_budget;
    assert!(budget0 >= 1);

    // Buy a warrior (cost 1 for COMMON) → bench has a unit, budget drops.
    assert!(game.buy(UnitType::WARRIOR));
    assert_eq!(game.manager.player_budget, budget0 - 1);
    assert!(game.player.borrow().bench.values().any(|u| u.is_some()));

    // Click bench slot 0, then an own-half board cell → unit placed on board.
    game.click_bench(0);
    assert_eq!(game.selected, Some(Selection::Bench(0)));
    game.click_board_cell((3, 6));
    assert!(game.player.borrow().units_on_board.contains_key(&(3, 6)));

    // Sell the board unit back for its sell value.
    game.click_board_cell((3, 6));
    assert_eq!(game.selected, Some(Selection::Board((3, 6))));
    let before = game.manager.player_budget;
    assert!(game.sell_selected());
    assert_eq!(game.manager.player_budget, before + 1);

    // Start combat with an empty board → loss → retry to Preparation.
    game.start_combat();
    let mut guard = 0;
    while game.phase == PvEPhase::Combat && guard < 100000 {
        game.update(0.1);
        guard += 1;
    }
    assert_eq!(game.phase, PvEPhase::Preparation);
}

#[test]
fn pve_game_victory_path() {
    use microautochess::pve::LevelConfig;
    use microautochess::pve_game::{PvEGame, PvEPhase};
    use std::collections::BTreeMap;
    let mut units = BTreeMap::new();
    units.insert((0, 0), UnitType::ARCHER);
    let level = LevelConfig::new((7, 8), units, 0, "hex");
    let mut game = PvEGame::new_with_levels(vec![level], microautochess::params::GameParams::default());
    // Give the player three level-3 tanks on the board.
    for pos in [(2, 5), (3, 6), (4, 5)] {
        let u = microautochess::unit::Unit::new(UnitType::TANK, UnitRarity::COMMON, Team::TEAM_2, params());
        u.borrow_mut().level = 3;
        game.board.borrow_mut().place_board_unit(&u, pos);
    }
    game.start_combat();
    let mut guard = 0;
    while game.phase == PvEPhase::Combat && guard < 100000 {
        game.update(0.1);
        guard += 1;
    }
    assert_eq!(game.phase, PvEPhase::GameWon, "phase={:?} after guard={} msg={}", game.phase, guard, game.last_message);
    game.restart();
    assert_eq!(game.phase, PvEPhase::Preparation);
    assert_eq!(game.manager.current_round(), 0);
}

#[test]
fn pve_game_drag_bench_to_bench_and_board() {
    use microautochess::pve::level1;
    use microautochess::pve_game::{PvEGame, Selection};
    let mut game = PvEGame::new_with_levels(vec![level1()], microautochess::params::GameParams::default());
    assert!(game.buy(UnitType::WARRIOR));
    assert!(game.buy(UnitType::ARCHER));
    // Drag bench 0 -> bench 1 (occupied: swaps via player_move_unit).
    game.selected = Some(Selection::Bench(0));
    assert!(game.move_selected_to_bench(1));
    assert!(game.player.borrow().bench.get(&1).cloned().flatten().is_some());
    assert!(game.player.borrow().bench.get(&0).cloned().flatten().is_some());
    // Drag bench 1 -> board cell in own half.
    game.selected = Some(Selection::Bench(1));
    assert!(game.move_selected_to_board((2, 6)));
    assert!(game.player.borrow().units_on_board.contains_key(&(2, 6)));
    // Enemy-half destination is rejected and clears the selection.
    game.selected = Some(Selection::Board((2, 6)));
    assert!(!game.move_selected_to_board((2, 1)));
    assert_eq!(game.selected, None);
}

#[test]
fn pve_game_board_full_message_is_not_wrong_half() {
    use microautochess::pve::level1;
    use microautochess::pve_game::{PvEGame, Selection};
    let mut game = PvEGame::new_with_levels(vec![level1()], microautochess::params::GameParams::default());
    // Level 1 budget is 3; buy three distinct COMMON units (cost 1 each) so
    // no star-up merge happens, then place all three: board is full (3/3).
    for ut in [UnitType::WARRIOR, UnitType::ARCHER, UnitType::MAGE] {
        assert!(game.buy(ut), "buy {ut:?}");
    }
    for (bench_idx, cell) in [(0, (3, 6)), (1, (2, 6)), (2, (4, 6))] {
        game.selected = Some(Selection::Bench(bench_idx));
        assert!(game.move_selected_to_board(cell), "place at {cell:?}: {}", game.last_message);
    }
    game.manager.add_budget(2);
    assert!(game.buy(UnitType::TANK));
    game.click_bench(0);
    assert_eq!(game.selected, Some(Selection::Bench(0)));
    // Empty own-half cell, but the board is at level capacity.
    assert!(!game.move_selected_to_board((5, 6)));
    assert!(game.last_message.contains("Board is full"), "msg: {}", game.last_message);
    assert!(!game.last_message.contains("your half"), "msg: {}", game.last_message);

    // Enemy-half destination gets the half message instead.
    game.click_bench(0);
    assert!(!game.move_selected_to_board((3, 1)));
    assert!(game.last_message.contains("your half"), "msg: {}", game.last_message);
}

#[test]
fn pve_unit_detail_and_trait_summaries() {
    use microautochess::items::{Item, ItemType as ItemKind};
    use microautochess::pve::level1;
    use microautochess::pve_game::{PvEGame, Selection};
    let mut game = PvEGame::new_with_levels(vec![level1()], microautochess::params::GameParams::default());
    assert!(game.buy(UnitType::WARRIOR));
    assert!(game.buy(UnitType::TANK));
    game.selected = Some(Selection::Bench(0));
    assert!(game.move_selected_to_board((2, 6)));
    game.selected = Some(Selection::Bench(1));
    assert!(game.move_selected_to_board((3, 6)));

    let warrior = game.player.borrow().units_on_board[&(2, 6)].clone().unwrap();
    // Equip a Warrior's Blade directly (prep-time detail lists it; attack bonus
    // applies via status effects at combat start, as in C#).
    warrior.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(Item::new(ItemKind::WARRIORS_BLADE))));
    let d = game.unit_detail(&warrior);
    assert_eq!(d.spell_name, "adjacent_physical_damage");
    assert!(d.spell_description.contains("adjacent"), "desc: {}", d.spell_description);
    assert!(d.trait_names.iter().any(|t| t == "Bulwark"), "traits: {:?}", d.trait_names);
    assert_eq!(d.items.len(), 1);
    assert_eq!(d.items[0].name, "Warrior's Blade");
    assert_eq!(d.current_health, d.max_health);

    // Warrior + Tank are distinct Bulwark types → breakpoint 2 active.
    let traits = game.player_traits();
    let bulwark = traits.iter().find(|t| t.name == "Bulwark").expect("bulwark summary");
    assert_eq!(bulwark.current_count, 2);
    assert!(bulwark.is_active);
    let lines = microautochess::traits::trait_tooltip_lines(bulwark, Some(game.params()));
    assert!(lines[0].contains("(2)") && lines[0].contains("DEFENSE"), "lines: {lines:?}");
}

#[test]
fn pve_damage_stats_and_speed_controls() {
    use microautochess::pve::LevelConfig;
    use microautochess::pve_game::{PvEGame, PvEPhase};
    use std::collections::BTreeMap;
    let mut units = BTreeMap::new();
    units.insert((0, 0), UnitType::ARCHER);
    let level = LevelConfig::new((7, 8), units, 0, "hex");
    let mut game = PvEGame::new_with_levels(vec![level], microautochess::params::GameParams::default());
    let u = microautochess::unit::Unit::new(UnitType::TANK, UnitRarity::COMMON, Team::TEAM_2, params());
    u.borrow_mut().level = 3;
    game.board.borrow_mut().place_board_unit(&u, (3, 6));
    game.player.borrow_mut().units_on_board.insert((3, 6), Some(u.clone()));

    game.speed_up();
    assert_eq!(game.fps, 20.0);
    game.speed_down();
    assert_eq!(game.fps, 10.0);

    game.start_combat();
    let mut guard = 0;
    while game.phase == PvEPhase::Combat && guard < 100000 {
        game.update(0.1);
        guard += 1;
    }
    let stats = game.last_damage_stats.clone().expect("stats stored at combat end");
    assert!(!stats.done.is_empty(), "someone dealt damage");
    let total_done: f64 = stats.done.values().map(|b| b.total()).sum();
    assert!(total_done > 0.0);
    assert!(!stats.taken.is_empty());
    assert!(!stats.info.is_empty());
    // Live view after finish falls back to the stored stats.
    assert_eq!(game.current_damage_stats().done.len(), stats.done.len());
}

#[test]
fn pve_enemy_units_move_during_combat() {
    use microautochess::pve::level1;
    use microautochess::pve_game::{PvEGame, PvEPhase};
    let mut game = PvEGame::new_with_levels(vec![level1()], microautochess::params::GameParams::default());
    // Player tank near the bottom; leave a gap so the enemy must walk.
    let u = microautochess::unit::Unit::new(UnitType::TANK, UnitRarity::COMMON, Team::TEAM_2, params());
    game.board.borrow_mut().place_board_unit(&u, (3, 6));
    game.start_combat();
    let enemy_tank_pos = |g: &PvEGame| {
        g.enemy
            .borrow()
            .units_on_board
            .values()
            .flatten()
            .find(|x| x.borrow().unit_type == UnitType::TANK)
            .and_then(|x| x.borrow().position)
    };
    let start = enemy_tank_pos(&game).expect("enemy tank positioned");
    let mut moved = false;
    for _ in 0..200 {
        if game.phase != PvEPhase::Combat {
            break;
        }
        game.update(0.1);
        if enemy_tank_pos(&game).map(|p| p != start).unwrap_or(false) {
            moved = true;
            break;
        }
    }
    assert!(moved, "enemy tank never moved from {start:?}");
}

#[test]
fn pve_tank_grid_enemy_advances_without_stacking() {
    use microautochess::pve::level_tanks_test;
    use microautochess::pve_game::{PvEGame, PvEPhase};
    use std::collections::HashSet;
    let mut game = PvEGame::new_with_levels(
        vec![level_tanks_test(), microautochess::pve::level_tanks()],
        microautochess::params::GameParams::default(),
    );
    // All 28 enemy tanks must actually occupy board cells after setup
    // (regression: default board players' level capacity silently rejected
    // placements past the third, leaving cell-less units that never move).
    {
        let board = game.board.borrow();
        let occupied = board.get_units_by_team(Team::TEAM_1).len();
        assert_eq!(occupied, 28, "enemy tanks must all be placed in cells");
    }
    for pos in [(3, 6), (2, 6), (4, 6)] {
        let u = microautochess::unit::Unit::new(UnitType::TANK, UnitRarity::COMMON, Team::TEAM_2, params());
        game.board.borrow_mut().place_board_unit(&u, pos);
    }
    game.start_combat();
    for _ in 0..100 {
        if game.phase != PvEPhase::Combat {
            break;
        }
        game.update(0.1);
    }
    // Front-row tanks advance into rows 4+; no two units share a cell.
    let positions: Vec<microautochess::Pos> = game
        .enemy
        .borrow()
        .units_on_board
        .values()
        .flatten()
        .filter_map(|u| u.borrow().position)
        .collect();
    let advanced = positions.iter().filter(|p| p.1 >= 4).count();
    assert!(advanced >= 5, "expected front tanks to advance, positions: {positions:?}");
    let unique: HashSet<_> = positions.iter().collect();
    assert_eq!(unique.len(), positions.len(), "enemy units stacked on cells: {positions:?}");

    // Round transition re-placement must also place the full formation.
    assert!(game.manager.advance_round());
    game.manager.apply_round_to_board(&game.board, &game.enemy, &game.player);
    let occupied = game.board.borrow().get_units_by_team(Team::TEAM_1).len();
    assert_eq!(occupied, 28, "enemy formation not fully placed after round advance");
}

#[test]
fn pvp_external_seat_loop_completes_rounds() {
    use microautochess::dto::DtoActionType;
    use std::collections::HashMap as StdHashMap;
    let seats = vec![
        SeatSpec { player_id: 1, kind: "External".into(), seed: None },
        SeatSpec { player_id: 2, kind: "Random".into(), seed: Some(5) },
    ];
    let mut m = HeadlessMatch::new(2, params(), Some(77), Some(seats), None);
    m.start();
    for _round in 0..3 {
        // Preparation: external seat buys first legal BUY, else places first
        // bench unit with a legal MOVE, ticking bots along each time.
        let mut guard = 0;
        loop {
            let legal = m.get_legal_actions(1);
            let occupied: std::collections::HashSet<[i32; 2]> = m
                .get_observation(1)
                .board_units
                .iter()
                .filter_map(|u| u.position)
                .collect();
            let act = legal
                .iter()
                .find(|d| d.action_type == DtoActionType::BUY_UNIT)
                .cloned()
                .or_else(|| {
                    legal
                        .iter()
                        .find(|d| {
                            d.action_type == DtoActionType::MOVE_UNIT
                                && d.from.map(|f| f[0] < 0).unwrap_or(false)
                                && d.to.map(|t| t[0] >= 0 && !occupied.contains(&t)).unwrap_or(false)
                        })
                        .cloned()
                });
            let mut ext: StdHashMap<i32, Option<microautochess::dto::PlayerActionDto>> = StdHashMap::new();
            ext.insert(1, act.clone());
            let r = m.prep_tick(Some(&ext));
            guard += 1;
            assert!(guard < 10000, "prep loop stuck");
            if !r.any_action && r.acted_seats.is_empty() {
                break;
            }
        }
        // Combat: begin, step to completion, finalize.
        m.begin_combat_phase_only().unwrap();
        let mut steps = 0;
        while m.manager().borrow_mut().step_all_combats() {
            steps += 1;
            assert!(steps < 100000);
        }
        m.complete_combat_and_end_round().unwrap();
    }
    assert_eq!(m.history.len(), 3);
    assert!(m.history.iter().all(|h| !h.results.is_empty()));
}

#[test]
fn seat_specs_cover_all_players() {
    let seats: Vec<SeatSpec> = (1..=4)
        .map(|id| SeatSpec { player_id: id, kind: "Random".into(), seed: Some(id) })
        .collect();
    let m = HeadlessMatch::new(4, params(), Some(1), Some(seats), None);
    assert_eq!(m.seat_specs.len(), 4);
}
