//! Integration tests for Phase S1 Sandbox / developer helpers (`microautochess::sandbox`).

use std::rc::Rc;

use microautochess::dto::PlayerActionDto;
use microautochess::headless::{HeadlessMatch, SeatSpec};
use microautochess::items::ItemType;
use microautochess::manager::PvPGameManager;
use microautochess::params::GameParams;
use microautochess::sandbox::{SpawnDest, SpawnUnitOpts};
use microautochess::status::StatusEffect;
use microautochess::traits::TraitType;
use microautochess::types::{CombatEventType, PvPGamePhase, Team, UnitType};

#[test]
fn sandbox_spawn_bench_board_shop_and_combine() {
    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    let mut mgr = PvPGameManager::new(2, Some(gp.clone()), Some(42));
    mgr.start_game();
    mgr.phase = PvPGamePhase::PREPARATION;

    let ut = UnitType::new("beach_croc");
    let pool_before = mgr.unit_bag.get_remaining(ut);

    // 1. Spawn 3x 1-star with auto_combine=false, ignore_pool=true -> 3 separate bench copies, pool unchanged.
    let n = mgr
        .dev_spawn_unit(
            1,
            ut,
            SpawnUnitOpts {
                star_level: 1,
                count: 3,
                dest: SpawnDest::Bench,
                auto_combine: false,
                ignore_pool: true,
            },
        )
        .unwrap();
    assert_eq!(n, 3);
    assert_eq!(mgr.unit_bag.get_remaining(ut), pool_before);
    let p1 = mgr.get_player(1);
    let bench_units: Vec<_> = p1.borrow().bench.values().flatten().cloned().collect();
    assert_eq!(bench_units.len(), 3);
    assert!(bench_units.iter().all(|u| u.borrow().level == 1));

    // Clear bench without returning to pool.
    assert_eq!(mgr.dev_clear_bench(1, false), 3);
    assert_eq!(mgr.unit_bag.get_remaining(ut), pool_before);

    // 2. Spawn 3x 1-star with auto_combine=true, ignore_pool=false -> combines into 1x 2-star and consumes 3 pool copies.
    let n2 = mgr
        .dev_spawn_unit(
            1,
            ut,
            SpawnUnitOpts {
                star_level: 1,
                count: 3,
                dest: SpawnDest::Bench,
                auto_combine: true,
                ignore_pool: false,
            },
        )
        .unwrap();
    assert_eq!(n2, 3);
    assert_eq!(mgr.unit_bag.get_remaining(ut), pool_before - 3);
    let bench_after: Vec<_> = p1.borrow().bench.values().flatten().cloned().collect();
    assert_eq!(bench_after.len(), 1);
    assert_eq!(bench_after[0].borrow().level, 2);

    // 3. Spawn directly onto board: cap respected when ignore_cap=false, bypassed when ignore_cap=true.
    p1.borrow_mut().max_units_on_board = 1;
    let b_ok = mgr
        .dev_spawn_unit(
            1,
            ut,
            SpawnUnitOpts {
                star_level: 3,
                count: 2,
                dest: SpawnDest::Board { ignore_cap: false },
                auto_combine: false,
                ignore_pool: true,
            },
        )
        .unwrap();
    assert_eq!(b_ok, 1, "board cap 1 must stop second unit when ignore_cap=false");

    let b_over = mgr
        .dev_spawn_unit(
            1,
            UnitType::new("gem_guardian"),
            SpawnUnitOpts {
                star_level: 2,
                count: 1,
                dest: SpawnDest::Board { ignore_cap: true },
                auto_combine: false,
                ignore_pool: true,
            },
        )
        .unwrap();
    assert_eq!(b_over, 1, "ignore_cap=true must allow spawning past board cap");
    assert_eq!(p1.borrow().used_board_slots(), 2);

    // 4. Spawn into Shop overwrites/fills slot with desired unit.
    let s_ok = mgr
        .dev_spawn_unit(
            2,
            UnitType::new("discord_mage"),
            SpawnUnitOpts {
                star_level: 1,
                count: 2,
                dest: SpawnDest::Shop,
                auto_combine: false,
                ignore_pool: true,
            },
        )
        .unwrap();
    assert_eq!(s_ok, 2);
    let p2 = mgr.get_player(2);
    let shop_matches = p2
        .borrow()
        .shop_units
        .iter()
        .flatten()
        .filter(|u| u.borrow().unit_type == UnitType::new("discord_mage"))
        .count();
    assert!(shop_matches >= 2);
}

