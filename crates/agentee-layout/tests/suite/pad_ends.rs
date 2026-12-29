use agentee_core::Project;
use agentee_core::geom::{P, dist, point_in_polygon};
use agentee_core::route::RouteOptions;
use agentee_layout::autoroute::route;
use std::path::Path;

const PCB: &str = r#"name = "t"
board = "t"
schematic = "t"

[[footprints]]
ref = "U1"
at = [10.0, 10.0]
label = { hide = true }

[[footprints]]
ref = "R1"
at = [25.0, 10.0]
label = { hide = true }
"#;

/// A part with the given pads at [10, 10] and a resistor 15 mm to its right.
fn beside_a_resistor(name: &str, pads: &str, nets: &[(&str, &str, &str)]) -> Project {
    let dir = std::env::temp_dir().join(format!("agentee-pad-ends-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("symbols")).unwrap();
    std::fs::create_dir_all(dir.join("footprints")).unwrap();
    let lna = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/lna");
    for f in ["symbols/R.sym.toml", "footprints/R_0402_1005Metric.fp.toml"] {
        std::fs::copy(lna.join(f), dir.join(f)).unwrap();
    }
    let part = format!("name = \"Part\"\nmount = \"smd\"\n{pads}");
    std::fs::write(dir.join("footprints/Part.fp.toml"), part).unwrap();
    std::fs::write(
        dir.join("t.board.toml"),
        "name = \"t\"\nfab = \"jlcpcb\"\n[outline]\nsize = [30, 20]\n[stackup]\n\
         preset = \"jlcpcb-2l-1.6mm\"\n[[vias]]\nname = \"std\"\ndrill = \"0.6mm\"\n\
         diameter = \"1.2mm\"\n[[netclasses]]\nname = \"Default\"\ntrack_width = \"0.25mm\"\n\
         clearance = \"0.15mm\"\nvia = \"std\"\n[[netclasses]]\nname = \"Wide\"\n\
         track_width = \"0.5mm\"\nclearance = \"0.15mm\"\nvia = \"std\"\nneckdown = \"0.8mm\"\n",
    )
    .unwrap();
    let mut sch = String::from("name = \"t\"\nboard = \"t\"\n");
    for (r, fp, x) in [("U1", "Part", 10.0), ("R1", "R_0402_1005Metric", 25.0)] {
        sch += &format!(
            "\n[[parts]]\nref = \"{r}\"\nsymbol = \"R\"\nvalue = \"x\"\nfootprint = \"{fp}\"\nat = [{x}, 20.32]\n"
        );
    }
    for (net, class, pins) in nets {
        sch += &format!("\n[[nets]]\nname = \"{net}\"\nclass = \"{class}\"\npins = [{pins}]\n");
    }
    std::fs::write(dir.join("t.sch.toml"), sch).unwrap();
    std::fs::write(dir.join("t.pcb.toml"), PCB).unwrap();
    let p = Project::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    p
}

fn pad(number: &str, at: [f64; 2], size: [f64; 2]) -> String {
    format!(
        "\n[[pads]]\nnumber = \"{number}\"\nkind = \"smd\"\nshape = \"rect\"\nat = {at:?}\n\
         size = {size:?}\nlayers = [\"F.Cu\", \"F.Mask\"]\n"
    )
}

#[test]
fn finishing_works_the_same_beside_tracks_of_a_net_that_is_gone() {
    // A wide track between small pads, which the finish narrows at both ends.
    let p = beside_a_resistor(
        "gone",
        &pad("1", [0.0, 0.0], [0.5; 2]),
        &[("N", "Wide", "\"U1.1\", \"R1.1\"")],
    );
    let inputs = p.layout_inputs(0).unwrap();
    let track = |net: &str, y: f64| {
        format!(
            "[[tracks]]\nnet = \"{net}\"\nlayer = \"F.Cu\"\nwidth = 1.2\n\
             points = [[10, {y}], [24.49, {y}]]\n\n"
        )
    };
    let via = "[[vias]]\nnet = \"GONE\"\nat = [5, 5]\ncount = 2\npitch = [2, 0]\n\n";
    let finished = |before: &str, after: &str| {
        let n = track("N", 10.0);
        let text = format!("{PCB}\n# plan route\n{before}{n}{after}# end plan route\n");
        let run = agentee_layout::Run {
            from: Some("finish".into()),
            to: None,
            only: None,
            watch: None,
            stop: None,
        };
        let r = agentee_layout::run_text(&inputs, &text, &run).unwrap();
        let notes: Vec<String> = r.phases.into_iter().flat_map(|p| p.notes).collect();
        let file: agentee_core::layout::LayoutFile = toml::from_str(&r.text).unwrap();
        (file, notes)
    };
    let (alone, steps) = finished("", "");
    assert!(steps.iter().any(|n| n.starts_with("neck: ")), "{steps:?}");
    let old = track("GONE", 3.0);
    for (before, after) in [("", &*format!("{old}{via}")), (old.as_str(), via)] {
        let (mut file, mut notes) = finished(before, after);
        assert!(notes.remove(0).contains("GONE kept as they are"));
        assert_eq!(notes, steps, "every step does the same");
        let gone: Vec<_> = file.tracks.extract_if(.., |t| t.net == "GONE").collect();
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].points.len(), 2);
        let vias: Vec<_> = file.vias.extract_if(.., |v| v.net == "GONE").collect();
        assert_eq!(vias.len(), 1);
        let same = |a: &agentee_core::layout::LayoutFile| {
            (serde_json::to_value(&a.tracks).unwrap(), serde_json::to_value(&a.vias).unwrap())
        };
        assert_eq!(same(&file), same(&alone));
        assert_eq!((&vias[0].via, vias[0].count, vias[0].pitch.is_some()), (&None, Some(2), true));
    }
}

