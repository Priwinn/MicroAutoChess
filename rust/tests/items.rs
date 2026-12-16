use std::rc::Rc;
use microautochess::board::{Board, BoardKind};
use microautochess::combat::CombatEngine;
use microautochess::params::GameParams;
use microautochess::player::Player;
use microautochess::types::{Team, UnitRarity, UnitType};

mod common;
use common::params;

#[test]
fn item_definition_ref_prefers_params_then_registry_and_drives_unit_stats() {
    use microautochess::items::{Item, ItemType as ItemT};
    use microautochess::types::StatType;
    let mut gp = GameParams::default();
    let sword = Item::new(ItemT::new("WARRIORS_BLADE"));
    // Registry fallback matches the owned definition accessor.
    let fallback = sword.definition_ref(None).expect("registry fallback definition");
    assert_eq!(fallback.name, sword.get_definition(None).name);
    // Params override wins over the registry fallback.
    let entry = gp.item_definitions.get_mut(&ItemT::new("WARRIORS_BLADE")).unwrap();
    for bonus in entry.bonuses.iter_mut() {
        if bonus.stat == StatType::AD && !bonus.is_multiplicative {
            bonus.value = 50.0;
        }
    }
    let gp = Rc::new(gp);
    let borrowed = sword.definition_ref(Some(&gp)).expect("params definition");
    assert_eq!(borrowed.name, sword.get_definition(Some(&gp)).name);
    let u = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let base_atk = gp.units[&UnitType::new("WARRIOR")].base_stats.basic_ad;
    u.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(sword)));
    assert!(
        (u.borrow().get_attack_damage() - base_atk * 1.5).abs() < 1e-9,
        "atk={}",
        u.borrow().get_attack_damage()
    );
    assert!(Item::new(ItemT::new("NO_SUCH_ITEM")).definition_ref(Some(&gp)).is_none());
}

fn item_warrior_vs_dummy(
    gp: Rc<GameParams>,
    item: microautochess::items::ItemType,
    item_on_dummy: bool,
    dummy_attack_zero: bool,
) -> (microautochess::UnitRef, microautochess::UnitRef, CombatEngine) {
    use microautochess::items::Item;
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let warrior = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    if !item_on_dummy {
        warrior
            .borrow_mut()
            .equipped_items
            .push(Rc::new(std::cell::RefCell::new(Item::new(item))));
    }
    p1.borrow_mut().units_on_board.insert((3, 3), Some(warrior.clone()));
    board.borrow_mut().place_board_unit(&warrior, (3, 3));
    let dummy_gp = if dummy_attack_zero {
        let mut g = gp.clone_params();
        g.units.get_mut(&UnitType::new("WARRIOR")).unwrap().base_stats.basic_ad = 0.0;
        Rc::new(g)
    } else {
        gp.clone()
    };
    let dummy = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_2, dummy_gp);
    if item_on_dummy {
        dummy
            .borrow_mut()
            .equipped_items
            .push(Rc::new(std::cell::RefCell::new(Item::new(item))));
    }
    p2.borrow_mut().units_on_board.insert((3, 4), Some(dummy.clone()));
    board.borrow_mut().place_board_unit(&dummy, (3, 4));
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let engine = CombatEngine::new(board, p1, p2, Some(11), None, Some(gp));
    (warrior, dummy, engine)
}

#[test]
fn current_craftable_roster_recipes_names_and_crit() {
    use microautochess::items::{basic_item_types, get_recipe, Item, ItemType as ItemT};
    use std::collections::HashSet;
    // 8 components, all 36 pairs craft exactly one combined item, no dupes.
    let basics = basic_item_types();
    assert_eq!(basics.len(), 8);
    let mut made: HashSet<ItemT> = HashSet::new();
    for (i, a) in basics.iter().enumerate() {
        for b in &basics[i..] {
            let r = get_recipe(*a, *b).expect("every component pair crafts");
            assert!(made.insert(r), "duplicate combined item for pair {a:?}+{b:?}");
        }
    }
    assert_eq!(made.len(), 36);
    assert_eq!(get_recipe(ItemT::new("QUICKBLADE_GLOVES"), ItemT::new("MANA_SPRING")), Some(ItemT::new("HAND_OF_THE_JUSTICIAR")));
    assert_eq!(get_recipe(ItemT::new("MANA_SPRING"), ItemT::new("MANA_SPRING")), Some(ItemT::new("AZURE_CHARM")));

    // Display names are originals, not auto-battler item names.
    let gp = params();
    let name_of = |it: ItemT| gp.item_definitions[&it].name.clone();
    assert_eq!(name_of(ItemT::new("WARRIORS_BLADE")), "Warrior's Blade");
    assert_eq!(name_of(ItemT::new("KINGSBANE")), "Kingsbane");
    assert_eq!(name_of(ItemT::new("QUICKBLADE_GLOVES")), "Quickblade Gloves");
    assert_eq!(name_of(ItemT::new("LIMITLESS_EDGE")), "Limitless Edge");
    for banned in ["Limitless Edge", "Crimson Lifeblade", "Rebirth Plate", "Warrior's Blade", "Archmage Rod"] {
        assert!(
            gp.item_definitions.values().all(|d| d.name != banned),
            "auto-battler name {banned} still in use"
        );
    }

    // Crit items feed the live crit getters (combat rolls + spell crits).
    let u = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let base_rate = u.borrow().get_crit_rate();
    let base_dmg = u.borrow().get_crit_dmg();
    u.borrow_mut()
        .equipped_items
        .push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("LIMITLESS_EDGE")))));
    let b = u.borrow();
    assert!((b.get_crit_rate() - (base_rate + 0.35)).abs() < 1e-9, "crit rate {}", b.get_crit_rate());
    // Current Limitless Edge has no crit-damage stat (only spell-crit; Extra
    // spell-crit's +10% crit damage applies when a second spell-crit is held).
    assert!((b.get_crit_dmg() - base_dmg).abs() < 1e-9, "crit dmg {}", b.get_crit_dmg());
}

#[test]
fn item_kingsbane_passive_attack_amp() {
    let gp = params();
    let (warrior, _dummy, mut engine) = item_warrior_vs_dummy(gp.clone(), microautochess::items::ItemType::new("KINGSBANE"), false, false);
    let base = gp.units[&UnitType::new("WARRIOR")].base_stats.basic_ad; // 65
    engine.simulate_combat_max(60);
    // Kingsbane: +60 AD additive, then 15 additional AD from all sources
    // (multiplicative).
    let want = base * 1.6 * 1.15;
    let got = warrior.borrow().get_attack_damage();
    assert!((got - want).abs() < 1e-6, "attack {got} want {want}");
    assert_eq!(
        warrior.borrow().active_status_effects.iter().filter(|e| e.name.starts_with("Item:KINGSBANE")).count(),
        0,
        "no item buffs expected"
    );
}

#[test]
fn item_furybrand_periodic_attack_speed_ramp() {
    let gp = params();
    let (warrior, _dummy, mut engine) =
        item_warrior_vs_dummy(gp.clone(), microautochess::items::ItemType::new("FURYBRAND"), false, false);
    engine.simulate_combat_max(150);
    let stacks: i32 = warrior
        .borrow()
        .active_status_effects
        .iter()
        .filter(|e| e.name.starts_with("Item:FURYBRAND:0:0"))
        .map(|e| e.stack_count)
        .sum();
    assert!(stacks >= 5, "periodic stacks={stacks}");
    assert!(warrior.borrow().get_attack_speed() > 1.3, "as={}", warrior.borrow().get_attack_speed());
}

