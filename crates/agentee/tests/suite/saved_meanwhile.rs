//! A file that somebody saves while a command works on it keeps what they wrote.
use crate::edit::example;
use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

fn start(d: &Path, args: &[&str]) -> Child {
    Command::new(env!("CARGO_BIN_EXE_agentee"))
        .args(args)
        .current_dir(d)
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(d.join("said")).unwrap())
        .spawn()
        .unwrap()
}

fn read(d: &Path, file: &str) -> String {
    std::fs::read_to_string(d.join(file)).unwrap()
}

/// What is wrong after `args` ran while somebody saved `file` all the time.
fn beside_an_editor(name: &str, file: &str, args: &[&str]) -> Option<String> {
    let d = example(name, &format!("beside-{}-{}", args[0], file.replace('.', "-")));
    let files = [format!("{name}.pcb.toml"), format!("{name}.board.toml")];
    let before = files.clone().map(|f| read(&d, &f));
    let mut child = start(&d, args);
    let mut lines = String::new();
    let code = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status.code();
        }
        let line = format!("\n# mine {}\n", lines.len());
        let mut f = std::fs::OpenOptions::new().append(true).open(d.join(file)).unwrap();
        f.write_all(line.as_bytes()).unwrap();
        lines += &line;
        std::thread::sleep(Duration::from_millis(5));
    };
    let said = read(&d, "said");
    let wrong = files.iter().zip(before).find_map(|(f, before)| {
        let mine = if f == file { lines.as_str() } else { "" };
        (read(&d, f) != before + mine).then(|| format!("{f} is not what was saved"))
    });
    let _ = std::fs::remove_dir_all(&d);
    wrong
        .or((code != Some(2) || !said.contains(&format!("{file} changed since it was read")))
            .then(|| "it does not say that the file changed".to_string()))
        .map(|w| format!("{} beside {file}: {w}, exit {code:?}: {said}", args.join(" ")))
}

#[test]
fn a_command_keeps_what_is_saved_while_it_works() {
    let reroute = ["route", "preamp", "--nets", "*", "--reroute"];
    let fit = ["fit", "preamp", "--write", "--verify", "0"];
    let wrong: Vec<String> = [
        ("preamp", "preamp.pcb.toml", &["layout", "preamp"][..]),
        ("preamp", "preamp.pcb.toml", &["place", "preamp"]),
        ("preamp", "preamp.pcb.toml", &fit),
        ("preamp", "preamp.board.toml", &fit),
        ("preamp", "preamp.pcb.toml", &reroute),
        ("ladder-vcf", "ladder-vcf.pcb.toml", &["fill", "ladder-vcf"]),
    ]
    .iter()
    .filter_map(|(name, file, args)| beside_an_editor(name, file, args))
    .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// `place` writes the placement, and then the labels and zones that go with it.
#[test]
fn a_save_between_two_writes_is_kept_and_the_first_is_reported() {
    let d = example("ladder-vcf", "between");
    let file = "ladder-vcf.pcb.toml";
    let before = read(&d, file);
    let mut child = start(&d, &["place", "ladder-vcf"]);
    let mut lines = String::new();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        // The first write is under way when the text is another one, and past its start when it is not short.
        if lines.is_empty() {
            let now = std::fs::read(d.join(file)).unwrap();
            if now == before.as_bytes() || now.len() < before.len() / 2 {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
        }
        let line = format!("\n# mine {}\n", lines.len());
        let mut f = std::fs::OpenOptions::new().append(true).open(d.join(file)).unwrap();
        f.write_all(line.as_bytes()).unwrap();
        lines += &line;
        std::thread::sleep(Duration::from_millis(5));
    };
    let said = read(&d, "said");
    let now = read(&d, file);
    let placed = now.strip_suffix(&lines).filter(|t| !lines.is_empty() && *t != before);
    assert!(placed.is_some(), "what was saved is gone: {said}");
    assert!(status.code() == Some(2) && said.contains("the placement of `ladder-vcf` is written"));
    let _ = std::fs::remove_dir_all(&d);
}

/// Runs a command on files of which one is saved right after the command read it: the last file of the
/// project is a pipe, on which the command waits. Gives the exit code and what it said.
#[cfg(unix)]
pub fn saved_while_loading(
    d: &Path,
    args: &[&str],
    file: &str,
    text: &str,
) -> (Option<i32>, String) {
    let pipe = d.join("zz.sym.toml");
    assert!(Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let mut child = start(d, args);
    let (opened, wait) = std::sync::mpsc::channel();
    let to = pipe.clone();
    std::thread::spawn(move || opened.send(std::fs::OpenOptions::new().write(true).open(to)));
    let mut end = loop {
        if let Ok(end) = wait.recv_timeout(Duration::from_millis(10)) {
            break end.unwrap();
        }
        if let Some(status) = child.try_wait().unwrap() {
            panic!("it ended before it read the project, {status}: {}", read(d, "said"));
        }
    };
    std::fs::write(d.join(file), text).unwrap();
    // The command holds the pipe open. When it reads the project again there is a plain file.
    std::fs::remove_file(&pipe).unwrap();
    std::fs::write(&pipe, "name = \"ZZ\"\n").unwrap();
    end.write_all(b"name = \"ZZ\"\n").unwrap();
    drop(end);
    (child.wait().unwrap().code(), read(d, "said"))
}

/// `neck` and `tune` know a track by its place in the file.
#[cfg(unix)]
#[test]
fn a_track_is_not_taken_for_another_after_a_save() {
    let d = example("lna", "saved-neck");
    let mut doc: toml_edit::DocumentMut = read(&d, "lna.pcb.toml").parse().unwrap();
    for t in doc["tracks"].as_array_of_tables_mut().unwrap().iter_mut() {
        t["width"] = toml_edit::value(0.5);
    }
    std::fs::write(d.join("lna.pcb.toml"), doc.to_string()).unwrap();
    doc["tracks"].as_array_of_tables_mut().unwrap().remove(0);
    let theirs = doc.to_string();
    let (code, said) = saved_while_loading(&d, &["neck", "lna"], "lna.pcb.toml", &theirs);
    assert!(read(&d, "lna.pcb.toml") == theirs, "another track was changed, exit {code:?}");
    assert!(code == Some(2) && said.contains("lna.pcb.toml changed since it was read"), "{said}");
    let _ = std::fs::remove_dir_all(&d);
}
