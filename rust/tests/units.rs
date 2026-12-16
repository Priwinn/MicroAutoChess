use std::rc::Rc;
use microautochess::board::{Board, BoardKind};
use microautochess::combat::CombatEngine;
use microautochess::player::Player;
use microautochess::types::{Team, UnitRarity, UnitType};

mod common;
use common::params;

#[test]
fn equipped_items_update_unit_stats_live() {
    use microautochess::items::{Item, ItemType};
    use microautochess::types::StatType;
    let gp = params();
    let u = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let base_basic_ad = gp.units[&UnitType::new("WARRIOR")].base_stats.basic_ad;
    let base_hp = gp.units[&UnitType::new("WARRIOR")].base_stats.health;
    assert_eq!(u.borrow().get_attack_damage(), base_basic_ad);
    assert_eq!(u.borrow().get_basic_ad(), base_basic_ad);
    assert_eq!(u.borrow().get_ad(), 100.0);
    assert_eq!(u.borrow().get_spell_power(), 100.0);
    assert_eq!(u.borrow().get_max_health(), base_hp);
    // Equip WARRIORS_BLADE: its +10 AD stat applies to basicAD immediately
    // (prep tooltip path), without changing basicAD itself.
    let sword = Item::new(ItemType::new("WARRIORS_BLADE"));
    let ad_bonus = sword.get_definition(Some(&*gp)).bonuses.iter().find(|b| b.stat == StatType::AD).unwrap().value;
    assert!((ad_bonus - 10.0).abs() < 1e-12);
    u.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(sword)));
    assert_eq!(u.borrow().get_basic_ad(), base_basic_ad);
    assert_eq!(u.borrow().get_ad(), 100.0 + ad_bonus);
    assert!((u.borrow().get_attack_damage() - base_basic_ad * (1.0 + ad_bonus / 100.0)).abs() < 1e-9);
    assert_eq!(u.borrow().get_max_health(), base_hp, "sword grants no health");
    // Equip OGRE_BELT: health bonus applies too.
    let belt = Item::new(ItemType::new("OGRE_BELT"));
    let hp_bonus = belt.get_definition(Some(&*gp)).bonuses.iter().find(|b| b.stat == StatType::HEALTH).unwrap().value;
    u.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(belt)));
    assert_eq!(u.borrow().get_max_health(), base_hp + hp_bonus);
    // Combat setup must count items exactly once (no status-effect double dip).
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    p1.borrow_mut().units_on_board.insert((1, 1), Some(u.clone()));
    board.borrow_mut().place_board_unit(&u, (1, 1));
    let dummy = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    p2.borrow_mut().units_on_board.insert((1, 5), Some(dummy.clone()));
    board.borrow_mut().place_board_unit(&dummy, (1, 5));
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let engine = CombatEngine::new(board, p1, p2, Some(3), None, Some(gp));
    let combat_unit = engine.player1().borrow().units_on_board.values().flatten().next().unwrap().clone();
    assert!((combat_unit.borrow().get_attack_damage() - base_basic_ad * (1.0 + ad_bonus / 100.0)).abs() < 1e-9);
    assert_eq!(combat_unit.borrow().get_basic_ad(), base_basic_ad);
    assert_eq!(combat_unit.borrow().get_max_health(), base_hp + hp_bonus);
}

