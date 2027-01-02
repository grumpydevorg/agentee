use std::path::{Path, PathBuf};

#[derive(Default, Clone, Copy)]
pub struct Options {
    pub toml_only: bool,
    pub skip_sim: bool,
    pub skip_result_json: bool,
    pub skip_3d_models: bool,
    pub shallow: bool,
}

pub fn copy(from: &Path, to: &Path, opts: Options) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let name = e.file_name();
        let name = name.to_string_lossy().to_string();
        if e.file_type().unwrap().is_dir() {
            if opts.skip_3d_models && name == "3dmodels" {
                continue;
            }
            if opts.shallow && name != "symbols" && name != "footprints" {
                continue;
            }
            copy(&e.path(), &to.join(&name), opts);
        } else {
            if opts.toml_only && e.path().extension().is_none_or(|x| x != "toml") {
                continue;
            }
            if opts.skip_sim && name.ends_with(".sim.toml") {
                continue;
            }
            if opts.skip_result_json && name.ends_with(".result.json") {
                continue;
            }
            std::fs::copy(e.path(), to.join(&name)).unwrap();
        }
    }
}

pub fn copy_files(from: &Path, to: &Path, files: &[&str]) {
    for f in files {
        let dest = to.join(f);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::copy(from.join(f), &dest).unwrap();
    }
}

pub fn example_dir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(name)
}

pub fn scratch(ns: &str, tag: &str, example: &str, opts: Options) -> PathBuf {
    let base = std::env::var_os("CARGO_TARGET_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join(ns).join(tag);
    let _ = std::fs::remove_dir_all(&dir);
    copy(&example_dir(example), &dir, opts);
    dir
}
