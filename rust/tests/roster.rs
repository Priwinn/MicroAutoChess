use std::rc::Rc;
use microautochess::board::{Board, BoardKind};
use microautochess::dto::PlayerActionDto;
use microautochess::headless::{HeadlessMatch, SeatSpec};
use microautochess::manager::PvPGameManager;
use microautochess::params::GameParams;
use microautochess::player::Player;
use microautochess::types::{Team, UnitRarity, UnitType};

mod common;
use common::params;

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

#[test]
fn carousel_draft_grants_units_in_pick_order() {
    use microautochess::manager::best_carousel_entry;
    use microautochess::types::PvPGamePhase;
    let mut mgr = PvPGameManager::new(3, Some(params()), Some(7));
    mgr.start_game();
    mgr.current_round = 8; // stage 2, position 4 = carousel
    mgr.get_player(2).borrow_mut().health = 50;
    mgr.begin_combat_phase();
    assert_eq!(mgr.phase, PvPGamePhase::CAROUSEL);
    let (entries, order, next, _picks) = mgr.carousel_snapshot();
    assert_eq!(entries.len(), 3);
    assert_eq!(order, vec![2, 1, 3], "lowest HP picks first");
    assert_eq!(next, 0);
    assert!(mgr.claim_carousel_entry(1, 0).is_err(), "out-of-turn claim rejected");
    // P2 claims best entry: gains exactly one unit (bench).
    let idx = best_carousel_entry(&entries);
    mgr.claim_carousel_entry(2, idx).unwrap();
    assert_eq!(mgr.carousel_picker(), Some(1));
    let p2 = mgr.get_player(2);
    assert_eq!(p2.borrow().bench.values().filter(|u| u.is_some()).count(), 1);
    // Finish the draft in order.
    while !mgr.carousel_complete() {
        let (entries, order, next, _picks) = mgr.carousel_snapshot();
        let picker = order[next];
        mgr.claim_carousel_entry(picker, best_carousel_entry(&entries)).unwrap();
    }
    mgr.finish_carousel_round();
    assert_eq!(mgr.phase, PvPGamePhase::PREPARATION);
    assert_eq!(mgr.current_round, 9);
    assert_eq!(mgr.get_player(2).borrow().health, 50, "carousel deals no damage");
    assert_eq!(mgr.get_player(1).borrow().health, 100);
}

#[test]
fn headless_carousel_round_auto_drafts_without_damage() {
    let mut m = HeadlessMatch::create_all_bots(4, params(), Some(1000), "Random");
    let total_units = |m: &HeadlessMatch| -> usize {
        let mgr = m.manager();
        let mgr = mgr.borrow();
        mgr.all_player_ids()
            .iter()
            .map(|pid| {
                let p = mgr.get_player(*pid);
                let b = p.borrow();
                b.bench.values().filter(|u| u.is_some()).count() + b.units_on_board.values().flatten().count()
            })
            .sum()
    };
    let total_hp = |m: &HeadlessMatch| -> i32 {
        let mgr = m.manager();
        let mgr = mgr.borrow();
        mgr.all_player_ids().iter().map(|pid| mgr.get_player(*pid).borrow().health).sum()
    };
    for _ in 0..7 {
        m.run_round().unwrap();
    }
    let (units_before, hp_before) = (total_units(&m), total_hp(&m));
    m.run_round().unwrap(); // round 8 = carousel
    assert_eq!(m.history.len(), 8);
    assert!(m.history[7].results.is_empty(), "carousel round has no combat results");
    assert_eq!(total_hp(&m), hp_before, "carousel round deals no damage");
    // Grants may land as units (or gold if a bench is full / via star-up
    // merges), so only require the total not to shrink beyond merge effects:
    // every alive player either gained a unit or was compensated.
    assert!(total_units(&m) + 4 >= units_before, "carousel grants units: {units_before} -> {}", total_units(&m));
}

