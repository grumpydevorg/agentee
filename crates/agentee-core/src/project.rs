use crate::block::Inside;
use crate::board::{Board, BoardFile, Rules, fab_rules};
use crate::diag::{Diagnostic, Diags, Severity};
use crate::footprint::{Footprint, FootprintFile, natural_cmp};
use crate::graphic::Bounds;
use crate::layout::{Context, Layout, LayoutFile};
use crate::schematic::{Library, Open, Schematic, SchematicFile, SheetFrame};
use crate::sim::{Sim, SimFile, SimResult};
use crate::symbol::{Symbol, SymbolFile};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub const BOARD_EXT: &str = ".board.toml";
pub const SYMBOL_EXT: &str = ".sym.toml";
pub const FOOTPRINT_EXT: &str = ".fp.toml";
pub const SCHEMATIC_EXT: &str = ".sch.toml";
pub const LAYOUT_EXT: &str = ".pcb.toml";
pub const SIM_EXT: &str = ".sim.toml";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Board,
    Symbol,
    Footprint,
    Schematic,
    Layout,
    Sim,
}

impl Kind {
    pub const ALL: [Kind; 6] =
        [Kind::Board, Kind::Symbol, Kind::Footprint, Kind::Schematic, Kind::Layout, Kind::Sim];

