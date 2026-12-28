use agentee_core::schematic::Schematic;
use agentee_core::{Project, Severity};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const BOARD: &str = "name = \"b\"\nfab = \"jlcpcb\"\n[outline]\nsize = [30, 20]\n\
[stackup]\npreset = \"jlcpcb-2l-1.6mm\"\n\
[[netclasses]]\nname = \"Default\"\ntrack_width = \"0.2mm\"\nclearance = \"0.15mm\"\n\
[[netclasses]]\nname = \"Signal\"\ntrack_width = \"0.2mm\"\nclearance = \"0.15mm\"\n\
[[netclasses]]\nname = \"Power\"\ntrack_width = \"0.5mm\"\nclearance = \"0.15mm\"\n";

/// A divider of two resistors: `mid` stays inside, the rest are ports.
const DIVIDER: &str = "name = \"divider\"\nboard = \"b\"\nports = [\"high\", \"out\", \"low\"]\n\
[[parts]]\nref = \"RA\"\nsymbol = \"R\"\nvalue = \"1k\"\nat = [10.16, 10.16]\n\
[[parts]]\nref = \"RB\"\nsymbol = \"R\"\nvalue = \"2k\"\nat = [30.48, 10.16]\n\
[[parts]]\nref = \"RC\"\nsymbol = \"R\"\nvalue = \"3k\"\nat = [50.8, 10.16]\n\
[[nets]]\nname = \"high\"\nclass = \"Signal\"\npins = [\"RA.1\"]\n\
[[nets]]\nname = \"mid\"\nclass = \"Signal\"\npins = [\"RA.2\", \"RB.1\"]\n\
[[nets]]\nname = \"out\"\nclass = \"Signal\"\npins = [\"RB.2\", \"RC.1\"]\n\
[[nets]]\nname = \"low\"\npins = [\"RC.2\"]\n";

const SUPPLY: &str = "[[parts]]\nref = \"R9\"\nsymbol = \"R\"\nvalue = \"9k\"\nat = [10.16, 10.16]\n\
[[nets]]\nname = \"VCC\"\nclass = \"Power\"\npins = [\"R9.1\"]\n\
[[nets]]\nname = \"GND\"\nclass = \"Power\"\npins = [\"R9.2\"]\n";

fn uses(name: &str, out: &str, first: u32) -> String {
    format!(
        "[[blocks]]\nname = \"{name}\"\nuse = \"divider\"\n\
         nets = {{ high = \"VCC\", low = \"GND\", out = \"{out}\" }}\n\
         refs = {{ RA = \"R{}\", RB = \"R{}\", RC = \"R{}\" }}\n",
        first,
        first + 1,
        first + 2
    )
}

fn load(tag: &str, files: &[(&str, &str)]) -> Project {
    let d: PathBuf =
        std::env::temp_dir().join(format!("agentee-blocks-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let lna = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/lna");
    for f in ["symbols/R.sym.toml", "footprints/R_0402_1005Metric.fp.toml"] {
        std::fs::copy(lna.join(f), d.join(Path::new(f).file_name().unwrap())).unwrap();
    }
    std::fs::write(d.join("b.board.toml"), BOARD).unwrap();
    for (name, text) in files {
        std::fs::write(d.join(format!("{name}.sch.toml")), text).unwrap();
    }
    let p = Project::load(&d).unwrap();
    let _ = std::fs::remove_dir_all(&d);
    p
}

fn sch<'a>(p: &'a Project, name: &str) -> &'a Schematic {
    &p.schematics.iter().find(|s| s.name == name).unwrap().item
}

fn errors(p: &Project, name: &str) -> Vec<String> {
    let e = p.schematics.iter().find(|s| s.name == name).unwrap();
    let bad = e.diags.iter().filter(|d| d.severity == Severity::Error);
    bad.map(|d| format!("{}: {}", d.at, d.message)).collect()
}

