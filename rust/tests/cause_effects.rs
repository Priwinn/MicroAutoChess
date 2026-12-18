use std::rc::Rc;

use microautochess::board::{Board, BoardKind};
use microautochess::combat::{ActionTiming, CombatEngine, PlannedAction};
use microautochess::items::{
    CauseKind, CauseSpec, EffectKind, EffectSpec, EffectTarget, ItemSpecialEffect, PercentThreshold,
};
use microautochess::params::{
    GameParams, SpellDefinition, SpellEffectConfig, SpellEffectKind, SpellEffectTarget,
    SpellTargetConfig, SpellVisualConfig,
};
use microautochess::player::Player;
use microautochess::status::Damage;
use microautochess::traits::{
    self, TraitBonusScope, TraitBreakpoint, TraitSpecialEffect, TraitType,
};
use microautochess::types::{
    CombatAction, DamageType, StatType, StatusEffectType, StatusTag, Team, UnitRarity, UnitType,
};
use microautochess::{PlayerRef, UnitRef};

fn base_params() -> GameParams {
    let mut gp = GameParams::default();
    let tank = gp.units.get_mut(&UnitType::new("tank")).unwrap();
    tank.base_stats.health = 1_000_000.0;
    tank.base_stats.basic_ad = 0.0;
    tank.base_stats.max_mana = 1000.0;
    // Tests drive basic attacks/casts explicitly; make automatic attack
    // planning effectively idle while still satisfying config validation.
    for entry in gp.units.values_mut() {
        entry.base_stats.base_attack_speed = 0.0001;
        entry.base_stats.base_move_speed = 0.0001;
    }
    gp
}

fn idle_timing() -> ActionTiming {
    ActionTiming {
        wait_delay: 10_000.0,
    }
}

struct Scenario {
    team1: Vec<UnitRef>,
    team2: Vec<UnitRef>,
    p1: PlayerRef,
    #[allow(dead_code)]
    p2: PlayerRef,
    engine: CombatEngine,
}

fn scenario(
    gp: Rc<GameParams>,
    team1: &[(&str, (i32, i32))],
    team2: &[(&str, (i32, i32))],
) -> Scenario {
    let board = Rc::new(std::cell::RefCell::new(Board::new(BoardKind::Hex, gp.board_size)));
    let p1 = Player::new(1, Team::TEAM_1, gp.clone());
    let p2 = Player::new(2, Team::TEAM_2, gp.clone());
    let mut t1 = Vec::new();
    let mut t2 = Vec::new();
    for (name, pos) in team1 {
        let u = microautochess::unit::Unit::new(
            UnitType::new(name),
            UnitRarity::COMMON,
            Team::TEAM_1,
            gp.clone(),
        );
        p1.borrow_mut().units_on_board.insert(*pos, Some(u.clone()));
        board.borrow_mut().place_board_unit(&u, *pos);
        t1.push(u);
    }
    for (name, pos) in team2 {
        let u = microautochess::unit::Unit::new(
            UnitType::new(name),
            UnitRarity::COMMON,
            Team::TEAM_2,
            gp.clone(),
        );
        p2.borrow_mut().units_on_board.insert(*pos, Some(u.clone()));
        board.borrow_mut().place_board_unit(&u, *pos);
        t2.push(u);
    }
    board.borrow_mut().players.insert(Team::TEAM_1, p1.clone());
    board.borrow_mut().players.insert(Team::TEAM_2, p2.clone());
    let engine = CombatEngine::new(
        board,
        p1.clone(),
        p2.clone(),
        Some(7),
        Some(idle_timing()),
        Some(gp),
    );
    Scenario { team1: t1, team2: t2, p1, p2, engine }
}

fn queue_attack(sc: &mut Scenario, attacker: &UnitRef, target: &UnitRef) {
    let mut a = PlannedAction::new(attacker.clone(), CombatAction::ATTACK);
    a.target = Some(target.clone());
    a.resolution_frame = sc.engine.frame_number + 1;
    sc.engine.action_queue.push(a);
}

fn queue_cast(sc: &mut Scenario, caster: &UnitRef, target: &UnitRef, mana_spent: f64) {
    let mut a = PlannedAction::new(caster.clone(), CombatAction::CAST_SPELL);
    a.target = Some(target.clone());
    a.resolution_frame = sc.engine.frame_number + 1;
    a.mana_spent = mana_spent;
    sc.engine.action_queue.push(a);
}

fn advance(sc: &mut Scenario, frames: i32) {
    for _ in 0..frames {
        sc.engine.execute_delayed_frame();
    }
}

fn listener_count(unit: &UnitRef) -> usize {
    unit.borrow()
        .active_status_effects
        .iter()
        .filter(|e| e.effect_type == StatusEffectType::CAUSE_EFFECTS)
        .count()
}

fn set_quickblade_special_effects(gp: &mut GameParams, specials: Vec<TraitSpecialEffect>) {
    let def = gp.trait_definitions.get_mut(&TraitType::new("quickblade")).unwrap();
    def.breakpoints = vec![TraitBreakpoint {
        required_count: 1,
        bonuses: Vec::new(),
        special_effects: specials,
        per_member_bonus_mult: 0.0,
        per_member_owner_extra_mult: 0.0,
        granted_selectors: Vec::new(),
        granted_tokens: Vec::new(),
        granted_hex_overlays: Vec::new(),
        mixer_budget: 0,
        mixer_mult: 0.0,
        grant_choice_id: None,
    }];
}

fn trait_special(scope: TraitBonusScope, grant_duration_secs: f64, effect: ItemSpecialEffect) -> TraitSpecialEffect {
    TraitSpecialEffect { scope, grant_duration_secs, effect }
}

