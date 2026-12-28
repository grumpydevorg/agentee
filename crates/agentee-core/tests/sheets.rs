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