#[test]
fn sandbox_items_equip_unequip_and_level11() {
    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    let mut mgr = PvPGameManager::new(2, Some(gp), Some(7));
    mgr.start_game();
    mgr.phase = PvPGamePhase::PREPARATION;

    let ut = UnitType::new("beach_croc");
    mgr.dev_spawn_unit(
        1,
        ut,
        SpawnUnitOpts {
            star_level: 1,
            count: 1,
            dest: SpawnDest::Board { ignore_cap: true },
            ..Default::default()
        },
    )
    .unwrap();
    let p1 = mgr.get_player(1);
    let unit = p1.borrow().units_on_board.values().flatten().next().unwrap().clone();

    // Grant to inventory.
    let sword = mgr.params.basic_item_types()[0];
    mgr.dev_grant_item(1, sword, None).unwrap();
    assert_eq!(p1.borrow().item_inventory.len(), 1);
    assert_eq!(mgr.dev_clear_inventory(1), 1);
    assert!(p1.borrow().item_inventory.is_empty());

    // Direct equip Scroll of Ascension raises effective_max_level to 11.
    let scroll = ItemType::new("scroll_of_ascension");
    mgr.dev_grant_item(1, scroll, Some(&unit)).unwrap();
    assert_eq!(unit.borrow().equipped_items.len(), 1);
    assert_eq!(p1.borrow().effective_max_level(), 11);
    assert_eq!(mgr.dev_set_level(1, 11).unwrap(), 11);
    assert_eq!(p1.borrow().level, 11);

    // Unequip all returns item to inventory and resets effective_max_level to 10.
    assert_eq!(mgr.dev_unequip_all(1, &unit), 1);
    assert!(unit.borrow().equipped_items.is_empty());
    assert_eq!(p1.borrow().item_inventory.len(), 1);
    assert_eq!(p1.borrow().effective_max_level(), 10);

    // Clearing board returns equipped items to inventory.
    mgr.dev_grant_item(1, sword, Some(&unit)).unwrap();
    let inv_before = p1.borrow().item_inventory.len();
    assert_eq!(mgr.dev_clear_board(1, false), 1);
    assert_eq!(p1.borrow().item_inventory.len(), inv_before + 1);
}

#[test]
fn sandbox_health_revive_and_god_mode() {
    let gp = Rc::new(GameParams::default());
    let mut mgr = PvPGameManager::new(2, Some(gp), Some(99));
    mgr.start_game();
    mgr.phase = PvPGamePhase::PREPARATION;

    // Eliminate P2 -> revive -> GAME_OVER returns to PREPARATION.
    mgr.dev_set_health(2, 0).unwrap();
    assert!(!mgr.is_player_alive(2));
    mgr.phase = PvPGamePhase::GAME_OVER;
    mgr.dev_set_health(2, 100).unwrap();
    assert!(mgr.is_player_alive(2));
    assert_eq!(mgr.get_player(2).borrow().health, 100);
    assert_eq!(mgr.phase, PvPGamePhase::PREPARATION);
    assert!(mgr.elimination_order().is_empty());

    // God Mode prevents HP loss and board wipe in combat.
    mgr.dev_god_mode = true;
    mgr.dev_set_health(1, 1).unwrap();
    let strong_ut = mgr.params.unit_types()[0];
    mgr.dev_spawn_unit(
        2,
        strong_ut,
        SpawnUnitOpts {
            star_level: 3,
            count: 2,
            dest: SpawnDest::Board { ignore_cap: true },
            auto_combine: false,
            ignore_pool: true,
        },
    )
    .unwrap();
    mgr.dev_spawn_unit(
        1,
        strong_ut,
        SpawnUnitOpts {
            star_level: 1,
            count: 1,
            dest: SpawnDest::Board { ignore_cap: true },
            auto_combine: false,
            ignore_pool: true,
        },
    )
    .unwrap();
    // Run a combat round; P1 should survive at 1 HP with their unit intact.
    mgr.begin_combat_phase();
    mgr.run_all_combats();
    mgr.end_round();
    assert!(mgr.is_player_alive(1), "God Mode must prevent elimination");
    assert_eq!(mgr.get_player(1).borrow().health, 1, "God Mode must deal 0 combat damage");
    assert!(
        mgr.get_player(1).borrow().units_on_board.values().flatten().count() >= 1,
        "God Mode must not wipe P1's board"
    );

    // Free reroll and shop lock toggle.
    let g0 = mgr.get_player(1).borrow().gold;
    mgr.dev_free_reroll(1, true).unwrap();
    assert_eq!(mgr.get_player(1).borrow().gold, g0);
    assert!(mgr.dev_toggle_shop_lock(1).unwrap());
    assert!(mgr.is_shop_locked(1));
    assert!(!mgr.dev_toggle_shop_lock(1).unwrap());

    // Streaks helper.
    mgr.dev_set_streaks(1, 0, 4).unwrap();
    assert_eq!(mgr.get_player(1).borrow().loss_streak, 4);
}

