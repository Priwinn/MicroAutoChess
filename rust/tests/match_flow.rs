use std::rc::Rc;
use microautochess::dto::{DtoActionType, PlayerActionDto, PlayerActionType};
use microautochess::headless::{HeadlessMatch, SeatSpec};
use microautochess::manager::PvPGameManager;
use microautochess::types::{UnitRarity, UnitType};

mod common;
use common::params;

#[test]
fn bot_match_builds_win_or_loss_streaks() {
    let mut m = HeadlessMatch::create_all_bots(4, params(), Some(1000), "Random");
    let mut saw_streak = false;
    for _ in 0..12 {
        m.run_round().unwrap();
        let mgr = m.manager();
        let mgr = mgr.borrow();
        if mgr.phase == microautochess::types::PvPGamePhase::GAME_OVER {
            break;
        }
        for pid in mgr.all_player_ids() {
            let p = mgr.get_player(pid);
            let b = p.borrow();
            if b.win_streak >= 2 || b.loss_streak >= 2 {
                saw_streak = true;
            }
        }
    }
    assert!(saw_streak, "some player should reach a 2+ streak within 12 rounds");
}

#[test]
fn hp_deltas_match_combat_results_including_ghost() {
    // 3 bots => a ghost pairing every round. For every player, HP delta must
    // equal minus damage_to_loser when they are the (non-ghost-source) loser,
    // and 0 otherwise — in particular the ghost source takes no damage when
    // its copy loses, and the fighter does when it loses to the ghost.
    let mut m = HeadlessMatch::create_all_bots(3, params(), Some(1000), "Random");
    let mut saw_ghost = false;
    for _round in 0..30 {
        let mgr = m.manager();
        let hp_before: std::collections::HashMap<i32, i32> = mgr
            .borrow()
            .all_player_ids()
            .iter()
            .map(|id| (*id, mgr.borrow().get_player(*id).borrow().health))
            .collect();
        m.run_round().unwrap();
        let mgr = m.manager();
        let mgr = mgr.borrow();
        let mut expected: std::collections::HashMap<i32, i32> = std::collections::HashMap::new();
        for r in mgr.last_round_results() {
            if r.is_ghost_match {
                saw_ghost = true;
            }
            let loser = match r.winner {
                1 => r.player2_id,
                2 => r.player1_id,
                _ => -1,
            };
            if loser > 0 && !(r.is_ghost_match && loser == r.player2_id) {
                *expected.entry(loser).or_insert(0) += r.damage_to_loser;
            }
        }
        for (pid, before) in &hp_before {
            let after = mgr.get_player(*pid).borrow().health;
            let want = (*before - expected.get(pid).copied().unwrap_or(0)).max(0);
            assert_eq!(after, want, "player {pid} hp {before} -> {after}, expected {want}");
        }
        if mgr.phase == microautochess::types::PvPGamePhase::GAME_OVER {
            break;
        }
    }
    assert!(saw_ghost, "3-player match must produce ghost pairings");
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
fn run_to_completion_history_matches_stepwise_run_round() {
    let gp = params();
    let mut completion = HeadlessMatch::create_all_bots(4, gp.clone(), Some(1000), "Random");
    let standings_completion = completion.run_to_completion(gp.max_rounds).unwrap();

    let mut stepwise = HeadlessMatch::create_all_bots(4, gp.clone(), Some(1000), "Random");
    stepwise.start();
    let mut returned = Vec::new();
    while stepwise.manager().borrow().phase != microautochess::types::PvPGamePhase::GAME_OVER {
        let res = stepwise.run_round().unwrap();
        returned.push(res.history);
    }
    let standings_stepwise = stepwise.manager().borrow().get_final_standings();
    assert_eq!(standings_completion, standings_stepwise);
    assert!(
        completion.history.iter().any(|h| !h.carousel_picks.is_empty()),
        "full match must cover a carousel round"
    );

    let completion_json = serde_json::to_value(&completion.history).unwrap();
    let stored_json = serde_json::to_value(&stepwise.history).unwrap();
    let returned_json = serde_json::to_value(&returned).unwrap();
    assert_eq!(completion_json, stored_json, "run_to_completion stored history must match stepwise stored history");
    assert_eq!(completion_json, returned_json, "stepwise returned history must match stored history");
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
    let bag_before = m.get_player(1).borrow().component_bag.clone();
    let fork = m.fork();
    let fork_gold_before = fork.get_player(1).borrow().gold;
    assert_eq!(fork_gold_before, gold_before);
    assert_eq!(fork.get_player(1).borrow().component_bag, bag_before);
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
    let first_component = m.params.basic_item_types()[0];
    fork.get_player(1)
        .borrow_mut()
        .component_bag
        .set_count(first_component, 99);
    assert_eq!(m.get_player(1).borrow().component_bag, bag_before);
}

#[test]
fn carousel_round_refills_each_component_without_consuming_bag() {
    use microautochess::types::PvPGamePhase;
    let gp = params();
    let basics = gp.basic_item_types();
    let mut mgr = PvPGameManager::new(3, Some(gp), Some(7));
    mgr.start_game();
    let bag_snapshot = |mgr: &PvPGameManager| -> Vec<(i32, Vec<i32>)> {
        mgr.all_player_ids()
            .into_iter()
            .map(|pid| {
                let p = mgr.get_player(pid);
                let pb = p.borrow();
                (
                    pid,
                    basics.iter().map(|it| pb.component_bag.count(*it)).collect(),
                )
            })
            .collect()
    };
    let before = bag_snapshot(&mgr);
    mgr.current_round = 8; // stage 2, position 4 = carousel
    mgr.begin_combat_phase();
    assert_eq!(mgr.phase, PvPGamePhase::CAROUSEL);
    assert_eq!(bag_snapshot(&mgr), before, "carousel setup must not alter component bags");

    loop {
        let (_entries, order, next, _picks) = mgr.carousel_snapshot();
        if next >= order.len() {
            break;
        }
        let picker = order[next];
        mgr.claim_carousel_entry(picker, 0).unwrap();
    }
    assert_eq!(
        bag_snapshot(&mgr),
        before,
        "carousel claims must not consume the component bag"
    );
    assert!(mgr.carousel_complete());
    mgr.finish_carousel_round();
    assert_eq!(mgr.phase, PvPGamePhase::PREPARATION);
    for (pid, counts_before) in &before {
        let p = mgr.get_player(*pid);
        let pb = p.borrow();
        for (idx, it) in basics.iter().enumerate() {
            assert_eq!(
                pb.component_bag.count(*it),
                counts_before[idx] + 1,
                "player {pid} component {it:?} should gain exactly one copy from carousel"
            );
        }
    }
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
fn observation_exposes_opponent_bench_inventory_traits_and_equip_legals() {
    use microautochess::items::{Item, ItemType as ItemT};
    let gp = params();
    let mut mgr = PvPGameManager::new(2, Some(gp.clone()), Some(7));
    mgr.start_game();

    // P1: bench Warrior holding a Warrior's Blade (+15 attack).
    let p1 = mgr.get_player(1);
    let team1 = p1.borrow().team;
    let warrior = microautochess::unit::Unit::new(UnitType::new("warrior"), UnitRarity::COMMON, team1, gp.clone());
    warrior.borrow_mut().position = Some((-(team1 as i32), 0));
    warrior
        .borrow_mut()
        .equipped_items
        .push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("warriors_blade")))));
    p1.borrow_mut().bench.insert(0, Some(warrior));
    // P1 inventory: a Linked Mail to equip.
    p1.borrow_mut()
        .item_inventory
        .push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("linked_mail")))));

    // P2 (opponent): bench Warrior + a Warrior's Blade in inventory.
    let p2 = mgr.get_player(2);
    let team2 = p2.borrow().team;
    let opp_warrior = microautochess::unit::Unit::new(UnitType::new("warrior"), UnitRarity::COMMON, team2, gp.clone());
    opp_warrior.borrow_mut().position = Some((-(team2 as i32), 0));
    p2.borrow_mut().bench.insert(0, Some(opp_warrior));
    p2.borrow_mut()
        .item_inventory
        .push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("warriors_blade")))));

    let obs = mgr.get_observation_for_player(1);
    assert!(obs.carousel.is_none(), "no carousel state outside carousel phase");

    // Own bench unit: traits exposed.
    let mine = obs.bench[0].clone().expect("P1 bench warrior");
    assert_eq!(mine.traits, vec!["bulwark".to_string(), "quickblade".to_string()]);
    assert_eq!(mine.max_health, 1200.0);
    assert_eq!(mine.items, vec!["warriors_blade".to_string()]);

    // Opponent: bench and inventory exposed.
    let opp = obs.opponents.iter().find(|o| o.player_id == 2).expect("opponent P2");
    let opp_bench = opp.bench[0].clone().expect("P2 bench warrior");
    assert_eq!(opp_bench.unit_type, "warrior");
    assert_eq!(opp_bench.traits, vec!["bulwark".to_string(), "quickblade".to_string()]);
    assert_eq!(opp.item_inventory, vec!["warriors_blade".to_string()]);

    // Legal actions include item usage: equip inventory[0] onto the warrior.
    let legal = mgr.get_legal_actions(1);
    assert!(
        legal.iter().any(|d| d.action_type == DtoActionType::EQUIP_ITEM
            && d.item_index == Some(0)
            && d.from == Some([-(team1 as i32), 0])),
        "EQUIP_ITEM must be a legal action for owned units: {legal:?}"
    );
}