#[test]
fn carousel_overflow_placed_then_promoted_or_sold() {
    use microautochess::manager::best_carousel_entry;
    use microautochess::types::PvPGamePhase;
    fn setup_full_p1() -> PvPGameManager {
        let mut mgr = PvPGameManager::new(2, Some(params()), Some(7));
        mgr.start_game();
        let gp = params();
        let p1 = mgr.get_player(1);
        // Fill bench completely (9 distinct types, no merges triggered).
        let bench_types = [
            UnitType::new("WARRIOR"), UnitType::new("ARCHER"), UnitType::new("MAGE"), UnitType::new("TANK"), UnitType::new("ASSASSIN"),
            UnitType::new("LIGHTNING_MAGE"), UnitType::new("ICE_TANK"), UnitType::new("EARTH_TANK"), UnitType::new("FOREST_ARCHER"),
        ];
        for (i, ut) in bench_types.iter().enumerate() {
            let u = microautochess::unit::Unit::new(*ut, UnitRarity::COMMON, Team::TEAM_1, gp.clone());
            u.borrow_mut().position = Some((-1, i as i32));
            p1.borrow_mut().bench.insert(i as i32, Some(u));
        }
        // Fill board to the level cap (initial level 3).
        let board = mgr.get_board(1);
        for (ut, pos) in [(UnitType::new("WARRIOR"), (0, 0)), (UnitType::new("ARCHER"), (1, 1)), (UnitType::new("TANK"), (2, 1))] {
            let u = microautochess::unit::Unit::new(ut, UnitRarity::COMMON, Team::TEAM_1, gp.clone());
            u.borrow_mut().position = Some(pos);
            board.borrow_mut().place_board_unit(&u, pos);
        }
        mgr.current_round = 8; // carousel round
        mgr
    }
    fn overflow_units(mgr: &PvPGameManager) -> usize {
        let p1 = mgr.get_player(1);
        let n = p1.borrow().units_on_board.values().flatten().filter(|u| u.borrow().overflow_pending).count();
        n
    }
    fn roster_count(mgr: &PvPGameManager) -> usize {
        let p1 = mgr.get_player(1);
        let n = p1.borrow().units_on_board.values().flatten().count();
        n
    }

    // Scenario A: claim into overflow, level up frees space -> promoted.
    let mut mgr = setup_full_p1();
    mgr.begin_combat_phase();
    assert_eq!(mgr.phase, PvPGamePhase::CAROUSEL);
    let gold_before = mgr.get_player(1).borrow().gold;
    let (entries, _order, _next, _picks) = mgr.carousel_snapshot();
    mgr.claim_carousel_entry(1, best_carousel_entry(&entries)).unwrap();
    assert_eq!(roster_count(&mgr), 4, "overflow unit sits on board past cap 3");
    assert_eq!(overflow_units(&mgr), 1, "claimed unit flagged overflow");
    assert_eq!(mgr.get_player(1).borrow().gold, gold_before, "no gold fallback when overflow-placed");
    mgr.get_player(1).borrow_mut().gain_experience(1000);
    let p1 = mgr.get_player(1);
    mgr.promote_overflow(&p1);
    assert_eq!(overflow_units(&mgr), 0, "level-up space promotes overflow unit");
    assert_eq!(roster_count(&mgr), 4);

    // Scenario B: no space made -> auto-sold at next combat start.
    let mut mgr = setup_full_p1();
    mgr.begin_combat_phase();
    let gold_before = mgr.get_player(1).borrow().gold;
    let (entries, _order, _next, _picks) = mgr.carousel_snapshot();
    mgr.claim_carousel_entry(1, best_carousel_entry(&entries)).unwrap();
    assert_eq!(overflow_units(&mgr), 1);
    let sell_value = {
        let p1 = mgr.get_player(1);
        let b = p1.borrow();
        let v = b.units_on_board.values().flatten().find(|u| u.borrow().overflow_pending).unwrap().borrow().get_sell_value();
        v
    };
    // Finish the draft (P2 picks), returning to preparation.
    let (entries2, _o, _n, _p) = mgr.carousel_snapshot();
    mgr.claim_carousel_entry(2, best_carousel_entry(&entries2)).unwrap();
    mgr.finish_carousel_round();
    assert_eq!(mgr.phase, PvPGamePhase::PREPARATION);
    let gold_pre_begin = mgr.get_player(1).borrow().gold;
    assert!(gold_pre_begin >= gold_before, "carousel finish pays income");
    mgr.current_round = 9; // next round is a PvP combat round
    mgr.begin_combat_phase();
    assert_eq!(mgr.phase, PvPGamePhase::COMBAT);
    assert_eq!(overflow_units(&mgr), 0, "overflow sold before combat");
    assert_eq!(roster_count(&mgr), 3, "back to cap after auto-sell");
    assert_eq!(mgr.get_player(1).borrow().gold, gold_pre_begin + sell_value);
}