/// Net name, class and pins, and reference and value: all a layout takes from a schematic.
fn netlist(s: &Schematic) -> (BTreeSet<String>, BTreeSet<String>) {
    let nets = s.nets.iter().map(|n| {
        let pins: BTreeSet<String> = n.pins.iter().map(|r| s.pin_label(*r)).collect();
        format!("{} {} {pins:?}", n.name, n.class)
    });
    (nets.collect(), s.parts.iter().map(|p| format!("{} {}", p.reference, p.value)).collect())
}

fn top(body: &str) -> String {
    format!("name = \"top\"\nboard = \"b\"\n{SUPPLY}{body}")
}

fn refused(tag: &str, body: &str, why: &str) {
    let p = load(tag, &[("divider", DIVIDER), ("top", &top(body))]);
    let e = errors(&p, "top");
    assert!(e.iter().any(|m| m.contains(why)), "{tag}: no `{why}` in {e:?}");
}

#[test]
fn a_block_used_twice_is_the_circuit_written_out() {
    let twice = top(&(uses("a", "OUT_A", 1) + &uses("b", "OUT_B", 4)));
    let mut flat = String::from("name = \"flat\"\nboard = \"b\"\n");
    for (i, value) in ["1k", "2k", "3k", "1k", "2k", "3k"].iter().enumerate() {
        flat += &format!(
            "[[parts]]\nref = \"R{}\"\nsymbol = \"R\"\nvalue = \"{value}\"\nat = [{}, 50.8]\n",
            i + 1,
            10.16 + 20.32 * i as f64
        );
    }
    flat += "[[parts]]\nref = \"R9\"\nsymbol = \"R\"\nvalue = \"9k\"\nat = [10.16, 10.16]\n";
    for (name, class, pins) in [
        ("VCC", "Power", "\"R9.1\", \"R1.1\", \"R4.1\""),
        ("GND", "Power", "\"R9.2\", \"R3.2\", \"R6.2\""),
        ("a.mid", "Signal", "\"R1.2\", \"R2.1\""),
        ("b.mid", "Signal", "\"R4.2\", \"R5.1\""),
        ("OUT_A", "Signal", "\"R2.2\", \"R3.1\""),
        ("OUT_B", "Signal", "\"R5.2\", \"R6.1\""),
    ] {
        flat += &format!("[[nets]]\nname = \"{name}\"\nclass = \"{class}\"\npins = [{pins}]\n");
    }
    let p = load("twice", &[("divider", DIVIDER), ("top", &twice), ("flat", &flat)]);
    assert_eq!(errors(&p, "top"), Vec::<String>::new());
    assert_eq!(errors(&p, "divider"), Vec::<String>::new());
    assert_eq!(netlist(sch(&p, "top")), netlist(sch(&p, "flat")));
    assert_eq!(sch(&p, "divider").parent.as_deref(), Some("top"));
}

#[test]
fn a_use_names_every_port_and_part_and_no_others() {
    let one = |nets: &str, refs: &str| {
        format!(
            "[[blocks]]\nname = \"a\"\nuse = \"divider\"\nnets = {{ {nets} }}\nrefs = {{ {refs} }}\n"
        )
    };
    let nets = "high = \"VCC\", low = \"GND\", out = \"OUT\"";
    let refs = "RA = \"R1\", RB = \"R2\", RC = \"R3\"";
    refused("port", &one("high = \"VCC\", low = \"GND\"", refs), "port `out` of `divider`");
    refused("no-port", &one(&format!("{nets}, mid = \"X\""), refs), "has no port `mid`");
    refused("part", &one(nets, "RA = \"R1\", RB = \"R2\""), "part `RC` has no reference");
    refused("no-part", &one(nets, &format!("{refs}, RZ = \"R7\"")), "has no part `RZ`");
    refused("same", &one(nets, "RA = \"R1\", RB = \"R1\", RC = \"R3\""), "both named R1");
    refused("taken", &one(nets, "RA = \"R9\", RB = \"R2\", RC = \"R3\""), "reference R9 unit 1");
}