#[test]
fn sandbox_freeze_bots_and_snapshot_restore() {
    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    let seats = vec![
        SeatSpec { player_id: 1, kind: "External".into(), seed: None },
        SeatSpec { player_id: 2, kind: "Random".into(), seed: Some(11) },
    ];
    let mut hm = HeadlessMatch::new(2, gp, Some(123), Some(seats), None);
    hm.start();
    hm.freeze_bots = true;

    let p2_gold_before = hm.manager().borrow().get_player(2).borrow().gold;
    let res = hm.prep_tick(None);
    assert!(!res.any_action, "freeze_bots must skip all AI actions");
    assert!(res.acted_seats.is_empty());
    assert_eq!(hm.manager().borrow().get_player(2).borrow().gold, p2_gold_before);

    // External actions still execute while bots are frozen (including on AI seats for Edit Any Seat).
    let mut ext = std::collections::HashMap::new();
    ext.insert(2, Some(PlayerActionDto::buy_experience(2)));
    hm.manager().borrow_mut().get_player(2).borrow_mut().gold = 20;
    let res_ext = hm.prep_tick(Some(&ext));
    assert!(res_ext.acted_seats.contains(&2));
    assert_eq!(hm.manager().borrow().get_player(2).borrow().experience, 4);

    // Snapshot save via fork() and restore via replace_manager().
    let snap = {
        let mgr_rc = hm.manager();
        let mut mgr = mgr_rc.borrow_mut();
        mgr.dev_set_round(5);
        mgr.dev_set_health(1, 77).unwrap();
        mgr.get_player(1).borrow_mut().gold = 123;
        mgr.dev_spawn_unit(
            1,
            UnitType::new("beach_croc"),
            SpawnUnitOpts {
                star_level: 2,
                count: 1,
                dest: SpawnDest::Board { ignore_cap: true },
                auto_combine: false,
                ignore_pool: true,
            },
        )
        .unwrap();
        mgr.dev_set_forced_pairing(Some((1, 2, true))).unwrap();
        mgr.fork()
    };
    assert_eq!(snap.dev_forced_pairing, Some((1, 2, true)));

    // Mutate live match state heavily, then restore snapshot.
    {
        let mgr_rc = hm.manager();
        let mut mgr = mgr_rc.borrow_mut();
        mgr.dev_set_round(12);
        mgr.dev_set_health(1, 10).unwrap();
        mgr.get_player(1).borrow_mut().gold = 0;
        mgr.dev_clear_board(1, false);
        mgr.dev_forced_pairing = None;
    }
    hm.replace_manager(snap);
    assert_eq!(hm.current_tick, 0);
    let mgr = hm.manager();
    let b = mgr.borrow();
    assert_eq!(b.current_round, 5);
    assert_eq!(b.get_player(1).borrow().health, 77);
    assert_eq!(b.get_player(1).borrow().gold, 123);
    assert_eq!(b.get_player(1).borrow().units_on_board.values().flatten().count(), 1);
    assert_eq!(b.dev_forced_pairing, Some((1, 2, true)));
}

