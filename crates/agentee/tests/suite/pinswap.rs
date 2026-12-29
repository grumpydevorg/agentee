use std::path::Path;
use std::process::Command;

/// A design in which nets A and B leave U1 crossed, so that swapping its two pins untangles them.
fn schematic(name: &str) -> String {
    let mut t = format!(
        "name = \"{name}\"\nboard = \"b\"\n\n[[parts]]\nref = \"U1\"\nsymbol = \"IO\"\nat = [10.16, 20.32]\n"
    );
    for (i, net) in ["A", "B"].iter().enumerate() {
        let r = i + 1;
        t += &format!(
            "\n[[parts]]\nref = \"R{r}\"\nsymbol = \"R\"\nvalue = \"1k\"\nat = [{}, 20.32]\n\
             \n[[nets]]\nname = \"{net}\"\npins = [\"U1.{r}\", \"R{r}.1\"]\n",
            20.32 * (r + 1) as f64
        );
    }
    t
}

#[test]
fn a_pin_swap_rewires_only_its_own_design() {
    let d = std::env::temp_dir().join(format!("agentee-pinswap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    for f in ["symbols", "footprints"] {
        std::fs::create_dir_all(d.join(f)).unwrap();
    }
    let lna = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/lna");
    for f in ["symbols/R.sym.toml", "footprints/R_0402_1005Metric.fp.toml"] {
        std::fs::copy(lna.join(f), d.join(f)).unwrap();
    }
    let mut symbol = String::from("name = \"IO\"\nreference = \"U\"\nfootprint = \"IO\"\n");
    let mut footprint = String::from("name = \"IO\"\nmount = \"smd\"\n");
    for (n, y) in [(1, -2.54), (2, 2.54)] {
        symbol += &format!(
            "\n[[pins]]\nnumber = \"{n}\"\nname = \"IO_L{n}P_T0_14\"\ntype = \"bidirectional\"\n\
             at = [5.08, {y}]\nside = \"right\"\n"
        );
        footprint += &format!(
            "\n[[pads]]\nnumber = \"{n}\"\nkind = \"smd\"\nshape = \"rect\"\nat = [0, {y}]\n\
             size = [0.5, 0.5]\nlayers = [\"F.Cu\", \"F.Mask\"]\n"
        );
    }
    let write = |name: &str, text: &str| std::fs::write(d.join(name), text).unwrap();
    write("symbols/IO.sym.toml", &symbol);
    write("footprints/IO.fp.toml", &footprint);
    write(
        "b.board.toml",
        "name = \"b\"\nfab = \"jlcpcb\"\n[outline]\nsize = [30, 20]\n[stackup]\n\
         preset = \"jlcpcb-2l-1.6mm\"\n[[netclasses]]\nname = \"Default\"\ntrack_width = \"0.2mm\"\n\
         clearance = \"0.15mm\"\n",
    );
    write("mine.sch.toml", &schematic("mine"));
    write("other.sch.toml", &schematic("other"));
    write(
        "l.pcb.toml",
        "name = \"l\"\nboard = \"b\"\nschematic = \"mine\"\n\
         [[footprints]]\nref = \"U1\"\nat = [10, 10]\n\
         [[footprints]]\nref = \"R1\"\nat = [20, 14]\n\
         [[footprints]]\nref = \"R2\"\nat = [20, 6]\n",
    );
    let out = Command::new(env!("CARGO_BIN_EXE_agentee"))
        .args(["pinswap", "l", "--part", "U1", "--write"])
        .current_dir(&d)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let read = |name: &str| std::fs::read_to_string(d.join(name)).unwrap();
    assert!(read("mine.sch.toml").contains("[\"U1.2\", \"R1.1\"]"), "{}", read("mine.sch.toml"));
    assert_eq!(read("other.sch.toml"), schematic("other"));
    let _ = std::fs::remove_dir_all(&d);
}
