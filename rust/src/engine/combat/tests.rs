use super::*;
use crate::board::{Board, BoardKind};
use crate::types::UnitType;

#[test]
fn moving_one_hex_keeps_in_range_target_and_clears_out_of_range_target() {
    use crate::player::Player;
    let gp = Rc::new(GameParams::default());
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let warrior = crate::unit::Unit::new(
        UnitType::new("WARRIOR"),
        crate::types::UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    let archer = crate::unit::Unit::new(
        UnitType::new("ARCHER"),
        crate::types::UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    let tank = crate::unit::Unit::new(
        UnitType::new("TANK"),
        crate::types::UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    for (u, pos, owner) in [
        (&warrior, (3, 3), &p1),
        (&archer, (5, 3), &p2),
        (&tank, (4, 4), &p2),
    ] {
        owner.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
        board.borrow_mut().place_board_unit(u, pos);
    }
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let mut engine = CombatEngine::new(board, p1, p2, Some(3), None, Some(gp));
    // Lock onto the Archer; the Warrior must move one hex toward it.
    warrior.borrow_mut().current_target = Some(Rc::downgrade(&archer));
    engine.execute_delayed_frame();
    let move_plan = engine
        .action_queue
        .iter()
        .find(|a| a.unit.borrow().id == warrior.borrow().id && a.action_type == CombatAction::MOVE)
        .cloned()
        .expect("warrior should plan a move toward its locked target");
    assert_eq!(move_plan.target_position, Some((4, 3)));
    let resolution = move_plan.resolution_frame;
    while engine.frame_number < resolution {
        engine.execute_delayed_frame();
    }
    assert_eq!(warrior.borrow().position, Some((4, 3)));
    // The Archer is still in range after the move, so the cached target is
    // retained instead of re-running the equal-distance Tank tiebreak.
    let target = warrior.borrow().current_target().expect("warrior should have a target");
    assert!(
        Rc::ptr_eq(&target, &archer),
        "in-range target should be kept after moving one hex, got {:?}",
        target.borrow().unit_type
    );

    // If the current target is out of range after the move, the cached
    // target is cleared for re-evaluation.
    let gp2 = Rc::new(GameParams::default());
    let board2 = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp2.board_size)));
    let q1 = Player::new(1, Team::TEAM_1, gp2.clone());
    let q2 = Player::new(2, Team::TEAM_2, gp2.clone());
    let mover = crate::unit::Unit::new(
        UnitType::new("WARRIOR"),
        crate::types::UnitRarity::COMMON,
        Team::TEAM_1,
        gp2.clone(),
    );
    let far = crate::unit::Unit::new(
        UnitType::new("TANK"),
        crate::types::UnitRarity::COMMON,
        Team::TEAM_2,
        gp2.clone(),
    );
    for (u, pos, owner) in [(&mover, (3, 3), &q1), (&far, (6, 7), &q2)] {
        owner.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
        board2.borrow_mut().place_board_unit(u, pos);
    }
    board2.borrow_mut().players.insert(Team::TEAM_1, q1.clone());
    board2.borrow_mut().players.insert(Team::TEAM_2, q2.clone());
    let mut engine2 = CombatEngine::new(board2, q1, q2, Some(3), None, Some(gp2));
    mover.borrow_mut().current_target = Some(Rc::downgrade(&far));
    let mut move_action = PlannedAction::new(mover.clone(), CombatAction::MOVE);
    move_action.target_position = Some((4, 3));
    engine2.execute_moves(&[move_action]);
    assert_eq!(mover.borrow().position, Some((4, 3)));
    assert!(mover.borrow().current_target().is_none());
}

