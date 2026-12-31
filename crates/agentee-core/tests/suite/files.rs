use std::path::Path;

pub fn copy_dir(from: &Path, to: &Path) {
    copy_some(from, to, &|_| true);
}

/// Only the files and folders that `keep` says yes to by their name.
pub fn copy_some(from: &Path, to: &Path, keep: &dyn Fn(&str) -> bool) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let name = e.file_name().to_string_lossy().to_string();
        if !keep(&name) {
            continue;
        }
        if e.file_type().unwrap().is_dir() {
            copy_some(&e.path(), &to.join(&name), keep);
        } else {
            std::fs::copy(e.path(), to.join(&name)).unwrap();
        }
    }
}
