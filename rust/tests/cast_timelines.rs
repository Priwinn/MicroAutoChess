use std::cell::RefCell;
use std::rc::Rc;

use microautochess::board::{Board, BoardKind};
use microautochess::combat::CombatEngine;
use microautochess::params::{GameParams, ManaLockMode};
use microautochess::player::Player;
use microautochess::status::StatusEffect;
use microautochess::types::{CombatAction, CombatEventType, StatusEffectType, StatusTag, Team, UnitRarity, UnitType};
use microautochess::unit::Unit;

fn make_duel(
    gp: Rc<GameParams>,
    caster_type: &str,
    target_type: &str,
    initial_mana: f64,
    target_hp: f64,
) -> (CombatEngine, microautochess::UnitRef, microautochess::UnitRef) {
    let board = Rc::new(RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let caster = Unit::new(UnitType::new(caster_type), UnitRarity::COMMON, Team::TEAM_1, gp.clone());
    caster.borrow_mut().current_mana = initial_mana;
    let target = Unit::new(UnitType::new(target_type), UnitRarity::COMMON, Team::TEAM_2, gp.clone());
    target.borrow_mut().base_stats.health = target_hp;
    target.borrow_mut().current_health = target_hp;
    // Keep target harmless unless a test explicitly attacks.
    target.borrow_mut().base_stats.basic_ad = 0.0;
    target.borrow_mut().base_stats.base_attack_speed = 0.0;

    p1.borrow_mut().units_on_board.insert((3, 3), Some(caster.clone()));
    board.borrow_mut().place_board_unit(&caster, (3, 3));
    p2.borrow_mut().units_on_board.insert((3, 4), Some(target.clone()));
    board.borrow_mut().place_board_unit(&target, (3, 4));
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());

    let engine = CombatEngine::new(board, p1, p2, Some(7), None, Some(gp));
    (engine, caster, target)
}

