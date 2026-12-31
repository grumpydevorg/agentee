use agentee_core::Project;
use std::path::{Path, PathBuf};

/// A copy of the preamp whose files do not say which board or schematic they mean, with a second one of
/// `kind` beside its own, which `broken` spoils.
fn project(kind: &str, broken: bool) -> Project {
    let name = format!("agentee-unopened-{}-{kind}-{broken}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    let preamp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/preamp");
    copy(&preamp, &dir);
    for file in ["preamp.pcb.toml", "preamp.sch.toml"] {
        let src = std::fs::read_to_string(dir.join(file)).unwrap();
        let names = |l: &&str| !l.starts_with("board = ") && !l.starts_with("schematic = ");
        let src: Vec<&str> = src.lines().filter(names).collect();
        std::fs::write(dir.join(file), src.join("\n")).unwrap();
    }
    let own = dir.join(format!("preamp.{kind}.toml"));
    let src = std::fs::read_to_string(&own).unwrap();
    if broken {
        let other = src.replacen("name = \"preamp\"", "name = \"other\"", 1);
        std::fs::write(dir.join(format!("other.{kind}.toml")), other).unwrap();
        std::fs::write(&own, src + "\n[broken").unwrap();
    }
    let p = Project::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    p
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path: PathBuf = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

#[test]
fn a_layout_does_not_take_the_other_board_when_its_own_does_not_open() {
    assert_eq!(project("board", false).layouts.len(), 1, "one board needs no name");
    let p = project("board", true);
    assert!(p.layouts.is_empty(), "it is on board `{}`", p.layouts[0].item.board);
    assert!(p.failures.iter().any(|f| f.message.contains("which board is meant")));
}

#[test]
fn a_simulation_does_not_run_on_the_other_schematic_when_its_own_does_not_open() {
    let p = project("sch", false);
    assert_eq!(p.sims.len(), 4, "one schematic needs no name");
    let p = project("sch", true);
    assert!(p.sims.is_empty(), "{} simulations are on the other one", p.sims.len());
    assert!(p.failures.iter().any(|f| f.message.contains("which one is meant")));
}

#[test]
fn a_layout_does_not_take_the_other_schematic_when_its_own_does_not_open() {
    let p = project("sch", true);
    assert!(p.layouts.is_empty(), "it places `{}`", p.layouts[0].item.schematic);
}
