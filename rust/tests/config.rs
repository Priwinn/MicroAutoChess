use std::rc::Rc;
use microautochess::params::GameParams;
use microautochess::types::{Team, UnitRarity, UnitType};

mod common;
use common::params;

#[test]
fn config_defaults_validate_and_roundtrip() {
    let gp = GameParams::default();
    gp.validate().unwrap();
    assert_eq!(gp.board_size, (7, 8));
    assert_eq!(gp.pool_sizes[&UnitRarity::COMMON], 30); // auto-battler pool (was 29 pre-auto-battler-defaults)
    let loaded = GameParams::load_from_json_str(&gp.to_json()).unwrap();
    assert_eq!(loaded.max_rounds, gp.max_rounds);
    let warrior = &loaded.units[&UnitType::new("WARRIOR")].base_stats;
    assert_eq!(warrior.health, 1200.0);
    assert_eq!(warrior.basic_ad, 65.0);
    assert_eq!(warrior.ad, 100.0);
    assert_eq!(warrior.spell_power, 100.0);
    let mut bad = gp.clone_params();
    bad.rarity_probabilities[0] = vec![0.5, 0.5, 0.5, 0.0, 0.0];
    assert!(bad.validate().is_err());
}

#[test]
fn units_are_built_from_registry_config() {
    use microautochess::bag::SharedUnitBag;
    let mut gp = GameParams::default();
    let custom = UnitType::new("CRYSTAL_DRAGON");
    let mut entry = gp.units[&UnitType::new("WARRIOR")].clone();
    entry.name = "Crystal Dragon".into();
    entry.symbol = "CD".into();
    entry.roles = vec!["TANK".into(), "FIGHTER".into()];
    entry.shop_order = Some(100);
    entry.rarity = Some(UnitRarity::COMMON);
    entry.base_stats.health = 4321.0;
    entry.base_stats.basic_ad = 123.0;
    gp.units.insert(custom, entry);
    gp.validate().unwrap();

    assert_eq!(gp.unit_name(&custom), "Crystal Dragon");
    assert_eq!(gp.unit_symbol(&custom), "CD");
    assert!(gp.unit_has_role(&custom, "TANK"));
    assert!(gp.unit_has_role(&custom, "fighter"));
    assert!(gp.shoppable_unit_types().contains(&custom));

    // Registry additions survive config serialization/deserialization.
    let reloaded = GameParams::load_from_json_str(&gp.to_json()).unwrap();
    assert_eq!(reloaded.unit_name(&custom), "Crystal Dragon");
    let gp = Rc::new(reloaded);

    let u = microautochess::unit::Unit::new(custom, UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    assert_eq!(u.borrow().display_name(), "Crystal Dragon");
    assert_eq!(u.borrow().symbol(), "CD");
    assert_eq!(u.borrow().get_max_health(), 4321.0);
    assert_eq!(u.borrow().get_basic_ad(), 123.0);
    assert_eq!(u.borrow().get_ad(), 100.0);
    assert_eq!(u.borrow().get_attack_damage(), 123.0);

    let bag = SharedUnitBag::new(gp.clone(), Some(1));
    assert!(bag.get_remaining(custom) > 0);
    assert!(microautochess::pve_game::spawn_types(&gp).contains(&custom));
}

#[test]
fn auto_battler_core_config_defaults() {
    let gp = GameParams::default();
    // auto-battler-fixed shop/economy numbers exposed in config.
    assert_eq!(gp.reroll_cost, 2);
    assert_eq!(gp.shop_size, 5);
    assert_eq!(gp.bench_size, 9);
    assert_eq!(gp.pool_sizes[&UnitRarity::UNCOMMON], 25);
    assert_eq!(gp.rarity_probabilities.len(), 10);
    assert_eq!(gp.rarity_probabilities[7], vec![0.15, 0.20, 0.32, 0.30, 0.03]); // L8
    assert_eq!(gp.max_level(), 10);
    assert_eq!(gp.xp_per_level[8], 68); // XP to go 8 -> 9
    // Carousel rounds: stage>=2 position 4 only.
    assert!(gp.is_carousel_round(8));
    assert!(gp.is_carousel_round(15));
    assert!(!gp.is_carousel_round(4));
    assert!(!gp.is_carousel_round(11));
    assert_eq!(gp.carousel_cost_range(2), [1, 2]);
    assert_eq!(gp.carousel_cost_range(6), [5, 5]);
    // Stage structure + player damage table (16.1 values).
    assert_eq!(gp.stage_for_round(1), 1);
    assert_eq!(gp.stage_for_round(4), 1);
    assert_eq!(gp.stage_for_round(5), 2);
    assert_eq!(gp.stage_for_round(11), 2);
    assert_eq!(gp.stage_for_round(12), 3);
    assert_eq!(gp.player_damage_base_for_stage(1), 0);
    assert_eq!(gp.player_damage_base_for_stage(3), 6);
    assert_eq!(gp.player_damage_base_for_stage(8), 150);
    assert_eq!(gp.player_damage_base_for_stage(20), 150); // clamped
    // Streak gold thresholds.
    assert_eq!(gp.streak_bonus_for(1), 0);
    assert_eq!(gp.streak_bonus_for(2), 1);
    assert_eq!(gp.streak_bonus_for(5), 2);
    assert_eq!(gp.streak_bonus_for(9), 3);
    // Validation rejects broken auto-battler tables.
    let mut bad = gp.clone_params();
    bad.player_damage_by_stage.clear();
    assert!(bad.validate().is_err());
    let mut bad = gp.clone_params();
    bad.streak_bonuses = vec![[5, 2], [2, 1]];
    assert!(bad.validate().is_err());
}

#[test]
fn star_multipliers_and_sellback_use_config() {
    let params = params();
    let base_hp = params.units[&UnitType::new("WARRIOR")].base_stats.health;
    let base_basic_ad = params.units[&UnitType::new("WARRIOR")].base_stats.basic_ad;
    let u = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::UNCOMMON, Team::TEAM_1, params.clone());
    u.borrow_mut().level = 3;
    assert_eq!(u.borrow().get_max_health(), base_hp * 3.24);
    assert_eq!(u.borrow().get_basic_ad(), base_basic_ad * 2.25);
    assert_eq!(u.borrow().get_attack_damage(), base_basic_ad * 2.25);
    assert_eq!(u.borrow().get_cost(), 2 * 9); // rarity 2 x 3^(3-1)
    assert_eq!(u.borrow().get_sell_value(), 18 - 1);
    // Config overrides flow through: penalty 2, cost multiplier 4.
    let mut custom = GameParams::default();
    custom.sellback_penalty = 2;
    custom.star_cost_multiplier = 4;
    let u2 = microautochess::unit::Unit::new(UnitType::new("WARRIOR"), UnitRarity::UNCOMMON, Team::TEAM_1, Rc::new(custom));
    u2.borrow_mut().level = 2;
    assert_eq!(u2.borrow().get_cost(), 2 * 4);
    assert_eq!(u2.borrow().get_sell_value(), 8 - 2);
}