#[test]
fn impact_and_animation_decouple_in_both_directions() {
    // 1) Impact BEFORE animation end: cast fires at +2 frames, caster stays busy until +8 frames.
    let mut gp = GameParams::default();
    gp.engine_fps = 10.0;
    let spell = gp.spell_params.get_mut("cinder_orb").unwrap();
    spell.cast_impact_secs = Some(0.2);
    spell.cast_animation_secs = Some(0.8);
    spell.mana_lock_secs = Some(0.8);
    gp.units.get_mut(&UnitType::new("mage")).unwrap().base_stats.spell_name = "cinder_orb".into();
    let max_mana = gp.units.get(&UnitType::new("mage")).unwrap().base_stats.max_mana;
    let (mut engine, caster, _target) = make_duel(Rc::new(gp), "mage", "tank", max_mana, 50_000.0);
    let caster_id = caster.borrow().id;

    engine.execute_delayed_frame(); // frame 1: plans cast
    assert_eq!(caster.borrow().cast_busy_until_frame, 9);
    assert_eq!(caster.borrow().mana_lock_until_frame, 9);
    let cast_action = engine
        .action_queue
        .iter()
        .find(|a| a.action_type == CombatAction::CAST_SPELL && a.unit.borrow().id == caster_id)
        .expect("cast should be queued");
    assert_eq!(cast_action.resolution_frame, 3);

    // Run frames 2..=8: spell executes on frame 3, caster cannot attack until frame 9.
    for _ in 2..=8 {
        engine.execute_delayed_frame();
    }
    let has_attack_while_busy = engine.combat_log.borrow().iter().any(|ev| {
        ev.event_type == CombatEventType::ACTION_PLANNED
            && ev.source.as_ref().map(|u| u.borrow().id) == Some(caster_id)
            && ev.description.contains("ATTACK")
    });
    assert!(!has_attack_while_busy, "caster must not plan attacks before cast animation ends");

    engine.execute_delayed_frame(); // frame 9: busy window over, can plan again
    let has_attack_after_busy = engine.combat_log.borrow().iter().any(|ev| {
        ev.event_type == CombatEventType::ACTION_PLANNED
            && ev.source.as_ref().map(|u| u.borrow().id) == Some(caster_id)
            && ev.description.contains("ATTACK")
    });
    assert!(has_attack_after_busy, "caster should resume attacking once frame >= cast_busy_until_frame");

    // 2) Impact AFTER animation end (disco_rider / disco_roll: anim 0.33s -> 3f, impact 0.50s -> 5f).
    let mut gp2 = GameParams::with_roster_overlay("19_2").unwrap();
    gp2.engine_fps = 10.0;
    let dr_mana = gp2.units.get(&UnitType::new("disco_rider")).unwrap().base_stats.max_mana;
    let (mut engine2, dr, _t2) = make_duel(Rc::new(gp2), "disco_rider", "tank", dr_mana, 50_000.0);
    let dr_id = dr.borrow().id;

    engine2.execute_delayed_frame(); // frame 1: plans cast
    assert_eq!(dr.borrow().cast_busy_until_frame, 4); // 1 + round(0.33 * 10) = 4
    let dr_cast = engine2
        .action_queue
        .iter()
        .find(|a| a.action_type == CombatAction::CAST_SPELL && a.unit.borrow().id == dr_id)
        .expect("disco_rider cast should be queued");
    assert_eq!(dr_cast.resolution_frame, 6); // 1 + round(0.50 * 10) = 6

    // Frames 2..=4: on frame 4 caster is no longer busy even though cast impact is still pending for frame 6.
    for _ in 2..=4 {
        engine2.execute_delayed_frame();
    }
    assert!(!dr.borrow().is_cast_busy(), "disco_rider cast busy window ends at frame 4");
    assert!(dr.borrow().cast_impact_pending, "detached impact still pending until frame 6");
    let still_queued = engine2
        .action_queue
        .iter()
        .any(|a| a.action_type == CombatAction::CAST_SPELL && a.unit.borrow().id == dr_id);
    assert!(still_queued, "detached cast should remain queued until resolution frame 6");

    // Advance to frame 6: detached impact executes and clears pending flag.
    engine2.execute_delayed_frame(); // frame 5
    engine2.execute_delayed_frame(); // frame 6
    assert!(!dr.borrow().cast_impact_pending, "detached impact should execute on frame 6");
    let executed = engine2.combat_log.borrow().iter().any(|ev| {
        ev.event_type == CombatEventType::SPELL_EXECUTED
            && ev.frame_number == 6
            && ev.source.as_ref().map(|u| u.borrow().id) == Some(dr_id)
    });
    assert!(executed, "detached cast must fire SPELL_CAST at frame 6");
}

#[test]
fn channel_blocks_attacks_and_mana_for_animation_plus_channel() {
    let mut gp = GameParams::with_roster_overlay("19_2").unwrap();
    gp.engine_fps = 10.0;
    let max_mana = gp.units.get(&UnitType::new("dream_warden")).unwrap().base_stats.max_mana;
    let (mut engine, warden, _target) =
        make_duel(Rc::new(gp), "dream_warden", "tank", max_mana + 12.0, 50_000.0);
    let warden_id = warden.borrow().id;

    engine.execute_delayed_frame(); // frame 1: plans channelled cast (1.00 + 3.00 = 4.00s -> 40 frames)
    // Mana overflow preserved on cast start.
    assert!((warden.borrow().current_mana - 12.0).abs() < 1e-6);
    assert_eq!(warden.borrow().cast_busy_until_frame, 41);
    assert_eq!(warden.borrow().mana_lock_until_frame, 41);
    assert!(warden.borrow().is_mana_locked());

    // Advance through frames 2..=40: busy and mana-locked throughout.
    for _ in 2..=40 {
        engine.execute_delayed_frame();
        assert!(warden.borrow().is_cast_busy(), "warden must stay busy during channel");
        assert!(warden.borrow().is_mana_locked(), "warden must stay mana-locked during channel");
    }
    warden.borrow_mut().add_basic_attack_mana();
    assert!((warden.borrow().current_mana - 12.0).abs() < 1e-6, "no mana gain during channel");

    // Frame 41: channel ends, unit is no longer busy or mana-locked.
    engine.execute_delayed_frame();
    assert!(!warden.borrow().is_cast_busy());
    assert!(!warden.borrow().is_mana_locked());
    let attack_planned = engine.combat_log.borrow().iter().any(|ev| {
        ev.event_type == CombatEventType::ACTION_PLANNED
            && ev.frame_number == 41
            && ev.source.as_ref().map(|u| u.borrow().id) == Some(warden_id)
            && ev.description.contains("ATTACK")
    });
    assert!(attack_planned, "warden should resume attacking on frame 41");
    warden.borrow_mut().add_basic_attack_mana();
    assert!(warden.borrow().current_mana > 12.0, "mana gain resumes after channel");
}

