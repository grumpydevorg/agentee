//! A net name that no net has is an error wherever one is written: in a file or on the command
//! line. Every case also runs with the right name, so that it is the name that makes the error.
use std::path::{Path, PathBuf};
use std::process::Command;

fn copy(example: &str, tag: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(example);
    let d = std::env::temp_dir().join(format!("agentee-nets-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    for sub in ["", "symbols", "footprints"] {
        std::fs::create_dir_all(d.join(sub)).unwrap();
        for f in std::fs::read_dir(from.join(sub)).unwrap().map(|e| e.unwrap().path()) {
            if f.is_file() {
                std::fs::copy(&f, d.join(sub).join(f.file_name().unwrap())).unwrap();
            }
        }
    }
    d
}

fn run(d: &Path, args: &[&str]) -> (String, bool) {
    let out = Command::new(env!("CARGO_BIN_EXE_agentee")).args(args).current_dir(d).output();
    let out = out.unwrap();
    let text = [out.stdout, out.stderr].concat();
    (String::from_utf8_lossy(&text).into_owned(), out.status.success())
}

fn add(d: &Path, file: &str, text: &str) {
    let old = std::fs::read_to_string(d.join(file)).unwrap();
    std::fs::write(d.join(file), format!("{old}\n{text}")).unwrap();
}

#[test]
fn a_wrong_net_in_a_list_of_a_file_is_an_error() {
    let lists = [
        ("stitching[0]", "[[stitching]]\nnet = \"GND\"\nfence = [\"RF_IN\", \"NET\"]\n"),
        ("fanouts[0]", "[[fanouts]]\nref = \"*\"\nnets = [\"GND\", \"NET\"]\n"),
        ("fanouts[0]", "[[fanouts]]\nref = \"*\"\nalways = [\"NET\"]\n"),
        (
            "match_groups[0]",
            "[[match_groups]]\nname = \"m\"\ntolerance = \"99mm\"\nnets = [\"RF_*\", \"NET\"]\n",
        ),
        ("interface i", "[[interfaces]]\nname = \"i\"\nnets = [\"RF_IN\", \"NET\"]\n"),
        ("test.nets", "[test]\nnets = [\"GND\", \"NET\"]\n"),
        ("test.exclude", "[test]\nexclude = [\"NET\"]\n"),
        (
            "keepouts[0]",
            "[[keepouts]]\npoints = [[1, 1], [2, 1], [2, 2]]\nnets = [\"GND\", \"NET\"]\n",
        ),
        ("engine.planes.layers", "[engine.planes.layers]\n\"B.Cu\" = [\"GND\", \"NET\"]\n"),
    ];
    for (at, list) in lists {
        for (net, level) in [("VCC", None), ("VCCC", Some("error")), ("LED_X*", Some("warning"))] {
            // Planes take names only, and these two always held a glob to it.
            let strict = ["engine", "keepouts"].iter().any(|s| at.starts_with(s));
            let level = level.map(|l| if strict || list.contains("always") { "error" } else { l });
            let d = copy("lna", "lists");
            add(&d, "lna.pcb.toml", &list.replace("NET", net));
            let (out, _) = run(&d, &["check", "."]);
            let about = |level: &str| {
                out.lines().any(|l| l.starts_with(level) && l.contains(at) && l.contains(" net "))
            };
            assert_eq!(about("error"), level == Some("error"), "{at} {net}: {out}");
            let named = out.lines().find(|l| l.contains(&format!("`{net}`")));
            assert_eq!(named.map(|l| l.split(':').next().unwrap()), level, "{at} {net}: {out}");
        }
    }
}

/// It left the net out of the barrier with no more than a warning that it is in no domain.
#[test]
fn a_wrong_net_in_an_isolation_domain_is_an_error() {
    let domains = "[[domains]]\nname = \"a\"\nnets = [\"NET\"]\n\n[[domains]]\nname = \"b\"\nclasses = [\"Signal\", \"RF\", \"Ground\"]\nnets = [\"VEXT\", \"VBIAS\"]\n\n[[barriers]]\nbetween = [\"a\", \"b\"]\nclearance = \"2mm\"\n";
    for (net, known) in [("VCC", true), ("VCCC", false), ("VCCC*", false)] {
        let d = copy("lna", "domains");
        add(&d, "lna.board.toml", &domains.replace("NET", net));
        let (out, ok) = run(&d, &["check", "."]);
        assert!(!ok, "{net}: {out}");
        assert_eq!(out.contains(&format!("domain a: no net matches `{net}`")), !known, "{out}");
        assert_eq!(out.contains("[isolation-clearance]"), known, "{out}");
        assert_eq!(out.contains("[isolation-unassigned]"), !known, "{out}");
        assert!(!out.contains("[isolation-domain]"), "a net is in two domains: {out}");
    }
}

/// The nets that are named right may still cross it, or the engine would take their tracks out.
#[test]
fn a_wrong_net_in_a_keepout_does_not_bar_the_right_ones() {
    let d = copy("lna", "keepout");
    let all = "[[0, 0], [100, 0], [100, 100], [0, 100]]";
    for (nets, crossing) in [("[\"GND\", \"RF_*\", \"NOPE\"]", false), ("[\"NOPE\"]", true)] {
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/lna/lna.pcb.toml");
        std::fs::copy(from, d.join("lna.pcb.toml")).unwrap();
        add(&d, "lna.pcb.toml", &format!("[[keepouts]]\npoints = {all}\nnets = {nets}\n"));
        let (out, _) = run(&d, &["check", "."]);
        assert!(out.contains("no net matches `NOPE`"), "{out}");
        let barred = |net: &str| out.lines().any(|l| l.contains("[keepout]") && l.contains(net));
        assert_eq!((barred("GND"), barred("RF_OUT")), (crossing, crossing), "{nets}: {out}");
        assert!(barred("VCC"), "{nets}: {out}");
    }
}

#[test]
fn a_command_refuses_a_net_the_board_does_not_have() {
    let d = copy("lna", "commands");
    let before = std::fs::read_to_string(d.join("lna.pcb.toml")).unwrap();
    for command in ["route", "tune", "neck", "tie", "testpoints"] {
        let (out, ok) = run(&d, &[command, "lna", "--nets", "GND,GNDD"]);
        assert!(!ok && out.contains("no net is named `GNDD`"), "{command}: {out}");
        let (out, ok) = run(&d, &[command, "lna", "--nets", "NO*"]);
        assert!(!ok && out.contains("no net matches `NO*`"), "{command}: {out}");
        for nets in ["GND", "GND,NO*"] {
            let (out, _) = run(&d, &[command, "lna", "--nets", nets, "--dry-run"]);
            assert!(!out.contains("no net "), "{command} {nets}: {out}");
        }
    }
    let (out, ok) = run(&d, &["route", "lna", "--nets", "LED_A,LEDD", "--reroute"]);
    assert!(!ok && out.contains("no net is named `LEDD`"), "{out}");
    let after = std::fs::read_to_string(d.join("lna.pcb.toml")).unwrap();
    assert!(after == before, "the file changed");
}

/// Its tracks are still in the file, and naming the net is how they are taken out.
#[test]
fn a_reroute_may_name_a_net_that_only_has_old_copper() {
    let d = copy("lna", "renamed");
    let old = "[[tracks]]\nnet = \"RENAMED\"\nlayer = \"F.Cu\"\npoints = [[1, 1], [2, 1]]\n";
    add(&d, "lna.pcb.toml", old);
    let (out, ok) = run(&d, &["route", "lna", "--nets", "LED_A,RENAMED", "--reroute"]);
    assert!(ok, "{out}");
    let after = std::fs::read_to_string(d.join("lna.pcb.toml")).unwrap();
    assert!(!after.contains("RENAMED\"") && after.contains("net = \"LED_A\""), "{after}");
}

/// The engine holds nets by index; what it prints is for people and scripts.
#[test]
fn the_layout_report_names_the_nets_of_the_route() {
    let d = copy("preamp", "report");
    let out = Command::new(env!("CARGO_BIN_EXE_agentee"))
        .args(["layout", "preamp", "--from", "finish", "--json", "--dry-run"])
        .current_dir(&d)
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let tracks = report["detail"]["tracks"].as_array().unwrap();
    assert!(tracks.iter().any(|t| t["net"] == "VBAT"), "{tracks:?}");
}
