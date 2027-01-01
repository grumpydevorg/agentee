//! Every command that needs a board, a schematic or a layout, in every state the files of that kind can be in.
//!
//! One rule holds for all: a file that is named is the one that is used. When none is named, the only one is, and a
//! file that did not load counts. Otherwise the command says why, with the file to fix or the names to choose from.

use agentee_core::project::Kind;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

/// What a project has of one kind. Its own is `preamp`, and `other` is a second one.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Files {
    /// Its own.
    Own,
    /// Its own and another.
    Two,
    /// Its own, which does not open, and another.
    OwnBroken,
    /// Only its own, which does not open.
    OnlyBroken,
    /// Its own and another, which does not open.
    OtherBroken,
    Nothing,
}

/// Whether the command, or the file it reads, names the file.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Name {
    Unnamed,
    Own,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Want {
    /// It goes on with its own.
    Works,
    /// It gives the names to choose from.
    Choose,
    /// It names the file that did not load.
    Broken(&'static str),
    /// It says that there is none.
    Nothing,
    /// It says that there is none of that name.
    Missing(&'static str),
}

const STATES: [(Files, Name, Want); 18] = [
    (Files::Own, Name::Unnamed, Want::Works),
    (Files::Own, Name::Own, Want::Works),
    (Files::Own, Name::Missing, Want::Missing("nope")),
    (Files::Two, Name::Unnamed, Want::Choose),
    (Files::Two, Name::Own, Want::Works),
    (Files::Two, Name::Missing, Want::Missing("nope")),
    (Files::OwnBroken, Name::Unnamed, Want::Broken("preamp")),
    (Files::OwnBroken, Name::Own, Want::Broken("preamp")),
    (Files::OwnBroken, Name::Missing, Want::Missing("nope")),
    (Files::OnlyBroken, Name::Unnamed, Want::Broken("preamp")),
    (Files::OnlyBroken, Name::Own, Want::Broken("preamp")),
    (Files::OnlyBroken, Name::Missing, Want::Missing("nope")),
    (Files::OtherBroken, Name::Unnamed, Want::Broken("other")),
    (Files::OtherBroken, Name::Own, Want::Works),
    (Files::OtherBroken, Name::Missing, Want::Missing("nope")),
    (Files::Nothing, Name::Unnamed, Want::Nothing),
    (Files::Nothing, Name::Own, Want::Missing("preamp")),
    (Files::Nothing, Name::Missing, Want::Missing("nope")),
];

/// What a command did: whether it went on, and what it said.
struct Said {
    works: bool,
    text: String,
}

/// A simulation of the copper of a layout.
const FIELD: &str = "name = \"field\"\n\n[frequency]\nstart = \"1MHz\"\nstop = \"100MHz\"\npoints = 10\n\n\
                     [[ports]]\nname = \"IN\"\npad = \"J1.1\"\n";

fn edit(path: &Path, change: impl Fn(String) -> String) {
    std::fs::write(path, change(std::fs::read_to_string(path).unwrap())).unwrap();
}

/// A copy of the preamp with its files of `kind` in a state, and everything of another kind named.
fn project(kind: Kind, files: Files, name: Name) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let k = N.fetch_add(1, Ordering::SeqCst);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("pick-{k}"));
    let _ = std::fs::remove_dir_all(&dir);
    crate::check::copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/preamp"), &dir);
    std::fs::write(dir.join("field.sim.toml"), FIELD).unwrap();

    let key = format!("{} = ", kind.name());
    for user in ["preamp.pcb.toml", "preamp.sch.toml", "preamp-ac.sim.toml", "field.sim.toml"] {
        let takes = match kind {
            Kind::Board => user.ends_with(".pcb.toml") || user.ends_with(".sch.toml"),
            Kind::Schematic => user != "preamp.sch.toml" && user != "field.sim.toml",
            _ => user == "field.sim.toml",
        };
        if !takes {
            continue;
        }
        edit(&dir.join(user), |src| {
            let mut lines: Vec<String> =
                src.lines().filter(|l| !l.starts_with(&key)).map(String::from).collect();
            match name {
                Name::Unnamed => {}
                Name::Own => lines.insert(1, format!("{key}\"preamp\"")),
                Name::Missing => lines.insert(1, format!("{key}\"nope\"")),
            }
            lines.join("\n") + "\n"
        });
    }

    let ext = kind.ext();
    let (own, other) = (dir.join(format!("preamp{ext}")), dir.join(format!("other{ext}")));
    if matches!(files, Files::Two | Files::OwnBroken | Files::OtherBroken) {
        // The other board has four layers and no class `Power`, so that what it is used for comes out different.
        let src = std::fs::read_to_string(&own).unwrap();
        let src = src.replacen("name = \"preamp\"", "name = \"other\"", 1);
        let src = match kind {
            Kind::Board => src
                .replace("\"jlcpcb-2l-1.6mm\"", "\"JLC04161H-7628\"")
                .replace("name = \"Power\"", "name = \"Supply\""),
            _ => src,
        };
        std::fs::write(&other, src).unwrap();
    }
    match files {
        Files::OwnBroken | Files::OnlyBroken => edit(&own, |src| src + "\n[broken\n"),
        Files::OtherBroken => edit(&other, |src| src + "\n[broken\n"),
        Files::Nothing => std::fs::remove_file(&own).unwrap(),
        Files::Own | Files::Two => {}
    }
    dir
}