#[test]
fn item_special_effects_are_config_driven() {
    use microautochess::items::{
        CauseKind, CauseSpec, EffectKind, EffectSpec, ItemSpecialEffect,
    };
    use microautochess::types::StatType;
    // The Warrior's Blade definition's custom effect grants +5 AD per basic attack,
    // capped at 2 stacks. The engine must honor the config, not hardcoded
    // behavior.
    let mut g = GameParams::default();
    g.item_definitions
        .get_mut(&microautochess::items::ItemType::new("WARRIORS_BLADE"))
        .unwrap()
        .special_effects = vec![ItemSpecialEffect {
        cause: CauseSpec { kind: CauseKind::BASIC_ATTACK, ..Default::default() },
        effects: vec![EffectSpec {
            kind: EffectKind::GAIN_STAT,
            stat: Some(StatType::AD),
            value: 5.0,
            max_stacks: 2,
            ..Default::default()
        }],
        ..Default::default()
    }];
    let gp = Rc::new(g);
    let (warrior, _dummy, mut engine) =
        item_warrior_vs_dummy(gp.clone(), microautochess::items::ItemType::new("WARRIORS_BLADE"), false, false);
    engine.simulate_combat_max(200);
    let stacks: i32 = warrior
        .borrow()
        .active_status_effects
        .iter()
        .filter(|e| e.name.starts_with("Item:WARRIORS_BLADE:0:0"))
        .map(|e| e.stack_count)
        .sum();
    assert_eq!(stacks, 2, "custom effect stacks capped at maxStacks=2");
    // B.F. Sword grants +10 AD; the custom effect adds two +5 AD stacks
    // -> AD 120, attack damage 65 * 120 / 100 = 78.
    let got = warrior.borrow().get_attack_damage();
    assert!((got - 78.0).abs() < 1e-9, "attack {got} want 78");
}

#[test]
fn item_special_effect_default_duration_applies_to_zero_duration_effect() {
    use microautochess::items::{
        CauseKind, CauseSpec, EffectKind, EffectSpec, ItemSpecialEffect, ItemType as ItemT,
    };
    use microautochess::types::StatusTag;
    let mut g = GameParams::default();
    g.item_definitions
        .get_mut(&ItemT::new("WARRIORS_BLADE"))
        .unwrap()
        .special_effects = vec![ItemSpecialEffect {
        cause: CauseSpec { kind: CauseKind::PASSIVE, ..Default::default() },
        effects: vec![EffectSpec {
            kind: EffectKind::CC_IMMUNE,
            duration_secs: 0.0,
            ..Default::default()
        }],
        duration_secs: 2.0,
        ..Default::default()
    }];
    let gp = Rc::new(g);
    let (warrior, _dummy, _engine) =
        item_warrior_vs_dummy(gp.clone(), ItemT::new("WARRIORS_BLADE"), false, false);
    let w = warrior.borrow();
    let cc = w
        .active_status_effects
        .iter()
        .find(|e| e.has_tag(StatusTag::Unstoppable))
        .expect("passive CC_IMMUNE applied at combat setup");
    assert_eq!(cc.remaining_duration, 20, "2s at 10 FPS");
    assert_eq!(cc.total_duration, 20);
}

#[test]
fn item_thornplate_reflects_damage_taken() {
    let gp = params();
    // Defender (P2 dummy, attack 0) holds Thornplate; the P1 attacker's
    // hits must produce reflected "Item:THORNPLATE" damage events.
    let (attacker, dummy, mut engine) =
        item_warrior_vs_dummy(gp.clone(), microautochess::items::ItemType::new("THORNPLATE"), true, true);
    let attacker_id = attacker.borrow().id;
    let dummy_id = dummy.borrow().id;
    engine.simulate_combat_max(120);
    let reflected = engine
        .combat_log
        .borrow()
        .iter()
        .filter(|e| {
            e.event_type == microautochess::types::CombatEventType::DAMAGE_DEALT
                && e.spell_name.as_deref().map(|s| s.starts_with("Item:THORNPLATE")).unwrap_or(false)
                && e.source.as_ref().map(|s| s.borrow().id) == Some(dummy_id)
                && e.target.as_ref().map(|t| t.borrow().id) == Some(attacker_id)
                && e.damage > 0.0
        })
        .count();
    assert!(reflected >= 1, "expected reflected damage events, got {reflected}");
}

