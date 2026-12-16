use std::rc::Rc;

use microautochess::board::{Board, BoardKind};
use microautochess::combat::{ActionTiming, CombatEngine, PlannedAction};
use microautochess::items::{
    CauseKind, CauseSpec, EffectKind, EffectSpec, EffectTarget, Item, ItemSpecialEffect, ItemType,
};
use microautochess::params::{
    GameParams, SpellDefinition, SpellEffectConfig, SpellEffectKind, SpellEffectTarget,
    SpellTargetConfig, SpellTargetKind,
};
use microautochess::player::Player;
use microautochess::types::{
    CombatAction, CombatEventType, DamageOrigin, DamageType, StatusEffectType, StatusTag, Team,
    UnitRarity, UnitType,
};
use microautochess::{PlayerRef, UnitRef};

fn base_params() -> GameParams {
    let mut gp = GameParams::default();
    // Tests drive frames explicitly; keep automatic attacks/movement/casting idle.
    for entry in gp.units.values_mut() {
        entry.base_stats.base_attack_speed = 0.0001;
        entry.base_stats.base_move_speed = 0.0001;
        entry.base_stats.initial_mana = 0.0;
    }
    let tank = gp.units.get_mut(&UnitType::new("TANK")).unwrap();
    tank.base_stats.health = 1_500.0;
    tank.base_stats.basic_ad = 0.0;
    tank.base_stats.max_mana = 1000.0;
    gp
}

fn idle_timing() -> ActionTiming {
    ActionTiming { wait_delay: 10_000.0 }
}

struct Scenario {
    caster: UnitRef,
    ally: UnitRef,
    enemy: UnitRef,
    engine: CombatEngine,
}