#[test]
fn config_partial_override_keeps_defaults() {
    let gp = GameParams::load_from_json_str(r#"{"version":1,"interestCap":9}"#).unwrap();
    assert_eq!(gp.interest_cap, 9);
    assert_eq!(gp.bench_size, GameParams::default().bench_size);
}

#[test]
fn engine_fps_exposes_and_converts_seconds_to_frames() {
    use microautochess::status::StatusEffect;

    let gp = GameParams::default();
    gp.validate().unwrap();
    assert_eq!(gp.engine_fps, 10.0);
    assert_eq!(gp.mana_regen_tick_interval_secs, 1.0);
    assert_eq!(gp.max_combat_seconds, 200.0);
    assert_eq!(gp.units[&UnitType::new("WARRIOR")].base_stats.base_attack_speed, 1.0);
    assert_eq!(gp.units[&UnitType::new("ASSASSIN")].base_stats.base_attack_speed, 1.2);
    assert_eq!(gp.units[&UnitType::new("TANK")].base_stats.base_attack_speed, 0.8);
    assert_eq!(gp.units[&UnitType::new("WARRIOR")].base_stats.base_move_speed, 2.5);
    assert_eq!(gp.wait_delay_secs, 0.2);
    assert_eq!(gp.seconds_to_frames(1.0), 10);
    assert_eq!(gp.seconds_to_frames(0.0), 0);
    assert_eq!(gp.seconds_to_frames(0.1), 1);
    assert_eq!(gp.duration_seconds_to_frames(0.0), StatusEffect::PERMANENT_DURATION);
    assert_eq!(gp.duration_seconds_to_frames(-1.0), StatusEffect::PERMANENT_DURATION);
    assert!((gp.frames_to_seconds(15.0) - 1.5).abs() < 1e-9);

    let bash = &gp.spell_params["single_target_physical_damage_stun"];
    assert_eq!(bash.spell_delay_secs, 0.2);
    assert_eq!(bash.effects[1].duration_secs, 1.5);
    assert_eq!(bash.effects[1].duration_per_level_secs, 0.3);
    let plague = &gp.spell_params["single_target_magic_damage_dot"];
    assert_eq!(plague.effects[0].duration_secs, 10.0);
    assert_eq!(plague.effects[0].duration_per_level_secs, 1.0);
    assert_eq!(plague.effects[0].tick_interval_secs, 0.5);
    let speed_buff = &gp.spell_params["self_attack_speed_buff"];
    assert_eq!(speed_buff.effects[0].duration_secs, 0.0, "0 = permanent");
    let bash_spell = microautochess::spells::create_spell("single_target_physical_damage_stun", Some(&gp)).unwrap();
    assert!(
        bash_spell.borrow().description().contains("1.5 seconds"),
        "player-facing descriptions use seconds: {}",
        bash_spell.borrow().description()
    );
    let plague_spell = microautochess::spells::create_spell("single_target_magic_damage_dot", Some(&gp)).unwrap();
    assert!(
        plague_spell.borrow().description().contains("every 0.5 seconds for 10 seconds"),
        "{}",
        plague_spell.borrow().description()
    );

    let mut gp20 = GameParams::default();
    gp20.engine_fps = 20.0;
    gp20.validate().unwrap();
    assert_eq!(gp20.seconds_to_frames(0.5), 10);
    assert_eq!(gp20.duration_seconds_to_frames(0.5), 10);
    assert_eq!(gp20.duration_seconds_to_frames(0.0), StatusEffect::PERMANENT_DURATION);
    assert!((gp20.frames_to_seconds(10.0) - 0.5).abs() < 1e-9);

    let mut bad = GameParams::default();
    bad.engine_fps = 0.0;
    assert!(bad.validate().unwrap_err().contains("engineFps"));
    let mut bad = GameParams::default();
    bad.engine_fps = f64::NAN;
    assert!(bad.validate().is_err());
    let mut bad = GameParams::default();
    bad.spell_params.get_mut("single_target_physical_damage_stun").unwrap().spell_delay_secs = -0.1;
    assert!(bad.validate().unwrap_err().contains("spellDelaySecs"));
    let mut bad = GameParams::default();
    bad.units.get_mut(&UnitType::new("WARRIOR")).unwrap().base_stats.base_attack_speed = 0.0;
    assert!(bad.validate().unwrap_err().contains("baseAttackSpeed"));
    let mut bad = GameParams::default();
    bad.units.get_mut(&UnitType::new("WARRIOR")).unwrap().base_stats.base_move_speed = 0.0;
    assert!(bad.validate().unwrap_err().contains("baseMoveSpeed"));
}

#[test]
fn hydra_yaml_config_loads_and_overrides() {
    let gp = GameParams::load_from_yaml_str("interestCap: 9\nboardSize: [6, 7]\n").unwrap();
    assert_eq!(gp.interest_cap, 9);
    assert_eq!(gp.board_size, (6, 7));
    let full = GameParams::load_from_yaml_str(include_str!("../../configs/conf/variant/pool.yaml")).unwrap();
    assert_eq!(full.interest_cap, 8);
    assert_eq!(full.pool_sizes[&UnitRarity::COMMON], 45);
}

#[test]
fn staged_roster_configurable_traits_and_spells_load() {
    use microautochess::items::EffectKind;
    use microautochess::params::SpellEffectTarget;
    use microautochess::traits::TraitType;
    use microautochess::types::StatType;

    let gp = GameParams::default();
    for key in ["Spell Focus", "Spell Critical", "Strike Tempo", "Guard Core"] {
        let t = TraitType::new(key);
        assert!(gp.trait_definitions.contains_key(&t), "missing trait {key}");
    }
    for name in [
        "self_shield_max_health_sp_aoe_magic_damage_stun",
        "self_heal_aoe_magic_damage_amp_debuff",
        "single_target_physical_damage_splash_attack_speed_slow",
        "self_max_health_buff_adjacent_physical_damage",
        "self_and_lowest_health_ally_shield",
        "self_heal_missing_health_aoe_magic_damage_stun",
    ] {
        assert!(gp.spell_params.contains_key(name), "missing spell {name}");
    }

    let spell_crit = &gp.trait_definitions[&TraitType::new("Spell Critical")].breakpoints[0];
    let fx = &spell_crit.special_effects[0].effect.effects;
    assert!(fx.iter().any(|e| e.kind == EffectKind::ENABLE_SPELL_CRIT));
    assert!(fx.iter().any(|e| e.kind == EffectKind::GAIN_STAT
        && e.stat == Some(StatType::CRIT_RATE)
        && (e.value - 0.15).abs() < 1e-9));

    let umbra = &gp.spell_params["self_shield_max_health_sp_aoe_magic_damage_stun"];
    assert_eq!(umbra.effects[0].target, SpellEffectTarget::CASTER);
    assert!((umbra.effects[0].max_health_ratio.at_level(1) - 0.10).abs() < 1e-9);
    assert!((umbra.effects[0].spell_power_base.at_level(2) - 325.0).abs() < 1e-9);
    assert!((umbra.effects[1].spell_power_base.at_level(3) - 300.0).abs() < 1e-9);

    let rock_archer = &gp.spell_params["single_target_physical_damage_splash_attack_speed_slow"];
    assert_eq!(rock_archer.effects[1].target, SpellEffectTarget::ENEMIES_IN_RANGE_OF_TARGET);
    assert!((rock_archer.effects[1].amount + 0.20).abs() < 1e-9);
    assert!((rock_archer.effects[0].attack_damage_base.at_level(4) - 1000.0).abs() < 1e-9);
    assert!((rock_archer.effects[0].spell_power_base.at_level(1) - 30.0).abs() < 1e-9);

    let gem_guardian = &gp.spell_params["self_and_lowest_health_ally_shield"];
    assert_eq!(gem_guardian.effects[1].target, SpellEffectTarget::LOWEST_HEALTH_ALLY_IN_RANGE);
    assert!((gem_guardian.effects[1].spell_power_base.at_level(4) - 650.0).abs() < 1e-9);
}

#[test]
fn traits_are_config_backed_registry_entries() {
    use microautochess::traits::{
        self, TraitBonus, TraitBonusScope, TraitBonusStat, TraitBreakpoint, TraitDefinition,
        TraitType,
    };

    let mut gp = GameParams::default();
    let custom = TraitType::new("BAND_MATE");
    assert_eq!(custom, TraitType::from("BAND_MATE"));
    assert_eq!(format!("{custom:?}"), "BAND_MATE");
    gp.trait_definitions.insert(
        custom,
        TraitDefinition {
            trait_type: custom,
            name: "Band Mate".into(),
            breakpoints: vec![TraitBreakpoint {
                required_count: 2,
                bonuses: vec![TraitBonus {
                    stat: TraitBonusStat::AD,
                    value: 25.0,
                    is_multiplicative: false,
                    scope: TraitBonusScope::TRAIT_OWNERS,
                    tags: Vec::new(),
                }],
                special_effects: Vec::new(),
            }],
        },
    );
    for (i, key) in ["BAND_LEAD", "BAND_DRUMMER"].iter().enumerate() {
        let mut entry = gp.units[&UnitType::new("WARRIOR")].clone();
        entry.name = (*key).into();
        entry.symbol = key[..1].to_string();
        entry.traits = vec![custom];
        entry.shop_order = Some(90 + i as i32);
        gp.units.insert(UnitType::new(*key), entry);
    }
    gp.validate().unwrap();
    assert_eq!(gp.trait_types(), {
        let mut expected: Vec<TraitType> = gp.trait_definitions.keys().copied().collect();
        expected.sort();
        expected
    });

    let reloaded = GameParams::load_from_json_str(&gp.to_json()).unwrap();
    assert_eq!(reloaded.trait_definitions[&custom].name, "Band Mate");
    assert_eq!(
        microautochess::unit::Unit::get_traits(UnitType::new("BAND_LEAD"), Some(&reloaded)),
        vec![custom]
    );
    let trait_yaml = "traitType: BAND_MATE\nname: Band Mate\nbreakpoints:\n  - requiredCount: 2\n";
    let parsed: TraitDefinition = serde_json::from_value(
        microautochess::yaml::parse_yaml_value(trait_yaml).unwrap(),
    )
    .unwrap();
    assert_eq!(parsed.trait_type, custom);

    let gp = Rc::new(reloaded);
    let u1 = microautochess::unit::Unit::new(
        UnitType::new("BAND_LEAD"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    let u2 = microautochess::unit::Unit::new(
        UnitType::new("BAND_DRUMMER"),
        UnitRarity::COMMON,
        Team::TEAM_1,
        gp.clone(),
    );
    let summaries = traits::get_trait_summary(&[u1.clone(), u2.clone()], Some(&gp));
    let band = summaries
        .iter()
        .find(|s| s.trait_type == custom)
        .expect("config-defined trait summary");
    assert_eq!(band.name, "Band Mate");
    assert_eq!(band.current_count, 2);
    assert!(band.is_active);
    let base_attack = u1.borrow().get_attack_damage();
    traits::apply_trait_bonuses(&[u1.clone(), u2.clone()], Team::TEAM_1, Some(&gp));
    assert!(
        (u1.borrow().get_attack_damage() - base_attack * 1.25).abs() < 1e-9,
        "config-defined trait bonus must apply"
    );

    let mut bad = GameParams::default();
    let mut mismatched = bad.trait_definitions[&TraitType::new("Quickblade")].clone();
    mismatched.trait_type = TraitType::new("SOMETHING_ELSE");
    bad.trait_definitions.insert(TraitType::new("MISMATCH"), mismatched);
    let err = bad.validate().unwrap_err();
    assert!(err.contains("traitType"), "unexpected error: {err}");
    let mut bad = GameParams::default();
    let blank_key_def = bad.trait_definitions[&TraitType::new("Quickblade")].clone();
    bad.trait_definitions.insert(TraitType::new("   "), blank_key_def);
    assert!(bad.validate().unwrap_err().contains("trait type key"));
}

#[test]
fn set_19_staged_unit_roster_is_config_complete_and_isolated() {
    use microautochess::params::UnitRegistryEntry;
    use std::path::PathBuf;

    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../configs/conf/game/units/19_2");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "yaml" || x == "yml").unwrap_or(false))
        .collect();
    files.sort();
    let stems: Vec<String> = files
        .iter()
        .map(|p| p.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        stems,
        vec![
            "BEACH_CROC",
            "FRONTIER_LARIAT",
            "FAWN_GUARD",
            "GEM_GUARDIAN",
            "STAR_IDOL_ARCHER",
            "UMBRA"
        ]
    );

    let gp = GameParams::default();
    let expected = [
        ("BEACH_CROC", "Beach Croc", "self_max_health_buff_adjacent_physical_damage", UnitRarity::UNCOMMON),
        ("FRONTIER_LARIAT", "Frontier Lariat", "self_heal_missing_health_aoe_magic_damage_stun", UnitRarity::EPIC),
        ("FAWN_GUARD", "Fawn Guard", "self_heal_aoe_magic_damage_amp_debuff", UnitRarity::COMMON),
        ("GEM_GUARDIAN", "Gem Guardian", "self_and_lowest_health_ally_shield", UnitRarity::COMMON),
        ("STAR_IDOL_ARCHER", "Star Idol Archer", "single_target_physical_damage_splash_attack_speed_slow", UnitRarity::COMMON),
        ("UMBRA", "Umbra", "self_shield_max_health_sp_aoe_magic_damage_stun", UnitRarity::RARE),
    ];
    for (stem, (key, name, spell, rarity)) in stems.iter().zip(expected) {
        let text = std::fs::read_to_string(dir.join(format!("{key}.yaml"))).unwrap();
        let value = microautochess::yaml::parse_yaml_value(&text).unwrap();
        let entry: UnitRegistryEntry = serde_json::from_value(value).unwrap();
        assert_eq!(stem, key);
        assert_eq!(entry.name, name);
        assert_eq!(entry.base_stats.spell_name, spell);
        assert!(gp.spell_params.contains_key(spell), "{key}: missing spell {spell}");
        assert_eq!(entry.rarity, Some(rarity));
        assert!(entry.base_stats.health > 0.0 && entry.base_stats.base_attack_speed > 0.0);
        assert!(
            !gp.units.contains_key(&UnitType::new(key)),
            "staged 19_2 roster must not be auto-loaded into default units"
        );
    }
}

#[test]
fn component_bag_initial_count_configures_every_component() {
    let gp = GameParams::default();
    assert_eq!(gp.initial_component_bag_count, 2);
    let basics = gp.basic_item_types();
    assert!(!basics.is_empty());
    let p = microautochess::player::Player::new(1, Team::TEAM_1, Rc::new(gp.clone()));
    {
        let pb = p.borrow();
        assert_eq!(pb.component_bag.total(), 2 * basics.len() as i32);
        for it in &basics {
            assert_eq!(pb.component_bag.count(*it), 2, "{it:?}");
        }
    }

    let custom = GameParams::load_from_yaml_str("initialComponentBagCount: 5\n").unwrap();
    assert_eq!(custom.initial_component_bag_count, 5);
    let p5 = microautochess::player::Player::new(1, Team::TEAM_1, Rc::new(custom));
    let pb5 = p5.borrow();
    for it in &basics {
        assert_eq!(pb5.component_bag.count(*it), 5, "{it:?}");
    }

    let mut bad = gp.clone_params();
    bad.initial_component_bag_count = -1;
    let err = bad.validate().unwrap_err();
    assert!(err.contains("initialComponentBagCount"), "unexpected error: {err}");
}