#[test]
fn item_exact_mechanics_conditional_attack_dr_burn_and_decay() {
    use microautochess::items::{Item, ItemType as ItemT};
    use microautochess::types::CombatEventType;
    let gp = params();

    // Ironheart Amulet: 5% durability, 15% while above 50% health (live).
    let u = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    u.borrow_mut()
        .equipped_items
        .push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("IRONHEART_AMULET")))));
    let full = u.borrow().get_max_health();
    u.borrow_mut().current_health = full;
    assert!((u.borrow().get_damage_reduction() - 0.15).abs() < 1e-9, "dr above 50%: {}", u.borrow().get_damage_reduction());
    u.borrow_mut().current_health = full * 0.4;
    assert!((u.borrow().get_damage_reduction() - 0.05).abs() < 1e-9, "dr below 50%: {}", u.borrow().get_damage_reduction());

    // Thornplate: attack-only reduction 5% (defender, attack 0).
    let (attacker, defender, mut engine) =
        item_warrior_vs_dummy(gp.clone(), ItemT::new("THORNPLATE"), true, true);
    assert!((defender.borrow().get_attack_damage_reduction() - 0.05).abs() < 1e-9);
    engine.simulate_combat_max(5);
    // Direct non-attack damage is NOT reduced by attack DR: compare spell-like
    // damage against formula without attack DR.
    let dmg = microautochess::status::Damage {
        value: 100.0,
        frame_number: engine.frame_number,
        dmg_type: Some(microautochess::types::DamageType::TRUE),
        ..microautochess::status::Damage::new(100.0, engine.frame_number)
    };
    let hp_before = defender.borrow().current_health;
    microautochess::unit::Unit::take_damage(&defender, dmg, None, "TestSpell");
    let lost = hp_before - defender.borrow().current_health;
    assert!((lost - 100.0).abs() < 1e-6, "true spell damage bypasses attack DR: lost {lost}");
    let _ = attacker;
    let _ = engine;

    // Sterak-style shield decay: 40% max HP decaying linearly over 4s.
    let u2 = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let mh = u2.borrow().get_max_health();
    let mut shield = microautochess::status::StatusEffect::create_shield_decaying("decay", 1, Team::TEAM_1, mh * 0.40, 40);
    let mut rng = microautochess::rng::DeterministicRandom::new(1);
    for _ in 0..20 {
        shield.tick(&u2, 0, &mut rng);
    }
    assert!((shield.shield_amount - mh * 0.40 * 0.5).abs() < mh * 0.01, "decayed shield {}", shield.shield_amount);

    // Burn: 1% max HP per second as TRUE damage for 10 seconds (Brandbow style).
    let u3 = microautochess::unit::Unit::new(UnitType::new("TANK"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let mh3 = u3.borrow().get_max_health();
    let mut burn = microautochess::status::StatusEffect::create_do_t(
        "Item:TEST:burn", 99, Team::TEAM_2, 0.01 * mh3, microautochess::types::DamageType::TRUE,
        100, 10, None, false, 0.0, 1.0,
    );
    let mut rng = microautochess::rng::DeterministicRandom::new(2);
    for _ in 0..10 {
        burn.tick(&u3, 10, &mut rng);
    }
    let lost3 = mh3 - u3.borrow().current_health;
    assert!((lost3 - 0.01 * mh3).abs() < 1e-3, "1s burn tick = 1% max HP true: lost {lost3}");
    let _ = CombatEventType::DAMAGE_DEALT;
}

#[test]
fn non_stacking_debuffs_use_highest_value_and_tick_down_independently() {
    use microautochess::status::StatusEffect;
    use microautochess::types::{DamageType, StatType, StatusTag};

    let gp = params();
    let mut rng = microautochess::rng::DeterministicRandom::new(77);

    // Armor (Sunder) and Magic Resist (Shred) percentage reductions: only
    // the strongest applies, but all sources tick down; weaker ones take
    // over once the stronger source expires.
    let u = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let base_def = u.borrow().get_defense();
    let base_res = u.borrow().get_resistance();
    let make_pct = |name: &str, stat: StatType, value: f64, duration: i32, tag: StatusTag| {
        let mut e = StatusEffect::create_stat_buff(name, -99, Team::TEAM_2, stat, value, duration, true, true);
        e.add_tags(&[StatusTag::Debuff, StatusTag::StatBuff, tag]);
        e
    };
    u.borrow_mut().active_status_effects.push(make_pct("sunder-strong", StatType::DEFENSE, -0.30, 5, StatusTag::Sunder));
    u.borrow_mut().active_status_effects.push(make_pct("sunder-weak", StatType::DEFENSE, -0.20, 10, StatusTag::Sunder));
    u.borrow_mut().active_status_effects.push(make_pct("shred-strong", StatType::RESISTANCE, -0.40, 5, StatusTag::Shred));
    u.borrow_mut().active_status_effects.push(make_pct("shred-weak", StatType::RESISTANCE, -0.25, 10, StatusTag::Shred));
    assert!((u.borrow().get_defense() - base_def * 0.70).abs() < 1e-9, "highest sunder: {}", u.borrow().get_defense());
    assert!((u.borrow().get_resistance() - base_res * 0.60).abs() < 1e-9, "highest shred: {}", u.borrow().get_resistance());

    for _ in 0..5 {
        microautochess::unit::Unit::tick_status_effects(&u, 0, &mut rng);
    }
    assert!((u.borrow().get_defense() - base_def * 0.80).abs() < 1e-9, "weaker sunder takes over: {}", u.borrow().get_defense());
    assert!((u.borrow().get_resistance() - base_res * 0.75).abs() < 1e-9, "weaker shred takes over: {}", u.borrow().get_resistance());
    for _ in 0..5 {
        microautochess::unit::Unit::tick_status_effects(&u, 0, &mut rng);
    }
    assert!((u.borrow().get_defense() - base_def).abs() < 1e-9);
    assert!((u.borrow().get_resistance() - base_res).abs() < 1e-9);

    // Wound: highest active healing reduction applies; weaker wounds remain
    // and take over when the stronger expires.
    let u2 = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let mut w_strong = StatusEffect::create_stat_buff("w-strong", -99, Team::TEAM_2, StatType::WOUND, 0.33, 5, false, true);
    w_strong.add_tags(&[StatusTag::Wound]);
    let mut w_weak = StatusEffect::create_stat_buff("w-weak", -99, Team::TEAM_2, StatType::WOUND, 0.20, 10, false, true);
    w_weak.add_tags(&[StatusTag::Wound]);
    u2.borrow_mut().active_status_effects.push(w_strong);
    u2.borrow_mut().active_status_effects.push(w_weak);
    assert!((u2.borrow().get_wound_reduction() - 0.33).abs() < 1e-9);
    for _ in 0..5 {
        microautochess::unit::Unit::tick_status_effects(&u2, 0, &mut rng);
    }
    assert!((u2.borrow().get_wound_reduction() - 0.20).abs() < 1e-9, "weaker wound takes over: {}", u2.borrow().get_wound_reduction());
    for _ in 0..5 {
        microautochess::unit::Unit::tick_status_effects(&u2, 0, &mut rng);
    }
    assert!(u2.borrow().get_wound_reduction().abs() < 1e-9);

    // Burn: only the strongest active burn deals damage per tick; all burns
    // count down, and the weaker burn deals damage once the strong expires.
    let u3 = microautochess::unit::Unit::new(UnitType::new("TANK"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let max_hp = u3.borrow().get_max_health();
    let b_strong = StatusEffect::create_do_t(
        "burn-strong", -99, Team::TEAM_2, 50.0, DamageType::TRUE, 5, 1, None, false, 0.0, 1.0,
    )
    .with_tags(&[StatusTag::Burn]);
    let b_weak = StatusEffect::create_do_t(
        "burn-weak", -99, Team::TEAM_2, 20.0, DamageType::TRUE, 10, 1, None, false, 0.0, 1.0,
    )
    .with_tags(&[StatusTag::Burn]);
    u3.borrow_mut().active_status_effects.push(b_strong);
    u3.borrow_mut().active_status_effects.push(b_weak);
    for _ in 0..10 {
        microautochess::unit::Unit::tick_status_effects(&u3, 0, &mut rng);
    }
    let lost = max_hp - u3.borrow().current_health;
    assert!((lost - (5.0 * 50.0 + 5.0 * 20.0)).abs() < 1e-6, "burn highest-only total damage: {lost}");
}

#[test]
fn gargoyle_stoneplate_recalculates_every_frame() {
    use microautochess::items::{CauseKind, ItemType as ItemT};
    let gp = params();
    let def = &gp.item_definitions[&ItemT::new("STONEWARD_AEGIS")];
    assert_eq!(def.special_effects[0].cause.kind, CauseKind::EVERY_FRAME);
    let (holder, dummy, mut engine) =
        item_warrior_vs_dummy(gp.clone(), ItemT::new("STONEWARD_AEGIS"), false, false);
    let base_def = gp.units[&UnitType::new("WARRIOR")].base_stats.defense + 25.0;
    let base_res = gp.units[&UnitType::new("WARRIOR")].base_stats.resistance + 25.0;
    assert!((holder.borrow().get_defense() - base_def).abs() < 1e-9);

    // As soon as an enemy is targeting the holder, the next engine frame
    // applies +10 Defense/+10 Resistance per targeting enemy.
    dummy.borrow_mut().current_target = Some(Rc::downgrade(&holder));
    engine.execute_delayed_frame();
    assert!((holder.borrow().get_defense() - (base_def + 10.0)).abs() < 1e-9, "def {}", holder.borrow().get_defense());
    assert!((holder.borrow().get_resistance() - (base_res + 10.0)).abs() < 1e-9, "res {}", holder.borrow().get_resistance());

    // Removing the targeting enemy recalculates on the very next engine
    // frame rather than waiting for a periodic interval.
    dummy.borrow_mut().current_target = None;
    engine.execute_delayed_frame();
    assert!((holder.borrow().get_defense() - base_def).abs() < 1e-9, "def after untarget {}", holder.borrow().get_defense());
    assert!((holder.borrow().get_resistance() - base_res).abs() < 1e-9, "res after untarget {}", holder.borrow().get_resistance());
}

#[test]
fn health_pct_thresholds_compare_against_max_hp_times_pct() {
    use microautochess::items::{Item, ItemType as ItemT};
    let gp = params();

    // Config explicitly selects HEALTH for all above/below thresholds.
    let steadfast_cb = &gp.item_definitions[&ItemT::new("IRONHEART_AMULET")].conditional_bonuses[0];
    let above = steadfast_cb.above.as_ref().expect("above threshold");
    assert_eq!(above.stat, microautochess::types::StatType::HEALTH);
    assert_eq!(above.pct, 0.5);
    let hoj_below = &gp.item_definitions[&ItemT::new("HAND_OF_THE_JUSTICIAR")].conditional_bonuses[2]
        .below
        .as_ref()
        .expect("below threshold");
    assert_eq!(hoj_below.stat, microautochess::types::StatType::HEALTH);
    assert_eq!(hoj_below.pct, 0.5);
    let blood_below = gp.item_definitions[&ItemT::new("CRIMSON_LIFEBLADE")].special_effects[0]
        .cause
        .below
        .as_ref()
        .expect("cause below threshold");
    assert_eq!(blood_below.stat, microautochess::types::StatType::HEALTH);
    assert_eq!(blood_below.pct, 0.5);
    assert!(microautochess::items::describe_special_effects(&gp.item_definitions[&ItemT::new("CRIMSON_LIFEBLADE")])
        .iter()
        .any(|l| l.contains("When damaged below 50% Health")));

    // Thresholds reject non-HEALTH selectors and out-of-range pct.
    let mut bad_selector = GameParams::default();
    bad_selector
        .item_definitions
        .get_mut(&ItemT::new("IRONHEART_AMULET"))
        .unwrap()
        .conditional_bonuses[0]
        .above
        .as_mut()
        .unwrap()
        .stat = microautochess::types::StatType::DEFENSE;
    assert!(bad_selector.validate().is_err());
    let mut bad_pct = GameParams::default();
    bad_pct
        .item_definitions
        .get_mut(&ItemT::new("CRIMSON_LIFEBLADE"))
        .unwrap()
        .special_effects[0]
        .cause
        .below
        .as_mut()
        .unwrap()
        .pct = 1.5;
    assert!(bad_pct.validate().is_err());

    // Ironheart Amulet: max HP includes the item's +250 Health; the explicit
    // threshold `above: {stat: HEALTH, pct: 0.5}` means above max HP * 0.5
    // = above 725 HP on a 1450 HP Warrior.
    let u = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    u.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("IRONHEART_AMULET")))));
    let mh = u.borrow().get_max_health();
    assert!((mh - 1450.0).abs() < 1e-9, "max hp {mh}");
    u.borrow_mut().current_health = mh * 0.5;
    assert!((u.borrow().get_damage_reduction() - 0.05).abs() < 1e-9);
    u.borrow_mut().current_health = mh * 0.5 + 0.01;
    assert!((u.borrow().get_damage_reduction() - 0.15).abs() < 1e-9);
    u.borrow_mut().current_health = mh * 0.5 - 0.01;
    assert!((u.borrow().get_damage_reduction() - 0.05).abs() < 1e-9);

    // Hand of the Justiciar: explicit HEALTH above/below 0.5 compare against max HP * 0.5.
    let h = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let base_atk = h.borrow().get_attack_damage();
    h.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("HAND_OF_THE_JUSTICIAR")))));
    let h_mh = h.borrow().get_max_health();
    h.borrow_mut().current_health = h_mh * 0.5 + 0.01;
    assert!((h.borrow().get_attack_damage() - base_atk * 1.30).abs() < 1e-9);
    // Warrior is a Fighter with 10% built-in omnivamp; Hand of the Justiciar adds 12%.
    assert!((h.borrow().get_life_steal() - 0.22).abs() < 1e-9);
    h.borrow_mut().current_health = h_mh * 0.5 - 0.01;
    assert!((h.borrow().get_attack_damage() - base_atk * 1.15).abs() < 1e-9);
    assert!((h.borrow().get_life_steal() - 0.34).abs() < 1e-9);
}