#[test]
fn sandbox_abort_combat_preserves_hp_board_and_overlays() {
    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    let mut mgr = PvPGameManager::new(2, Some(gp), Some(55));
    mgr.start_game();
    mgr.phase = PvPGamePhase::PREPARATION;
    let pvp_round = mgr.params.stage1_rounds + 1;
    mgr.dev_set_round(pvp_round); // PvP round

    let sword = mgr.params.basic_item_types()[0];
    mgr.dev_spawn_unit(
        1,
        UnitType::new("beach_croc"),
        SpawnUnitOpts {
            star_level: 2,
            count: 2,
            dest: SpawnDest::Board { ignore_cap: true },
            auto_combine: false,
            ignore_pool: true,
        },
    )
    .unwrap();
    let first_u = mgr
        .get_player(1)
        .borrow()
        .units_on_board
        .values()
        .flatten()
        .next()
        .unwrap()
        .clone();
    mgr.dev_grant_item(1, sword, Some(&first_u)).unwrap();
    mgr.dev_set_hex_overlay(1, (0, 0), "spotlight_hex").unwrap();

    mgr.dev_spawn_unit(
        2,
        UnitType::new("gem_guardian"),
        SpawnUnitOpts {
            star_level: 3,
            count: 1,
            dest: SpawnDest::Board { ignore_cap: true },
            auto_combine: false,
            ignore_pool: true,
        },
    )
    .unwrap();

    let p1_hp = mgr.get_player(1).borrow().health;
    let p2_hp = mgr.get_player(2).borrow().health;
    let p1_units = mgr.get_player(1).borrow().units_on_board.values().flatten().count();

    mgr.begin_combat_phase();
    assert_eq!(mgr.phase, PvPGamePhase::COMBAT);
    mgr.step_all_combats();
    assert!(mgr.dev_abort_combat());
    assert_eq!(mgr.phase, PvPGamePhase::PREPARATION);
    assert_eq!(mgr.current_round, pvp_round);
    assert_eq!(mgr.get_player(1).borrow().health, p1_hp);
    assert_eq!(mgr.get_player(2).borrow().health, p2_hp);
    assert_eq!(
        mgr.get_player(1).borrow().units_on_board.values().flatten().count(),
        p1_units,
        "abort must preserve all board units including ones placed past board cap"
    );
    assert_eq!(
        mgr.get_board(1).borrow().cells.values().filter(|c| c.unit.is_some()).count(),
        p1_units,
        "board cells must be restored after abort"
    );
    assert_eq!(first_u.borrow().equipped_items.len(), 1);
    assert_eq!(
        mgr.get_player(1).borrow().hex_overlays.get(&(0, 0)).map(String::as_str),
        Some("spotlight_hex")
    );
    assert!(mgr.current_pairings().is_empty());
    assert!(!mgr.dev_abort_combat(), "abort returns false when not in combat");
}

#[test]
fn sandbox_forced_pairing_pvp_and_ghost_consumed() {
    let gp = Rc::new(GameParams::default());
    let mut mgr = PvPGameManager::new(3, Some(gp), Some(17));
    mgr.start_game();
    mgr.phase = PvPGamePhase::PREPARATION;
    let pvp_round = mgr.params.stage1_rounds + 1;
    mgr.dev_set_round(pvp_round); // Ensure non-PvE round

    // Force PvP between P2 and P3; leftover P1 gets a ghost match.
    mgr.dev_set_forced_pairing(Some((2, 3, false))).unwrap();
    mgr.begin_combat_phase();
    assert!(mgr.dev_forced_pairing.is_none(), "forced pairing must be consumed");
    let first = &mgr.current_pairings()[0];
    assert_eq!(first.player1_id, 2);
    assert_eq!(first.player2_id, 3);
    assert!(!first.is_ghost_match);
    assert_eq!(mgr.current_pairings().len(), 2);
    assert!(mgr.current_pairings()[1].is_ghost_match);

    // Abort and test forced Ghost pairing.
    assert!(mgr.dev_abort_combat());
    mgr.dev_set_forced_pairing(Some((1, 3, true))).unwrap();
    mgr.begin_combat_phase();
    let g = &mgr.current_pairings()[0];
    assert_eq!(g.player1_id, 1);
    assert_eq!(g.player2_id, 3);
    assert!(g.is_ghost_match);
    assert!(mgr.dev_forced_pairing.is_none());

    // Self-pairing is rejected.
    assert!(mgr.dev_set_forced_pairing(Some((1, 1, false))).is_err());
}