#[test]
fn observation_exposes_carousel_state() {
    use microautochess::manager::best_carousel_entry;
    use microautochess::types::PvPGamePhase;
    let mut mgr = PvPGameManager::new(3, Some(params()), Some(7));
    mgr.start_game();
    assert!(mgr.get_observation_for_player(1).carousel.is_none());
    mgr.current_round = 8; // stage 2, position 4 = carousel
    mgr.get_player(2).borrow_mut().health = 50;
    mgr.begin_combat_phase();
    assert_eq!(mgr.phase, PvPGamePhase::CAROUSEL);

    let obs = mgr.get_observation_for_player(1);
    let car = obs.carousel.clone().expect("carousel state during draft");
    assert_eq!(car.entries.len(), 3, "one entry per alive player");
    assert_eq!(car.order, vec![2, 1, 3], "lowest HP picks first");
    assert_eq!(car.next_index, 0);
    assert_eq!(car.current_picker, Some(2));
    assert!(car.picks.is_empty());
    assert!(car.entries.iter().all(|e| !e.unit_type.is_empty()));

    let (entries, _, _, _) = mgr.carousel_snapshot();
    mgr.claim_carousel_entry(2, best_carousel_entry(&entries)).unwrap();
    let car = mgr.get_observation_for_player(3).carousel.expect("carousel persists for all observers");
    assert_eq!(car.picks.len(), 1);
    assert_eq!(car.picks[0].player_id, 2);
    assert_eq!(car.current_picker, Some(1));
}