#[test]
fn sunder_shred_item_effects_store_non_stacking_percent_debuffs() {
    use microautochess::items::ItemType as ItemT;
    use microautochess::types::StatusTag;
    let gp = params();

    // Gloomshroud continuous Sunder aura: -30% Defense (not flat -30% of current).
    let (holder, dummy, mut engine) = item_warrior_vs_dummy(gp.clone(), ItemT::new("GLOOMSHROUD"), false, false);
    let base_def = gp.units[&UnitType::new("WARRIOR")].base_stats.defense;
    engine.simulate_combat_max(6);
    let (sunder_val, sunder_source) = {
        let b = dummy.borrow();
        let eff = b
            .active_status_effects
            .iter()
            .find(|e| e.has_tag(StatusTag::Sunder))
            .expect("Gloomshroud should apply Sunder to nearby enemy");
        (eff.buff_value, eff.source_unit_id)
    };
    assert!((sunder_val + 0.30).abs() < 1e-12, "stores percentage value, got {sunder_val}");
    assert!((dummy.borrow().get_defense() - base_def * 0.70).abs() < 1e-9, "defense {}", dummy.borrow().get_defense());
    assert_eq!(sunder_source, holder.borrow().id);

    // Storm Idol continuous Shred aura: -30% Resistance.
    let (_holder2, dummy2, mut engine2) = item_warrior_vs_dummy(gp.clone(), ItemT::new("STORM_IDOL"), false, false);
    let base_res = gp.units[&UnitType::new("WARRIOR")].base_stats.resistance;
    engine2.simulate_combat_max(6);
    let shred_val = {
        let b = dummy2.borrow();
        let eff2 = b
            .active_status_effects
            .iter()
            .find(|e| e.has_tag(StatusTag::Shred))
            .expect("Storm Idol should apply Shred to nearby enemy");
        eff2.buff_value
    };
    assert!((shred_val + 0.30).abs() < 1e-12, "stores percentage value, got {shred_val}");
    assert!((dummy2.borrow().get_resistance() - base_res * 0.70).abs() < 1e-9, "resistance {}", dummy2.borrow().get_resistance());
}

