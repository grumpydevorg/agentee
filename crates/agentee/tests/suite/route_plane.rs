use std::path::{Path, PathBuf};
use std::process::Command;

fn copy_lna(dir: &Path) {
    let lna = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/lna");
    let _ = std::fs::remove_dir_all(dir);
    for sub in ["", "symbols", "footprints", "models"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
        for e in std::fs::read_dir(lna.join(sub)).unwrap() {
            let path = e.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            if name.ends_with(".toml")
                && !name.ends_with(".sim.toml")
                && !name.ends_with(".result.json")
            {
                std::fs::copy(&path, dir.join(sub).join(name)).unwrap();
            }
        }
    }
}

fn gnd_copper(text: &str) -> (usize, usize) {
    let doc: toml::Value = toml::from_str(text).unwrap();
    let count = |key: &str| {
        doc.get(key)
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter().filter(|t| t.get("net").and_then(|n| n.as_str()) == Some("GND")).count()
            })
            .unwrap_or(0)
    };
    (count("tracks"), count("vias"))
}

#[test]
fn rerouting_an_exactly_named_plane_keeps_its_stitching_vias() {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("agentee-route-plane-{}", std::process::id()));
    copy_lna(&dir);
    let before = std::fs::read_to_string(dir.join("lna.pcb.toml")).unwrap();
    let (tracks, vias) = gnd_copper(&before);
    assert!(tracks > 0 && vias > 0, "{tracks} tracks, {vias} vias before");

    let out = Command::new(env!("CARGO_BIN_EXE_agentee"))
        .args(["route", "-p"])
        .arg(&dir)
        .args(["lna", "--nets", "GND", "--reroute"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["removed_tracks"], 0, "{report}");
    assert_eq!(report["removed_vias"], 0, "{report}");
    assert_eq!(report["worse"], serde_json::json!([]), "{report}");

    let after = std::fs::read_to_string(dir.join("lna.pcb.toml")).unwrap();
    assert_eq!(
        gnd_copper(&after),
        (tracks, vias),
        "plane copper must survive a reroute of its own net"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