#[test]
fn a_use_changes_its_own_part_and_no_other() {
    let change = "change = { RB = { value = \"5k\", dnp = true, fields = { LCSC = \"C1\" } } }\n";
    let twice = top(&(uses("a", "OUT_A", 1) + change + &uses("b", "OUT_B", 4)));
    let p = load("change", &[("divider", DIVIDER), ("top", &twice)]);
    assert_eq!(errors(&p, "top"), Vec::<String>::new());
    let part = |r: &str| sch(&p, "top").parts.iter().find(|p| p.reference == r).unwrap();
    assert_eq!((part("R2").value.as_str(), part("R2").dnp), ("5k", true));
    assert_eq!(part("R2").fields["LCSC"], "C1");
    assert_eq!((part("R1").value.as_str(), part("R3").value.as_str()), ("1k", "3k"));
    assert_eq!((part("R5").value.as_str(), part("R5").dnp), ("2k", false));
    assert!(part("R5").fields.is_empty());
}

#[test]
fn a_use_changes_a_part_of_a_block_inside_its_block() {
    let pair = format!(
        "name = \"pair\"\nboard = \"b\"\nports = [\"VCC\", \"GND\", \"OUT\"]\n{SUPPLY}\
         [[nets]]\nname = \"OUT\"\npins = []\n{}",
        uses("in", "OUT", 1)
    );
    let one = "[[blocks]]\nname = \"p\"\nuse = \"pair\"\n\
               nets = { VCC = \"VCC\", GND = \"GND\", OUT = \"OUT\" }\n\
               refs = { R9 = \"R10\", R1 = \"R11\", R2 = \"R12\", R3 = \"R13\" }\n\
               change = { R2 = { value = \"5k\" } }\n";
    let p = load("change-deep", &[("divider", DIVIDER), ("pair", &pair), ("top", &top(one))]);
    let value = |r: &str| &sch(&p, "top").parts.iter().find(|p| p.reference == r).unwrap().value;
    assert_eq!((value("R11").as_str(), value("R12").as_str()), ("1k", "5k"));
}

#[test]
fn a_change_to_a_part_the_block_has_not_is_an_error() {
    let body = uses("a", "OUT", 1) + "change = { RZ = { value = \"5k\" } }\n";
    refused("change-no-part", &body, "has no part `RZ`");
}

#[test]
fn a_block_is_joined_through_its_ports_only() {
    let a = uses("a", "OUT", 1);
    let net = |name: &str, pin: &str| {
        format!("[[nets]]\nname = \"{name}\"\nclass = \"Signal\"\npins = [\"{pin}\"]\n")
    };
    refused("pin", &format!("{a}{}", net("TAP", "R1.2")), "R1.2 is inside block a");
    let twice = format!("{a}{}", uses("a", "OUT2", 4));
    refused("name", &twice, "another block here has the same name");
}

/// Pins of the net that has `pin`.
fn joined(p: &Project, pin: &str) -> BTreeSet<String> {
    let s = sch(p, "top");
    let nets = s.nets.iter().map(|n| n.pins.iter().map(|r| s.pin_label(*r)).collect());
    nets.into_iter().find(|n: &BTreeSet<String>| n.contains(pin)).unwrap()
}