#[test]
fn auras_apply_each_frame_and_use_configured_aura_range() {
    use microautochess::items::{CauseKind, EffectTarget, ItemType as ItemT};
    use microautochess::types::StatusTag;
    let gp = params();
    let def = &gp.item_definitions[&ItemT::new("GLOOMSHROUD")];
    assert_eq!(def.special_effects[1].cause.kind, CauseKind::AURA);
    assert_eq!(def.special_effects[1].effects[0].target, EffectTarget::ENEMIES_IN_AURA);
    assert_eq!(def.special_effects[1].effects[0].aura_range, 2.0);

    // Adjacent enemy is Sundered immediately on the first engine frame.
    let (holder, dummy, mut engine) =
        item_warrior_vs_dummy(gp.clone(), ItemT::new("GLOOMSHROUD"), false, false);
    let base_def = gp.units[&UnitType::new("WARRIOR")].base_stats.defense;
    engine.execute_delayed_frame();
    assert!(dummy.borrow().active_status_effects.iter().any(|e| e.has_tag(StatusTag::Sunder) && e.has_tag(StatusTag::Aura)));
    assert!((dummy.borrow().get_defense() - base_def * 0.70).abs() < 1e-9);

    // Moving out of aura range removes the aura effect on the next frame.
    dummy.borrow_mut().position = Some((0, 0));
    engine.execute_delayed_frame();
    assert!(!dummy.borrow().active_status_effects.iter().any(|e| e.has_tag(StatusTag::Sunder)));
    assert!((dummy.borrow().get_defense() - base_def).abs() < 1e-9);
    let _ = holder;

    // Radius comes from config, not a hardcoded enum: 0.5 hexes does not
    // affect an adjacent enemy (distance 1), while 2 hexes does.
    let mut custom = GameParams::default();
    let aura_effect = &mut custom
        .item_definitions
        .get_mut(&ItemT::new("GLOOMSHROUD"))
        .unwrap()
        .special_effects[1]
        .effects[0];
    aura_effect.aura_range = 0.5;
    assert!(custom.validate().is_ok());
    let (_h, dummy_custom, mut engine_custom) =
        item_warrior_vs_dummy(Rc::new(custom), ItemT::new("GLOOMSHROUD"), false, false);
    engine_custom.execute_delayed_frame();
    assert!(!dummy_custom.borrow().active_status_effects.iter().any(|e| e.has_tag(StatusTag::Sunder)));

    // Aura targets require a positive configurable range.
    let mut bad = GameParams::default();
    bad.item_definitions
        .get_mut(&ItemT::new("GLOOMSHROUD"))
        .unwrap()
        .special_effects[1]
        .effects[0]
        .aura_range = 0.0;
    assert!(bad.validate().is_err());
}

#[test]
fn ionic_spark_deals_mana_spent_damage_to_all_enemies_within_two_hexes() {
    use microautochess::combat::PlannedAction;
    use microautochess::items::{EffectTarget, Item, ItemType as ItemT};
    use microautochess::types::{CombatAction, CombatEventType};
    let gp = params();
    let def = &gp.item_definitions[&ItemT::new("STORM_IDOL")];
    let zap = &def.special_effects[1].effects[0];
    assert_eq!(def.special_effects[0].cause.kind, microautochess::items::CauseKind::AURA);
    assert_eq!(zap.target, EffectTarget::ENEMIES_IN_AURA);
    assert_eq!(zap.aura_range, 2.0);
    assert!(zap.use_mana_spent);
    let lines = microautochess::items::describe_special_effects(def);
    assert!(lines.iter().any(|l| l.contains("Aura") && l.contains("30% Resistance") && l.contains("within 2 hexes")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("150% of mana spent") && l.contains("enemies within 2 hexes")), "{lines:?}");

    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let holder = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    holder
        .borrow_mut()
        .equipped_items
        .push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("STORM_IDOL")))));
    let caster = microautochess::unit::Unit::new(UnitType::new("MAGE"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    let near_enemy = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    let far_enemy = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    for (u, pos, owner) in [
        (holder.clone(), (3, 3), &p1),
        (caster.clone(), (3, 4), &p2),
        (near_enemy.clone(), (4, 3), &p2),
        (far_enemy.clone(), (0, 0), &p2),
    ] {
        owner.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
        board.borrow_mut().place_board_unit(&u, pos);
    }
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let mut engine = CombatEngine::new(board, p1, p2, Some(11), None, Some(gp.clone()));

    // Queue a cast whose recorded mana spent (40) differs from the caster's
    // max mana (50) to verify damage uses the cast's mana spent value.
    let mut cast = PlannedAction::new(caster.clone(), CombatAction::CAST_SPELL);
    cast.target = Some(holder.clone());
    cast.resolution_frame = 1;
    cast.mana_spent = 40.0;
    engine.action_queue.push(cast);
    engine.execute_delayed_frame();

    let events: Vec<(i32, f64)> = engine
        .combat_log
        .borrow()
        .iter()
        .filter(|e| {
            e.event_type == CombatEventType::DAMAGE_DEALT
                && e.spell_name.as_deref() == Some("Item:STORM_IDOL")
        })
        .map(|e| (e.target.as_ref().map(|t| t.borrow().id).unwrap_or(-1), e.raw_damage))
        .collect();
    let caster_id = caster.borrow().id;
    let near_id = near_enemy.borrow().id;
    let far_id = far_enemy.borrow().id;
    assert_eq!(events.iter().filter(|(id, _)| *id == caster_id).count(), 1, "{events:?}");
    assert_eq!(events.iter().filter(|(id, _)| *id == near_id).count(), 1, "{events:?}");
    assert_eq!(events.iter().filter(|(id, _)| *id == far_id).count(), 0, "{events:?}");
    for (_, raw) in &events {
        assert!((raw - 1.5 * 40.0).abs() < 1e-9, "zap raw damage {raw}");
    }
}

#[test]
fn effect_role_filters_are_config_lists_not_hardcoded_presets() {
    use microautochess::items::{Item, ItemType as ItemT};
    let gp = params();
    let def = &gp.item_definitions[&ItemT::new("SHIFTING_HELM")];
    let effects = &def.special_effects[0].effects;
    assert_eq!(effects[0].roles, vec!["TANK".to_string(), "FIGHTER".to_string()]);
    assert!(effects[0].exclude_roles.is_empty());
    assert_eq!(effects[2].exclude_roles, vec!["TANK".to_string(), "FIGHTER".to_string()]);
    assert!(effects[2].roles.is_empty());
    let lines = microautochess::items::describe_special_effects(def);
    assert!(lines.iter().any(|l| l.contains("30 Defense") && l.contains("requires role: TANK or FIGHTER")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("+10 AD") && l.contains("excluding role: TANK, FIGHTER")), "{lines:?}");

    let setup = |ut: UnitType, gp: Rc<GameParams>| {
        let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
        let p1 = Player::new(1, Team::TEAM_1, gp.clone());
        let p2 = Player::new(2, Team::TEAM_2, gp.clone());
        let u = microautochess::unit::Unit::new(ut, UnitRarity::COMMON, Team::TEAM_1, gp.clone());
        u.borrow_mut()
            .equipped_items
            .push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("SHIFTING_HELM")))));
        p1.borrow_mut().units_on_board.insert((3, 3), Some(u.clone()));
        board.borrow_mut().place_board_unit(&u, (3, 3));
        let dummy = microautochess::unit::Unit::new(UnitType::new("TANK"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
        p2.borrow_mut().units_on_board.insert((3, 4), Some(dummy.clone()));
        board.borrow_mut().place_board_unit(&dummy, (3, 4));
        board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
        board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
        let _engine = CombatEngine::new(board, p1, p2, Some(3), None, Some(gp));
        u
    };

    // Default config: Warrior (FIGHTER) gets 30 def/res; Mage (CASTER) gets +10 AD/SP.
    let warrior = setup(UnitType::new("WARRIOR"), gp.clone());
    let w = warrior.borrow();
    assert!((w.get_defense() - 70.0).abs() < 1e-9, "warrior def {}", w.get_defense());
    assert!((w.get_resistance() - 90.0).abs() < 1e-9, "warrior res {}", w.get_resistance());
    assert!((w.get_attack_damage() - 65.0).abs() < 1e-9, "warrior atk {}", w.get_attack_damage());
    assert!((w.get_spell_power() - 100.0).abs() < 1e-9);
    drop(w);
    let mage = setup(UnitType::new("MAGE"), gp.clone());
    let m = mage.borrow();
    assert!((m.get_defense() - 20.0).abs() < 1e-9, "mage def {}", m.get_defense());
    assert!((m.get_resistance() - 40.0).abs() < 1e-9, "mage res {}", m.get_resistance());
    assert!((m.get_attack_damage() - 44.0).abs() < 1e-9, "mage atk {}", m.get_attack_damage());
    assert!((m.get_ad() - 110.0).abs() < 1e-9);
    assert!((m.get_spell_power() - 110.0).abs() < 1e-9);
    drop(m);

    // Editing config role lists changes exactly which units are affected.
    let mut custom = GameParams::default();
    let effects = &mut custom
        .item_definitions
        .get_mut(&ItemT::new("SHIFTING_HELM"))
        .unwrap()
        .special_effects[0]
        .effects;
    effects[0].roles = vec!["CASTER".into()];
    effects[2].exclude_roles = vec!["CASTER".into()];
    let custom = Rc::new(custom);
    let warrior2 = setup(UnitType::new("WARRIOR"), custom.clone());
    let w2 = warrior2.borrow();
    assert!((w2.get_defense() - 40.0).abs() < 1e-9, "custom warrior def {}", w2.get_defense());
    assert!((w2.get_attack_damage() - 71.5).abs() < 1e-9, "custom warrior atk {}", w2.get_attack_damage());
    drop(w2);
    let mage2 = setup(UnitType::new("MAGE"), custom.clone());
    let m2 = mage2.borrow();
    assert!((m2.get_defense() - 50.0).abs() < 1e-9, "custom mage def {}", m2.get_defense());
    assert!((m2.get_attack_damage() - 40.0).abs() < 1e-9, "custom mage atk {}", m2.get_attack_damage());
}