fn run(dir: &Path, args: &[&str]) -> Said {
    let out =
        Command::new(env!("CARGO_BIN_EXE_agentee")).args(args).current_dir(dir).output().unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    Said { works: out.status.success(), text }
}

/// The errors `check` has for what `file` says at `kind`.
fn check(dir: &Path, file: &str, kind: Kind) -> Said {
    let report: serde_json::Value =
        serde_json::from_str(&run(dir, &["check", "--json"]).text).unwrap();
    let errors: Vec<&str> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] == "error" && d["at"] == kind.name())
        .filter(|d| d["file"].as_str().is_some_and(|f| f.ends_with(file)))
        .map(|d| d["message"].as_str().unwrap())
        .collect();
    Said { works: errors.is_empty(), text: errors.join("\n") }
}

fn right(kind: Kind, want: Want, said: &Said) -> bool {
    let (what, has) = (kind.name(), |s: &str| said.text.contains(s));
    let says = match want {
        Want::Works => return said.works,
        Want::Choose => has("other") && has("preamp") && (has("name one") || has("set one")),
        Want::Broken(name) => has(&format!("`{name}{}` did not load", kind.ext())),
        Want::Nothing => has(&format!("no {what} in the project")),
        Want::Missing(name) => has(&format!("no {what} named `{name}`")),
    };
    says && !said.works
}