#[test]
fn sandbox_unit_editor_clone_delete_star_and_bonus_trait() {
    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    let mut mgr = PvPGameManager::new(2, Some(gp), Some(21));
    mgr.start_game();
    mgr.phase = PvPGamePhase::PREPARATION;

    let ut = UnitType::new("beach_croc");
    mgr.dev_spawn_unit(
        1,
        ut,
        SpawnUnitOpts {
            star_level: 1,
            count: 1,
            dest: SpawnDest::Board { ignore_cap: true },
            auto_combine: false,
            ignore_pool: true,
        },
    )
    .unwrap();
    let u = mgr
        .get_player(1)
        .borrow()
        .units_on_board
        .values()
        .flatten()
        .next()
        .unwrap()
        .clone();
    let sword = mgr.params.basic_item_types()[0];
    mgr.dev_grant_item(1, sword, Some(&u)).unwrap();

    // Star editor.
    assert_eq!(mgr.dev_set_unit_star(1, &u, 3).unwrap(), 3);
    assert_eq!(u.borrow().level, 3);

    // Bonus trait toggle.
    let tt: TraitType = *mgr.params.trait_definitions.keys().next().unwrap();
    assert!(mgr.dev_toggle_bonus_trait(1, &u, tt).unwrap());
    assert!(u.borrow().bonus_traits.contains(&tt));
    assert!(!mgr.dev_toggle_bonus_trait(1, &u, tt).unwrap());
    assert!(!u.borrow().bonus_traits.contains(&tt));
    assert!(mgr.dev_toggle_bonus_trait(1, &u, tt).unwrap());

    // Clone to bench copies star, bonus traits, and creates fresh item Rc.
    let cloned = mgr.dev_clone_unit(1, &u, SpawnDest::Bench).unwrap();
    assert_eq!(cloned.borrow().unit_type, ut);
    assert_eq!(cloned.borrow().level, 3);
    assert!(cloned.borrow().bonus_traits.contains(&tt));
    assert_eq!(cloned.borrow().equipped_items.len(), 1);
    assert!(!Rc::ptr_eq(&cloned.borrow().equipped_items[0], &u.borrow().equipped_items[0]));

    // Delete original returns its equipped item to inventory.
    let inv_before = mgr.get_player(1).borrow().item_inventory.len();
    assert!(mgr.dev_delete_unit(1, &u, false).unwrap());
    assert_eq!(mgr.get_player(1).borrow().item_inventory.len(), inv_before + 1);
    assert!(mgr.get_player(1).borrow().units_on_board.values().flatten().next().is_none());
}