fn scenario(gp: Rc<GameParams>, caster_items: &[&str]) -> Scenario {
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1: PlayerRef = Player::new(1, Team::TEAM_1, gp.clone());
    let p2: PlayerRef = Player::new(2, Team::TEAM_2, gp.clone());
    p1.borrow_mut().max_units_on_board = 99;
    p2.borrow_mut().max_units_on_board = 99;

    let caster = microautochess::unit::Unit::new(
        UnitType::new("MAGE"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    for key in caster_items {
        caster
            .borrow_mut()
            .equipped_items
            .push(Rc::new(std::cell::RefCell::new(Item::new(ItemType::new(key)))));
    }
    let ally = microautochess::unit::Unit::new(
        UnitType::new("ARCHER"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    let enemy = microautochess::unit::Unit::new(
        UnitType::new("TANK"),
        UnitRarity::COMMON,
        Team::TEAM_2,
        gp.clone(),
    );
    for (unit, pos, owner) in [
        (&caster, (3, 3), &p1),
        (&ally, (2, 3), &p1),
        (&enemy, (3, 4), &p2),
    ] {
        owner.borrow_mut().units_on_board.insert(pos, Some(unit.clone()));
        board.borrow_mut().place_board_unit(unit, pos);
    }
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let engine = CombatEngine::new(
        board,
        p1,
        p2,
        Some(7),
        Some(idle_timing()),
        Some(gp),
    );
    Scenario { caster, ally, enemy, engine }
}

fn queue_cast(engine: &mut CombatEngine, caster: &UnitRef, target: &UnitRef) {
    let mut cast = PlannedAction::new(caster.clone(), CombatAction::CAST_SPELL);
    cast.target = Some(target.clone());
    cast.resolution_frame = engine.frame_number + 1;
    cast.mana_spent = caster.borrow().base_stats.max_mana;
    engine.action_queue.push(cast);
}

fn queue_attack(engine: &mut CombatEngine, attacker: &UnitRef, target: &UnitRef) {
    let mut attack = PlannedAction::new(attacker.clone(), CombatAction::ATTACK);
    attack.target = Some(target.clone());
    attack.resolution_frame = engine.frame_number + 1;
    engine.action_queue.push(attack);
}

fn advance(engine: &mut CombatEngine, frames: i32) {
    for _ in 0..frames {
        engine.execute_delayed_frame();
    }
}

fn prepare_damaged_team(sc: &Scenario) -> (f64, f64) {
    let caster_hp = sc.caster.borrow().get_max_health() * 0.5;
    let ally_hp = sc.ally.borrow().get_max_health() * 0.1;
    sc.caster.borrow_mut().current_health = caster_hp;
    sc.ally.borrow_mut().current_health = ally_hp;
    (caster_hp, ally_hp)
}

#[test]
fn spell_dot_crits_uses_omnivamp_and_triggers_gunblade_healing() {
    let mut gp = base_params();
    gp.units.get_mut(&UnitType::new("MAGE")).unwrap().base_stats.crit_rate = 1.0;
    let spell_name = "Origin DOT";
    gp.units.get_mut(&UnitType::new("MAGE")).unwrap().base_stats.spell_name = spell_name.into();
    gp.spell_params.insert(
        spell_name.into(),
        SpellDefinition {
            name: spell_name.into(),
            description: String::new(),
            spell_delay_secs: 0.1,
            range: 5.0,
            ranged: true,
            target: SpellTargetConfig {
                kind: SpellTargetKind::SELF,
                ..Default::default()
            },
            effects: vec![SpellEffectConfig {
                kind: SpellEffectKind::DOT,
                target: SpellEffectTarget::ENEMIES_IN_RANGE_OF_CASTER,
                radius: 2,
                damage_type: Some(DamageType::TRUE),
                damage_per_tick: 20.0,
                duration_secs: 10.0,
                tick_interval_secs: 1.0,
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    gp.validate().unwrap();
    let mut sc = scenario(
        Rc::new(gp),
        &["LIMITLESS_EDGE", "RUNEBLADE_HARVESTER"],
    );
    assert!(sc.caster.borrow().spell_crit, "Limitless Edge enables spell crit");
    assert!((sc.caster.borrow().get_life_steal() - 0.15).abs() < 1e-9);
    let (caster_before, ally_before) = prepare_damaged_team(&sc);
    let enemy_before = sc.enemy.borrow().current_health;
    let caster_id = sc.caster.borrow().id;
    let enemy_id = sc.enemy.borrow().id;

    queue_cast(&mut sc.engine, &sc.caster, &sc.enemy);
    advance(&mut sc.engine, 1);
    {
        let e = sc.enemy.borrow();
        let dot = e
            .active_status_effects
            .iter()
            .find(|e| e.effect_type == StatusEffectType::DOT)
            .expect("spell DOT applied");
        assert_eq!(dot.damage_origin, DamageOrigin::Spell);
        assert!(dot.can_crit);
        assert!(dot.has_tag(StatusTag::Spell));
        assert!(dot.has_tag(StatusTag::Dot));
    }
    // Tick interval 1s = 10 frames after the cast frame.
    advance(&mut sc.engine, 10);

    let log = sc.engine.combat_log.borrow();
    let ticks: Vec<_> = log
        .iter()
        .filter(|e| {
            e.event_type == CombatEventType::DAMAGE_DEALT
                && e.is_dot
                && e.source.as_ref().map(|u| u.borrow().id) == Some(caster_id)
                && e.target.as_ref().map(|u| u.borrow().id) == Some(enemy_id)
        })
        .collect();
    assert_eq!(ticks.len(), 1, "expected one DOT tick");
    let tick = ticks[0];
    assert_eq!(tick.origin, DamageOrigin::Spell);
    assert!(tick.crit_bool, "spell DOT should crit when spell crit is enabled");
    assert!((tick.raw_damage - 28.0).abs() < 1e-6, "crit raw={}", tick.raw_damage);
    let actual = tick.damage;
    drop(log);

    let enemy_lost = enemy_before - sc.enemy.borrow().current_health;
    assert!((enemy_lost - actual).abs() < 1e-6);
    let caster_gain = sc.caster.borrow().current_health - caster_before;
    assert!(
        (caster_gain - actual * 0.15).abs() < 1e-6,
        "spell DOT omnivamp heal {caster_gain} expected {}",
        actual * 0.15
    );
    let ally_gain = sc.ally.borrow().current_health - ally_before;
    assert!(
        (ally_gain - actual * 0.20).abs() < 1e-6,
        "Gunblade heal {ally_gain} expected {}",
        actual * 0.20
    );
}

#[test]
fn spell_dot_ticks_trigger_spell_damage_item_effects() {
    let mut gp = base_params();
    let spell_name = "Item Effect DOT";
    gp.units.get_mut(&UnitType::new("MAGE")).unwrap().base_stats.spell_name = spell_name.into();
    gp.spell_params.insert(
        spell_name.into(),
        SpellDefinition {
            name: spell_name.into(),
            description: String::new(),
            spell_delay_secs: 0.1,
            range: 5.0,
            ranged: true,
            target: SpellTargetConfig {
                kind: SpellTargetKind::SELF,
                ..Default::default()
            },
            effects: vec![SpellEffectConfig {
                kind: SpellEffectKind::DOT,
                target: SpellEffectTarget::ENEMIES_IN_RANGE_OF_CASTER,
                radius: 2,
                damage_type: Some(DamageType::TRUE),
                damage_per_tick: 20.0,
                duration_secs: 10.0,
                tick_interval_secs: 1.0,
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    gp.validate().unwrap();
    let mut sc = scenario(Rc::new(gp), &["HOLLOWROOT_STAFF", "GALEPIERCER"]);
    let base_res = sc.enemy.borrow().get_resistance();
    let base_def = sc.enemy.borrow().get_defense();

    queue_cast(&mut sc.engine, &sc.caster, &sc.enemy);
    advance(&mut sc.engine, 11);

    let e = sc.enemy.borrow();
    let shred = e
        .active_status_effects
        .iter()
        .find(|s| s.has_tag(StatusTag::Shred))
        .expect("Hollowroot Staff shred applied by DOT damage");
    assert!(shred.has_tag(StatusTag::Item));
    assert!(shred.has_tag(StatusTag::Debuff));
    let sunder = e
        .active_status_effects
        .iter()
        .find(|s| s.has_tag(StatusTag::Sunder))
        .expect("Galepiercer sunder applied by DOT damage");
    assert!(sunder.has_tag(StatusTag::Item));
    assert!(sunder.has_tag(StatusTag::Debuff));
    assert!((e.get_resistance() - base_res * 0.7).abs() < 1e-9, "res {}", e.get_resistance());
    assert!((e.get_defense() - base_def * 0.7).abs() < 1e-9, "def {}", e.get_defense());
}

fn run_spell_burn_scenario(spell_crit_enabled: bool) -> (bool, bool, f64, f64, f64, DamageOrigin) {
    let mut gp = base_params();
    gp.units.get_mut(&UnitType::new("MAGE")).unwrap().base_stats.crit_rate = 1.0;
    let spell_name = "Origin Burn";
    gp.units.get_mut(&UnitType::new("MAGE")).unwrap().base_stats.spell_name = spell_name.into();
    gp.spell_params.insert(
        spell_name.into(),
        SpellDefinition {
            name: spell_name.into(),
            description: String::new(),
            spell_delay_secs: 0.1,
            range: 5.0,
            ranged: true,
            target: SpellTargetConfig {
                kind: SpellTargetKind::SELF,
                ..Default::default()
            },
            effects: vec![SpellEffectConfig {
                kind: SpellEffectKind::GRANT_CAUSE_EFFECTS,
                target: SpellEffectTarget::CASTER,
                duration_secs: 0.0,
                duration_per_level_secs: 0.0,
                special_effects: vec![ItemSpecialEffect {
                    cause: CauseSpec {
                        kind: CauseKind::SPELL_CAST,
                        ..Default::default()
                    },
                    effects: vec![EffectSpec {
                        kind: EffectKind::APPLY_STATUS,
                        target: EffectTarget::TARGET,
                        status: Some("burn".into()),
                        value_pct: 0.01,
                        duration_secs: 5.0,
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    gp.validate().unwrap();
    let items: Vec<&str> = if spell_crit_enabled {
        vec!["LIMITLESS_EDGE", "RUNEBLADE_HARVESTER"]
    } else {
        vec!["RUNEBLADE_HARVESTER"]
    };
    let mut sc = scenario(Rc::new(gp), &items);
    assert_eq!(sc.caster.borrow().spell_crit, spell_crit_enabled);
    let (caster_before, ally_before) = prepare_damaged_team(&sc);
    let enemy_before = sc.enemy.borrow().current_health;
    let caster_id = sc.caster.borrow().id;
    let enemy_id = sc.enemy.borrow().id;

    queue_cast(&mut sc.engine, &sc.caster, &sc.enemy);
    advance(&mut sc.engine, 1);
    let burn_can_crit = {
        let e = sc.enemy.borrow();
        let burn = e
            .active_status_effects
            .iter()
            .find(|e| e.effect_type == StatusEffectType::DOT && e.has_tag(StatusTag::Burn))
            .expect("spell-applied burn");
        assert_eq!(burn.damage_origin, DamageOrigin::Burn);
        assert!(burn.has_tag(StatusTag::Spell), "burn tags: {:?}", burn.tags);
        assert!(burn.has_tag(StatusTag::Dot));
        burn.can_crit
    };
    assert!(
        !burn_can_crit,
        "spell-applied burns behave like item burns and cannot crit"
    );
    // Burn ticks once per second, 10 frames after application.
    advance(&mut sc.engine, 10);

    let log = sc.engine.combat_log.borrow();
    let ticks: Vec<_> = log
        .iter()
        .filter(|e| {
            e.event_type == CombatEventType::DAMAGE_DEALT
                && e.is_dot
                && e.source.as_ref().map(|u| u.borrow().id) == Some(caster_id)
                && e.target.as_ref().map(|u| u.borrow().id) == Some(enemy_id)
        })
        .collect();
    assert_eq!(ticks.len(), 1, "expected one burn tick");
    let tick = ticks[0];
    let origin = tick.origin;
    let crit_bool = tick.crit_bool;
    let raw = tick.raw_damage;
    let actual = tick.damage;
    assert_eq!(origin, DamageOrigin::Burn);
    assert!(!crit_bool, "burn ticks never crit, even with spell crit enabled");
    let expected_raw = 0.01 * enemy_before;
    assert!((raw - expected_raw).abs() < 1e-6, "burn raw {raw} expected {expected_raw}");
    let enemy_lost = enemy_before - sc.enemy.borrow().current_health;
    assert!((enemy_lost - actual).abs() < 1e-6);
    let caster_gain = sc.caster.borrow().current_health - caster_before;
    assert!(caster_gain.abs() < 1e-9, "burn must not apply omnivamp: {caster_gain}");
    let ally_gain = sc.ally.borrow().current_health - ally_before;
    assert!(ally_gain.abs() < 1e-9, "burn must not trigger Gunblade: {ally_gain}");
    let heals = log
        .iter()
        .filter(|e| e.event_type == CombatEventType::HEALING_DONE)
        .count();
    assert_eq!(heals, 0, "spell-applied burn must not heal via omnivamp/Gunblade");
    drop(log);
    (spell_crit_enabled, crit_bool, raw, caster_gain, ally_gain, origin)
}

#[test]
fn spell_applied_burn_behaves_like_item_burn_not_spell_damage() {
    for spell_crit_enabled in [true, false] {
        let (enabled, crit, raw, caster_gain, ally_gain, origin) =
            run_spell_burn_scenario(spell_crit_enabled);
        assert_eq!(enabled, spell_crit_enabled);
        assert!(!crit);
        assert!((raw - 15.0).abs() < 1e-6, "non-crit burn should be 15, got {raw}");
        assert!(caster_gain.abs() < 1e-9);
        assert!(ally_gain.abs() < 1e-9);
        assert_eq!(origin, DamageOrigin::Burn);
    }
}

#[test]
fn item_damage_does_not_crit_apply_omnivamp_or_trigger_gunblade() {
    let mut gp = base_params();
    gp.units.get_mut(&UnitType::new("MAGE")).unwrap().base_stats.crit_rate = 1.0;
    gp.units.get_mut(&UnitType::new("MAGE")).unwrap().base_stats.spell_name = "noop_mana_consume".into();
    let item_type = ItemType::new("ORIGIN_TEST_ITEM");
    let mut item_def = gp
        .item_definitions
        .get(&ItemType::new("WARRIORS_BLADE"))
        .unwrap()
        .clone();
    item_def.item_type = item_type;
    item_def.name = "Origin Test Item".into();
    item_def.symbol = "OT".into();
    item_def.description = String::new();
    item_def.bonuses.clear();
    item_def.conditional_bonuses.clear();
    item_def.recipe.clear();
    item_def.special_effects = vec![ItemSpecialEffect {
        cause: CauseSpec {
            kind: CauseKind::SPELL_CAST,
            ..Default::default()
        },
        effects: vec![
            EffectSpec {
                kind: EffectKind::DAMAGE_TARGET,
                target: EffectTarget::TARGET,
                value: 100.0,
                damage_type: Some(DamageType::TRUE),
                ..Default::default()
            },
            EffectSpec {
                kind: EffectKind::APPLY_STATUS,
                target: EffectTarget::TARGET,
                status: Some("burn".into()),
                value_pct: 0.01,
                duration_secs: 5.0,
                ..Default::default()
            },
        ],
        ..Default::default()
    }];
    gp.item_definitions.insert(item_type, item_def);
    gp.validate().unwrap();

    let mut sc = scenario(
        Rc::new(gp),
        &["ORIGIN_TEST_ITEM", "LIMITLESS_EDGE", "RUNEBLADE_HARVESTER"],
    );
    assert!(sc.caster.borrow().spell_crit);
    let (caster_before, ally_before) = prepare_damaged_team(&sc);
    let enemy_before = sc.enemy.borrow().current_health;
    let caster_id = sc.caster.borrow().id;
    let enemy_id = sc.enemy.borrow().id;

    queue_cast(&mut sc.engine, &sc.caster, &sc.enemy);
    advance(&mut sc.engine, 1);
    {
        let e = sc.enemy.borrow();
        let burn = e
            .active_status_effects
            .iter()
            .find(|e| e.effect_type == StatusEffectType::DOT && e.has_tag(StatusTag::Burn))
            .expect("item-applied burn");
        assert_eq!(burn.damage_origin, DamageOrigin::Burn);
        assert!(burn.has_tag(StatusTag::Item));
        assert!(!burn.can_crit);
    }
    // Burn ticks once per second, 10 frames after application.
    advance(&mut sc.engine, 10);

    let log = sc.engine.combat_log.borrow();
    let damage_events: Vec<_> = log
        .iter()
        .filter(|e| e.event_type == CombatEventType::DAMAGE_DEALT)
        .collect();
    assert_eq!(damage_events.len(), 2, "expected direct item hit + one burn tick");
    let direct = damage_events
        .iter()
        .find(|e| !e.is_dot)
        .expect("direct item damage");
    assert_eq!(direct.origin, DamageOrigin::Item);
    assert_eq!(direct.source.as_ref().map(|u| u.borrow().id), Some(caster_id));
    assert_eq!(direct.target.as_ref().map(|u| u.borrow().id), Some(enemy_id));
    assert!((direct.raw_damage - 100.0).abs() < 1e-6);
    assert!(!direct.crit_bool, "item damage must not crit");
    let burn_tick = damage_events
        .iter()
        .find(|e| e.is_dot)
        .expect("item burn tick");
    assert_eq!(burn_tick.origin, DamageOrigin::Burn);
    assert!((burn_tick.raw_damage - 15.0).abs() < 1e-6);
    assert!(!burn_tick.crit_bool, "item burn must not crit despite spell crit");
    let total_damage: f64 = damage_events.iter().map(|e| e.damage).sum();

    let heals: Vec<_> = log
        .iter()
        .filter(|e| e.event_type == CombatEventType::HEALING_DONE)
        .collect();
    assert!(heals.is_empty(), "item damage must not trigger omnivamp/Gunblade heals: {heals:?}");
    drop(log);

    let enemy_lost = enemy_before - sc.enemy.borrow().current_health;
    assert!((enemy_lost - total_damage).abs() < 1e-6);
    assert!((sc.caster.borrow().current_health - caster_before).abs() < 1e-9);
    assert!((sc.ally.borrow().current_health - ally_before).abs() < 1e-9);
}

#[test]
fn basic_attack_damage_still_crits_uses_omnivamp_and_triggers_gunblade() {
    let mut gp = base_params();
    gp.units.get_mut(&UnitType::new("MAGE")).unwrap().base_stats.crit_rate = 1.0;
    gp.units.get_mut(&UnitType::new("MAGE")).unwrap().base_stats.spell_name = "noop_mana_consume".into();
    let mut sc = scenario(Rc::new(gp), &["RUNEBLADE_HARVESTER"]);
    let (caster_before, ally_before) = prepare_damaged_team(&sc);
    let caster_id = sc.caster.borrow().id;

    queue_attack(&mut sc.engine, &sc.caster, &sc.enemy);
    advance(&mut sc.engine, 1);

    let log = sc.engine.combat_log.borrow();
    let hits: Vec<_> = log
        .iter()
        .filter(|e| {
            e.event_type == CombatEventType::DAMAGE_DEALT
                && !e.is_dot
                && e.source.as_ref().map(|u| u.borrow().id) == Some(caster_id)
        })
        .collect();
    assert_eq!(hits.len(), 1, "expected one basic attack hit");
    let hit = hits[0];
    assert_eq!(hit.origin, DamageOrigin::BasicAttack);
    assert!(hit.crit_bool, "basic attack should still crit");
    let actual = hit.damage;
    drop(log);

    let caster_gain = sc.caster.borrow().current_health - caster_before;
    assert!((caster_gain - actual * 0.15).abs() < 1e-6, "basic attack omnivamp {caster_gain}");
    let ally_gain = sc.ally.borrow().current_health - ally_before;
    assert!((ally_gain - actual * 0.20).abs() < 1e-6, "basic attack Gunblade heal {ally_gain}");
}