#[test]
fn permanent_status_buffs_do_not_tick_and_finite_buffs_still_expire() {
    use microautochess::rng::DeterministicRandom;
    use microautochess::status::StatusEffect;
    use microautochess::types::StatType;

    let gp = params();
    let u = microautochess::unit::Unit::new(
        UnitType::new("WARRIOR"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    let perm = StatusEffect::create_stat_buff(
        "perm",
        -1,
        Team::TEAM_1,
        StatType::AD,
        10.0,
        StatusEffect::PERMANENT_DURATION,
        false,
        false,
    );
    assert!(perm.is_permanent());
    assert!(!perm.requires_tick());
    assert!(!perm.is_expired());
    let fin = StatusEffect::create_stat_buff(
        "finite",
        -1,
        Team::TEAM_1,
        StatType::AD,
        20.0,
        2,
        false,
        false,
    );
    assert!(!fin.is_permanent());
    assert!(fin.requires_tick());

    u.borrow_mut().active_status_effects.push(perm);
    u.borrow_mut().active_status_effects.push(fin);
    let mut rng = DeterministicRandom::new(3);

    // Tick 1: permanent stays at the sentinel without decrementing; finite 2 -> 1.
    microautochess::unit::Unit::tick_status_effects(&u, 1, &mut rng);
    {
        let b = u.borrow();
        let p = b.active_status_effects.iter().find(|e| e.name == "perm").unwrap();
        assert_eq!(p.remaining_duration, StatusEffect::PERMANENT_DURATION);
        assert_eq!(p.total_duration, StatusEffect::PERMANENT_DURATION);
        assert!(p.is_permanent());
        let f = b.active_status_effects.iter().find(|e| e.name == "finite").unwrap();
        assert_eq!(f.remaining_duration, 1);
    }

    // Tick 2: finite expires. Tick 3: permanent-only unit takes the fast path
    // and is unchanged.
    microautochess::unit::Unit::tick_status_effects(&u, 2, &mut rng);
    microautochess::unit::Unit::tick_status_effects(&u, 3, &mut rng);
    let b = u.borrow();
    assert_eq!(b.active_status_effects.len(), 1);
    assert_eq!(b.active_status_effects[0].name, "perm");
    assert_eq!(
        b.active_status_effects[0].remaining_duration,
        StatusEffect::PERMANENT_DURATION
    );
    assert!(b.active_status_effects[0].is_permanent());
}

#[test]
fn base_attack_speed_config_is_attacks_per_second_and_scales_with_bonuses() {
    use microautochess::items::Item;
    use microautochess::items::ItemType;
    use microautochess::params::GameParams;
    use microautochess::status::StatusEffect;
    use microautochess::types::StatType;

    let gp = params();
    let assassin = microautochess::unit::Unit::new(
        UnitType::new("ASSASSIN"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    assert_eq!(assassin.borrow().get_base_attack_speed(), 1.2);
    assert!((assassin.borrow().get_attack_speed() - 1.2).abs() < 1e-9);

    // Config override of baseAttackSpeed flows directly to attacks per second.
    let mut custom = GameParams::default();
    custom
        .units
        .get_mut(&UnitType::new("ASSASSIN"))
        .unwrap()
        .base_stats
        .base_attack_speed = 2.0;
    let custom = Rc::new(custom);
    let u = microautochess::unit::Unit::new(
        UnitType::new("ASSASSIN"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        custom.clone(),
    );
    assert!((u.borrow().get_attack_speed() - 2.0).abs() < 1e-9);

    // Attack-speed bonuses are additive fractions applied to base attack speed:
    // +25% on 2.0 attacks/sec -> 2.5 attacks/sec.
    let buff = StatusEffect::create_stat_buff(
        "as",
        -1,
        Team::TEAM_1,
        StatType::ATTACK_SPEED,
        0.25,
        StatusEffect::PERMANENT_DURATION,
        false,
        false,
    );
    u.borrow_mut().active_status_effects.push(buff);
    assert!((u.borrow().get_attack_speed() - 2.5).abs() < 1e-9, "as={}", u.borrow().get_attack_speed());

    // Item attack-speed bonuses use the same fraction-of-base path.
    let u2 = microautochess::unit::Unit::new(
        UnitType::new("ASSASSIN"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        custom.clone(),
    );
    let bow = Item::new(ItemType::new("HUNTSMAN_BOW"));
    let bonus = bow
        .get_definition(Some(&custom))
        .bonuses
        .iter()
        .find(|b| b.stat == StatType::ATTACK_SPEED)
        .unwrap()
        .value;
    assert!((bonus - 0.10).abs() < 1e-12);
    u2.borrow_mut()
        .equipped_items
        .push(Rc::new(std::cell::RefCell::new(bow)));
    assert!(
        (u2.borrow().get_attack_speed() - 2.0 * (1.0 + bonus)).abs() < 1e-9,
        "as={}",
        u2.borrow().get_attack_speed()
    );
}

#[test]
fn ad_and_sp_stats_use_100_scale() {
    use microautochess::items::{Item, ItemType};
    use microautochess::pve_game::{spell_power_bonus, unit_detail_for};
    let gp = params();
    let u = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let d = unit_detail_for(&gp, &u);
    assert_eq!(d.basic_ad, 65.0);
    assert_eq!(d.ad, 100.0);
    assert_eq!(d.attack_damage, 65.0);
    assert_eq!(d.spell_power, 100.0);
    assert_eq!(spell_power_bonus(d.spell_power), 0);
    assert_eq!(spell_power_bonus(80.0), -20);
    // Warrior's Blade: +10 AD (AD 100 -> 110, basicAD 65 -> 71.5 damage).
    // Archmage Rod: +10 SP (SP 100 -> 110).
    let sword = Item::new(ItemType::new("WARRIORS_BLADE"));
    let rod = Item::new(ItemType::new("ARCHMAGE_ROD"));
    u.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(sword)));
    u.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(rod)));
    let d = unit_detail_for(&gp, &u);
    assert_eq!(d.basic_ad, 65.0);
    assert_eq!(d.ad, 110.0);
    assert!((d.attack_damage - 71.5).abs() < 1e-9);
    assert!((d.spell_power - 110.0).abs() < 1e-9);
    assert_eq!(spell_power_bonus(d.spell_power), 10);
}