#[test]
fn a_connection_from_one_of_two_pads_on_a_spot_counts() {
    // A pad on each side of the board at the same spot, on one net and not joined to each other.
    let front = pad("1", [0.0, 0.0], [1.0; 2]);
    let back = pad("2", [0.0, 0.0], [1.0; 2]).replace("F.", "B.");
    let nets = [("N", "Default", "\"U1.1\", \"U1.2\", \"R1.1\"")];
    let p = beside_a_resistor("both-sides", &(front + &back), &nets);
    let (l, board) = (&p.layouts[0].item, &p.boards[0].item);
    let &(a, b, net) = l.ratsnest.iter().find(|r| dist(r.0, r.1) > 1.0).unwrap();
    let r = agentee_layout::autoroute::join_pads(l, board, net, (a, b)).unwrap();
    assert_eq!((r.connections, r.routed), (1, 1), "{:?}", r.failed);
}

#[test]
fn two_small_pads_close_together_are_joined_by_copper() {
    // The track is wider than the pads, so it leaves them as a neck. On the finest grid the ways
    // out end in cells of the pads themselves, on the coarser ones both can end in the same cell.
    for (grid, size, class) in [(0.05, 0.2, "Default"), (0.1, 0.15, "Wide"), (0.2, 0.25, "Wide")] {
        for layer in ["F.Cu", "B.Cu"] {
            for at in [[0.3, 0.0], [0.3, 0.3], [0.5, 0.2], [0.0, 0.9]] {
                let pads = pad("1", [0.0, 0.0], [size; 2]) + &pad("2", at, [size; 2]);
                let p = beside_a_resistor("close", &pads, &[("N", class, "\"U1.1\", \"U1.2\"")]);
                let opts = RouteOptions {
                    nets: vec!["N".into()],
                    layers: vec![layer.into()],
                    grid,
                    ..Default::default()
                };
                let r = route(&p.layouts[0].item, &p.boards[0].item, &opts).unwrap();
                let case = format!("pads {size} mm, {at:?} apart, {layer}, grid {grid}");
                assert_eq!((r.connections, r.routed), (1, 1), "{case}: {:?}", r.failed);
                let text = format!("{PCB}\n{}", agentee_layout::routed_toml(&r));
                let after = p.layout_inputs(0).unwrap().resolve(&text).unwrap().item;
                assert!(after.ratsnest.is_empty(), "{case}: counted as joined, {:?}", r.tracks);
            }
        }
    }
}