#[test]
fn nothing_written_outside_joins_a_net_inside_a_block() {
    let inner = BTreeSet::from(["R1.2".to_string(), "R2.1".to_string()]);
    let taken = "[[nets]]\nname = \"a.mid\"\nclass = \"Signal\"\npins = [\"R9.1\"]\n";
    let own = SUPPLY.replace("pins = [\"R9.1\"]", "pins = []");
    for (tag, body) in [
        ("by-net", format!("{own}{}{taken}", uses("a", "OUT", 1))),
        ("by-port", format!("{SUPPLY}{}{}", uses("a", "OUT", 1), uses("b", "a.mid", 4))),
        ("by-itself", format!("{SUPPLY}{}", uses("a", "a.mid", 1))),
    ] {
        let whole = format!("name = \"top\"\nboard = \"b\"\n{body}");
        let p = load(tag, &[("divider", DIVIDER), ("top", &whole)]);
        assert_eq!(joined(&p, "R1.2"), inner, "{tag}");
        let e = errors(&p, "top");
        assert!(e.iter().any(|m| m.contains("block a has a net of this name")), "{tag}: {e:?}");
    }
}

#[test]
fn a_block_cannot_pass_on_a_net_inside_another() {
    let leak = format!(
        "name = \"leak\"\nboard = \"b\"\nports = [\"VCC\", \"GND\", \"OUT\", \"in.mid\"]\n{}",
        uses("in", "OUT", 1)
    );
    let one = "[[blocks]]\nname = \"p\"\nuse = \"leak\"\n\
        nets = { VCC = \"VCC\", GND = \"GND\", OUT = \"OUT\", \"in.mid\" = \"VCC\" }\n\
        refs = { R1 = \"R1\", R2 = \"R2\", R3 = \"R3\" }\n";
    let p = load("leak", &[("divider", DIVIDER), ("leak", &leak), ("top", &top(one))]);
    assert_eq!(joined(&p, "R1.2"), BTreeSet::from(["R1.2".to_string(), "R2.1".to_string()]));
    let e = errors(&p, "leak");
    assert!(e.iter().any(|m| m.contains("no net is named `in.mid`")), "{e:?}");
}

#[test]
fn a_port_leaves_its_class_to_the_design_on_whatever_sheet() {
    // The divider has Signal for `high` and nothing for `low`; the design has Power for both.
    let whole = format!("name = \"top\"\nboard = \"b\"\nsheets = [\"s1\"]\n{SUPPLY}");
    let s1 = format!("name = \"s1\"\nboard = \"b\"\n{}", uses("a", "OUT", 1));
    let p = load("class", &[("divider", DIVIDER), ("s1", &s1), ("top", &whole)]);
    assert_eq!(errors(&p, "top"), Vec::<String>::new());
    let class = |net: &str| &sch(&p, "top").nets.iter().find(|n| n.name == net).unwrap().class;
    assert_eq!([class("VCC"), class("GND"), class("OUT")], ["Power", "Power", "Signal"]);
}

#[test]
fn blocks_that_disagree_on_a_class_need_the_design_to_say() {
    let other = DIVIDER.replace("\"divider\"", "\"other\"").replace("Signal", "Power");
    let b = uses("b", "OUT", 4).replace("\"divider\"", "\"other\"");
    let load = |tag: &str, more: &str| {
        let whole = top(&format!("{more}{}{b}", uses("a", "OUT", 1)));
        load(tag, &[("divider", DIVIDER), ("other", &other), ("top", &whole)])
    };
    let e = errors(&load("disagree", ""), "top");
    assert!(e.iter().any(|m| m.contains("blocks have it as Power, Signal")), "{e:?}");
    let said = "[[nets]]\nname = \"OUT\"\nclass = \"Signal\"\npins = []\n";
    assert_eq!(errors(&load("said", said), "top"), Vec::<String>::new());
}

fn warnings(p: &Project, name: &str) -> Vec<String> {
    let e = p.schematics.iter().find(|s| s.name == name).unwrap();
    let odd = e.diags.iter().filter(|d| d.severity == Severity::Warning);
    odd.map(|d| format!("{}: {}", d.at, d.message)).collect()
}

