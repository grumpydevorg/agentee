use agentee_core::layout::Layout;
use agentee_core::project::{LayoutInputs, Project};
use agentee_core::route::RouteOptions;
use agentee_layout::start::{Reset, reset};
use std::path::Path;

fn stripped(example: &str, extra: &str) -> (LayoutInputs, Layout) {
    let (inputs, _, layout) = stripped_text(example, extra);
    (inputs, layout)
}

fn stripped_text(example: &str, extra: &str) -> (LayoutInputs, String, Layout) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(example);
    let p = Project::load(&dir).unwrap();
    let i = p.layouts.iter().position(|l| l.item.name == example).unwrap();
    let inputs = p.layout_inputs(i).unwrap();
    let text = std::fs::read_to_string(&p.layouts[i].path).unwrap() + extra;
    let text = reset(&text, &Reset { routing: true, ..Default::default() }).unwrap();
    let layout = inputs.resolve(&text).unwrap().item;
    (inputs, text, layout)
}

fn all() -> RouteOptions {
    RouteOptions { nets: vec!["*".into()], ..Default::default() }
}

#[test]
fn routes_every_lna_connection_within_the_rules() {
    let (inputs, layout) = stripped("lna", "");
    let r = agentee_layout::autoroute::route(&layout, &inputs.board, &all()).unwrap();
    assert_eq!(r.routed, r.connections, "{:?}", r.failed);
    assert!(r.failed.is_empty());
}

#[test]
fn the_rules_check_has_nothing_to_drop() {
    use agentee_layout::negotiate::{Base, Options, route_on};
    let mut dropped = Vec::new();
    // The jacks of preamp have slots for holes.
    for example in ["lna", "preamp", "hdi"] {
        let (inputs, layout) = stripped(example, "");
        for grid in [0.05, 0.1] {
            for layer in ["", "F.Cu"] {
                let layers = layer.split_whitespace().map(String::from).collect();
                let opts = Options { grid, layers, ..Default::default() };
                let base = Base::new(&layout, &inputs.board, &opts).unwrap();
                let drawn = route_on(&layout, &base, &opts, &Default::default()).drawn;
                let given_up = drawn.failed.len();
                let held = agentee_core::route::hold_to_rules(&layout, &inputs.board, drawn);
                for f in &held.failed[given_up..] {
                    dropped.push(format!("{example} {grid} {layer:?} {}: {}", f.net, f.reason));
                }
            }
        }
    }
    assert!(dropped.is_empty(), "{}", dropped.join("\n"));
}

#[test]
fn a_connection_counts_only_when_the_copper_makes_it() {
    use agentee_layout::negotiate::{Base, Options, route_on};
    for example in ["lna", "preamp", "hdi"] {
        let (inputs, text, layout) = stripped_text(example, "");
        let opts = Options::default();
        let base = Base::new(&layout, &inputs.board, &opts).unwrap();
        let whole = route_on(&layout, &base, &opts, &Default::default()).drawn;
        // With nothing taken away, and with every second to sixth track or via gone.
        for (gap, vias) in [(usize::MAX, false), (2, false), (3, false), (6, false), (1, true)] {
            let mut drawn = whole.clone();
            let mut k = 0;
            let mut keep = || {
                k += 1;
                k % gap != 0
            };
            if vias {
                drawn.vias.retain(|_| keep());
            } else {
                drawn.tracks.retain(|_| keep());
            }
            let r = base.measure(&layout, drawn);
            let after = format!("{text}\n{}", agentee_layout::routed_toml(&r));
            let after = inputs.resolve(&after).unwrap().item;
            let left: usize = base.nets.iter().map(|&n| after.nets[n].unrouted).sum();
            assert_eq!(r.connections - r.routed, left, "{example}, every {gap} gone, vias {vias}");
            assert_eq!(r.failed.is_empty(), left == 0, "{example}: {:?}", r.failed);
        }
    }
}