#[test]
fn while_self_shield_holds_unlocks_early_on_break_and_caps_at_mana_lock_secs() {
    let mut gp = GameParams::with_roster_overlay("19_2").unwrap();
    gp.engine_fps = 10.0;
    let max_mana = gp.units.get(&UnitType::new("gem_guardian")).unwrap().base_stats.max_mana;

    // Case A: Shield breaks early -> unlocks immediately.
    let (mut engine, guard, _t) = make_duel(Rc::new(gp.clone()), "gem_guardian", "tank", max_mana, 50_000.0);
    engine.execute_delayed_frame(); // frame 1: plans cast (impact 0.26->3f, anim 0.77->8f, lock 4.00->40f)
    assert_eq!(guard.borrow().cast_busy_until_frame, 9);
    assert_eq!(guard.borrow().mana_lock_until_frame, 41);
    assert!(guard.borrow().is_mana_locked(), "locked before impact while cast animation runs");

    engine.execute_delayed_frame(); // frame 2: still pre-impact
    assert!(guard.borrow().is_mana_locked());

    engine.execute_delayed_frame(); // frame 3: still pre-impact (ceil(0.26*10)=3 -> frame 1+3=4)
    engine.execute_delayed_frame(); // frame 4: impact lands
    assert!(guard.borrow().has_self_shield(), "twin_gem_shield should grant self-shield on impact");
    assert!(guard.borrow().is_mana_locked(), "locked while self-shield holds");

    // Break all shields on frame 10 (well before frame 41 cap).
    for _ in 5..=10 {
        engine.execute_delayed_frame();
    }
    assert!(!guard.borrow().is_cast_busy(), "gem_guardian resumes attacking after 0.77s anim");
    assert!(guard.borrow().is_mana_locked());
    for eff in &mut guard.borrow_mut().active_status_effects {
        if eff.has_tag(StatusTag::Shield) {
            eff.shield_amount = 0.0;
        }
    }
    assert!(!guard.borrow().has_self_shield());
    assert!(!guard.borrow().is_mana_locked(), "must unlock early once self-shield breaks");

    // Case B: Long-lived self-shield survives past manaLockSecs cap -> unlocks at frame 41 anyway.
    let (mut engine2, guard2, _t2) = make_duel(Rc::new(gp), "gem_guardian", "tank", max_mana, 50_000.0);
    engine2.execute_delayed_frame(); // frame 1
    let mut long_shield = StatusEffect::new("long_self_shield", StatusEffectType::SHIELD);
    long_shield.remaining_duration = 200;
    long_shield.total_duration = 200;
    long_shield.shield_amount = 9999.0;
    long_shield.max_shield_amount = 9999.0;
    long_shield.source_unit_id = guard2.borrow().id;
    long_shield.tags.push(StatusTag::Shield);
    guard2.borrow_mut().active_status_effects.push(long_shield);

    for _ in 2..=40 {
        engine2.execute_delayed_frame();
    }
    assert!(guard2.borrow().has_self_shield());
    assert!(guard2.borrow().is_mana_locked(), "locked at frame 40 under 4.00s cap");

    engine2.execute_delayed_frame(); // frame 41 == mana_lock_until_frame
    assert!(guard2.borrow().has_self_shield(), "long shield still intact");
    assert!(!guard2.borrow().is_mana_locked(), "must unlock at manaLockSecs cap even if shield survives");
}