#[test]
fn a_track_across_the_only_way_out_of_a_small_pad_moves() {
    // Pad 1 lies between two others and a wall, with no room for a via. Its wide track can only
    // leave to the right as a neck, across the shortest way between the two pads 2.
    let pads = [
        pad("1", [0.0, 0.0], [0.6, 0.25]),
        pad("3", [0.0, -0.5], [0.6, 0.25]),
        pad("4", [0.0, 0.5], [0.6, 0.25]),
        pad("5", [-1.0, 0.0], [0.6, 2.0]),
        pad("2", [0.7, -2.0], [0.4, 0.4]),
        pad("2", [0.7, 2.0], [0.4, 0.4]),
    ]
    .concat();
    let nets = [("N", "Wide", "\"U1.1\", \"R1.1\""), ("ACROSS", "Default", "\"U1.2\"")];
    let p = beside_a_resistor("only-exit", &pads, &nets);
    let opts =
        RouteOptions { nets: vec!["*".into()], layers: vec!["F.Cu".into()], ..Default::default() };
    let r = route(&p.layouts[0].item, &p.boards[0].item, &opts).unwrap();
    assert_eq!((r.connections, r.routed), (2, 2), "{:?}", r.failed);
}

const N: &[(&str, &str, &str)] = &[("N", "Default", "\"U1.1\", \"R1.1\"")];

fn ends(p: &Project) -> Vec<P> {
    let (layout, board) = (&p.layouts[0].item, &p.boards[0].item);
    let opts =
        RouteOptions { nets: vec!["N".into()], layers: vec!["F.Cu".into()], ..Default::default() };
    let r = route(layout, board, &opts).unwrap();
    assert_eq!((r.connections, r.routed), (1, 1), "{:?}", r.failed);
    r.tracks.iter().flat_map(|t| [t.points[0], *t.points.last().unwrap()]).collect()
}

#[test]
fn a_track_ends_on_the_centre_of_a_large_pad() {
    let square = r#"
[[pads]]
number = "1"
kind = "smd"
shape = "rect"
at = [0.0, 0.0]
size = [3.0, 3.0]
layers = ["F.Cu", "F.Mask"]
"#;
    let ends = ends(&beside_a_resistor("square", square, N));
    assert!(ends.iter().any(|e| dist(*e, [10.0, 10.0]) < 1e-6), "{ends:?}");
}

#[test]
fn a_track_that_enters_on_the_very_edge_reaches_the_centre() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/lna");
    let p = Project::load(&dir).unwrap();
    let mut layout = p.layouts[0].item.clone();
    layout.tracks.clear();
    layout.vias.clear();
    let opts = RouteOptions { nets: vec!["*".into()], ..Default::default() };
    let r = route(&layout, &p.boards[0].item, &opts).unwrap();
    for (part, number) in [("D2", "1"), ("D4", "2")] {
        let part = layout.parts.iter().find(|q| q.reference == part).unwrap();
        let pad = part.pads.iter().find(|q| q.number == number).unwrap();
        let centre = agentee_core::testpoint::pad_center(pad);
        let ends = r.tracks.iter().flat_map(|t| [t.points[0], *t.points.last().unwrap()]);
        let nearest = ends.map(|e| dist(e, centre)).fold(f64::MAX, f64::min);
        assert!(nearest < 1e-6, "{}.{number}: {nearest:.3} mm off", part.reference);
    }
}

#[test]
fn a_track_stays_on_the_copper_of_a_u_shaped_pad() {
    let u = r#"
[[pads]]
number = "1"
kind = "smd"
shape = "custom"
at = [0.0, 0.0]
size = [0.0, 0.0]
layers = ["F.Cu", "F.Mask"]
points = [[-3, -3], [3, -3], [3, 3], [1.5, 3], [1.5, -1.5], [-1.5, -1.5], [-1.5, 3], [-3, 3]]
"#;
    let p = beside_a_resistor("u", u, N);
    let pads: Vec<&Vec<P>> =
        p.layouts[0].item.parts.iter().flat_map(|q| &q.pads).flat_map(|q| &q.outlines).collect();
    for end in ends(&p) {
        assert!(pads.iter().any(|o| point_in_polygon(end, o)), "{end:?} is on no pad");
    }
}