#[test]
fn a_supply_a_block_keeps_to_itself_is_reported_once() {
    let private = DIVIDER
        .replace("\"out\", \"low\"]", "\"out\"]")
        .replace("name = \"low\"", "name = \"GND\"\nstyle = \"power\"");
    let use_it = |name: &str, out: &str, n: u32| uses(name, out, n).replace("low = \"GND\", ", "");
    let (a, b) = (use_it("a", "O1", 1), use_it("b", "O2", 4));
    let s1 = format!("name = \"s1\"\nboard = \"b\"\n{SUPPLY}{a}{b}");
    let above = "name = \"top\"\nboard = \"b\"\nsheets = [\"s1\"]\n";
    let p = load("ground", &[("divider", &private), ("s1", &s1), ("top", above)]);
    let apart = |name: &str| -> Vec<String> {
        let w = warnings(&p, name).into_iter();
        w.filter(|m| m.contains("does not join") || m.contains("not a port")).collect()
    };
    assert_eq!(apart("s1").len(), 1, "{:?}", apart("s1"));
    assert!(apart("s1")[0].contains("block divider keeps a GND of its own"), "{:?}", apart("s1"));
    assert!(apart("divider")[0].contains("net GND: a power symbol that is not a port"));
    assert_eq!(apart("top"), Vec::<String>::new(), "the sheet has reported it");
}

#[test]
fn a_rail_a_block_keeps_to_itself_counts_as_a_supply_and_other_nets_do_not() {
    let taken = "[[nets]]\nname = \"mid\"\nclass = \"Signal\"\npins = []\n";
    let whole = top(&format!("{taken}{}", uses("a", "OUT", 1)));
    let supplies = |tag: &str, divider: &str| {
        let p = load(tag, &[("divider", divider), ("top", &whole)]);
        warnings(&p, "top").iter().filter(|m| m.contains("does not join")).count()
    };
    assert_eq!(supplies("local", DIVIDER), 0);
    assert_eq!(supplies("rail", &format!("{DIVIDER}[rails]\nmid = 1.8\n")), 1);
}

const BUFFER: &str = "name = \"BUF\"\nreference = \"U\"\n\
[[pins]]\nnumber = \"1\"\nname = \"A\"\ntype = \"input\"\nat = [-5.08, 0]\nside = \"left\"\n\
[[pins]]\nnumber = \"2\"\nname = \"Y\"\ntype = \"output\"\nat = [5.08, 0]\nside = \"right\"\n";

