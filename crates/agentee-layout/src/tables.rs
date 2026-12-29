//! Opening a project file to change it.
//!
//! TOML writes a list of tables as `[[tracks]]` entries or inline, `tracks = [{ .. }]`. Code that
//! edits a file looks for the first form, and a file cannot hold both for one key. So a file opened
//! here has the first form only.

use toml_edit::{ArrayOfTables, DocumentMut, InlineTable, Item, Key, Table, TomlError, Value};

/// The lists that are also added to as text. An empty inline one would clash with the new entries.
const ADDED_AS_TEXT: [&str; 6] = ["footprints", "tracks", "vias", "zones", "stitching", "fills"];

pub fn open(text: &str) -> Result<DocumentMut, TomlError> {
    let mut doc: DocumentMut = text.parse()?;
    for key in ADDED_AS_TEXT {
        if doc.get(key).and_then(Item::as_array).is_some_and(|a| a.is_empty()) {
            let above = doc.key(key).map(above).unwrap_or_default();
            doc.remove(key);
            let end = doc.trailing().as_str().unwrap_or_default();
            let line = if end.is_empty() || end.ends_with('\n') { "" } else { "\n" };
            let end = format!("{end}{line}{above}");
            doc.set_trailing(end);
        }
    }
    spread(&mut doc);
    for (_, item) in doc.iter_mut() {
        if let Item::Table(t) = item {
            spread(t);
        }
    }
    Ok(doc)
}

/// Turns the inline lists of tables of `t` into `[[..]]` entries, with their comments.
pub fn spread(t: &mut Table) {
    let inline = |v: &Item| {
        v.as_array().is_some_and(|a| !a.is_empty() && a.iter().all(Value::is_inline_table))
    };
    let keys: Vec<String> =
        t.iter().filter(|(_, v)| inline(v)).map(|(k, _)| k.to_string()).collect();
    for key in keys {
        let mut above = t.key(&key).map(self::above).unwrap_or_default();
        if let Some(mut k) = t.key_mut(&key) {
            k.leaf_decor_mut().clear();
        }
        let Item::Value(Value::Array(list)) = std::mem::take(&mut t[&key]) else { continue };
        above += &comments(list.decor().suffix().and_then(|p| p.as_str()));
        let end = list.trailing().as_str().unwrap_or_default().to_string();
        let mut entries: Vec<(String, String, Table)> = Vec::new();
        for v in list {
            let before = v.decor().prefix().and_then(|p| p.as_str()).unwrap_or_default();
            let after = comments(v.decor().suffix().and_then(|p| p.as_str()));
            above += &beside(before, entries.last_mut());
            if let Value::InlineTable(entry) = v {
                above += &within(&entry);
                entries.push((
                    std::mem::take(&mut above) + &after,
                    String::new(),
                    entry.into_table(),
                ));
            }
        }
        let last = beside(&end, entries.last_mut());
        if let Some(e) = entries.last_mut() {
            e.0 += &last;
        }
        let mut out = ArrayOfTables::new();
        for (above, beside, mut entry) in entries {
            if !above.is_empty() {
                entry.decor_mut().set_prefix(format!("\n{above}"));
            }
            if !beside.is_empty() {
                entry.decor_mut().set_suffix(format!(" {beside}"));
            }
            out.push(entry);
        }
        t[&key] = Item::ArrayOfTables(out);
    }
}

/// The comments of the space between two entries, one a line. One on the line of the entry before
/// stays beside that entry.
fn beside(space: &str, before: Option<&mut (String, String, Table)>) -> String {
    match (space.split_once('\n'), before) {
        (Some((line, rest)), Some(entry)) => {
            entry.1 = line.trim().to_string();
            comments(Some(rest))
        }
        _ => comments(Some(space)),
    }
}

/// The comments inside an entry that spans lines. They go above it.
fn within(entry: &InlineTable) -> String {
    let mut out = String::new();
    for (key, v) in entry.iter() {
        out += &entry.key(key).map(above).unwrap_or_default();
        out += &comments(v.decor().suffix().and_then(|p| p.as_str()));
    }
    out + &comments(entry.trailing().as_str())
}

fn above(key: &Key) -> String {
    comments(key.leaf_decor().prefix().and_then(|p| p.as_str()))
}

fn comments(space: Option<&str>) -> String {
    let lines = space.unwrap_or_default().lines().map(str::trim);
    lines.filter(|l| l.starts_with('#')).map(|l| format!("{l}\n")).collect()
}
