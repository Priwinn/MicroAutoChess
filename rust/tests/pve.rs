use std::rc::Rc;
use microautochess::board::{Board, BoardKind};
use microautochess::headless::HeadlessMatch;
use microautochess::params::GameParams;
use microautochess::types::{Team, UnitRarity, UnitType};

mod common;
use common::params;

#[test]
fn pve_round_structure_and_loot() {
    let gp = GameParams::default();
    for r in [1, 2, 3, 4, 11, 18, 25, 32] {
        assert!(gp.is_pve_round(r), "round {r} should be PvE");
    }
    for r in [5, 8, 12, 19, 26] {
        assert!(!gp.is_pve_round(r), "round {r} should be PvP");
    }
    assert_eq!(gp.pve_tier_for_round(2), 0);
    assert_eq!(gp.pve_tier_for_round(4), 1);
    assert_eq!(gp.pve_tier_for_round(11), 2);
    assert_eq!(gp.pve_tier_for_round(46), 6);

    // Round 1 vs one weak monster with rich bots: winners get auto-granted
    // loot (components), nobody takes player damage from a PvE round.
    let mut gp = GameParams::default();
    gp.initial_player_gold = 50;
    gp.pve_rounds[0].monsters = vec![microautochess::params::PveMonsterSpawn {
        unit_type: UnitType::new("ARCHER"),
        count: 1,
        level: 1,
    }];
    gp.pve_rounds[0].gold = 7;
    gp.pve_rounds[0].components = 2;
    let mut m = HeadlessMatch::create_all_bots(4, Rc::new(gp), Some(1000), "Random");
    m.run_round().unwrap();
    let mgr = m.manager();
    let mgr = mgr.borrow();
    assert!(mgr.last_round_results().iter().all(|r| r.player2_id == 0), "round 1 must be PvE pairings");
    for pid in mgr.all_player_ids() {
        assert_eq!(mgr.get_player(pid).borrow().health, 100, "PvE round deals no player damage");
    }
    let winners: Vec<i32> = mgr
        .last_round_results()
        .iter()
        .filter(|r| r.winner == 1)
        .map(|r| r.player1_id)
        .collect();
    assert!(!winners.is_empty(), "rich bots should beat one Archer");
    for pid in &winners {
        assert!(
            !mgr.get_player(*pid).borrow().item_inventory.is_empty(),
            "PvE winner {pid} must receive auto-granted component loot"
        );
    }
}

fn weak_pve_params(components: i32) -> GameParams {
    let mut gp = GameParams::default();
    gp.initial_player_gold = 50;
    gp.pve_rounds[0].monsters = vec![microautochess::params::PveMonsterSpawn {
        unit_type: UnitType::new("ARCHER"),
        count: 1,
        level: 1,
    }];
    gp.pve_rounds[0].gold = 7;
    gp.pve_rounds[0].components = components;
    gp
}

#[test]
fn pve_component_loot_pulls_from_player_bag() {
    let gp = weak_pve_params(2);
    let basics = gp.basic_item_types();
    let initial_total = gp.initial_component_bag_count * basics.len() as i32;
    let mut m = HeadlessMatch::create_all_bots(4, Rc::new(gp), Some(1000), "Random");
    {
        let mgr = m.manager();
        let mgr = mgr.borrow();
        for pid in mgr.all_player_ids() {
            let p = mgr.get_player(pid);
            assert_eq!(p.borrow().component_bag.total(), initial_total);
        }
    }
    m.run_round().unwrap();
    let mgr = m.manager();
    let mgr = mgr.borrow();
    let winners: Vec<i32> = mgr
        .last_round_results()
        .iter()
        .filter(|r| r.winner == 1)
        .map(|r| r.player1_id)
        .collect();
    assert!(!winners.is_empty(), "rich bots should beat one Archer");
    for pid in winners {
        let p = mgr.get_player(pid);
        let pb = p.borrow();
        assert_eq!(pb.item_inventory.len(), 2, "winner {pid} gets both configured components");
        assert_eq!(
            pb.component_bag.total(),
            initial_total - 2,
            "PvE loot must decrement winner {pid}'s bag by the granted component count"
        );
        for it in &basics {
            let count = pb.component_bag.count(*it);
            assert!((0..=2).contains(&count), "component {it:?} count {count} out of range");
        }
        for item in &pb.item_inventory {
            assert!(
                basics.contains(&item.borrow().item_type),
                "PvE loot item {:?} must be a basic component",
                item.borrow().item_type
            );
        }
    }
}