#[test]
fn a_connection_made_through_copper_that_was_there_counts() {
    use agentee_core::route::{Drawn, RoutedTrack};
    use agentee_layout::negotiate::{Base, Options};
    let (inputs, text, layout) = stripped_text("lna", "");
    // A line between two pads whose middle is on the board already, joined to neither.
    let &(a, b, net) = layout
        .ratsnest
        .iter()
        .max_by(|x, y| {
            let long = |r: &(_, _, usize)| agentee_core::geom::dist(r.0, r.1);
            long(x).total_cmp(&long(y))
        })
        .unwrap();
    let at = |t: f64| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    let track = |points: Vec<[f64; 2]>| RoutedTrack {
        net: layout.nets[net].name.clone(),
        layer: "F.Cu".into(),
        width: None,
        points,
    };
    let middle = Drawn { tracks: vec![track(vec![at(0.4), at(0.6)])], ..Default::default() };
    let with = format!("{text}\n{}", agentee_layout::routed_toml(&middle));
    let with = inputs.resolve(&with).unwrap().item;
    let base = Base::between(&with, &inputs.board, &Options::default(), net, (a, b)).unwrap();
    let ends = vec![track(vec![a, at(0.4)]), track(vec![at(0.6), b])];
    for (tracks, routed) in [(ends.clone(), 1), (ends[..1].to_vec(), 0)] {
        let r = base.measure(&with, Drawn { tracks, ..Default::default() });
        assert_eq!((r.connections, r.routed), (1, routed));
    }
}

#[test]
fn the_count_agrees_with_check_on_routed_boards() {
    use agentee_core::route::{Drawn, RoutedTrack, RoutedVia};
    use agentee_layout::negotiate::{Base, Options};
    for (example, name) in [("sdr", "sdr"), ("hackrf-pro", "praline"), ("ladder-vcf", "ladder-vcf")]
    {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(example);
        let p = Project::load(&dir).unwrap();
        let i = p.layouts.iter().position(|l| l.name == name).unwrap();
        let done = &p.layouts[i].item;
        let board = p.layout_inputs(i).unwrap().board;
        let mut bare = done.clone();
        bare.tracks.clear();
        bare.vias.clear();
        let opts = Options { nets: vec!["*".into()], ..Default::default() };
        let base = Base::new(&bare, &board, &opts).unwrap();
        let drawn = Drawn {
            tracks: done
                .tracks
                .iter()
                .map(|t| RoutedTrack {
                    net: done.nets[t.net].name.clone(),
                    layer: t.layer.clone(),
                    width: Some(t.width),
                    points: t.points.clone(),
                })
                .collect(),
            vias: done
                .vias
                .iter()
                .map(|v| RoutedVia {
                    net: done.nets[v.net].name.clone(),
                    at: v.at,
                    via: board.via_named(&v.name).unwrap().clone(),
                })
                .collect(),
            ..Default::default()
        };
        let r = base.measure(&bare, drawn);
        let left: usize = base.nets.iter().map(|&n| done.nets[n].unrouted).sum();
        assert_eq!(r.connections - r.routed, left, "{example}: {:?}", r.failed);
        assert!(r.connections > 50, "{example} has {} connections", r.connections);
    }
}

fn open(l: &Layout, net: usize) -> usize {
    l.ratsnest.iter().filter(|(_, _, n)| *n == net).count()
}

#[test]
fn one_connection_joins_its_two_pads_and_nothing_else() {
    use agentee_core::diag::Severity;
    for example in ["lna", "hdi"] {
        let (inputs, text, layout) = stripped_text(example, "");
        let faults = |text: &str| {
            let e = inputs.resolve(text).unwrap();
            let n = e.diags.iter().filter(|d| d.severity == Severity::Error).count();
            (e.item, n)
        };
        let before = faults(&text).1;
        assert!(!layout.ratsnest.is_empty());
        for &(a, b, net) in &layout.ratsnest {
            let name = &layout.nets[net].name;
            let r = agentee_layout::autoroute::join_pads(&layout, &inputs.board, net, (a, b));
            let r = r.unwrap();
            assert_eq!((r.connections, r.routed), (1, 1), "{example} {name}: {:?}", r.failed);
            assert!(r.tracks.iter().all(|t| &t.net == name));
            let (after, n) = faults(&format!("{text}\n{}", agentee_layout::routed_toml(&r)));
            assert_eq!(open(&layout, net) - open(&after, net), 1, "{example} {name}");
            assert!(n <= before, "{example} {name}: {n} errors, {before} before");
        }
    }
}

#[test]
fn two_points_that_are_not_an_open_connection_are_refused() {
    let (inputs, layout) = stripped("lna", "");
    let (a, b, net) = layout.ratsnest[0];
    let join = |ends| agentee_layout::autoroute::join_pads(&layout, &inputs.board, net, ends);
    assert!(join((a, a)).is_err());
    assert!(join((a, [b[0] + 0.3, b[1]])).is_err());
}