    pub fn of(path: &Path) -> Option<Kind> {
        let name = path.file_name()?.to_str()?;
        if name.ends_with(BOARD_EXT) {
            Some(Kind::Board)
        } else if name.ends_with(SYMBOL_EXT) {
            Some(Kind::Symbol)
        } else if name.ends_with(FOOTPRINT_EXT) {
            Some(Kind::Footprint)
        } else if name.ends_with(SCHEMATIC_EXT) {
            Some(Kind::Schematic)
        } else if name.ends_with(LAYOUT_EXT) {
            Some(Kind::Layout)
        } else if name.ends_with(SIM_EXT) {
            Some(Kind::Sim)
        } else {
            None
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Kind::Board => BOARD_EXT,
            Kind::Symbol => SYMBOL_EXT,
            Kind::Footprint => FOOTPRINT_EXT,
            Kind::Schematic => SCHEMATIC_EXT,
            Kind::Layout => LAYOUT_EXT,
            Kind::Sim => SIM_EXT,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry<T> {
    pub name: String,
    pub path: PathBuf,
    pub item: T,
    pub diags: Vec<Diagnostic>,
}

impl<T> Entry<T> {
    pub fn worst(&self) -> Option<Severity> {
        self.diags.iter().map(|d| d.severity).max()
    }

    pub fn count(&self, s: Severity) -> usize {
        self.diags.iter().filter(|d| d.severity == s).count()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemRef {
    Board(usize),
    Symbol(usize),
    Footprint(usize),
    Schematic(usize),
    Layout(usize),
    Sim(usize),
}

impl ItemRef {
    pub fn kind(self) -> Kind {
        match self {
            ItemRef::Board(_) => Kind::Board,
            ItemRef::Symbol(_) => Kind::Symbol,
            ItemRef::Footprint(_) => Kind::Footprint,
            ItemRef::Schematic(_) => Kind::Schematic,
            ItemRef::Layout(_) => Kind::Layout,
            ItemRef::Sim(_) => Kind::Sim,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Project {
    pub root: PathBuf,
    pub generation: u64,
    pub boards: Vec<Entry<Board>>,
    pub symbols: Vec<Entry<Symbol>>,
    pub footprints: Vec<Entry<Footprint>>,
    pub schematics: Vec<Entry<Schematic>>,
    pub layouts: Vec<Entry<Layout>>,
    pub sims: Vec<Entry<Sim>>,
    pub failures: Vec<Diagnostic>,
}

static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut entries = crate::vfs::read_dir(dir)?;
    entries.sort();
    for (p, is_dir) in entries {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if is_dir {
            if !name.starts_with('.') && name != "target" && name != "node_modules" {
                walk(&p, out)?;
            }
        } else if Kind::of(&p).is_some() {
            out.push(p);
        }
    }
    Ok(())
}

fn line_col(src: &str, offset: usize) -> (usize, usize) {
    let before = &src[..offset.min(src.len())];
    let line = before.matches('\n').count() + 1;
    let col = before.len() - before.rfind('\n').map(|i| i + 1).unwrap_or(0) + 1;
    (line, col)
}

pub fn parse<T: serde::de::DeserializeOwned>(src: &str) -> Result<T, (String, String)> {
    toml::from_str(src).map_err(|e| {
        let at =
            e.span().map(|s| line_col(src, s.start)).map(|(l, c)| format!("line {l}, col {c}"));
        (at.unwrap_or_default(), e.message().trim().to_string())
    })
}

/// Joins schematics with their sheets and blocks. One that is part of several is worked out once.
struct Joiner<'a> {
    all: &'a [(PathBuf, SchematicFile)],
    lib: Library<'a>,
    routed: bool,
    open: Vec<&'a str>,
    /// The outermost of `open` that was left out since `part` last asked, where it came round again.
    cut: usize,
    done: HashMap<&'a str, Rc<Joined>>,
}

struct Joined {
    file: SchematicFile,
    frames: Vec<SheetFrame>,
    inside: Inside,
    /// Of the drawing, for a schematic that is part of another.
    bounds: Bounds,
}

impl<'a> Joiner<'a> {
    /// `file` with its sheets and blocks joined into it. One that includes itself is left out where
    /// it comes round again; the caller reports it, on every schematic of the loop.
    fn join(&mut self, file: &'a SchematicFile, d: &mut Diags) -> Joined {
        self.open.push(&file.name);
        // A sheet joins as it is, a block as this use of it.
        let mut parts: Vec<(Rc<Joined>, Option<(SchematicFile, Inside)>)> = Vec::new();
        for name in &file.sheets {
            if self.comes_round(name) {
                continue;
            }
            let Some(sheet) = self.part(name) else {
                d.error("sheets", format!("no schematic named `{name}`"));
                continue;
            };
            if !sheet.file.ports.is_empty() {
                d.error("sheets", format!("`{name}` has ports, use it in [[blocks]]"));
                continue;
            }
            parts.push((sheet, None));
        }
        for (i, b) in file.blocks.iter().enumerate() {
            let at = format!("block {}", b.name);
            if b.name.is_empty() || b.name.contains('.') {
                d.error(&at, "a block needs a name without a dot");
                continue;
            }
            if file.blocks[..i].iter().any(|o| o.name == b.name) {
                d.error(&at, "another block here has the same name");
                continue;
            }
            if self.comes_round(&b.of) {
                continue;
            }
            let Some(body) = self.part(&b.of) else {
                d.error(&at, format!("no schematic named `{}`", b.of));
                continue;
            };
            if body.file.ports.is_empty() {
                d.error(&at, format!("`{}` has no `ports`, list it in `sheets` instead", b.of));
                continue;
            }
            let used = b.expand(&body.file, d);
            parts.push((body, Some(used)));
        }
        self.open.pop();

        let parts: Vec<(&SchematicFile, &Inside, Bounds)> = parts
            .iter()
            .map(|(whole, used)| match used {
                Some((file, inside)) => (file, inside, whole.bounds),
                None => (&whole.file, &whole.inside, whole.bounds),
            })
            .collect();
        let mut inside = Inside::default();
        parts.iter().for_each(|(_, own, _)| inside.extend(own, d));
        inside.guard(file, &Inside::default(), d);
        parts.iter().for_each(|(f, own, _)| inside.guard(f, own, d));
        let children: Vec<(&SchematicFile, Bounds)> =
            parts.iter().map(|(f, _, bounds)| (*f, *bounds)).collect();
        let (file, frames) = file.merge(&children, d);
        inside.check_supplies(&file, d);
        Joined { file, frames, inside, bounds: Bounds::EMPTY }
    }

    fn comes_round(&mut self, name: &str) -> bool {
        let at = self.open.iter().position(|n| *n == name);
        self.cut = self.cut.min(at.unwrap_or(usize::MAX));
        at.is_some()
    }

    fn part(&mut self, name: &str) -> Option<Rc<Joined>> {
        if let Some(done) = self.done.get(name) {
            return Some(done.clone());
        }
        let (_, file) = self.all.iter().find(|(_, s)| s.name == name)?;
        let mut quiet = Diags::new(name);
        let cut = std::mem::replace(&mut self.cut, usize::MAX);
        let mut whole = self.join(file, &mut quiet);
        // It lacks something only because of where it was asked for, so it is no good elsewhere.
        let lacking = self.cut < self.open.len();
        self.cut = if lacking { cut.min(self.cut) } else { cut };
        let drawn = if self.routed {
            whole.file.resolve(&self.lib, &mut quiet)
        } else {
            whole.file.resolve_netlist(&self.lib, &mut quiet)
        };
        whole.bounds = drawn.bounds();
        let whole = Rc::new(whole);
        if !lacking {
            self.done.insert(&file.name, whole.clone());
        }
        Some(whole)
    }
}

/// The schematics `file` is made of directly: its sheets and the blocks it uses.
fn children(file: &SchematicFile) -> impl Iterator<Item = &String> {
    file.sheets.iter().chain(file.blocks.iter().map(|b| &b.of))
}

fn includes(file: &SchematicFile, all: &[(PathBuf, SchematicFile)]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut open: Vec<&String> = children(file).collect();
    while let Some(name) = open.pop() {
        if out.contains(name) {
            continue;
        }
        out.push(name.clone());
        open.extend(all.iter().filter(|(_, s)| &s.name == name).flat_map(|(_, s)| children(s)));
    }
    out
}

fn refuse_same_names<T>(entries: &mut [Entry<T>], what: &str) {
    let names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
    for e in entries.iter_mut().filter(|e| names.iter().filter(|n| **n == e.name).count() > 1) {
        let message = format!("another {what} is also named `{}`", e.name);
        push(e, Severity::Error, "name", message);
    }
}

fn tag(mut d: Diags, path: &Path) -> Vec<Diagnostic> {
    for x in &mut d.list {
        x.file = Some(path.to_path_buf());
    }
    d.list
}

#[derive(Default)]
struct Files {
    symbols: Vec<(PathBuf, SymbolFile)>,
    footprints: Vec<(PathBuf, FootprintFile)>,
    schematics: Vec<(PathBuf, SchematicFile)>,
    layouts: Vec<(PathBuf, LayoutFile)>,
    sims: Vec<(PathBuf, SimFile, u64)>,
}

pub struct Geometry {
    pub project: Project,
    pub layouts: Vec<(PathBuf, LayoutFile)>,
    pub sims: Vec<SimFile>,
}

impl Project {
    pub fn load(path: &Path) -> std::io::Result<Project> {
        Self::load_kinds(path, |_| true)
    }

    pub fn load_footprints(path: &Path) -> std::io::Result<Project> {
        Self::load_kinds(path, |k| matches!(k, Kind::Board | Kind::Footprint))
    }

    pub fn load_geometry(path: &Path) -> std::io::Result<Geometry> {
        let (mut p, files) = Self::read(path, |_| true)?;
        for (f, file) in files.footprints {
            let mut d = Diags::new(&file.name);
            let item = file.resolve(&mut d);
            p.footprints.push(Entry { name: item.name.clone(), diags: tag(d, &f), path: f, item });
        }
        for (f, file) in files.symbols {
            let mut d = Diags::new(&file.name);
            let item = file.resolve(&mut d);
            p.symbols.push(Entry { name: item.name.clone(), diags: tag(d, &f), path: f, item });
        }
        p.resolve_schematics(&files.schematics, &files.layouts, false);
        let sims = files.sims.into_iter().map(|(_, s, _)| s).collect();
        Ok(Geometry { project: p, layouts: files.layouts, sims })
    }

    fn read(path: &Path, keep: fn(Kind) -> bool) -> std::io::Result<(Project, Files)> {
        let (root, files) = if crate::vfs::is_dir(path) {
            let mut v = Vec::new();
            walk(path, &mut v)?;
            (path.to_path_buf(), v)
        } else {
            if Kind::of(path).is_none() {
                let [most @ .., last] = Kind::ALL.map(Kind::ext);
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("not a {} or {last} file", most.join(", ")),
                ));
            }
            (path.parent().unwrap_or(Path::new(".")).to_path_buf(), vec![path.to_path_buf()])
        };
        let generation = GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut p = Project { root, generation, ..Default::default() };
        let mut out = Files::default();
        for f in files.into_iter().filter(|f| Kind::of(f).is_some_and(keep)) {
            let src = match crate::vfs::read_to_string(&f) {
                Ok(s) => s,
                Err(e) => {
                    p.fail(&f, "", e.to_string());
                    continue;
                }
            };
            match Kind::of(&f) {
                Some(Kind::Board) => match parse::<BoardFile>(&src) {
                    Ok(b) => {
                        let mut d = Diags::new(&b.name);
                        let item = b.resolve(&mut d);
                        item.check(&mut d);
                        p.boards.push(Entry {
                            name: item.name.clone(),
                            diags: tag(d, &f),
                            path: f,
                            item,
                        });
                    }
                    Err((at, msg)) => p.fail(&f, &at, msg),
                },
                Some(Kind::Symbol) => match parse::<SymbolFile>(&src) {
                    Ok(s) => out.symbols.push((f, s)),
                    Err((at, msg)) => p.fail(&f, &at, msg),
                },
                Some(Kind::Footprint) => match parse::<FootprintFile>(&src) {
                    Ok(s) => out.footprints.push((f, s)),
                    Err((at, msg)) => p.fail(&f, &at, msg),
                },
                Some(Kind::Schematic) => match parse::<SchematicFile>(&src) {
                    Ok(s) => out.schematics.push((f, s)),
                    Err((at, msg)) => p.fail(&f, &at, msg),
                },
                Some(Kind::Layout) => match parse::<LayoutFile>(&src) {
                    Ok(s) => out.layouts.push((f, s)),
                    Err((at, msg)) => p.fail(&f, &at, msg),
                },
                Some(Kind::Sim) => match parse::<SimFile>(&src) {
                    Ok(s) => out.sims.push((f, s, crate::sim::hash(&src))),
                    Err((at, msg)) => p.fail(&f, &at, msg),
                },
                None => {}
            }
        }
        Ok((p, out))
    }

    fn load_kinds(path: &Path, keep: fn(Kind) -> bool) -> std::io::Result<Project> {
        let (mut p, files) = Self::read(path, keep)?;
        let Files {
            symbols: sym_files,
            footprints: fp_files,
            schematics: sch_files,
            layouts: pcb_files,
            sims: mut sim_files,
        } = files;
        for (f, file) in fp_files {
            let mut d = Diags::new(&file.name);
            let item = file.resolve(&mut d);
            p.footprints.push(Entry { name: item.name.clone(), diags: tag(d, &f), path: f, item });
        }
        for (f, file) in sym_files {
            let mut d = Diags::new(&file.name);
            let item = file.resolve(&mut d);
            item.check(&mut d);
            p.symbols.push(Entry { name: item.name.clone(), diags: tag(d, &f), path: f, item });
        }
        p.cross_check();
        p.resolve_schematics(&sch_files, &pcb_files, true);
        p.check_testplans();
        for (f, file) in pcb_files {
            let mut d = Diags::new(&file.name);
            let board = p.pick_board(file.board.as_deref(), &mut d).cloned();
            let sch = p.pick_schematic(file.schematic.as_deref(), &mut d).cloned();
            let (Some(board), Some(schematic)) = (board, sch) else {
                p.failures.extend(tag(d, &f));
                continue;
            };
            let cx = Context {
                dir: f.parent().map(Path::to_path_buf).unwrap_or_default(),
                board: &board,
                schematic: &schematic,
                footprints: p.footprints.iter().map(|e| (e.name.as_str(), &e.item)).collect(),
                heat: crate::place::thermal_heat(sim_files.iter().map(|s| &s.1), &file.name),
            };
            d.list.extend(schematic.alone.iter().map(|x| Diagnostic {
                item: file.name.clone(),
                at: format!("schematic {} {}", schematic.name, x.at),
                ..x.clone()
            }));
            let item = file.resolve(&cx, &mut d);
            p.layouts.push(Entry { name: item.name.clone(), diags: tag(d, &f), path: f, item });
        }
        refuse_same_names(&mut p.boards, "board");
        refuse_same_names(&mut p.schematics, "schematic");
        refuse_same_names(&mut p.layouts, "layout");
        p.leave_placed_via_types_to_layouts();
        p.check_footprints();
        let cascade = |f: &SimFile| {
            matches!(
                f.kind,
                Some(
                    crate::sim::SimKind::Cascade
                        | crate::sim::SimKind::Channel
                        | crate::sim::SimKind::Pdn
                )
            )
        };
        sim_files.sort_by_key(|(_, f, _)| cascade(f));
        let layouts_of: Vec<(String, Option<String>)> =
            sim_files.iter().map(|(_, f, _)| (f.name.clone(), f.layout.clone())).collect();
        for (f, file, mut hash) in sim_files {
            let mut d = Diags::new(&file.name);
            if file.kind == Some(crate::sim::SimKind::Circuit) {
                match p.load_circuit(&f, &file, hash, &mut d) {
                    Some(item) => p.sims.push(Entry {
                        name: item.name.clone(),
                        diags: tag(d, &f),
                        path: f,
                        item,
                    }),
                    None => p.failures.extend(tag(d, &f)),
                }
                continue;
            }
            if file.kind == Some(crate::sim::SimKind::Logic) {
                match p.load_logic(&f, &file, hash, &mut d) {
                    Some(item) => p.sims.push(Entry {
                        name: item.name.clone(),
                        diags: tag(d, &f),
                        path: f,
                        item,
                    }),
                    None => p.failures.extend(tag(d, &f)),
                }
                continue;
            }
            let own = if cascade(&file) && file.layout.is_none() {
                layouts_of
                    .iter()
                    .find(|(n, _)| Some(n) == file.board.as_ref())
                    .and_then(|(_, l)| l.clone())
            } else {
                file.layout.clone()
            };
            let layout = match &own {
                Some(n) => p.layouts.iter().find(|l| &l.name == n),
                None => p.layouts.first().filter(|_| p.layouts.len() == 1),
            };
            let Some(layout) = layout else {
                d.error("layout", "name the layout to simulate with `layout`");
                p.failures.extend(tag(d, &f));
                continue;
            };
            let copper = layout.item.copper.clone();
            let board = p.boards.iter().find(|b| b.name == layout.item.board).map(|b| &b.item);
            let mut item = file.resolve(&layout.item, &copper, board, &mut d);
            hash = crate::sim::with_class_supplies(hash, &item);
            if file.kind == Some(crate::sim::SimKind::Cascade) {
                hash = p.check_cascade(&f, &item, hash, &mut d);
            }
            if file.kind == Some(crate::sim::SimKind::Channel) {
                hash = p.check_channel(&f, &item, hash, &mut d);
            }
            if file.kind == Some(crate::sim::SimKind::Pdn) {
                hash = p.check_pdn(&f, &item, hash, &mut d);
            }
            let path = crate::sim::result_path(&f);
            let text = crate::vfs::read_to_string(&path).ok();
            let fdtd = text.as_deref().and_then(|t| serde_json::from_str::<SimResult>(t).ok());
            let maps =
                text.as_deref().and_then(|t| serde_json::from_str::<crate::sim::MapResult>(t).ok());
            let channel = text
                .as_deref()
                .and_then(|t| serde_json::from_str::<crate::sim::ChannelResult>(t).ok());
            let saved_hash = fdtd
                .as_ref()
                .map(|r| r.spec_hash)
                .or(maps.as_ref().map(|r| r.spec_hash))
                .or(channel.as_ref().map(|r| r.spec_hash));
            match saved_hash {
                Some(h) if h == hash => {}
                Some(_) => {
                    d.info(
                        "result",
                        "the spec changed since the last run, the result shown is stale",
                    );
                    item.stale = true;
                }
                None => d.info("result", "not run yet, `agentee sim` runs it"),
            }
            item.copper_then = fdtd
                .as_ref()
                .and_then(|r| r.layout_hash)
                .or(maps.as_ref().and_then(|r| r.layout_hash))
                .or(channel.as_ref().and_then(|r| r.layout_hash));
            item.copper_now = if cascade(&file) {
                p.sims.iter().find(|s| s.name == item.board).and_then(|s| s.item.copper_now)
            } else {
                p.boards
                    .iter()
                    .find(|b| b.name == layout.item.board)
                    .map(|b| crate::sim::copper_hash(&layout.item, &b.item, item.region))
            };
            if item.copper_then.is_some() && item.copper_then != item.copper_now {
                d.info(
                    "result",
                    "the layout changed since the last run, the result shown is stale",
                );
                item.stale = true;
            }
            item.result = fdtd;
            item.maps = maps;
            item.channel = channel;
            p.sims.push(Entry { name: item.name.clone(), diags: tag(d, &f), path: f, item });
        }
        p.measure_interfaces();
        Ok(p)
    }

    fn footprint_board_rules(&self, name: &str) -> Vec<Rules> {
        let short = name.rsplit(':').next().unwrap_or(name);
        let mut users: Vec<Rules> = Vec::new();
        for l in &self.layouts {
            let placed = l.item.parts.iter().any(|pl| {
                let n = pl.footprint_name.as_str();
                n == name || n.rsplit(':').next().unwrap_or(n) == short
            });
            let Some(b) = self.boards.iter().find(|b| b.name == l.item.board) else { continue };
            if placed && !users.contains(&b.item.rules) {
                users.push(b.item.rules.clone());
            }
        }
        users
    }

    fn check_footprints(&mut self) {
        let mut every: Vec<Rules> = Vec::new();
        for b in &self.boards {
            if !every.contains(&b.item.rules) {
                every.push(b.item.rules.clone());
            }
        }
        if every.is_empty() {
            every.push(fab_rules("generic").unwrap());
        }
        for i in 0..self.footprints.len() {
            let users = self.footprint_board_rules(&self.footprints[i].item.name);
            let fp = &self.footprints[i];
            let run = |rules: &Rules| {
                let mut d = Diags::new(&fp.item.name);
                fp.item.check(rules, &mut d);
                tag(d, &fp.path)
            };
            let found: Vec<Diagnostic> = if users.is_empty() {
                every
                    .iter()
                    .map(run)
                    .min_by_key(|l| l.iter().filter(|d| d.severity == Severity::Error).count())
                    .unwrap_or_default()
            } else {
                let mut all: Vec<Diagnostic> = Vec::new();
                for d in users.iter().flat_map(run) {
                    if !all
                        .iter()
                        .any(|x| x.severity == d.severity && x.at == d.at && x.message == d.message)
                    {
                        all.push(d);
                    }
                }
                all
            };
            self.footprints[i].diags.extend(found);
        }
    }

    fn leave_placed_via_types_to_layouts(&mut self) {
        for b in &mut self.boards {
            let placed = |name: &str| {
                self.layouts
                    .iter()
                    .any(|l| l.item.board == b.name && l.item.vias.iter().any(|v| v.name == name))
            };
            let dropped: Vec<(String, String)> = b
                .item
                .vias
                .iter()
                .enumerate()
                .filter(|(_, v)| placed(&v.name))
                .filter_map(|(i, v)| Some((format!("vias[{i}]"), b.item.via_drill_error(v)?)))
                .collect();
            b.diags.retain(|d| !dropped.iter().any(|(at, m)| d.at == *at && d.message == *m));
        }
    }

    fn resolve_schematics(
        &mut self,
        sch_files: &[(PathBuf, SchematicFile)],
        pcb_files: &[(PathBuf, LayoutFile)],
        checked: bool,
    ) {
        let sheet_names: HashSet<&String> = sch_files.iter().flat_map(|(_, s)| &s.sheets).collect();
        let symbols = std::mem::take(&mut self.symbols);
        let footprints = std::mem::take(&mut self.footprints);
        let library = |board: Option<&Board>| Library {
            symbols: symbols.iter().map(|e| (e.name.as_str(), &e.item)).collect(),
            footprints: footprints.iter().map(|e| (e.name.as_str(), &e.item)).collect(),
            netclasses: board.map(|b| b.netclasses.iter().map(|n| n.name.clone()).collect()),
        };
        let mut joiner = Joiner {
            all: sch_files,
            lib: library(None),
            routed: checked,
            open: Vec::new(),
            cut: usize::MAX,
            done: HashMap::new(),
        };
        for (f, file) in sch_files {
            let mut d = Diags::new(&file.name);
            let layout = pcb_files.iter().map(|(_, l)| l).find(|l| match l.schematic.as_deref() {
                Some(n) => n == file.name,
                None => sch_files.len() == 1,
            });
            // A block goes on any board, so it need not name one of several.
            let unnamed = file.board.is_none();
            let anywhere = !file.ports.is_empty() && self.boards.len() > 1;
            let board = if unnamed && (anywhere || self.boards.is_empty()) {
                None
            } else {
                self.pick_board(file.board.as_deref(), &mut d)
            };
            let lib = library(board);
            let Joined { file: whole, frames, inside, .. } = joiner.join(file, &mut d);
            crate::block::check_names(&whole, &mut d);
            let includes = includes(file, sch_files);
            if includes.contains(&file.name) {
                d.error(
                    "name",
                    format!("`{}` includes itself through its sheets or blocks", file.name),
                );
            }
            for (i, port) in file.ports.iter().enumerate() {
                if file.ports[..i].contains(port) {
                    d.error("ports", format!("`{port}` is listed twice"));
                } else if !whole.nets.iter().any(|n| n.name.as_written() == Some(port)) {
                    d.error("ports", format!("no net is named `{port}`"));
                }
            }
            let mut item = if checked {
                let mut item = whole.resolve(&lib, &mut d);
                if let Some(b) = board {
                    item.add_class_rails(b);
                    crate::insulation::check_ratings(&item, b, &mut d);
                }
                let open = if sheet_names.contains(&file.name) {
                    Open::Everything
                } else if file.ports.is_empty() {
                    Open::Nothing
                } else {
                    Open::Ports(&file.ports)
                };
                let part = open != Open::Nothing;
                item.check_as(&lib, &mut d, open, layout.is_some() && !part);
                if let Some(l) = layout.filter(|_| part) {
                    let board =
                        board.or_else(|| self.pick_board(l.board.as_deref(), &mut Diags::new("")));
                    let mut own = Diags::new(&file.name);
                    let lib = library(board);
                    let mut design = whole.resolve_netlist(&lib, &mut own);
                    if let Some(b) = board {
                        design.add_class_rails(b);
                        crate::insulation::check_ratings(&design, b, &mut own);
                    }
                    design.check_as(&lib, &mut own, Open::Nothing, true);
                    let known = |x: &Diagnostic| {
                        d.list.iter().any(|y| y.at == x.at && y.message == x.message)
                    };
                    item.alone = own.list.into_iter().filter(|x| !known(x)).collect();
                }
                item
            } else {
                whole.resolve_netlist(&lib, &mut d)
            };
            item.sheets = frames;
            item.includes = includes;
            item.joins = file.sheets.clone();
            item.uses = file.blocks.iter().map(|b| b.of.clone()).collect();
            item.inside = inside.refs;
            item.parent = sch_files
                .iter()
                .find(|(_, s)| children(s).any(|n| *n == file.name))
                .map(|(_, s)| s.name.clone());
            self.schematics.push(Entry {
                name: item.name.clone(),
                diags: tag(d, f),
                path: f.clone(),
                item,
            });
        }
        drop(joiner);
        self.symbols = symbols;
        self.footprints = footprints;
    }

    fn check_testplans(&mut self) {
        for i in 0..self.schematics.len() {
            let e = &self.schematics[i];
            if e.item.parent.is_some() || crate::testplan::count(&e.item) == 0 {
                continue;
            }
            let disabled = |id: &str| {
                self.boards
                    .iter()
                    .find(|b| Some(&b.name) == e.item.board.as_ref())
                    .is_some_and(|b| !crate::drc::id_enabled(&b.item, id))
            };
            let path = crate::testplan::path_for(&e.path, &e.name);
            let (rule, message) = match crate::vfs::read_to_string(&path) {
                Err(_) => (
                    "testplan-missing",
                    format!(
                        "{} test points and no test plan; `agentee testplan {}` writes {}",
                        crate::testplan::count(&e.item),
                        e.name,
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ),
                ),
                Ok(src) => match crate::testplan::Plan::parse(&src) {
                    Ok(plan) if !plan.is_stale(&e.item) => continue,
                    Ok(_) => (
                        "testplan-stale",
                        format!(
                            "the schematic changed since the test plan was generated; `agentee testplan {}` rewrites it",
                            e.name
                        ),
                    ),
                    Err(m) => ("testplan-stale", format!("the test plan does not parse: {m}")),
                },
            };
            if disabled(rule) {
                continue;
            }
            let mut d = Diags::new(&e.name);
            d.push_rule(Severity::Info, rule, "test plan", message);
            let found = tag(d, &e.path);
            self.schematics[i].diags.extend(found);
        }
    }

    fn measure_interfaces(&mut self) {
        let sims: Vec<crate::interface::Measured> = self
            .sims
            .iter()
            .map(|s| crate::interface::Measured {
                name: &s.name,
                stale: s.item.stale,
                untracked: s.item.copper_then.is_none(),
                fdtd: s.item.result.as_ref(),
                channel: s.item.channel.as_ref(),
                logic: s.item.logic_result.as_ref(),
            })
            .collect();
        let mut found = Vec::new();
        for (i, l) in self.layouts.iter().enumerate() {
            let mut d = Diags::new(l.name.clone());
            for iface in &l.item.interfaces {
                crate::interface::measure(iface, &sims, &mut d);
            }
            found.push((i, tag(d, &l.path)));
        }
        for (i, diags) in found {
            self.layouts[i].diags.extend(diags);
        }
    }

    fn sim_schematic(&self, file: &SimFile, d: &mut Diags) -> Option<&Entry<Schematic>> {
        let tops: Vec<&Entry<Schematic>> =
            self.schematics.iter().filter(|s| s.item.parent.is_none()).collect();
        let sch = match &file.schematic {
            Some(n) => self.schematics.iter().find(|s| &s.name == n),
            None => match tops.as_slice() {
                [one] => Some(*one),
                _ => None,
            },
        };
        if sch.is_none() {
            d.error("schematic", "name the schematic to simulate with `schematic`");
        }
        sch
    }

    fn load_circuit(&self, path: &Path, file: &SimFile, src: u64, d: &mut Diags) -> Option<Sim> {
        let sch = self.sim_schematic(file, d)?;
        let mut item = file.resolve_circuit(&sch.item, d);
        let hash = crate::circuit::circuit_hash(
            src,
            item.circuit.as_ref().map(|c| c.netlist_hash).unwrap_or_default(),
        );
        let text = crate::vfs::read_to_string(&crate::sim::result_path(path)).ok();
        let result = text
            .as_deref()
            .and_then(|t| serde_json::from_str::<crate::circuit::CircuitResult>(t).ok());
        match &result {
            Some(r) if r.spec_hash == hash => {
                for f in &r.failures {
                    d.error("result", f.clone());
                }
            }
            Some(_) => {
                d.info(
                    "result",
                    "the spec or the schematic changed since the last run, the result shown is stale",
                );
                item.stale = true;
            }
            None => d.info("result", "not run yet, `agentee sim` runs it"),
        }
        item.circuit_result = result;
        Some(item)
    }

    fn load_logic(&self, path: &Path, file: &SimFile, src: u64, d: &mut Diags) -> Option<Sim> {
        let sch = self.sim_schematic(file, d)?;
        let mut item = file.resolve_logic(&sch.item, d);
        let hash = crate::logic::logic_hash(
            src,
            item.logic.as_ref().map(|l| l.netlist_hash).unwrap_or_default(),
        );
        let text = crate::vfs::read_to_string(&crate::sim::result_path(path)).ok();
        let result =
            text.as_deref().and_then(|t| serde_json::from_str::<crate::logic::LogicResult>(t).ok());
        match &result {
            Some(r) if r.spec_hash == hash => {
                for f in &r.failures {
                    d.error("result", f.clone());
                }
            }
            Some(_) => {
                d.info(
                    "result",
                    "the spec or the schematic changed since the last run, the result shown is stale",
                );
                item.stale = true;
            }
            None => d.info("result", "not run yet, `agentee sim` runs it"),
        }
        item.logic_result = result;
        Some(item)
    }

    fn check_pdn(&self, path: &Path, sim: &Sim, hash: u64, d: &mut Diags) -> u64 {
        let Some(board) = self.sims.iter().find(|s| s.name == sim.board) else {
            if !sim.board.is_empty() {
                d.error("board", format!("no sim named `{}`", sim.board));
            }
            return hash;
        };
        let Some(r) = &board.item.result else {
            d.error("board", format!("`{}` has not run yet", sim.board));
            return hash;
        };
        let Some(spec) = &sim.pdn else { return hash };
        let mut texts = Vec::new();
        let mut named: Vec<&String> = spec.sinks.iter().collect();
        named.extend(spec.decaps.iter().map(|c| &c.port));
        if let Some(v) = &spec.vrm {
            named.push(&v.0);
        }
        for n in named {
            if !r.ports.contains(n) {
                d.error(
                    "ports",
                    format!(
                        "`{n}` is not a port of {}, there is {}",
                        sim.board,
                        r.ports.join(", ")
                    ),
                );
            }
        }
        if !r.excited.iter().all(|e| *e) {
            d.error("board", format!("`{}` must drive every port (drop `excite`)", sim.board));
        }
        for c in &spec.decaps {
            if let crate::sim::DecapModel::File { path: f, .. } = &c.model {
                match crate::vfs::read_to_string(&path.parent().unwrap_or(Path::new(".")).join(f)) {
                    Ok(t) => texts.push(t),
                    Err(e) => d.error("decaps", format!("cannot read {f}: {e}")),
                }
            }
        }
        if board.item.stale {
            d.warn("board", format!("the result of `{}` is stale", sim.board));
        }
        crate::sim::cascade_hash(hash, r.spec_hash, &texts)
    }

    fn check_channel(&self, path: &Path, sim: &Sim, hash: u64, d: &mut Diags) -> u64 {
        let mut texts = Vec::new();
        if let Some(spec) = &sim.channel_spec {
            for r in [&spec.tx, &spec.rx].into_iter().flatten() {
                let f = path.parent().unwrap_or(Path::new(".")).join(&r.file);
                match crate::vfs::read_to_string(&f) {
                    Ok(t) => match crate::ibis::parse(&t) {
                        Ok(ib) if ib.models.iter().any(|m| m.name == r.model) => texts.push(t),
                        Ok(_) => d.error("ibis", format!("{} has no model {}", r.file, r.model)),
                        Err(e) => d.error("ibis", format!("{}: {e}", r.file)),
                    },
                    Err(e) => d.error("ibis", format!("cannot read {}: {e}", r.file)),
                }
            }
        }
        let Some(board) = self.sims.iter().find(|s| s.name == sim.board) else {
            if !sim.board.is_empty() {
                d.error("board", format!("no sim named `{}`", sim.board));
            }
            return hash;
        };
        let Some(r) = &board.item.result else {
            d.error("board", format!("`{}` has not run yet", sim.board));
            return hash;
        };
        if let Some(spec) = &sim.channel_spec {
            for n in &spec.through {
                if !r.ports.contains(n) {
                    d.error(
                        "through",
                        format!(
                            "`{n}` is not a port of {}, there is {}",
                            sim.board,
                            r.ports.join(", ")
                        ),
                    );
                }
            }
            let drive: Vec<&String> = if spec.differential {
                spec.through[..2].iter().collect()
            } else {
                vec![&spec.through[0]]
            };
            let all = spec.differential;
            for n in drive {
                if let Some(k) = r.ports.iter().position(|x| x == n)
                    && !r.excited[k]
                {
                    d.error("board", format!("`{}` did not drive {n}", sim.board));
                }
            }
            if all && !r.excited.iter().all(|e| *e) {
                d.warn("board", "mixed mode is exact only when every port was driven");
            }
        }
        if board.item.stale {
            d.warn("board", format!("the result of `{}` is stale", sim.board));
        }
        crate::sim::cascade_hash(hash, r.spec_hash, &texts)
    }

    fn check_cascade(&self, path: &Path, sim: &Sim, hash: u64, d: &mut Diags) -> u64 {
        let Some(board) = self.sims.iter().find(|s| s.name == sim.board) else {
            if !sim.board.is_empty() {
                d.error("board", format!("no FDTD sim named `{}`", sim.board));
            }
            return hash;
        };
        if board.item.kind != crate::sim::SimKind::Fdtd {
            d.error("board", format!("`{}` is not an FDTD sim", sim.board));
            return hash;
        }
        let names: Vec<&str> = board.item.ports.iter().map(|p| p.name.as_str()).collect();
        let mut used: Vec<&str> = Vec::new();
        let mut texts = Vec::new();
        for (i, dev) in sim.devices.iter().enumerate() {
            let at = format!("devices[{i}] {}", dev.file);
            let file = path.parent().unwrap_or(Path::new(".")).join(&dev.file);
            let n = crate::rf::ports_from_path(&file);
            match crate::vfs::read_to_string(&file) {
                Err(e) => d.error(&at, format!("cannot read {}: {e}", file.display())),
                Ok(text) => {
                    match n {
                        None => d.error(&at, "name the file .s2p, .s3p and so on"),
                        Some(n) if dev.mount.is_some() && (n != 2 || dev.ports.len() != 1) => d.error(
                            &at,
                            "a mounted part is a .s2p fixture measurement joined to one board port",
                        ),
                        Some(n) if dev.mount.is_none() && n != dev.ports.len() => d.error(
                            &at,
                            format!("the file has {n} ports, `ports` lists {}", dev.ports.len()),
                        ),
                        Some(n) => {
                            if let Err(e) = crate::rf::parse_touchstone(&text, n) {
                                d.error(&at, e);
                            }
                        }
                    }
                    texts.push(text);
                }
            }
            for p in &dev.ports {
                if !names.contains(&p.as_str()) {
                    d.error(&at, format!("`{p}` is not a port of {}", sim.board));
                } else if used.contains(&p.as_str()) {
                    d.error(&at, format!("`{p}` is joined to two devices"));
                }
                used.push(p);
            }
        }
        if used.len() >= names.len() {
            d.error("devices", "every board port is joined to a device, none is left to measure");
        }
        match &board.item.result {
            None => d.error(
                "board",
                format!("`{}` has not run yet, `agentee sim {}` first", sim.board, sim.board),
            ),
            Some(r) => {
                let missing: Vec<&str> = r
                    .ports
                    .iter()
                    .zip(&r.excited)
                    .filter(|(_, e)| !**e)
                    .map(|(n, _)| n.as_str())
                    .collect();
                if !missing.is_empty() {
                    d.error(
                        "board",
                        format!(
                            "`{}` did not excite {}, a cascade needs every port driven (drop `excite`)",
                            sim.board,
                            missing.join(", ")
                        ),
                    );
                }
                if board.item.stale {
                    d.warn("board", format!("the result of `{}` is stale", sim.board));
                }
                return crate::sim::cascade_hash(hash, r.spec_hash, &texts);
            }
        }
        hash
    }

    pub fn pick_board(&self, name: Option<&str>, d: &mut Diags) -> Option<&Board> {
        match name {
            Some(n) => {
                let b = self.boards.iter().find(|b| b.name == n).map(|b| &b.item);
                if b.is_none() {
                    d.error("board", format!("no board named `{n}`"));
                }
                b
            }
            None => match self.boards.as_slice() {
                [one] => Some(&one.item),
                [] => {
                    d.error(
                        "board",
                        "no board in the project, add one with `agentee new board NAME`",
                    );
                    None
                }
                _ => {
                    d.error("board", "several boards in the project, name one with `board`");
                    None
                }
            },
        }
    }

    pub fn pick_schematic(&self, name: Option<&str>, d: &mut Diags) -> Option<&Schematic> {
        let found = match name {
            Some(n) => self.schematics.iter().find(|b| b.name == n).map(|b| &b.item),
            None => match self.schematics.as_slice() {
                [one] => Some(&one.item),
                _ => None,
            },
        };
        if found.is_none() {
            d.error("schematic", "name the schematic this layout places with `schematic`");
        }
        found
    }

    fn fail(&mut self, path: &Path, at: &str, message: String) {
        let item = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.failures.push(Diagnostic {
            severity: Severity::Error,
            file: Some(path.to_path_buf()),
            item,
            at: at.to_string(),
            message,
            rule: None,
        });
    }

    pub fn rules(&self) -> Rules {
        match self.boards.as_slice() {
            [one] => one.item.rules.clone(),
            _ => fab_rules("generic").unwrap(),
        }
    }

    pub fn footprint(&self, name: &str) -> Option<&Entry<Footprint>> {
        let short = name.rsplit(':').next().unwrap_or(name);
        self.footprints.iter().find(|f| f.item.name == name || f.item.name == short)
    }

    /// The files to rewrite when pins of `part` change places in the design `root`.
    pub fn pin_files(&self, root: &str, part: &str) -> Result<Vec<PathBuf>, String> {
        let design = self.design(root);
        if let Some(block) = design.first().and_then(|e| e.item.inside.get(part)) {
            return Err(format!(
                "{part} is inside block {block}; its pins are the same in every use, so change them in the block's own schematic"
            ));
        }
        let find = |name: &str| self.schematics.iter().find(|e| e.name == name);
        for of in self.schematics.iter().flat_map(|e| &e.item.uses) {
            let sheets = find(of).map(|e| &e.item.includes);
            let shared = design.iter().find(|e| {
                sheets.is_some_and(|s| s.contains(&e.name))
                    && e.item.parts.iter().any(|p| p.reference == part)
            });
            if let Some(e) = shared {
                return Err(format!(
                    "{part} is on sheet {}, which is also part of block {of}; its pins would change there too",
                    e.name
                ));
            }
        }
        Ok(design.into_iter().map(|e| e.path.clone()).collect())
    }

    /// The files that hold a design's parts under their references on the board: its schematic and
    /// the sheets it joins. A block's file is not one of them, its references are its own.
    pub fn design_files(&self, root: &str) -> Vec<PathBuf> {
        self.design(root).into_iter().map(|e| e.path.clone()).collect()
    }

    fn design(&self, root: &str) -> Vec<&Entry<Schematic>> {
        let mut names = vec![root];
        let mut out = Vec::new();
        let mut k = 0;
        while k < names.len() {
            if let Some(e) = self.schematics.iter().find(|e| e.name == names[k]) {
                out.push(e);
                for n in &e.item.joins {
                    if !names.contains(&n.as_str()) {
                        names.push(n);
                    }
                }
            }
            k += 1;
        }
        out
    }

    /// The errors that stand between a layout and its fabrication: its own, and those of the
    /// board, schematic, sheets, symbols and footprints it is made of. A footprint is held to the
    /// rules of this layout's board only, whatever other boards of the project make of it.
    pub fn layout_faults(&self, i: usize) -> Vec<String> {
        fn add(out: &mut Vec<String>, whose: &str, d: &Diagnostic) {
            let text = if whose.is_empty() {
                d.message.clone()
            } else {
                format!("{whose}: {}", d.message)
            };
            if d.severity == Severity::Error && !out.contains(&text) {
                out.push(text);
            }
        }
        let l = &self.layouts[i];
        let mut out = Vec::new();
        l.diags.iter().for_each(|d| add(&mut out, "", d));
        let board = self.boards.iter().find(|b| b.name == l.item.board);
        if let Some(b) = board {
            b.diags.iter().for_each(|d| add(&mut out, &format!("board {}", b.name), d));
        }
        if let Some(s) = self.schematics.iter().find(|s| s.name == l.item.schematic) {
            let part_of = |n: &String| *n == s.name || s.item.includes.contains(n);
            for e in self.schematics.iter().filter(|e| part_of(&e.name)) {
                e.diags.iter().for_each(|d| add(&mut out, &format!("schematic {}", e.name), d));
            }
            let used: std::collections::BTreeSet<&str> =
                s.item.parts.iter().map(|p| p.symbol_name.as_str()).collect();
            // A symbol's default footprint does not matter here: the schematic checks each part
            // against the footprint it really has.
            for e in self.symbols.iter().filter(|e| used.contains(e.name.as_str())) {
                let own = e.diags.iter().filter(|d| d.at != "footprint");
                own.for_each(|d| add(&mut out, &format!("symbol {}", e.name), d));
            }
        }
        let used: std::collections::BTreeSet<&str> =
            l.item.parts.iter().map(|p| p.footprint_name.as_str()).collect();
        for f in used.into_iter().filter_map(|n| self.footprint(n)) {
            let under = |rules: &Rules| {
                let mut d = Diags::new(&f.name);
                f.item.check(rules, &mut d);
                d.list
            };
            let by_some_board: Vec<Diagnostic> =
                self.boards.iter().flat_map(|b| under(&b.item.rules)).collect();
            let whose = format!("footprint {}", f.name);
            let same = |a: &Diagnostic, b: &Diagnostic| a.at == b.at && a.message == b.message;
            for d in f.diags.iter().filter(|d| !by_some_board.iter().any(|x| same(x, d))) {
                add(&mut out, &whose, d);
            }
            for d in board.iter().flat_map(|b| under(&b.item.rules)) {
                add(&mut out, &whose, &d);
            }
        }
        out
    }

    fn cross_check(&mut self) {
        let dupes = |names: Vec<&str>| -> Vec<String> {
            let mut seen = std::collections::HashSet::new();
            names.into_iter().filter(|n| !seen.insert(*n)).map(str::to_string).collect()
        };
        for n in dupes(self.symbols.iter().map(|s| s.item.name.as_str()).collect()) {
            for s in self.symbols.iter_mut().filter(|s| s.item.name == n) {
                push(s, Severity::Error, "name", format!("another symbol is also named `{n}`"));
            }
        }
        for n in dupes(self.footprints.iter().map(|s| s.item.name.as_str()).collect()) {
            for s in self.footprints.iter_mut().filter(|s| s.item.name == n) {
                push(s, Severity::Error, "name", format!("another footprint is also named `{n}`"));
            }
        }
        let mut notes = Vec::new();
        for (i, s) in self.symbols.iter().enumerate() {
            let Some(fp_name) = &s.item.footprint else { continue };
            let Some(fp) = self.footprint(fp_name) else {
                notes.push((
                    i,
                    Severity::Warning,
                    format!("footprint `{fp_name}` is not in this project"),
                ));
                continue;
            };
            let pads = fp.item.pad_numbers();
            let mut pins: Vec<&str> = s.item.pins.iter().map(|p| p.number.as_str()).collect();
            pins.sort_by(|a, b| natural_cmp(a, b));
            pins.dedup();
            let missing: Vec<&str> = pins.iter().filter(|n| !pads.contains(n)).copied().collect();
            let unused: Vec<&str> =
                pads.iter().filter(|n| !pins.contains(n) && **n != "MP").copied().collect();
            if !missing.is_empty() {
                notes.push((
                    i,
                    Severity::Error,
                    format!("pins {} have no pad on `{}`", missing.join(", "), fp.item.name),
                ));
            }
            if !unused.is_empty() {
                notes.push((
                    i,
                    Severity::Warning,
                    format!("pads {} on `{}` have no pin", unused.join(", "), fp.item.name),
                ));
            }
        }
        for (i, sev, msg) in notes {
            push(&mut self.symbols[i], sev, "footprint", msg);
        }
    }

    pub fn find(&self, name: &str) -> Option<ItemRef> {
        let (kind, name) = match name.split_once(':') {
            Some((k, n)) => match k {
                "board" => (Some(Kind::Board), n),
                "symbol" | "sym" => (Some(Kind::Symbol), n),
                "footprint" | "fp" => (Some(Kind::Footprint), n),
                "schematic" | "sch" => (Some(Kind::Schematic), n),
                "layout" | "pcb" => (Some(Kind::Layout), n),
                "sim" => (Some(Kind::Sim), n),
                _ => (None, n),
            },
            None => (None, name),
        };
        let refs = self.all_refs();
        let pick = |f: &dyn Fn(&str) -> bool| {
            refs.iter().copied().find(|r| kind.is_none_or(|k| r.kind() == k) && f(self.name_of(*r)))
        };
        pick(&|n| n == name).or_else(|| pick(&|n| n.eq_ignore_ascii_case(name)))
    }

    pub fn name_of(&self, r: ItemRef) -> &str {
        match r {
            ItemRef::Board(i) => &self.boards[i].name,
            ItemRef::Symbol(i) => &self.symbols[i].name,
            ItemRef::Footprint(i) => &self.footprints[i].name,
            ItemRef::Schematic(i) => &self.schematics[i].name,
            ItemRef::Layout(i) => &self.layouts[i].name,
            ItemRef::Sim(i) => &self.sims[i].name,
        }
    }

    pub fn diags_of(&self, r: ItemRef) -> &[Diagnostic] {
        match r {
            ItemRef::Board(i) => &self.boards[i].diags,
            ItemRef::Symbol(i) => &self.symbols[i].diags,
            ItemRef::Footprint(i) => &self.footprints[i].diags,
            ItemRef::Schematic(i) => &self.schematics[i].diags,
            ItemRef::Layout(i) => &self.layouts[i].diags,
            ItemRef::Sim(i) => &self.sims[i].diags,
        }
    }

    pub fn path_of(&self, r: ItemRef) -> &Path {
        match r {
            ItemRef::Board(i) => &self.boards[i].path,
            ItemRef::Symbol(i) => &self.symbols[i].path,
            ItemRef::Footprint(i) => &self.footprints[i].path,
            ItemRef::Schematic(i) => &self.schematics[i].path,
            ItemRef::Layout(i) => &self.layouts[i].path,
            ItemRef::Sim(i) => &self.sims[i].path,
        }
    }

    pub fn all_refs(&self) -> Vec<ItemRef> {
        (0..self.sims.len())
            .map(ItemRef::Sim)
            .chain((0..self.layouts.len()).map(ItemRef::Layout))
            .chain((0..self.schematics.len()).map(ItemRef::Schematic))
            .chain((0..self.boards.len()).map(ItemRef::Board))
            .chain((0..self.symbols.len()).map(ItemRef::Symbol))
            .chain((0..self.footprints.len()).map(ItemRef::Footprint))
            .collect()
    }

    pub fn retain_file(&mut self, file: &Path) {
        self.boards.retain(|e| e.path == file);
        self.symbols.retain(|e| e.path == file);
        self.footprints.retain(|e| e.path == file);
        self.schematics.retain(|e| e.path == file);
        self.layouts.retain(|e| e.path == file);
        self.sims.retain(|e| e.path == file);
        self.failures.retain(|d| d.file.as_deref() == Some(file));
    }

    pub fn diagnostics(&self) -> Vec<&Diagnostic> {
        let mut v: Vec<&Diagnostic> = self.failures.iter().collect();
        for r in self.all_refs() {
            v.extend(self.diags_of(r));
        }
        v
    }

    pub fn count(&self, s: Severity) -> usize {
        self.diagnostics().iter().filter(|d| d.severity == s).count()
    }

    pub fn layout_inputs(&self, i: usize) -> Result<LayoutInputs, String> {
        let entry = &self.layouts[i];
        self.inputs_for(&entry.path, &entry.item.board, &entry.item.schematic)
    }

    pub fn inputs_for(
        &self,
        path: &Path,
        board: &str,
        schematic: &str,
    ) -> Result<LayoutInputs, String> {
        let board = self
            .boards
            .iter()
            .find(|b| b.name == board)
            .ok_or_else(|| format!("no board named `{board}`"))?;
        let schematic = self
            .schematics
            .iter()
            .find(|s| s.name == schematic)
            .ok_or_else(|| format!("no schematic named `{schematic}`"))?;
        Ok(LayoutInputs {
            path: path.to_path_buf(),
            board: board.item.clone(),
            schematic: schematic.item.clone(),
            footprints: self.footprints.iter().map(|e| (e.name.clone(), e.item.clone())).collect(),
            sims: self
                .sims
                .iter()
                .filter_map(|e| crate::vfs::read_to_string(&e.path).ok())
                .filter_map(|src| parse(&src).ok())
                .collect(),
        })
    }

    pub fn relayout(&mut self, i: usize, text: &str) -> Result<(), String> {
        self.layouts[i] = self.layout_inputs(i)?.resolve(text)?;
        self.leave_placed_via_types_to_layouts();
        Ok(())
    }
}

fn push<T>(e: &mut Entry<T>, severity: Severity, at: &str, message: String) {
    let item = e.name.clone();
    e.diags.push(Diagnostic {
        severity,
        file: Some(e.path.clone()),
        item,
        at: at.into(),
        message,
        rule: None,
    });
}

#[derive(Clone)]
pub struct LayoutInputs {
    pub path: PathBuf,
    pub board: Board,
    pub schematic: Schematic,
    pub footprints: Vec<(String, crate::footprint::Footprint)>,
    pub sims: Vec<crate::sim::SimFile>,
}

impl LayoutInputs {
    pub fn resolve(&self, text: &str) -> Result<Entry<crate::layout::Layout>, String> {
        let path = &self.path;
        let file: LayoutFile =
            parse(text).map_err(|(at, m)| format!("{}: {at}: {m}", path.display()))?;
        let cx = Context {
            dir: path.parent().map(Path::to_path_buf).unwrap_or_default(),
            board: &self.board,
            schematic: &self.schematic,
            footprints: self.footprints.iter().map(|(n, f)| (n.as_str(), f)).collect(),
            heat: crate::place::thermal_heat(&self.sims, &file.name),
        };
        let mut d = Diags::new(&file.name);
        let item = file.resolve(&cx, &mut d);
        Ok(Entry { name: item.name.clone(), diags: tag(d, path), path: path.clone(), item })
    }
}
