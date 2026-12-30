//! A net name that means no net is an error wherever one is written: in a file or on the command
//! line. Every case also runs with the right name, so that it is the name that makes the error.
use std::path::{Path, PathBuf};
use std::process::Command;

fn lna(tag: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/lna");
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
        ("fence", "[[stitching]]\nnet = \"GND\"\nfence = [\"RF_IN\", \"NET\"]\n"),
        ("fanout", "[[fanouts]]\nref = \"*\"\nnets = [\"GND\", \"NET\"]\n"),
        (
            "match",
            "[[match_groups]]\nname = \"m\"\ntolerance = \"99mm\"\nnets = [\"RF_*\", \"NET\"]\n",
        ),
        ("interface", "[[interfaces]]\nname = \"i\"\nnets = [\"RF_IN\", \"NET\"]\n"),
        ("probed", "[test]\nnets = [\"GND\", \"NET\"]\n"),
        ("unprobed", "[test]\nexclude = [\"NET\"]\n"),
        ("planes", "[engine.planes.layers]\n\"B.Cu\" = [\"GND\", \"NET\"]\n"),
        ("keepout", "[[keepouts]]\npoints = [[1, 1], [2, 1], [2, 2]]\nnets = [\"GND\", \"NET\"]\n"),
    ];
    for (tag, list) in lists {
        for (net, known) in [("VCC", true), ("VCCC", false)] {
            let d = lna(tag);
            add(&d, "lna.pcb.toml", &list.replace("NET", net));
            let (out, _) = run(&d, &["check", "."]);
            let named = out.lines().any(|l| l.contains("error") && l.contains("`VCCC`"));
            assert_eq!(named, !known, "{tag} {net}: {out}");
        }
    }
}

/// VCC is in the class that the second domain takes, so a wrong name in the first one moved it
/// over to the side it is to be kept away from, and nothing was left to check.
#[test]
fn a_wrong_net_in_an_isolation_domain_is_an_error() {
    let domains = "[[domains]]\nname = \"a\"\nnets = [\"NET\"]\n\n[[domains]]\nname = \"b\"\nclasses = [\"Power\", \"Signal\", \"RF\", \"Ground\"]\n\n[[barriers]]\nbetween = [\"a\", \"b\"]\nclearance = \"2mm\"\n";
    for (net, known) in [("VCC", true), ("VCCC", false)] {
        let d = lna("domains");
        add(&d, "lna.board.toml", &domains.replace("NET", net));
        let (out, ok) = run(&d, &["check", "."]);
        assert!(!ok, "{net}: {out}");
        assert_eq!(out.contains("domain a: no net matches `VCCC`"), !known, "{out}");
        assert_eq!(out.contains("[isolation-clearance]"), known, "{out}");
    }
}

#[test]
fn a_command_refuses_a_net_the_board_does_not_have() {
    let d = lna("commands");
    let before = std::fs::read_to_string(d.join("lna.pcb.toml")).unwrap();
    for command in ["route", "tune", "neck", "tie", "testpoints"] {
        let (out, ok) = run(&d, &[command, "lna", "--nets", "GND,GNDD"]);
        assert!(!ok && out.contains("no net matches `GNDD`"), "{command}: {out}");
        let (out, _) = run(&d, &[command, "lna", "--nets", "GND", "--dry-run"]);
        assert!(!out.contains("no net matches"), "{command}: {out}");
    }
    let (out, ok) = run(&d, &["route", "lna", "--nets", "LED_A,LEDD", "--reroute"]);
    assert!(!ok && out.contains("no net matches `LEDD`"), "{out}");
    let after = std::fs::read_to_string(d.join("lna.pcb.toml")).unwrap();
    assert!(after == before, "the file changed");
}

/// Its tracks are still in the file, and naming the net is how they are taken out.
#[test]
fn a_reroute_may_name_a_net_that_only_has_old_copper() {
    let d = lna("renamed");
    let old = "[[tracks]]\nnet = \"RENAMED\"\nlayer = \"F.Cu\"\npoints = [[1, 1], [2, 1]]\n";
    add(&d, "lna.pcb.toml", old);
    let (out, ok) = run(&d, &["route", "lna", "--nets", "LED_A,RENAMED", "--reroute"]);
    assert!(ok, "{out}");
    let after = std::fs::read_to_string(d.join("lna.pcb.toml")).unwrap();
    assert!(!after.contains("RENAMED\"") && after.contains("net = \"LED_A\""), "{after}");
}