#[test]
fn a_glob_leaves_plane_nets_to_their_pour() {
    let (inputs, layout) = stripped("lna", "");
    let r = agentee_layout::autoroute::route(&layout, &inputs.board, &all()).unwrap();
    let planes = agentee_core::tie::plane_nets(&layout);
    assert!(!planes.is_empty());
    for n in planes {
        let name = &layout.nets[n].name;
        assert!(r.tracks.iter().all(|t| &t.net != name), "{name} was routed");
    }
}

#[test]
fn layers_hold_tracks_to_the_named_copper() {
    let (inputs, layout) = stripped("lna", "");
    let opts = RouteOptions { layers: vec!["F.Cu".into()], ..all() };
    let r = agentee_layout::autoroute::route(&layout, &inputs.board, &opts).unwrap();
    assert!(r.tracks.iter().any(|t| t.layer == "F.Cu"));
    for t in r.tracks.iter().filter(|t| t.layer != "F.Cu") {
        let len: f64 = t.points.windows(2).map(|w| agentee_core::geom::dist(w[0], w[1])).sum();
        let ends = [t.points[0], *t.points.last().unwrap()];
        let at_via = r.vias.iter().any(|v| {
            v.net == t.net && ends.iter().any(|e| agentee_core::geom::dist(*e, v.at) < 1e-6)
        });
        assert!(len < 2.0 && at_via, "{} runs {len:.2} mm on {}", t.net, t.layer);
    }
}

#[test]
fn a_connection_left_over_gets_another_go() {
    // One layer is too few for this board, but the first go leaves more open than has to be.
    use agentee_layout::{autoroute, negotiate};
    let (inputs, layout) = stripped("preamp", "");
    let opts = RouteOptions { layers: vec!["F.Cu".into()], grid: 0.1, ..all() };
    let r = autoroute::route(&layout, &inputs.board, &opts).unwrap();
    let once = negotiate::Options {
        nets: opts.nets.clone(),
        layers: opts.layers.clone(),
        grid: opts.grid,
        ..Default::default()
    };
    let base = negotiate::Base::new(&layout, &inputs.board, &once).unwrap();
    let drawn = negotiate::route_on(&layout, &base, &once, &Default::default()).drawn;
    let drawn = agentee_core::route::hold_to_rules(&layout, &inputs.board, drawn);
    let once = base.measure(&layout, drawn);
    assert!(r.routed > once.routed, "{} against {} in one go", r.routed, once.routed);
}

#[test]
fn an_unknown_layer_or_via_is_an_error() {
    let (inputs, layout) = stripped("lna", "");
    let bad = RouteOptions { layers: vec!["X.Cu".into()], ..all() };
    assert!(agentee_layout::autoroute::route(&layout, &inputs.board, &bad).is_err());
    let bad = RouteOptions { via: vec!["nope".into()], ..all() };
    assert!(agentee_layout::autoroute::route(&layout, &inputs.board, &bad).is_err());
}

#[test]
fn via_budgeted_lanes_keep_their_budget() {
    let extra = "\n[[interfaces]]\nname = \"rf\"\nnets = [\"RF_*\"]\nmax_vias = 0\n";
    let (inputs, layout) = stripped("lna", extra);
    let r = agentee_layout::autoroute::route(&layout, &inputs.board, &all()).unwrap();
    assert_eq!(r.routed, r.connections, "{:?}", r.failed);
    assert!(r.vias.iter().all(|v| !v.net.starts_with("RF_")));
}

#[test]
fn a_connection_longer_than_the_search_window_fails_at_once() {
    let (inputs, layout) = stripped("lna", "");
    let opts = RouteOptions { grid: 0.004, ..all() };
    let t = std::time::Instant::now();
    let r = agentee_layout::autoroute::route(&layout, &inputs.board, &opts).unwrap();
    let wide: Vec<_> = r.failed.iter().filter(|f| f.reason.contains("one search window")).collect();
    assert!(!wide.is_empty(), "{:?}", r.failed);
    let limit = if cfg!(debug_assertions) { 300 } else { 30 };
    assert!(t.elapsed().as_secs() < limit, "{:?}", t.elapsed());
}

