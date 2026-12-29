use agentee_layout::strip_plan;
use agentee_layout::tables::{File, open};
use std::path::Path;

fn spread(text: &str) -> String {
    open(text).unwrap().to_string()
}

#[test]
fn inline_lists_become_entries_and_keep_their_comments() {
    let text = "\
# the board
name = \"x\"
# all of them
tracks = [ # in order
  { net = \"A\", points = [[0, 0], [1, 0]] }, # first
  # by hand
  { net = \"B\", points = [[0, 1], [1, 1]] },
  # no more
] # done
no_connect = [\"R1.1\"]

# plan route
[[vias]]
net = \"A\"
at = [1, 0]
# end plan route
";
    let want = "\
# the board
name = \"x\"
no_connect = [\"R1.1\"]

# all of them
# done
# in order
[[tracks]] # first
net = \"A\"
points = [[0, 0], [1, 0]]

# by hand
# no more
[[tracks]]
net = \"B\"
points = [[0, 1], [1, 1]]

# plan route
[[vias]]
net = \"A\"
at = [1, 0]
# end plan route
";
    assert_eq!(spread(text), want);
    assert_eq!(spread(want), want);
}

#[test]
fn lists_inside_a_table_become_entries_too() {
    let text = "name = \"b\"\n\n[outline]\nsize = [30, 20]\ncutouts = [{ size = [2, 2] }]\n\n[stackup]\npreset = \"p\"\n";
    let want = "name = \"b\"\n\n[outline]\nsize = [30, 20]\n\n[[outline.cutouts]]\nsize = [2, 2]\n\n[stackup]\npreset = \"p\"\n";
    assert_eq!(spread(text), want);
}

#[test]
fn other_text_stays_as_it_is() {
    for text in [
        "a = 1 # one\n\n\n[[tracks]]\nnet   = 'A'\npoints = [\n  [0, 0], # start\n  [1, 0],\n]\n",
        "nets = []\nlist = [1, { a = 1 }]\nlabel = { at = [1, 2] }\n",
        "",
    ] {
        assert_eq!(spread(text), text);
    }
}

#[test]
fn comments_inside_an_entry_go_above_it() {
    let text = "tracks = [\n  {\n    net = \"A\", # power in\n    # on top\n    layer = \"F.Cu\", # wide\n  },\n]\n";
    let want = "# power in\n# on top\n# wide\n[[tracks]]\nnet = \"A\"\nlayer = \"F.Cu\"\n";
    assert_eq!(spread(text).trim_start(), want);
}

#[test]
fn an_empty_list_does_not_clash_with_entries_added_as_text() {
    for key in ["footprints", "tracks", "vias", "zones", "stitching", "fills"] {
        let text = spread(&format!("name = \"x\"\n# mine\n{key} = []\n"));
        assert!(text.contains("# mine\n"), "{text}");
        assert!(open(&format!("{text}\n[[{key}]]\nnet = \"A\"\n")).is_ok(), "{text}");
    }
}

#[test]
fn a_comment_above_an_empty_list_leaves_the_last_line_whole() {
    let text = "# mine\nvias = []\n\n# plan route\n[[tracks]]\nnet = \"A\"\n# end plan route";
    assert!(spread(text).ends_with("\n# end plan route\n# mine\n"), "{}", spread(text));
}

const PLAN: &str =
    "# plan route\n[[tracks]]\nnet = \"A\"\n\n[[vias]]\nnet = \"A\"\n# end plan route\n";

fn add(doc: &mut File, key: &str, net: &str) {
    let mut entry = toml_edit::Table::new();
    entry["net"] = toml_edit::value(net);
    let list = doc.entry(key).or_insert(toml_edit::Item::ArrayOfTables(Default::default()));
    list.as_array_of_tables_mut().unwrap().push(entry);
}

fn nets(doc: &File, key: &str) -> Vec<String> {
    let list = doc.get(key).and_then(|l| l.as_array_of_tables());
    let net = |t: &toml_edit::Table| t["net"].as_str().unwrap().to_string();
    list.map(|l| l.iter().map(net).collect()).unwrap_or_default()
}

#[test]
fn an_entry_added_by_hand_stays_out_of_the_sections_of_the_engine() {
    let parts = "name = \"x\"\n\n[[footprints]]\nref = \"R1\"\n\n";
    let fills = "\n[[fills]]\nzone = 0\n";
    let second = "\n# plan planes\n[[stitching]]\nnet = \"P\"\n# end plan planes\n";
    let empty = "\n# plan topo\n\n# end plan topo\n";
    for text in [
        format!("{parts}{PLAN}"),
        format!("{parts}{PLAN}{fills}"),
        format!("name = \"x\"\n\n{PLAN}"),
        format!("{parts}{PLAN}{second}{fills}"),
        format!("{parts}{second}{empty}{PLAN}"),
        format!("{parts}{PLAN}{empty}"),
    ] {
        let mut text = text;
        assert_eq!(spread(&text), text);
        // Each entry goes in with the file read again, as by one command after another.
        for (key, net) in [("tracks", "B"), ("zones", "C"), ("vias", "D"), ("tracks", "E")] {
            let mut doc = open(&text).unwrap();
            add(&mut doc, key, net);
            let order = nets(&doc, "tracks");
            text = doc.to_string();
            assert_eq!(nets(&open(&text).unwrap(), "tracks"), order, "{text}");
        }
        let bare = strip_plan(&text, "route");
        assert_ne!(bare, text);
        for net in ["B", "C", "D", "E"] {
            assert!(bare.contains(&format!("net = \"{net}\"")), "{net}: {text}");
        }
        assert!(!bare.contains("net = \"A\""), "{text}");
        assert_eq!(text.matches("# plan ").count(), text.matches("# end plan ").count(), "{text}");
    }
}

#[test]
fn a_section_stays_closed_when_the_entries_around_it_go() {
    let text = format!("[[footprints]]\nref = \"R1\"\n\n{PLAN}\n[[tracks]]\nnet = \"B\"\n");
    let mut doc = open(&text).unwrap();
    doc["tracks"].as_array_of_tables_mut().unwrap().retain(|t| t["net"].as_str() != Some("B"));
    assert_eq!(doc.to_string(), format!("[[footprints]]\nref = \"R1\"\n\n{PLAN}"));

    let mut doc = open(&text).unwrap();
    doc["tracks"].as_array_of_tables_mut().unwrap().retain(|t| t["net"].as_str() == Some("B"));
    let bare = strip_plan(&doc.to_string(), "route");
    assert!(bare.contains("net = \"B\"") && !bare.contains("net = \"A\""), "{bare}");

    let mut doc = open(&text).unwrap();
    doc.remove("tracks");
    doc.remove("vias");
    add(&mut doc, "tracks", "C");
    let text = doc.to_string();
    assert!(strip_plan(&text, "route").contains("net = \"C\""), "{text}");
    assert!(text.contains("# plan route\n# end plan route\n"), "{text}");
}

#[test]
fn the_examples_are_written_as_they_were_read() {
    let mut dirs = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")];
    let mut files = 0;
    while let Some(dir) = dirs.pop() {
        for path in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            if path.is_dir() {
                dirs.push(path);
            } else if path.to_string_lossy().ends_with(".pcb.toml") {
                let text = std::fs::read_to_string(&path).unwrap();
                assert!(spread(&text) == text, "{} changed", path.display());
                files += 1;
            }
        }
    }
    assert!(files > 5);
}
