use agentee_core::Project;
use agentee_core::geom::{P, point_in_polygon};
use std::path::{Path, PathBuf};

/// The areas of a Gerber file in the order they are drawn, and whether each adds copper or takes it away.
fn regions(gerber: &str) -> Vec<(bool, Vec<P>)> {
    let (mut dark, mut area, mut out) = (true, None, Vec::new());
    for line in gerber.lines() {
        match line {
            "%LPD*%" => dark = true,
            "%LPC*%" => dark = false,
            "G36*" => area = Some(Vec::new()),
            "G37*" => out.push((dark, area.take().unwrap())),
            _ => {
                let Some(points) = &mut area else { continue };
                let (x, rest) = line[1..].split_once('Y').unwrap();
                let y = &rest[..rest.find('D').unwrap()];
                let mm = |v: &str| v.parse::<f64>().unwrap() / 1e6;
                points.push([mm(x), -mm(y)]);
            }
        }
    }
    out
}

/// The places on a grid of 1 mm where B.Cu has a pour, and those of them without copper in the factory file.
fn lost(p: &Project) -> (usize, Vec<P>) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let layout = &p.layouts[0].item;
    let out = std::env::temp_dir().join(format!("agentee-fab-pours-{}-{k}", std::process::id()));
    agentee_fab::package(layout, &p.boards[0].item, &p.schematics[0].item, &out).unwrap();
    let drawn = regions(&std::fs::read_to_string(out.join("B_Cu.gbr")).unwrap());
    let _ = std::fs::remove_dir_all(&out);
    let copper = |at: P| {
        let last = drawn.iter().rev().find(|(_, area)| point_in_polygon(at, area));
        last.is_some_and(|(dark, _)| *dark)
    };
    // In an outline and not in its hole, or in a piece in that hole again.
    let poured = |at: P| {
        let on_layer = layout.zones.iter().filter(|z| z.layer == "B.Cu");
        on_layer
            .map(|z| z.rings.iter().filter(|r| point_in_polygon(at, r)).count())
            .any(|rings| rings % 2 == 1)
    };
    let grid =
        (0..80).flat_map(|x| (0..160).map(move |y| [f64::from(x) + 0.5, f64::from(y) + 0.5]));
    let places: Vec<P> = grid.filter(|at| poured(*at)).collect();
    let looked = places.len();
    (looked, places.into_iter().filter(|at| !copper(*at)).collect())
}

fn ladder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/ladder-vcf")
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for path in std::fs::read_dir(from).unwrap().map(|e| e.unwrap().path()) {
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

#[test]
fn a_piece_of_a_pour_in_a_hole_of_it_is_in_the_factory_file() {
    let p = Project::load(&ladder()).unwrap();
    let rings = &p.layouts[0].item.zones[0].rings;
    let in_another = |r: &&Vec<P>| rings.iter().filter(|o| point_in_polygon(r[0], o)).count() == 2;
    assert!(rings.iter().any(|r| in_another(&r)), "the example has such a piece");
    let (looked, lost) = lost(&p);
    assert!(looked > 1000, "{looked}");
    assert!(lost.is_empty(), "no copper at {} of {looked} places: {:?}", lost.len(), lost[0]);
}

/// The second zone keeps off the pads of J1, which the first one joins.
#[test]
fn a_hole_of_one_zone_takes_no_copper_from_another() {
    let dir = std::env::temp_dir().join(format!("agentee-fab-zones-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(&ladder(), &dir);
    let file = dir.join("ladder-vcf.pcb.toml");
    let src = std::fs::read_to_string(&file).unwrap();
    let zone = "[[zones]]\nnet = \"GND\"\nlayers = [\"B.Cu\"]\npad_connection = \"none\"\n\
                outline = [[26.2, 85.3], [31.8, 85.3], [31.8, 92.9], [26.2, 92.9]]\n\n\
                [[vias]]\nnet = \"GND\"\nat = [29.0, 87.81]\n\n[engine.place]\n";
    std::fs::write(&file, src.replacen("[engine.place]\n", zone, 1)).unwrap();
    let p = Project::load(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let layout = &p.layouts[0].item;
    assert_eq!(layout.zones.len(), 2);
    let ring = [27.73, 88.0 + 0.27];
    assert!(layout.zones.iter().filter(|z| z.filled(ring)).count() == 1, "one keeps off here");
    let (_, lost) = lost(&p);
    assert!(lost.is_empty(), "no copper at {} places: {:?}", lost.len(), lost[0]);
}