#[test]
fn the_last_connection_on_one_layer_is_found_in_another_go() {
    // All of it fits on one layer, but the first go joins 25 of the 26.
    let (inputs, layout) = stripped("preamp", "");
    let opts = RouteOptions { layers: vec!["F.Cu".into()], grid: 0.1, bend_cost: 1.0, ..all() };
    let r = agentee_layout::autoroute::route(&layout, &inputs.board, &opts).unwrap();
    assert_eq!(r.routed, r.connections, "{:?}", r.failed);
}

/// Runs the engine on an example after `change` to the section of its route.
fn run_with(
    example: &str,
    from: &str,
    change: impl Fn(&str) -> String,
) -> Result<agentee_layout::RunReport, String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(example);
    let p = Project::load(&dir).unwrap();
    let inputs = p.layout_inputs(0).unwrap();
    let text = std::fs::read_to_string(&p.layouts[0].path).unwrap();
    let (a, b) = (text.find("# plan route\n").unwrap(), text.find("# end plan route\n").unwrap());
    let text = format!("{}{}{}", &text[..a], change(&text[a..b]), &text[b..]);
    let run = agentee_layout::Run {
        from: Some(from.into()),
        to: None,
        only: None,
        watch: None,
        stop: None,
    };
    agentee_layout::run_text(&inputs, &text, &run)
}

#[test]
fn finishing_stops_at_a_via_of_an_unknown_type() {
    let why = run_with("ladder-vcf", "finish", |s| s.replacen("\"std\"", "\"sdt\"", 1));
    let why = why.err().expect("the run stops");
    assert!(why.contains("the board has no via `sdt`; it has std"), "{why}");
}

#[test]
fn finishing_keeps_vias_of_the_route_that_name_no_type() {
    let spots = |text: &str| -> Vec<(usize, [f64; 2])> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/ladder-vcf");
        let l = Project::load(&dir).unwrap().layout_inputs(0).unwrap().resolve(text).unwrap().item;
        l.vias.iter().map(|v| (v.net, v.at)).collect()
    };
    let named = run_with("ladder-vcf", "finish", |s| s.to_string()).unwrap();
    let unnamed = run_with("ladder-vcf", "finish", |s| {
        // The first two vias of a net become one row, and none has a type.
        let mut doc = s.parse::<toml_edit::DocumentMut>().unwrap();
        let vias = doc["vias"].as_array_of_tables_mut().unwrap();
        let of = |t: &toml_edit::Table| t["net"].as_str().unwrap().to_string();
        let at = |t: &toml_edit::Table, k: usize| {
            let v = t["at"].as_array().unwrap().get(k).unwrap();
            v.as_float().or(v.as_integer().map(|i| i as f64)).unwrap()
        };
        let pairs = (0..vias.len()).flat_map(|i| (i + 1..vias.len()).map(move |j| (i, j)));
        let same = |&(i, j): &(usize, usize)| of(vias.get(i).unwrap()) == of(vias.get(j).unwrap());
        let (i, j) = pairs.into_iter().find(same).unwrap();
        let step = |k| at(vias.get(j).unwrap(), k) - at(vias.get(i).unwrap(), k);
        let pitch: toml_edit::Array = [step(0), step(1)].into_iter().collect();
        let row = vias.get_mut(i).unwrap();
        row["count"] = toml_edit::value(2);
        row["pitch"] = toml_edit::value(pitch);
        vias.remove(j);
        vias.iter_mut().for_each(|t| assert!(t.remove("via").is_some()));
        doc.to_string()
    })
    .unwrap();
    let (named, unnamed) = (spots(&named.text), spots(&unnamed.text));
    assert!(named.len() > 40);
    let near = |a: &(usize, [f64; 2]), b: &(usize, [f64; 2])| {
        a.0 == b.0 && agentee_core::geom::dist(a.1, b.1) < 1e-3
    };
    let moved: Vec<_> = named.iter().filter(|a| !unnamed.iter().any(|b| near(a, b))).collect();
    assert!(moved.is_empty() && named.len() == unnamed.len(), "{} moved: {moved:?}", moved.len());
}

#[test]
fn a_new_route_says_which_nets_are_gone() {
    let track =
        "\n[[tracks]]\nnet = \"GONE\"\nlayer = \"F.Cu\"\npoints = [[1.0, 1.0], [3.0, 1.0]]\n";
    let r = run_with("preamp", "global", |s| format!("{s}{track}")).unwrap();
    let notes: Vec<&String> = r.phases.iter().flat_map(|p| &p.notes).collect();
    assert!(notes.iter().any(|n| n.contains("old route of GONE is deleted")), "{notes:?}");
}