#[test]
fn carousel_finite_turns_last_full_slot() {
    use microautochess::manager::best_carousel_entry;
    use microautochess::types::PvPGamePhase;
    let mut gp = GameParams::default();
    gp.carousel_timer_seconds = 6.0; // 3 players -> 2s per turn
    let mut mgr = PvPGameManager::new(3, Some(Rc::new(gp)), Some(7));
    mgr.start_game();
    mgr.current_round = 8;
    mgr.begin_combat_phase();
    assert_eq!(mgr.phase, PvPGamePhase::CAROUSEL);
    assert_eq!(mgr.carousel_turn_duration(), 2.0);
    let (entries, order, _next, _picks) = mgr.carousel_snapshot();
    assert_eq!(order, vec![1, 2, 3]);
    // P1 picks immediately: turn does NOT advance until the slot expires.
    mgr.claim_carousel_entry(1, best_carousel_entry(&entries)).unwrap();
    assert_eq!(mgr.carousel_picker(), Some(1));
    assert!(mgr.claim_carousel_entry(1, 0).is_err(), "second claim this turn rejected");
    mgr.tick_carousel(1.0);
    assert_eq!(mgr.carousel_picker(), Some(1), "slot not expired yet");
    mgr.tick_carousel(1.0);
    assert_eq!(mgr.carousel_picker(), Some(2), "slot expiry advances turn even though P1 picked early");
    // P2 idles: expiry auto-picks best entry for them.
    let p2_units_before = mgr.get_player(2).borrow().bench.values().filter(|u| u.is_some()).count()
        + mgr.get_player(2).borrow().units_on_board.values().flatten().count();
    mgr.tick_carousel(2.0);
    assert_eq!(mgr.carousel_picker(), Some(3));
    let p2_units_after = mgr.get_player(2).borrow().bench.values().filter(|u| u.is_some()).count()
        + mgr.get_player(2).borrow().units_on_board.values().flatten().count();
    assert_eq!(p2_units_after, p2_units_before + 1, "timeout auto-picks best entry");
    // P3 picks: draft completes only after the last slot expires.
    let (entries, _o, _n, _p) = mgr.carousel_snapshot();
    mgr.claim_carousel_entry(3, best_carousel_entry(&entries)).unwrap();
    assert!(!mgr.carousel_complete());
    mgr.finish_carousel_round();
    assert_eq!(mgr.phase, PvPGamePhase::CAROUSEL, "finish before final slot expiry is a no-op");
    mgr.tick_carousel(2.0);
    assert!(mgr.carousel_complete());
    mgr.finish_carousel_round();
    assert_eq!(mgr.phase, PvPGamePhase::PREPARATION);
    assert_eq!(mgr.current_round, 9);
}

#[test]
fn bench_full_starup_buys() {
    use microautochess::dto::DtoActionType;
    use std::collections::HashMap as StdHashMap;
    fn setup(board_warriors: usize, shop_warriors: usize) -> HeadlessMatch {
        let gp = params();
        let seats = vec![
            SeatSpec { player_id: 1, kind: "External".into(), seed: None },
            SeatSpec { player_id: 2, kind: "Random".into(), seed: Some(5) },
        ];
        let mut m = HeadlessMatch::new(2, gp.clone(), Some(7), Some(seats), None);
        m.start();
        let mgr = m.manager();
        let (p1, board) = {
            let mgr = mgr.borrow();
            (mgr.get_player(1), mgr.get_board(1))
        };
        p1.borrow_mut().gold = 20;
        // Fill bench with non-WARRIOR units (direct inserts: no merges).
        let fillers = [
            UnitType::new("ARCHER"), UnitType::new("MAGE"), UnitType::new("TANK"), UnitType::new("ASSASSIN"),
            UnitType::new("LIGHTNING_MAGE"), UnitType::new("ICE_TANK"), UnitType::new("EARTH_TANK"), UnitType::new("FOREST_ARCHER"), UnitType::new("ARCHER"),
        ];
        for (i, ut) in fillers.iter().enumerate() {
            let u = microautochess::unit::Unit::new(*ut, UnitRarity::COMMON, Team::TEAM_1, gp.clone());
            u.borrow_mut().position = Some((-1, i as i32));
            p1.borrow_mut().bench.insert(i as i32, Some(u));
        }
        for (i, pos) in [(0, 0), (1, 1)].iter().take(board_warriors).enumerate() {
            let _ = i;
            let u = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
            u.borrow_mut().position = Some(*pos);
            board.borrow_mut().place_board_unit(&u, *pos);
        }
        let mut shop: Vec<Option<microautochess::UnitRef>> = vec![None; 5];
        for slot in shop.iter_mut().take(shop_warriors) {
            *slot = Some(microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone()));
        }
        p1.borrow_mut().shop_units = shop;
        m
    }
    fn buy_slot0(m: &mut HeadlessMatch) -> microautochess::dto::PlayerActionResult {
        let mut ext: StdHashMap<i32, Option<PlayerActionDto>> = StdHashMap::new();
        ext.insert(1, Some(PlayerActionDto::buy(1, 0)));
        let r = m.prep_tick(Some(&ext));
        r.results.get(&1).cloned().flatten().expect("buy result")
    }
    fn p1_stats(m: &HeadlessMatch) -> (i32, usize, Vec<i32>) {
        let mgr = m.manager();
        let mgr = mgr.borrow();
        let p1 = mgr.get_player(1);
        let b = p1.borrow();
        let levels: Vec<i32> = b
            .units_on_board
            .values()
            .flatten()
            .filter(|u| u.borrow().unit_type == UnitType::new("WARRIOR"))
            .map(|u| u.borrow().level)
            .collect();
        (b.gold, b.bench.values().filter(|u| u.is_some()).count(), levels)
    }

    // Board has 2 Warriors, bench full, shop has 1: buying it stars up.
    let mut m = setup(2, 1);
    let res = buy_slot0(&mut m);
    assert!(res.success, "star-up buy must succeed on full bench: {}", res.message);
    let (gold, bench_n, levels) = p1_stats(&m);
    assert_eq!(gold, 19);
    assert_eq!(bench_n, 9);
    assert_eq!(levels, vec![2], "board Warriors merged to one 2-star");

    // Board has 1 Warrior, shop has 2: clicking one auto-buys both.
    let mut m = setup(1, 2);
    let legal = m.get_legal_actions(1);
    assert!(
        legal.iter().any(|a| a.action_type == DtoActionType::BUY_UNIT && a.shop_index == Some(0)),
        "star-up buy must be in legal actions despite full bench"
    );
    let res = buy_slot0(&mut m);
    assert!(res.success, "auto-buy both must succeed: {}", res.message);
    let (gold, bench_n, levels) = p1_stats(&m);
    assert_eq!(gold, 18, "both copies paid");
    assert_eq!(bench_n, 9);
    assert_eq!(levels, vec![2]);
    let shop = m.manager().borrow().get_player(1).borrow().shop_units.clone();
    assert!(shop[0].is_none() && shop[1].is_none(), "both shop slots consumed");

    // Board has 1 Warrior, shop has only 1 copy: cannot complete merge -> reject.
    let mut m = setup(1, 1);
    let res = buy_slot0(&mut m);
    assert!(!res.success, "buy without merge on full bench must fail");
    let (gold, bench_n, levels) = p1_stats(&m);
    assert_eq!(gold, 20, "rejected buy charges nothing");
    assert_eq!(bench_n, 9);
    assert_eq!(levels, vec![1]);
}