#[test]
fn duplicate_spell-crit_crit_damage_is_config_driven() {
    use microautochess::items::{Item, ItemType as ItemT};
    let gp = params();
    let setup = |second: Option<ItemT>| {
        let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
        let p1 = Player::new(1, Team::TEAM_1, gp.clone());
        let p2 = Player::new(2, Team::TEAM_2, gp.clone());
        let u = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
        u.borrow_mut()
            .equipped_items
            .push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("LIMITLESS_EDGE")))));
        if let Some(second) = second {
            u.borrow_mut()
                .equipped_items
                .push(Rc::new(std::cell::RefCell::new(Item::new(second))));
        }
        p1.borrow_mut().units_on_board.insert((3, 3), Some(u.clone()));
        board.borrow_mut().place_board_unit(&u, (3, 3));
        let dummy = microautochess::unit::Unit::new(UnitType::new("TANK"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
        p2.borrow_mut().units_on_board.insert((3, 4), Some(dummy.clone()));
        board.borrow_mut().place_board_unit(&dummy, (3, 4));
        board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
        board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
        let _engine = CombatEngine::new(board, p1, p2, Some(3), None, Some(gp.clone()));
        let crit_dmg = u.borrow().get_crit_dmg();
        crit_dmg
    };
    let one = setup(None);
    let two = setup(Some(ItemT::new("LIMITLESS_EDGE")));
    assert!((two - one - 0.10).abs() < 1e-9, "one spell-crit {one}, two {two}");
    // Config value drives the duplicate-source crit damage bonus.
    let custom = GameParams::default();
    let mut g = custom.clone_params();
    for effect in &mut g
        .item_definitions
        .get_mut(&ItemT::new("LIMITLESS_EDGE"))
        .unwrap()
        .special_effects[0]
        .effects
    {
        if effect.kind == microautochess::items::EffectKind::ENABLE_SPELL_CRIT {
            effect.value = 0.25;
        }
    }
    let custom = Rc::new(g);
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, custom.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, custom.clone());
    let p2 = Player::new(2, Team::TEAM_2, custom.clone());
    let u = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, custom.clone());
    for _ in 0..2 {
        u.borrow_mut()
            .equipped_items
            .push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("LIMITLESS_EDGE")))));
    }
    p1.borrow_mut().units_on_board.insert((3, 3), Some(u.clone()));
    board.borrow_mut().place_board_unit(&u, (3, 3));
    let dummy = microautochess::unit::Unit::new(UnitType::new("TANK"), UnitRarity::COMMON, Team::TEAM_2, custom.clone());
    p2.borrow_mut().units_on_board.insert((3, 4), Some(dummy.clone()));
    board.borrow_mut().place_board_unit(&dummy, (3, 4));
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let _engine = CombatEngine::new(board, p1, p2, Some(3), None, Some(custom.clone()));
    let base = custom.units[&UnitType::new("WARRIOR")].base_stats.crit_dmg;
    assert!((u.borrow().get_crit_dmg() - (base + 0.25)).abs() < 1e-9);
}

