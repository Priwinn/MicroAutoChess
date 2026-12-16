use super::*;

#[test]
fn parses_mappings_sequences_and_inline_values() {
    let src = r#"
version: 1
flag: true
ratio: 0.15
boardSize: [7, 8]
name: Warrior's Blade
units:
  WARRIOR:
    name: Warrior
    baseStats:
      health: 1200
      critRate: 0.25
pveRounds:
  - name: Minions I
    monsters:
      - unitType: MINION
        count: 2
        level: 1
    gold: 2
    components: 1
emptyMap: {}
emptyList: []
"#;
    let v = parse_yaml_value(src).unwrap();
    assert_eq!(v["version"], 1);
    assert_eq!(v["flag"], true);
    assert_eq!(v["boardSize"], serde_json::json!([7, 8]));
    assert_eq!(v["name"], "Warrior's Blade");
    assert_eq!(v["units"]["WARRIOR"]["baseStats"]["health"], 1200);
    assert_eq!(v["pveRounds"][0]["monsters"][0]["unitType"], "MINION");
    assert_eq!(v["pveRounds"][0]["monsters"][0]["count"], 2);
    assert_eq!(v["pveRounds"][0]["gold"], 2);
    assert_eq!(v["emptyMap"], serde_json::json!({}));
    assert_eq!(v["emptyList"], serde_json::json!([]));
}

#[test]
fn parses_hydra_root_and_group_configs() {
    let root = parse_yaml_value(include_str!("../../../../configs/conf/config.yaml")).unwrap();
    let defaults = root["defaults"].as_array().unwrap();
    assert_eq!(defaults[0]["game/base@game"], "default");
    let count_prefix = |needle: &str| {
        defaults
            .iter()
            .filter(|e| {
                e.as_object()
                    .map(|o| o.keys().any(|k| k.contains(needle)))
                    .unwrap_or(false)
            })
            .count()
    };
    // Registry entries are auto-discovered from folders by build.rs and
    // are not individually listed in config.yaml.
    assert_eq!(count_prefix("@game.itemDefinitions."), 0, "no per-item defaults entries");
    assert_eq!(count_prefix("@game.traitDefinitions."), 0, "no per-trait defaults entries");
    assert_eq!(count_prefix("@game.units."), 0, "no per-unit defaults entries");
    assert_eq!(count_prefix("@game.spellParams."), 0, "no per-spell defaults entries");
    assert!(defaults.iter().any(|e| e.as_object().map(|o| o.get("variant@game") == Some(&Value::String("default".into()))).unwrap_or(false)));
    assert!(defaults.iter().any(|e| e == &Value::String("_self_".into())));
    let train = parse_yaml_value(include_str!("../../../../configs/conf/train/default.yaml")).unwrap();
    assert_eq!(train["timesteps"], 30000);
    assert_eq!(train["policy"]["net_arch"], serde_json::json!([256, 256]));
    let eval = parse_yaml_value(include_str!("../../../../configs/conf/eval/default.yaml")).unwrap();
    assert_eq!(eval["episodes"], 20);
    assert_eq!(eval["seed_base"], 90000);
    let env = parse_yaml_value(include_str!("../../../../configs/conf/env/default.yaml")).unwrap();
    assert_eq!(env["player_count"], 4);
    assert_eq!(env["max_episode_steps"], 3000);
    let pool = parse_yaml_value(include_str!("../../../../configs/conf/variant/pool.yaml")).unwrap();
    assert_eq!(pool["interestCap"], 8);
    // Registry entries are individual YAML files holding the object directly.
    let item = parse_yaml_value(include_str!("../../../../configs/conf/game/items/default/WARRIORS_BLADE.yaml")).unwrap();
    assert_eq!(item["itemType"], "WARRIORS_BLADE");
    assert_eq!(item["name"], "Warrior's Blade");
    assert_eq!(item["glyph"], "SWORD");
    let deathblade = parse_yaml_value(include_str!("../../../../configs/conf/game/items/default/KINGSBANE.yaml")).unwrap();
    assert_eq!(deathblade["recipe"], serde_json::json!(["WARRIORS_BLADE", "WARRIORS_BLADE"]));
    assert_eq!(deathblade["name"], "Kingsbane");
    let trait_def = parse_yaml_value(include_str!("../../../../configs/conf/game/traits/default/Bulwark.yaml")).unwrap();
    assert_eq!(trait_def["traitType"], "Bulwark");
    let unit = parse_yaml_value(include_str!("../../../../configs/conf/game/units/default/WARRIOR.yaml")).unwrap();
    assert_eq!(unit["name"], "Warrior");
    assert_eq!(unit["symbol"], "W");
    assert_eq!(unit["roles"], serde_json::json!(["FIGHTER"]));
    assert_eq!(unit["shopOrder"], 0);
    assert_eq!(unit["baseStats"]["health"], 1200);
    assert_eq!(unit["traits"], serde_json::json!(["Bulwark", "Quickblade"]));
    assert_eq!(unit["rarity"], "COMMON");
    let spell = parse_yaml_value(include_str!("../../../../configs/conf/game/spells/default/single_target_magic_damage_splash.yaml")).unwrap();
    assert_eq!(spell["name"], "single_target_magic_damage_splash");
    assert_eq!(spell["target"]["kind"], "CURRENT_TARGET");
    assert_eq!(spell["effects"][0]["kind"], "DAMAGE");
    assert_eq!(spell["effects"][0]["baseDamage"], 250);
    assert_eq!(spell["visual"]["projectile"], true);
}