#[test]
fn pve_component_loot_skips_empty_bag() {
    let gp = weak_pve_params(2);
    let basics = gp.basic_item_types();
    let mut m = HeadlessMatch::create_all_bots(4, Rc::new(gp), Some(1000), "Random");
    {
        let mgr = m.manager();
        let mgr = mgr.borrow();
        for pid in mgr.all_player_ids() {
            let p = mgr.get_player(pid);
            let mut pb = p.borrow_mut();
            for it in &basics {
                pb.component_bag.set_count(*it, 0);
            }
        }
    }
    m.run_round().unwrap();
    let mgr = m.manager();
    let mgr = mgr.borrow();
    let winners: Vec<i32> = mgr
        .last_round_results()
        .iter()
        .filter(|r| r.winner == 1)
        .map(|r| r.player1_id)
        .collect();
    assert!(!winners.is_empty(), "rich bots should beat one Archer");
    for pid in winners {
        let p = mgr.get_player(pid);
        let pb = p.borrow();
        assert!(pb.item_inventory.is_empty(), "empty bag must grant no components");
        assert_eq!(pb.component_bag.total(), 0);
    }
}

#[test]
fn pve_monsters_are_standalone_and_weak() {
    let gp = GameParams::default();
    let shoppable = gp.shoppable_unit_types();
    for tier in &gp.pve_rounds {
        for spawn in &tier.monsters {
            assert_eq!(spawn.level, 1, "monsters must not inherit star multipliers");
            assert!(!shoppable.contains(&spawn.unit_type), "monster {:?} must not be in the shop pool", spawn.unit_type);
            let stats = &gp.units[&spawn.unit_type].base_stats;
            let warrior = &gp.units[&UnitType::new("WARRIOR")].base_stats;
            assert!(stats.basic_ad < warrior.basic_ad, "{:?} attack {} must be weaker than Warrior {}", spawn.unit_type, stats.basic_ad, warrior.basic_ad);
            assert!(stats.crit_rate < warrior.crit_rate, "{:?} crit must be below champion baseline", spawn.unit_type);
        }
    }
    // Monster types are non-shop registry entries (rarity: null).
    assert!(gp.pve_rounds.iter().flat_map(|t| &t.monsters).all(|s| {
        gp.units.get(&s.unit_type).map(|e| e.rarity.is_none()).unwrap_or(false)
    }));
}

