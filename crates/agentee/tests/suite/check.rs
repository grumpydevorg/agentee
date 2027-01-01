use agentee_core::project::Kind;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Case {
    example: &'static str,
    file: &'static str,
    from: &'static str,
    to: &'static str,
    error: &'static str,
}

fn case(kind: Kind) -> Case {
    let (example, file, from, to, error) = match kind {
        Kind::Board => ("preamp", "preamp.board.toml", "\"jlcpcb\"", "\"nofab\"", "nofab"),
        Kind::Symbol => ("demo", "symbols/R.sym.toml", "number = \"2\"", "number = \"1\"", "pin"),
        Kind::Footprint => (
            "demo",
            "footprints/R_0603_1608Metric.fp.toml",
            "number = \"2\"",
            "number = \"2\"\nbogus = 1",
            "bogus",
        ),
        Kind::Schematic => (
            "preamp",
            "preamp.sch.toml",
            "symbol = \"B2B-PH-K-S\"",
            "symbol = \"NOSUCH\"",
            "NOSUCH",
        ),
        Kind::Layout => {
            ("preamp", "preamp.pcb.toml", "board = \"preamp\"", "board = \"nosuch\"", "nosuch")
        }
        Kind::Sim => ("preamp", "preamp-ac.sim.toml", "net = \"IN\"", "net = \"NOSUCH\"", "NOSUCH"),
    };
    Case { example, file, from, to, error }
}

pub fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

fn scratch(name: &str, example: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("check").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(example), &dir);
    dir
}

fn check(cwd: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_agentee"))
        .arg("check")
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.code().unwrap(), text)
}

#[test]
fn a_clean_file_checked_alone_passes() {
    for kind in Kind::ALL {
        let c = case(kind);
        assert!(c.file.ends_with(kind.ext()));
        let dir = scratch(&format!("clean{}", kind.ext()), c.example);
        std::fs::write(dir.join("other.board.toml"), "not toml [").unwrap();
        let (code, text) = check(&dir, &[c.file]);
        assert_eq!(code, 0, "{}: {text}", c.file);
        assert!(text.contains(": 0 errors"), "{}: {text}", c.file);
    }
}

#[test]
fn a_broken_file_checked_alone_fails_with_its_error() {
    for kind in Kind::ALL {
        let c = case(kind);
        let dir = scratch(&format!("broken{}", kind.ext()), c.example);
        let path = dir.join(c.file);
        let src = std::fs::read_to_string(&path).unwrap();
        assert!(src.contains(c.from), "{}: no `{}`", c.file, c.from);
        std::fs::write(&path, src.replacen(c.from, c.to, 1)).unwrap();
        for args in [vec![c.file], vec![path.to_str().unwrap()], vec![c.file, "--json"]] {
            let (code, text) = check(&dir, &args);
            assert_eq!(code, 1, "{}: {text}", c.file);
            assert!(text.contains(c.error), "{}: {text}", c.file);
        }
    }
}

#[test]
fn item_and_info_work_on_a_single_file() {
    let dir = scratch("item", "preamp");
    let (code, text) = check(&dir, &["preamp.sch.toml", "--item", "preamp", "--info"]);
    assert_eq!(code, 0, "{text}");
}

#[test]
fn a_missing_path_says_so() {
    let dir = scratch("missing", "demo");
    for path in ["nope", "nope.sch.toml"] {
        let (code, text) = check(&dir, &[path]);
        assert_eq!(code, 2, "{text}");
        assert!(text.contains(&format!("{path}: does not exist")), "{text}");
    }
}

#[test]
fn a_wrong_extension_names_every_kind_once() {
    let dir = scratch("extension", "demo");
    std::fs::write(dir.join("x.json"), "{}").unwrap();
    let (code, text) = check(&dir, &["x.json"]);
    assert_eq!(code, 2, "{text}");
    for kind in Kind::ALL {
        assert!(text.contains(kind.ext()), "{text}");
    }
    assert_eq!(text.matches("x.json").count(), 1, "{text}");
}