#[test]
fn seat_specs_cover_all_players() {
    let seats: Vec<SeatSpec> = (1..=4)
        .map(|id| SeatSpec { player_id: id, kind: "Random".into(), seed: Some(id) })
        .collect();
    let m = HeadlessMatch::new(4, params(), Some(1), Some(seats), None);
    assert_eq!(m.seat_specs.len(), 4);
}

#[test]
fn standard_field_eight_ai_players_cycle_baselines_and_complete() {
    let gp = params();
    let mut m = HeadlessMatch::create_standard_field(8, gp.clone(), Some(1234));
    let kinds: Vec<&str> = m.seat_specs.iter().map(|s| s.kind.as_str()).collect();
    assert_eq!(
        kinds,
        vec![
            "Random", "Focused", "OneTrick", "TwoTrick",
            "Random", "Focused", "OneTrick", "TwoTrick",
        ]
    );
    let standings = m.run_to_completion(gp.max_rounds).expect("8-player baseline match completes");
    assert_eq!(standings.len(), 8, "all eight players ranked");
}

#[test]
fn spread_twotrick_pairs_use_all_types_minimizing_repeats() {
    use microautochess::headless::spread_two_trick_pairs;
    use std::collections::HashMap;

    let gp = params();
    let types = gp.shoppable_unit_types();
    assert_eq!(types.len(), 9, "default baseline has 9 shoppable unit types");
    let pairs = spread_two_trick_pairs(8, &types);
    assert_eq!(pairs.len(), 8);
    let mut counts: HashMap<UnitType, usize> = HashMap::new();
    for (a, b) in &pairs {
        assert_ne!(a, b, "every TwoTrick seat must have two distinct unit types");
        *counts.entry(*a).or_insert(0) += 1;
        *counts.entry(*b).or_insert(0) += 1;
    }
    assert_eq!(counts.len(), types.len(), "all shoppable unit types must be used");
    let mut usage: Vec<usize> = counts.values().copied().collect();
    usage.sort();
    assert_eq!(
        usage,
        vec![1, 1, 2, 2, 2, 2, 2, 2, 2],
        "16 picks over 9 types must be spread 2,2,2,2,2,2,2,1,1"
    );
}

