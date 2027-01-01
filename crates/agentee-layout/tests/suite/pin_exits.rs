use agentee_core::Project;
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
    let dir = std::env::temp_dir().join(format!("agentee-pin-exits-{name}-{}", std::process::id()));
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