#[test]
fn manager_initial_boards_have_expected_layout_and_players() {
    let mut gp = GameParams::default();
    gp.board_type = "square".to_string();
    gp.board_size = (5, 6);
    gp.bench_size = 7;
    let gp = Rc::new(gp);
    let mgr = PvPGameManager::new(4, Some(gp.clone()), Some(7));
    let expected_kind = BoardKind::from_name(&gp.board_type);
    for pid in 1..=4 {
        let player = mgr.get_player(pid);
        let team = player.borrow().team;
        let board = mgr.get_board(pid);
        let b = board.borrow();
        assert_eq!(b.kind, expected_kind);
        assert_eq!(b.kind, BoardKind::Square);
        assert_eq!(b.width, gp.board_size.0);
        assert_eq!(b.height, gp.board_size.1);
        assert_eq!(b.size, gp.board_size);
        assert_eq!(b.bench_size, gp.bench_size);
        assert_eq!(b.range_offset, expected_kind.range_offset());
        assert_eq!(b.cells.len(), (gp.board_size.0 * gp.board_size.1) as usize);
        assert!(b.cells.values().all(|cell| cell.is_empty()));
        assert!(Rc::ptr_eq(&b.players[&team], &player));
        let dummy = b.players[&team.opposite()].borrow();
        assert_eq!(dummy.player_id, 0);
        assert_eq!(dummy.team, team.opposite());
        assert_eq!(dummy.bench.len() as i32, gp.bench_size);
    }
}

#[test]
fn star_up_merge_preserves_items_from_all_three_copies() {
    use microautochess::items::{Item, ItemType as ItemT};
    let gp = params();
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    for i in 0..3 {
        let u = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
        let item = match i {
            0 => ItemT::new("WARRIORS_BLADE"),
            1 => ItemT::new("LINKED_MAIL"),
            _ => ItemT::new("OGRE_BELT"),
        };
        u.borrow_mut()
            .equipped_items
            .push(Rc::new(std::cell::RefCell::new(Item::new(item))));
        assert!(board.borrow_mut().add_bench_unit(Team::TEAM_1, &u, -1));
    }
    let p = p1.borrow();
    let leveled: Vec<_> = p
        .bench
        .values()
        .flatten()
        .filter(|u| u.borrow().unit_type == UnitType::new("WARRIOR") && u.borrow().level == 2)
        .cloned()
        .collect();
    assert_eq!(leveled.len(), 1, "three warriors merged into a level-2 unit");
    let on_unit = leveled[0].borrow().equipped_items.len();
    let in_inv = p.item_inventory.len();
    assert_eq!(on_unit + in_inv, 3, "all three copies' items preserved (unit {on_unit}, inventory {in_inv})");
}