#[test]
fn unified_status_tags_cover_traits_and_configurable_item_tags() {
    use microautochess::items::{EffectSpec, ItemSpecialEffect};
    use microautochess::types::StatusTag;
    let gp = params();

    // Trait buffs are tagged Trait + Buff + StatBuff.
    let w = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let t = microautochess::unit::Unit::new(UnitType::new("TANK"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    microautochess::traits::apply_trait_bonuses(&[w.clone(), t.clone()], Team::TEAM_1, Some(&gp));
    let wb = w.borrow();
    let trait_eff = wb.active_status_effects.iter().find(|e| e.has_tag(StatusTag::Trait)).expect("trait buff");
    assert!(trait_eff.has_tag(StatusTag::Buff));
    assert!(trait_eff.has_tag(StatusTag::StatBuff));
    assert!(trait_eff.is_buff() && !trait_eff.is_debuff());

    // Item effects are tagged Item and honor configured tags on EffectSpec.
    let mut g = GameParams::default();
    let def = g.item_definitions.get_mut(&microautochess::items::ItemType::new("SOVEREIGN_GUARD")).unwrap();
    let fx: &mut ItemSpecialEffect = def
        .special_effects
        .iter_mut()
        .find(|fx| fx.effects.iter().any(|e| e.kind == microautochess::items::EffectKind::SHIELD_SELF))
        .expect("Sovereign Guard shield effect");
    let sh: &mut EffectSpec = fx.effects.iter_mut().find(|e| e.kind == microautochess::items::EffectKind::SHIELD_SELF).unwrap();
    sh.tags = vec![StatusTag::Burn];
    let gp2 = Rc::new(g);
    let (warrior, _dummy, _engine) =
        item_warrior_vs_dummy(gp2, microautochess::items::ItemType::new("SOVEREIGN_GUARD"), false, false);
    let wb = warrior.borrow();
    let shield = wb.active_status_effects.iter().find(|e| e.has_tag(StatusTag::Shield)).expect("item shield");
    assert!(shield.has_tag(StatusTag::Item));
    assert!(shield.has_tag(StatusTag::Buff));
    assert!(shield.has_tag(StatusTag::Burn), "configured tag merged: {:?}", shield.tags);
}

#[test]
fn untargetable_only_blocks_targeting_while_invulnerable_blocks_damage() {
    use microautochess::items::{EffectKind, ItemType as ItemT};
    use microautochess::status::{Damage, StatusEffect};
    use microautochess::types::{DamageType, StatusTag};
    let gp = params();
    let u = microautochess::unit::Unit::new(UnitType::new("TANK"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let mh = u.borrow().get_max_health();
    // Untargetable: damage still applies (DoTs, AoE spells, etc.).
    let untargetable = StatusEffect::create_untargetable("unt", 0, Team::TEAM_1, 50);
    assert!(untargetable.has_tag(StatusTag::Untargetable));
    u.borrow_mut().active_status_effects.push(untargetable);
    let dmg = Damage {
        value: 100.0,
        frame_number: 1,
        dmg_type: Some(DamageType::TRUE),
        ..Damage::new(100.0, 1)
    };
    let dealt = microautochess::unit::Unit::take_damage(&u, dmg.clone(), None, "AoE");
    assert!((dealt - 100.0).abs() < 1e-9, "untargetable still takes damage: {dealt}");
    assert!(u.borrow().current_health < mh);
    // Invulnerable: blocks all damage.
    let invuln = StatusEffect::create_invulnerable("inv", 0, Team::TEAM_1, 50);
    assert!(invuln.has_tag(StatusTag::Invulnerable));
    u.borrow_mut().active_status_effects.push(invuln);
    let hp_before = u.borrow().current_health;
    let blocked = microautochess::unit::Unit::take_damage(&u, dmg, None, "AoE");
    assert_eq!(blocked, 0.0, "invulnerable blocks damage");
    assert_eq!(u.borrow().current_health, hp_before);
    // Duskward Plate (Duskward Plate) now applies Invulnerable for 2s.
    let def = &gp.item_definitions[&ItemT::new("DUSKWARD_PLATE")];
    let fx = &def.special_effects[0];
    let inv = fx
        .effects
        .iter()
        .find(|e| e.kind == EffectKind::INVULNERABLE)
        .expect("Duskward Plate invulnerable effect");
    assert_eq!(inv.duration_secs, 2.0);
    assert!(fx.effects.iter().any(|e| e.kind == EffectKind::UNTARGETABLE));
}

#[test]
fn item_recipes_are_config_driven() {
    use microautochess::items::ItemType as ItemT;
    let mut gp = GameParams::default();
    let blade = ItemT::new("TEST_BLADE");
    let mut blade_def = gp.item_definitions[&ItemT::new("WARRIORS_BLADE")].clone();
    blade_def.item_type = blade;
    blade_def.name = "Test Blade".into();
    blade_def.order = Some(900);
    gp.item_definitions.insert(blade, blade_def);

    let edge = ItemT::new("TEST_EDGE");
    let mut edge_def = gp.item_definitions[&ItemT::new("KINGSBANE")].clone();
    edge_def.item_type = edge;
    edge_def.name = "Test Edge".into();
    edge_def.recipe = vec![blade, ItemT::new("WARRIORS_BLADE")];
    edge_def.order = Some(901);
    gp.item_definitions.insert(edge, edge_def);

    gp.validate().unwrap();
    assert_eq!(gp.get_recipe(blade, ItemT::new("WARRIORS_BLADE")), Some(edge));
    assert_eq!(gp.get_recipe(ItemT::new("WARRIORS_BLADE"), blade), Some(edge));
    assert!(gp.basic_item_types().contains(&blade));
    assert!(gp.combined_item_types().contains(&edge));
}

#[test]
fn item_stats_and_effects_match_auto_battler_item_wiki() {
    use microautochess::items::{Item, ItemType as ItemT};
    let gp = params();
    let defs = &gp.item_definitions;

    // Plain SP stat bonuses are additive; only Rabadon's passive
    // "additional SP from all sources" is multiplicative.
    for (it, def) in defs {
        for b in &def.bonuses {
            if b.stat == microautochess::types::StatType::SPELL_POWER && b.is_multiplicative {
                assert_eq!(*it, ItemT::new("DOOMSPIRE_CROWN"));
                assert_eq!(b.value, 15.0);
            }
        }
    }
    let deathblade = &defs[&ItemT::new("KINGSBANE")].bonuses;
    assert_eq!(deathblade.len(), 2);
    assert_eq!(deathblade[0].stat, microautochess::types::StatType::AD);
    assert_eq!(deathblade[0].value, 60.0);
    assert!(!deathblade[0].is_multiplicative);
    assert_eq!(deathblade[1].stat, microautochess::types::StatType::AD);
    assert_eq!(deathblade[1].value, 15.0);
    assert!(deathblade[1].is_multiplicative);
    // AD stat bonuses are additive points applied to the 100-scale AD stat,
    // which then modifies basicAD.
    let ab = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let base_attack = ab.borrow().get_attack_damage();
    ab.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("WARRIORS_BLADE")))));
    ab.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("WARRIORS_BLADE")))));
    assert!((ab.borrow().get_attack_damage() - base_attack * 1.2).abs() < 1e-9, "two swords additive: {}", ab.borrow().get_attack_damage());
    let db = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    db.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("WARRIORS_BLADE")))));
    db.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("KINGSBANE")))));
    assert!((db.borrow().get_attack_damage() - base_attack * 1.7 * 1.15).abs() < 1e-9, "sword + deathblade: {}", db.borrow().get_attack_damage());
    // Farshot (2) trait adds +20% additive Attack.
    let farshot = microautochess::unit::Unit::new(UnitType::new("ARCHER"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let forest = microautochess::unit::Unit::new(UnitType::new("FOREST_ARCHER"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let farshot_base = farshot.borrow().get_attack_damage();
    microautochess::traits::apply_trait_bonuses(&[farshot.clone(), forest.clone()], Team::TEAM_1, Some(&gp));
    let farshot_got = farshot.borrow().get_attack_damage();
    assert!((farshot_got - farshot_base * 1.2).abs() < 1e-9, "farshot trait: {farshot_got} want {}", farshot_base * 1.2);
    let u = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    u.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("ARCHMAGE_ROD")))));
    u.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("ARCHMAGE_ROD")))));
    assert!((u.borrow().get_spell_power() - 120.0).abs() < 1e-9, "SP additive: {}", u.borrow().get_spell_power());
    let u2 = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    u2.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("ARCHMAGE_ROD")))));
    u2.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("DOOMSPIRE_CROWN")))));
    assert!((u2.borrow().get_spell_power() - (100.0 + 10.0 + 60.0) * 1.15).abs() < 1e-9, "Rabadon multiplicative: {}", u2.borrow().get_spell_power());

    // Hand of the Justiciar: base 15 AD / 15 SP + 12% Omnivamp, doubled by health threshold.
    let hoj = &defs[&ItemT::new("HAND_OF_THE_JUSTICIAR")];
    let u3 = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let base_attack = u3.borrow().get_attack_damage();
    let base_sp = 100.0_f64;
    u3.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("HAND_OF_THE_JUSTICIAR")))));
    let mh = u3.borrow().get_max_health();
    u3.borrow_mut().current_health = mh;
    assert!((u3.borrow().get_attack_damage() - base_attack * 1.30).abs() < 1e-9, "HoJ above 50% AD: {}", u3.borrow().get_attack_damage());
    assert!((u3.borrow().get_spell_power() - base_sp * 1.30).abs() < 1e-9, "HoJ above 50% AP: {}", u3.borrow().get_spell_power());
    u3.borrow_mut().current_health = mh * 0.25;
    assert!((u3.borrow().get_attack_damage() - base_attack * 1.15).abs() < 1e-9, "HoJ below 50% AD: {}", u3.borrow().get_attack_damage());
    assert!((u3.borrow().get_spell_power() - base_sp * 1.15).abs() < 1e-9, "HoJ below 50% AP: {}", u3.borrow().get_spell_power());
    // Fighter role adds 10% built-in omnivamp on top of Hand of the Justiciar.
    assert!((u3.borrow().get_life_steal() - 0.34).abs() < 1e-9, "HoJ below 50% omnivamp: {}", u3.borrow().get_life_steal());
    u3.borrow_mut().current_health = mh;
    assert!((u3.borrow().get_life_steal() - 0.22).abs() < 1e-9, "HoJ above 50% omnivamp: {}", u3.borrow().get_life_steal());
    let _ = hoj;

    // Sovereign Guard has both passives: 20% healing/shielding amp + combat-start
    // 25% max-HP shield (the shield itself is amplified to 30% max HP).
    let cg = &defs[&ItemT::new("SOVEREIGN_GUARD")];
    assert_eq!(cg.special_effects.len(), 2);
    assert_eq!(cg.special_effects[0].cause.kind, microautochess::items::CauseKind::PASSIVE);
    assert_eq!(cg.special_effects[0].effects[0].stat, Some(microautochess::types::StatType::HEAL_AMP));
    assert_eq!(cg.special_effects[0].effects[0].value, 0.2);
    assert_eq!(cg.special_effects[1].effects[0].kind, microautochess::items::EffectKind::SHIELD_SELF);
    let cg_gp = gp.clone();
    let cg_unit = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, cg_gp.clone());
    cg_unit.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("SOVEREIGN_GUARD")))));
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, cg_gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, cg_gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, cg_gp.clone());
    p1.borrow_mut().units_on_board.insert((3, 3), Some(cg_unit.clone()));
    board.borrow_mut().place_board_unit(&cg_unit, (3, 3));
    let dummy = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_2, cg_gp.clone());
    p2.borrow_mut().units_on_board.insert((3, 4), Some(dummy.clone()));
    board.borrow_mut().place_board_unit(&dummy, (3, 4));
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let _cg_engine = CombatEngine::new(board, p1, p2, Some(3), None, Some(cg_gp.clone()));
    assert!((cg_unit.borrow().get_heal_amp() - 0.2).abs() < 1e-9);
    let cg_max_hp = cg_unit.borrow().get_max_health();
    let cg_shield: f64 = cg_unit
        .borrow()
        .active_status_effects
        .iter()
        .filter(|e| e.effect_type == microautochess::types::StatusEffectType::SHIELD)
        .map(|e| e.shield_amount)
        .sum();
    assert!((cg_shield - cg_max_hp * 0.25 * 1.2).abs() < 1e-6, "shield {cg_shield} max {cg_max_hp}");

    // Wyrmclaw Mantle has both passives: +6% max HP and a 2s/2.5%-max-HP heal.
    let dc = &defs[&ItemT::new("WYRMCLAW_MANTLE")];
    assert_eq!(dc.special_effects.len(), 2);
    assert_eq!(dc.special_effects[0].cause.kind, microautochess::items::CauseKind::PASSIVE);
    assert_eq!(dc.special_effects[1].cause.kind, microautochess::items::CauseKind::EVERY_N_SECONDS);
    assert_eq!(dc.special_effects[1].effects[0].kind, microautochess::items::EffectKind::HEAL_SELF);
    assert_eq!(dc.special_effects[1].effects[0].value_pct, 0.025);
    assert!(microautochess::items::describe_special_effects(dc)
        .iter()
        .any(|l| l.contains("Passive") && l.contains("+6% max Health")));
    assert!(microautochess::items::describe_special_effects(dc)
        .iter()
        .any(|l| l.contains("Every 2s") && l.contains("heal 2.5% of max HP")));
    let dc_gp = gp.clone();
    let dc_unit = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_1, dc_gp.clone());
    let dc_base_hp = dc_gp.units[&UnitType::new("WARRIOR")].base_stats.health;
    dc_unit.borrow_mut().equipped_items.push(Rc::new(std::cell::RefCell::new(Item::new(ItemT::new("WYRMCLAW_MANTLE")))));
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, dc_gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, dc_gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, dc_gp.clone());
    p1.borrow_mut().units_on_board.insert((3, 3), Some(dc_unit.clone()));
    board.borrow_mut().place_board_unit(&dc_unit, (3, 3));
    let dummy = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::COMMON, Team::TEAM_2, dc_gp.clone());
    p2.borrow_mut().units_on_board.insert((3, 4), Some(dummy.clone()));
    board.borrow_mut().place_board_unit(&dummy, (3, 4));
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let mut dc_engine = CombatEngine::new(board, p1, p2, Some(5), None, Some(dc_gp.clone()));
    assert!((dc_unit.borrow().get_max_health() - dc_base_hp * 1.06).abs() < 1e-6);
    assert!((dc_unit.borrow().current_health - dc_unit.borrow().get_max_health()).abs() < 1e-6, "starts full after max-HP passive");
    dc_unit.borrow_mut().current_health = 500.0;
    dc_engine.simulate_combat_max(30);
    assert!(dc_engine
        .combat_log
        .borrow()
        .iter()
        .any(|e| e.event_type == microautochess::types::CombatEventType::HEALING_DONE
            && e.spell_name.as_deref().map(|s| s.contains("WYRMCLAW_MANTLE")).unwrap_or(false)),
        "Wyrmclaw Mantle periodic heal must fire");

    // Gloomshroud Sunder reduces Defense (not Resistance).
    assert!(defs[&ItemT::new("GLOOMSHROUD")].special_effects[1].effects[0].stat == Some(microautochess::types::StatType::DEFENSE));
    // Brandbow and Blight Tome Burn/Wound apply to the target, not holder.
    for key in ["BRANDBOW", "BLIGHT_TOME"] {
        for fx in &defs[&ItemT::new(key)].special_effects {
            for e in &fx.effects {
                assert_eq!(e.target, microautochess::items::EffectTarget::TARGET, "{key}");
            }
        }
    }
    // Galepiercer / Hollowroot Staff trigger on damage dealt (attacks and abilities).
    for key in ["GALEPIERCER", "HOLLOWROOT_STAFF"] {
        let fx = &defs[&ItemT::new(key)].special_effects[0];
        assert_eq!(fx.cause.kind, microautochess::items::CauseKind::DEAL_DAMAGE, "{key}");
        assert_eq!(fx.effects[0].target, microautochess::items::EffectTarget::TARGET, "{key}");
    }
}
