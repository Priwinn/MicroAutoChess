use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn copy_fragment(src: &Path, out: &Path, rel: &str) -> String {
    let dst = out.join("cfg").join(rel);
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).expect("create cfg mirror dir");
    }
    fs::copy(src, &dst).expect("copy config fragment");
    format!("include_str!(\"cfg/{}\")", rel.replace('\\', "/"))
}

fn registry_const(name: &str, dir: &Path, rel_head: &str, out: &Path) -> String {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read registry dir {}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "yaml" || x == "yml").unwrap_or(false))
        .collect();
    entries.sort();
    let mut code = format!("pub const {name}: &[(&str, &str)] = &[\n");
    for path in entries {
        let key = path
            .file_stem()
            .and_then(|s| s.to_str())
            .expect("registry fragment file name");
        let rel = format!("{rel_head}/{}", path.file_name().unwrap().to_string_lossy());
        let inc = copy_fragment(&path, out, &rel);
        code.push_str(&format!("    ({:?}, {}),\n", key, inc));
    }
    code.push_str("];\n");
    code
}

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let conf = manifest.join("../configs/conf");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed={}", conf.display());

    let top_level = [
        "game/base/default.yaml",
        "game/economy/default.yaml",
        "game/combat/default.yaml",
        "game/units/default.yaml",
        "game/pve/default.yaml",
    ];
    let mut code = String::new();
    code.push_str("pub const CONFIG_TOP_LEVEL_FRAGMENTS: &[(&str, &str)] = &[\n");
    for rel in top_level {
        let src = conf.join(rel);
        println!("cargo:rerun-if-changed={}", src.display());
        let inc = copy_fragment(&src, &out, rel);
        code.push_str(&format!("    ({:?}, {}),\n", rel, inc));
    }
    code.push_str("];\n");

    let registries = [
        ("ITEM_DEFINITION_FRAGMENTS", "game/items/default", "game/items/default"),
        ("ITEM_19_2_FRAGMENTS", "game/items/19_2", "game/items/19_2"),
        ("TRAIT_DEFINITION_FRAGMENTS", "game/traits/default", "game/traits/default"),
        ("TRAIT_19_2_FRAGMENTS", "game/traits/19_2", "game/traits/19_2"),
        ("ROLE_DEFINITION_FRAGMENTS", "game/roles/default", "game/roles/default"),
        ("UNIT_FRAGMENTS", "game/units/default", "game/units/default"),
        ("UNIT_19_2_FRAGMENTS", "game/units/19_2", "game/units/19_2"),
        ("SPELL_DEFINITION_FRAGMENTS", "game/spells/default", "game/spells/default"),
    ];
    for (const_name, dir_rel, rel_head) in registries {
        let dir = conf.join(dir_rel);
        println!("cargo:rerun-if-changed={}", dir.display());
        code.push_str(&registry_const(const_name, &dir, rel_head, &out));
    }

    fs::write(out.join("config_fragments.rs"), code).expect("write generated config fragments");
}
