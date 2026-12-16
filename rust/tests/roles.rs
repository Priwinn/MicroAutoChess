use std::rc::Rc;

use microautochess::board::{Board, BoardKind};
use microautochess::combat::CombatEngine;
use microautochess::params::GameParams;
use microautochess::player::Player;
use microautochess::roles::RoleDefinition;
use microautochess::status::Damage;
use microautochess::types::{CombatAction, DamageType, Team, UnitRarity, UnitType};

mod common;
use common::params;

#[test]
fn auto_battler_role_definitions_are_configurable_and_assigned() {
    let gp = GameParams::default();
    gp.validate().unwrap();

    let tank = gp.role_definition("TANK").expect("TANK role");
    assert_eq!(tank.mana_per_attack, 5.0);
    assert!(tank.mana_from_damage_taken);
    assert_eq!(tank.pre_mitigation_mana_rate, 0.01);
    assert_eq!(tank.post_mitigation_mana_rate, 0.03);
    assert_eq!(tank.damage_taken_mana_cap, 42.5);
    assert_eq!(tank.targeting_priority, 1.0);
    assert_eq!(tank.movement_priority, 0.0);
    assert_eq!(tank.omnivamp, 0.0);

    let fighter = gp.role_definition("FIGHTER").expect("FIGHTER role");
    assert_eq!(fighter.mana_per_attack, 10.0);
    assert_eq!(fighter.omnivamp, 0.1);
    assert_eq!(fighter.movement_priority, 1.0);
    assert!(!fighter.mana_from_damage_taken);

    let reaper = gp.role_definition("REAPER").expect("REAPER role");
    assert_eq!(reaper.mana_per_attack, 10.0);
    assert_eq!(reaper.targeting_priority, -1.0);
    assert_eq!(reaper.movement_priority, 1.0);
    assert!(!reaper.mana_from_damage_taken);

    let carry = gp.role_definition("CARRY").expect("CARRY role");
    assert_eq!(carry.mana_per_attack, 10.0);
    assert_eq!(carry.mana_regen_per_second, 0.0);
    assert_eq!(carry.movement_priority, 0.0);
    // The registry uses the wiki's team-role keys; Marksman/Assassin are the
    // wiki's combined-role labels for Carry/Reaper.
    assert!(gp.role_definition("MARKSMAN").is_none());
    assert!(gp.role_definition("ASSASSIN").is_none());
    assert_eq!(gp.role_definitions.len(), 6);

    let caster = gp.role_definition("CASTER").expect("CASTER role");
    assert_eq!(caster.mana_per_attack, 7.0);
    assert_eq!(caster.mana_regen_per_second, 2.0);
    assert_eq!(caster.movement_priority, 0.0);
    assert!(!caster.mana_from_damage_taken);

    let specialist = gp.role_definition("SPECIALIST").expect("SPECIALIST role");
    assert_eq!(specialist.mana_per_attack, 0.0);
    assert_eq!(specialist.movement_priority, 0.0);

    assert!(gp.unit_has_role(&UnitType::new("TANK"), "TANK"));
    assert!(gp.unit_has_role(&UnitType::new("WARRIOR"), "FIGHTER"));
    assert!(gp.unit_has_role(&UnitType::new("ASSASSIN"), "REAPER"));
    assert!(gp.unit_has_role(&UnitType::new("ARCHER"), "CARRY"));
    assert!(gp.unit_has_role(&UnitType::new("FOREST_ARCHER"), "CARRY"));
    assert!(gp.unit_has_role(&UnitType::new("MAGE"), "CASTER"));
    assert!(gp.unit_has_role(&UnitType::new("LIGHTNING_MAGE"), "CASTER"));

    // Custom roles are pure config: adding a role and assigning it to a unit
    // drives mana/rules without code changes.
    let mut custom = GameParams::default();
    custom.role_definitions.insert(
        "BRUISER".into(),
        RoleDefinition {
            name: "Bruiser".into(),
            description: String::new(),
            mana_per_attack: 3.0,
            mana_regen_per_second: 1.5,
            mana_from_damage_taken: true,
            pre_mitigation_mana_rate: 0.0,
            post_mitigation_mana_rate: 0.25,
            damage_taken_mana_cap: 12.0,
            targeting_priority: 4.0,
            movement_priority: 2.0,
            omnivamp: 0.2,
        },
    );
    custom
        .units
        .get_mut(&UnitType::new("ASSASSIN"))
        .unwrap()
        .roles = vec!["BRUISER".into()];
    let custom = Rc::new(custom);
    let u = microautochess::unit::Unit::new(
        UnitType::new("ASSASSIN"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        custom.clone(),
    );
    let b = u.borrow();
    assert_eq!(b.basic_attack_mana, 3.0);
    assert!((b.get_mana_regen() - 1.5).abs() < 1e-9);
    assert!((b.get_life_steal() - 0.2).abs() < 1e-9);
    assert_eq!(b.get_targeting_priority(), 4.0);
    assert_eq!(b.get_movement_priority(), 2.0);
    drop(b);

    // Invalid role configs are rejected.
    let mut bad = GameParams::default();
    bad.role_definitions.get_mut("TANK").unwrap().mana_per_attack = -1.0;
    assert!(bad.validate().unwrap_err().contains("manaPerAttack"));
    let mut bad = GameParams::default();
    bad.role_definitions.get_mut("CASTER").unwrap().mana_regen_per_second = -1.0;
    assert!(bad.validate().unwrap_err().contains("manaRegenPerSecond"));
    let mut bad = GameParams::default();
    bad.role_definitions.get_mut("TANK").unwrap().targeting_priority = f64::NAN;
    assert!(bad.validate().unwrap_err().contains("targetingPriority"));
    let mut bad = GameParams::default();
    bad.role_definitions.get_mut("FIGHTER").unwrap().movement_priority = f64::INFINITY;
    assert!(bad.validate().unwrap_err().contains("movementPriority"));
}

#[test]
fn role_mana_generation_attack_damage_and_regen_are_config_driven() {
    let gp = params();

    // Per-attack mana: Tank 5, Fighter/Reaper/Carry 10, Caster 7.
    for (ut, want) in [
        ("TANK", 5.0),
        ("WARRIOR", 10.0),
        ("ASSASSIN", 10.0),
        ("ARCHER", 10.0),
        ("MAGE", 7.0),
    ] {
        let u = microautochess::unit::Unit::new(
            UnitType::new(ut),
            UnitRarity::COMMON,
            Team::TEAM_1,
            gp.clone(),
        );
        u.borrow_mut().current_mana = 0.0;
        assert_eq!(u.borrow().basic_attack_mana, want, "{ut}");
        u.borrow_mut().add_basic_attack_mana();
        assert!((u.borrow().current_mana - want).abs() < 1e-9, "{ut} mana");
    }

    // Specialist default has no generic mana generation (unique per unit).
    let mut spec_gp = GameParams::default();
    let mut spec_entry = spec_gp.units[&UnitType::new("WARRIOR")].clone();
    spec_entry.roles = vec!["SPECIALIST".into()];
    spec_gp.units.insert(UnitType::new("SPEC_TEST"), spec_entry);
    let spec_gp = Rc::new(spec_gp);
    let spec = microautochess::unit::Unit::new(
        UnitType::new("SPEC_TEST"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        spec_gp,
    );
    spec.borrow_mut().current_mana = 0.0;
    spec.borrow_mut().add_basic_attack_mana();
    assert_eq!(spec.borrow().current_mana, 0.0);

    // Caster generates 2 mana per second; other roles do not.
    let caster = microautochess::unit::Unit::new(
        UnitType::new("MAGE"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    assert!((caster.borrow().get_mana_regen() - 2.0).abs() < 1e-9);
    let fighter = microautochess::unit::Unit::new(
        UnitType::new("WARRIOR"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    assert_eq!(fighter.borrow().get_mana_regen(), 0.0);
    assert!((fighter.borrow().get_omnivamp() - 0.1).abs() < 1e-9);

    // Combat mana regen tick: at 10 FPS / 1s interval, Caster gains 2 at frame 10
    // (before its first basic attack resolves at frame 11); Tank gains none.
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let mage = microautochess::unit::Unit::new(
        UnitType::new("MAGE"),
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
    for (u, pos, owner) in [(&mage, (3, 3), &p1), (&tank, (3, 4), &p2)] {
        owner.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
        board.borrow_mut().place_board_unit(u, pos);
    }
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let mut engine = CombatEngine::new(board, p1, p2, Some(3), None, Some(gp.clone()));
    for _ in 0..10 {
        engine.execute_delayed_frame();
    }
    assert!((mage.borrow().current_mana - 2.0).abs() < 1e-9, "caster mana {}", mage.borrow().current_mana);
    assert_eq!(tank.borrow().current_mana, 0.0, "tank has no passive regen");

    // Damage-taken mana: Tank yes (with 42.5/hit cap), others no.
    let tank = microautochess::unit::Unit::new(
        UnitType::new("TANK"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    tank.borrow_mut().current_mana = 0.0;
    let dmg = Damage {
        value: 100.0,
        frame_number: 1,
        dmg_type: Some(DamageType::TRUE),
        ..Damage::new(100.0, 1)
    };
    microautochess::unit::Unit::take_damage(&tank, dmg.clone(), None, "Test");
    // 1% pre (1) + 3% post (3) = 4 mana.
    assert!((tank.borrow().current_mana - 4.0).abs() < 1e-9, "tank mana {}", tank.borrow().current_mana);

    let tank2 = microautochess::unit::Unit::new(
        UnitType::new("TANK"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    tank2.borrow_mut().current_mana = 0.0;
    let huge = Damage {
        value: 100_000.0,
        frame_number: 1,
        dmg_type: Some(DamageType::TRUE),
        ..Damage::new(100_000.0, 1)
    };
    microautochess::unit::Unit::take_damage(&tank2, huge, None, "Test");
    assert!((tank2.borrow().current_mana - 42.5).abs() < 1e-9, "capped tank mana {}", tank2.borrow().current_mana);

    for ut in ["WARRIOR", "ASSASSIN", "MAGE"] {
        let u = microautochess::unit::Unit::new(
            UnitType::new(ut),
            UnitRarity::COMMON,
            Team::TEAM_1,
            gp.clone(),
        );
        u.borrow_mut().current_mana = 0.0;
        let dmg = Damage {
            value: 100.0,
            frame_number: 1,
            dmg_type: Some(DamageType::TRUE),
            ..Damage::new(100.0, 1)
        };
        microautochess::unit::Unit::take_damage(&u, dmg, None, "Test");
        assert_eq!(u.borrow().current_mana, 0.0, "{ut} should not gain damage mana");
    }

    // Role fields are configurable per role.
    let mut custom = GameParams::default();
    {
        let role = custom.role_definitions.get_mut("TANK").unwrap();
        role.mana_per_attack = 9.0;
        role.pre_mitigation_mana_rate = 0.0;
        role.post_mitigation_mana_rate = 0.5;
        role.damage_taken_mana_cap = 0.0;
    }
    let custom = Rc::new(custom);
    let tank3 = microautochess::unit::Unit::new(
        UnitType::new("TANK"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        custom,
    );
    assert_eq!(tank3.borrow().basic_attack_mana, 9.0);
    tank3.borrow_mut().current_mana = 0.0;
    let dmg = Damage {
        value: 100.0,
        frame_number: 1,
        dmg_type: Some(DamageType::TRUE),
        ..Damage::new(100.0, 1)
    };
    microautochess::unit::Unit::take_damage(&tank3, dmg, None, "Test");
    assert!((tank3.borrow().current_mana - 50.0).abs() < 1e-9, "custom tank mana {}", tank3.borrow().current_mana);
}

fn attacker_target_at(
    gp: Rc<GameParams>,
    attacker_type: &str,
    attacker_pos: (i32, i32),
    enemy_a: (&str, (i32, i32)),
    enemy_b: (&str, (i32, i32)),
) -> UnitType {
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let attacker = microautochess::unit::Unit::new(
        UnitType::new(attacker_type),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    let a = microautochess::unit::Unit::new(
        UnitType::new(enemy_a.0),
        UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    let b = microautochess::unit::Unit::new(
        UnitType::new(enemy_b.0),
        UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    for (u, pos, owner) in [
        (&attacker, attacker_pos, &p1),
        (&a, enemy_a.1, &p2),
        (&b, enemy_b.1, &p2),
    ] {
        owner.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
        board.borrow_mut().place_board_unit(u, pos);
    }
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let mut engine = CombatEngine::new(board, p1, p2, Some(17), None, Some(gp));
    engine.execute_delayed_frame();
    // The attacker should have planned a basic attack against its selected target.
    let attack_target = engine
        .action_queue
        .iter()
        .find(|act| {
            act.action_type == microautochess::types::CombatAction::ATTACK
                && act.unit.borrow().id == attacker.borrow().id
        })
        .and_then(|act| act.target.clone())
        .expect("attacker should plan a basic attack");
    let out = attack_target.borrow().unit_type;
    out
}

fn attacker_target(gp: Rc<GameParams>, attacker_type: &str, enemy_a: &str, enemy_b: &str) -> UnitType {
    attacker_target_at(
        gp,
        attacker_type,
        (3, 3),
        (enemy_a, (2, 3)),
        (enemy_b, (4, 3)),
    )
}

#[test]
fn role_targeting_priority_breaks_equal_distance_ties() {
    let gp = params();

    // Equal-distance tiebreak: Tank > Fighter/Carry/Caster/Specialist > Reaper.
    for _ in 0..8 {
        assert_eq!(
            attacker_target(gp.clone(), "MAGE", "TANK", "ASSASSIN"),
            UnitType::new("TANK")
        );
    }
    assert_eq!(attacker_target(gp.clone(), "MAGE", "TANK", "WARRIOR"), UnitType::new("TANK"));
    assert_eq!(attacker_target(gp.clone(), "MAGE", "WARRIOR", "ASSASSIN"), UnitType::new("WARRIOR"));
    assert_eq!(attacker_target(gp.clone(), "MAGE", "MAGE", "ASSASSIN"), UnitType::new("MAGE"));

    // Overriding role targetingPriority changes the outcome without code changes.
    let mut custom = GameParams::default();
    custom.role_definitions.get_mut("TANK").unwrap().targeting_priority = -5.0;
    custom.role_definitions.get_mut("REAPER").unwrap().targeting_priority = 5.0;
    let custom = Rc::new(custom);
    assert_eq!(attacker_target(custom, "MAGE", "TANK", "ASSASSIN"), UnitType::new("ASSASSIN"));
}

#[test]
fn role_targeting_uses_distance_then_priority_before_l2() {
    let gp = params();

    // Path distance is primary: when both enemies are in range their path
    // distance ties at 0, so targetingPriority is compared before L2 distance.
    // Tank priority 1 beats Warrior 0 despite the Tank being farther in L2.
    for _ in 0..8 {
        assert_eq!(
            attacker_target_at(
                gp.clone(),
                "MAGE",
                (3, 3),
                ("WARRIOR", (3, 4)),
                ("TANK", (5, 3)),
            ),
            UnitType::new("TANK")
        );
    }

    // Reaper has targetingPriority -1, so a neutral role wins the path-distance
    // tie even when the Reaper is closer in L2 distance.
    assert_eq!(
        attacker_target_at(
            gp.clone(),
            "MAGE",
            (3, 3),
            ("ASSASSIN", (3, 4)),
            ("WARRIOR", (5, 3)),
        ),
        UnitType::new("WARRIOR")
    );

    // Equal priority falls through to L2 distance: the closer Archer wins.
    assert_eq!(
        attacker_target_at(
            gp.clone(),
            "MAGE",
            (3, 3),
            ("ARCHER", (3, 4)),
            ("WARRIOR", (5, 3)),
        ),
        UnitType::new("ARCHER")
    );

    // An out-of-range Tank has greater path distance, so it never beats an
    // in-range enemy despite its targetingPriority.
    assert_eq!(
        attacker_target_at(
            gp.clone(),
            "MAGE",
            (0, 0),
            ("WARRIOR", (0, 1)),
            ("TANK", (6, 7)),
        ),
        UnitType::new("WARRIOR")
    );
}

fn contested_move_engine(gp: Rc<GameParams>, a_type: &str, b_type: &str) -> (CombatEngine, microautochess::UnitRef, microautochess::UnitRef) {
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let a = microautochess::unit::Unit::new(
        UnitType::new(a_type),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    let b = microautochess::unit::Unit::new(
        UnitType::new(b_type),
        UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    for (u, pos, owner) in [(&a, (3, 3), &p1), (&b, (3, 5), &p2)] {
        owner.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
        board.borrow_mut().place_board_unit(u, pos);
    }
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let mut engine = CombatEngine::new(board, p1, p2, Some(17), None, Some(gp));
    engine.execute_delayed_frame();
    (engine, a, b)
}

fn move_target(engine: &CombatEngine, unit: &microautochess::UnitRef) -> Option<(i32, i32)> {
    engine
        .action_queue
        .iter()
        .find(|act| {
            act.unit.borrow().id == unit.borrow().id && act.action_type == CombatAction::MOVE
        })
        .and_then(|act| act.target_position)
}

#[test]
fn role_movement_priority_controls_order_and_incoming_move_sets_up_attack() {
    // Observed board planner behavior: Fighters/Reapers (group A) move into a
    // contested hex before Tanks/Casters/Carries/Specialists (group B), even
    // when the group B unit has higher attack speed.
    let mut gp = GameParams::default();
    gp.units
        .get_mut(&UnitType::new("WARRIOR"))
        .unwrap()
        .base_stats
        .base_attack_speed = 0.1;
    gp.units
        .get_mut(&UnitType::new("TANK"))
        .unwrap()
        .base_stats
        .base_attack_speed = 5.0;
    let (mut engine, a, b) = contested_move_engine(Rc::new(gp), "WARRIOR", "TANK");
    let a_move = engine
        .action_queue
        .iter()
        .find(|act| act.unit.borrow().id == a.borrow().id && act.action_type == CombatAction::MOVE)
        .cloned()
        .expect("warrior has a planned move");
    assert_eq!(a_move.target_position, Some((3, 4)), "higher priority claims contested hex");
    let a_resolution = a_move.resolution_frame;
    // The lower-priority Tank reevaluates: the higher-priority Warrior is
    // moving into its range ((3,4) is adjacent to (3,5)), so it waits for the
    // move to finish instead of rerouting, then attacks the arrived Warrior.
    assert!(move_target(&engine, &b).is_none(), "Tank should wait for incoming move");
    while engine.frame_number < a_resolution {
        engine.execute_delayed_frame();
    }
    assert_eq!(a.borrow().position, Some((3, 4)), "winner enters contested hex");
    assert_eq!(b.borrow().position, Some((3, 5)), "Tank holds position");
    let b_attack = engine
        .action_queue
        .iter()
        .find(|act| {
            act.unit.borrow().id == b.borrow().id && act.action_type == CombatAction::ATTACK
        })
        .cloned()
        .expect("Tank should initiate an attack once the Warrior arrives");
    let attack_target = b_attack.target.expect("attack target");
    assert!(Rc::ptr_eq(&attack_target, &a));

    // Same role group: higher effective attack speed is planned first (Ice
    // Tank 0.85 vs Tank 0.8; both are TANK group B, range 1).
    let (engine, a, b) = contested_move_engine(params(), "TANK", "ICE_TANK");
    assert_eq!(move_target(&engine, &b), Some((3, 4)));
    assert!(move_target(&engine, &a).is_none());

    // Config override changes contested-move order without code changes.
    let mut custom = GameParams::default();
    custom.role_definitions.get_mut("TANK").unwrap().movement_priority = 2.0;
    let (engine, a, b) = contested_move_engine(Rc::new(custom), "WARRIOR", "TANK");
    assert_eq!(move_target(&engine, &b), Some((3, 4)));
    assert!(move_target(&engine, &a).is_none());
}

#[test]
fn role_config_roundtrips_through_json_and_rejects_invalid_values() {
    let mut gp = GameParams::default();
    gp.role_definitions.get_mut("FIGHTER").unwrap().omnivamp = 0.25;
    gp.role_definitions.insert(
        "SKIRMISHER".into(),
        RoleDefinition {
            name: "Skirmisher".into(),
            description: "test".into(),
            mana_per_attack: 8.0,
            mana_regen_per_second: 0.5,
            mana_from_damage_taken: false,
            pre_mitigation_mana_rate: 0.0,
            post_mitigation_mana_rate: 0.0,
            damage_taken_mana_cap: 0.0,
            targeting_priority: 2.0,
            movement_priority: 3.0,
            omnivamp: 0.05,
        },
    );
    gp.validate().unwrap();
    let reloaded = GameParams::load_from_json_str(&gp.to_json()).unwrap();
    assert_eq!(reloaded.role_definitions["FIGHTER"].omnivamp, 0.25);
    assert_eq!(reloaded.role_definitions["SKIRMISHER"].mana_per_attack, 8.0);
    assert_eq!(reloaded.role_definitions["SKIRMISHER"].targeting_priority, 2.0);
    assert_eq!(reloaded.role_definitions["SKIRMISHER"].movement_priority, 3.0);

    let mut bad = GameParams::default();
    bad.role_definitions.get_mut("FIGHTER").unwrap().omnivamp = -0.1;
    assert!(bad.validate().unwrap_err().contains("roleDefinitions"));
}

#[test]
fn existing_role_effects_apply_in_combat_damage_events() {
    // Fighter built-in omnivamp heals on damage dealt; Tank has none.
    let gp = params();
    let fighter = microautochess::unit::Unit::new(
        UnitType::new("WARRIOR"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    let victim = microautochess::unit::Unit::new(
        UnitType::new("TANK"),
        UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    fighter.borrow_mut().current_health = 100.0;
    let dmg = Damage {
        value: 100.0,
        frame_number: 1,
        dmg_type: Some(DamageType::TRUE),
        ..Damage::new(100.0, 1)
    };
    microautochess::unit::Unit::take_damage(&victim, dmg, Some(&fighter), "Test");
    assert!(fighter.borrow().current_health > 100.0, "fighter omnivamp should heal");
}