#[test]
fn pve_monster_formation_positions_match_preview() {
    use microautochess::manager::pve_monster_formation;
    let gp = GameParams::default();
    let board = Board::new(BoardKind::Hex, gp.board_size);
    // Round 1 vs displayed TEAM_1: two Minions on TEAM_2 home half.
    let f = pve_monster_formation(&gp, &board, Team::TEAM_1, 1);
    let want = board.get_initial_positions(Team::TEAM_2);
    assert_eq!(f.len(), 2);
    assert!(f.iter().all(|(ut, lvl, _)| *ut == UnitType::new("MINION") && *lvl == 1));
    assert_eq!(f[0].2, want[0]);
    assert_eq!(f[1].2, want[1]);
    // Round 11 (Stone Golems) vs displayed TEAM_2: three Stone Golems on TEAM_1 home half.
    let f = pve_monster_formation(&gp, &board, Team::TEAM_2, 11);
    assert_eq!(f.len(), 3);
    assert!(f.iter().all(|(ut, _, _)| *ut == UnitType::new("STONE_GOLEM")));
    assert!(f.iter().all(|(_, _, p)| p.1 < gp.board_size.1 / 2));
    // PvP rounds have no monster formation.
    assert!(pve_monster_formation(&gp, &board, Team::TEAM_1, 5).is_empty());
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
    assert!(game.buy(UnitType::new("WARRIOR")));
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
    units.insert((0, 0), UnitType::new("ARCHER"));
    let level = LevelConfig::new((7, 8), units, 0, "hex");
    let mut game = PvEGame::new_with_levels(vec![level], microautochess::params::GameParams::default());
    // Give the player three level-3 tanks on the board.
    for pos in [(2, 5), (3, 6), (4, 5)] {
        let u = microautochess::unit::Unit::new(UnitType::new("TANK"), UnitRarity::COMMON, Team::TEAM_2, params());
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
    assert!(game.buy(UnitType::new("WARRIOR")));
    assert!(game.buy(UnitType::new("ARCHER")));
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
    for ut in [UnitType::new("WARRIOR"), UnitType::new("ARCHER"), UnitType::new("MAGE")] {
        assert!(game.buy(ut), "buy {ut:?}");
    }
    for (bench_idx, cell) in [(0, (3, 6)), (1, (2, 6)), (2, (4, 6))] {
        game.selected = Some(Selection::Bench(bench_idx));
        assert!(game.move_selected_to_board(cell), "place at {cell:?}: {}", game.last_message);
    }
    game.manager.add_budget(2);
    assert!(game.buy(UnitType::new("TANK")));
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
    assert!(game.buy(UnitType::new("WARRIOR")));
    assert!(game.buy(UnitType::new("TANK")));
    game.selected = Some(Selection::Bench(0));
    assert!(game.move_selected_to_board((2, 6)));
    game.selected = Some(Selection::Bench(1));
    assert!(game.move_selected_to_board((3, 6)));

    let warrior = game.player.borrow().units_on_board[&(2, 6)].clone().unwrap();
    // Equip a Warrior's Blade directly (prep-time detail lists it; attack bonus
    // applies via status effects at combat start, as in C#).
    warrior.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(Item::new(ItemKind::new("WARRIORS_BLADE")))));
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
    units.insert((0, 0), UnitType::new("ARCHER"));
    let level = LevelConfig::new((7, 8), units, 0, "hex");
    let mut game = PvEGame::new_with_levels(vec![level], microautochess::params::GameParams::default());
    let u = microautochess::unit::Unit::new(UnitType::new("TANK"), UnitRarity::COMMON, Team::TEAM_2, params());
    u.borrow_mut().level = 3;
    game.board.borrow_mut().place_board_unit(&u, (3, 6));
    game.player.borrow_mut().units_on_board.insert((3, 6), Some(u.clone()));

    assert_eq!(game.fps, 10.0, "default engineFps drives UI playback");
    game.speed_up();
    assert_eq!(game.fps, 20.0);
    game.speed_down();
    assert_eq!(game.fps, 10.0);

    // Configured engineFps is used as the 1x playback rate.
    let mut gp20 = GameParams::default();
    gp20.engine_fps = 20.0;
    let mut game20 = PvEGame::new_with_levels(vec![microautochess::pve::level1()], gp20);
    assert_eq!(game20.fps, 20.0);
    game20.speed_up();
    assert_eq!(game20.fps, 40.0);
    game20.speed_down();
    assert_eq!(game20.fps, 20.0);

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
    let u = microautochess::unit::Unit::new(UnitType::new("TANK"), UnitRarity::COMMON, Team::TEAM_2, params());
    game.board.borrow_mut().place_board_unit(&u, (3, 6));
    game.start_combat();
    let enemy_tank_pos = |g: &PvEGame| {
        g.enemy
            .borrow()
            .units_on_board
            .values()
            .flatten()
            .find(|x| x.borrow().unit_type == UnitType::new("TANK"))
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
        let u = microautochess::unit::Unit::new(UnitType::new("TANK"), UnitRarity::COMMON, Team::TEAM_2, params());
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