#[test]
fn spread_twotrick_eight_player_field_completes() {
    let gp = params();
    let mut m = HeadlessMatch::create_spread_twotrick_field(8, gp.clone(), Some(4321));
    assert_eq!(m.seat_specs.len(), 8);
    assert!(m.seat_specs.iter().all(|s| s.kind == "TwoTrick"));
    let standings = m
        .run_to_completion(gp.max_rounds)
        .expect("8-player spread TwoTrick match completes");
    assert_eq!(standings.len(), 8);
}

#[test]
fn baseline_bot_carousel_picks_follow_their_strategies() {
    use microautochess::agents::{
        AIPlayerTrait, FocusedAIPlayer, OneTrickAIPlayer, RandomAIPlayer, TwoTrickAIPlayer,
    };
    use microautochess::items::ItemType;
    use microautochess::manager::CarouselEntry;

    let entry = |unit: &str, rarity: UnitRarity, item: &str| CarouselEntry {
        unit_type: UnitType::new(unit),
        rarity,
        item: Some(ItemType::new(item)),
    };
    let entries = vec![
        entry("warrior", UnitRarity::COMMON, "warriors_blade"),       // score 11
        entry("mage", UnitRarity::UNCOMMON, "huntsman_bow"),      // score 21
        entry("tank", UnitRarity::RARE, "linked_mail"),           // score 31
        entry("assassin", UnitRarity::COMMON, "limitless_edge"),  // score 13 (combined)
    ];

    let mut focused = FocusedAIPlayer::new(
        1,
        vec![UnitType::new("warrior"), UnitType::new("mage")],
        Some(1),
    );
    assert_eq!(
        focused.pick_carousel_entry(&entries),
        Some(1),
        "Focused prefers the highest-scoring target-type entry"
    );
    let mut focused_all = FocusedAIPlayer::new(1, Vec::new(), Some(1));
    assert_eq!(
        focused_all.pick_carousel_entry(&entries),
        Some(2),
        "Focused with empty target set takes the best overall entry"
    );
    let mut focused_fallback =
        FocusedAIPlayer::new(1, vec![UnitType::new("archer")], Some(1));
    assert_eq!(
        focused_fallback.pick_carousel_entry(&entries),
        Some(2),
        "Focused falls back to best overall when no target type is present"
    );

    let mut one = OneTrickAIPlayer::new(1, Some(UnitType::new("mage")), Some(1));
    assert_eq!(one.pick_carousel_entry(&entries), Some(1));
    let mut one_fallback = OneTrickAIPlayer::new(1, Some(UnitType::new("archer")), Some(1));
    assert_eq!(one_fallback.pick_carousel_entry(&entries), Some(2));

    let mut two = TwoTrickAIPlayer::new(
        1,
        Some(UnitType::new("mage")),
        Some(UnitType::new("assassin")),
        Some(1),
    );
    assert_eq!(
        two.pick_carousel_entry(&entries),
        Some(1),
        "TwoTrick picks the best-scoring matching type"
    );
    let mut two_fallback = TwoTrickAIPlayer::new(
        1,
        Some(UnitType::new("archer")),
        Some(UnitType::new("drake")),
        Some(1),
    );
    assert_eq!(two_fallback.pick_carousel_entry(&entries), Some(2));

    let mut random_a = RandomAIPlayer::new(1, Some(42));
    let mut random_b = RandomAIPlayer::new(1, Some(42));
    let pick_a = random_a.pick_carousel_entry(&entries).expect("random pick");
    let pick_b = random_b.pick_carousel_entry(&entries).expect("random pick");
    assert!(pick_a < entries.len());
    assert_eq!(pick_a, pick_b, "Random carousel pick is deterministic per seed");
    assert_eq!(random_a.pick_carousel_entry(&[]), None);
}