#[test]
fn sandbox_combat_unit_hp_mana_cleanse_and_kill() {
    let gp = Rc::new(GameParams::default());
    let mut mgr = PvPGameManager::new(2, Some(gp), Some(33));
    mgr.start_game();
    mgr.phase = PvPGamePhase::PREPARATION;
    let pvp_round = mgr.params.stage1_rounds + 1;
    mgr.dev_set_round(pvp_round);

    let ut = mgr.params.unit_types()[0];
    for pid in [1, 2] {
        mgr.dev_spawn_unit(
            pid,
            ut,
            SpawnUnitOpts {
                star_level: 1,
                count: 1,
                dest: SpawnDest::Board { ignore_cap: true },
                auto_combine: false,
                ignore_pool: true,
            },
        )
        .unwrap();
    }
    mgr.begin_combat_phase();
    let host = mgr.current_pairings()[0].player1_id;
    let unit = mgr
        .get_combat_engine(host)
        .unwrap()
        .board()
        .borrow()
        .cells
        .values()
        .find_map(|c| c.unit.clone())
        .unwrap();

    // HP %.
    let max_hp = unit.borrow().get_max_health();
    let hp_25 = mgr.dev_set_combat_unit_hp_pct(host, &unit, 0.25).unwrap();
    assert!((hp_25 - (max_hp * 0.25).max(1.0)).abs() < 1e-6);

    // Mana fill / zero.
    let max_mana = unit.borrow().get_max_mana();
    assert_eq!(mgr.dev_set_combat_unit_mana(host, &unit, true).unwrap(), max_mana);
    assert_eq!(mgr.dev_set_combat_unit_mana(host, &unit, false).unwrap(), 0.0);

    // Cleanse removes debuffs and restores full HP.
    unit.borrow_mut().active_status_effects.push(StatusEffect::create_stun("test_stun", 0, Team::TEAM_2, 10));
    let cleared = mgr.dev_heal_and_cleanse_combat_unit(host, &unit).unwrap();
    assert_eq!(cleared, 1);
    assert!((unit.borrow().current_health - max_hp).abs() < 1e-6);
    assert!(unit.borrow().active_status_effects.is_empty());

    // Kill sets HP 0, removes from board, logs UNIT_DIED.
    mgr.dev_kill_combat_unit(host, &unit).unwrap();
    assert!(!unit.borrow().is_alive());
    let eng = mgr.get_combat_engine(host).unwrap();
    assert!(eng
        .combat_log
        .borrow()
        .iter()
        .any(|e| e.event_type == CombatEventType::UNIT_DIED));
    assert!(!eng
        .board()
        .borrow()
        .cells
        .values()
        .any(|c| c.unit.as_ref().map(|u| Rc::ptr_eq(u, &unit)).unwrap_or(false)));
}

#[test]
fn sandbox_state_inspector_helpers() {
    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    let mut mgr = PvPGameManager::new(2, Some(gp), Some(44));
    mgr.start_game();
    mgr.phase = PvPGamePhase::PREPARATION;

    // trait_counters.
    mgr.dev_set_trait_counter(1, "bling", 42.5).unwrap();
    assert_eq!(mgr.get_player(1).borrow().trait_counters.get("bling"), Some(&42.5));
    assert!(mgr.dev_remove_trait_counter(1, "bling").unwrap());
    assert!(!mgr.get_player(1).borrow().trait_counters.contains_key("bling"));

    // flags.
    mgr.dev_set_flag(1, "record_side_b", true).unwrap();
    assert!(mgr.get_player(1).borrow().flags.contains("record_side_b"));
    mgr.dev_set_flag(1, "record_side_b", false).unwrap();
    assert!(!mgr.get_player(1).borrow().flags.contains("record_side_b"));

    // unlocked_units & live enforce_unit_unlocks toggle.
    mgr.dev_set_enforce_unit_unlocks(true);
    assert!(mgr.params.enforce_unit_unlocks);
    assert!(mgr.get_player(1).borrow().params.enforce_unit_unlocks);
    let unlocked_n = mgr.dev_unlock_all_units(1).unwrap();
    assert_eq!(mgr.get_player(1).borrow().unlocked_units.len(), unlocked_n);
    mgr.dev_lock_all_units(1).unwrap();
    assert!(mgr.get_player(1).borrow().unlocked_units.is_empty());
    mgr.dev_set_enforce_unit_unlocks(false);
    assert!(!mgr.params.enforce_unit_unlocks);
    assert!(!mgr.get_player(1).borrow().params.enforce_unit_unlocks);

    // hex_overlays.
    mgr.dev_set_hex_overlay(1, (2, 1), "spotlight_hex").unwrap();
    assert_eq!(
        mgr.get_player(1).borrow().hex_overlays.get(&(2, 1)).map(String::as_str),
        Some("spotlight_hex")
    );
    assert!(mgr.dev_set_hex_overlay(1, (99, 99), "bad").is_err());
    assert!(mgr.dev_remove_hex_overlay(1, (2, 1)).unwrap());
    assert!(mgr.get_player(1).borrow().hex_overlays.is_empty());

    // dev_reconcile_all runs cleanly.
    mgr.dev_reconcile_all();
}
