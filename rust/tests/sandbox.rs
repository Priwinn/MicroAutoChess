//! Integration tests for Phase S1 Sandbox / developer helpers (`microautochess::sandbox`).

use std::rc::Rc;

use microautochess::items::ItemType;
use microautochess::manager::PvPGameManager;
use microautochess::params::GameParams;
use microautochess::sandbox::{SpawnDest, SpawnUnitOpts};
use microautochess::types::{PvPGamePhase, UnitType};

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
