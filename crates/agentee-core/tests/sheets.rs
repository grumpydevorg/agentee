use agentee_core::{Project, Severity};

fn load(tag: &str, files: &[(&str, &str)]) -> Project {
    let d = std::env::temp_dir().join(format!("agentee-sheets-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for (name, text) in files {
        std::fs::write(d.join(format!("{name}.sch.toml")), text).unwrap();
    }
    let p = Project::load(&d).unwrap();
    let _ = std::fs::remove_dir_all(&d);
    p
}

#[test]
fn sheets_that_include_each_other_are_an_error_on_each() {
    let p = load(
        "loop",
        &[
            ("a", "name = \"a\"\nsheets = [\"b\"]\n"),
            ("b", "name = \"b\"\nsheets = [\"a\"]\n"),
            ("c", "name = \"c\"\nsheets = [\"d\"]\n"),
            ("d", "name = \"d\"\n"),
        ],
    );
    let looped = |name: &str| {
        let e = p.schematics.iter().find(|s| s.name == name).unwrap();
        let mut bad = e.diags.iter().filter(|d| d.severity == Severity::Error);
        bad.any(|d| d.message.contains("includes itself"))
    };
    assert_eq!(["a", "b", "c", "d"].map(looped), [true, true, false, false]);
}

#[test]
fn a_design_is_its_schematic_and_every_sheet_below_it() {
    let p = load(
        "design",
        &[
            ("top", "name = \"top\"\nsheets = [\"mid\"]\n"),
            ("mid", "name = \"mid\"\nsheets = [\"low\"]\n"),
            ("low", "name = \"low\"\n"),
            ("other", "name = \"other\"\n"),
        ],
    );
    let files = |root: &str| -> Vec<String> {
        let paths = p.design_files(root);
        paths.iter().map(|f| f.file_name().unwrap().to_str().unwrap().to_string()).collect()
    };
    assert_eq!(files("top"), ["top.sch.toml", "mid.sch.toml", "low.sch.toml"]);
    assert_eq!(files("other"), ["other.sch.toml"]);
}

#[test]
fn a_net_named_twice_in_one_file_is_an_error_there() {
    let twice = "[[nets]]\nname = \"X\"\npins = []\n[[nets]]\nname = \"X\"\npins = []\n";
    let once = "[[nets]]\nname = \"X\"\npins = []\n";
    let p = load(
        "twice",
        &[
            ("alone", &format!("name = \"alone\"\n{twice}")),
            ("sheet", &format!("name = \"sheet\"\n{twice}")),
            ("top", &format!("name = \"top\"\nsheets = [\"sheet\", \"other\"]\n{once}")),
            ("other", &format!("name = \"other\"\n{once}")),
            ("both", &format!("name = \"both\"\nsheets = [\"other\"]\n{twice}")),
        ],
    );
    let used_twice = |name: &str| {
        let e = p.schematics.iter().find(|s| s.name == name).unwrap();
        e.diags.iter().filter(|d| d.message.contains("net name is used twice")).count()
    };
    assert_eq!(["alone", "sheet", "top", "other", "both"].map(used_twice), [1, 1, 0, 0, 1]);
}

#[test]
fn a_design_that_includes_itself_has_each_file_once() {
    let p = load(
        "once",
        &[("a", "name = \"a\"\nsheets = [\"b\"]\n"), ("b", "name = \"b\"\nsheets = [\"a\"]\n")],
    );
    assert_eq!(p.design_files("a").len(), 2);
    assert_eq!(p.design_files("b").len(), 2);
}
