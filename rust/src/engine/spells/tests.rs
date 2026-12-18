use super::*;
use crate::types::{StatusTag, Team};

#[test]
fn spell_effects_use_unified_tags_and_configured_tags() {
    let gp = GameParams::default();
    let def = gp.spell_params.values().next().expect("default spells").clone();
    let mut s = Spell::from_definition("Test Spell", def);
    s.definition.tags = vec![StatusTag::Burn];
    let tags = s.effect_tags(&[StatusTag::Buff, StatusTag::Shield], &[]);
    assert!(tags.contains(&StatusTag::Spell));
    assert!(tags.contains(&StatusTag::Shield));
    assert!(tags.contains(&StatusTag::Burn));
    let eff = StatusEffect::create_shield("test", 1, Team::TEAM_1, 10.0, 10)
        .with_tags(&tags);
    assert!(
        eff.has_tag(StatusTag::Spell)
            && eff.has_tag(StatusTag::Buff)
            && eff.has_tag(StatusTag::Shield)
    );
}

#[test]
fn base_spell_is_a_config_defined_noop() {
    use crate::board::{Board, BoardKind};
    use crate::types::{UnitRarity, UnitType};

    let gp = GameParams::default();
    gp.validate().unwrap();
    let def = gp.spell_params.get("empty_cast").expect("empty_cast config entry");
    assert!(def.effects.is_empty(), "empty_cast has no effects");
    let params = Rc::new(gp);
    let board: BoardRef = Rc::new(RefCell::new(Board::new(BoardKind::Hex, params.board_size)));
    let caster = crate::unit::Unit::new(
        UnitType::new("mage"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        params.clone(),
    );
    let spell = create_spell("empty_cast", Some(&params)).expect("empty_cast creates");
    assert_eq!(spell.borrow().description(), "Consumes mana with no additional effect.");
    assert!(spell.borrow_mut().prepare(&caster, &board));
    let (hp, effects) = {
        let b = caster.borrow();
        (b.current_health, b.active_status_effects.len())
    };
    spell.borrow_mut().execute(&caster, &board, 1, 0.0, 1.5, false, 0.0);
    let b = caster.borrow();
    assert_eq!(b.current_health, hp);
    assert_eq!(b.active_status_effects.len(), effects);
}

#[test]
fn spell_caster_base_scaling_per_star_values_and_target_radius_scale_damage() {
    use crate::board::{Board, BoardKind};
    use crate::items::{Item, ItemType as ItemT};
    use crate::params::{
        ScalingValue, SpellDefinition, SpellEffectConfig, SpellEffectKind, SpellEffectTarget,
        SpellTargetConfig, SpellTargetKind,
    };
    use crate::types::{DamageType, UnitRarity, UnitType};

    let params = crate::params::default_params();
    let board: BoardRef = Rc::new(RefCell::new(Board::new(BoardKind::Hex, params.board_size)));
    let p1 = crate::player::Player::new(1, Team::TEAM_1, params.clone());
    let p2 = crate::player::Player::new(2, Team::TEAM_2, params.clone());
    p1.borrow_mut().max_units_on_board = 99;
    p2.borrow_mut().max_units_on_board = 99;
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());

    let caster_pos = (3, 6);
    let target_pos = (3, 4);
    let near_pos = board
        .borrow()
        .adjacent_positions(target_pos)
        .into_iter()
        .find(|p| *p != caster_pos)
        .expect("adjacent position");
    let caster = crate::unit::Unit::new(
        UnitType::new("mage"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        params.clone(),
    );
    let target = crate::unit::Unit::new(
        UnitType::new("tank"),
        UnitRarity::COMMON,
        Team::TEAM_2,
        params.clone(),
    );
    let near = crate::unit::Unit::new(
        UnitType::new("warrior"),
        UnitRarity::COMMON,
        Team::TEAM_2,
        params.clone(),
    );
    let far = crate::unit::Unit::new(
        UnitType::new("archer"),
        UnitRarity::COMMON,
        Team::TEAM_2,
        params.clone(),
    );
    for (u, pos) in [
        (&caster, caster_pos),
        (&target, target_pos),
        (&near, near_pos),
        (&far, (0, 0)),
    ] {
        assert!(board.borrow_mut().place_board_unit(u, pos), "place at {pos:?}");
    }
    caster.borrow_mut().current_target = Some(Rc::downgrade(&target));
    // Equip +10 AD and +10 SP so base scaling uses modified caster stats:
    // MAGE basicAD 40 * AD 110 / 100 = 44; SP 100 + 10 = 110.
    caster
        .borrow_mut()
        .equipped_items
        .push(Rc::new(RefCell::new(Item::new(ItemT::new("warriors_blade")))));
    caster
        .borrow_mut()
        .equipped_items
        .push(Rc::new(RefCell::new(Item::new(ItemT::new("archmage_rod")))));

    let def = SpellDefinition {
        name: "Base Scaling Test".into(),
        description: "".into(),
        target: SpellTargetConfig {
            kind: SpellTargetKind::CURRENT_TARGET,
            ..Default::default()
        },
        effects: vec![SpellEffectConfig {
            kind: SpellEffectKind::DAMAGE,
            target: SpellEffectTarget::ENEMIES_IN_RANGE_OF_TARGET,
            radius: 1,
            damage_type: Some(DamageType::TRUE),
            values_by_star: vec![10.0, 30.0],
            attack_damage_base: ScalingValue::PerStar(vec![100.0, 200.0]),
            spell_power_base: ScalingValue::Scalar(50.0),
            max_health_ratio: ScalingValue::Scalar(0.01),
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut spell = Spell::from_definition("Base Scaling Test", def);
    spell.update_level(2);
    assert!(spell.prepare(&caster, &board));
    let atk = caster.borrow().get_attack_damage();
    let sp = caster.borrow().get_spell_power();
    assert!((atk - 44.0).abs() < 1e-9, "AD-modified attack damage {atk}");
    assert!((sp - 110.0).abs() < 1e-9, "SP {sp}");
    let max_hp = caster.borrow().get_max_health();
    // base values 200 AD and 50 SP scale by AD/100 and SP/100.
    let expected = 30.0 + 200.0 * atk / 100.0 + 50.0 * sp / 100.0 + 0.01 * max_hp;
    let (th, nh, fh) = (
        target.borrow().current_health,
        near.borrow().current_health,
        far.borrow().current_health,
    );
    spell.execute(&caster, &board, 1, 0.0, 1.5, false, 0.0);
    assert!((th - target.borrow().current_health - expected).abs() < 1e-6);
    assert!((nh - near.borrow().current_health - expected).abs() < 1e-6);
    assert!((fh - far.borrow().current_health).abs() < 1e-9);
}

#[test]
fn spell_lowest_health_ally_in_range_and_chain_damage_floor() {
    use crate::board::{Board, BoardKind};
    use crate::params::{
        SpellDefinition, SpellEffectConfig, SpellEffectKind, SpellEffectTarget,
        SpellTargetConfig, SpellTargetKind,
    };
    use crate::types::{DamageType, StatusEffectType, UnitRarity, UnitType};

    let params = crate::params::default_params();
    let board: BoardRef = Rc::new(RefCell::new(Board::new(BoardKind::Hex, params.board_size)));
    let p1 = crate::player::Player::new(1, Team::TEAM_1, params.clone());
    let p2 = crate::player::Player::new(2, Team::TEAM_2, params.clone());
    p1.borrow_mut().max_units_on_board = 99;
    p2.borrow_mut().max_units_on_board = 99;
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());

    let caster = crate::unit::Unit::new(
        UnitType::new("mage"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        params.clone(),
    );
    let ally = crate::unit::Unit::new(
        UnitType::new("warrior"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        params.clone(),
    );
    let healthy_ally = crate::unit::Unit::new(
        UnitType::new("archer"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        params.clone(),
    );
    caster.borrow_mut().position = Some((3, 6));
    ally.borrow_mut().position = Some((3, 5));
    healthy_ally.borrow_mut().position = Some((4, 6));
    board.borrow_mut().cells.get_mut(&(3, 6)).unwrap().place_unit(&caster);
    board.borrow_mut().cells.get_mut(&(3, 5)).unwrap().place_unit(&ally);
    board.borrow_mut().cells.get_mut(&(4, 6)).unwrap().place_unit(&healthy_ally);
    ally.borrow_mut().current_health = 100.0;
    let healthy_max = healthy_ally.borrow().get_max_health();
    healthy_ally.borrow_mut().current_health = healthy_max;

    let shield_def = SpellDefinition {
        name: "Ally Shield Test".into(),
        target: SpellTargetConfig {
            kind: SpellTargetKind::SELF,
            ..Default::default()
        },
        effects: vec![SpellEffectConfig {
            kind: SpellEffectKind::SHIELD,
            target: SpellEffectTarget::LOWEST_HEALTH_ALLY_IN_RANGE,
            radius: 2,
            damaged_only: true,
            amount: 100.0,
            duration_secs: 3.0,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut shield_spell = Spell::from_definition("Ally Shield Test", shield_def);
    assert!(shield_spell.prepare(&caster, &board));
    shield_spell.execute(&caster, &board, 1, 0.0, 1.5, false, 0.0);
    assert!(ally.borrow().active_status_effects.iter().any(|e| {
        e.effect_type == StatusEffectType::SHIELD && e.name == "Ally Shield Test" && e.shield_amount > 99.9
    }));
    assert!(!healthy_ally.borrow().active_status_effects.iter().any(|e| e.name == "Ally Shield Test"));
    assert!(!caster.borrow().active_status_effects.iter().any(|e| e.name == "Ally Shield Test"));

    // damagedOnly excludes full-Health allies.
    let ally_max = ally.borrow().get_max_health();
    ally.borrow_mut().current_health = ally_max;
    let mut full_shield_spell = Spell::from_definition(
        "Full Health Ally Shield Test",
        SpellDefinition {
            name: "Full Health Ally Shield Test".into(),
            target: SpellTargetConfig {
                kind: SpellTargetKind::SELF,
                ..Default::default()
            },
            effects: vec![SpellEffectConfig {
                kind: SpellEffectKind::SHIELD,
                target: SpellEffectTarget::LOWEST_HEALTH_ALLY_IN_RANGE,
                radius: 2,
                damaged_only: true,
                amount: 100.0,
                duration_secs: 3.0,
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    assert!(full_shield_spell.prepare(&caster, &board));
    full_shield_spell.execute(&caster, &board, 1, 0.0, 1.5, false, 0.0);
    assert!(ally
        .borrow()
        .active_status_effects
        .iter()
        .all(|e| e.name != "Full Health Ally Shield Test"));
    assert!(healthy_ally
        .borrow()
        .active_status_effects
        .iter()
        .all(|e| e.name != "Full Health Ally Shield Test"));

    // Chain floor: 100 initial, 90% reduction, 20% floor -> [100, 20, 20].
    let enemies: Vec<UnitRef> = [(1, 3), (2, 3), (3, 3)]
        .into_iter()
        .map(|pos| {
            let u = crate::unit::Unit::new(
                UnitType::new("tank"),
                UnitRarity::COMMON,
                Team::TEAM_2,
                params.clone(),
            );
            u.borrow_mut().position = Some(pos);
            board.borrow_mut().cells.get_mut(&pos).unwrap().place_unit(&u);
            p2.borrow_mut().units_on_board.insert(pos, Some(u.clone()));
            u
        })
        .collect();
    caster.borrow_mut().current_target = Some(Rc::downgrade(&enemies[0]));
    let chain_def = SpellDefinition {
        name: "Chain Floor Test".into(),
        target: SpellTargetConfig {
            kind: SpellTargetKind::CURRENT_TARGET,
            ..Default::default()
        },
        effects: vec![SpellEffectConfig {
            kind: SpellEffectKind::DAMAGE,
            target: SpellEffectTarget::TARGET,
            damage_type: Some(DamageType::TRUE),
            base_damage: 100.0,
            chain_bounces: 2,
            chain_damage_reduction: 0.9,
            min_damage_ratio: 0.2,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut chain_spell = Spell::from_definition("Chain Floor Test", chain_def);
    assert!(chain_spell.prepare(&caster, &board));
    let before: Vec<f64> = enemies.iter().map(|u| u.borrow().current_health).collect();
    chain_spell.execute(&caster, &board, 2, 0.0, 1.5, false, 0.0);
    let mut deltas: Vec<f64> = enemies
        .iter()
        .zip(before)
        .map(|(u, hp)| hp - u.borrow().current_health)
        .collect();
    deltas.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert!((deltas[0] - 20.0).abs() < 1e-6, "{deltas:?}");
    assert!((deltas[1] - 20.0).abs() < 1e-6, "{deltas:?}");
    assert!((deltas[2] - 100.0).abs() < 1e-6, "{deltas:?}");

    // Missing-Health scaling: 100 base shield, +100% at zero HP.
    let mut missing_full = Spell::from_definition(
        "Missing Health Full",
        SpellDefinition {
            name: "Missing Health Full".into(),
            target: SpellTargetConfig {
                kind: SpellTargetKind::SELF,
                ..Default::default()
            },
            effects: vec![SpellEffectConfig {
                kind: SpellEffectKind::SHIELD,
                target: SpellEffectTarget::CASTER,
                amount: 100.0,
                missing_health_scale: 1.0,
                duration_secs: 3.0,
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    let max_hp = caster.borrow().get_max_health();
    caster.borrow_mut().current_health = max_hp;
    assert!(missing_full.prepare(&caster, &board));
    missing_full.execute(&caster, &board, 3, 0.0, 1.5, false, 0.0);
    let full_shield = caster
        .borrow()
        .active_status_effects
        .iter()
        .find(|e| e.name == "Missing Health Full")
        .map(|e| e.shield_amount)
        .unwrap_or(0.0);
    assert!((full_shield - 100.0).abs() < 1e-6, "{full_shield}");
    caster.borrow_mut().current_health = max_hp * 0.25;
    let mut missing_low = Spell::from_definition(
        "Missing Health Low",
        SpellDefinition {
            name: "Missing Health Low".into(),
            target: SpellTargetConfig {
                kind: SpellTargetKind::SELF,
                ..Default::default()
            },
            effects: vec![SpellEffectConfig {
                kind: SpellEffectKind::SHIELD,
                target: SpellEffectTarget::CASTER,
                amount: 100.0,
                missing_health_scale: 1.0,
                duration_secs: 3.0,
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    assert!(missing_low.prepare(&caster, &board));
    missing_low.execute(&caster, &board, 4, 0.0, 1.5, false, 0.0);
    let low_shield = caster
        .borrow()
        .active_status_effects
        .iter()
        .find(|e| e.name == "Missing Health Low")
        .map(|e| e.shield_amount)
        .unwrap_or(0.0);
    assert!((low_shield - 175.0).abs() < 1e-6, "{low_shield}");

    // Negative STAT_BUFF values are debuffs, not buffs.
    let debuff_def = SpellDefinition {
        name: "Weaken Test".into(),
        target: SpellTargetConfig {
            kind: SpellTargetKind::SELF,
            ..Default::default()
        },
        effects: vec![SpellEffectConfig {
            kind: SpellEffectKind::STAT_BUFF,
            target: SpellEffectTarget::CASTER,
            stat: Some(crate::types::StatType::DAMAGE_AMP),
            amount: -0.1,
            duration_secs: 2.0,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut debuff = Spell::from_definition("Weaken Test", debuff_def);
    assert!(debuff.prepare(&caster, &board));
    debuff.execute(&caster, &board, 5, 0.0, 1.5, false, 0.0);
    let (has_debuff, has_buff) = caster
        .borrow()
        .active_status_effects
        .iter()
        .find(|e| e.name == "Weaken Test")
        .map(|e| (e.has_tag(StatusTag::Debuff), e.has_tag(StatusTag::Buff)))
        .expect("weaken status");
    assert!(has_debuff);
    assert!(!has_buff);
}

#[test]
fn config_defined_custom_spell_roundtrips_and_executes() {
    use crate::board::{Board, BoardKind};
    use crate::types::{UnitRarity, UnitType};

    let mut gp = GameParams::default();
    let def = SpellDefinition {
        name: "Test Bolt".into(),
        description: "Deals {damage} physical damage and stuns for {stun_duration} seconds.".into(),
        spell_delay_secs: 0.4,
        range: 4.5,
        ranged: true,
        tags: vec![StatusTag::Spell],
        target: crate::params::SpellTargetConfig {
            kind: SpellTargetKind::CURRENT_TARGET,
            ..Default::default()
        },
        effects: vec![
            SpellEffectConfig {
                kind: SpellEffectKind::DAMAGE,
                target: SpellEffectTarget::TARGET,
                damage_type: Some(DamageType::PHYSICAL),
                base_damage: 120.0,
                damage_per_level: 60.0,
                ..Default::default()
            },
            SpellEffectConfig {
                kind: SpellEffectKind::STUN,
                target: SpellEffectTarget::TARGET,
                duration_secs: 1.2,
                duration_per_level_secs: 0.2,
                ..Default::default()
            },
        ],
        visual: crate::params::SpellVisualConfig {
            projectile: true,
            color: [12, 34, 56],
            ..Default::default()
        },
        ..Default::default()
    };
    gp.spell_params.insert("Test Bolt".into(), def);
    gp.validate().unwrap();
    let reloaded = GameParams::load_from_json_str(&gp.to_json()).unwrap();
    assert_eq!(reloaded.spell_params["Test Bolt"].visual.color, [12, 34, 56]);

    let params = Rc::new(reloaded);
    let board: BoardRef = Rc::new(RefCell::new(Board::new(BoardKind::Hex, params.board_size)));
    let caster = crate::unit::Unit::new(
        UnitType::new("mage"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        params.clone(),
    );
    let target = crate::unit::Unit::new(
        UnitType::new("tank"),
        UnitRarity::COMMON,
        Team::TEAM_2,
        params.clone(),
    );
    caster.borrow_mut().current_target = Some(Rc::downgrade(&target));

    let spell = create_spell("Test Bolt", Some(&params)).expect("config-defined spell");
    spell.borrow_mut().update_level(2);
    assert_eq!(spell.borrow().name, "Test Bolt");
    assert_eq!(
        spell.borrow().description(),
        "Deals 180 physical damage and stuns for 1.4 seconds."
    );
    assert_eq!(spell.borrow().spell_delay_secs, 0.4);
    assert!(spell.borrow_mut().prepare(&caster, &board));

    let hp_before = target.borrow().current_health;
    spell.borrow_mut().execute(&caster, &board, 1, 0.0, 1.5, false, 0.0);
    assert!(target.borrow().current_health < hp_before);
    assert!(target.borrow().is_stunned());
    assert!(target
        .borrow()
        .active_status_effects
        .iter()
        .any(|e| e.name == "Test Bolt" && e.remaining_duration == 14));
}

#[test]
fn wave1_multihit_distribute_split_final_multiplier_and_heal_pct() {
    use crate::board::{Board, BoardKind};
    use crate::params::{ScalingValue, SpellTargetConfig, StatHitBonus};
    use crate::types::{Team, UnitRarity, UnitType};

    let params = Rc::new(GameParams::default());
    let board: BoardRef = Rc::new(RefCell::new(Board::new(BoardKind::Hex, params.board_size)));
    let caster = crate::unit::Unit::new(UnitType::new("mage"), UnitRarity::COMMON, Team::TEAM_1, params.clone());
    let e1 = crate::unit::Unit::new(UnitType::new("tank"), UnitRarity::COMMON, Team::TEAM_2, params.clone());
    let e2 = crate::unit::Unit::new(UnitType::new("tank"), UnitRarity::COMMON, Team::TEAM_2, params.clone());
    for (u, pos) in [(&caster, (0, 0)), (&e1, (0, 1)), (&e2, (0, 2))] {
        u.borrow_mut().position = Some(pos);
        board.borrow_mut().cells.get_mut(&pos).unwrap().place_unit(u);
    }
    caster.borrow_mut().current_target = Some(Rc::downgrade(&e1));

    // Give caster +70% bonus AS -> 2 bonus hits with step 0.35 (base 3 + 2 = 5 hits distributed across 2 enemies).
    // Final hit has 2.0x multiplier -> hits are [10, 10, 10, 10, 20] = 60 total true damage (e1 gets 10+10+20=40, e2 gets 10+10=20).
    let as_buff = StatusEffect::create_stat_buff("AS", 0, Team::TEAM_1, StatType::ATTACK_SPEED, 0.70, 100, false, false);
    caster.borrow_mut().active_status_effects.push(as_buff);
    caster.borrow_mut().current_health = 100.0;

    let def = SpellDefinition {
        name: "Volley Test".into(),
        target: SpellTargetConfig { kind: SpellTargetKind::CURRENT_TARGET, ..Default::default() },
        effects: vec![SpellEffectConfig {
            kind: SpellEffectKind::DAMAGE,
            target: SpellEffectTarget::N_NEAREST_ENEMIES,
            max_targets: 2,
            damage_type: Some(DamageType::TRUE),
            base_damage: 10.0,
            hit_count: ScalingValue::Scalar(3.0),
            hits_per_bonus_stat: Some(StatHitBonus { stat: StatType::ATTACK_SPEED, step: 0.35 }),
            distribute_across_targets: true,
            final_hit_multiplier: 2.0,
            heal_pct_of_damage: 0.5,
            on_hit_effects: vec![SpellEffectConfig {
                kind: SpellEffectKind::STAT_BUFF,
                target: SpellEffectTarget::TARGET,
                stat: Some(StatType::DEFENSE),
                amount: -1.0,
                stacking: true,
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut sp = Spell::from_definition("Volley Test", def);
    let e1_before = e1.borrow().current_health;
    let e2_before = e2.borrow().current_health;
    let e1_def_before = e1.borrow().get_defense();
    assert!(sp.prepare(&caster, &board));
    sp.execute(&caster, &board, 1, 0.0, 1.5, false, 0.0);

    assert!(((e1_before - e1.borrow().current_health) - 40.0).abs() < 1e-6);
    assert!(((e2_before - e2.borrow().current_health) - 20.0).abs() < 1e-6);
    assert!(((e1_def_before - e1.borrow().get_defense()) - 3.0).abs() < 1e-6);
    assert!((caster.borrow().current_health - 130.0).abs() < 1e-6, "healed 50% of 60 = 30");

    // Split damage across 2 enemies: 100 total -> 50 each.
    let split_def = SpellDefinition {
        name: "Split Test".into(),
        target: SpellTargetConfig { kind: SpellTargetKind::SELF, ..Default::default() },
        effects: vec![SpellEffectConfig {
            kind: SpellEffectKind::DAMAGE,
            target: SpellEffectTarget::ALL_ENEMIES,
            damage_type: Some(DamageType::TRUE),
            base_damage: 100.0,
            split_damage: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut split_sp = Spell::from_definition("Split Test", split_def);
    let b1 = e1.borrow().current_health;
    let b2 = e2.borrow().current_health;
    assert!(split_sp.prepare(&caster, &board));
    split_sp.execute(&caster, &board, 2, 0.0, 1.5, false, 0.0);
    assert!(((b1 - e1.borrow().current_health) - 50.0).abs() < 1e-6);
    assert!(((b2 - e2.borrow().current_health) - 50.0).abs() < 1e-6);
}

#[test]
fn wave1_marks_detonation_stack_amp_on_kill_recast_and_excess_spill() {
    use crate::board::{Board, BoardKind};
    use crate::params::SpellTargetConfig;
    use crate::types::{Team, UnitRarity, UnitType};

    let params = Rc::new(GameParams::default());
    let board: BoardRef = Rc::new(RefCell::new(Board::new(BoardKind::Hex, params.board_size)));
    let caster = crate::unit::Unit::new(UnitType::new("mage"), UnitRarity::COMMON, Team::TEAM_1, params.clone());
    let e1 = crate::unit::Unit::new(UnitType::new("tank"), UnitRarity::COMMON, Team::TEAM_2, params.clone());
    let e2 = crate::unit::Unit::new(UnitType::new("tank"), UnitRarity::COMMON, Team::TEAM_2, params.clone());
    for (u, pos) in [(&caster, (0, 0)), (&e1, (0, 1)), (&e2, (0, 2))] {
        u.borrow_mut().position = Some(pos);
        board.borrow_mut().cells.get_mut(&pos).unwrap().place_unit(u);
    }

    // Highest damage dealt selector picks e2 after e2 deals damage.
    e2.borrow_mut().damage_dealt_this_combat = 500.0;
    e1.borrow_mut().damage_dealt_this_combat = 100.0;
    let mut hd_sp = Spell::from_definition(
        "HD Test",
        SpellDefinition {
            name: "HD Test".into(),
            target: SpellTargetConfig { kind: SpellTargetKind::HIGHEST_DAMAGE_DEALT_ENEMY, ..Default::default() },
            ..Default::default()
        },
    );
    assert!(hd_sp.prepare(&caster, &board));
    assert_eq!(hd_sp.target_unit().unwrap().borrow().id, e2.borrow().id);

    // Mark detonation (first cast marks for 100, second cast detonates for 150 and grants +0.08 Damage Amp).
    caster.borrow_mut().current_target = Some(Rc::downgrade(&e1));
    let mut det_sp = Spell::from_definition(
        "Detonate Test",
        SpellDefinition {
            name: "Detonate Test".into(),
            target: SpellTargetConfig { kind: SpellTargetKind::CURRENT_TARGET, ..Default::default() },
            effects: vec![SpellEffectConfig {
                kind: SpellEffectKind::DAMAGE,
                target: SpellEffectTarget::TARGET,
                damage_type: Some(DamageType::TRUE),
                base_damage: 100.0,
                mark_key: Some("echo_mark".into()),
                mark_detonate_multiplier: 1.5,
                on_detonate_effects: vec![SpellEffectConfig {
                    kind: SpellEffectKind::STAT_BUFF,
                    target: SpellEffectTarget::CASTER,
                    stat: Some(StatType::DAMAGE_AMP),
                    amount: 0.08,
                    stacking: true,
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    let h0 = e1.borrow().current_health;
    assert!(det_sp.prepare(&caster, &board));
    det_sp.execute(&caster, &board, 1, 0.0, 1.5, false, 0.0);
    assert!(((h0 - e1.borrow().current_health) - 100.0).abs() < 1e-6);
    assert!((caster.borrow().get_damage_amp() - 0.0).abs() < 1e-6);

    let h1 = e1.borrow().current_health;
    det_sp.execute(&caster, &board, 2, 0.0, 1.5, false, 0.0);
    assert!(((h1 - e1.borrow().current_health) - 150.0).abs() < 1e-6);
    assert!((caster.borrow().get_damage_amp() - 0.08).abs() < 1e-6);

    // On-kill mana gain + excess damage spill + flat DR check.
    caster.borrow_mut().active_status_effects.clear();
    e1.borrow_mut().current_health = 20.0;
    let e2_hp_before = e2.borrow().current_health;
    caster.borrow_mut().current_mana = 0.0;
    let mut spill_sp = Spell::from_definition(
        "Spill Test",
        SpellDefinition {
            name: "Spill Test".into(),
            target: SpellTargetConfig { kind: SpellTargetKind::CURRENT_TARGET, ..Default::default() },
            effects: vec![SpellEffectConfig {
                kind: SpellEffectKind::DAMAGE,
                target: SpellEffectTarget::TARGET,
                damage_type: Some(DamageType::TRUE),
                base_damage: 100.0,
                excess_damage_targets: 2,
                on_kill_effects: vec![SpellEffectConfig {
                    kind: SpellEffectKind::GAIN_MANA,
                    target: SpellEffectTarget::CASTER,
                    amount: 8.0,
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    assert!(spill_sp.prepare(&caster, &board));
    spill_sp.execute(&caster, &board, 3, 0.0, 1.5, false, 0.0);
    assert!(!e1.borrow().is_alive());
    assert!((caster.borrow().current_mana - 8.0).abs() < 1e-6);
    assert!((e2_hp_before - e2.borrow().current_health - 80.0).abs() < 1e-6, "80 excess spills to sole living enemy e2");

    // Flat DR reduces incoming damage after mitigation.
    let fdr = StatusEffect::create_stat_buff("FlatDR", 0, Team::TEAM_2, StatType::FLAT_DAMAGE_REDUCTION, 15.0, 100, false, false);
    e2.borrow_mut().active_status_effects.push(fdr);
    let e2_before_fdr = e2.borrow().current_health;
    crate::unit::Unit::take_damage(
        &e2,
        Damage { value: 50.0, dmg_type: Some(DamageType::TRUE), ..Damage::new(50.0, 4) },
        Some(&caster),
        "Test",
    );
    assert!(((e2_before_fdr - e2.borrow().current_health) - 35.0).abs() < 1e-6);
}