#[test]
fn effect_duration_allows_attacks_while_blocking_mana_gain() {
    let mut gp = GameParams::with_roster_overlay("19_2").unwrap();
    gp.engine_fps = 10.0;
    let max_mana = gp.units.get(&UnitType::new("hype_bear")).unwrap().base_stats.max_mana;
    let (mut engine, bear, _target) = make_duel(Rc::new(gp), "hype_bear", "tank", max_mana, 50_000.0);
    let bear_id = bear.borrow().id;

    engine.execute_delayed_frame(); // frame 1: anim 1.00s (10f -> 11), lock 8.00s (80f -> 81)
    assert_eq!(bear.borrow().cast_busy_until_frame, 11);
    assert_eq!(bear.borrow().mana_lock_until_frame, 81);
    assert_eq!(bear.borrow().mana_lock_mode, ManaLockMode::EffectDuration);

    for _ in 2..=35 {
        engine.execute_delayed_frame();
    }
    assert!(!bear.borrow().is_cast_busy(), "hype_bear resumes attacking after 1.00s anim");
    assert!(bear.borrow().is_mana_locked(), "hype_bear stays mana-locked during 8.00s effect");
    let attack_after_anim = engine.combat_log.borrow().iter().any(|ev| {
        ev.event_type == CombatEventType::DAMAGE_DEALT
            && ev.frame_number >= 11
            && ev.source.as_ref().map(|u| u.borrow().id) == Some(bear_id)
    });
    assert!(attack_after_anim, "hype_bear must attack while effect-duration lock is active");
    assert!(
        bear.borrow().current_mana.abs() < 1e-6,
        "attacks must not grant mana while effect-duration lock holds (got {})",
        bear.borrow().current_mana
    );

    // Advance to frame 81: effect-duration lock expires.
    for _ in 36..=81 {
        engine.execute_delayed_frame();
    }
    assert!(!bear.borrow().is_mana_locked());
    bear.borrow_mut().add_basic_attack_mana();
    assert!(bear.borrow().current_mana > 0.0, "mana gain resumes after manaLockSecs expires");
}

#[test]
fn validate_rejects_invalid_cast_timeline_durations() {
    let base = GameParams::default();

    let mut neg_impact = base.clone();
    neg_impact.spell_params.get_mut("cinder_orb").unwrap().cast_impact_secs = Some(-0.1);
    assert!(neg_impact.validate().is_err());

    let mut nan_anim = base.clone();
    nan_anim.spell_params.get_mut("cinder_orb").unwrap().cast_animation_secs = Some(f64::NAN);
    assert!(nan_anim.validate().is_err());

    let mut neg_channel = base.clone();
    neg_channel.spell_params.get_mut("cinder_orb").unwrap().channel_secs = -1.0;
    assert!(neg_channel.validate().is_err());

    let mut inf_lock = base;
    inf_lock.spell_params.get_mut("cinder_orb").unwrap().mana_lock_secs = Some(f64::INFINITY);
    assert!(inf_lock.validate().is_err());
}

