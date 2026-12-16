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
    let def = gp.spell_params.get("noop_mana_consume").expect("noop_mana_consume config entry");
    assert!(def.effects.is_empty(), "noop_mana_consume has no effects");
    let params = Rc::new(gp);
    let board: BoardRef = Rc::new(RefCell::new(Board::new(BoardKind::Hex, params.board_size)));
    let caster = crate::unit::Unit::new(
        UnitType::new("MAGE"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        params.clone(),
    );
    let spell = create_spell("noop_mana_consume", Some(&params)).expect("noop_mana_consume creates");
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
    };
    gp.spell_params.insert("Test Bolt".into(), def);
    gp.validate().unwrap();
    let reloaded = GameParams::load_from_json_str(&gp.to_json()).unwrap();
    assert_eq!(reloaded.spell_params["Test Bolt"].visual.color, [12, 34, 56]);

    let params = Rc::new(reloaded);
    let board: BoardRef = Rc::new(RefCell::new(Board::new(BoardKind::Hex, params.board_size)));
    let caster = crate::unit::Unit::new(
        UnitType::new("MAGE"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        params.clone(),
    );
    let target = crate::unit::Unit::new(
        UnitType::new("TANK"),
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