#[test]
fn baseline_bots_equip_inventory_items_and_combine() {
    use microautochess::items::{Item, ItemType};
    use microautochess::unit::Unit;
    use microautochess::types::Team;

    for kind in ["Random", "Focused", "OneTrick", "TwoTrick"] {
        let gp = params();
        let seats = vec![
            SeatSpec { player_id: 1, kind: kind.into(), seed: Some(17) },
            SeatSpec { player_id: 2, kind: "Random".into(), seed: Some(18) },
        ];
        let mut m = HeadlessMatch::new(2, gp.clone(), Some(7), Some(seats), None);
        m.start();
        let mgr = m.manager();
        let p1 = mgr.borrow().get_player(1);
        let unit = Unit::new(
            UnitType::new("warrior"),
            UnitRarity::COMMON,
            Team::TEAM_1,
            gp.clone(),
        );
        unit.borrow_mut().position = Some((-1, 0));
        p1.borrow_mut().bench.insert(0, Some(unit.clone()));
        p1.borrow_mut().item_inventory.push(Rc::new(std::cell::RefCell::new(
            Item::new(ItemType::new("warriors_blade")),
        )));
        m.prep_tick(None);
        assert_eq!(
            unit.borrow().equipped_items.len(),
            1,
            "{kind} should equip an inventory item onto its unit"
        );
        assert_eq!(
            unit.borrow().equipped_items[0].borrow().item_type,
            ItemType::new("warriors_blade")
        );
        assert!(
            p1.borrow().item_inventory.is_empty(),
            "{kind} should consume the equipped inventory item"
        );
    }

    // When a compatible basic item is already equipped, bots combine first.
    let gp = params();
    let seats = vec![
        SeatSpec { player_id: 1, kind: "Random".into(), seed: Some(21) },
        SeatSpec { player_id: 2, kind: "Random".into(), seed: Some(22) },
    ];
    let mut m = HeadlessMatch::new(2, gp.clone(), Some(7), Some(seats), None);
    m.start();
    let mgr = m.manager();
    let p1 = mgr.borrow().get_player(1);
    let unit = Unit::new(
        UnitType::new("warrior"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    unit.borrow_mut().position = Some((-1, 0));
    unit.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(
        Item::new(ItemType::new("warriors_blade")),
    )));
    p1.borrow_mut().bench.insert(0, Some(unit.clone()));
    p1.borrow_mut().item_inventory.push(Rc::new(std::cell::RefCell::new(
        Item::new(ItemType::new("warriors_blade")),
    )));
    m.prep_tick(None);
    assert_eq!(
        unit.borrow().equipped_items.len(),
        1,
        "combining two components keeps one combined item slot"
    );
    assert_eq!(
        unit.borrow().equipped_items[0].borrow().item_type,
        ItemType::new("kingsbane")
    );
    assert!(p1.borrow().item_inventory.is_empty());
}
