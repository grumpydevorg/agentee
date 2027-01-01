use crate::files::copy_dir;
use agentee_core::Project;
use std::path::Path;

/// A simulation of the copper that does not say on which layout.
const FIELD: &str = r#"
name = "field"

[frequency]
start = "1MHz"
stop = "100MHz"
points = 10

[[ports]]
name = "IN"
pad = "J1.1"
"#;

/// A copy of the preamp whose files do not say which board, schematic or layout they mean, with a second one of
/// `kind` beside its own, which `broken` spoils.
fn project(kind: &str, broken: bool) -> Project {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let name = format!("agentee-unopened-{}-{k}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    let preamp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/preamp");
    copy_dir(&preamp, &dir);
    std::fs::write(dir.join("field.sim.toml"), FIELD).unwrap();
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
    assert_eq!(p.sims.len(), 5, "one schematic needs no name");
    let p = project("sch", true);
    assert!(p.sims.is_empty(), "{} simulations are on the other one", p.sims.len());
    assert!(p.failures.iter().any(|f| f.message.contains("which schematic is meant")));
}

#[test]
fn a_layout_does_not_take_the_other_schematic_when_its_own_does_not_open() {
    let p = project("sch", true);
    assert!(p.layouts.is_empty(), "it places `{}`", p.layouts[0].item.schematic);
    let said = p.failures.iter().find(|f| f.item == "preamp" && f.at == "schematic").unwrap();
    assert!(said.message.starts_with("`preamp.sch.toml` did not load"), "{}", said.message);
}

/// The layout file opens here, and only its board does not.
#[test]
fn a_simulation_does_not_say_that_a_layout_does_not_open_when_its_board_does_not() {
    let p = project("board", true);
    let said = p.failures.iter().find(|f| f.item == "field" && f.at == "layout").unwrap();
    assert!(said.message.starts_with("`preamp.pcb.toml` did not load"), "{}", said.message);
}

#[test]
fn a_simulation_does_not_run_on_the_other_layout_when_its_own_does_not_open() {
    let on_field = |p: &Project| p.sims.iter().any(|s| s.name == "field");
    assert!(on_field(&project("pcb", false)), "one layout needs no name");
    let p = project("pcb", true);
    assert_eq!(p.layouts.len(), 1, "the other one opens");
    assert!(!on_field(&p), "it is on layout `{}`", p.layouts[0].name);
    assert!(
        p.failures.iter().any(|f| f.item == "field" && f.message.contains("which layout is meant"))
    );
}