fn gain_stat_special(
    cause: CauseSpec,
    stat: StatType,
    value: f64,
    duration_secs: f64,
) -> ItemSpecialEffect {
    ItemSpecialEffect {
        cause,
        effects: vec![EffectSpec {
            kind: EffectKind::GAIN_STAT,
            stat: Some(stat),
            value,
            max_stacks: 10,
            duration_secs,
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn grant_spell(
    name: &str,
    target: SpellEffectTarget,
    duration_secs: f64,
    duration_per_level_secs: f64,
    special_effects: Vec<ItemSpecialEffect>,
) -> SpellDefinition {
    SpellDefinition {
        name: name.to_string(),
        description: String::new(),
        spell_delay_secs: 0.1,
        range: 5.0,
        ranged: true,
        tags: Vec::new(),
        target: SpellTargetConfig::default(),
        effects: vec![SpellEffectConfig {
            kind: SpellEffectKind::GRANT_CAUSE_EFFECTS,
            target,
            duration_secs,
            duration_per_level_secs,
            special_effects,
            ..Default::default()
        }],
        visual: SpellVisualConfig::default(),
        ..Default::default()
    }
}

fn install_spell_on_mage(gp: &mut GameParams, spell: SpellDefinition) {
    let name = spell.name.clone();
    gp.spell_params.insert(name.clone(), spell);
    gp.units
        .get_mut(&UnitType::new("mage"))
        .unwrap()
        .base_stats
        .spell_name = name;
}

#[test]
fn trait_special_effect_grants_permanent_listener_and_fires() {
    let mut gp = base_params();
    set_quickblade_special_effects(
        &mut gp,
        vec![trait_special(
            TraitBonusScope::TRAIT_OWNERS,
            0.0,
            gain_stat_special(
                CauseSpec { kind: CauseKind::BASIC_ATTACK, ..Default::default() },
                StatType::AD,
                10.0,
                0.0,
            ),
        )],
    );
    let gp = Rc::new(gp);
    // WARRIOR owns QUICKBLADE; MAGE (team 1) does not, so TRAIT_OWNERS skips it.
    let mut sc = scenario(
        gp.clone(),
        &[("warrior", (3, 3)), ("mage", (2, 3))],
        &[("tank", (3, 4))],
    );
    let warrior = sc.team1[0].clone();
    let mage = sc.team1[1].clone();
    let tank = sc.team2[0].clone();

    assert_eq!(listener_count(&warrior), 1);
    assert_eq!(listener_count(&mage), 0);
    {
        let w = warrior.borrow();
        let listener = w
            .active_status_effects
            .iter()
            .find(|e| e.effect_type == StatusEffectType::CAUSE_EFFECTS)
            .unwrap();
        assert_eq!(listener.name, "Trait:Quickblade:special:0");
        assert_eq!(listener.cause_source, "Trait:Quickblade");
        assert_eq!(listener.cause_source_tag, StatusTag::Trait);
        assert!(listener.has_tag(StatusTag::Trait));
        assert!(listener.has_tag(StatusTag::Trigger));
        assert!(listener.has_tag(StatusTag::Buff));
        assert_eq!(listener.total_duration, 999999);
        assert_eq!(listener.remaining_duration, 999999, "0 grant duration is permanent");
    }

    queue_attack(&mut sc, &warrior, &tank);
    advance(&mut sc, 1);

    {
        let w = warrior.borrow();
        let buff = w
            .active_status_effects
            .iter()
            .find(|e| e.name == "Trait:Quickblade:0:0")
            .expect("trait-granted effect should fire on basic attack");
        assert_eq!(buff.effect_type, StatusEffectType::STAT_BUFF);
        assert!(buff.has_tag(StatusTag::Trait));
        assert!(buff.has_tag(StatusTag::Buff));
        assert!(buff.has_tag(StatusTag::StatBuff));
        assert!((buff.buff_value - 10.0).abs() < 1e-9);
        assert_eq!(buff.stack_count, 1);
    }
    assert_eq!(listener_count(&warrior), 1);

    // Permanent listener survives many frames without ticking down and can
    // fire again.
    advance(&mut sc, 25);
    assert_eq!(listener_count(&warrior), 1);
    assert_eq!(
        warrior
            .borrow()
            .active_status_effects
            .iter()
            .find(|e| e.effect_type == StatusEffectType::CAUSE_EFFECTS)
            .unwrap()
            .remaining_duration,
        999999,
        "permanent listener must not tick down"
    );
    queue_attack(&mut sc, &warrior, &tank);
    advance(&mut sc, 1);
    {
        let w = warrior.borrow();
        let buff = w
            .active_status_effects
            .iter()
            .find(|e| e.name == "Trait:Quickblade:0:0")
            .unwrap();
        assert_eq!(buff.stack_count, 2);
    }
}

#[test]
fn trait_special_effect_scope_all_team_and_cleanup_on_recalc() {
    let mut gp = base_params();
    set_quickblade_special_effects(
        &mut gp,
        vec![trait_special(
            TraitBonusScope::ALL_TEAM,
            0.0,
            gain_stat_special(
                CauseSpec { kind: CauseKind::BASIC_ATTACK, ..Default::default() },
                StatType::AD,
                5.0,
                0.0,
            ),
        )],
    );
    let gp = Rc::new(gp);
    let mut sc = scenario(
        gp.clone(),
        &[("warrior", (3, 3)), ("mage", (2, 3))],
        &[("tank", (3, 4))],
    );
    let warrior = sc.team1[0].clone();
    let mage = sc.team1[1].clone();
    let tank = sc.team2[0].clone();
    assert_eq!(listener_count(&warrior), 1);
    assert_eq!(listener_count(&mage), 1, "ALL_TEAM grants the listener to non-owners");

    queue_attack(&mut sc, &mage, &tank);
    advance(&mut sc, 1);
    assert!(mage.borrow().active_status_effects.iter().any(|e| e.name == "Trait:Quickblade:0:0"));
    assert!(warrior
        .borrow()
        .active_status_effects
        .iter()
        .all(|e| e.name != "Trait:Quickblade:0:0"));

    // Trait recalculation removes all trait-tagged effects (listeners and
    // their outcome buffs) and reapplies the listener from the current config.
    traits::recalculate_trait_bonuses(&sc.p1);
    assert_eq!(listener_count(&warrior), 1);
    assert_eq!(listener_count(&mage), 1);
    assert!(warrior.borrow().active_status_effects.iter().all(|e| !e.has_tag(StatusTag::Trait) || e.effect_type == StatusEffectType::CAUSE_EFFECTS));
    assert!(mage
        .borrow()
        .active_status_effects
        .iter()
        .all(|e| e.name != "Trait:Quickblade:0:0" && (e.effect_type == StatusEffectType::CAUSE_EFFECTS || !e.has_tag(StatusTag::Trait))));

    traits::remove_trait_effects(&[warrior.clone(), mage.clone()]);
    assert_eq!(listener_count(&warrior), 0);
    assert_eq!(listener_count(&mage), 0);
}

#[test]
fn trait_special_effect_temporary_duration_expires_like_a_buff() {
    let mut gp = base_params();
    // 0.5s at 10 frames/sec = 5 frames.
    set_quickblade_special_effects(
        &mut gp,
        vec![trait_special(
            TraitBonusScope::TRAIT_OWNERS,
            0.5,
            gain_stat_special(
                CauseSpec { kind: CauseKind::BASIC_ATTACK, ..Default::default() },
                StatType::AD,
                10.0,
                0.0,
            ),
        )],
    );
    let gp = Rc::new(gp);
    let mut sc = scenario(gp.clone(), &[("warrior", (3, 3))], &[("tank", (3, 4))]);
    let warrior = sc.team1[0].clone();
    let tank = sc.team2[0].clone();
    {
        let w = warrior.borrow();
        let listener = w
            .active_status_effects
            .iter()
            .find(|e| e.effect_type == StatusEffectType::CAUSE_EFFECTS)
            .unwrap();
        assert_eq!(listener.total_duration, 5);
        assert_eq!(listener.remaining_duration, 5);
    }

    queue_attack(&mut sc, &warrior, &tank);
    advance(&mut sc, 1);
    assert_eq!(listener_count(&warrior), 1, "still active after frame 1");
    {
        let w = warrior.borrow();
        let listener = w
            .active_status_effects
            .iter()
            .find(|e| e.effect_type == StatusEffectType::CAUSE_EFFECTS)
            .unwrap();
        assert_eq!(listener.remaining_duration, 4);
        assert!(w.active_status_effects.iter().any(|e| e.name == "Trait:Quickblade:0:0"));
    }

    // Frames 2..=5 decrement the listener to 0 and remove it.
    advance(&mut sc, 4);
    assert_eq!(listener_count(&warrior), 0, "temporary grant must expire like a buff");

    // A later basic attack no longer fires the expired listener.
    queue_attack(&mut sc, &warrior, &tank);
    advance(&mut sc, 1);
    {
        let w = warrior.borrow();
        let buff = w
            .active_status_effects
            .iter()
            .find(|e| e.name == "Trait:Quickblade:0:0")
            .unwrap();
        assert_eq!(buff.stack_count, 1);
    }
}

#[test]
fn granted_listener_gates_count_cooldown_and_once_per_combat() {
    let mut gp = base_params();
    let mk = |stack_key: &str, cause: CauseSpec, cooldown: f64, once: bool| {
        let mut fx = gain_stat_special(cause, StatType::AD, 1.0, 100.0);
        fx.cooldown_secs = cooldown;
        fx.once_per_combat = once;
        if let Some(spec) = fx.effects.first_mut() {
            spec.stack_key = Some(stack_key.to_string());
        }
        fx
    };
    let specials = vec![
        trait_special(
            TraitBonusScope::TRAIT_OWNERS,
            0.0,
            mk(
                "always",
                CauseSpec { kind: CauseKind::BASIC_ATTACK, ..Default::default() },
                0.0,
                false,
            ),
        ),
        trait_special(
            TraitBonusScope::TRAIT_OWNERS,
            0.0,
            mk(
                "count",
                CauseSpec { kind: CauseKind::BASIC_ATTACK, count: 2, ..Default::default() },
                0.0,
                false,
            ),
        ),
        trait_special(
            TraitBonusScope::TRAIT_OWNERS,
            0.0,
            mk(
                "cooldown",
                CauseSpec { kind: CauseKind::BASIC_ATTACK, ..Default::default() },
                1.0,
                false,
            ),
        ),
        trait_special(
            TraitBonusScope::TRAIT_OWNERS,
            0.0,
            mk(
                "once",
                CauseSpec { kind: CauseKind::BASIC_ATTACK, ..Default::default() },
                0.0,
                true,
            ),
        ),
    ];
    set_quickblade_special_effects(&mut gp, specials);
    let gp = Rc::new(gp);
    let mut sc = scenario(gp.clone(), &[("warrior", (3, 3))], &[("tank", (3, 4))]);
    let warrior = sc.team1[0].clone();
    let tank = sc.team2[0].clone();

    // Attacks #1, #2, #3 on frames 1,2,3 then #4 on frame 11 (after the 1s
    // cooldown gate; 1s = 10 frames).
    for _ in 0..3 {
        queue_attack(&mut sc, &warrior, &tank);
        advance(&mut sc, 1);
    }
    advance(&mut sc, 7); // frames 4..=10
    assert_eq!(sc.engine.frame_number, 10);
    {
        let w = warrior.borrow();
        let stack = |key: &str| -> i32 {
            w.active_status_effects
                .iter()
                .find(|e| e.name == format!("Trait:Quickblade:sk:{key}"))
                .map(|e| e.stack_count)
                .unwrap_or(0)
        };
        assert_eq!(stack("always"), 3, "always fires on every attack");
        assert_eq!(stack("count"), 1, "every 2nd attack fired once by attack #3");
        assert_eq!(stack("cooldown"), 1, "cooldown blocked attacks #2/#3");
        assert_eq!(stack("once"), 1);
    }
    queue_attack(&mut sc, &warrior, &tank);
    advance(&mut sc, 1); // frame 11, attack #4
    assert_eq!(sc.engine.frame_number, 11);
    {
        let w = warrior.borrow();
        let stack = |key: &str| -> i32 {
            w.active_status_effects
                .iter()
                .find(|e| e.name == format!("Trait:Quickblade:sk:{key}"))
                .map(|e| e.stack_count)
                .unwrap_or(0)
        };
        assert_eq!(stack("always"), 4);
        assert_eq!(stack("count"), 2);
        assert_eq!(stack("cooldown"), 2);
        assert_eq!(stack("once"), 1, "oncePerCombat never fires twice");
    }
    advance(&mut sc, 50);
    queue_attack(&mut sc, &warrior, &tank);
    advance(&mut sc, 1);
    {
        let w = warrior.borrow();
        let stack = |key: &str| -> i32 {
            w.active_status_effects
                .iter()
                .find(|e| e.name == format!("Trait:Quickblade:sk:{key}"))
                .map(|e| e.stack_count)
                .unwrap_or(0)
        };
        assert_eq!(stack("once"), 1);
        assert_eq!(stack("cooldown"), 3);
    }
}

#[test]
fn granted_listener_take_damage_below_health_threshold() {
    let mut gp = base_params();
    let mut fx = gain_stat_special(
        CauseSpec {
            kind: CauseKind::TAKE_DAMAGE,
            below: Some(PercentThreshold { stat: StatType::HEALTH, pct: 0.5 }),
            ..Default::default()
        },
        StatType::AD,
        10.0,
        100.0,
    );
    if let Some(spec) = fx.effects.first_mut() {
        spec.max_stacks = 1;
    }
    set_quickblade_special_effects(
        &mut gp,
        vec![trait_special(TraitBonusScope::TRAIT_OWNERS, 0.0, fx)],
    );
    let gp = Rc::new(gp);
    let mut sc = scenario(gp.clone(), &[("warrior", (3, 3))], &[("tank", (3, 4))]);
    let warrior = sc.team1[0].clone();
    let tank = sc.team2[0].clone();
    let max_hp = warrior.borrow().get_max_health();

    // Above 50% HP: damage event is processed but the threshold gate blocks.
    warrior.borrow_mut().current_health = max_hp * 0.75;
    let mut dmg = Damage::new(10.0, 0);
    dmg.spell_name = Some("BasicAttack".into());
    dmg.dmg_type = Some(DamageType::TRUE);
    microautochess::unit::Unit::take_damage(&warrior, dmg.clone(), Some(&tank), "BasicAttack");
    advance(&mut sc, 1);
    assert!(!warrior.borrow().active_status_effects.iter().any(|e| e.name == "Trait:Quickblade:0:0"));

    // At/below 50% HP: the same cause fires.
    warrior.borrow_mut().current_health = max_hp * 0.5;
    let mut dmg = Damage::new(10.0, 0);
    dmg.spell_name = Some("BasicAttack".into());
    dmg.dmg_type = Some(DamageType::TRUE);
    microautochess::unit::Unit::take_damage(&warrior, dmg, Some(&tank), "BasicAttack");
    advance(&mut sc, 1);
    let w = warrior.borrow();
    let buff = w
        .active_status_effects
        .iter()
        .find(|e| e.name == "Trait:Quickblade:0:0")
        .expect("below-HP trigger should fire after threshold");
    assert_eq!(buff.stack_count, 1);
    assert!(buff.has_tag(StatusTag::Trait));
}

#[test]
fn granted_listener_passive_and_combat_start_fire_during_setup() {
    let mut gp = base_params();
    let passive = ItemSpecialEffect {
        cause: CauseSpec { kind: CauseKind::PASSIVE, ..Default::default() },
        effects: vec![EffectSpec {
            kind: EffectKind::GAIN_STAT,
            stat: Some(StatType::HEALTH),
            value: 0.0,
            value_pct: 0.1,
            max_stacks: 1,
            ..Default::default()
        }],
        ..Default::default()
    };
    let combat_start = ItemSpecialEffect {
        cause: CauseSpec { kind: CauseKind::COMBAT_START, ..Default::default() },
        effects: vec![EffectSpec {
            kind: EffectKind::GAIN_MANA,
            value: 20.0,
            ..Default::default()
        }],
        ..Default::default()
    };
    set_quickblade_special_effects(
        &mut gp,
        vec![
            trait_special(TraitBonusScope::TRAIT_OWNERS, 0.0, passive),
            trait_special(TraitBonusScope::TRAIT_OWNERS, 0.0, combat_start),
        ],
    );
    let gp = Rc::new(gp);
    let base_hp = gp.units[&UnitType::new("warrior")].base_stats.health;
    let sc = scenario(gp.clone(), &[("warrior", (3, 3))], &[("tank", (3, 4))]);
    let warrior = sc.team1[0].clone();
    let w = warrior.borrow();
    assert!((w.get_max_health() - base_hp * 1.1).abs() < 1e-6, "max hp {}", w.get_max_health());
    assert!(
        (w.current_health - base_hp * 1.1).abs() < 1e-6,
        "setup health reset must use the new max HP"
    );
    assert!((w.current_mana - 20.0).abs() < 1e-9, "mana {}", w.current_mana);
    assert!(w.active_status_effects.iter().any(|e| e.name == "Trait:Quickblade:0:0"));
}

#[test]
fn granted_listener_every_n_seconds_fires_on_interval() {
    let mut gp = base_params();
    let mut fx = gain_stat_special(
        CauseSpec {
            kind: CauseKind::EVERY_N_SECONDS,
            interval_secs: 1.0,
            ..Default::default()
        },
        StatType::AD,
        5.0,
        100.0,
    );
    if let Some(spec) = fx.effects.first_mut() {
        spec.stack_key = Some("tick".into());
    }
    set_quickblade_special_effects(
        &mut gp,
        vec![trait_special(TraitBonusScope::TRAIT_OWNERS, 0.0, fx)],
    );
    let gp = Rc::new(gp);
    let mut sc = scenario(gp.clone(), &[("warrior", (3, 3))], &[("tank", (3, 4))]);
    let warrior = sc.team1[0].clone();

    // 1s = 10 frames; first fire at frame 11, second at frame 21.
    advance(&mut sc, 10);
    assert!(!warrior.borrow().active_status_effects.iter().any(|e| e.name == "Trait:Quickblade:sk:tick"));
    advance(&mut sc, 1);
    {
        let w = warrior.borrow();
        let buff = w
            .active_status_effects
            .iter()
            .find(|e| e.name == "Trait:Quickblade:sk:tick")
            .expect("periodic listener should fire after one interval");
        assert_eq!(buff.stack_count, 1);
    }
    advance(&mut sc, 10);
    {
        let w = warrior.borrow();
        let buff = w
            .active_status_effects
            .iter()
            .find(|e| e.name == "Trait:Quickblade:sk:tick")
            .unwrap();
        assert_eq!(buff.stack_count, 2);
    }
}

#[test]
fn granted_listener_aura_applies_each_frame_and_cleans_up() {
    let mut gp = base_params();
    let aura = ItemSpecialEffect {
        cause: CauseSpec { kind: CauseKind::AURA, ..Default::default() },
        effects: vec![EffectSpec {
            kind: EffectKind::GAIN_STAT,
            target: EffectTarget::ENEMIES_IN_AURA,
            stat: Some(StatType::DEFENSE),
            value: -0.3,
            pct_of_stat: true,
            max_stacks: 1,
            aura_range: 2.0,
            ..Default::default()
        }],
        ..Default::default()
    };
    // 1.0s = 10 frames temporary trait grant.
    set_quickblade_special_effects(
        &mut gp,
        vec![trait_special(TraitBonusScope::TRAIT_OWNERS, 1.0, aura)],
    );
    let gp = Rc::new(gp);
    let mut sc = scenario(gp.clone(), &[("warrior", (3, 3))], &[("tank", (3, 4))]);
    let tank = sc.team2[0].clone();
    let base_def = gp.units[&UnitType::new("tank")].base_stats.defense;

    advance(&mut sc, 1);
    {
        let t = tank.borrow();
        let debuff = t
            .active_status_effects
            .iter()
            .find(|e| e.name == "Trait:Quickblade:0:0")
            .expect("granted aura should apply to adjacent enemy");
        assert!(debuff.has_tag(StatusTag::Aura));
        assert!(debuff.has_tag(StatusTag::Trait));
        assert!((t.get_defense() - base_def * 0.7).abs() < 1e-9, "def {}", t.get_defense());
    }

    // Moving out of aura range removes the aura debuff on the next frame.
    tank.borrow_mut().position = Some((0, 0));
    advance(&mut sc, 1);
    assert!(tank
        .borrow()
        .active_status_effects
        .iter()
        .all(|e| !e.has_tag(StatusTag::Aura) || !e.has_tag(StatusTag::Trait)));
    assert!((tank.borrow().get_defense() - base_def).abs() < 1e-9);

    // Back in range while the listener is alive: reapplied each frame.
    tank.borrow_mut().position = Some((3, 4));
    advance(&mut sc, 1);
    assert!((tank.borrow().get_defense() - base_def * 0.7).abs() < 1e-9);

    // Advance until the temporary listener expires (frame 10): its aura
    // status is no longer refreshed and stale-aura cleanup removes it.
    advance(&mut sc, 7);
    assert_eq!(listener_count(&sc.team1[0]), 0);
    assert!(tank
        .borrow()
        .active_status_effects
        .iter()
        .all(|e| !e.has_tag(StatusTag::Aura)));
    assert!((tank.borrow().get_defense() - base_def).abs() < 1e-9);
}

#[test]
fn spell_grant_cause_effects_expires_after_scaled_duration() {
    let mut gp = base_params();
    let fx = gain_stat_special(
        CauseSpec { kind: CauseKind::BASIC_ATTACK, ..Default::default() },
        StatType::ATTACK_SPEED,
        0.25,
        0.0,
    );
    // 0.6s + 0.2s per level; at the default 10 FPS a level-2 cast grants 8 frames.
    install_spell_on_mage(
        &mut gp,
        grant_spell("Grant Speed", SpellEffectTarget::CASTER, 0.6, 0.2, vec![fx]),
    );
    gp.validate().unwrap();
    let gp = Rc::new(gp);
    let mut sc = scenario(gp.clone(), &[("mage", (3, 3))], &[("tank", (3, 4))]);
    let caster = sc.team1[0].clone();
    let tank = sc.team2[0].clone();
    caster.borrow_mut().level_up();

    queue_cast(&mut sc, &caster, &tank, 50.0);
    advance(&mut sc, 1);
    {
        let c = caster.borrow();
        let listener = c
            .active_status_effects
            .iter()
            .find(|e| e.effect_type == StatusEffectType::CAUSE_EFFECTS)
            .expect("spell should grant listener status");
        assert_eq!(listener.name, "Spell:Grant Speed:grant:0");
        assert_eq!(listener.cause_source, "Spell:Grant Speed");
        assert_eq!(listener.cause_source_tag, StatusTag::Spell);
        assert!(listener.has_tag(StatusTag::Spell));
        assert!(listener.has_tag(StatusTag::Trigger));
        assert_eq!(listener.total_duration, 8);
        assert_eq!(listener.remaining_duration, 7, "ticked once on cast frame");
    }

    queue_attack(&mut sc, &caster, &tank);
    advance(&mut sc, 1); // frame 2
    {
        let c = caster.borrow();
        let buff = c
            .active_status_effects
            .iter()
            .find(|e| e.name == "Spell:Grant Speed:0:0")
            .expect("spell-granted listener should fire");
        assert_eq!(buff.effect_type, StatusEffectType::STAT_BUFF);
        assert!(buff.has_tag(StatusTag::Spell));
        assert!(buff.has_tag(StatusTag::Buff));
        assert!((buff.buff_value - 0.25).abs() < 1e-9);
        assert_eq!(buff.stack_count, 1);
    }

    // Frames 3..=8 finish the 8-frame grant; listener expires at frame 8.
    advance(&mut sc, 6);
    assert_eq!(listener_count(&caster), 0);

    queue_attack(&mut sc, &caster, &tank);
    advance(&mut sc, 1);
    {
        let c = caster.borrow();
        let buff = c
            .active_status_effects
            .iter()
            .find(|e| e.name == "Spell:Grant Speed:0:0")
            .unwrap();
        assert_eq!(buff.stack_count, 1, "expired listener must not fire");
    }
}

#[test]
fn spell_grant_cause_effects_permanent_and_target_scope() {
    let mut gp = base_params();
    let fx = gain_stat_special(
        CauseSpec { kind: CauseKind::BASIC_ATTACK, ..Default::default() },
        StatType::AD,
        10.0,
        0.0,
    );
    // duration 0 = permanent; TARGET applies to the spell's selected target.
    install_spell_on_mage(
        &mut gp,
        grant_spell("Grant Ally", SpellEffectTarget::TARGET, 0.0, 0.0, vec![fx]),
    );
    gp.validate().unwrap();
    let gp = Rc::new(gp);
    let mut sc = scenario(
        gp.clone(),
        &[("mage", (3, 3)), ("archer", (2, 3))],
        &[("tank", (3, 4))],
    );
    let caster = sc.team1[0].clone();
    let ally = sc.team1[1].clone();
    let tank = sc.team2[0].clone();

    // Point the spell instance at the ally; the queued cast action needs an
    // alive target only for the cast gate.
    {
        let spell = caster.borrow().base_stats.spell.clone().unwrap();
        spell.borrow_mut().set_target(Some(ally.clone()));
    }
    queue_cast(&mut sc, &caster, &tank, 50.0);
    advance(&mut sc, 1);

    assert_eq!(listener_count(&ally), 1, "TARGET scope should grant the ally");
    assert_eq!(listener_count(&caster), 0);
    {
        let a = ally.borrow();
        let listener = a
            .active_status_effects
            .iter()
            .find(|e| e.effect_type == StatusEffectType::CAUSE_EFFECTS)
            .unwrap();
        assert_eq!(listener.total_duration, 999999);
        assert!(listener.is_permanent());
        assert_eq!(
            listener.remaining_duration, 999999,
            "permanent listener must not tick down on the cast frame"
        );
    }

    // Permanent listener survives a long time and grants the ally's own attacks.
    advance(&mut sc, 100);
    assert_eq!(listener_count(&ally), 1);
    queue_attack(&mut sc, &ally, &tank);
    advance(&mut sc, 1);
    {
        let a = ally.borrow();
        let buff = a
            .active_status_effects
            .iter()
            .find(|e| e.name == "Spell:Grant Ally:0:0")
            .expect("ally's listener should fire on ally attack");
        assert!(buff.has_tag(StatusTag::Spell));
        assert!((buff.buff_value - 10.0).abs() < 1e-9);
    }
}

#[test]
fn spell_grant_recast_refreshes_duration_and_preserves_once_state() {
    let mut gp = base_params();
    let mut fx = gain_stat_special(
        CauseSpec { kind: CauseKind::BASIC_ATTACK, ..Default::default() },
        StatType::AD,
        10.0,
        0.0,
    );
    fx.once_per_combat = true;
    install_spell_on_mage(
        &mut gp,
        grant_spell("Grant Once", SpellEffectTarget::CASTER, 2.0, 0.0, vec![fx]),
    );
    let gp = Rc::new(gp);
    let mut sc = scenario(gp.clone(), &[("mage", (3, 3))], &[("tank", (3, 4))]);
    let caster = sc.team1[0].clone();
    let tank = sc.team2[0].clone();

    queue_cast(&mut sc, &caster, &tank, 50.0);
    advance(&mut sc, 1); // frame 1
    queue_attack(&mut sc, &caster, &tank);
    advance(&mut sc, 1); // frame 2
    {
        let c = caster.borrow();
        let buff = c
            .active_status_effects
            .iter()
            .find(|e| e.name == "Spell:Grant Once:0:0")
            .expect("once-per-combat listener fires once");
        assert_eq!(buff.stack_count, 1);
        let listener = c
            .active_status_effects
            .iter()
            .find(|e| e.effect_type == StatusEffectType::CAUSE_EFFECTS)
            .unwrap();
        assert_eq!(listener.remaining_duration, 18);
    }
    advance(&mut sc, 5); // frame 7, listener would have 13 frames left
    queue_cast(&mut sc, &caster, &tank, 50.0);
    advance(&mut sc, 1); // frame 8 recast
    {
        let c = caster.borrow();
        let listeners: Vec<_> = c
            .active_status_effects
            .iter()
            .filter(|e| e.effect_type == StatusEffectType::CAUSE_EFFECTS)
            .collect();
        assert_eq!(listeners.len(), 1, "recast refreshes instead of duplicating");
        assert_eq!(listeners[0].total_duration, 20);
        assert_eq!(listeners[0].remaining_duration, 19, "duration refreshed on cast frame");
    }
    queue_attack(&mut sc, &caster, &tank);
    advance(&mut sc, 1);
    {
        let c = caster.borrow();
        let buff = c
            .active_status_effects
            .iter()
            .find(|e| e.name == "Spell:Grant Once:0:0")
            .unwrap();
        assert_eq!(buff.stack_count, 1, "recast preserves once-per-combat runtime state");
    }
}

#[test]
fn engine_fps_config_scales_trait_and_spell_seconds_conversion() {
    let mut gp = base_params();
    gp.engine_fps = 20.0;
    let trait_fx = gain_stat_special(
        CauseSpec { kind: CauseKind::BASIC_ATTACK, ..Default::default() },
        StatType::AD,
        10.0,
        0.25,
    );
    set_quickblade_special_effects(
        &mut gp,
        vec![trait_special(TraitBonusScope::TRAIT_OWNERS, 0.5, trait_fx)],
    );
    let spell_fx = gain_stat_special(
        CauseSpec { kind: CauseKind::BASIC_ATTACK, ..Default::default() },
        StatType::ATTACK_SPEED,
        0.25,
        0.25,
    );
    install_spell_on_mage(
        &mut gp,
        grant_spell("Grant FPS", SpellEffectTarget::CASTER, 0.5, 0.0, vec![spell_fx]),
    );
    gp.validate().unwrap();
    let gp = Rc::new(gp);
    let mut sc = scenario(
        gp.clone(),
        &[("warrior", (3, 3)), ("mage", (2, 3))],
        &[("tank", (3, 4))],
    );
    let warrior = sc.team1[0].clone();
    let mage = sc.team1[1].clone();
    let tank = sc.team2[0].clone();

    assert_eq!(sc.engine.engine_fps(), 20.0);
    assert_eq!(sc.engine.seconds_to_frames(0.5), 10);
    assert_eq!(sc.engine.duration_seconds_to_frames(0.0), 999999);
    assert_eq!(sc.engine.max_frames, 4000, "200s at 20 FPS");
    {
        let w = warrior.borrow();
        let listener = w
            .active_status_effects
            .iter()
            .find(|e| e.effect_type == StatusEffectType::CAUSE_EFFECTS)
            .expect("trait listener granted");
        assert_eq!(listener.total_duration, 10, "0.5s at 20 FPS = 10 frames");
    }

    // Trait outcome effect duration also uses engineFps: 0.25s -> 5 frames.
    queue_attack(&mut sc, &warrior, &tank);
    advance(&mut sc, 1);
    {
        let w = warrior.borrow();
        let buff = w
            .active_status_effects
            .iter()
            .find(|e| e.name == "Trait:Quickblade:0:0")
            .expect("trait grant fires");
        assert_eq!(buff.total_duration, 5);
    }

    // Spell grant and its outcome effect both use the configured FPS.
    queue_cast(&mut sc, &mage, &tank, 50.0);
    advance(&mut sc, 1);
    {
        let m = mage.borrow();
        let listener = m
            .active_status_effects
            .iter()
            .find(|e| e.effect_type == StatusEffectType::CAUSE_EFFECTS)
            .expect("spell listener granted");
        assert_eq!(listener.total_duration, 10, "0.5s at 20 FPS = 10 frames");
        assert_eq!(listener.remaining_duration, 9);
    }
    queue_attack(&mut sc, &mage, &tank);
    advance(&mut sc, 1);
    {
        let m = mage.borrow();
        let buff = m
            .active_status_effects
            .iter()
            .find(|e| e.name == "Spell:Grant FPS:0:0")
            .expect("spell grant fires");
        assert_eq!(buff.total_duration, 5, "0.25s at 20 FPS = 5 frames");
    }
}

#[test]
fn trait_and_spell_cause_effect_validation_and_roundtrip() {
    use microautochess::params::{SpellEffectConfig, SpellEffectKind};

    let mut gp = base_params();
    let trait_fx = gain_stat_special(
        CauseSpec {
            kind: CauseKind::TAKE_DAMAGE,
            below: Some(PercentThreshold { stat: StatType::HEALTH, pct: 0.4 }),
            ..Default::default()
        },
        StatType::AD,
        15.0,
        3.0,
    );
    set_quickblade_special_effects(
        &mut gp,
        vec![trait_special(TraitBonusScope::ALL_TEAM, 2.5, trait_fx)],
    );
    let spell_fx = gain_stat_special(
        CauseSpec { kind: CauseKind::BASIC_ATTACK, ..Default::default() },
        StatType::ATTACK_SPEED,
        0.1,
        0.0,
    );
    install_spell_on_mage(
        &mut gp,
        grant_spell("Roundtrip Grant", SpellEffectTarget::CASTER, 3.0, 0.5, vec![spell_fx]),
    );
    gp.validate().unwrap();

    let json = gp.to_json();
    let reloaded = GameParams::load_from_json_str(&json).unwrap();
    let trait_special_fx = &reloaded.trait_definitions[&TraitType::new("quickblade")].breakpoints[0].special_effects[0];
    assert_eq!(trait_special_fx.scope, TraitBonusScope::ALL_TEAM);
    assert!((trait_special_fx.grant_duration_secs - 2.5).abs() < 1e-9);
    assert_eq!(trait_special_fx.effect.cause.kind, CauseKind::TAKE_DAMAGE);
    assert_eq!(
        trait_special_fx.effect.cause.below.as_ref().unwrap().pct,
        0.4
    );
    assert_eq!(trait_special_fx.effect.effects[0].duration_secs, 3.0);
    let spell_eff = &reloaded.spell_params["Roundtrip Grant"].effects[0];
    assert_eq!(spell_eff.kind, SpellEffectKind::GRANT_CAUSE_EFFECTS);
    assert_eq!(spell_eff.duration_secs, 3.0);
    assert_eq!(spell_eff.duration_per_level_secs, 0.5);
    assert_eq!(spell_eff.special_effects.len(), 1);
    assert_eq!(spell_eff.special_effects[0].cause.kind, CauseKind::BASIC_ATTACK);

    // YAML parser + serde flatten parse the new trait/spell schema.
    let trait_yaml = r#"
grantDurationSecs: 2.5
scope: ALL_TEAM
cause:
  kind: TAKE_DAMAGE
  below:
    stat: HEALTH
    pct: 0.4
effects:
  - kind: GAIN_STAT
    stat: AD
    value: 15
    durationSecs: 3
oncePerCombat: true
"#;
    let v = microautochess::yaml::parse_yaml_value(trait_yaml).unwrap();
    let parsed: TraitSpecialEffect = serde_json::from_value(v).unwrap();
    assert_eq!(parsed.scope, TraitBonusScope::ALL_TEAM);
    assert!((parsed.grant_duration_secs - 2.5).abs() < 1e-9);
    assert_eq!(parsed.effect.cause.kind, CauseKind::TAKE_DAMAGE);
    assert_eq!(parsed.effect.effects[0].duration_secs, 3.0);
    assert!(parsed.effect.once_per_combat);

    let spell_yaml = r#"
kind: GRANT_CAUSE_EFFECTS
target: CASTER
durationSecs: 5.0
durationPerLevelSecs: 0.5
specialEffects:
  - cause:
      kind: BASIC_ATTACK
    effects:
      - kind: GAIN_STAT
        stat: ATTACK_SPEED
        value: 0.1
"#;
    let v = microautochess::yaml::parse_yaml_value(spell_yaml).unwrap();
    let parsed_spell: SpellEffectConfig = serde_json::from_value(v).unwrap();
    assert_eq!(parsed_spell.kind, SpellEffectKind::GRANT_CAUSE_EFFECTS);
    assert_eq!(parsed_spell.duration_secs, 5.0);
    assert_eq!(parsed_spell.duration_per_level_secs, 0.5);
    assert_eq!(parsed_spell.special_effects.len(), 1);
    assert_eq!(parsed_spell.special_effects[0].effects[0].kind, EffectKind::GAIN_STAT);

    // Validation rejects invalid trait/spell special effects.
    let mut bad = base_params();
    let bad_aura = ItemSpecialEffect {
        cause: CauseSpec { kind: CauseKind::AURA, ..Default::default() },
        effects: vec![EffectSpec {
            kind: EffectKind::GAIN_STAT,
            target: EffectTarget::ENEMIES_IN_AURA,
            stat: Some(StatType::DEFENSE),
            value: -0.3,
            aura_range: 0.0,
            ..Default::default()
        }],
        ..Default::default()
    };
    set_quickblade_special_effects(
        &mut bad,
        vec![trait_special(TraitBonusScope::TRAIT_OWNERS, 0.0, bad_aura)],
    );
    assert!(bad.validate().unwrap_err().contains("traitDefinitions"));

    let mut bad = base_params();
    set_quickblade_special_effects(
        &mut bad,
        vec![trait_special(
            TraitBonusScope::TRAIT_OWNERS,
            -1.0,
            gain_stat_special(
                CauseSpec { kind: CauseKind::BASIC_ATTACK, ..Default::default() },
                StatType::AD,
                10.0,
                0.0,
            ),
        )],
    );
    assert!(bad.validate().unwrap_err().contains("grantDurationSecs"));

    let mut bad = base_params();
    let empty = SpellEffectConfig {
        kind: SpellEffectKind::GRANT_CAUSE_EFFECTS,
        target: SpellEffectTarget::CASTER,
        ..Default::default()
    };
    bad.spell_params.insert(
        "Empty Grant".into(),
        SpellDefinition {
            name: "Empty Grant".into(),
            effects: vec![empty],
            ..Default::default()
        },
    );
    assert!(bad.validate().unwrap_err().contains("GRANT_CAUSE_EFFECTS"));

    let mut bad = base_params();
    let bad_threshold = ItemSpecialEffect {
        cause: CauseSpec {
            kind: CauseKind::TAKE_DAMAGE,
            below: Some(PercentThreshold { stat: StatType::AD, pct: 0.5 }),
            ..Default::default()
        },
        effects: vec![EffectSpec {
            kind: EffectKind::GAIN_STAT,
            stat: Some(StatType::AD),
            value: 10.0,
            ..Default::default()
        }],
        ..Default::default()
    };
    set_quickblade_special_effects(
        &mut bad,
        vec![trait_special(TraitBonusScope::TRAIT_OWNERS, 0.0, bad_threshold)],
    );
    assert!(bad.validate().unwrap_err().contains("HEALTH"));
}
