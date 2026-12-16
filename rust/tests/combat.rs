use std::rc::Rc;
use microautochess::board::{Board, BoardKind};
use microautochess::combat::CombatEngine;
use microautochess::player::Player;
use microautochess::types::{Team, UnitRarity, UnitType};

mod common;
use common::params;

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
        (UnitType::new("WARRIOR"), (1, 2)),
        (UnitType::new("ARCHER"), (3, 1)),
        (UnitType::new("TANK"), (2, 3)),
        (UnitType::new("MAGE"), (4, 1)),
    ];
    let placements2 = [
        (UnitType::new("WARRIOR"), (1, 5)),
        (UnitType::new("ARCHER"), (3, 6)),
        (UnitType::new("ASSASSIN"), (5, 4)),
        (UnitType::new("TANK"), (2, 4)),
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
fn empty_side_combat_ends_immediately() {
    let gp = params();
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    // Only TEAM_1 fields a unit; TEAM_2 is empty.
    let u = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    p1.borrow_mut().units_on_board.insert((1, 1), Some(u.clone()));
    board.borrow_mut().place_board_unit(&u, (1, 1));
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let mut engine = CombatEngine::new(board, p1, p2, Some(7), None, Some(gp.clone()));
    assert!(engine.is_over(), "empty-side combat must be over at setup");
    engine.execute_delayed_frame();
    engine.execute_delayed_frame();
    assert_eq!(engine.frame_number, 0, "no frames may execute against an empty side");
    assert!(engine.action_queue.is_empty(), "no actions may be planned against an empty side");
    assert_eq!(engine.simulate_combat(), 1, "TEAM_1 wins immediately");
    assert_eq!(engine.frame_number, 0);

    // Both sides empty: immediate draw.
    let board2 = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let e1 = Player::new(1, Team::TEAM_1, gp.clone());
    let e2 = Player::new(2, Team::TEAM_2, gp.clone());
    board2.borrow_mut().players.insert(Team::TEAM_1, e1.clone());
    board2.borrow_mut().players.insert(Team::TEAM_2, e2.clone());
    let mut empty = CombatEngine::new(board2, e1, e2, Some(7), None, Some(gp));
    assert!(empty.is_over());
    assert_eq!(empty.simulate_combat(), 0);
    assert_eq!(empty.frame_number, 0);
}

#[test]
fn cast_scheduling_uses_each_spells_own_delay() {
    use microautochess::params::GameParams;
    use microautochess::types::CombatAction;

    let planned_cast_frame = |spell_name: &str| -> i32 {
        let mut gp = GameParams::default();
        gp.units
            .get_mut(&UnitType::new("MAGE"))
            .unwrap()
            .base_stats
            .spell_name = spell_name.to_string();
        let gp = Rc::new(gp);
        let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
        let p1 = Player::new(1, Team::TEAM_1, gp.clone());
        let p2 = Player::new(2, Team::TEAM_2, gp.clone());
        let caster = microautochess::unit::Unit::new(
            UnitType::new("MAGE"),
            UnitRarity::COMMON,
            Team::TEAM_1,
            gp.clone(),
        );
        let max_mana = caster.borrow().base_stats.max_mana;
        caster.borrow_mut().current_mana = max_mana;
        let target = microautochess::unit::Unit::new(
            UnitType::new("TANK"),
            UnitRarity::COMMON,
            Team::TEAM_2,
            gp.clone(),
        );
        p1.borrow_mut().units_on_board.insert((3, 3), Some(caster.clone()));
        board.borrow_mut().place_board_unit(&caster, (3, 3));
        p2.borrow_mut().units_on_board.insert((3, 4), Some(target.clone()));
        board.borrow_mut().place_board_unit(&target, (3, 4));
        board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
        board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
        let mut engine = CombatEngine::new(board, p1, p2, Some(5), None, Some(gp.clone()));
        engine.execute_delayed_frame(); // frame 1 plans actions
        let caster_id = caster.borrow().id;
        engine
            .action_queue
            .iter()
            .find(|a| a.action_type == CombatAction::CAST_SPELL && a.unit.borrow().id == caster_id)
            .expect("caster should plan a cast")
            .resolution_frame
    };

    // single_target_magic_damage_splash: 0.2s = 2 frames at 10 FPS -> resolution frame 3.
    assert_eq!(planned_cast_frame("single_target_magic_damage_splash"), 3);
    // aoe_magic_damage_stun: 2.0s = 20 frames at 10 FPS -> resolution frame 21.
    assert_eq!(planned_cast_frame("aoe_magic_damage_stun"), 21);
}

#[test]
fn base_attack_speed_controls_attack_interval_in_frames() {
    use microautochess::params::GameParams;
    use microautochess::types::CombatAction;

    let mut gp = GameParams::default();
    gp.engine_fps = 20.0;
    gp.units
        .get_mut(&UnitType::new("WARRIOR"))
        .unwrap()
        .base_stats
        .base_attack_speed = 2.0;
    let gp = Rc::new(gp);
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let warrior = microautochess::unit::Unit::new(
        UnitType::new("WARRIOR"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    let tank = microautochess::unit::Unit::new(
        UnitType::new("TANK"),
        UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    p1.borrow_mut().units_on_board.insert((3, 3), Some(warrior.clone()));
    board.borrow_mut().place_board_unit(&warrior, (3, 3));
    p2.borrow_mut().units_on_board.insert((3, 4), Some(tank.clone()));
    board.borrow_mut().place_board_unit(&tank, (3, 4));
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());

    let mut engine = CombatEngine::new(board, p1, p2, Some(5), None, Some(gp.clone()));
    engine.execute_delayed_frame(); // frame 1 plans actions
    let warrior_id = warrior.borrow().id;
    let attack = engine
        .action_queue
        .iter()
        .find(|a| a.action_type == CombatAction::ATTACK && a.unit.borrow().id == warrior_id)
        .expect("warrior should plan a basic attack");
    // 2 attacks/sec at 20 FPS = one attack every 10 frames.
    assert_eq!(attack.resolution_frame, engine.frame_number + 10);
    let _ = tank;
}

#[test]
fn base_attack_speed_carries_overflow_initiative_between_attacks() {
    use microautochess::params::GameParams;
    use microautochess::types::CombatAction;

    let mut gp = GameParams::default();
    gp.units
        .get_mut(&UnitType::new("WARRIOR"))
        .unwrap()
        .base_stats
        .base_attack_speed = 1.2;
    let gp = Rc::new(gp);
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let warrior = microautochess::unit::Unit::new(
        UnitType::new("WARRIOR"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    let tank = microautochess::unit::Unit::new(
        UnitType::new("TANK"),
        UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    p1.borrow_mut().units_on_board.insert((3, 3), Some(warrior.clone()));
    board.borrow_mut().place_board_unit(&warrior, (3, 3));
    p2.borrow_mut().units_on_board.insert((3, 4), Some(tank.clone()));
    board.borrow_mut().place_board_unit(&tank, (3, 4));
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let mut engine = CombatEngine::new(board, p1, p2, Some(5), None, Some(gp.clone()));
    let warrior_id = warrior.borrow().id;

    // 10 FPS, 1.2 attacks/sec: first attack needs ceil(10 / 1.2) = 9 frames.
    engine.execute_delayed_frame(); // frame 1
    let attack = |engine: &CombatEngine| -> i32 {
        engine
            .action_queue
            .iter()
            .find(|a| a.action_type == CombatAction::ATTACK && a.unit.borrow().id == warrior_id)
            .expect("warrior should have a planned basic attack")
            .resolution_frame
    };
    assert_eq!(attack(&engine), 10);
    assert!((warrior.borrow().basic_attack_overflow - 0.8).abs() < 1e-9);

    // After attack 1 resolves at frame 10, the 0.8 overflow initiative leaves
    // 9.2 needed -> ceil(9.2 / 1.2) = 8 frames (frame 18), not a fixed 9.
    for _ in 2..=10 {
        engine.execute_delayed_frame();
    }
    assert_eq!(engine.frame_number, 10);
    assert_eq!(attack(&engine), 18);
    assert!((warrior.borrow().basic_attack_overflow - 0.4).abs() < 1e-9);

    // Next check: 9.6 needed / 1.2 = exactly 8 frames (frame 26), overflow 0.
    for _ in 11..=18 {
        engine.execute_delayed_frame();
    }
    assert_eq!(engine.frame_number, 18);
    assert_eq!(attack(&engine), 26);
    assert!(warrior.borrow().basic_attack_overflow.abs() < 1e-9);
}

#[test]
fn base_move_speed_carries_overflow_initiative_between_steps() {
    use microautochess::params::GameParams;
    use microautochess::types::CombatAction;

    let mut gp = GameParams::default();
    gp.units
        .get_mut(&UnitType::new("WARRIOR"))
        .unwrap()
        .base_stats
        .base_move_speed = 3.0;
    // Keep the enemy stationary and out of range while the warrior walks.
    gp.units
        .get_mut(&UnitType::new("TANK"))
        .unwrap()
        .base_stats
        .base_move_speed = 0.0001;
    gp.units
        .get_mut(&UnitType::new("TANK"))
        .unwrap()
        .base_stats
        .base_attack_speed = 0.0001;
    let gp = Rc::new(gp);
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let warrior = microautochess::unit::Unit::new(
        UnitType::new("WARRIOR"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    let tank = microautochess::unit::Unit::new(
        UnitType::new("TANK"),
        UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    p1.borrow_mut().units_on_board.insert((0, 0), Some(warrior.clone()));
    board.borrow_mut().place_board_unit(&warrior, (0, 0));
    p2.borrow_mut().units_on_board.insert((6, 7), Some(tank.clone()));
    board.borrow_mut().place_board_unit(&tank, (6, 7));
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let mut engine = CombatEngine::new(board, p1, p2, Some(5), None, Some(gp.clone()));
    let warrior_id = warrior.borrow().id;
    let next_move_frame = |engine: &CombatEngine| -> i32 {
        engine
            .action_queue
            .iter()
            .find(|a| a.action_type == CombatAction::MOVE && a.unit.borrow().id == warrior_id)
            .expect("warrior should have a planned move")
            .resolution_frame
    };

    // 10 FPS, 3 cells/sec: first step needs ceil(10 / 3) = 4 frames (frame 5),
    // carrying 4 * 3 - 10 = 2 overflow initiative.
    engine.execute_delayed_frame(); // frame 1
    assert_eq!(next_move_frame(&engine), 5);
    assert!((warrior.borrow().movement_overflow - 2.0).abs() < 1e-9);

    // Next step: only 8 initiative needed -> ceil(8 / 3) = 3 frames (frame 8).
    for _ in 2..=5 {
        engine.execute_delayed_frame();
    }
    assert_eq!(engine.frame_number, 5);
    assert_eq!(next_move_frame(&engine), 8);
    assert!((warrior.borrow().movement_overflow - 1.0).abs() < 1e-9);

    // Third step: 9 initiative / 3 = exactly 3 frames (frame 11), overflow 0.
    for _ in 6..=8 {
        engine.execute_delayed_frame();
    }
    assert_eq!(engine.frame_number, 8);
    assert_eq!(next_move_frame(&engine), 11);
    assert!(warrior.borrow().movement_overflow.abs() < 1e-9);
}

#[test]
fn unit_special_effects_apply_passive_listener() {
    use microautochess::items::{
        CauseKind, CauseSpec, EffectKind, EffectSpec, EffectTarget, ItemSpecialEffect,
    };
    use microautochess::params::GameParams;
    use microautochess::types::StatType;

    let mut gp = GameParams::default();
    let test_ut = UnitType::new("PASSIVE_TEST");
    let mut entry = gp.units[&UnitType::new("WARRIOR")].clone();
    entry.name = "Passive Test".into();
    entry.symbol = "PT".into();
    entry.traits.clear();
    entry.rarity = Some(UnitRarity::COMMON);
    entry.shop_order = Some(99);
    entry.special_effects = vec![ItemSpecialEffect {
        cause: CauseSpec {
            kind: CauseKind::PASSIVE,
            ..Default::default()
        },
        effects: vec![EffectSpec {
            kind: EffectKind::GAIN_STAT,
            target: EffectTarget::HOLDER,
            stat: Some(StatType::AD),
            value: 50.0,
            max_stacks: 1,
            ..Default::default()
        }],
        ..Default::default()
    }];
    gp.units.insert(test_ut, entry);
    gp.validate().unwrap();
    let gp = Rc::new(gp);
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let u = microautochess::unit::Unit::new(test_ut, UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let base_attack = u.borrow().get_attack_damage();
    let basic_ad = u.borrow().get_basic_ad();
    let enemy = microautochess::unit::Unit::new(
        UnitType::new("TANK"),
        UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    p1.borrow_mut().units_on_board.insert((3, 4), Some(u.clone()));
    p2.borrow_mut().units_on_board.insert((3, 5), Some(enemy.clone()));
    board.borrow_mut().place_board_unit(&u, (3, 4));
    board.borrow_mut().place_board_unit(&enemy, (3, 5));
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let _engine = CombatEngine::new(board, p1, p2, Some(3), None, Some(gp));
    assert!(
        (u.borrow().get_attack_damage() - base_attack * 1.5).abs() < 1e-9,
        "unit passive stat gain should apply at combat start"
    );
    assert!((u.borrow().get_basic_ad() - basic_ad).abs() < 1e-9);
    assert!((u.borrow().get_ad() - 150.0).abs() < 1e-9);
    assert!(u
        .borrow()
        .active_status_effects
        .iter()
        .any(|e| e.name.starts_with("Unit:PASSIVE_TEST:passive:")));
}

#[test]
fn zero_max_mana_units_attack_instead_of_cast_loop() {
    use microautochess::params::GameParams;
    use microautochess::types::CombatAction;

    let mut gp = GameParams::default();
    let zero_ut = UnitType::new("ZERO_MANA_TEST");
    let mut entry = gp.units[&UnitType::new("WARRIOR")].clone();
    entry.name = "Zero Mana Test".into();
    entry.symbol = "ZM".into();
    entry.traits.clear();
    entry.rarity = Some(UnitRarity::COMMON);
    entry.shop_order = Some(98);
    entry.base_stats.max_mana = 0.0;
    entry.base_stats.spell_name = "noop_mana_consume".into();
    gp.units.insert(zero_ut, entry);
    gp.validate().unwrap();
    let gp = Rc::new(gp);
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let u = microautochess::unit::Unit::new(zero_ut, UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let enemy = microautochess::unit::Unit::new(
        UnitType::new("TANK"),
        UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    p1.borrow_mut().units_on_board.insert((3, 4), Some(u.clone()));
    p2.borrow_mut().units_on_board.insert((3, 5), Some(enemy.clone()));
    board.borrow_mut().place_board_unit(&u, (3, 4));
    board.borrow_mut().place_board_unit(&enemy, (3, 5));
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let mut engine = CombatEngine::new(board, p1, p2, Some(3), None, Some(gp));
    engine.execute_delayed_frame();
    let pending = engine.get_pending_actions();
    assert!(
        pending.iter().any(|a| a.unit.borrow().id == u.borrow().id && a.action_type == CombatAction::ATTACK),
        "zero-mana unit should attack: {pending:?}"
    );
    assert!(
        !pending.iter().any(|a| a.unit.borrow().id == u.borrow().id && a.action_type == CombatAction::CAST_SPELL),
        "zero-mana unit must not cast-loop: {pending:?}"
    );
}

#[test]
fn engine_fork_isolation_and_determinism() {
    let gp = params();
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, (7, 8))));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    for (ut, pos, team, player) in [
        (UnitType::new("WARRIOR"), (3, 3), Team::TEAM_1, &p1),
        (UnitType::new("ARCHER"), (3, 4), Team::TEAM_2, &p2),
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