#[test]
fn registry_folders_are_auto_discovered() {
    use std::path::PathBuf;
    let conf = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../configs/conf/game");
    let file_stems = |rel: &str| -> Vec<String> {
        let dir = conf.join(rel);
        let mut v: Vec<String> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().map(|x| x == "yaml" || x == "yml").unwrap_or(false))
            .map(|p| p.file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    };
    let fragment_stems = |frags: &[(&str, &str)]| -> Vec<String> {
        let mut v: Vec<String> = frags.iter().map(|(k, _)| (*k).to_string()).collect();
        v.sort();
        v
    };
    assert_eq!(fragment_stems(crate::params::ITEM_DEFINITION_FRAGMENTS), file_stems("items/default"));
    assert_eq!(fragment_stems(crate::params::TRAIT_DEFINITION_FRAGMENTS), file_stems("traits/default"));
    assert_eq!(fragment_stems(crate::params::ROLE_DEFINITION_FRAGMENTS), file_stems("roles/default"));
    assert_eq!(fragment_stems(crate::params::UNIT_FRAGMENTS), file_stems("units/default"));
    assert_eq!(fragment_stems(crate::params::SPELL_DEFINITION_FRAGMENTS), file_stems("spells/default"));

    // Every YAML file in the registry folders is present in the composed
    // embedded default config.
    let composed = crate::params::embedded_default_value();
    assert_eq!(composed["units"].as_object().unwrap().len(), file_stems("units/default").len());
    assert_eq!(composed["itemDefinitions"].as_object().unwrap().len(), file_stems("items/default").len());
    assert_eq!(composed["traitDefinitions"].as_object().unwrap().len(), file_stems("traits/default").len());
    assert_eq!(composed["roleDefinitions"].as_object().unwrap().len(), file_stems("roles/default").len());
    assert_eq!(composed["spellParams"].as_object().unwrap().len(), file_stems("spells/default").len());
}

#[test]
fn embedded_hydra_registry_fragments_match_json_export() {
    let composed = crate::params::embedded_default_value();
    let json_v: Value = serde_json::from_str(include_str!("../../../../configs/default.json")).unwrap();
    assert_eq!(composed, json_v, "configs/conf/game/** must stay synced with configs/default.json");
}
