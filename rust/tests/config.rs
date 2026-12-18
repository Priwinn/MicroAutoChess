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
    let warrior = &loaded.units[&UnitType::new("warrior")].base_stats;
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
    let mut entry = gp.units[&UnitType::new("warrior")].clone();
    entry.name = "Crystal Dragon".into();
    entry.symbol = "CD".into();
    entry.roles = vec!["tank".into(), "fighter".into()];
    entry.shop_order = Some(100);
    entry.rarity = Some(UnitRarity::COMMON);
    entry.base_stats.health = 4321.0;
    entry.base_stats.basic_ad = 123.0;
    gp.units.insert(custom, entry);
    gp.validate().unwrap();

    assert_eq!(gp.unit_name(&custom), "Crystal Dragon");
    assert_eq!(gp.unit_symbol(&custom), "CD");
    assert!(gp.unit_has_role(&custom, "tank"));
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
    assert_eq!(gp.rarity_probabilities.len(), 11);
    assert_eq!(gp.rarity_probabilities[6], vec![0.16, 0.30, 0.43, 0.10, 0.01]); // L7
    assert_eq!(gp.rarity_probabilities[7], vec![0.15, 0.20, 0.32, 0.30, 0.03]); // L8
    assert_eq!(gp.rarity_probabilities[10], vec![0.01, 0.02, 0.12, 0.50, 0.35]); // L11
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
    let base_hp = params.units[&UnitType::new("warrior")].base_stats.health;
    let base_basic_ad = params.units[&UnitType::new("warrior")].base_stats.basic_ad;
    let u = microautochess::unit::Unit::new(UnitType::new("warrior"), UnitRarity::UNCOMMON, Team::TEAM_1, params.clone());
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
    let u2 = microautochess::unit::Unit::new(UnitType::new("warrior"), UnitRarity::UNCOMMON, Team::TEAM_1, Rc::new(custom));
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
    assert_eq!(gp.max_combat_secs, 200.0);
    assert_eq!(gp.units[&UnitType::new("warrior")].base_stats.base_attack_speed, 1.0);
    assert_eq!(gp.units[&UnitType::new("assassin")].base_stats.base_attack_speed, 1.2);
    assert_eq!(gp.units[&UnitType::new("tank")].base_stats.base_attack_speed, 0.8);
    assert_eq!(gp.units[&UnitType::new("warrior")].base_stats.base_move_speed, 2.5);
    assert_eq!(gp.wait_delay_secs, 0.2);
    assert_eq!(gp.seconds_to_frames(1.0), 10);
    assert_eq!(gp.seconds_to_frames(0.0), 0);
    assert_eq!(gp.seconds_to_frames(0.1), 1);
    assert_eq!(gp.duration_seconds_to_frames(0.0), StatusEffect::PERMANENT_DURATION);
    assert_eq!(gp.duration_seconds_to_frames(-1.0), StatusEffect::PERMANENT_DURATION);
    assert!((gp.frames_to_seconds(15.0) - 1.5).abs() < 1e-9);

    let bash = &gp.spell_params["skull_bash"];
    assert_eq!(bash.spell_delay_secs, 0.2);
    assert_eq!(bash.effects[1].duration_secs, 1.5);
    assert_eq!(bash.effects[1].duration_per_level_secs, 0.3);
    let plague = &gp.spell_params["wither"];
    assert_eq!(plague.effects[0].duration_secs, 10.0);
    assert_eq!(plague.effects[0].duration_per_level_secs, 1.0);
    assert_eq!(plague.effects[0].tick_interval_secs, 0.5);
    let speed_buff = &gp.spell_params["haste"];
    assert_eq!(speed_buff.effects[0].duration_secs, 0.0, "0 = permanent");
    let bash_spell = microautochess::spells::create_spell("skull_bash", Some(&gp)).unwrap();
    assert!(
        bash_spell.borrow().description().contains("1.5 seconds"),
        "player-facing descriptions use seconds: {}",
        bash_spell.borrow().description()
    );
    let plague_spell = microautochess::spells::create_spell("wither", Some(&gp)).unwrap();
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
    bad.spell_params.get_mut("skull_bash").unwrap().spell_delay_secs = -0.1;
    assert!(bad.validate().unwrap_err().contains("spellDelaySecs"));
    let mut bad = GameParams::default();
    bad.units.get_mut(&UnitType::new("warrior")).unwrap().base_stats.base_attack_speed = 0.0;
    assert!(bad.validate().unwrap_err().contains("baseAttackSpeed"));
    let mut bad = GameParams::default();
    bad.units.get_mut(&UnitType::new("warrior")).unwrap().base_stats.base_move_speed = 0.0;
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
fn staged_trait_and_spell_configs_load() {
    use microautochess::items::EffectKind;
    use microautochess::params::SpellEffectTarget;
    use microautochess::traits::TraitType;
    use microautochess::types::StatType;

    let gp = GameParams::default();
    for key in ["spell_focus", "spell_crit", "strike_tempo", "guard_core"] {
        let t = TraitType::new(key);
        assert!(gp.trait_definitions.contains_key(&t), "missing trait {key}");
    }
    for name in [
        "shield_quake",
        "fawn_pulse",
        "chord_volley",
        "tidal_spin",
        "twin_gem_shield",
        "horned_slam",
    ] {
        assert!(gp.spell_params.contains_key(name), "missing spell {name}");
    }

    let spell_crit = &gp.trait_definitions[&TraitType::new("spell_crit")].breakpoints[0];
    let fx = &spell_crit.special_effects[0].effect.effects;
    assert!(fx.iter().any(|e| e.kind == EffectKind::ENABLE_SPELL_CRIT));
    assert!(fx.iter().any(|e| e.kind == EffectKind::GAIN_STAT
        && e.stat == Some(StatType::CRIT_RATE)
        && (e.value - 0.15).abs() < 1e-9));

    let umbra = &gp.spell_params["shield_quake"];
    assert_eq!(umbra.effects[0].target, SpellEffectTarget::CASTER);
    assert!((umbra.effects[0].max_health_ratio.at_level(1) - 0.10).abs() < 1e-9);
    assert!((umbra.effects[0].spell_power_base.at_level(2) - 325.0).abs() < 1e-9);
    assert!((umbra.effects[1].spell_power_base.at_level(3) - 300.0).abs() < 1e-9);

    let rock_archer = &gp.spell_params["chord_volley"];
    assert_eq!(rock_archer.effects[1].target, SpellEffectTarget::ENEMIES_IN_RANGE_OF_TARGET);
    assert!((rock_archer.effects[1].amount + 0.20).abs() < 1e-9);
    assert!((rock_archer.effects[0].attack_damage_base.at_level(4) - 1000.0).abs() < 1e-9);
    assert!((rock_archer.effects[0].spell_power_base.at_level(1) - 30.0).abs() < 1e-9);

    let gem_guardian = &gp.spell_params["twin_gem_shield"];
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
            count_by_stars: false,
            is_unique: false,
            require_living_owner: false,
            per_member_bonuses: std::collections::BTreeMap::new(),
            emblem_bonuses: Vec::new(),
            reward_track: None,
            tier_override_counter_key: None,
            tier_override_thresholds: Vec::new(),
            breakpoints: vec![TraitBreakpoint {
                required_count: 2,
                per_member_bonus_mult: 0.0,
                per_member_owner_extra_mult: 0.0,
                granted_selectors: Vec::new(),
                granted_tokens: Vec::new(),
                granted_hex_overlays: Vec::new(),
                mixer_budget: 0,
                mixer_mult: 0.0,
                grant_choice_id: None,
                bonuses: vec![TraitBonus {
                    stat: TraitBonusStat::AD,
                    value: 25.0,
                    is_multiplicative: false,
                    scope: TraitBonusScope::TRAIT_OWNERS,
                    tags: Vec::new(),
                    top_n: 0,
                }],
                special_effects: Vec::new(),
            }],
        },
    );
    for (i, key) in ["BAND_LEAD", "BAND_DRUMMER"].iter().enumerate() {
        let mut entry = gp.units[&UnitType::new("warrior")].clone();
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
    let mut mismatched = bad.trait_definitions[&TraitType::new("quickblade")].clone();
    mismatched.trait_type = TraitType::new("SOMETHING_ELSE");
    bad.trait_definitions.insert(TraitType::new("MISMATCH"), mismatched);
    let err = bad.validate().unwrap_err();
    assert!(err.contains("traitType"), "unexpected error: {err}");
    let mut bad = GameParams::default();
    let blank_key_def = bad.trait_definitions[&TraitType::new("quickblade")].clone();
    bad.trait_definitions.insert(TraitType::new("   "), blank_key_def);
    assert!(bad.validate().unwrap_err().contains("trait type key"));
}

#[test]
fn staged_19_2_unit_roster_is_config_complete_and_isolated() {
    use microautochess::params::UnitRegistryEntry;
    use std::collections::HashSet;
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

    assert_eq!(stems.len(), 100, "expected 100 staged 19_2 unit files (94 shoppable Wave 0-5 + 6 summon/token templates), got {}", stems.len());

    let gp = GameParams::default();
    let mut seen_symbols: HashSet<String> = gp
        .units
        .values()
        .filter(|u| u.rarity.is_none())
        .map(|u| u.symbol.clone())
        .collect();
    let mut shoppable_count = 0usize;
    let mut summon_template_count = 0usize;
    for stem in &stems {
        let text = std::fs::read_to_string(dir.join(format!("{stem}.yaml"))).unwrap();
        let value = microautochess::yaml::parse_yaml_value(&text).unwrap();
        let entry: UnitRegistryEntry = serde_json::from_value(value).unwrap();
        assert!(!entry.name.trim().is_empty(), "{stem}: empty name");
        assert!(
            entry.symbol.trim().chars().count() <= 3 && !entry.symbol.trim().is_empty(),
            "{stem}: invalid symbol '{}'",
            entry.symbol
        );
        assert!(
            seen_symbols.insert(entry.symbol.clone()),
            "{stem}: duplicate symbol '{}'",
            entry.symbol
        );
        assert!(
            gp.spell_params.contains_key(&entry.base_stats.spell_name),
            "{stem}: missing spell {}",
            entry.base_stats.spell_name
        );
        for (fk, fcfg) in &entry.forms {
            if let Some(sn) = &fcfg.spell_name {
                assert!(
                    gp.spell_params.contains_key(sn),
                    "{stem}: form '{fk}' missing spell {sn}"
                );
            }
        }
        if entry.rarity.is_some() {
            shoppable_count += 1;
        } else {
            summon_template_count += 1;
        }
        assert!(entry.base_stats.health > 0.0 && entry.base_stats.base_attack_speed > 0.0);
        assert!(
            !gp.units.contains_key(&UnitType::new(stem)),
            "staged 19_2 roster must not be auto-loaded into default units"
        );
    }
    assert_eq!(shoppable_count, 94, "expected 94 shoppable 19_2 units (Waves 0-5)");
    assert_eq!(summon_template_count, 6, "expected 6 non-shoppable 19_2 summon/token templates");

    // Validate 3-letter symbols are accepted and 4-letter symbols are rejected.
    let mut ok = GameParams::default();
    ok.units.get_mut(&UnitType::new("warrior")).unwrap().symbol = "WAR".into();
    assert!(ok.validate().is_ok());

    let mut bad = GameParams::default();
    bad.units.get_mut(&UnitType::new("warrior")).unwrap().symbol = "WARR".into();
    assert!(bad.validate().unwrap_err().contains("at most 3 characters"));
}

#[test]
fn roster_overlay_19_2_validates_and_runs_headless_match() {
    use microautochess::headless::HeadlessMatch;
    use microautochess::traits::TraitType;

    assert!(GameParams::available_rosters().contains(&"19_2"));
    let gp = GameParams::with_roster_overlay("19_2").unwrap();
    gp.validate().unwrap();

    // Preserves non-shoppable PvE monsters while replacing shoppable units with all 65 staged 19_2 units.
    assert!(gp.units.contains_key(&UnitType::new("minion")));
    assert!(!gp.units.contains_key(&UnitType::new("warrior")));
    assert_eq!(gp.shoppable_unit_types().len(), 94);
    assert!(gp.units.contains_key(&UnitType::new("umbra")));
    assert!(gp.units.contains_key(&UnitType::new("velvet_arcanist")));
    assert!(gp.trait_definitions.contains_key(&TraitType::new("summer_band")));
    assert!(gp.trait_definitions.contains_key(&TraitType::new("spell_focus")));

    let mut m = HeadlessMatch::create_all_bots(4, Rc::new(gp), Some(42), "Random");
    for _ in 0..5 {
        let res = m.run_round().unwrap();
        assert!(res.round >= 1);
    }
}

#[test]
fn wave1_19_2_units_combat_smoke_test() {
    use microautochess::board::{Board, BoardKind};
    use microautochess::combat::CombatEngine;
    use microautochess::player::Player;
    use std::cell::RefCell;

    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());

    let team1_specs = [
        ("pit_brawler", (2, 2)),
        ("static_warden", (2, 3)),
        ("iron_berserker", (2, 4)),
        ("velvet_arcanist", (0, 2)),
        ("prism_sentinel", (0, 4)),
    ];
    let team2_specs = [
        ("brass_colossus", (4, 2)),
        ("solar_marshal", (4, 3)),
        ("gloom_mummy", (4, 4)),
        ("dirge_cantor", (6, 2)),
        ("stage_luminary", (6, 4)),
    ];

    for (key, pos) in team1_specs {
        let ut = UnitType::new(key);
        let rarity = gp.units[&ut].rarity.unwrap();
        let u = microautochess::unit::Unit::new(ut, rarity, Team::TEAM_1, gp.clone());
        u.borrow_mut().position = Some(pos);
        u.borrow_mut().initial_position = Some(pos);
        board.borrow_mut().cells.get_mut(&pos).unwrap().place_unit(&u);
        p1.borrow_mut().units_on_board.insert(pos, Some(u));
    }
    for (key, pos) in team2_specs {
        let ut = UnitType::new(key);
        let rarity = gp.units[&ut].rarity.unwrap();
        let u = microautochess::unit::Unit::new(ut, rarity, Team::TEAM_2, gp.clone());
        u.borrow_mut().position = Some(pos);
        u.borrow_mut().initial_position = Some(pos);
        board.borrow_mut().cells.get_mut(&pos).unwrap().place_unit(&u);
        p2.borrow_mut().units_on_board.insert(pos, Some(u));
    }

    let mut engine = CombatEngine::new(board, p1.clone(), p2.clone(), Some(7), None, Some(gp.clone()));
    // Pit Brawler's +30% multiplicative max HP passive stacks with Steel Encore 1 (+75 HP): (700 + 75) * 1.3 = 1007.5.
    let pb = p1.borrow().units_on_board[&(2, 2)].clone().unwrap();
    let pb_hp = pb.borrow().get_max_health();
    assert!((pb_hp - 1007.5).abs() < 1e-6, "expected 1007.5, got {pb_hp}, effects={:?}", pb.borrow().active_status_effects);
    // Static Warden's flat DR passive must be active at combat start (7 + 6 = 13).
    let sw = p1.borrow().units_on_board[&(2, 3)].clone().unwrap();
    assert!((sw.borrow().get_flat_damage_reduction() - 13.0).abs() < 1e-6);

    let winner = engine.simulate_combat_max(500);
    assert!(winner == 1 || winner == 2, "Wave 1 5v5 combat should resolve decisively within 500 frames (got {winner})");
}