#[test]
fn unit_waits_only_when_no_enemy_range_path_exists() {
    use crate::player::Player;
    use crate::types::UnitRarity;
    let mut gp = GameParams::default();
    gp.unit_level_up = false;
    let gp = Rc::new(gp);
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    p1.borrow_mut().max_units_on_board = 99;
    p2.borrow_mut().max_units_on_board = 99;
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let attacker = crate::unit::Unit::new(
        UnitType::new("WARRIOR"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    let enemy = crate::unit::Unit::new(
        UnitType::new("TANK"),
        UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    assert!(board.borrow_mut().place_board_unit(&attacker, (3, 3)));
    assert!(board.borrow_mut().place_board_unit(&enemy, (6, 7)));
    let neighbors = board.borrow().adjacent_positions((3, 3));
    let mut blocker_positions = Vec::new();
    for pos in neighbors {
        let blocker = crate::unit::Unit::new(
            UnitType::new("WARRIOR"),
            UnitRarity::COMMON,
            Team::TEAM_1,
            gp.clone(),
        );
        assert!(board.borrow_mut().place_board_unit(&blocker, pos));
        blocker_positions.push(pos);
    }
    let mut engine = CombatEngine::new(board.clone(), p1, p2, Some(3), None, Some(gp));
    let all_units = vec![attacker.clone(), enemy.clone()];
    let blocked = engine
        .plan_unit_action(&attacker, &all_units)
        .expect("plan result");
    assert_eq!(
        blocked.action_type,
        CombatAction::WAIT,
        "surrounded unit with no path to any enemy range should WAIT"
    );
    // Opening one adjacent cell restores a path, so the unit must MOVE.
    board.borrow_mut().remove_unit_from_cell(blocker_positions[0]);
    let unblocked = engine
        .plan_unit_action(&attacker, &all_units)
        .expect("plan result");
    assert_eq!(
        unblocked.action_type,
        CombatAction::MOVE,
        "unit should move once a path to enemy range exists"
    );
}

#[test]
fn higher_priority_enemy_move_only_forces_wait_when_destination_is_in_range() {
    use crate::player::Player;
    use crate::types::UnitRarity;
    let mut gp = GameParams::default();
    gp.unit_level_up = false;
    let gp = Rc::new(gp);
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let tank = crate::unit::Unit::new(
        UnitType::new("TANK"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    let mover = crate::unit::Unit::new(
        UnitType::new("WARRIOR"),
        UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    assert!(board.borrow_mut().place_board_unit(&tank, (3, 3)));
    assert!(board.borrow_mut().place_board_unit(&mover, (0, 7)));
    let mut engine = CombatEngine::new(board, p1, p2, Some(3), None, Some(gp.clone()));
    let all_units = vec![tank.clone(), mover.clone()];

    // Higher-priority enemy MOVE lands far outside Tank range: Tank still
    // plans its own move/reroute.
    engine.action_queue.clear();
    let mut far_move = PlannedAction::new(mover.clone(), CombatAction::MOVE);
    far_move.target_position = Some((0, 0));
    far_move.resolution_frame = 99;
    engine.action_queue.push(far_move);
    let action = engine
        .plan_unit_action(&tank, &all_units)
        .expect("plan result");
    assert_eq!(action.action_type, CombatAction::MOVE);

    // The same higher-priority enemy moving adjacent (into Tank range)
    // makes the Tank hold position instead.
    engine.action_queue.clear();
    let mut incoming = PlannedAction::new(mover.clone(), CombatAction::MOVE);
    incoming.target_position = Some((3, 4));
    incoming.resolution_frame = 99;
    engine.action_queue.push(incoming);
    let action = engine
        .plan_unit_action(&tank, &all_units)
        .expect("plan result");
    assert_eq!(action.action_type, CombatAction::WAIT);

    // But if an enemy is already in range, the Tank must attack it instead
    // of looking at higher-priority enemies moving into range.
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let q1 = Player::new(1, Team::TEAM_1, gp.clone());
    let q2 = Player::new(2, Team::TEAM_2, gp.clone());
    board.borrow_mut().players.insert(Team::TEAM_1, q1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, q2.clone());
    let tank2 = crate::unit::Unit::new(
        UnitType::new("TANK"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    let near_enemy = crate::unit::Unit::new(
        UnitType::new("ARCHER"),
        UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    let incoming_mover = crate::unit::Unit::new(
        UnitType::new("WARRIOR"),
        UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    assert!(board.borrow_mut().place_board_unit(&tank2, (3, 3)));
    assert!(board.borrow_mut().place_board_unit(&near_enemy, (3, 4)));
    assert!(board.borrow_mut().place_board_unit(&incoming_mover, (0, 7)));
    let mut engine2 = CombatEngine::new(board, q1, q2, Some(3), None, Some(gp));
    let all_units2 = vec![tank2.clone(), near_enemy.clone(), incoming_mover.clone()];
    let mut incoming = PlannedAction::new(incoming_mover.clone(), CombatAction::MOVE);
    incoming.target_position = Some((2, 3));
    incoming.resolution_frame = 99;
    engine2.action_queue.push(incoming);
    let action = engine2
        .plan_unit_action(&tank2, &all_units2)
        .expect("plan result");
    assert_eq!(action.action_type, CombatAction::ATTACK);
    assert!(Rc::ptr_eq(action.target.as_ref().unwrap(), &near_enemy));
}

#[test]
fn untargetable_triggers_retarget_and_cancels_queued_attacks() {
    let gp = Rc::new(GameParams::default());
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let maker = |ty: UnitType, team: Team, pos: Pos| {
        let u = crate::unit::Unit::new(ty, crate::types::UnitRarity::COMMON, team, gp.clone());
        u.borrow_mut().position = Some(pos);
        u
    };
    let holder = maker(UnitType::new("WARRIOR"), Team::TEAM_1, (3, 3));
    let ally = maker(UnitType::new("ARCHER"), Team::TEAM_1, (3, 4));
    let attacker = maker(UnitType::new("WARRIOR"), Team::TEAM_2, (3, 5));
    for (u, owner, pos) in [
        (holder.clone(), &p1, (3, 3)),
        (ally.clone(), &p1, (3, 4)),
        (attacker.clone(), &p2, (3, 5)),
    ] {
        owner.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
        board.borrow_mut().place_board_unit(&u, pos);
    }
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let mut engine = CombatEngine::new(board, p1, p2, Some(1), None, Some(gp));
    attacker.borrow_mut().current_target = Some(Rc::downgrade(&holder));
    let mut queued = PlannedAction::new(attacker.clone(), CombatAction::ATTACK);
    queued.target = Some(holder.clone());
    queued.resolution_frame = 10;
    engine.action_queue.push(queued);

    engine.retarget_from_untargetable(&holder);

    assert!(engine.action_queue.is_empty(), "queued attack on untargetable target cancelled");
    let new_target = attacker.borrow().current_target().expect("retargeted");
    assert!(Rc::ptr_eq(&new_target, &ally), "attacker should retarget to the ally");
}

#[test]
fn simulate_combat_max_matches_manual_delayed_frames() {
    use crate::types::UnitRarity;
    fn make_engine(gp: Rc<GameParams>) -> CombatEngine {
        let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
        let p1 = Player::new(1, Team::TEAM_1, gp.clone());
        let p2 = Player::new(2, Team::TEAM_2, gp.clone());
        board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
        board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
        for (ut, team, pos) in [
            (UnitType::new("WARRIOR"), Team::TEAM_1, (3, 3)),
            (UnitType::new("ARCHER"), Team::TEAM_1, (2, 2)),
            (UnitType::new("WARRIOR"), Team::TEAM_2, (3, 4)),
            (UnitType::new("TANK"), Team::TEAM_2, (4, 4)),
        ] {
            let u = crate::unit::Unit::new(ut, UnitRarity::COMMON, team, gp.clone());
            // Let place_board_unit register the unit in the player's
            // units_on_board map and set its position; pre-inserting the
            // same position would make add_unit_to_board reject the cell.
            assert!(
                board.borrow_mut().place_board_unit(&u, pos),
                "unit should be placed at {pos:?}"
            );
        }
        CombatEngine::new(board, p1, p2, Some(11), None, Some(gp))
    }
    let gp = Rc::new(GameParams::default());
    let mut simulated = make_engine(gp.clone());
    let winner = simulated.simulate_combat_max(2000);
    let mut manual = make_engine(gp);
    while !manual.is_over() {
        manual.execute_delayed_frame();
    }
    assert_eq!(simulated.frame_number, manual.frame_number);
    assert!(simulated.frame_number > 0, "combat should advance frames");
    // `simulate_combat_max` also records the frame-0 START_EVENT, while
    // the manual `execute_delayed_frame` loop does not.
    assert_eq!(
        simulated.combat_log.borrow().len(),
        manual.combat_log.borrow().len() + 1
    );
    let h1: f64 = units_of(&manual.player1)
        .iter()
        .filter(|u| u.borrow().is_alive())
        .map(|u| u.borrow().current_health)
        .sum();
    let h2: f64 = units_of(&manual.player2)
        .iter()
        .filter(|u| u.borrow().is_alive())
        .map(|u| u.borrow().current_health)
        .sum();
    let p1_alive = manual.team_has_alive_units(&manual.player1);
    let p2_alive = manual.team_has_alive_units(&manual.player2);
    let manual_winner = if !p1_alive && !p2_alive {
        0
    } else if !p1_alive {
        2
    } else if !p2_alive {
        1
    } else if h1 > h2 {
        1
    } else if h2 > h1 {
        2
    } else {
        0
    };
    assert_eq!(winner, manual_winner);
}
