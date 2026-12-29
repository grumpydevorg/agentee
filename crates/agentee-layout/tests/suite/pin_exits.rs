use agentee_core::Project;
use agentee_core::route::RouteOptions;
use agentee_layout::autoroute::route;
use std::path::Path;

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
    let mut pcb = String::from("name = \"t\"\nboard = \"t\"\nschematic = \"t\"\n");
    for (r, fp, x) in [("U1", "Part", 10.0), ("R1", "R_0402_1005Metric", 25.0)] {
        sch += &format!(
            "\n[[parts]]\nref = \"{r}\"\nsymbol = \"R\"\nvalue = \"x\"\nfootprint = \"{fp}\"\nat = [{x}, 20.32]\n"
        );
        pcb += &format!(
            "\n[[footprints]]\nref = \"{r}\"\nat = [{x}, 10.0]\nlabel = {{ hide = true }}\n"
        );
    }
    for (net, class, pins) in nets {
        sch += &format!("\n[[nets]]\nname = \"{net}\"\nclass = \"{class}\"\npins = [{pins}]\n");
    }
    std::fs::write(dir.join("t.sch.toml"), sch).unwrap();
    std::fs::write(dir.join("t.pcb.toml"), pcb).unwrap();
    let p = Project::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    p
}

#[test]
fn a_track_across_the_only_way_out_of_a_small_pad_moves() {
    // Pad 1 lies between two others and a wall, with no room for a via. Its wide track can only
    // leave to the right as a neck, across the shortest way between the two pads 2.
    let pad = |number: &str, at: [f64; 2], size: [f64; 2]| {
        format!(
            "\n[[pads]]\nnumber = \"{number}\"\nkind = \"smd\"\nshape = \"rect\"\nat = {at:?}\n\
             size = {size:?}\nlayers = [\"F.Cu\", \"F.Mask\"]\n"
        )
    };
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