#[test]
fn all_85_active_set19_spells_have_valid_timelines_and_categories() {
    let gp = GameParams::with_roster_overlay("19_2").unwrap();
    gp.validate().expect("loaded config must validate");

    let active_spells = [
        "silk_cocoon", "blade_sonata", "shadow_swipe", "amp_surge", "fawn_pulse",
        "confetti_burst", "double_haymaker", "twin_gem_shield", "chord_volley", "glitter_bomb",
        "paddle_ball", "flame_cone", "frost_flurry", "hookshot_sweep", "detonation_shot",
        "rowdy_brew", "smash_royalties", "crushing_strike", "death_requiem", "pursuit_shots",
        "hype_encore", "split_prism", "patron_field", "shuffled_ring", "hostile_chord",
        "tidal_spin", "rose_fusillade", "indie_stream", "triple_detonation", "bandage_snare",
        "chime_wave", "shield_quake", "frenzy_pounce", "record_vortex", "chrono_rewind",
        "shroud_slash", "storm_aegis", "path_breaker", "dissonant_beam", "reverb_blast",
        "fiend_thesis", "volley_spike", "loyal_guard", "blade_impale", "foxfire_flow",
        "horned_slam", "lunar_spotlight", "rift_beam", "truth_wave", "rocket_barrage",
        "sword_ascension", "solar_beams", "soul_nails", "blues_barrage", "soul_reprise",
        "night_hunt", "trickster_ring", "feather_storm", "gale_thrust", "dual_edge",
        "grave_solo", "record_stack", "cannon_crash", "chakram_nova", "big_merger",
        "night_snip", "gale_hymn", "paint_dash", "sky_combo", "pinball_shot",
        "doom_grasp", "dance_of_life", "disco_roll", "crimson_cross", "rhythm_blaster",
        "stone_surf", "viral_spore", "domino_slash", "holo_beatdown", "chandelier_drop",
        "laser_barrage", "grand_ensemble", "plume_flourish", "beat_upswing", "sonic_encore",
    ];
    assert_eq!(active_spells.len(), 85);

    let mut shield_held = 0usize;
    let mut effect_duration = 0usize;
    let mut channels = 0usize;
    let mut with_explicit_impact = 0usize;

    for key in active_spells {
        let def = gp
            .spell_params
            .get(key)
            .unwrap_or_else(|| panic!("missing active spell '{key}'"));
        assert!(def.cast_animation_secs.is_some(), "{key}: missing castAnimationSecs");
        assert!(def.mana_lock_secs.is_some(), "{key}: missing manaLockSecs");
        assert!(def.effective_cast_impact_secs().is_finite() && def.effective_cast_impact_secs() >= 0.0);
        assert!(def.effective_cast_animation_secs().is_finite() && def.effective_cast_animation_secs() >= 0.0);
        assert!(def.channel_secs.is_finite() && def.channel_secs >= 0.0);
        assert!(def.effective_mana_lock_secs().is_finite() && def.effective_mana_lock_secs() >= 0.0);
        if def.cast_impact_secs.is_some() {
            with_explicit_impact += 1;
        }
        if def.channel_secs > 0.0 {
            channels += 1;
        }
        match def.mana_lock_mode {
            ManaLockMode::WhileSelfShieldHolds => shield_held += 1,
            ManaLockMode::EffectDuration => effect_duration += 1,
            ManaLockMode::Timed => {}
        }
    }

    assert_eq!(shield_held, 9, "expected 9 shield-held mana lock spells");
    assert_eq!(effect_duration, 7, "expected 7 effect-duration mana lock spells");
    assert_eq!(channels, 1, "expected 1 channeled spell");
    assert_eq!(with_explicit_impact, 68, "67 sourced impacts + bandage_snare clamped to 0.01");

    // Spot-check key edge cases.
    let disco = gp.spell_params.get("disco_roll").unwrap();
    assert!((disco.effective_cast_animation_secs() - 0.33).abs() < 1e-9);
    assert!((disco.effective_cast_impact_secs() - 0.50).abs() < 1e-9);

    let channel = gp.spell_params.get("soul_reprise").unwrap();
    assert!((channel.effective_cast_animation_secs() - 1.00).abs() < 1e-9);
    assert!((channel.channel_secs - 3.00).abs() < 1e-9);
    assert!((channel.effective_cast_busy_secs() - 4.00).abs() < 1e-9);
    assert!((channel.effective_mana_lock_secs() - 4.00).abs() < 1e-9);
}