/// Schematics of buffers, and layouts as (name, schematic).
fn buffers(tag: &str, files: &[(&str, &str)], layouts: &[(&str, &str)]) -> Project {
    let d = std::env::temp_dir().join(format!("agentee-blocks-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("BUF.sym.toml"), BUFFER).unwrap();
    std::fs::write(d.join("b.board.toml"), BOARD).unwrap();
    for (name, text) in files {
        let text = format!("name = \"{name}\"\nboard = \"b\"\n{text}");
        std::fs::write(d.join(format!("{name}.sch.toml")), text).unwrap();
    }
    for (name, schematic) in layouts {
        let text = format!("name = \"{name}\"\nboard = \"b\"\nschematic = \"{schematic}\"\n");
        std::fs::write(d.join(format!("{name}.pcb.toml")), text).unwrap();
    }
    let p = Project::load(&d).unwrap();
    let _ = std::fs::remove_dir_all(&d);
    assert!(p.failures.is_empty(), "{:?}", p.failures);
    p
}

/// Two outputs on `X`, and an input nothing drives on `IN`.
const FIGHT: &str = "[[parts]]\nref = \"U1\"\nsymbol = \"BUF\"\nat = [10.16, 10.16]\n\
[[parts]]\nref = \"U2\"\nsymbol = \"BUF\"\nat = [40.64, 10.16]\n\
[[nets]]\nname = \"IN\"\npins = [\"U1.1\"]\n\
[[nets]]\nname = \"LOST\"\npins = [\"U2.1\"]\n\
[[nets]]\nname = \"X\"\npins = [\"U1.2\", \"U2.2\"]\n";

#[test]
fn ports_excuse_what_a_port_lacks_and_nothing_else() {
    fn rules(d: &[agentee_core::Diagnostic]) -> BTreeSet<String> {
        d.iter().filter_map(|d| Some(format!("{} {}", d.rule.as_ref()?, d.at))).collect()
    }
    let set = |v: &[&str]| BTreeSet::from_iter(v.iter().map(|s| s.to_string()));
    let whole = ["erc-drive-conflict net X", "erc-undriven net IN", "erc-undriven net LOST"];
    let p = buffers("whole", &[("amp", FIGHT)], &[]);
    assert_eq!(rules(&p.schematics[0].diags), set(&whole));

    let block = format!("ports = [\"IN\", \"X\"]\n{FIGHT}");
    let p = buffers("ports", &[("amp", &block)], &[("l", "amp")]);
    assert_eq!(rules(&p.schematics[0].diags), set(&[whole[0], whole[2]]));
    // Nothing else joins a board of the block alone, so its layout lacks the rest.
    let alone = rules(&p.layouts[0].diags);
    assert!(alone.contains("erc-undriven schematic amp net IN"), "{alone:?}");
    assert!(!alone.iter().any(|m| m.contains("net X") || m.contains("LOST")), "{alone:?}");
    // `LOST` is in no netclass, which matters only on a board.
    let classless = |d: &[agentee_core::Diagnostic]| {
        d.iter().any(|d| d.at.ends_with("net LOST") && d.message.contains("Default netclass"))
    };
    let [part, board] = [&p.schematics[0].diags, &p.layouts[0].diags].map(|d| classless(d));
    assert_eq!([part, board], [false, true]);
}

/// One buffer that something else has to drive on `IN`.
const LISTENER: &str = "[[parts]]\nref = \"U1\"\nsymbol = \"BUF\"\nat = [10.16, 10.16]\n\
[[nets]]\nname = \"IN\"\npins = [\"U1.1\"]\n\
[[nets]]\nname = \"Y\"\npins = [\"U1.2\"]\n";

#[test]
fn a_layout_of_a_part_of_a_design_does_not_hold_up_the_design() {
    let drive = "[[parts]]\nref = \"U2\"\nsymbol = \"BUF\"\nat = [10.16, 40.64]\n\
        [[nets]]\nname = \"IN\"\npins = [\"U2.2\"]\n\
        [[nets]]\nname = \"Y\"\npins = [\"U2.1\"]\n";
    let by_sheet = format!("sheets = [\"part\"]\n{drive}");
    let by_block = format!(
        "{drive}[[blocks]]\nname = \"k\"\nuse = \"part\"\nnets = {{ IN = \"IN\", Y = \"Y\" }}\nrefs = {{ U1 = \"U1\" }}\n"
    );
    let block = format!("ports = [\"IN\", \"Y\"]\n{LISTENER}");
    for (tag, part, whole) in
        [("part-sheet", LISTENER, &by_sheet), ("part-block", block.as_str(), &by_block)]
    {
        let mut p =
            buffers(tag, &[("part", part), ("top", whole)], &[("lp", "part"), ("lt", "top")]);
        let undriven = |layout: &str| {
            let i = p.layouts.iter().position(|l| l.name == layout).unwrap();
            p.layout_faults(i).iter().any(|m| m.contains("nothing drives U1.1"))
        };
        assert_eq!([undriven("lp"), undriven("lt")], [true, false], "{tag}");

        let i = p.layouts.iter().position(|l| l.name == "lp").unwrap();
        let seen = |p: &Project| -> Vec<String> {
            p.layouts[i].diags.iter().map(|d| d.to_string()).collect()
        };
        let loaded = seen(&p);
        p.relayout(i, "name = \"lp\"\nboard = \"b\"\nschematic = \"part\"\n").unwrap();
        assert_eq!(seen(&p), loaded, "{tag}: the same while it is edited");
    }
}

#[test]
fn a_block_need_not_name_one_of_several_boards() {
    let anywhere = DIVIDER.replace("board = \"b\"\n", "");
    let d = std::env::temp_dir().join(format!("agentee-blocks-{}-boards", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("b.board.toml"), BOARD).unwrap();
    std::fs::write(d.join("c.board.toml"), BOARD.replace("\"b\"", "\"c\"")).unwrap();
    std::fs::write(d.join("divider.sch.toml"), &anywhere).unwrap();
    std::fs::write(d.join("plain.sch.toml"), "name = \"plain\"\n").unwrap();
    let p = Project::load(&d).unwrap();
    let _ = std::fs::remove_dir_all(&d);
    let lost = |name: &str| errors(&p, name).iter().any(|m| m.contains("several boards"));
    assert_eq!([lost("divider"), lost("plain")], [false, true]);
}

#[test]
fn blocks_of_one_name_on_two_sheets_do_not_join_inside() {
    let sheet = |name: &str, out: &str, first: u32| {
        format!("name = \"{name}\"\nboard = \"b\"\n{}", uses("a", out, first))
    };
    let whole = format!("name = \"top\"\nboard = \"b\"\nsheets = [\"s1\", \"s2\"]\n{SUPPLY}");
    let (s1, s2) = (sheet("s1", "O1", 1), sheet("s2", "O2", 4));
    let p = load("sheets", &[("divider", DIVIDER), ("s1", &s1), ("s2", &s2), ("top", &whole)]);
    let e = errors(&p, "top");
    assert!(e.iter().any(|m| m.contains("block a: two blocks have this name")), "{e:?}");
}

#[test]
fn a_block_can_use_another_but_not_itself() {
    let pair = "name = \"pair\"\nboard = \"b\"\nports = [\"p\", \"n\", \"x\"]\n\
        [[blocks]]\nname = \"in\"\nuse = \"divider\"\n\
        nets = { high = \"p\", low = \"n\", out = \"x\" }\nrefs = { RA = \"R1\", RB = \"R2\", RC = \"R3\" }\n";
    let outer = top(
        "[[blocks]]\nname = \"o\"\nuse = \"pair\"\nnets = { p = \"VCC\", n = \"GND\", x = \"OUT\" }\n\
         refs = { R1 = \"R11\", R2 = \"R12\", R3 = \"R13\" }\n",
    );
    let p = load("nested", &[("divider", DIVIDER), ("pair", pair), ("top", &outer)]);
    assert_eq!(errors(&p, "top"), Vec::<String>::new());
    let (nets, _) = netlist(sch(&p, "top"));
    assert!(nets.contains("o.in.mid Signal {\"R11.2\", \"R12.1\"}"), "{nets:?}");
    assert!(sch(&p, "top").includes.contains(&"divider".to_string()));

    let looped = |name: &str, other: &str| {
        format!(
            "name = \"{name}\"\nports = [\"x\"]\n[[blocks]]\nname = \"i\"\nuse = \"{other}\"\nnets = {{ x = \"x\" }}\n"
        )
    };
    let p = load("loop", &[("a", &looped("a", "b")), ("b", &looped("b", "a"))]);
    for name in ["a", "b"] {
        let e = errors(&p, name);
        assert!(e.iter().any(|m| m.contains("includes itself")), "{name}: {e:?}");
    }
}

#[test]
fn a_loop_does_not_leave_parts_out_of_a_design_beside_it() {
    let half = |name: &str, other: &str, own: &str, theirs: &str| {
        format!(
            "name = \"{name}\"\nboard = \"b\"\nports = [\"x\"]\n\
             [[parts]]\nref = \"{own}\"\nsymbol = \"R\"\nat = [10.16, 10.16]\n\
             [[nets]]\nname = \"x\"\npins = [\"{own}.1\", \"{own}.2\"]\n\
             [[blocks]]\nname = \"i\"\nuse = \"{other}\"\nnets = {{ x = \"x\" }}\nrefs = {{ {theirs} = \"{theirs}\" }}\n"
        )
    };
    let (a, b) = (half("a", "b", "R1", "R2"), half("b", "a", "R2", "R1"));
    let whole = top(
        "[[blocks]]\nname = \"k\"\nuse = \"a\"\nnets = { x = \"VCC\" }\nrefs = { R1 = \"R1\", R2 = \"R2\" }\n",
    );
    // Files load by name, so one design comes before the loop and one after it.
    let first = whole.replacen("\"top\"", "\"_top\"", 1);
    let p = load("beside", &[("_top", &first), ("a", &a), ("b", &b), ("top", &whole)]);
    for name in ["_top", "top"] {
        assert_eq!(errors(&p, name), Vec::<String>::new(), "{name}");
    }
    for name in ["a", "b"] {
        let e = errors(&p, name);
        let own = |m: &&String| !m.contains("includes itself") && !m.contains("has no part");
        assert_eq!(e.iter().filter(own).count(), 0, "{name}: {e:?}");
    }
}

#[test]
fn a_sheet_has_no_ports_and_a_block_has() {
    let p = load(
        "kinds",
        &[
            ("divider", DIVIDER),
            ("plain", "name = \"plain\"\n"),
            (
                "top",
                "name = \"top\"\nsheets = [\"divider\"]\n[[blocks]]\nname = \"a\"\nuse = \"plain\"\n",
            ),
        ],
    );
    let e = errors(&p, "top");
    assert!(e.iter().any(|m| m.contains("`divider` has ports, use it in [[blocks]]")), "{e:?}");
    assert!(e.iter().any(|m| m.contains("`plain` has no `ports`")), "{e:?}");
    let p = load("port-net", &[("x", "name = \"x\"\nports = [\"gone\"]\n")]);
    assert!(errors(&p, "x").iter().any(|m| m.contains("no net is named `gone`")));
}

#[test]
fn a_part_in_a_block_is_never_taken_for_one_of_the_same_name_outside() {
    // `RA` is a part of the block's own file and, here, also one of the design.
    let clash = SUPPLY.replace("R9", "RA");
    let whole = format!(
        "name = \"top\"\nboard = \"b\"\nsheets = [\"more\"]\n{clash}{}",
        uses("a", "OUT", 1)
    );
    let more = "name = \"more\"\nboard = \"b\"\n";
    let p = load("files", &[("divider", DIVIDER), ("more", more), ("top", &whole)]);
    assert_eq!(errors(&p, "top"), Vec::<String>::new());
    let files = p.pin_files("top", "RA").unwrap();
    let names: Vec<_> = files.iter().map(|f| f.file_name().unwrap().to_str().unwrap()).collect();
    assert_eq!(names, ["top.sch.toml", "more.sch.toml"]);
    assert!(p.pin_files("top", "R1").unwrap_err().contains("inside block a"));
}

#[test]
fn pins_on_a_sheet_that_a_block_has_too_do_not_move() {
    let shared = format!("name = \"shared\"\nboard = \"b\"\n{SUPPLY}");
    let holder = "name = \"holder\"\nboard = \"b\"\nports = [\"VCC\"]\nsheets = [\"shared\"]\n";
    let whole = "name = \"top\"\nboard = \"b\"\nsheets = [\"shared\"]\n\
        [[parts]]\nref = \"R1\"\nsymbol = \"R\"\nat = [60.96, 10.16]\n\
        [[blocks]]\nname = \"h\"\nuse = \"holder\"\nnets = { VCC = \"VCC\" }\nrefs = { R9 = \"R8\" }\n";
    let p = load("shared", &[("shared", &shared), ("holder", holder), ("top", whole)]);
    assert!(p.pin_files("top", "R9").unwrap_err().contains("also part of block holder"));
    assert_eq!(p.pin_files("top", "R1").unwrap().len(), 2);
}
