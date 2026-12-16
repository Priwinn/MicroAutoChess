use super::*;

#[test]
fn special_effect_descriptions_readable() {
    let defs = registry_definitions();
    // Kingsbane (Deathblade-role) is passive-only now.
    assert!(describe_special_effects(&defs[&ItemType::new("KINGSBANE")]).is_empty());

    let furybrand = &defs[&ItemType::new("FURYBRAND")];
    let lines = describe_special_effects(furybrand);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("Every 1s"), "{}", lines[0]);
    assert!(lines[0].contains("+7% Attack Speed"), "{}", lines[0]);

    let thornplate = &defs[&ItemType::new("THORNPLATE")];
    let lines = describe_special_effects(thornplate);
    assert!(lines.iter().any(|l| l.contains("When struck by an attack") && l.contains("100 magic damage")), "{lines:?}");

    // Components have no special effects.
    assert!(describe_special_effects(&defs[&ItemType::new("WARRIORS_BLADE")]).is_empty());
}

#[test]
fn special_effect_duration_is_independent_and_configurable() {
    let defs = registry_definitions();
    let fx = &defs[&ItemType::new("MERCURIAL_CHARM")].special_effects[0];
    // Duration lives on the special-effect wrapper, not the effect kind.
    assert_eq!(fx.duration_secs, 18.0);
    assert_eq!(fx.effects[0].duration_secs, 0.0);
    let resolved = fx.resolve_effect(&fx.effects[0]);
    assert_eq!(resolved.duration_secs, 18.0);
    let lines = describe_special_effects(&defs[&ItemType::new("MERCURIAL_CHARM")]);
    assert!(lines[0].contains("unstoppable for 18s"), "{lines:?}");
    let crownguard = describe_special_effects(&defs[&ItemType::new("SOVEREIGN_GUARD")]);
    assert_eq!(crownguard.len(), 2, "{crownguard:?}");
    assert!(crownguard[0].contains("Passive") && crownguard[0].contains("+20% Healing and Shielding"), "{crownguard:?}");
    assert!(crownguard[1].contains("25% of max HP for 8s"), "{crownguard:?}");
    let dragonclaw = describe_special_effects(&defs[&ItemType::new("WYRMCLAW_MANTLE")]);
    assert_eq!(dragonclaw.len(), 2, "{dragonclaw:?}");
    assert!(dragonclaw[0].contains("+6% max Health"), "{dragonclaw:?}");
    assert!(dragonclaw[1].contains("Every 2s") && dragonclaw[1].contains("2.5% of max HP"), "{dragonclaw:?}");
    let sterak = describe_special_effects(&defs[&ItemType::new("COLOSSUS_GIRDLE")]);
    assert!(sterak[0].contains("40% of max HP decaying over 4s"), "{sterak:?}");
    // A custom configured duration flows through resolution/description.
    let mut custom = fx.clone();
    custom.duration_secs = 12.0;
    assert_eq!(custom.resolve_effect(&custom.effects[0]).duration_secs, 12.0);
}
