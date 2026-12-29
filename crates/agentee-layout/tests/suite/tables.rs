use agentee_layout::tables::open;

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
