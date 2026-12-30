use agentee_core::Severity;
use agentee_core::project::Project;
use agentee_core::route::RouteOptions;

const SYMBOL: &str = r#"name = "S1"
reference = "U"
[[pins]]
number = "1"
type = "passive"
at = [0.0, 0.0]
side = "left"
length = 1.27
unit = 1
"#;

const FOOTPRINT: &str = r#"name = "ONE"
mount = "smd"
[[pads]]
number = "1"
kind = "smd"
shape = "rect"
at = [0.0, 0.0]
size = [0.5, 0.5]
"#;

const BOARD: &str = r#"name = "t"
fab = "jlcpcb"
[outline]
size = [30, 20]
[stackup]
preset = "jlcpcb-2l-1.6mm"
[[vias]]
name = "std"
drill = "0.3mm"
diameter = "0.6mm"
[[netclasses]]
name = "Default"
track_width = "0.2mm"
clearance = "0.15mm"
via = "std"
voltage = "3.3V"
[[netclasses]]
name = "DIFF"
track_width = "0.2mm"
clearance = "0.15mm"
diff_gap = "0.2mm"
via = "std"
voltage = "3.3V"
layers = ["F.Cu"]
"#;

#[derive(Default)]
struct Also<'a> {
    parts: &'a [(&'a str, [f64; 2])],
    board: &'a str,
    sch: &'a str,
    pcb: &'a str,
}

fn routed(also: Also) -> agentee_core::layout::Layout {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("agentee-pairs-{}-{k}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("symbols")).unwrap();
    std::fs::create_dir_all(dir.join("footprints")).unwrap();
    std::fs::write(dir.join("symbols/S1.sym.toml"), SYMBOL).unwrap();
    std::fs::write(dir.join("footprints/ONE.fp.toml"), FOOTPRINT).unwrap();
    std::fs::write(dir.join("t.board.toml"), BOARD.to_string() + also.board).unwrap();
    let mut parts =
        vec![("U1", [4.0, 9.4]), ("U2", [4.0, 10.6]), ("U3", [26.0, 5.4]), ("U4", [26.0, 6.6])];
    parts.extend_from_slice(also.parts);
    let mut sch = String::from("name = \"t\"\nboard = \"t\"\n");
    let mut pcb = String::from("name = \"t\"\nboard = \"t\"\nschematic = \"t\"\n");
    for (i, (r, at)) in parts.iter().enumerate() {
        sch += &format!(
            "\n[[parts]]\nref = \"{r}\"\nsymbol = \"S1\"\nvalue = \"x\"\nfootprint = \"ONE\"\nat = [{}, 20.32]\n",
            10.16 * (i + 1) as f64
        );
        pcb += &format!("\n[[footprints]]\nref = \"{r}\"\nat = [{}, {}]\n", at[0], at[1]);
    }
    pcb += also.pcb;
    sch += "\n[[nets]]\nname = \"D_P\"\nclass = \"DIFF\"\npins = [\"U1.1\", \"U3.1\"]\n";
    sch += "\n[[nets]]\nname = \"D_N\"\nclass = \"DIFF\"\npins = [\"U2.1\", \"U4.1\"]\n";
    sch += also.sch;
    std::fs::write(dir.join("t.sch.toml"), sch).unwrap();
    std::fs::write(dir.join("t.pcb.toml"), &pcb).unwrap();
    let p = Project::load(&dir).unwrap();
    let i = p.layouts.iter().position(|l| l.item.name == "t").unwrap();
    let inputs = p.layout_inputs(i).unwrap();
    let layout = &p.layouts[i].item;
    let opts = RouteOptions { nets: vec!["*".into()], ..Default::default() };
    let r = agentee_layout::autoroute::route(layout, &inputs.board, &opts).unwrap();
    assert!(r.failed.is_empty(), "{:?}", r.failed);
    let text = pcb + "\n" + &agentee_layout::routed_toml(&layout.nets, &r);
    let e = inputs.resolve(&text).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let errors: Vec<String> =
        e.diags.iter().filter(|d| d.severity == Severity::Error).map(|d| d.to_string()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    e.item
}

#[test]
fn a_pair_runs_coupled_at_its_gap() {
    let l = routed(Also::default());
    let pair = &l.pairs[0];
    let longest = l.nets[pair.p].length_mm.max(l.nets[pair.n].length_mm);
    assert!(pair.coupled_mm >= 0.8 * longest, "{} of {longest} mm coupled", pair.coupled_mm);
    assert!(pair.skew_mm.abs() < 0.5, "skew {}", pair.skew_mm);
}

#[test]
fn a_pair_goes_around_an_obstacle_together() {
    let l = routed(Also { parts: &[("U5", [15.0, 7.4])], ..Default::default() });
    let pair = &l.pairs[0];
    let longest = l.nets[pair.p].length_mm.max(l.nets[pair.n].length_mm);
    assert!(pair.coupled_mm >= 0.6 * longest, "{} of {longest} mm coupled", pair.coupled_mm);
}

#[test]
fn a_pair_goes_around_a_keepout_together() {
    for (lo, hi) in [(3.0, 9.0), (6.0, 12.0), (7.5, 8.5), (7.0, 17.0)] {
        let area = format!(
            "\n[[keepouts]]\npoints = [[13, {lo}], [17, {lo}], [17, {hi}], [13, {hi}]]\nlayers = [\"F.Cu\"]\n"
        );
        let l = routed(Also { pcb: &area, ..Default::default() });
        let pair = &l.pairs[0];
        let longest = l.nets[pair.p].length_mm.max(l.nets[pair.n].length_mm);
        let coupled = pair.coupled_mm;
        assert!(coupled >= 0.6 * longest, "{lo} to {hi}: {coupled} of {longest} mm coupled");
    }
}

#[test]
fn a_pair_stays_coupled_through_a_keepout_that_lists_it() {
    let area = "\n[[keepouts]]\npoints = [[13, 0], [17, 0], [17, 20], [13, 20]]\nlayers = [\"F.Cu\"]\nnets = [\"D_P\", \"D_N\"]\n";
    let l = routed(Also { pcb: area, ..Default::default() });
    let pair = &l.pairs[0];
    let longest = l.nets[pair.p].length_mm.max(l.nets[pair.n].length_mm);
    assert!(pair.coupled_mm >= 0.8 * longest, "{} of {longest} mm coupled", pair.coupled_mm);
}

#[test]
fn a_pair_goes_around_an_isolation_gap_together() {
    let l = routed(Also {
        parts: &[("U5", [15.0, 5.5]), ("U6", [15.0, 1.5])],
        board: r#"
[[domains]]
name = "primary"
nets = ["P_HOT"]
[[domains]]
name = "secondary"
nets = ["D_*"]
[[barriers]]
between = ["primary", "secondary"]
clearance = "3mm"
creepage = "4mm"
"#,
        sch: "\n[[nets]]\nname = \"P_HOT\"\npins = [\"U5.1\", \"U6.1\"]\n",
        pcb: "",
    });
    let pair = &l.pairs[0];
    let longest = l.nets[pair.p].length_mm.max(l.nets[pair.n].length_mm);
    assert!(pair.coupled_mm >= 0.6 * longest, "{} of {longest} mm coupled", pair.coupled_mm);
}
