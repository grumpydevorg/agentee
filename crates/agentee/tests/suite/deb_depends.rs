#![cfg(target_os = "linux")]

use std::collections::BTreeSet;

const PACKAGES: &[(&str, &str)] = &[
    ("libEGL", "libegl1"),
    ("libX11", "libx11-6"),
    ("libX11-xcb", "libx11-xcb1"),
    ("libXcursor", "libxcursor1"),
    ("libXi", "libxi6"),
    ("libvulkan", "libvulkan1"),
    ("libwayland-client", "libwayland-client0"),
    ("libwayland-egl", "libwayland-egl1"),
    ("libxcb", "libxcb1"),
    ("libxkbcommon", "libxkbcommon0"),
    ("libxkbcommon-x11", "libxkbcommon-x11-0"),
];

const FROM_AUTO: &[&str] = &["libc", "libm", "libdl", "libpthread", "libgcc_s"];
const DEBUGGER_ONLY: &[&str] = &["librenderdoc"];

fn loaded_libraries(binary: &[u8]) -> BTreeSet<String> {
    let part = |b: u8| b.is_ascii_alphanumeric() || b"_+-".contains(&b);
    (0..binary.len())
        .filter(|&i| binary[i..].starts_with(b".so"))
        .filter_map(|end| {
            let mut start = end;
            while start > 0 && part(binary[start - 1]) {
                start -= 1;
            }
            let name = std::str::from_utf8(&binary[start..end]).ok()?;
            let name = &name[name.find("lib")?..];
            (name.len() > 3).then(|| name.to_string())
        })
        .collect()
}

#[test]
fn deb_depends_on_every_library_the_binary_loads() {
    let manifest: toml::Value = toml::from_str(include_str!("../../Cargo.toml")).unwrap();
    let depends: BTreeSet<&str> = manifest["package"]["metadata"]["deb"]["depends"]
        .as_str()
        .unwrap()
        .split(',')
        .map(str::trim)
        .collect();
    let binary = std::fs::read(env!("CARGO_BIN_EXE_agentee")).unwrap();
    let loaded = loaded_libraries(&binary);
    assert!(loaded.contains("libxkbcommon"), "{loaded:?}");
    let missing: Vec<String> = loaded
        .iter()
        .filter(|lib| !FROM_AUTO.contains(&lib.as_str()))
        .filter(|lib| !DEBUGGER_ONLY.contains(&lib.as_str()))
        .filter_map(|lib| match PACKAGES.iter().find(|(l, _)| l == lib) {
            Some((_, package)) if depends.contains(package) => None,
            Some((_, package)) => Some(package.to_string()),
            None => Some(format!("{lib} (no Debian name)")),
        })
        .collect();
    assert!(missing.is_empty(), "deb depends misses {missing:?}");
}