/// Runs a command in every state but those it leaves out, and lists all that are wrong.
fn all_states(kind: Kind, leave_out: &[(Files, Name)], command: impl Fn(&Path, Name) -> Said) {
    let mut wrong = Vec::new();
    for (files, name, want) in STATES {
        if leave_out.contains(&(files, name)) {
            continue;
        }
        let dir = project(kind, files, name);
        let said = command(&dir, name);
        if !right(kind, want, &said) {
            let text = said.text.trim().replace('\n', "\n      ");
            let went = if said.works { "went on" } else { "refused" };
            wrong.push(format!("  {files:?}, {name:?}: want {want:?}, it {went}:\n      {text}"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(wrong.is_empty(), "{} states are wrong\n{}", wrong.len(), wrong.join("\n"));
}

/// `calc` takes the name of a board from the command line.
fn calc(dir: &Path, what: &str, name: Name) -> Said {
    let mut args = vec!["calc", what, "-p", ".", "--layer", "F.Cu", "--width", "0.3mm"];
    match name {
        Name::Unnamed => {}
        Name::Own => args.extend(["--board", "preamp"]),
        Name::Missing => args.extend(["--board", "nope"]),
    }
    run(dir, &args)
}

/// Runs an edit of a file of the preamp. It went on when that file is not as it was.
fn change(dir: &Path, file: &str, args: &[&str]) -> Said {
    let path = dir.join(file);
    let before = std::fs::read_to_string(&path).unwrap();
    let said = run(dir, args);
    Said { works: std::fs::read_to_string(&path).unwrap() != before, ..said }
}

fn add_track(dir: &Path, layer: &str) -> Said {
    let args = ["edit", "pcb", "preamp", "track", "OUT", layer, "1,1", "2,2"];
    change(dir, "preamp.pcb.toml", &args)
}

fn place(dir: &Path) -> Said {
    run(dir, &["place", "preamp", "--keep-placed", "--dry-run"])
}

#[test]
fn the_board_of_a_layout() {
    all_states(Kind::Board, &[], |dir, _| check(dir, "preamp.pcb.toml", Kind::Board));
}

/// A schematic needs no board.
#[test]
fn the_board_of_a_schematic() {
    let none = [(Files::Nothing, Name::Unnamed)];
    all_states(Kind::Board, &none, |dir, _| check(dir, "preamp.sch.toml", Kind::Board));
    let dir = project(Kind::Board, Files::Nothing, Name::Unnamed);
    assert!(check(&dir, "preamp.sch.toml", Kind::Board).works);
}

/// 0.3 mm is 123 ohm on the board of the preamp and 56 ohm on the other one.
#[test]
fn the_board_of_an_impedance() {
    all_states(Kind::Board, &[], |dir, name| {
        let said = calc(dir, "impedance", name);
        assert!(!said.works || said.text.contains("\"impedance_ohm\": 123."), "{}", said.text);
        said
    });
}

#[test]
fn a_board_is_found_by_its_kind_and_name_in_any_case() {
    let dir = project(Kind::Board, Files::Two, Name::Own);
    for board in ["board:preamp", "PREAMP", "board:Preamp"] {
        let said = run(&dir, &["calc", "impedance", "--width", "0.3mm", "--board", board]);
        assert!(said.text.contains("\"impedance_ohm\": 123."), "{board}: {}", said.text);
    }
}

/// The solver needs a GPU, so only the states in which it does not get that far.
#[test]
fn the_board_of_a_field_solution() {
    let solved = [
        (Files::Own, Name::Unnamed),
        (Files::Own, Name::Own),
        (Files::Two, Name::Own),
        (Files::OtherBroken, Name::Own),
    ];
    all_states(Kind::Board, &solved, |dir, name| calc(dir, "field", name));
}

#[test]
fn the_board_of_a_track() {
    all_states(Kind::Board, &[], |dir, _| add_track(dir, "F.Cu"));
}

/// Only the other board has inner layers.
#[test]
fn a_track_is_held_to_the_layers_of_the_board_that_is_named() {
    let said = add_track(&project(Kind::Board, Files::Two, Name::Own), "In1.Cu");
    assert!(!said.works && said.text.contains("is not a copper layer"), "{}", said.text);
}

/// Only the board of the preamp has the class `Power`, and only the other one has `Supply`.
#[test]
fn the_board_of_the_class_of_a_net() {
    let class = |dir: &Path, class: &str| {
        let args = ["edit", "sch", "preamp", "net", "OUT", "--class", class];
        change(dir, "preamp.sch.toml", &args)
    };
    let no_board = [Name::Unnamed, Name::Own, Name::Missing].map(|n| (Files::Nothing, n));
    all_states(Kind::Board, &no_board, |dir, _| class(dir, "Power"));
    for (files, name) in no_board {
        assert!(class(&project(Kind::Board, files, name), "Power").works, "nothing to check with");
    }
    let said = class(&project(Kind::Board, Files::Two, Name::Own), "Supply");
    assert!(!said.works && said.text.contains("has no netclass `Supply`"), "{}", said.text);
}

#[test]
fn the_board_to_place_on() {
    all_states(Kind::Board, &[], |dir, _| place(dir));
}

#[test]
fn the_schematic_of_a_layout() {
    all_states(Kind::Schematic, &[], |dir, _| check(dir, "preamp.pcb.toml", Kind::Schematic));
}

#[test]
fn the_schematic_of_a_simulation() {
    all_states(Kind::Schematic, &[], |dir, _| check(dir, "preamp-ac.sim.toml", Kind::Schematic));
}

#[test]
fn the_schematic_of_a_track() {
    all_states(Kind::Schematic, &[], |dir, _| add_track(dir, "F.Cu"));
}

#[test]
fn the_schematic_to_place() {
    all_states(Kind::Schematic, &[], |dir, _| place(dir));
}

#[test]
fn the_layout_of_a_simulation() {
    all_states(Kind::Layout, &[], |dir, _| check(dir, "field.sim.toml", Kind::Layout));
}

/// Runs a script of edits on a file. It went on when the line is in that file, and no other is ever touched.
fn script(dir: &Path, kind: Kind, name: Name, line: &str) -> Said {
    let what = match kind {
        Kind::Board => "board",
        Kind::Schematic => "sch",
        _ => "pcb",
    };
    let mut args = vec!["edit", what];
    match name {
        Name::Unnamed => {}
        Name::Own => args.push("preamp"),
        Name::Missing => args.push("nope"),
    }
    args.push("-");
    let read = |stem: &str| std::fs::read_to_string(dir.join(format!("{stem}{}", kind.ext()))).ok();
    let before = (read("preamp"), read("other"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_agentee"))
        .args(&args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(line.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    if read("other") != before.1 {
        return Said { works: true, text: format!("IT EDITED THE OTHER FILE\n{text}") };
    }
    Said { works: read("preamp") != before.0, text }
}

#[test]
fn the_board_a_script_edits() {
    let line = "class Extra --track-width 0.3mm --clearance 0.25mm\n";
    all_states(Kind::Board, &[], |dir, name| script(dir, Kind::Board, name, line));
}

#[test]
fn the_schematic_a_script_edits() {
    all_states(Kind::Schematic, &[], |dir, name| script(dir, Kind::Schematic, name, "set R1 5k\n"));
}

#[test]
fn the_layout_a_script_edits() {
    let line = "track OUT F.Cu 1,1 2,2\n";
    all_states(Kind::Layout, &[], |dir, name| script(dir, Kind::Layout, name, line));
}

/// A layout does not load when its board is not known, and a script that names no layout can still give it one.
#[test]
fn a_script_gives_the_only_layout_its_board() {
    let dir = project(Kind::Board, Files::Two, Name::Unnamed);
    let said = script(&dir, Kind::Layout, Name::Unnamed, "board preamp\n");
    assert!(said.works, "{}", said.text);
    assert!(check(&dir, "preamp.pcb.toml", Kind::Board).works);
}

#[test]
fn a_file_that_does_not_open_is_named_with_the_line() {
    let dir = project(Kind::Layout, Files::OwnBroken, Name::Unnamed);
    let said = script(&dir, Kind::Layout, Name::Own, "track OUT F.Cu 1,1 2,2\n");
    let why = "`preamp.pcb.toml` did not load: line ";
    assert!(said.text.contains(why) && said.text.contains("unclosed table"), "{}", said.text);
}

/// Writes the test plan of a schematic, with `J2` as its test point. It is right when the pad is where the layout of
/// the preamp has it, at 3.5 mm. The other layout has it at 5.5 mm.
fn testplan(dir: &Path, schematic: &str, layout: &[&str]) -> Said {
    for (file, x) in
        [("preamp.sch.toml", ""), ("preamp.pcb.toml", "3.5"), ("other.pcb.toml", "5.5")]
    {
        let path = dir.join(file);
        if path.exists() {
            edit(&path, |src| {
                src.replace("J2", "TP9").replacen("at = [3.5,", &format!("at = [{x},"), 1)
            });
        }
    }
    let said = run(dir, &[&["testplan", schematic], layout].concat());
    let plan = std::fs::read_to_string(dir.join("preamp.testplan.toml")).unwrap_or_default();
    Said { works: said.works && plan.contains("x = 3.5\n"), ..said }
}

fn layout_named(name: Name) -> &'static [&'static str] {
    match name {
        Name::Unnamed => &[],
        Name::Own => &["--layout", "preamp"],
        Name::Missing => &["--layout", "nope"],
    }
}

/// A schematic that nothing places yet has a plan too, without the spots of its pads.
#[test]
fn the_layout_of_a_test_plan() {
    let none = [(Files::Nothing, Name::Unnamed)];
    all_states(Kind::Layout, &none, |dir, name| testplan(dir, "preamp", layout_named(name)));
    let dir = project(Kind::Layout, Files::Nothing, Name::Unnamed);
    let said = testplan(&dir, "preamp", &[]);
    let plan = std::fs::read_to_string(dir.join("preamp.testplan.toml")).expect(&said.text);
    assert!(plan.contains("ref = \"TP9\"") && !plan.contains("location"), "{plan}");
}

/// The command always names it. Comparing readings with a plan finds it the same way.
#[test]
fn the_schematic_of_a_test_plan() {
    let unnamed = STATES.map(|(files, ..)| (files, Name::Unnamed));
    all_states(Kind::Schematic, &unnamed, |dir, name| {
        let schematic = if name == Name::Missing { "nope" } else { "preamp" };
        let said = testplan(dir, schematic, &[]);
        if !said.works {
            let measured = run(dir, &["testplan", schematic, "--measured", "readings.csv"]);
            assert_eq!(measured.text, said.text);
        }
        said
    });
}

#[test]
fn a_test_plan_takes_no_layout_of_another_schematic() {
    let dir = project(Kind::Layout, Files::Two, Name::Own);
    let sch = std::fs::read_to_string(dir.join("preamp.sch.toml")).unwrap();
    let sch = sch.replacen("name = \"preamp\"", "name = \"other\"", 1);
    std::fs::write(dir.join("other.sch.toml"), sch).unwrap();
    edit(&dir.join("other.pcb.toml"), |src| {
        src.replacen("schematic = \"preamp\"", "schematic = \"other\"", 1)
    });
    let said = testplan(&dir, "preamp", &[]);
    assert!(said.works, "{}", said.text);
    let said = testplan(&dir, "preamp", &["--layout", "other"]);
    assert!(!said.works && said.text.contains("layout `other` places `other`"), "{}", said.text);
}

#[test]
fn a_test_plan_finds_its_files_by_kind_and_name_in_any_case() {
    let dir = project(Kind::Layout, Files::Two, Name::Own);
    for (schematic, layout) in
        [("sch:preamp", "pcb:preamp"), ("schematic:preamp", "layout:preamp"), ("PREAMP", "PREAMP")]
    {
        let said = testplan(&dir, schematic, &["--layout", layout]);
        assert!(said.works, "{schematic} {layout}: {}", said.text);
    }
}