#[test]
fn spell_descriptions_render_live_scaled_numbers_and_passives() {
    use microautochess::items::Item;
    use microautochess::pve_game::unit_detail_for;
    use std::cell::RefCell;

    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());

    // Every 19_2 unit must produce a non-empty spell description with zero unexpanded placeholders.
    for ut in gp.shoppable_unit_types() {
        let rarity = gp.units[&ut].rarity.unwrap();
        let u = microautochess::unit::Unit::new(ut, rarity, Team::TEAM_1, gp.clone());
        let d = unit_detail_for(&gp, &u);
        assert!(
            !d.spell_description.contains('{') && !d.spell_description.contains('}'),
            "{ut:?} has unexpanded placeholder in description: {}",
            d.spell_description
        );
    }

    // Passive-only spell: Static Warden's Static Surge shows live scaled flat DR (13) and zap (12).
    let sw = microautochess::unit::Unit::new(UnitType::new("static_warden"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let d1 = unit_detail_for(&gp, &sw);
    assert_eq!(d1.spell_name, "Static Surge");
    assert!(d1.spell_description.starts_with("Passive:"), "{}", d1.spell_description);
    assert!(d1.spell_description.contains("13") && d1.spell_description.contains("12"), "{}", d1.spell_description);

    // Equipping Archmage Rod (+10 SP -> 110 SP) scales both passive numbers live.
    let rod = Rc::new(RefCell::new(Item::new(microautochess::items::ItemType::new("archmage_rod"))));
    sw.borrow_mut().equipped_items.push(rod);
    let d2 = unit_detail_for(&gp, &sw);
    assert!(d2.spell_description.contains("14") && d2.spell_description.contains("13"), "{}", d2.spell_description);

    // Dual passive + active spell: Spark Bomber's Glitter Bomb shows both Passive and Active with live numbers.
    let sb = microautochess::unit::Unit::new(UnitType::new("spark_bomber"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let sbd1 = unit_detail_for(&gp, &sb);
    assert!(sbd1.spell_description.contains("Passive:") && sbd1.spell_description.contains("Active:"), "{}", sbd1.spell_description);
    assert!(sbd1.spell_description.contains("40") && sbd1.spell_description.contains("155") && sbd1.spell_description.contains("70"), "{}", sbd1.spell_description);

    // Starring up Spark Bomber to 2* updates passive (60) and active (235 / 105) live.
    sb.borrow_mut().level = 2;
    let sbd2 = unit_detail_for(&gp, &sb);
    assert!(sbd2.spell_description.contains("60") && sbd2.spell_description.contains("235") && sbd2.spell_description.contains("105"), "{}", sbd2.spell_description);
}

#[test]
fn twotrick_and_onetrick_bots_buy_units_in_19_2_roster() {
    use microautochess::headless::HeadlessMatch;

    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    let mut m = HeadlessMatch::create_all_bots(4, gp.clone(), Some(123), "TwoTrick");
    for _ in 0..4 {
        m.run_round().unwrap();
    }
    let mgr_rc = m.manager();
    let mgr = mgr_rc.borrow();
    let total_units: usize = (1..=4)
        .map(|pid| {
            let pr = mgr.get_player(pid);
            let p = pr.borrow();
            p.units_on_board.values().filter(|u| u.is_some()).count()
                + p.bench.values().filter(|u| u.is_some()).count()
        })
        .sum();
    assert!(total_units > 0, "TwoTrick bots must pick from active 19_2 roster and buy units");
}

#[test]
fn wave2_19_2_units_combat_smoke_test() {
    use microautochess::board::{Board, BoardKind};
    use microautochess::combat::CombatEngine;
    use microautochess::player::Player;
    use std::cell::RefCell;

    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());

    let team1_specs = [
        ("pyro_fan", (2, 2)),
        ("patron_hound", (2, 3)),
        ("sky_monk", (2, 4)),
        ("frost_archer", (0, 2)),
        ("hellfire_seraph", (0, 4)),
    ];
    let team2_specs = [
        ("devil_scholar", (4, 2)),
        ("abyss_reaper", (4, 3)),
        ("soul_stalker", (4, 4)),
        ("rift_hopper", (6, 2)),
        ("fox_star", (6, 4)),
    ];

    for (key, pos) in team1_specs {
        let ut = UnitType::new(key);
        let rarity = gp.units[&ut].rarity.unwrap();
        let u = microautochess::unit::Unit::new(ut, rarity, Team::TEAM_1, gp.clone());
        u.borrow_mut().position = Some(pos);
        u.borrow_mut().initial_position = Some(pos);
        board.borrow_mut().cells.get_mut(&pos).unwrap().place_unit(&u);
        p1.borrow_mut().units_on_board.insert(pos, Some(u));
    }
    for (key, pos) in team2_specs {
        let ut = UnitType::new(key);
        let rarity = gp.units[&ut].rarity.unwrap();
        let u = microautochess::unit::Unit::new(ut, rarity, Team::TEAM_2, gp.clone());
        u.borrow_mut().position = Some(pos);
        u.borrow_mut().initial_position = Some(pos);
        board.borrow_mut().cells.get_mut(&pos).unwrap().place_unit(&u);
        p2.borrow_mut().units_on_board.insert(pos, Some(u));
    }

    let mut engine = CombatEngine::new(board, p1, p2, Some(19), None, Some(gp));
    let winner = engine.simulate_combat_max(500);
    assert!(winner == 1 || winner == 2, "Wave 2 5v5 combat should resolve decisively within 500 frames (got {winner})");
}

#[test]
fn wave3_19_2_units_combat_smoke_test() {
    use microautochess::board::{Board, BoardKind};
    use microautochess::combat::CombatEngine;
    use microautochess::player::Player;
    use std::cell::RefCell;

    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());

    let team1_specs = [
        ("chrono_warden", (2, 2)),
        ("radiant_sage", (2, 3)),
        ("twin_blade", (2, 4)),
        ("arcade_gunner", (0, 2)),
        ("record_cat", (0, 4)),
    ];
    let team2_specs = [
        ("disco_rider", (4, 2)),
        ("skate_kunoichi", (4, 3)),
        ("domino_blade", (4, 4)),
        ("string_maestro", (6, 2)),
        ("viral_scout", (6, 4)),
    ];

    for (key, pos) in team1_specs {
        let ut = UnitType::new(key);
        let rarity = gp.units[&ut].rarity.unwrap();
        let u = microautochess::unit::Unit::new(ut, rarity, Team::TEAM_1, gp.clone());
        u.borrow_mut().position = Some(pos);
        u.borrow_mut().initial_position = Some(pos);
        board.borrow_mut().cells.get_mut(&pos).unwrap().place_unit(&u);
        p1.borrow_mut().units_on_board.insert(pos, Some(u));
    }
    for (key, pos) in team2_specs {
        let ut = UnitType::new(key);
        let rarity = gp.units[&ut].rarity.unwrap();
        let u = microautochess::unit::Unit::new(ut, rarity, Team::TEAM_2, gp.clone());
        u.borrow_mut().position = Some(pos);
        u.borrow_mut().initial_position = Some(pos);
        board.borrow_mut().cells.get_mut(&pos).unwrap().place_unit(&u);
        p2.borrow_mut().units_on_board.insert(pos, Some(u));
    }

    let mut engine = CombatEngine::new(board, p1, p2, Some(31), None, Some(gp));
    let winner = engine.simulate_combat_max(500);
    assert!(winner == 1 || winner == 2, "Wave 3 5v5 combat should resolve decisively within 500 frames (got {winner})");
}

#[test]
fn wave4_19_2_units_combat_smoke_test() {
    use microautochess::board::{Board, BoardKind};
    use microautochess::combat::CombatEngine;
    use microautochess::player::Player;
    use std::cell::RefCell;

    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());

    let team1_specs = [
        ("volt_drake", (2, 2)),
        ("ember_bear", (2, 3)),
        ("bass_lancer", (2, 4)),
        ("fiesta_hunter", (0, 2)),
        ("sonic_maestra", (0, 4)),
    ];
    let team2_specs = [
        ("iron_overlord", (4, 2)),
        ("void_conductor", (4, 3)),
        ("plume_dancer", (4, 4)),
        ("star_seamstress", (6, 2)),
        ("pyro_fan", (6, 4)),
    ];

    for (key, pos) in team1_specs {
        let ut = UnitType::new(key);
        let rarity = gp.units[&ut].rarity.unwrap();
        let u = microautochess::unit::Unit::new(ut, rarity, Team::TEAM_1, gp.clone());
        u.borrow_mut().position = Some(pos);
        u.borrow_mut().initial_position = Some(pos);
        board.borrow_mut().cells.get_mut(&pos).unwrap().place_unit(&u);
        p1.borrow_mut().units_on_board.insert(pos, Some(u));
    }
    for (key, pos) in team2_specs {
        let ut = UnitType::new(key);
        let rarity = gp.units[&ut].rarity.unwrap();
        let u = microautochess::unit::Unit::new(ut, rarity, Team::TEAM_2, gp.clone());
        u.borrow_mut().position = Some(pos);
        u.borrow_mut().initial_position = Some(pos);
        board.borrow_mut().cells.get_mut(&pos).unwrap().place_unit(&u);
        p2.borrow_mut().units_on_board.insert(pos, Some(u));
    }

    let mut engine = CombatEngine::new(board, p1.clone(), p2.clone(), Some(42), None, Some(gp));
    // Run 40 frames so summons/transforms occur, then fork and verify isolation & clean resolution.
    for _ in 0..40 {
        engine.execute_delayed_frame();
    }
    let mut forked = engine.fork();
    let w_main = engine.simulate_combat_max(600);
    let w_fork = forked.simulate_combat_max(600);
    assert!(w_main == 1 || w_main == 2, "Wave 4 5v5 combat should resolve decisively (got {w_main})");
    assert_eq!(w_main, w_fork, "forked combat with summons/forms must stay deterministic");
    // Ensure summons never leaked into player.units_on_board.
    for p in [&p1, &p2] {
        for u in p.borrow().units_on_board.values().flatten() {
            assert!(!u.borrow().is_summon, "summon leaked into player.units_on_board");
        }
    }
}

