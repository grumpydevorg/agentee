//! Opening a project file to change it.
//!
//! TOML writes a list of tables as `[[tracks]]` entries or inline, `tracks = [{ .. }]`. Code that
//! edits a file looks for the first form, and a file cannot hold both for one key. So a file opened
//! here has the first form only.
//!
//! The layout engine writes its copper between `# plan route` and `# end plan route`, and replaces
//! all of that on its next run. To TOML the two lines are comments of the entries below them, which
//! an edit may add, move or remove. So a file opened here keeps its sections apart from the entries
//! and writes the lines back around what is left of each. Entries added since are not part of one.

use std::fmt;
use std::ops::{Deref, DerefMut, RangeInclusive};
use toml_edit::{ArrayOfTables, DocumentMut, InlineTable, Item, Key, Table, TomlError, Value};

/// The lists that are also added to as text. An empty inline one would clash with the new entries.
const ADDED_AS_TEXT: [&str; 6] = ["footprints", "tracks", "vias", "zones", "stitching", "fills"];

/// A file open for editing. `to_string` gives its text.
#[derive(Clone)]
pub struct File {
    doc: DocumentMut,
    sections: Vec<Section>,
}

/// What the layout engine wrote. Entries belong to it by their place in the file; one added since
/// has no place yet.
#[derive(Clone)]
struct Section {
    places: RangeInclusive<isize>,
    /// The text up to and with the `# plan` line.
    head: String,
    /// The text after the last entry, up to and with the `# end plan` line.
    foot: String,
}

impl Deref for File {
    type Target = Table;

    fn deref(&self) -> &Table {
        &self.doc
    }
}

impl DerefMut for File {
    fn deref_mut(&mut self) -> &mut Table {
        &mut self.doc
    }
}

impl std::str::FromStr for File {
    type Err = TomlError;

    fn from_str(text: &str) -> Result<File, TomlError> {
        open(text)
    }
}

pub fn open(text: &str) -> Result<File, TomlError> {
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
    let sections = match crate::doc::unclosed(text) {
        None => take_sections(&mut doc),
        Some(_) => Vec::new(),
    };
    spread(&mut doc);
    for (_, item) in doc.iter_mut() {
        if let Item::Table(t) = item {
            spread(t);
        }
    }
    Ok(File { doc, sections })
}

impl fmt::Display for File {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.sections.is_empty() {
            return self.doc.fmt(f);
        }
        let mut doc = self.doc.clone();
        put_sections(&mut doc, &self.sections);
        doc.fmt(f)
    }
}

/// Takes the lines of the sections out of the entries they stand above.
fn take_sections(doc: &mut DocumentMut) -> Vec<Section> {
    let mut above: Vec<(isize, usize, String)> = Vec::new();
    each_printed(doc, &mut -1, &mut |t, place| {
        let text = t.decor().prefix().and_then(|p| p.as_str()).unwrap_or_default();
        above.push((place, above.len(), text.to_string()));
    });
    above.sort_by_key(|t| t.0);
    let end = doc.trailing().as_str().unwrap_or_default().to_string();
    above.push((isize::MAX, above.len(), end));

    struct Open {
        name: String,
        head: String,
        first: Option<isize>,
    }
    let mut sections = Vec::new();
    let mut open: Option<Open> = None;
    let mut last = -1;
    let mut left: Vec<Option<String>> = vec![None; above.len()];
    for (place, k, text) in &above {
        let mut rest = text.as_str();
        loop {
            let line = match &open {
                None => line_after(rest, "# plan ", None),
                Some(s) => line_after(rest, "# end plan ", Some(&s.name)),
            };
            let Some((at, name)) = line else { break };
            let taken = rest[..at].to_string();
            rest = &rest[at..];
            open = match open.take() {
                None => Some(Open { name: name.to_string(), head: taken, first: None }),
                Some(s) => {
                    let places = s.first.map_or(*place..=place - 1, |first| first..=last);
                    sections.push(Section { places, head: s.head, foot: taken });
                    None
                }
            };
        }
        if let Some(s) = &mut open {
            s.first.get_or_insert(*place);
        }
        if rest.len() < text.len() {
            left[*k] = Some(rest.to_string());
        }
        last = *place;
    }
    if let Some(end) = left.pop().flatten() {
        doc.set_trailing(end);
    }
    let mut left = left.into_iter();
    each_printed(doc, &mut -1, &mut |t, _| {
        if let Some(text) = left.next().flatten() {
            t.decor_mut().set_prefix(text);
        }
    });
    sections
}

/// Gives every entry its place, those added since the file was opened below the sections, and
/// writes the lines of each section around what is left of it.
fn put_sections(doc: &mut DocumentMut, sections: &[Section]) {
    let mut order: Vec<(isize, usize)> = Vec::new();
    each_printed(doc, &mut -1, &mut |t, place| {
        let added = t.position().is_none() && sections.iter().any(|s| s.places.contains(&place));
        order.push((if added { isize::MAX } else { place }, order.len()));
    });
    order.sort();
    let mut above = vec![String::new(); order.len() + 1];
    for s in sections {
        let first = order.partition_point(|t| t.0 < *s.places.start());
        let after = order.partition_point(|t| t.0 <= *s.places.end()).max(first);
        above[first] += &s.head;
        above[after] += &s.foot;
    }
    let end = doc.trailing().as_str().unwrap_or_default();
    let end = above.pop().unwrap_or_default() + end;
    doc.set_trailing(end);
    let mut places: Vec<(isize, String)> = vec![Default::default(); order.len()];
    for (place, ((_, k), text)) in order.into_iter().zip(above).enumerate() {
        places[k] = (place as isize + 1, text);
    }
    let mut places = places.into_iter();
    each_printed(doc, &mut -1, &mut |t, _| {
        let Some((place, text)) = places.next() else { return };
        t.set_position(Some(place));
        if !text.is_empty() {
            let own = t.decor().prefix().and_then(|p| p.as_str()).unwrap_or("\n");
            let text = text + own;
            t.decor_mut().set_prefix(text);
        }
    });
}

/// Calls `f` for every table below `t` that has a header, with its place in the file. One without
/// a place is written after the one before.
fn each_printed(t: &mut Table, place: &mut isize, f: &mut dyn FnMut(&mut Table, isize)) {
    for (_, item) in t.iter_mut() {
        match item {
            Item::Table(t) => {
                *place = t.position().unwrap_or(*place);
                if !t.is_dotted() && !(t.is_implicit() && t.get_values().is_empty()) {
                    f(t, *place);
                }
                each_printed(t, place, f);
            }
            Item::ArrayOfTables(a) => {
                for t in a.iter_mut() {
                    *place = t.position().unwrap_or(*place);
                    f(t, *place);
                    each_printed(t, place, f);
                }
            }
            _ => {}
        }
    }
}

/// Where the first line of `text` that is `mark` and a name ends, and the name.
fn line_after<'a>(text: &'a str, mark: &str, name: Option<&str>) -> Option<(usize, &'a str)> {
    let mut at = 0;
    text.split_inclusive('\n').find_map(|line| {
        at += line.len();
        let found = line.strip_prefix(mark)?.trim();
        name.is_none_or(|n| n == found).then_some((at, found))
    })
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