#[test]
fn wave4_primitives_switch_form_summon_and_can_attack_false() {
    use microautochess::board::{Board, BoardKind};
    use microautochess::combat::CombatEngine;
    use microautochess::player::Player;
    use std::cell::RefCell;

    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());

    let drake = microautochess::unit::Unit::new(UnitType::new("volt_drake"), UnitRarity::EPIC, Team::TEAM_1, gp.clone());
    drake.borrow_mut().position = Some((2, 2));
    board.borrow_mut().cells.get_mut(&(2, 2)).unwrap().place_unit(&drake);
    p1.borrow_mut().units_on_board.insert((2, 2), Some(drake.clone()));

    let maestra = microautochess::unit::Unit::new(UnitType::new("sonic_maestra"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    maestra.borrow_mut().position = Some((0, 0));
    board.borrow_mut().cells.get_mut(&(0, 0)).unwrap().place_unit(&maestra);
    p1.borrow_mut().units_on_board.insert((0, 0), Some(maestra.clone()));

    let dummy = microautochess::unit::Unit::new(UnitType::new("umbra"), UnitRarity::EPIC, Team::TEAM_2, gp.clone());
    dummy.borrow_mut().position = Some((2, 3));
    dummy.borrow_mut().base_stats.health = 5000.0;
    dummy.borrow_mut().current_health = 5000.0;
    board.borrow_mut().cells.get_mut(&(2, 3)).unwrap().place_unit(&dummy);
    p2.borrow_mut().units_on_board.insert((2, 3), Some(dummy.clone()));

    assert!(!maestra.borrow().can_attack(), "sonic_maestra must have can_attack == false");

    let mut engine = CombatEngine::new(board, p1, p2, Some(7), None, Some(gp));
    let base_hp = drake.borrow().get_max_health();
    let base_as = drake.borrow().get_attack_speed();
    engine.switch_unit_form(&drake, Some("dragon".into()));
    assert_eq!(drake.borrow().active_form.as_deref(), Some("dragon"));
    assert!((drake.borrow().get_max_health() - (base_hp + 250.0)).abs() < 1e-6);
    assert!(drake.borrow().get_attack_speed() > base_as + 0.5);

    // Spawn 2 temporary untargetable speakers lasting 0.3s (3 frames at 10 fps).
    let spawned = engine.spawn_summon(&drake, Some((2, 2)), "sound_speaker", 2, 0.3, 0, true, 0.0, 0.0, 0.0);
    assert_eq!(spawned.len(), 2);
    assert!(spawned[0].borrow().is_summon);
    assert!(spawned[0].borrow().is_untargetable());
    assert!(!spawned[0].borrow().can_attack());
    assert_eq!(engine.summons.len(), 2);

    // Fork with active summons and advance past expiry on the fork.
    let mut fork = engine.fork();
    assert_eq!(fork.summons.len(), 2);
    for _ in 0..5 {
        fork.execute_delayed_frame();
    }
    assert_eq!(fork.summons.len(), 0, "timed summons must expire cleanly");
    assert_eq!(engine.summons.len(), 2, "fork must not mutate original summons");

    // round_reset restores base form.
    drake.borrow_mut().round_reset();
    assert_eq!(drake.borrow().active_form, None);
}

#[test]
fn wave5_19_2_units_meta_bridge_and_cost_override_test() {
    use microautochess::board::{Board, BoardKind};
    use microautochess::combat::CombatEngine;
    use microautochess::player::Player;
    use std::cell::RefCell;

    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    // Tier-6 cost overrides & 2-slot colossus check.
    for key in ["sonic_maestra", "void_conductor", "plume_dancer", "jazz_raider"] {
        let u = microautochess::unit::Unit::new(UnitType::new(key), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
        assert_eq!(u.borrow().get_cost(), 7, "{key} must have 1-star cost 7");
    }
    assert_eq!(gp.units[&UnitType::new("void_conductor")].board_slots, 2);

    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    p1.borrow_mut().gold = 50;
    p1.borrow_mut().rerolls_this_turn = 1;

    // Persistent stat stack check on confetti_mage.
    let mage = microautochess::unit::Unit::new(UnitType::new("confetti_mage"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let base_sp = mage.borrow().get_spell_power();
    mage.borrow_mut().persistent_stacks.insert("stat:spell_power".into(), 12.0);
    mage.borrow_mut().round_reset();
    assert_eq!(mage.borrow().persistent_stacks.get("stat:spell_power").copied(), Some(12.0));

    let t1_specs = [
        ("royalty_brawler", (2, 2)),
        ("shuffle_blade", (2, 3)),
        ("jazz_raider", (2, 4)),
        ("chime_traveler", (0, 1)),
        ("indie_singer", (0, 2)),
        ("card_barista", (0, 3)),
    ];
    for (key, pos) in t1_specs {
        let ut = UnitType::new(key);
        let rarity = gp.units[&ut].rarity.unwrap();
        let u = microautochess::unit::Unit::new(ut, rarity, Team::TEAM_1, gp.clone());
        u.borrow_mut().position = Some(pos);
        u.borrow_mut().initial_position = Some(pos);
        board.borrow_mut().cells.get_mut(&pos).unwrap().place_unit(&u);
        p1.borrow_mut().units_on_board.insert(pos, Some(u));
    }
    mage.borrow_mut().position = Some((0, 4));
    mage.borrow_mut().initial_position = Some((0, 4));
    board.borrow_mut().cells.get_mut(&(0, 4)).unwrap().place_unit(&mage);
    p1.borrow_mut().units_on_board.insert((0, 4), Some(mage.clone()));

    let t2_specs = [
        ("umbra", (4, 2)),
        ("frontier_lariat", (4, 3)),
        ("fawn_guard", (4, 4)),
        ("beach_croc", (4, 5)),
        ("chord_archer", (6, 2)),
    ];
    for (key, pos) in t2_specs {
        let ut = UnitType::new(key);
        let rarity = gp.units[&ut].rarity.unwrap();
        let u = microautochess::unit::Unit::new(ut, rarity, Team::TEAM_2, gp.clone());
        u.borrow_mut().position = Some(pos);
        u.borrow_mut().initial_position = Some(pos);
        board.borrow_mut().cells.get_mut(&pos).unwrap().place_unit(&u);
        p2.borrow_mut().units_on_board.insert(pos, Some(u));
    }

    let mut engine = CombatEngine::new(board, p1, p2, Some(55), None, Some(gp.clone()));
    // Persistent stat applied at combat start.
    assert!((mage.borrow().get_spell_power() - (base_sp + 12.0)).abs() < 1e-6);
    // card_barista uses shop_card_draw (resolved in PvPGameManager::resolve_shop_card_draws).
    assert!(gp.units[&UnitType::new("card_barista")].shop_card_draw);

    let winner = engine.simulate_combat_max(500);
    assert!(winner == 1 || winner == 2, "Wave 5 smoke combat should resolve cleanly (got {winner})");
    // Expect at least one XP or Fame stack event emitted during combat casts.
    assert!(
        !engine.meta_events.is_empty(),
        "expected meta events emitted by Wave 5 units, got {:?}",
        engine.meta_events
    );
}

#[test]
fn all_19_2_traits_have_valid_breakpoints_and_apply_in_combat() {
    use microautochess::board::{Board, BoardKind};
    use microautochess::combat::CombatEngine;
    use microautochess::player::Player;
    use microautochess::traits::{get_trait_summary, TraitType};
    use std::cell::RefCell;

    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../configs/conf/game/traits/19_2");
    let mut count = 0usize;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().and_then(|s| s.to_str()) != Some("yaml") {
            continue;
        }
        let stem = p.file_stem().unwrap().to_str().unwrap();
        let def = gp
            .trait_definitions
            .get(&TraitType::new(stem))
            .unwrap_or_else(|| panic!("missing 19_2 trait '{stem}' in overlay"));
        assert!(
            !def.breakpoints.is_empty(),
            "19_2 trait '{stem}' must have at least one breakpoint"
        );
        count += 1;
    }
    assert_eq!(count, 43, "expected 43 19_2 trait YAML files");

    // Verify star-counted trait (`star_idols`) sums star levels of unique members.
    let ahri = microautochess::unit::Unit::new(UnitType::new("fox_star"), UnitRarity::RARE, Team::TEAM_1, gp.clone());
    ahri.borrow_mut().level = 3;
    let lillia = microautochess::unit::Unit::new(UnitType::new("fawn_guard"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    lillia.borrow_mut().level = 2;
    let summary = get_trait_summary(&[ahri, lillia], Some(&gp));
    let kda = summary.iter().find(|s| s.trait_type == TraitType::new("star_idols")).unwrap();
    assert_eq!(kda.current_count, 5, "star_idols should sum star levels (3 + 2 = 5)");
    assert_eq!(kda.active_breakpoint, Some(5));

    // Verify `star_quartet` spawns 2 clones (no recursion) and `gloom_wave` buffs isolated holder.
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());

    let rakan = microautochess::unit::Unit::new(UnitType::new("plume_dancer"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    rakan.borrow_mut().position = Some((2, 1));
    board.borrow_mut().cells.get_mut(&(2, 1)).unwrap().place_unit(&rakan);
    p1.borrow_mut().units_on_board.insert((2, 1), Some(rakan));

    let amumu = microautochess::unit::Unit::new(UnitType::new("gloom_mummy"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let base_def = amumu.borrow().get_defense();
    amumu.borrow_mut().position = Some((0, 7)); // isolated corner
    board.borrow_mut().cells.get_mut(&(0, 7)).unwrap().place_unit(&amumu);
    p1.borrow_mut().units_on_board.insert((0, 7), Some(amumu.clone()));

    let foe = microautochess::unit::Unit::new(UnitType::new("umbra"), UnitRarity::EPIC, Team::TEAM_2, gp.clone());
    foe.borrow_mut().position = Some((4, 3));
    board.borrow_mut().cells.get_mut(&(4, 3)).unwrap().place_unit(&foe);
    p2.borrow_mut().units_on_board.insert((4, 3), Some(foe));

    let mut engine = CombatEngine::new(board, p1, p2, Some(99), None, Some(gp));
    assert_eq!(engine.summons.len(), 2, "star_quartet should spawn exactly 2 clones");
    assert!((amumu.borrow().get_defense() - (base_def + 25.0)).abs() < 1e-6, "gloom_wave should grant +25 Armor when isolated");
    let w = engine.simulate_combat_max(400);
    assert!(w == 1 || w == 2);
}

#[test]
fn wave_p1_cost_clamping_board_slots_strongest_and_bodyguard() {
    use microautochess::board::{Board, BoardKind};
    use microautochess::combat::CombatEngine;
    use microautochess::items::Item;
    use microautochess::player::Player;
    use microautochess::unit::strongest_unit_of_type;
    use std::cell::RefCell;

    let mut gp = GameParams::with_roster_overlay("19_2").unwrap();
    // 1. Generalized higher-cost clamping: drop LEGENDARY pool/prob and ensure 5-cost clamps to EPIC.
    gp.pool_sizes.remove(&UnitRarity::LEGENDARY);
    for row in &mut gp.rarity_probabilities {
        *row = vec![0.4, 0.3, 0.2, 0.1];
    }
    gp.validate().unwrap();
    let vc = UnitType::new("void_conductor");
    assert_eq!(gp.effective_shop_rarity(&vc), UnitRarity::EPIC);
    assert_eq!(gp.pool_size_for_unit(&vc), gp.pool_sizes[&UnitRarity::EPIC]);

    // 2. 2-slot board cap enforcement (`void_conductor` consumes 2 slots).
    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    p1.borrow_mut().max_units_on_board = 2;
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());

    let filler = microautochess::unit::Unit::new(UnitType::new("umbra"), UnitRarity::EPIC, Team::TEAM_1, gp.clone());
    assert!(board.borrow_mut().place_board_unit(&filler, (2, 2)));
    assert_eq!(p1.borrow().used_board_slots(), 1);

    let baron = microautochess::unit::Unit::new(vc, UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    // Only 1 slot left -> 2-slot Baron must be rejected.
    assert!(!board.borrow_mut().place_board_unit(&baron, (2, 3)));
    assert_eq!(p1.borrow().used_board_slots(), 1);

    // Raise cap to 3 -> Baron fits and total used slots == 3.
    p1.borrow_mut().max_units_on_board = 3;
    assert!(board.borrow_mut().place_board_unit(&baron, (2, 3)));
    assert_eq!(p1.borrow().used_board_slots(), 3);

    // 3. Strongest-unit tiebreaker: item count > last placed from bench > star > cost > ID.
    let a1 = microautochess::unit::Unit::new(UnitType::new("pyro_fan"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let a2 = microautochess::unit::Unit::new(UnitType::new("pyro_fan"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    a1.borrow_mut().level = 2;
    a1.borrow_mut().placed_order = 1;
    a2.borrow_mut().level = 1;
    a2.borrow_mut().placed_order = 5; // placed later from bench beats higher star when items tied!
    let best = strongest_unit_of_type(&[a1.clone(), a2.clone()], UnitType::new("pyro_fan")).unwrap();
    assert!(Rc::ptr_eq(&best, &a2));
    // Adding an item to a1 beats a2's later placement.
    let some_item = gp.basic_item_types()[0];
    a1.borrow_mut().equipped_items.push(Rc::new(RefCell::new(Item::new(some_item))));
    let best2 = strongest_unit_of_type(&[a1.clone(), a2.clone()], UnitType::new("pyro_fan")).unwrap();
    assert!(Rc::ptr_eq(&best2, &a1));

    // 4. Mounted form max_mana_bonus (-45) on bass_lancer.
    let b2 = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let pa = Player::new(1, Team::TEAM_1, gp.clone());
    let pb = Player::new(2, Team::TEAM_2, gp.clone());
    let rell = microautochess::unit::Unit::new(UnitType::new("bass_lancer"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    rell.borrow_mut().position = Some((2, 2));
    b2.borrow_mut().cells.get_mut(&(2, 2)).unwrap().place_unit(&rell);
    pa.borrow_mut().units_on_board.insert((2, 2), Some(rell.clone()));
    let mut eng = CombatEngine::new(b2, pa, pb, Some(1), None, Some(gp));
    assert!((rell.borrow().base_stats.max_mana - 100.0).abs() < 1e-6);
    eng.switch_unit_form(&rell, Some("mounted".into()));
    assert!((rell.borrow().base_stats.max_mana - 55.0).abs() < 1e-6);

    // 5. PvP-only flag prevents PvE Fame gain on royalty_brawler, and Bodyguard removes teamwide buff when last owner dies.
    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    let b3 = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p_a = Player::new(1, Team::TEAM_1, gp.clone());
    let p_b = Player::new(2, Team::TEAM_2, gp.clone());
    let illaoi = microautochess::unit::Unit::new(UnitType::new("royalty_brawler"), UnitRarity::UNCOMMON, Team::TEAM_1, gp.clone());
    illaoi.borrow_mut().position = Some((2, 2));
    illaoi.borrow_mut().current_mana = 90.0;
    b3.borrow_mut().cells.get_mut(&(2, 2)).unwrap().place_unit(&illaoi);
    p_a.borrow_mut().units_on_board.insert((2, 2), Some(illaoi.clone()));
    let dummy = microautochess::unit::Unit::new(UnitType::new("umbra"), UnitRarity::EPIC, Team::TEAM_2, gp.clone());
    dummy.borrow_mut().position = Some((2, 3));
    dummy.borrow_mut().base_stats.health = 5000.0;
    dummy.borrow_mut().current_health = 5000.0;
    b3.borrow_mut().cells.get_mut(&(2, 3)).unwrap().place_unit(&dummy);
    p_b.borrow_mut().units_on_board.insert((2, 3), Some(dummy));
    let mut pve_eng = CombatEngine::new(b3, p_a, p_b, Some(1), None, Some(gp));
    pve_eng.is_pvp_combat = false;
    for _ in 0..10 {
        pve_eng.execute_delayed_frame();
    }
    assert!(pve_eng.meta_events.is_empty(), "PvE combat must not emit metaRequirePvp Fame events");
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

#[test]
fn wave_p2_selectors_emblems_and_upgrades_test() {
    use microautochess::dto::{PlayerAction, PlayerActionType};
    use microautochess::items::{Item, ItemType};
    use microautochess::manager::PvPGameManager;
    use microautochess::traits::{self, TraitType};
    use microautochess::types::{PvPGamePhase, UnitRarity};
    use microautochess::unit::Unit;
    use std::cell::RefCell;

    // 1. Default GameParams stays isolated from 19_2 overlay items.
    let def = GameParams::default();
    assert!(!def.item_definitions.contains_key(&ItemType::new("steel_bias")));
    assert!(!def.item_definitions.contains_key(&ItemType::new("record_contract")));
    assert!(!def.item_definitions.contains_key(&ItemType::new("emblem_steel_encore")));
    let def_basics = def.basic_item_types();
    let def_combined = def.combined_item_types();

    // 2. 19_2 overlay loads selectors + 28 emblems, all excluded from basic/combined pools.
    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    gp.validate().unwrap();
    let bias_ty = ItemType::new("steel_bias");
    let contract_ty = ItemType::new("record_contract");
    let flip_ty = ItemType::new("record_side_flip");
    let emb_ty = ItemType::new("emblem_steel_encore");
    assert!(gp.item_definitions.contains_key(&bias_ty));
    assert!(gp.item_definitions.contains_key(&contract_ty));
    assert!(gp.item_definitions.contains_key(&flip_ty));
    assert!(gp.item_definitions.contains_key(&emb_ty));
    let emblem_count = gp
        .item_definitions
        .values()
        .filter(|d| d.grants_trait.is_some())
        .count();
    assert_eq!(emblem_count, 28, "expected 28 overlay emblems");
    assert_eq!(gp.bag_component_item_types().len(), def.bag_component_item_types().len());
    assert_eq!(gp.basic_item_types().len(), def_basics.len() + 2);
    assert_eq!(gp.combined_item_types().len(), def_combined.len());
    assert!(!gp.basic_item_types().contains(&bias_ty));
    assert!(!gp.basic_item_types().contains(&emb_ty));

    // 3. Set up a PvPGameManager in PREPARATION phase to exercise reusable/consumable selectors & emblems.
    let mut mgr = PvPGameManager::new(2, Some(gp.clone()), Some(42));
    mgr.start_game();
    mgr.phase = PvPGamePhase::PREPARATION;
    let p1 = mgr.get_player(1);
    let b1 = mgr.get_board(1);
    p1.borrow_mut().max_units_on_board = 8;
    p1.borrow_mut().item_inventory.clear();

    let spawn = |key: &str, col: i32| {
        let u = Unit::new(UnitType::new(key), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
        let ok = b1.borrow_mut().place_board_unit(&u, (col, 0));
        assert!(ok, "failed to place {key}");
        u
    };
    let equip = |mgr: &mut PvPGameManager, item: Rc<RefCell<Item>>, unit: Rc<RefCell<Unit>>| -> bool {
        let mut act = PlayerAction::new(1, PlayerActionType::EQUIP_ITEM);
        act.equip_item = Some(item);
        act.equip_target_unit = Some(unit);
        mgr.enqueue_action(act);
        mgr.process_pending_actions();
        mgr.get_last_action_result(1).map(|r| r.success).unwrap_or(false)
    };

    // Place 3 steel_encore units -> grants 1 steel_bias token.
    let u1 = spawn("pit_brawler", 0);
    let u2 = spawn("reaper_shade", 1);
    let u3 = spawn("echo_marksman", 2);
    traits::recalculate_trait_bonuses(&p1);
    let bias_items = |p: &Rc<RefCell<microautochess::player::Player>>| -> Vec<Rc<RefCell<Item>>> {
        p.borrow()
            .item_inventory
            .iter()
            .filter(|i| i.borrow().item_type == bias_ty)
            .cloned()
            .collect()
    };
    assert_eq!(bias_items(&p1).len(), 1, "3 steel_encore should grant 1 steel_bias");

    // Verify per-member bonuses apply across the team (pit_brawler +75 HP, reaper_shade +7 AD, echo_marksman +0.10 crit).
    let filler = spawn("umbra", 6);
    traits::recalculate_trait_bonuses(&p1);
    let base_umbra = &gp.units[&UnitType::new("umbra")];
    assert!(
        (filler.borrow().get_max_health() - (base_umbra.base_stats.health + 75.0)).abs() < 1e-4,
        "expected +75 HP from pit_brawler, got {}",
        filler.borrow().get_max_health()
    );
    assert!(
        (filler.borrow().get_ad() - (base_umbra.base_stats.ad + 7.0)).abs() < 1e-4,
        "expected +7 AD from reaper_shade, got {}",
        filler.borrow().get_ad()
    );
    assert!(
        (filler.borrow().get_crit_rate() - (base_umbra.base_stats.crit_rate + 0.10)).abs() < 1e-4,
        "expected +0.10 crit rate from echo_marksman"
    );

    // Non-trait unit rejects steel_bias.
    let bias1 = bias_items(&p1)[0].clone();
    assert!(!equip(&mut mgr, bias1.clone(), filler.clone()));

    // Apply bias1 to u1 -> stays in inventory, u1 gets tag; re-apply to u2 -> moves tag off u1 onto u2.
    assert!(equip(&mut mgr, bias1.clone(), u1.clone()));
    assert!(u1.borrow().persistent_tags.contains("bias"));
    assert_eq!(bias_items(&p1).len(), 1);
    assert!(equip(&mut mgr, bias1.clone(), u2.clone()));
    assert!(!u1.borrow().persistent_tags.contains("bias"));
    assert!(u2.borrow().persistent_tags.contains("bias"));

    // Place 2 more steel_encore units (total 5) -> grants 2nd steel_bias token.
    let u4 = spawn("bastion_bull", 3);
    let u5 = spawn("stage_luminary", 4);
    traits::recalculate_trait_bonuses(&p1);
    let biases = bias_items(&p1);
    assert_eq!(biases.len(), 2, "5 steel_encore should grant 2 steel_bias tokens");
    let bias2 = biases.iter().find(|i| !Rc::ptr_eq(i, &bias1)).unwrap().clone();

    // Cannot select u2 twice; can select u1 with bias2.
    assert!(!equip(&mut mgr, bias2.clone(), u2.clone()));
    assert!(equip(&mut mgr, bias2.clone(), u1.clone()));
    assert!(u1.borrow().persistent_tags.contains("bias"));
    assert!(u2.borrow().persistent_tags.contains("bias"));

    // Drop from 5 -> 4 -> removes 1 token and strips its tag; drop below 3 -> removes remaining token & tag.
    let remove_board = |u: &Rc<RefCell<Unit>>| {
        let pos = u.borrow().position.unwrap();
        b1.borrow_mut().remove_unit(pos);
    };
    remove_board(&u5);
    traits::recalculate_trait_bonuses(&p1);
    assert_eq!(bias_items(&p1).len(), 1);
    let remaining_tagged = [&u1, &u2]
        .iter()
        .filter(|u| u.borrow().persistent_tags.contains("bias"))
        .count();
    assert_eq!(remaining_tagged, 1, "removing 2nd token must strip its unit's tag");

    remove_board(&u4);
    remove_board(&u3);
    traits::recalculate_trait_bonuses(&p1);
    assert_eq!(bias_items(&p1).len(), 0);
    assert!(!u1.borrow().persistent_tags.contains("bias"));
    assert!(!u2.borrow().persistent_tags.contains("bias"));

    // 4. One-shot consumable (record_contract) grants tag and is removed from inventory.
    let contract = Rc::new(RefCell::new(Item::new(contract_ty)));
    p1.borrow_mut().item_inventory.push(contract.clone());
    assert!(equip(&mut mgr, contract.clone(), filler.clone()));
    assert!(filler.borrow().persistent_tags.contains("record_contract"));
    assert!(!p1.borrow().item_inventory.iter().any(|i| Rc::ptr_eq(i, &contract)));

    // 5. Reusable flag toggle (record_side_flip) toggles player.flags and stays in inventory.
    let flipper = Rc::new(RefCell::new(Item::new(flip_ty)));
    p1.borrow_mut().item_inventory.push(flipper.clone());
    assert!(!p1.borrow().flags.contains("record_side_b"));
    assert!(equip(&mut mgr, flipper.clone(), filler.clone()));
    assert!(p1.borrow().flags.contains("record_side_b"));
    assert!(p1.borrow().item_inventory.iter().any(|i| Rc::ptr_eq(i, &flipper)));
    assert!(equip(&mut mgr, flipper.clone(), filler.clone()));
    assert!(!p1.borrow().flags.contains("record_side_b"));

    // 6. Emblem increments trait count and does not combine with basic items.
    let emb = Rc::new(RefCell::new(Item::new(emb_ty)));
    let basic = Rc::new(RefCell::new(Item::new(gp.basic_item_types()[0])));
    p1.borrow_mut().item_inventory.push(emb.clone());
    p1.borrow_mut().item_inventory.push(basic.clone());
    assert!(equip(&mut mgr, basic.clone(), filler.clone()));
    assert!(equip(&mut mgr, emb.clone(), filler.clone()));
    assert_eq!(filler.borrow().equipped_items.len(), 2, "emblem must not combine with basic item");
    // u1 + u2 + filler(with emblem) = 3 steel_encore -> 1 steel_bias token granted again!
    let board_units: Vec<_> = p1.borrow().units_on_board.values().flatten().cloned().collect();
    assert_eq!(
        traits::count_traits(&board_units, Some(&gp))
            .get(&TraitType::new("steel_encore"))
            .copied()
            .unwrap_or(0),
        3
    );
    assert_eq!(bias_items(&p1).len(), 1);
}

#[test]
fn wave_p3_combat_trait_fidelity_test() {
    use microautochess::board::{Board, BoardKind};
    use microautochess::combat::CombatEngine;
    use microautochess::items::Item;
    use microautochess::player::Player;
    use microautochess::status::Damage;
    use microautochess::traits;
    use microautochess::types::{DamageType, UnitRarity};
    use microautochess::unit::Unit;
    use std::cell::RefCell;

    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    gp.validate().unwrap();

    // 1. Dedicated summon units exist and are non-shoppable (rarity: None).
    for key in ["infernal_idol", "iron_ghoul", "iron_maiden"] {
        let entry = gp.units.get(&UnitType::new(key)).expect(key);
        assert!(entry.rarity.is_none(), "{key} must have rarity: null");
    }

    // 2. Velvet Blues 2 soul-link: 70% damage redirect from velvet_arcanist to bass_lancer, 25% heal on dealt.
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let arcanist = Unit::new(UnitType::new("velvet_arcanist"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    let lancer = Unit::new(UnitType::new("bass_lancer"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    let foe = Unit::new(UnitType::new("umbra"), UnitRarity::EPIC, Team::TEAM_2, gp.clone());
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    p1.borrow_mut().max_units_on_board = 6;
    p2.borrow_mut().max_units_on_board = 6;
    assert!(board.borrow_mut().place_board_unit(&arcanist, (0, 0)));
    assert!(board.borrow_mut().place_board_unit(&lancer, (2, 0)));
    assert!(board.borrow_mut().place_board_unit(&foe, (5, 0)));
    let _eng = CombatEngine::new(board, p1, p2, Some(7), None, Some(gp.clone()));
    let arc_hp0 = arcanist.borrow().current_health;
    let lan_hp0 = lancer.borrow().current_health;
    let hit = Damage {
        value: 100.0,
        frame_number: 1,
        dmg_type: Some(DamageType::TRUE),
        ..Damage::new(100.0, 1)
    };
    Unit::take_damage(&arcanist, hit, Some(&foe), "Test");
    // 70 redirected to lancer, 30 left on arcanist.
    assert!((arc_hp0 - arcanist.borrow().current_health - 30.0).abs() < 1e-3);
    assert!((lan_hp0 - lancer.borrow().current_health - 70.0).abs() < 1e-3);
    // Arcanist deals 200 true damage -> lancer heals 50.
    let lan_hp1 = lancer.borrow().current_health;
    let strike = Damage {
        value: 200.0,
        frame_number: 2,
        dmg_type: Some(DamageType::TRUE),
        ..Damage::new(200.0, 2)
    };
    Unit::take_damage(&foe, strike, Some(&arcanist), "TestStrike");
    assert!((lancer.borrow().current_health - (lan_hp1 + 50.0)).abs() < 1e-3);

    // 3. Chart Topper 2 TOP_N_ITEMS_OWNERS: unit with more items gets +32 AD (+12 base +20), other gets +12.
    let b_ct = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p_ct = Player::new(1, Team::TEAM_1, gp.clone());
    p_ct.borrow_mut().max_units_on_board = 4;
    b_ct.borrow_mut().players.insert(Team::TEAM_1, p_ct.clone());
    let g1 = Unit::new(UnitType::new("boom_gunner"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let g2 = Unit::new(UnitType::new("arcade_gunner"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    let basic_no_ad = gp
        .basic_item_types()
        .into_iter()
        .find(|it| {
            gp.item_definitions[it]
                .bonuses
                .iter()
                .all(|b| b.stat != microautochess::types::StatType::AD)
        })
        .unwrap();
    g1.borrow_mut().equipped_items.push(Rc::new(RefCell::new(Item::new(basic_no_ad))));
    assert!(b_ct.borrow_mut().place_board_unit(&g1, (0, 0)));
    assert!(b_ct.borrow_mut().place_board_unit(&g2, (1, 0)));
    traits::recalculate_trait_bonuses(&p_ct);
    let g1_base_ad = gp.units[&UnitType::new("boom_gunner")].base_stats.ad;
    let g2_base_ad = gp.units[&UnitType::new("arcade_gunner")].base_stats.ad;
    assert!((g1.borrow().get_ad() - (g1_base_ad + 32.0)).abs() < 1e-3);
    assert!((g2.borrow().get_ad() - (g2_base_ad + 12.0)).abs() < 1e-3);

    // 4. Star Quartet: 2 clones at 1-star, copying only combined items (not basic items).
    let b_sq = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p_sq1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p_sq2 = Player::new(2, Team::TEAM_2, gp.clone());
    p_sq1.borrow_mut().max_units_on_board = 6;
    p_sq2.borrow_mut().max_units_on_board = 6;
    b_sq.borrow_mut().players.insert(Team::TEAM_1, p_sq1.clone());
    b_sq.borrow_mut().players.insert(Team::TEAM_2, p_sq2.clone());
    let dancer = Unit::new(UnitType::new("plume_dancer"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    let combined_ty = gp.combined_item_types()[0];
    let basic_ty = gp.basic_item_types()[0];
    dancer.borrow_mut().equipped_items.push(Rc::new(RefCell::new(Item::new(combined_ty))));
    dancer.borrow_mut().equipped_items.push(Rc::new(RefCell::new(Item::new(basic_ty))));
    let dummy_sq = Unit::new(UnitType::new("umbra"), UnitRarity::EPIC, Team::TEAM_2, gp.clone());
    assert!(b_sq.borrow_mut().place_board_unit(&dancer, (1, 1)));
    assert!(b_sq.borrow_mut().place_board_unit(&dummy_sq, (5, 1)));
    let eng_sq = CombatEngine::new(b_sq, p_sq1, p_sq2, Some(11), None, Some(gp.clone()));
    assert_eq!(eng_sq.summons.len(), 2, "1-star Star Quartet must summon 2 clones");
    for s in &eng_sq.summons {
        let sb = s.borrow();
        assert_eq!(sb.equipped_items.len(), 1, "clone must copy only combined item");
        assert_eq!(sb.equipped_items[0].borrow().item_type, combined_ty);
    }

    // 5. Heavy Chord 3: spawns exactly 1 infernal_idol (teamLimit: 1).
    let b_hc = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p_hc1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p_hc2 = Player::new(2, Team::TEAM_2, gp.clone());
    p_hc1.borrow_mut().max_units_on_board = 6;
    p_hc2.borrow_mut().max_units_on_board = 6;
    b_hc.borrow_mut().players.insert(Team::TEAM_1, p_hc1.clone());
    b_hc.borrow_mut().players.insert(Team::TEAM_2, p_hc2.clone());
    for (i, k) in ["chord_archer", "devil_scholar", "hook_duelist"].iter().enumerate() {
        let u = Unit::new(UnitType::new(k), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
        assert!(b_hc.borrow_mut().place_board_unit(&u, (i as i32, 0)));
    }
    let dummy_hc = Unit::new(UnitType::new("umbra"), UnitRarity::EPIC, Team::TEAM_2, gp.clone());
    assert!(b_hc.borrow_mut().place_board_unit(&dummy_hc, (5, 0)));
    let eng_hc = CombatEngine::new(b_hc, p_hc1, p_hc2, Some(13), None, Some(gp.clone()));
    let idols = eng_hc
        .summons
        .iter()
        .filter(|s| s.borrow().unit_type == UnitType::new("infernal_idol"))
        .count();
    assert_eq!(idols, 1, "Heavy Chord 3 must summon exactly 1 infernal_idol");

    // 6. Star Idols 3 (MAX_MANA_PCT -8%) & Projectile Echo 2 (echo_scale 0.25).
    let b_si = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p_si1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p_si2 = Player::new(2, Team::TEAM_2, gp.clone());
    p_si1.borrow_mut().max_units_on_board = 6;
    p_si2.borrow_mut().max_units_on_board = 6;
    b_si.borrow_mut().players.insert(Team::TEAM_1, p_si1.clone());
    b_si.borrow_mut().players.insert(Team::TEAM_2, p_si2.clone());
    let cm = Unit::new(UnitType::new("confetti_mage"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    cm.borrow_mut().level = 3; // 3 total Star Idols stars!
    let tg = Unit::new(UnitType::new("twin_gunner"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let dummy_si = Unit::new(UnitType::new("umbra"), UnitRarity::EPIC, Team::TEAM_2, gp.clone());
    assert!(b_si.borrow_mut().place_board_unit(&cm, (0, 0)));
    assert!(b_si.borrow_mut().place_board_unit(&tg, (1, 0)));
    assert!(b_si.borrow_mut().place_board_unit(&dummy_si, (5, 0)));
    let _eng_si = CombatEngine::new(b_si, p_si1, p_si2, Some(17), None, Some(gp.clone()));
    let base_mm = gp.units[&UnitType::new("confetti_mage")].base_stats.max_mana;
    assert!((cm.borrow().get_max_mana() - base_mm * 0.92).abs() < 1e-3);
    assert!((cm.borrow().get_echo_spell_scale() - 0.25).abs() < 1e-3);

    // 7. Neon Synth: healing_and_shielding_received accumulator + 40% shield below 35% HP.
    let b_ns = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p_ns1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p_ns2 = Player::new(2, Team::TEAM_2, gp.clone());
    p_ns1.borrow_mut().max_units_on_board = 4;
    p_ns2.borrow_mut().max_units_on_board = 4;
    b_ns.borrow_mut().players.insert(Team::TEAM_1, p_ns1.clone());
    b_ns.borrow_mut().players.insert(Team::TEAM_2, p_ns2.clone());
    let garen = Unit::new(UnitType::new("neon_paladin"), UnitRarity::UNCOMMON, Team::TEAM_1, gp.clone());
    let dummy_ns = Unit::new(UnitType::new("umbra"), UnitRarity::EPIC, Team::TEAM_2, gp.clone());
    assert!(b_ns.borrow_mut().place_board_unit(&garen, (0, 0)));
    assert!(b_ns.borrow_mut().place_board_unit(&dummy_ns, (5, 0)));
    let mut eng_ns = CombatEngine::new(b_ns, p_ns1, p_ns2, Some(19), None, Some(gp.clone()));
    Unit::heal(
        &garen,
        Damage { value: 1000.0, heal: true, frame_number: 1, ..Damage::new(1000.0, 1) },
        None,
        "TestHeal",
    );
    assert!((garen.borrow().healing_and_shielding_received - 1000.0).abs() < 1e-3);
    let g_mh = garen.borrow().get_max_health();
    Unit::take_damage(
        &garen,
        Damage { value: g_mh * 0.70, frame_number: 1, dmg_type: Some(DamageType::TRUE), ..Damage::new(g_mh * 0.70, 1) },
        Some(&dummy_ns),
        "Chunk",
    );
    eng_ns.execute_delayed_frame();
    let total_shield: f64 = garen
        .borrow()
        .active_status_effects
        .iter()
        .map(|e| e.shield_amount)
        .sum();
    assert!((total_shield - 400.0).abs() < 1.0, "expected ~400 shield (40% of 1000), got {total_shield}");

    // 8. Iron Metal 3: ENEMY_BELOW_HP executes enemy below 10% HP and spawns iron_ghoul.
    let b_im = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p_im1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p_im2 = Player::new(2, Team::TEAM_2, gp.clone());
    p_im1.borrow_mut().max_units_on_board = 6;
    p_im2.borrow_mut().max_units_on_board = 6;
    b_im.borrow_mut().players.insert(Team::TEAM_1, p_im1.clone());
    b_im.borrow_mut().players.insert(Team::TEAM_2, p_im2.clone());
    for (i, k) in ["boulder_thrower", "dirge_bassist", "iron_overlord"].iter().enumerate() {
        let u = Unit::new(UnitType::new(k), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
        assert!(b_im.borrow_mut().place_board_unit(&u, (i as i32, 0)));
    }
    let victim = Unit::new(UnitType::new("umbra"), UnitRarity::EPIC, Team::TEAM_2, gp.clone());
    assert!(b_im.borrow_mut().place_board_unit(&victim, (5, 0)));
    let mut eng_im = CombatEngine::new(b_im, p_im1, p_im2, Some(23), None, Some(gp));
    let v_mh = victim.borrow().get_max_health();
    Unit::take_damage(
        &victim,
        Damage { value: v_mh * 0.92, frame_number: 1, dmg_type: Some(DamageType::TRUE), ..Damage::new(v_mh * 0.92, 1) },
        None,
        "Nuke",
    );
    assert!(victim.borrow().is_alive());
    eng_im.execute_delayed_frame();
    assert!(!victim.borrow().is_alive(), "Iron Metal 3 must execute enemy below 10% HP");
    assert!(
        eng_im.summons.iter().any(|s| s.borrow().unit_type == UnitType::new("iron_ghoul")),
        "Iron Metal 3 must summon an iron_ghoul"
    );
}

#[test]
fn wave_p4_tokens_four_star_tracks_and_followups_test() {
    use microautochess::board::{Board, BoardKind};
    use microautochess::combat::CombatEngine;
    use microautochess::dto::{PlayerAction, PlayerActionType};
    use microautochess::items::Item;
    use microautochess::manager::PvPGameManager;
    use microautochess::params::ScalingValue;
    use microautochess::player::Player;
    use microautochess::traits;
    use microautochess::types::{PvPGamePhase, UnitRarity};
    use microautochess::unit::Unit;
    use std::cell::RefCell;

    // 1. Generalized 4-star+ fallback scaling.
    let varying = ScalingValue::PerStar(vec![100.0, 150.0, 225.0]);
    assert!((varying.at_level_with_fallback(3, 1.5, false) - 225.0).abs() < 1e-6);
    assert!((varying.at_level_with_fallback(4, 1.5, false) - 337.5).abs() < 1e-6);
    assert!((varying.at_level_with_fallback(4, 1.5, true) - 225.0).abs() < 1e-6); // no_extrapolate
    let constant = ScalingValue::PerStar(vec![2.0, 2.0, 2.0]);
    assert!((constant.at_level_with_fallback(4, 1.5, false) - 2.0).abs() < 1e-6); // stays clamped
    let scalar = ScalingValue::Scalar(50.0);
    assert!((scalar.at_level_with_fallback(4, 1.5, false) - 50.0).abs() < 1e-6);

    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    assert_eq!(gp.max_star_level, 4);
    assert!((gp.star_health_multiplier(4) - 5.83).abs() < 1e-6);
    assert!((gp.star_health_multiplier(5) - 5.83 * 1.8).abs() < 1e-6);
    assert!((gp.star_attack_multiplier(4) - 3.38).abs() < 1e-6);

    // 2. 0-slot draggable placeable tokens (Summer Band 3 Beach Instrument).
    let mut mgr = PvPGameManager::new(2, Some(gp.clone()), Some(101));
    mgr.start_game();
    mgr.phase = PvPGamePhase::PREPARATION;
    let p1 = mgr.get_player(1);
    let b1 = mgr.get_board(1);
    p1.borrow_mut().max_units_on_board = 6;
    let sb1 = Unit::new(UnitType::new("beach_croc"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let sb2 = Unit::new(UnitType::new("gem_guardian"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let sb3 = Unit::new(UnitType::new("paddle_spark"), UnitRarity::UNCOMMON, Team::TEAM_1, gp.clone());
    assert!(b1.borrow_mut().place_board_unit(&sb1, (1, 0)));
    assert!(b1.borrow_mut().place_board_unit(&sb2, (2, 0)));
    assert!(b1.borrow_mut().place_board_unit(&sb3, (4, 0)));
    traits::recalculate_trait_bonuses(&p1);
    let mut tok_rng = microautochess::rng::DeterministicRandom::new(7);
    traits::reconcile_trait_tokens(&p1, &b1, Some(&mut tok_rng));
    let tokens: Vec<_> = p1
        .borrow()
        .units_on_board
        .values()
        .flatten()
        .filter(|u| u.borrow().unit_type == UnitType::new("beach_instrument"))
        .cloned()
        .collect();
    assert_eq!(tokens.len(), 1, "Summer Band 3 must spawn 1 beach_instrument token");
    assert_eq!(p1.borrow().used_board_slots(), 3, "beach_instrument must consume 0 board slots");
    let tok = tokens[0].clone();
    let tok_pos = tok.borrow().position.unwrap();
    // Draggable token can be moved to an empty hex, but cannot be sold or equipped.
    let dest = if tok_pos == (0, 0) { (0, 1) } else { (0, 0) };
    let mut mv_act = PlayerAction::new(1, PlayerActionType::MOVE_UNIT);
    mv_act.from_position = Some(tok_pos);
    mv_act.to_position = Some(dest);
    mgr.enqueue_action(mv_act);
    mgr.process_pending_actions();
    assert!(mgr.get_last_action_result(1).unwrap().success, "beach_instrument must be movable");

    // Token cannot be sold or equipped with items.
    let mut sell_act = PlayerAction::new(1, PlayerActionType::SELL_UNIT);
    sell_act.target_unit = Some(tok.clone());
    mgr.enqueue_action(sell_act);
    mgr.process_pending_actions();
    assert!(!mgr.get_last_action_result(1).unwrap().success);

    let it = Rc::new(RefCell::new(Item::new(gp.basic_item_types()[0])));
    p1.borrow_mut().item_inventory.push(it.clone());
    let mut eq_act = PlayerAction::new(1, PlayerActionType::EQUIP_ITEM);
    eq_act.equip_item = Some(it);
    eq_act.equip_target_unit = Some(tok.clone());
    mgr.enqueue_action(eq_act);
    mgr.process_pending_actions();
    assert!(!mgr.get_last_action_result(1).unwrap().success);

    // Removing 1 Summer Band unit despawns the beach_instrument token.
    let sb3_pos = sb3.borrow().position.unwrap();
    b1.borrow_mut().remove_unit(sb3_pos);
    traits::recalculate_trait_bonuses(&p1);
    traits::reconcile_trait_tokens(&p1, &b1, Some(&mut tok_rng));
    assert!(
        !p1.borrow()
            .units_on_board
            .values()
            .flatten()
            .any(|u| u.borrow().unit_type == UnitType::new("beach_instrument")),
        "dropping Summer Band below 3 must despawn beach_instrument"
    );

    // 3. Shared reward tracks: repeatable volt_spark_combats + Hype threshold.
    let g0 = p1.borrow().gold;
    let inv0 = p1.borrow().item_inventory.len();
    p1.borrow_mut().trait_counters.insert("volt_spark_combats".into(), 2.0);
    mgr.evaluate_reward_tracks(1);
    assert_eq!(p1.borrow().gold, g0 + 3, "volt_spark track grants 3 gold at 2 combats");
    assert_eq!(p1.borrow().item_inventory.len(), inv0 + 1, "volt_spark track grants 1 component");
    assert!((p1.borrow().trait_counters["volt_spark_combats"] - 0.0).abs() < 1e-6);

    // 4. Kobuko (hype_bear) gains 75% of Hype counter as bonus HP.
    let b_hb = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p_hb1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p_hb2 = Player::new(2, Team::TEAM_2, gp.clone());
    p_hb1.borrow_mut().max_units_on_board = 4;
    p_hb2.borrow_mut().max_units_on_board = 4;
    p_hb1.borrow_mut().trait_counters.insert("hype".into(), 200.0);
    b_hb.borrow_mut().players.insert(Team::TEAM_1, p_hb1.clone());
    b_hb.borrow_mut().players.insert(Team::TEAM_2, p_hb2.clone());
    let bear = Unit::new(UnitType::new("hype_bear"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let dummy = Unit::new(UnitType::new("umbra"), UnitRarity::EPIC, Team::TEAM_2, gp.clone());
    assert!(b_hb.borrow_mut().place_board_unit(&bear, (0, 0)));
    assert!(b_hb.borrow_mut().place_board_unit(&dummy, (5, 0)));
    let base_bear_hp = gp.units[&UnitType::new("hype_bear")].base_stats.health;
    let _eng_hb = CombatEngine::new(b_hb, p_hb1, p_hb2, Some(29), None, Some(gp.clone()));
    assert!(
        (bear.borrow().get_max_health() - (base_bear_hp + 150.0)).abs() < 1e-3,
        "expected +150 HP (75% of 200 Hype), got {}",
        bear.borrow().get_max_health()
    );

    // 5. Card Barista shop-card draw when rerolled.
    let cb = Unit::new(UnitType::new("card_barista"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    assert!(b1.borrow_mut().place_board_unit(&cb, (3, 0)));
    p1.borrow_mut().rerolls_this_turn = 1;
    let g_before = p1.borrow().gold;
    let inv_before = p1.borrow().item_inventory.len();
    let bench_before = p1.borrow().bench.values().flatten().count();
    mgr.resolve_shop_card_draws(1);
    let gained_anything = p1.borrow().gold > g_before
        || p1.borrow().item_inventory.len() > inv_before
        || p1.borrow().bench.values().flatten().count() > bench_before;
    assert!(gained_anything, "card_barista must grant loot when shop was rerolled");
}

#[test]
fn wave_p5_unlockables_engine_and_symphony_test() {
    use microautochess::board::{Board, BoardKind};
    use microautochess::combat::CombatEngine;
    use microautochess::items::{Item, ItemType};
    use microautochess::manager::PvPGameManager;
    use microautochess::player::Player;
    use microautochess::status::StatusEffect;
    use microautochess::types::{PvPGamePhase, UnitRarity};
    use microautochess::unit::Unit;
    use std::cell::RefCell;

    let mut gp_raw = GameParams::with_roster_overlay("19_2").unwrap();
    gp_raw.validate().unwrap();
    assert!(!gp_raw.enforce_unit_unlocks, "enforceUnitUnlocks should default to false");

    // 1. Exactly 32 unlockable units, each with >= 1 unlock condition.
    let unlockables: Vec<_> = gp_raw
        .units
        .iter()
        .filter(|(_, e)| e.unlockable)
        .collect();
    assert_eq!(unlockables.len(), 32, "expected 32 unlockable 19_2 units");
    for (ut, e) in &unlockables {
        assert!(!e.unlock_conditions.is_empty(), "{ut:?} missing unlockConditions");
    }

    // 2. When enforce_unit_unlocks = true, starting shop excludes locked units.
    gp_raw.enforce_unit_unlocks = true;
    let gp = Rc::new(gp_raw);
    let mut mgr = PvPGameManager::new(2, Some(gp.clone()), Some(77));
    mgr.start_game();
    mgr.phase = PvPGamePhase::PREPARATION;
    let p1 = mgr.get_player(1);
    let b1 = mgr.get_board(1);
    for slot in p1.borrow().shop_units.iter().flatten() {
        let ut = slot.borrow().unit_type;
        assert!(
            !gp.units[&ut].unlockable,
            "locked unlockable {ut:?} appeared in initial shop"
        );
    }

    // 3. FieldUnit (ember_bear): 2-star pyro_fan with 1 item.
    p1.borrow_mut().max_units_on_board = 10;
    let annie = Unit::new(UnitType::new("pyro_fan"), UnitRarity::UNCOMMON, Team::TEAM_1, gp.clone());
    annie.borrow_mut().level = 2;
    annie.borrow_mut().equipped_items.push(Rc::new(RefCell::new(Item::new(ItemType::new("linked_mail")))));
    assert!(b1.borrow_mut().place_board_unit(&annie, (0, 2)));
    mgr.evaluate_unlocks(1, false);
    assert!(p1.borrow().unlocked_units.contains(&UnitType::new("ember_bear")));

    // 4. FieldUnitWithItems (frontier_lariat): level 7 + linked_mail on a caster (echo_marksman in back row).
    let caster = Unit::new(UnitType::new("echo_marksman"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    caster.borrow_mut().equipped_items.push(Rc::new(RefCell::new(Item::new(ItemType::new("linked_mail")))));
    assert!(b1.borrow_mut().place_board_unit(&caster, (0, 0)));
    p1.borrow_mut().level = 7;
    mgr.evaluate_unlocks(1, false);
    assert!(p1.borrow().unlocked_units.contains(&UnitType::new("frontier_lariat")));

    // 5. MinEndCombatGold (abyss_reaper): level 7 + 85 gold only unlocks at end of combat.
    p1.borrow_mut().gold = 85;
    mgr.evaluate_unlocks(1, false);
    assert!(!p1.borrow().unlocked_units.contains(&UnitType::new("abyss_reaper")));
    mgr.evaluate_unlocks(1, true);
    assert!(p1.borrow().unlocked_units.contains(&UnitType::new("abyss_reaper")));

    // 6. Streak (plume_dancer): level 8 + 3-loss streak.
    p1.borrow_mut().level = 8;
    p1.borrow_mut().loss_streak = 3;
    mgr.evaluate_unlocks(1, true);
    assert!(p1.borrow().unlocked_units.contains(&UnitType::new("plume_dancer")));

    // 7. ExactFrontRowCount (opera_phantom): level 8 + exactly 1 unit in front 2 rows (annie at y=2).
    assert!(p1.borrow().unlocked_units.contains(&UnitType::new("opera_phantom")));

    // 8. NotUnlocked mutual exclusion: domino_blade blocks skate_kunoichi.
    p1.borrow_mut().trait_counters.insert("bling".into(), 320.0);
    mgr.evaluate_unlocks(1, false);
    assert!(p1.borrow().unlocked_units.contains(&UnitType::new("domino_blade")));
    // Now add 4x 3-star star_idols (= 12 stars) -> skate_kunoichi must stay locked.
    for (i, k) in ["fawn_guard", "confetti_mage", "solar_marshal", "fox_star"].iter().enumerate() {
        let u = Unit::new(UnitType::new(k), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
        u.borrow_mut().level = 3;
        assert!(b1.borrow_mut().place_board_unit(&u, (i as i32 + 1, 0)));
    }
    mgr.evaluate_unlocks(1, false);
    assert!(!p1.borrow().unlocked_units.contains(&UnitType::new("skate_kunoichi")));

    // 9. EachCostAdjacentToToken (wave_shaper) + early_rerolls (indie_singer).
    for c in 1..=5 {
        p1.borrow_mut().trait_counters.insert(format!("__token_cost:beach_instrument:{c}"), 1.0);
    }
    p1.borrow_mut().trait_counters.insert("early_rerolls".into(), 4.0);
    mgr.evaluate_unlocks(1, false);
    assert!(p1.borrow().unlocked_units.contains(&UnitType::new("wave_shaper")));
    assert!(p1.borrow().unlocked_units.contains(&UnitType::new("indie_singer")));

    // 10. Symphony per-enemy captivated-seconds: 2 enemies x 3s = 6s -> +1% bonus Damage Amp.
    let b_sy = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p_sy1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p_sy2 = Player::new(2, Team::TEAM_2, gp.clone());
    p_sy1.borrow_mut().max_units_on_board = 4;
    p_sy2.borrow_mut().max_units_on_board = 4;
    b_sy.borrow_mut().players.insert(Team::TEAM_1, p_sy1.clone());
    b_sy.borrow_mut().players.insert(Team::TEAM_2, p_sy2.clone());
    let s1 = Unit::new(UnitType::new("rose_dancer"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let s2 = Unit::new(UnitType::new("crimson_duelist"), UnitRarity::UNCOMMON, Team::TEAM_1, gp.clone());
    let e1 = Unit::new(UnitType::new("umbra"), UnitRarity::EPIC, Team::TEAM_2, gp.clone());
    let e2 = Unit::new(UnitType::new("umbra"), UnitRarity::EPIC, Team::TEAM_2, gp.clone());
    assert!(b_sy.borrow_mut().place_board_unit(&s1, (0, 0)));
    assert!(b_sy.borrow_mut().place_board_unit(&s2, (1, 0)));
    assert!(b_sy.borrow_mut().place_board_unit(&e1, (5, 7)));
    assert!(b_sy.borrow_mut().place_board_unit(&e2, (6, 7)));
    let mut eng = CombatEngine::new(b_sy, p_sy1, p_sy2, Some(31), None, Some(gp.clone()));
    let dur = eng.seconds_to_frames(10.0);
    let m1 = StatusEffect::create_mark("TestCap", "captivated", s1.borrow().id, Team::TEAM_1, dur, 1);
    let m2 = StatusEffect::create_mark("TestCap", "captivated", s1.borrow().id, Team::TEAM_1, dur, 1);
    e1.borrow_mut().active_status_effects.push(m1);
    e2.borrow_mut().active_status_effects.push(m2);
    let frames_3s = eng.seconds_to_frames(3.0) + 1;
    for _ in 0..frames_3s {
        eng.execute_delayed_frame();
    }
    let secs = eng.team_mark_secs.get(&(Team::TEAM_1, "captivated".into())).copied().unwrap_or(0.0);
    assert!(secs >= 6.0, "expected >= 6 enemy-seconds captivated, got {secs}");
    assert!(
        s1.borrow().get_damage_amp() >= 0.09 - 1e-6,
        "expected >= 0.09 Damage Amp (0.08 base + 0.01 per 6s), got {}",
        s1.borrow().get_damage_amp()
    );
}

#[test]
fn wave_p6_bespoke_ui_shop_items_hex_overlay_and_level11_test() {
    use microautochess::board::{Board, BoardKind};
    use microautochess::combat::CombatEngine;
    use microautochess::dto::{PlayerAction, PlayerActionType};
    use microautochess::items::ItemType;
    use microautochess::manager::PvPGameManager;
    use microautochess::player::Player;
    use microautochess::traits::{self, TraitType};
    use microautochess::types::{PvPGamePhase, UnitRarity};
    use microautochess::unit::Unit;
    use std::cell::RefCell;

    let gp_base = GameParams::with_roster_overlay("19_2").unwrap();
    gp_base.validate().unwrap();
    let gf = TraitType::new("guest_feature");
    let base_gf_count = gp_base.units.values().filter(|u| u.traits.contains(&gf)).count();

    // 1. RandomTraitAssignment deterministically adds guest_feature to 5 extra shoppable units.
    let mgr_a = PvPGameManager::new(2, Some(Rc::new(gp_base.clone())), Some(1234));
    let mgr_b = PvPGameManager::new(2, Some(Rc::new(gp_base.clone())), Some(1234));
    let mut gf_a: Vec<_> = mgr_a.params.units.iter().filter(|(_, u)| u.traits.contains(&gf)).map(|(k, _)| *k).collect();
    let mut gf_b: Vec<_> = mgr_b.params.units.iter().filter(|(_, u)| u.traits.contains(&gf)).map(|(k, _)| *k).collect();
    gf_a.sort();
    gf_b.sort();
    assert_eq!(gf_a.len(), base_gf_count + 5, "randomTraitAssignment must add 5 guest_feature units");
    assert_eq!(gf_a, gf_b, "randomTraitAssignment must be deterministic for the same seed");

    // 2. Spotlight Hex overlay: spawns in back corner, does NOT block placement, grants +6 AD/SP on hex.
    let mut gp_raw = gp_base.clone();
    // Boost mystic_flute weight so shop-item offer triggers reliably.
    gp_raw.item_definitions.get_mut(&ItemType::new("mystic_flute")).unwrap().shop_weight = 1_000_000.0;
    let gp = Rc::new(gp_raw);
    let mut mgr = PvPGameManager::new(2, Some(gp.clone()), Some(55));
    mgr.start_game();
    mgr.phase = PvPGamePhase::PREPARATION;
    let p1 = mgr.get_player(1);
    let b1 = mgr.get_board(1);
    p1.borrow_mut().max_units_on_board = 10;
    let sl1 = Unit::new(UnitType::new("solar_marshal"), UnitRarity::UNCOMMON, Team::TEAM_1, gp.clone());
    let sl2 = Unit::new(UnitType::new("stage_luminary"), UnitRarity::EPIC, Team::TEAM_1, gp.clone());
    assert!(b1.borrow_mut().place_board_unit(&sl1, (1, 0)));
    assert!(b1.borrow_mut().place_board_unit(&sl2, (2, 0)));
    traits::recalculate_trait_bonuses(&p1);
    let mut rng = microautochess::rng::DeterministicRandom::new(9);
    traits::reconcile_trait_hex_overlays(&p1, &b1, Some(&mut rng));
    assert_eq!(p1.borrow().hex_overlays.len(), 1, "Stage Lead 2 must spawn 1 spotlight_hex overlay");
    let (spot_pos, spot_tag) = {
        let pb = p1.borrow();
        let (&pos, tag) = pb.hex_overlays.iter().next().unwrap();
        (pos, tag.clone())
    };
    let max_x = b1.borrow().width - 1;
    assert_eq!(spot_tag, "spotlight_hex");
    assert!(spot_pos == (0, 0) || spot_pos == (max_x, 0), "spotlight_hex must be in back corner, got {spot_pos:?}");
    // Place unit directly ON the spotlight hex (must succeed!).
    let mut mv = PlayerAction::new(1, PlayerActionType::MOVE_UNIT);
    mv.from_position = Some((1, 0));
    mv.to_position = Some(spot_pos);
    mgr.enqueue_action(mv);
    mgr.process_pending_actions();
    assert!(mgr.get_last_action_result(1).unwrap().success, "unit must be placeable directly on spotlight_hex");
    assert_eq!(p1.borrow().used_board_slots(), 2, "spotlight_hex overlay must consume 0 board slots");

    // Verify combat stamps active_hex_tag and grants +6 AD / +6 SP on spotlight hex.
    let bc = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let pc1 = Player::new(1, Team::TEAM_1, gp.clone());
    let pc2 = Player::new(2, Team::TEAM_2, gp.clone());
    pc1.borrow_mut().max_units_on_board = 4;
    pc2.borrow_mut().max_units_on_board = 4;
    pc1.borrow_mut().hex_overlays.insert((0, 0), "spotlight_hex".into());
    bc.borrow_mut().players.insert(Team::TEAM_1, pc1.clone());
    bc.borrow_mut().players.insert(Team::TEAM_2, pc2.clone());
    let on_hex = Unit::new(UnitType::new("solar_marshal"), UnitRarity::UNCOMMON, Team::TEAM_1, gp.clone());
    let off_hex = Unit::new(UnitType::new("stage_luminary"), UnitRarity::EPIC, Team::TEAM_1, gp.clone());
    let foe = Unit::new(UnitType::new("umbra"), UnitRarity::EPIC, Team::TEAM_2, gp.clone());
    let base_ad_on = on_hex.borrow().get_ad();
    let base_sp_on = on_hex.borrow().get_spell_power();
    let base_ad_off = off_hex.borrow().get_ad();
    assert!(bc.borrow_mut().place_board_unit(&on_hex, (0, 0)));
    assert!(bc.borrow_mut().place_board_unit(&off_hex, (2, 0)));
    assert!(bc.borrow_mut().place_board_unit(&foe, (5, 7)));
    let _eng = CombatEngine::new(bc, pc1, pc2, Some(12), None, Some(gp.clone()));
    assert_eq!(on_hex.borrow().active_hex_tag.as_deref(), Some("spotlight_hex"));
    assert_eq!(off_hex.borrow().active_hex_tag, None);
    assert!((on_hex.borrow().get_ad() - (base_ad_on + 6.0)).abs() < 1e-3, "unit on spotlight_hex gets +6 AD");
    // stage_luminary also activates steel_encore 1 (+7 SP team-wide), so total is +13 SP.
    assert!(
        (on_hex.borrow().get_spell_power() - (base_sp_on + 13.0)).abs() < 1e-3,
        "unit on spotlight_hex gets +6 SP (+7 from steel_encore 1), got {}",
        on_hex.borrow().get_spell_power()
    );
    assert!((off_hex.borrow().get_ad() - base_ad_off).abs() < 1e-3, "unit off spotlight_hex gets no bonus");

    // 3. Weighted Composer shop item: buying increments composer_instruments, stays out of inventory.
    let malz = Unit::new(UnitType::new("discord_mage"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    assert!(b1.borrow_mut().place_board_unit(&malz, (3, 0)));
    p1.borrow_mut().level = 1; // 100% COMMON slots so mystic_flute is rolled immediately
    p1.borrow_mut().gold = 200;
    let inv0 = p1.borrow().item_inventory.len();
    let rr = PlayerAction::new(1, PlayerActionType::REROLL_SHOP);
    mgr.enqueue_action(rr);
    mgr.process_pending_actions();
    let flute_slot = p1
        .borrow()
        .shop_item_offers
        .iter()
        .position(|s| matches!(s, Some((it, _)) if *it == ItemType::new("mystic_flute")));
    let slot_idx = flute_slot.expect("mystic_flute should appear in shop with high shopWeight");
    let g_before = p1.borrow().gold;
    let mut buy = PlayerAction::new(1, PlayerActionType::BUY_UNIT);
    buy.shop_index = Some(slot_idx as i32);
    mgr.enqueue_action(buy);
    mgr.process_pending_actions();
    assert!(mgr.get_last_action_result(1).unwrap().success, "buying mystic_flute must succeed");
    assert_eq!(p1.borrow().gold, g_before - 1);
    assert!(p1.borrow().shop_item_offers[slot_idx].is_none());
    assert_eq!(p1.borrow().item_inventory.len(), inv0, "shopKeepInInventory: false keeps flute out of inventory");
    assert!((p1.borrow().trait_counters.get("composer_instruments").copied().unwrap_or(0.0) - 1.0).abs() < 1e-6);

    // 4. Sound Mix 2 SET_MIXER validation & owner/team scaling (idempotent across CombatEngine::new).
    let bm = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let pm1 = Player::new(1, Team::TEAM_1, gp.clone());
    let pm2 = Player::new(2, Team::TEAM_2, gp.clone());
    pm1.borrow_mut().max_units_on_board = 6;
    pm2.borrow_mut().max_units_on_board = 6;
    pm1.borrow_mut().mixer_allocation = [4, 4, 2, 0];
    bm.borrow_mut().players.insert(Team::TEAM_1, pm1.clone());
    bm.borrow_mut().players.insert(Team::TEAM_2, pm2.clone());
    let sm1 = Unit::new(UnitType::new("record_cat"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let sm2 = Unit::new(UnitType::new("umbra"), UnitRarity::EPIC, Team::TEAM_1, gp.clone());
    let ally = Unit::new(UnitType::new("beach_croc"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let sm1_ad0 = sm1.borrow().get_ad();
    let ally_ad0 = ally.borrow().get_ad();
    let ally_sp0 = ally.borrow().get_spell_power();
    assert!(bm.borrow_mut().place_board_unit(&sm1, (0, 0)));
    assert!(bm.borrow_mut().place_board_unit(&sm2, (1, 0)));
    assert!(bm.borrow_mut().place_board_unit(&ally, (2, 0)));
    traits::recalculate_trait_bonuses(&pm1);
    assert!((sm1.borrow().get_ad() - (sm1_ad0 + 4.0)).abs() < 1e-3, "mixer owner gets 100% AD");
    assert!((ally.borrow().get_ad() - (ally_ad0 + 2.0)).abs() < 1e-3, "mixer non-owner gets 50% AD");
    assert!((ally.borrow().get_spell_power() - (ally_sp0 + 2.0)).abs() < 1e-3, "mixer non-owner gets 50% SP");
    // Over-budget SET_MIXER fails on manager.
    let bad_mix = PlayerAction::set_mixer(1, [5, 5, 5, 5]);
    mgr.enqueue_action(bad_mix);
    mgr.process_pending_actions();
    assert!(!mgr.get_last_action_result(1).unwrap().success, "over-budget mixer must fail");

    // 5. Wind Scroll 4 choice -> Scroll of Ascension -> Level 11 unlock.
    for (i, k) in ["gale_plume", "gale_singer", "radiant_sage", "sky_monk"].iter().enumerate() {
        let u = Unit::new(UnitType::new(k), UnitRarity::RARE, Team::TEAM_1, gp.clone());
        assert!(b1.borrow_mut().place_board_unit(&u, (i as i32, 1)));
    }
    traits::recalculate_trait_bonuses(&p1);
    mgr.reconcile_trait_choices(1);
    assert_eq!(p1.borrow().pending_choices.len(), 1);
    assert_eq!(p1.borrow().pending_choices[0].id, "wind_scroll_4");
    mgr.enqueue_action(PlayerAction::pick_choice(1, 1)); // Scroll of Ascension
    mgr.process_pending_actions();
    assert!(mgr.get_last_action_result(1).unwrap().success);
    let scroll = p1
        .borrow()
        .item_inventory
        .iter()
        .find(|it| it.borrow().item_type == ItemType::new("scroll_of_ascension"))
        .cloned()
        .expect("picking option 1 must grant scroll_of_ascension");
    let mut eq = PlayerAction::new(1, PlayerActionType::EQUIP_ITEM);
    eq.equip_item = Some(scroll);
    eq.equip_target_unit = Some(malz.clone());
    mgr.enqueue_action(eq);
    mgr.process_pending_actions();
    assert!(mgr.get_last_action_result(1).unwrap().success);
    assert_eq!(p1.borrow().effective_max_level(), 11, "Scroll of Ascension raises max level to 11");
    p1.borrow_mut().level = 10;
    p1.borrow_mut().experience = 0;
    p1.borrow_mut().gold = 500;
    for _ in 0..30 {
        if p1.borrow().level >= 11 {
            break;
        }
        mgr.enqueue_action(PlayerAction::new(1, PlayerActionType::BUY_EXPERIENCE));
        mgr.process_pending_actions();
    }
    assert_eq!(p1.borrow().level, 11, "player must be able to level from 10 to 11");

    // 6. Sound Director choice adds chosen band trait to bonus_traits.
    let dir = Unit::new(UnitType::new("sonic_maestra"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    assert!(b1.borrow_mut().place_board_unit(&dir, (4, 1)));
    traits::recalculate_trait_bonuses(&p1);
    mgr.reconcile_trait_choices(1);
    assert_eq!(p1.borrow().pending_choices.len(), 1);
    assert_eq!(p1.borrow().pending_choices[0].id, "sound_director_band");
    mgr.enqueue_action(PlayerAction::pick_choice(1, 0));
    mgr.process_pending_actions();
    assert!(mgr.get_last_action_result(1).unwrap().success);
    assert!(p1.borrow().featured_band.is_some());
    assert_eq!(dir.borrow().bonus_traits.len(), 1);

    // 7. Prism Edge periodic Cashout vs Keep Rising.
    let p2 = mgr.get_player(2);
    let b2 = mgr.get_board(2);
    p2.borrow_mut().max_units_on_board = 6;
    for (i, k) in ["chrono_warden", "domino_blade", "prism_sentinel"].iter().enumerate() {
        let u = Unit::new(UnitType::new(k), UnitRarity::UNCOMMON, Team::TEAM_2, gp.clone());
        assert!(b2.borrow_mut().place_board_unit(&u, (i as i32, 0)));
    }
    p2.borrow_mut().trait_counters.insert("bling".into(), 120.0);
    mgr.current_round = 3;
    mgr.maybe_enqueue_periodic_choices(2);
    assert!(p2.borrow().pending_choices.is_empty(), "cashout only triggers every 4th round");
    mgr.current_round = 4;
    mgr.maybe_enqueue_periodic_choices(2);
    assert_eq!(p2.borrow().pending_choices.len(), 1);
    // Keep Rising (option 1) preserves Bling.
    mgr.enqueue_action(PlayerAction::pick_choice(2, 1));
    mgr.process_pending_actions();
    assert!((p2.borrow().trait_counters["bling"] - 120.0).abs() < 1e-6);
    // Cash Out (option 0) converts Bling to gold + component and resets Bling.
    mgr.current_round = 8;
    mgr.maybe_enqueue_periodic_choices(2);
    let g2 = p2.borrow().gold;
    let i2 = p2.borrow().item_inventory.len();
    mgr.enqueue_action(PlayerAction::pick_choice(2, 0));
    mgr.process_pending_actions();
    assert!(p2.borrow().gold > g2, "cashout must grant gold");
    assert_eq!(p2.borrow().item_inventory.len(), i2 + 1, "120 Bling cashout must grant 1 component");
    assert!(!p2.borrow().trait_counters.contains_key("bling"), "cashout must clear Bling");
}

#[test]
fn step3a_special_components_command_items_and_emblems_test() {
    use microautochess::board::{Board, BoardKind};
    use microautochess::combat::{CombatEngine, CombatMetaEvent};
    use microautochess::dto::{PlayerAction, PlayerActionType};
    use microautochess::items::{Item, ItemType};
    use microautochess::manager::PvPGameManager;
    use microautochess::player::Player;
    use microautochess::traits;
    use microautochess::types::{PvPGamePhase, UnitRarity};
    use microautochess::unit::Unit;
    use std::cell::RefCell;

    let gp = Rc::new(GameParams::with_roster_overlay("19_2").unwrap());
    gp.validate().unwrap();

    // 1. Special components excluded from bag_component_item_types() and ComponentBag,
    //    but included in basic_item_types() for recipe crafting.
    let gt = ItemType::new("golden_turner");
    let gsk = ItemType::new("gilded_skillet");
    let bag_types = gp.bag_component_item_types();
    let craft_types = gp.basic_item_types();
    assert_eq!(bag_types.len(), 8);
    assert_eq!(craft_types.len(), 10);
    assert!(!bag_types.contains(&gt));
    assert!(!bag_types.contains(&gsk));
    assert!(craft_types.contains(&gt));
    assert!(craft_types.contains(&gsk));

    let p = Player::new(1, Team::TEAM_1, gp.clone());
    assert_eq!(p.borrow().component_bag.count(gt), 0);
    assert_eq!(p.borrow().component_bag.count(gsk), 0);
    assert_eq!(p.borrow().component_bag.total(), 8 * gp.initial_component_bag_count);

    // 2. All 16 craftable emblem recipes + 3 command-item recipes resolve cleanly,
    //    and all 28 emblems are unique: true.
    let expected_recipes = [
        ("golden_turner", "golden_turner", "sovereign_diadem"),
        ("golden_turner", "gilded_skillet", "commander_cloak"),
        ("gilded_skillet", "gilded_skillet", "strategist_buckler"),
        ("golden_turner", "warriors_blade", "emblem_iron_metal"),
        ("golden_turner", "huntsman_bow", "emblem_symphony"),
        ("golden_turner", "linked_mail", "emblem_steel_encore"),
        ("golden_turner", "warding_cloak", "emblem_volt_spark"),
        ("golden_turner", "archmage_rod", "emblem_star_idols"),
        ("golden_turner", "mana_spring", "emblem_summer_band"),
        ("golden_turner", "ogre_belt", "emblem_sound_mix"),
        ("golden_turner", "keen_gloves", "emblem_heavy_chord"),
        ("gilded_skillet", "warriors_blade", "emblem_chart_topper"),
        ("gilded_skillet", "huntsman_bow", "emblem_strike_tempo"),
        ("gilded_skillet", "linked_mail", "emblem_guard_core"),
        ("gilded_skillet", "warding_cloak", "emblem_blade_reaper"),
        ("gilded_skillet", "archmage_rod", "emblem_spell_focus"),
        ("gilded_skillet", "mana_spring", "emblem_virtuoso"),
        ("gilded_skillet", "ogre_belt", "emblem_frontline_growth"),
        ("gilded_skillet", "keen_gloves", "emblem_spell_crit"),
    ];
    for (a, b, out) in expected_recipes {
        assert_eq!(
            gp.get_recipe(ItemType::new(a), ItemType::new(b)),
            Some(ItemType::new(out)),
            "recipe {a} + {b} -> {out}"
        );
        assert_eq!(
            gp.get_recipe(ItemType::new(b), ItemType::new(a)),
            Some(ItemType::new(out)),
            "reverse recipe {b} + {a} -> {out}"
        );
    }
    let emblems: Vec<_> = gp
        .item_definitions
        .values()
        .filter(|d| d.grants_trait.is_some())
        .collect();
    assert_eq!(emblems.len(), 28);
    assert!(emblems.iter().all(|d| d.unique), "all 28 emblems must be unique");

    // Unique symbols check across all loaded items.
    let mut seen_symbols: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    for (it, d) in &gp.item_definitions {
        seen_symbols
            .entry(d.symbol.clone())
            .or_default()
            .push(it.as_str().to_string());
    }
    for key in ["golden_turner", "gilded_skillet", "sovereign_diadem", "commander_cloak", "strategist_buckler"] {
        let sym = &gp.item_definitions[&ItemType::new(key)].symbol;
        assert_eq!(
            seen_symbols[sym].len(),
            1,
            "symbol {sym} for {key} collided: {:?}",
            seen_symbols[sym]
        );
    }

    // 3. Unique enforcement & same-trait auto-detach in handle_equip_item.
    let mut mgr = PvPGameManager::new(2, Some(gp.clone()), Some(1337));
    mgr.start_game();
    mgr.phase = PvPGamePhase::PREPARATION;
    let p1 = mgr.get_player(1);
    let b1 = mgr.get_board(1);
    p1.borrow_mut().max_units_on_board = 2;
    p1.borrow_mut().item_inventory.clear();

    let equip = |m: &mut PvPGameManager, item: microautochess::ItemRef, unit: microautochess::UnitRef| {
        let mut act = PlayerAction::new(1, PlayerActionType::EQUIP_ITEM);
        act.equip_item = Some(item);
        act.equip_target_unit = Some(unit);
        m.enqueue_action(act);
        m.process_pending_actions();
        m.get_last_action_result(1).unwrap()
    };

    let unit_a = Unit::new(UnitType::new("pit_brawler"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    assert!(b1.borrow_mut().place_board_unit(&unit_a, (0, 0)));
    // Confirm pit_brawler natively has steel_encore.
    assert!(
        traits::unit_traits_with_items(&unit_a, Some(&gp))
            .iter()
            .any(|t| t.as_str() == "steel_encore")
    );

    // Direct equip of same-trait emblem is rejected.
    let se_emb1 = Rc::new(RefCell::new(Item::new(ItemType::new("emblem_steel_encore"))));
    p1.borrow_mut().item_inventory.push(se_emb1.clone());
    let r = equip(&mut mgr, se_emb1.clone(), unit_a.clone());
    assert!(!r.success, "direct equip of same-trait emblem must fail");
    assert_eq!(unit_a.borrow().equipped_items.len(), 0);

    // Crafting same-trait emblem (GT + linked_mail -> emblem_steel_encore) onto unit_a auto-detaches to inventory.
    let gt1 = Rc::new(RefCell::new(Item::new(gt)));
    let lm1 = Rc::new(RefCell::new(Item::new(ItemType::new("linked_mail"))));
    p1.borrow_mut().item_inventory.push(gt1.clone());
    p1.borrow_mut().item_inventory.push(lm1.clone());
    assert!(equip(&mut mgr, gt1, unit_a.clone()).success);
    assert!(equip(&mut mgr, lm1, unit_a.clone()).success);
    assert_eq!(unit_a.borrow().equipped_items.len(), 0, "same-trait crafted emblem must auto-detach");
    assert!(
        p1.borrow()
            .item_inventory
            .iter()
            .any(|i| i.borrow().item_type == ItemType::new("emblem_steel_encore")),
        "detached emblem must appear in item_inventory"
    );

    // Direct equip of a foreign unique emblem works once, second copy is rejected.
    let sf_emb1 = Rc::new(RefCell::new(Item::new(ItemType::new("emblem_spell_focus"))));
    let sf_emb2 = Rc::new(RefCell::new(Item::new(ItemType::new("emblem_spell_focus"))));
    p1.borrow_mut().item_inventory.push(sf_emb1.clone());
    p1.borrow_mut().item_inventory.push(sf_emb2.clone());
    assert!(equip(&mut mgr, sf_emb1, unit_a.clone()).success);
    assert!(!equip(&mut mgr, sf_emb2, unit_a.clone()).success, "duplicate unique emblem direct equip must fail");

    // Crafting a second copy of an already-equipped unique emblem auto-detaches to inventory.
    let gsk1 = Rc::new(RefCell::new(Item::new(gsk)));
    let rod1 = Rc::new(RefCell::new(Item::new(ItemType::new("archmage_rod"))));
    p1.borrow_mut().item_inventory.push(gsk1.clone());
    p1.borrow_mut().item_inventory.push(rod1.clone());
    assert!(equip(&mut mgr, gsk1, unit_a.clone()).success);
    assert!(equip(&mut mgr, rod1, unit_a.clone()).success);
    assert_eq!(
        unit_a
            .borrow()
            .equipped_items
            .iter()
            .filter(|i| i.borrow().item_type == ItemType::new("emblem_spell_focus"))
            .count(),
        1,
        "unit must still hold only 1 copy of the unique emblem"
    );
    assert_eq!(
        p1.borrow()
            .item_inventory
            .iter()
            .filter(|i| i.borrow().item_type == ItemType::new("emblem_spell_focus"))
            .count(),
        2,
        "crafted duplicate unique emblem must detach into inventory"
    );

    // 4. effective_max_units_on_board counts inventory AND equipped teamSizeBonus stackably.
    assert_eq!(p1.borrow().effective_max_units_on_board(), 2);
    let sd = Rc::new(RefCell::new(Item::new(ItemType::new("sovereign_diadem"))));
    let cc = Rc::new(RefCell::new(Item::new(ItemType::new("commander_cloak"))));
    p1.borrow_mut().item_inventory.push(sd.clone());
    assert_eq!(p1.borrow().effective_max_units_on_board(), 3, "unequipped SD grants +1");
    p1.borrow_mut().item_inventory.push(cc.clone());
    assert_eq!(p1.borrow().effective_max_units_on_board(), 4, "SD + CC stack to +2");
    assert!(equip(&mut mgr, sd, unit_a.clone()).success);
    assert_eq!(p1.borrow().effective_max_units_on_board(), 4, "equipped SD + inventory CC still +2");

    // Board placement actually honors the bonus cap (3rd unit fits with max_units_on_board = 2).
    let u2 = Unit::new(UnitType::new("fawn_guard"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let u3 = Unit::new(UnitType::new("umbra"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let u4 = Unit::new(UnitType::new("beach_croc"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let u5 = Unit::new(UnitType::new("gem_guardian"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    assert!(b1.borrow_mut().place_board_unit(&u2, (1, 0)));
    assert!(b1.borrow_mut().place_board_unit(&u3, (2, 0)));
    assert!(b1.borrow_mut().place_board_unit(&u4, (3, 0)));
    assert!(!b1.borrow_mut().place_board_unit(&u5, (4, 0)), "5th unit exceeds effective cap 4");

    // 5. 10% combat-equipped gold triggers on all 3 command items.
    let run_trigger_once = |item_key: &str, seed: i32, is_pvp: bool, p1_strong: bool, max_frames: i32| -> i32 {
        let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
        let tp1 = Player::new(1, Team::TEAM_1, gp.clone());
        let tp2 = Player::new(2, Team::TEAM_2, gp.clone());
        tp1.borrow_mut().max_units_on_board = 4;
        tp2.borrow_mut().max_units_on_board = 4;
        let a = Unit::new(UnitType::new("umbra"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
        let b = Unit::new(UnitType::new("umbra"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
        {
            let mut ab = a.borrow_mut();
            let mut bb = b.borrow_mut();
            ab.base_stats.max_mana = 0.0;
            bb.base_stats.max_mana = 0.0;
            ab.base_stats.ad = 100.0;
            bb.base_stats.ad = 100.0;
            if p1_strong {
                ab.base_stats.health = 100_000.0;
                ab.current_health = 100_000.0;
                ab.base_stats.basic_ad = 10_000.0;
                bb.base_stats.health = 1.0;
                bb.current_health = 1.0;
                bb.base_stats.basic_ad = 1.0;
            } else {
                ab.base_stats.health = 1.0;
                ab.current_health = 1.0;
                ab.base_stats.basic_ad = 1.0;
                bb.base_stats.health = 100_000.0;
                bb.current_health = 100_000.0;
                bb.base_stats.basic_ad = 10_000.0;
            }
        }
        if !item_key.is_empty() {
            a.borrow_mut()
                .equipped_items
                .push(Rc::new(RefCell::new(Item::new(ItemType::new(item_key)))));
        }
        board.borrow_mut().players.insert(Team::TEAM_1, tp1.clone());
        board.borrow_mut().players.insert(Team::TEAM_2, tp2.clone());
        board.borrow_mut().place_board_unit(&a, (0, 3));
        board.borrow_mut().place_board_unit(&b, (0, 4));
        let mut engine = CombatEngine::new(board, tp1, tp2, Some(seed), None, Some(gp.clone()));
        engine.is_pvp_combat = is_pvp;
        let _ = engine.simulate_combat_max(max_frames);
        engine
            .meta_events
            .iter()
            .filter(|ev| matches!(ev, CombatMetaEvent::GrantGold { team: Team::TEAM_1, amount: 1 }))
            .count() as i32
    };

    // Sovereign Diadem: drops on ~10% of winning PvP combats (not 0%, not 100%),
    // and never drops on PvE or on loss (verified on the exact same dropping seed).
    let mut sd_drops = 0;
    let mut sd_drop_seed = None;
    for seed in 1..=30 {
        let d = run_trigger_once("sovereign_diadem", seed, true, true, 60);
        if d > 0 && sd_drop_seed.is_none() {
            sd_drop_seed = Some(seed);
        }
        sd_drops += d;
    }
    let sd_seed = sd_drop_seed.expect("sovereign_diadem should drop gold at least once in 30 seeds");
    assert!(sd_drops < 30, "sovereign_diadem drop must be probabilistic (~10%), got {sd_drops}/30");
    assert_eq!(run_trigger_once("sovereign_diadem", sd_seed, false, true, 60), 0, "SD win gold requires PvP");
    assert_eq!(run_trigger_once("sovereign_diadem", sd_seed, true, false, 60), 0, "SD must not drop on loss");

    // Commander Cloak: drops on ~10% of combats at 10s, 0 before 10s.
    let mut cc_drops = 0;
    let mut cc_early = 0;
    for seed in 1..=30 {
        let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
        let tp1 = Player::new(1, Team::TEAM_1, gp.clone());
        let tp2 = Player::new(2, Team::TEAM_2, gp.clone());
        let a = Unit::new(UnitType::new("umbra"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
        let b = Unit::new(UnitType::new("umbra"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
        {
            let mut ab = a.borrow_mut();
            let mut bb = b.borrow_mut();
            ab.base_stats.max_mana = 0.0;
            bb.base_stats.max_mana = 0.0;
            ab.base_stats.health = 100_000.0;
            ab.current_health = 100_000.0;
            ab.base_stats.basic_ad = 1.0;
            bb.base_stats.health = 100_000.0;
            bb.current_health = 100_000.0;
            bb.base_stats.basic_ad = 1.0;
        }
        a.borrow_mut()
            .equipped_items
            .push(Rc::new(RefCell::new(Item::new(ItemType::new("commander_cloak")))));
        board.borrow_mut().players.insert(Team::TEAM_1, tp1.clone());
        board.borrow_mut().players.insert(Team::TEAM_2, tp2.clone());
        board.borrow_mut().place_board_unit(&a, (0, 3));
        board.borrow_mut().place_board_unit(&b, (0, 4));
        let mut engine = CombatEngine::new(board, tp1, tp2, Some(seed), None, Some(gp.clone()));
        let early_frames = engine.seconds_to_frames(9.0);
        let full_frames = engine.seconds_to_frames(11.0);
        for _ in 0..early_frames {
            engine.execute_delayed_frame();
        }
        cc_early += engine
            .meta_events
            .iter()
            .filter(|ev| matches!(ev, CombatMetaEvent::GrantGold { team: Team::TEAM_1, amount: 1 }))
            .count();
        for _ in early_frames..full_frames {
            engine.execute_delayed_frame();
        }
        cc_drops += engine
            .meta_events
            .iter()
            .filter(|ev| matches!(ev, CombatMetaEvent::GrantGold { team: Team::TEAM_1, amount: 1 }))
            .count();
    }
    assert_eq!(cc_early, 0, "CC must not drop gold before 10s");
    assert!(cc_drops >= 1 && cc_drops < 30, "expected probabilistic CC 10s drops in 30 seeds, got {cc_drops}");

    // Strategist Buckler: drops on ~10% of holder deaths, never when surviving.
    let mut stb_drops = 0;
    let mut stb_drop_seed = None;
    for seed in 1..=30 {
        let d = run_trigger_once("strategist_buckler", seed, true, false, 60);
        if d > 0 && stb_drop_seed.is_none() {
            stb_drop_seed = Some(seed);
        }
        stb_drops += d;
    }
    let stb_seed = stb_drop_seed.expect("strategist_buckler should drop gold at least once in 30 seeds");
    assert!(stb_drops < 30, "strategist_buckler drop must be probabilistic (~10%), got {stb_drops}/30");
    assert_eq!(run_trigger_once("strategist_buckler", stb_seed, true, true, 60), 0, "StB must not drop when holder survives");

    // 6. Guard Core emblem converts 20% of total Defense->AD and Resistance->SP in combat.
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let tp1 = Player::new(1, Team::TEAM_1, gp.clone());
    let tp2 = Player::new(2, Team::TEAM_2, gp.clone());
    let gc_u = Unit::new(UnitType::new("umbra"), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    let opp = Unit::new(UnitType::new("umbra"), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    let base_ad = gc_u.borrow().get_ad();
    let base_sp = gc_u.borrow().get_spell_power();
    gc_u.borrow_mut()
        .equipped_items
        .push(Rc::new(RefCell::new(Item::new(ItemType::new("emblem_guard_core")))));
    let def_with_emb = gc_u.borrow().get_defense();
    let res_with_emb = gc_u.borrow().get_resistance();
    board.borrow_mut().players.insert(Team::TEAM_1, tp1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, tp2.clone());
    board.borrow_mut().place_board_unit(&gc_u, (0, 3));
    board.borrow_mut().place_board_unit(&opp, (0, 4));
    let mut engine = CombatEngine::new(board, tp1, tp2, Some(7), None, Some(gp.clone()));
    engine.execute_delayed_frame();
    assert!(
        (gc_u.borrow().get_ad() - (base_ad + 0.2 * def_with_emb)).abs() < 1e-4,
        "guard core emblem should add 20% Defense as AD"
    );
    assert!(
        (gc_u.borrow().get_spell_power() - (base_sp + 0.2 * res_with_emb)).abs() < 1e-4,
        "guard core emblem should add 20% Resistance as SP"
    );
}

#[test]
fn track_a_numbers_symbols_strongest_dmg_and_in_combat_only() {
    use microautochess::bag::SharedUnitBag;
    use microautochess::board::{Board, BoardKind};
    use microautochess::combat::CombatEngine;
    use microautochess::items::{Item, ItemType};
    use microautochess::manager::PvPGameManager;
    use microautochess::params::UnlockCondition;
    use microautochess::player::Player;
    use microautochess::traits::TraitType;
    use microautochess::types::{PvPGamePhase, UnitRarity};
    use microautochess::unit::Unit;
    use std::cell::RefCell;

    // 1. Shop odds L7 & L11 + level-11 rolling uses row index 10 (with 19_2 roster containing epic/legendary units).
    let gp_default = Rc::new(GameParams::default());
    gp_default.validate().unwrap();
    assert_eq!(gp_default.rarity_probabilities.len(), 11);
    assert_eq!(gp_default.rarity_probabilities[6], vec![0.16, 0.30, 0.43, 0.10, 0.01]);
    assert_eq!(gp_default.rarity_probabilities[10], vec![0.01, 0.02, 0.12, 0.50, 0.35]);
    assert_eq!(gp_default.max_level(), 10);

    // 2. Gloom Mummy base attack speed fix.
    let gp_raw = GameParams::with_roster_overlay("19_2").unwrap();
    gp_raw.validate().unwrap();
    let mut bag = SharedUnitBag::new(Rc::new(gp_raw.clone()), Some(42));
    let mut high_cost = 0usize;
    let total_draws = 500usize;
    for _ in 0..total_draws {
        let shop = bag.generate_shop(11, Team::TEAM_1, 1);
        let u = &shop[0];
        if matches!(u.borrow().rarity, UnitRarity::EPIC | UnitRarity::LEGENDARY) {
            high_cost += 1;
        }
        bag.return_unit(u);
    }
    let ratio = high_cost as f64 / total_draws as f64;
    assert!(
        ratio > 0.70,
        "level-11 shop rolling should use row 10 (85% epic+legendary), got {ratio:.3}"
    );
    let gm_as = gp_raw.units[&UnitType::new("gloom_mummy")].base_stats.base_attack_speed;
    assert!((gm_as - 0.65).abs() < 1e-6, "gloom_mummy baseAttackSpeed should be 0.65, got {gm_as}");

    // 3. Prism Edge B-Side reward track values (+22 loss, 0% win decay).
    let pe_rt = gp_raw.trait_definitions[&TraitType::new("prism_edge")]
        .reward_track
        .as_ref()
        .expect("prism_edge must have rewardTrack");
    assert!((pe_rt.alt_side_on_loss_delta - 22.0).abs() < 1e-6);
    assert!((pe_rt.alt_side_win_pct_decay - 0.0).abs() < 1e-6);

    // 4. ZERO duplicate item symbols across all loaded items (default + 19_2) & mystic_horn is MyH.
    assert_eq!(gp_raw.item_definitions[&ItemType::new("mystic_horn")].symbol, "MyH");
    assert_eq!(gp_raw.item_definitions[&ItemType::new("mountainheart")].symbol, "MH");
    for (label, items) in [
        ("default", &gp_default.item_definitions),
        ("19_2", &gp_raw.item_definitions),
    ] {
        let mut by_sym: std::collections::BTreeMap<String, Vec<String>> =
            std::collections::BTreeMap::new();
        for (it, def) in items {
            assert!(
                !def.symbol.trim().is_empty() && def.symbol.trim().chars().count() <= 3,
                "{label} item {it:?} has invalid symbol '{}'",
                def.symbol
            );
            by_sym.entry(def.symbol.clone()).or_default().push(it.as_str().to_string());
        }
        let dups: Vec<_> = by_sym.into_iter().filter(|(_, v)| v.len() > 1).collect();
        assert!(dups.is_empty(), "{label} duplicate item symbols found: {dups:?}");
    }

    // 5. Legacy spotlight_hex.yaml unit removed.
    assert!(!gp_raw.units.contains_key(&UnitType::new("spotlight_hex")));
    assert!(!std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../configs/conf/game/units/19_2/spotlight_hex.yaml")
        .exists());

    // 6. Strongest-copy-only unit damage tracking (survives fork()).
    let gp = Rc::new(gp_raw.clone());
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let strong = Unit::new(UnitType::new("discord_mage"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    strong.borrow_mut().placed_order = 10;
    strong.borrow_mut().equipped_items.push(Rc::new(RefCell::new(Item::new(ItemType::new("ogre_belt")))));
    let weak = Unit::new(UnitType::new("discord_mage"), UnitRarity::LEGENDARY, Team::TEAM_1, gp.clone());
    weak.borrow_mut().placed_order = 5;
    let dummy1 = Unit::new(UnitType::new("gloom_mummy"), UnitRarity::RARE, Team::TEAM_2, gp.clone());
    let dummy2 = Unit::new(UnitType::new("gloom_mummy"), UnitRarity::RARE, Team::TEAM_2, gp.clone());
    dummy1.borrow_mut().base_stats.health = 50000.0;
    dummy2.borrow_mut().base_stats.health = 50000.0;
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    assert!(board.borrow_mut().place_board_unit(&strong, (0, 0)));
    assert!(board.borrow_mut().place_board_unit(&weak, (1, 0)));
    assert!(board.borrow_mut().place_board_unit(&dummy1, (0, 7)));
    assert!(board.borrow_mut().place_board_unit(&dummy2, (1, 7)));
    let mut engine = CombatEngine::new(board, p1, p2, Some(99), None, Some(gp.clone()));
    for _ in 0..80 {
        engine.execute_delayed_frame();
        if engine.is_over() {
            break;
        }
    }
    let ut = UnitType::new("discord_mage");
    let total_dm = engine.team_unit_damage_dealt.get(&(Team::TEAM_1, ut)).copied().unwrap_or(0.0);
    let strongest_dm = engine
        .team_strongest_unit_damage_dealt
        .get(&(Team::TEAM_1, ut))
        .copied()
        .unwrap_or(0.0);
    assert!(strongest_dm > 0.0, "strongest discord_mage must have dealt damage");
    assert!(
        total_dm > strongest_dm,
        "two copies should sum higher than strongest-only ({total_dm} vs {strongest_dm})"
    );
    let mut forked = engine.fork();
    let forked_strongest_before = forked
        .team_strongest_unit_damage_dealt
        .get(&(Team::TEAM_1, ut))
        .copied()
        .unwrap_or(0.0);
    assert!((forked_strongest_before - strongest_dm).abs() < 1e-6);
    for _ in 0..40 {
        forked.execute_delayed_frame();
        if forked.is_over() {
            break;
        }
    }
    let forked_strongest_after = forked
        .team_strongest_unit_damage_dealt
        .get(&(Team::TEAM_1, ut))
        .copied()
        .unwrap_or(0.0);
    assert!(
        forked_strongest_after >= forked_strongest_before,
        "forked engine must preserve strongest-unit ID mapping"
    );

    // 7. inCombatOnly guard on UnlockCondition (prep fails, end-of-combat succeeds).
    let mut gp_ic = gp_raw;
    let test_ut = UnitType::new("ember_bear");
    gp_ic.units.get_mut(&test_ut).unwrap().unlock_conditions = vec![UnlockCondition::FieldUnit {
        unit_types: vec!["pyro_fan".into()],
        min_star: 2,
        min_items: 0,
        in_combat_only: true,
    }];
    let yaml_cond = microautochess::yaml::parse_yaml_value(
        "kind: FIELD_TRAIT_COUNT\ntraits: [star_idols]\nminCount: 3\ninCombatOnly: true\n",
    )
    .unwrap();
    let parsed: UnlockCondition = serde_json::from_value(yaml_cond).unwrap();
    assert!(matches!(
        parsed,
        UnlockCondition::FieldTraitCount { in_combat_only: true, .. }
    ));

    let gp_ic = Rc::new(gp_ic);
    let mut mgr = PvPGameManager::new(2, Some(gp_ic.clone()), Some(11));
    mgr.start_game();
    mgr.phase = PvPGamePhase::PREPARATION;
    let mp1 = mgr.get_player(1);
    let mb1 = mgr.get_board(1);
    let pyro = Unit::new(UnitType::new("pyro_fan"), UnitRarity::UNCOMMON, Team::TEAM_1, gp_ic);
    pyro.borrow_mut().level = 2;
    assert!(mb1.borrow_mut().place_board_unit(&pyro, (0, 2)));
    mgr.evaluate_unlocks(1, false);
    assert!(
        !mp1.borrow().unlocked_units.contains(&test_ut),
        "inCombatOnly condition must not unlock during prep"
    );
    mgr.evaluate_unlocks(1, true);
    assert!(
        mp1.borrow().unlocked_units.contains(&test_ut),
        "inCombatOnly condition must unlock at end of combat"
    );
}
