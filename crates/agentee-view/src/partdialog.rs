use crate::board3d;
use crate::canvas::View;
use crate::paint::{self, Layers, SymbolStyle};
use crate::task::{Step, Task, died};
use agentee_core::diag::Diags;
use agentee_core::footprint::{Footprint, FootprintFile};
use agentee_core::symbol::{Symbol, SymbolFile};
use egui::{Sense, Ui, Vec2};
use egui_bench::prelude::*;
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;

/// What each agentee command printed, in order.
type Replies = Result<Vec<Value>, String>;

fn start(root: &Path, steps: Vec<Vec<String>>, ctx: &egui::Context) -> Task<Replies> {
    let root = root.to_path_buf();
    Task::spawn(ctx, move || run(&root, &steps))
}

/// What a dialog is doing. There is one of these, so it cannot search and write at the same time,
/// and only a finished write has a `T`. A search that fails leaves the last answer as it was.
pub enum Stage<T> {
    Choosing { failed: Option<String> },
    Searching(Task<Replies>),
    Writing(Task<Replies>),
    Done(T),
}

impl<T> Default for Stage<T> {
    fn default() -> Self {
        Stage::Choosing { failed: None }
    }
}

impl<T> Stage<T> {
    fn busy(&self) -> bool {
        matches!(self, Stage::Searching(_) | Stage::Writing(_))
    }

    fn poll(&mut self, search: &mut Search, done: impl FnOnce(Vec<Value>) -> T) {
        *self = match std::mem::take(self) {
            Stage::Searching(task) => match task.poll() {
                Step::Running(task) => Stage::Searching(task),
                Step::Done(Ok(v)) => {
                    search.answer = Answer::read(v.first().unwrap_or(&Value::Null));
                    Stage::default()
                }
                Step::Done(Err(e)) => Stage::Choosing { failed: Some(e) },
                Step::Died => Stage::Choosing { failed: Some(died("search")) },
            },
            Stage::Writing(task) => match task.poll() {
                Step::Running(task) => Stage::Writing(task),
                Step::Done(Ok(v)) => Stage::Done(done(v)),
                Step::Done(Err(e)) => Stage::Choosing { failed: Some(e) },
                Step::Died => Stage::Choosing {
                    failed: Some("writing the part crashed; check it in the library".into()),
                },
            },
            idle => idle,
        };
    }
}

fn run(root: &Path, steps: &[Vec<String>]) -> Result<Vec<Value>, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for args in steps {
        let o = std::process::Command::new(&exe)
            .args(args)
            .arg("-p")
            .arg(root)
            .output()
            .map_err(|e| format!("{}: {e}", exe.display()))?;
        let text = String::from_utf8_lossy(&o.stdout);
        match serde_json::from_str::<Value>(&text) {
            Ok(v) => out.push(v),
            Err(_) if o.status.success() => out.push(Value::String(text.trim().to_string())),
            Err(_) => {
                let err = String::from_utf8_lossy(&o.stderr);
                let err = err.trim().trim_start_matches("error: ");
                return Err(if err.is_empty() { text.trim().to_string() } else { err.to_string() });
            }
        }
    }
    Ok(out)
}

#[derive(Clone, Default)]
pub struct Candidate {
    pub mpn: String,
    pub manufacturer: String,
    pub description: String,
    pub stock: u64,
    pub at: Vec<String>,
    pub datasheet: Option<String>,
    pub price: Option<String>,
}

fn candidates(v: &Value) -> Vec<Candidate> {
    v["candidates"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| Candidate {
            mpn: c["mpn"].as_str().unwrap_or_default().to_string(),
            manufacturer: c["manufacturer"].as_str().unwrap_or_default().to_string(),
            description: c["description"].as_str().unwrap_or_default().to_string(),
            stock: c["stock"].as_u64().unwrap_or(0),
            at: c["at"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str()).map(String::from).collect())
                .unwrap_or_default(),
            datasheet: c["datasheet"].as_str().map(String::from),
            price: c["unit"]
                .as_array()
                .and_then(|u| Some(format!("{:.3} {}", u.first()?.as_f64()?, u.get(1)?.as_str()?))),
        })
        .collect()
}

fn search_steps(query: &str) -> Vec<Vec<String>> {
    let mut args = vec!["library".to_string(), "find".to_string()];
    args.extend(query.split_whitespace().map(String::from));
    args.extend(["--search", "--json", "--limit", "25"].map(String::from));
    vec![args]
}

#[derive(Default)]
pub struct Search {
    pub query: String,
    answer: Answer,
}

#[derive(Default)]
enum Answer {
    #[default]
    NotAsked,
    Found {
        parts: Vec<Candidate>,
        pick: Option<usize>,
        errors: Vec<String>,
    },
}

impl Answer {
    fn read(v: &Value) -> Answer {
        Answer::Found { parts: candidates(v), pick: None, errors: strings(&v["errors"]) }
    }
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|e| e.as_str().map(String::from)).collect()
}

impl Search {
    fn picked(&self) -> Option<&Candidate> {
        match &self.answer {
            Answer::Found { parts, pick, .. } => pick.and_then(|k| parts.get(k)),
            Answer::NotAsked => None,
        }
    }

    fn show<T>(&mut self, ui: &mut Ui, stage: &mut Stage<T>, root: &Path, hint: &str) -> bool {
        let mut picked = false;
        ui.horizontal(|ui| {
            let ready = !stage.busy() && !self.query.trim().is_empty();
            let mut go = false;
            let r = field_then(ui, &mut self.query, hint, 110.0, |ui| {
                go = ui.add(Key::new("search").outline(TRACE).enabled(ready)).clicked();
            });
            let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (go || entered) && ready {
                *stage = Stage::Searching(start(root, search_steps(&self.query), ui.ctx()));
            }
        });
        ui.add_space(6.0);
        if matches!(stage, Stage::Searching(_)) {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(legend("asking Mouser, Farnell and DigiKey"));
            });
            return false;
        }
        let (parts, pick, errors) = match &mut self.answer {
            Answer::NotAsked => return false,
            Answer::Found { parts, pick, errors } => (parts, pick, errors),
        };
        for e in errors.iter() {
            note(ui, e.clone(), WARN);
        }
        if parts.is_empty() {
            note(
                ui,
                "No active part in stock matches. Try the maker's part number or a distributor number.",
                LEGEND,
            );
        }
        egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
            for (k, c) in parts.iter().enumerate() {
                let on = *pick == Some(k);
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
                let p = ui.painter();
                if on {
                    p.rect_filled(rect, 2.0, READOUT.gamma_multiply(0.14));
                    p.rect_stroke(
                        rect,
                        2.0,
                        egui::Stroke::new(1.0, READOUT),
                        egui::StrokeKind::Inside,
                    );
                } else if resp.hovered() {
                    p.rect_filled(rect, 2.0, BAND);
                }
                let left = rect.left() + 10.0;
                p.text(
                    egui::pos2(left, rect.top() + 5.0),
                    egui::Align2::LEFT_TOP,
                    format!("{}  {}", c.mpn, c.manufacturer),
                    egui::FontId::proportional(13.5),
                    if on { READOUT } else { VALUE },
                );
                let right = format!(
                    "{} in stock{}  {}",
                    c.stock,
                    c.price.as_ref().map(|p| format!(", {p}")).unwrap_or_default(),
                    c.at.join(", ")
                );
                p.text(
                    egui::pos2(rect.right() - 10.0, rect.top() + 5.0),
                    egui::Align2::RIGHT_TOP,
                    right,
                    egui::FontId::proportional(12.0),
                    LEGEND,
                );
                p.with_clip_rect(egui::Rect::from_min_max(
                    rect.min,
                    egui::pos2(rect.right() - 10.0, rect.bottom()),
                ))
                .text(
                    egui::pos2(left, rect.bottom() - 5.0),
                    egui::Align2::LEFT_BOTTOM,
                    &c.description,
                    egui::FontId::proportional(12.0),
                    LEGEND,
                );
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    *pick = Some(k);
                    picked = true;
                }
                ui.add_space(2.0);
            }
        });
        picked
    }
}

pub struct FixMatch {
    pub name: String,
    pub current: String,
    pub search: Search,
    stage: Stage<String>,
    /// A write was started, so the library may have changed even if it failed.
    tried: bool,
}

impl FixMatch {
    pub fn new(name: &str, mpn: Option<&str>, maker: Option<&str>, notes: &str) -> FixMatch {
        let distributor_number = notes
            .split_whitespace()
            .map(|w| w.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-'))
            .find(|w| w.ends_with("-ND"))
            .map(String::from);
        let query = distributor_number
            .or_else(|| mpn.filter(|m| !m.is_empty()).map(String::from))
            .unwrap_or_else(|| name.to_string());
        let current = match (maker, mpn) {
            (Some(m), Some(n)) => format!("{m} {n}"),
            (None, Some(n)) => n.to_string(),
            _ => "no part number".to_string(),
        };
        FixMatch {
            name: name.to_string(),
            current,
            search: Search { query, ..Default::default() },
            stage: Stage::default(),
            tried: false,
        }
    }

    /// The dialog searches by itself when it opens, once.
    fn just_opened(&self) -> bool {
        matches!(
            (&self.stage, &self.search.answer),
            (Stage::Choosing { failed: None }, Answer::NotAsked)
        )
    }
}

pub enum Closed {
    Open,
    Cancelled,
    Changed(Option<String>),
}

pub fn fix_match(ctx: &egui::Context, root: &Path, f: &mut FixMatch) -> Closed {
    f.stage.poll(&mut f.search, |v| applied(&v));
    if f.just_opened() {
        f.stage = Stage::Searching(start(root, search_steps(&f.search.query), ctx));
    }
    let mut out = Closed::Open;
    egui::Modal::new(egui::Id::unique("fix-match"))
        .backdrop_color(egui::Color32::from_black_alpha(150))
        .show(ctx, |ui| {
            ui.set_width(720.0);
            modal_title(ui, &format!("Fix the part behind {}", f.name));
            Line::new().legend("now").value(&f.current).show(ui);
            ui.add_space(10.0);
            if let Stage::Done(t) = &f.stage {
                note(ui, t.clone(), OK);
                footer(ui, |ui| {
                    if ui.add(Key::new("done").solid(READOUT).min_width(100.0)).clicked() {
                        out = Closed::Changed(None);
                    }
                });
                return;
            }
            f.search.show(ui, &mut f.stage, root, "part number, distributor number or words");
            if let Stage::Choosing { failed: Some(e) } = &f.stage {
                ui.add_space(6.0);
                note(ui, e.clone(), FAULT);
            }
            if matches!(f.stage, Stage::Writing(_)) {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    Line::new()
                        .note("writing the part, checking stock, fetching its datasheet and model")
                        .show(ui);
                });
            }
            footer(ui, |ui| {
                let busy = f.stage.busy();
                let label = match f.search.picked() {
                    Some(c) => format!("use {} {}", c.manufacturer, c.mpn),
                    None => "pick a part above".to_string(),
                };
                let apply = Key::new(label)
                    .solid(READOUT)
                    .min_width(100.0)
                    .enabled(f.search.picked().is_some() && !busy);
                if ui.add(apply).clicked()
                    && let Some(c) = f.search.picked().cloned()
                {
                    let mut set = vec!["library", "set", &f.name, "--mpn", &c.mpn]
                        .into_iter()
                        .map(String::from)
                        .collect::<Vec<_>>();
                    if !c.manufacturer.is_empty() {
                        set.extend(["--manufacturer".to_string(), c.manufacturer.clone()]);
                    }
                    let refresh = vec!["library".into(), "refresh".into(), f.name.clone()];
                    let fill = vec!["library".into(), "fill".into(), f.name.clone()];
                    f.stage = Stage::Writing(start(root, vec![set, refresh, fill], ui.ctx()));
                    f.tried = true;
                }
                if ui
                    .add(Key::new("cancel").outline(VALUE).min_width(100.0).enabled(!busy))
                    .clicked()
                {
                    out = if f.tried { Closed::Changed(None) } else { Closed::Cancelled };
                }
            });
        });
    out
}

fn applied(steps: &[Value]) -> String {
    let fill = steps.last().cloned().unwrap_or(Value::Null);
    let filled: Vec<String> = fill["filled"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|x| x["filled"].as_array().cloned().unwrap_or_default())
        .filter_map(|x| x.as_str().map(String::from))
        .collect();
    let missing: Vec<String> = fill["still_missing"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|x| x["missing"].as_array().cloned().unwrap_or_default())
        .filter_map(|x| x.as_str().map(String::from))
        .collect();
    let mut t = "Part number updated and stock checked.".to_string();
    if !filled.is_empty() {
        t += &format!(" Added its {}.", filled.join(" and "));
    }
    if !missing.is_empty() {
        t += &format!(" Still no {}.", missing.join(" or "));
    }
    t
}

#[derive(Default)]
pub struct AddPart {
    pub search: Search,
    pub mpn: String,
    pub name: String,
    pub role: String,
    pub manufacturer: String,
    pub value: String,
    pub rating: String,
    pub notes: String,
    pub symbol: String,
    pub footprint: String,
    pub model: String,
    pub datasheet: String,
    stage: Stage<Added>,
    assets: [AssetSearch; 4],
    preview: Preview,
}

struct Added {
    name: Option<String>,
    notes: Vec<String>,
}

impl Added {
    fn read(v: &[Value]) -> Added {
        let v = v.first().unwrap_or(&Value::Null);
        Added { name: v["added"]["name"].as_str().map(String::from), notes: strings(&v["notes"]) }
    }
}

fn row(ui: &mut Ui, label: &str, text: &mut String, hint: &str) {
    egui_bench::form::row(ui, label, |ui| {
        field(ui, text, hint);
    });
}

#[derive(Clone)]
struct Pick {
    source: String,
    id: String,
    title: String,
    detail: String,
}

struct Found {
    query: String,
    hits: Vec<Pick>,
    errors: Vec<String>,
}

#[derive(Default)]
enum Assets {
    #[default]
    Closed,
    Searching(String, Task<Replies>),
    Failed(String),
    Found(Found),
}

impl Assets {
    fn poll(&mut self) {
        *self = match std::mem::take(self) {
            Assets::Searching(query, task) => match task.poll() {
                Step::Running(task) => Assets::Searching(query, task),
                Step::Done(Ok(v)) => {
                    Assets::Found(take_found(v.first().unwrap_or(&Value::Null), &query))
                }
                Step::Done(Err(e)) => Assets::Failed(e),
                Step::Died => Assets::Failed(died("search")),
            },
            settled => settled,
        };
    }
}

#[derive(Default)]
struct AssetSearch {
    assets: Assets,
    hover: Option<String>,
}

/// Something read in the background, kept with the name it was read by, so that what is shown is
/// always what was asked for.
#[derive(Default)]
enum Loader<T> {
    #[default]
    Empty,
    Loading(String, Task<Result<T, String>>),
    Loaded(String, Result<T, String>),
}

impl<T: Send + 'static> Loader<T> {
    fn want(
        &mut self,
        spec: &str,
        ctx: &egui::Context,
        load: fn(&str) -> Result<T, String>,
    ) -> Option<&Result<T, String>> {
        *self = match std::mem::replace(self, Loader::Empty) {
            Loader::Loading(of, task) if of == spec => match task.poll() {
                Step::Running(task) => Loader::Loading(of, task),
                Step::Done(r) => Loader::Loaded(of, r),
                Step::Died => {
                    let e = format!("{of}: reading it crashed");
                    Loader::Loaded(of, Err(e))
                }
            },
            Loader::Loaded(of, r) if of == spec => Loader::Loaded(of, r),
            _ if spec.is_empty() => Loader::Empty,
            _ => {
                let of = spec.to_string();
                Loader::Loading(spec.to_string(), Task::spawn(ctx, move || load(&of)))
            }
        };
        match self {
            Loader::Loaded(_, r) => Some(r),
            Loader::Empty | Loader::Loading(..) => None,
        }
    }
}

trait ClonedRef<T> {
    fn cloned_ref(self) -> Option<T>;
}

impl<T: Clone> ClonedRef<T> for Option<&Result<T, String>> {
    fn cloned_ref(self) -> Option<T> {
        self.and_then(|r| r.as_ref().ok()).cloned()
    }
}

impl<T> Loader<T> {
    fn error(&self) -> Option<String> {
        match self {
            Loader::Loaded(_, Err(e)) => Some(e.clone()),
            _ => None,
        }
    }

    fn loading(&self) -> bool {
        matches!(self, Loader::Loading(..))
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
enum PreviewTab {
    #[default]
    Footprint,
    Model,
    Symbol,
}

#[derive(Default)]
struct Preview {
    tab: PreviewTab,
    symbol: Loader<Symbol>,
    footprint: Loader<Footprint>,
    sym_view: View,
    fp_view: View,
    scene: Option<(u64, String, Arc<board3d::Scene>)>,
    orbit: board3d::State,
}

fn load_symbol(spec: &str) -> Result<Symbol, String> {
    let file: SymbolFile = if spec.ends_with(".sym.toml") {
        let text = std::fs::read_to_string(spec).map_err(|e| format!("{spec}: {e}"))?;
        agentee_core::project::parse(&text).map_err(|e| format!("{spec}: {}", e.1))?
    } else if spec.contains(':') {
        agentee_kicad::import_symbol(spec)?
    } else {
        return Err(format!("{spec}: a project symbol has no preview until it is added"));
    };
    let name = file.name.clone();
    Ok(file.resolve(&mut Diags::new(&name)))
}

fn load_footprint(spec: &str) -> Result<Footprint, String> {
    let file: FootprintFile = if spec.ends_with(".fp.toml") {
        let text = std::fs::read_to_string(spec).map_err(|e| format!("{spec}: {e}"))?;
        agentee_core::project::parse(&text).map_err(|e| format!("{spec}: {}", e.1))?
    } else if spec.contains(':') || spec.ends_with(".kicad_mod") {
        agentee_kicad::import_footprint(spec)?
    } else {
        return Err(format!("{spec}: a project footprint has no preview until it is added"));
    };
    let name = file.name.clone();
    let mut fp = file.resolve(&mut Diags::new(&name));
    fp.graphics.retain(|g| !matches!(g.shape, agentee_core::graphic::Shape::Text { .. }));
    Ok(fp)
}

const LABEL_W: f32 = 112.0;

const ASSETS: [&str; 4] = ["symbol", "footprint", "model", "datasheet"];

fn asset_steps(asset: &str, query: &str) -> Vec<Vec<String>> {
    let mut a = vec!["library".to_string(), "assets".to_string(), asset.to_string()];
    a.extend(query.split_whitespace().map(String::from));
    a.extend(["--json", "--limit", "20"].map(String::from));
    vec![a]
}

fn take_found(v: &Value, query: &str) -> Found {
    let text = |h: &Value, k: &str| h[k].as_str().unwrap_or_default().to_string();
    Found {
        query: query.to_string(),
        hits: v["hits"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|h| Pick {
                source: text(h, "source"),
                id: text(h, "id"),
                title: text(h, "title"),
                detail: text(h, "detail"),
            })
            .collect(),
        errors: strings(&v["errors"]),
    }
}

fn asset_row(
    ui: &mut Ui,
    label: &str,
    asset: &'static str,
    text: &mut String,
    hint: &str,
    fallback: &str,
    search: &mut AssetSearch,
    root: &Path,
) {
    let query =
        if text.trim().is_empty() { fallback.trim().to_string() } else { text.trim().to_string() };
    let busy = matches!(search.assets, Assets::Searching(..));
    let ready = !query.is_empty() && !busy;
    let mut go = false;
    ui.horizontal(|ui| {
        ui.add_sized(Vec2::new(LABEL_W, 30.0), egui::Label::new(legend(label)));
        let mut clicked = false;
        let r = field_then(ui, text, hint, 110.0, |ui| {
            clicked = ui.add(Key::new("search").outline(TRACE).enabled(ready)).clicked();
            if busy {
                ui.spinner();
            }
        });
        let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        go = (clicked || entered) && ready;
    });
    if go {
        let q = if text.trim().is_empty() {
            fallback.trim().to_string()
        } else {
            text.trim().to_string()
        };
        let task = start(root, asset_steps(asset, &q), ui.ctx());
        search.assets = Assets::Searching(q, task);
    }
    search.hover = None;
    let pick = match &search.assets {
        Assets::Closed | Assets::Searching(..) => None,
        Assets::Failed(e) => {
            ui.horizontal(|ui| {
                ui.add_space(LABEL_W + 8.0);
                note(ui, e.clone(), FAULT);
            });
            None
        }
        Assets::Found(found) => results(ui, found, text, asset, &mut search.hover),
    };
    if let Some(p) = pick {
        *text = p.id;
        search.assets = Assets::Closed;
    }
}

fn results(
    ui: &mut Ui,
    found: &Found,
    current: &str,
    asset: &str,
    hover: &mut Option<String>,
) -> Option<Pick> {
    let mut pick = None;
    egui::Frame::NONE
        .inner_margin(egui::Margin { left: LABEL_W as i8 + 8, ..Default::default() })
        .show(ui, |ui| {
            for e in &found.errors {
                note(ui, e.clone(), WARN);
            }
            if found.hits.is_empty() {
                note(
                    ui,
                    format!(
                        "No {asset} found for \"{}\". Try fewer or different words.",
                        found.query
                    ),
                    LEGEND,
                );
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt(asset)
                .min_scrolled_height(280.0)
                .max_height(320.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for h in &found.hits {
                        let on = h.id == current;
                        let (rect, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 34.0),
                            Sense::click(),
                        );
                        let p = ui.painter().with_clip_rect(rect);
                        if on {
                            p.rect_filled(rect, 2.0, READOUT.gamma_multiply(0.14));
                        } else if resp.hovered() {
                            p.rect_filled(rect, 2.0, BAND);
                        }
                        let font = egui::FontId::proportional(13.0);
                        p.text(
                            egui::pos2(rect.left() + 8.0, rect.top() + 4.0),
                            egui::Align2::LEFT_TOP,
                            &h.title,
                            font,
                            if on { READOUT } else { VALUE },
                        );
                        p.text(
                            egui::pos2(rect.right() - 8.0, rect.top() + 4.0),
                            egui::Align2::RIGHT_TOP,
                            &h.source,
                            egui::FontId::proportional(11.5),
                            LEGEND,
                        );
                        p.text(
                            egui::pos2(rect.left() + 8.0, rect.bottom() - 4.0),
                            egui::Align2::LEFT_BOTTOM,
                            &h.detail,
                            egui::FontId::proportional(11.5),
                            LEGEND,
                        );
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            if asset == ASSETS[2] {
                                *hover = Some(h.id.clone());
                            }
                        }
                        if resp.clicked() {
                            pick = Some(h.clone());
                        }
                    }
                });
        });
    ui.add_space(4.0);
    pick
}

pub fn add_part(ctx: &egui::Context, root: &Path, roles: &[String], f: &mut AddPart) -> Closed {
    f.stage.poll(&mut f.search, |v| Added::read(&v));
    for search in f.assets.iter_mut() {
        search.assets.poll();
    }
    let mut out = Closed::Open;
    egui::Modal::new(egui::Id::unique("add-part"))
        .backdrop_color(egui::Color32::from_black_alpha(150))
        .show(ctx, |ui| {
        ui.set_width((ctx.content_rect().width() - 120.0).clamp(900.0, 1500.0));
        modal_title(ui, "Add a part to the library");
        if let Stage::Done(added) = &f.stage {
            note(ui, format!("Added {}.", added.name.as_deref().unwrap_or("the part")), OK);
            for n in &added.notes {
                note(ui, n.clone(), LEGEND);
            }
            footer(ui, |ui| {
                if ui.add(Key::new("done").solid(READOUT).min_width(100.0)).clicked() {
                    out = Closed::Changed(added.name.clone());
                }
            });
            return;
        }
        let total = ui.available_width();
        let height = (ctx.content_rect().height() - 220.0).clamp(520.0, 860.0);
        let left_w = (total * 0.58).max(520.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical().id_salt("add-part-form").auto_shrink([false, false]).show(ui, |ui| {
                        ui.set_width(left_w - 16.0);
        ui.label(legend("find it at the distributors to fill the part number, or type it in"));
        ui.add_space(4.0);
        if f.search.show(ui, &mut f.stage, root, "part number, distributor number or words")
            && let Some(c) = f.search.picked().cloned()
        {
            f.mpn = c.mpn.clone();
            f.manufacturer = c.manufacturer.clone();
            if f.notes.is_empty() {
                f.notes = c.description.clone();
            }
            if let Some(d) = c.datasheet {
                f.datasheet = d;
            }
        }
        ui.add_space(10.0);
        row(ui, "part number", &mut f.mpn, "the maker's part number, required");
        row(ui, "maker", &mut f.manufacturer, "who makes it");
        row(ui, "role", &mut f.role, "resistor, capacitor, connector, regulator ..., required");
        if !roles.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(LABEL_W + 8.0);
                for r in roles.iter().take(18) {
                    if chip(ui, r, if *r == f.role { READOUT } else { LEGEND }, *r == f.role)
                        .interact(Sense::click())
                        .clicked()
                    {
                        f.role = r.clone();
                    }
                }
            });
        }
        ui.add_space(6.0);
        let (role, mpn) = (f.role.clone(), f.mpn.clone());
        let [sym, fp, model, sheet] = &mut f.assets;
        asset_row(
            ui,
            "symbol",
            ASSETS[0],
            &mut f.symbol,
            "search symbols, or a .sym.toml file, required",
            &role,
            sym,
            root,
        );
        asset_row(
            ui,
            "footprint",
            ASSETS[1],
            &mut f.footprint,
            "blank: the symbol's. Search footprints",
            &role,
            fp,
            root,
        );
        asset_row(
            ui,
            "3d model",
            ASSETS[2],
            &mut f.model,
            "blank: the footprint's. Search models, or a STEP file, URL or ZIP",
            &mpn,
            model,
            root,
        );
        asset_row(
            ui,
            "datasheet",
            ASSETS[3],
            &mut f.datasheet,
            "blank: the distributors'. Search datasheets, or a URL or PDF",
            &mpn,
            sheet,
            root,
        );
        ui.add_space(4.0);
        egui::CollapsingHeader::new(legend("value, rating, notes and library name"))
            .id_salt("add-part-details")
            .default_open(false)
            .show(ui, |ui| {
                row(ui, "value", &mut f.value, "100n, 10k, red");
                row(ui, "rating", &mut f.rating, "2 A, 100 V");
                row(ui, "notes", &mut f.notes, "what it is for");
                row(ui, "library name", &mut f.name, "default the part number");
            });

                    });
                },
            );
            ui.add_space(10.0);
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| preview_pane(ui, f),
            );
        });
        if let Stage::Choosing { failed: Some(e) } = &f.stage {
            ui.add_space(6.0);
            note(ui, e.clone(), FAULT);
        }
        ui.add_space(10.0);
        let missing: Vec<&str> =
            [("part number", &f.mpn), ("role", &f.role), ("symbol", &f.symbol)]
                .into_iter()
                .filter(|(_, v)| v.trim().is_empty())
                .map(|(k, _)| k)
                .collect();
        if matches!(f.stage, Stage::Writing(_)) {
            ui.horizontal(|ui| {
                ui.spinner();
                Line::new()
                    .note("copying the files, fetching the datasheet, checking stock")
                    .show(ui);
            });
        }
        footer(ui, |ui| {
            let busy = f.stage.busy();
            let add = Key::new("add part")
                .solid(READOUT)
                .min_width(100.0)
                .enabled(missing.is_empty() && !busy);
            let add = ui.add(add);
            let add = if missing.is_empty() {
                add
            } else {
                add.on_disabled_hover_text(format!("give the {}", missing.join(", ")))
            };
            if add.clicked() {
                f.stage = Stage::Writing(start(root, vec![add_args(f)], ui.ctx()));
            }
            if ui.add(Key::new("cancel").outline(VALUE).min_width(100.0).enabled(!busy)).clicked() {
                out = Closed::Cancelled;
            }
        });
    });
    out
}

fn previewing(f: &AddPart) -> String {
    f.symbol.trim().to_string()
}

fn preview_pane(ui: &mut Ui, f: &mut AddPart) {
    let symbol_spec = previewing(f);
    let fp_spec = f.footprint.trim().to_string();
    let model_hover = f.assets[2].hover.clone();
    let ctx = ui.ctx().clone();
    let pv = &mut f.preview;
    let sym = pv.symbol.want(&symbol_spec, &ctx, load_symbol).cloned_ref();
    let fp = pv.footprint.want(&fp_spec, &ctx, load_footprint).cloned_ref();
    let mut options = Vec::new();
    if fp.is_some() || pv.footprint.loading() {
        options.push((PreviewTab::Footprint, "footprint", None));
        options.push((PreviewTab::Model, "3d", None));
    }
    if sym.is_some() || pv.symbol.loading() {
        options.push((PreviewTab::Symbol, "symbol", None));
    }
    if !options.iter().any(|o| o.0 == pv.tab)
        && let Some(o) = options.first()
    {
        pv.tab = o.0;
    }
    if options.is_empty() {
        let note_text = match (pv.symbol.error(), pv.footprint.error()) {
            (Some(e), _) | (_, Some(e)) => e,
            _ => "Search or type a symbol and a footprint to preview the part here.".to_string(),
        };
        let size = ui.available_size();
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(rect, 2.0, WELL);
        ui.painter().rect_stroke(rect, 2.0, egui::Stroke::new(1.0, ETCH), egui::StrokeKind::Inside);
        let galley = ui.painter().layout(
            note_text,
            egui::FontId::proportional(14.0),
            LEGEND,
            rect.width() - 40.0,
        );
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, LEGEND);
        return;
    }
    segments(ui, &mut pv.tab, &options);
    ui.add_space(6.0);
    let height = ui.available_height() - 4.0;
    let size = Vec2::new(ui.available_width(), height.max(200.0));
    ui.allocate_ui(size, |ui| match pv.tab {
        PreviewTab::Footprint => {
            let Some(fp) = &fp else {
                ui.spinner();
                return;
            };
            pv.fp_view.max_fit = 2000.0;
            let (resp, xf) = pv.fp_view.show(ui, &fp.bounds(), 50.0);
            let p = ui.painter_at(xf.rect);
            paint::grid(&p, &xf, 0.5);
            paint::footprint(&p, &xf, fp, &Layers::default(), resp.hover_pos());
            let b = fp.bounds().size();
            p.text(
                xf.rect.left_bottom() + Vec2::new(10.0, -10.0),
                egui::Align2::LEFT_BOTTOM,
                format!("{}, {:.2} x {:.2} mm, {} pads", fp.name, b[0], b[1], fp.pads.len()),
                egui::FontId::proportional(13.0),
                LEGEND,
            );
        }
        PreviewTab::Model => {
            let Some(fp) = &fp else {
                ui.spinner();
                return;
            };
            let generation = agentee_3d::generation();
            let key = format!("{fp_spec}|{}", model_hover.clone().unwrap_or_default());
            let stale = pv
                .scene
                .as_ref()
                .is_none_or(|(g, k, s)| *g != generation || *k != key || s.pending > 0);
            if stale {
                let mut shown = fp.clone();
                if let Some(m) =
                    model_hover.as_deref().or(Some(f.model.trim()).filter(|m| !m.is_empty()))
                    && !m.starts_with("easyeda:")
                {
                    shown.model = Some(m.to_string());
                }
                let scene =
                    board3d::part_scene(&shown, Path::new("."), agentee_3d::Fetch::Background);
                pv.scene = Some((generation, key, Arc::new(scene)));
            }
            if let Some((_, _, scene)) = &pv.scene {
                board3d::show(ui, scene, &mut pv.orbit, true, true);
                if scene.pending > 0 {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(400));
                }
            }
        }
        PreviewTab::Symbol => {
            let Some(s) = &sym else {
                ui.spinner();
                return;
            };
            let padded = crate::pages::symbol_bounds(s, 1);
            pv.sym_view.max_fit = 45.0;
            let (resp, xf) = pv.sym_view.show(ui, &padded, 40.0);
            let p = ui.painter_at(xf.rect);
            paint::grid(&p, &xf, 1.27);
            let style = SymbolStyle {
                show_hidden: false,
                reference: format!("{}?", s.reference),
                value: s.value.clone(),
                dim: false,
                tips: true,
            };
            paint::symbol(&p, &xf, s, 1, &style, resp.hover_pos());
        }
    });
}

fn add_args(f: &AddPart) -> Vec<String> {
    let mut a: Vec<String> = vec!["library".into(), "add".into(), f.mpn.trim().into()];
    let mut opt = |flag: &str, v: &String| {
        if !v.trim().is_empty() {
            a.push(flag.into());
            a.push(v.trim().into());
        }
    };
    opt("--role", &f.role);
    opt("--symbol", &f.symbol);
    opt("--footprint", &f.footprint);
    opt("--model", &f.model);
    opt("--datasheet", &f.datasheet);
    opt("--manufacturer", &f.manufacturer);
    opt("--value", &f.value);
    opt("--rating", &f.rating);
    opt("--notes", &f.notes);
    opt("--name", &f.name);
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::testing::{crash, until};

    #[test]
    fn a_search_that_fails_is_answered_and_not_asked_again() {
        let ctx = egui::Context::default();
        let offline = Task::spawn(&ctx, || Err("offline".to_string()));
        for (task, why) in [(offline, "offline"), (crash(&ctx), "crashed")] {
            let mut f = FixMatch::new("R1", None, None, "");
            f.stage = Stage::Searching(task);
            until(|| {
                f.stage.poll(&mut f.search, |v| applied(&v));
                !f.stage.busy()
            });
            assert!(matches!(&f.stage, Stage::Choosing { failed: Some(e) } if e.contains(why)));
            assert!(!f.just_opened(), "it would search again on every frame");
        }
    }

    #[test]
    fn a_search_that_fails_keeps_the_part_picked_before() {
        let ctx = egui::Context::default();
        let mut f = FixMatch::new("R1", None, None, "");
        assert!(f.just_opened());
        let parts = vec![Candidate { mpn: "RC0402".into(), ..Default::default() }];
        f.search.answer = Answer::Found { parts, pick: Some(0), errors: Vec::new() };
        f.stage = Stage::Searching(crash(&ctx));
        until(|| {
            f.stage.poll(&mut f.search, |v| applied(&v));
            !f.stage.busy()
        });
        assert_eq!(f.search.picked().map(|c| c.mpn.as_str()), Some("RC0402"));
    }

    #[test]
    fn a_write_that_crashes_gives_the_form_back() {
        let ctx = egui::Context::default();
        let mut f = AddPart { stage: Stage::Writing(crash(&ctx)), ..Default::default() };
        until(|| {
            f.stage.poll(&mut f.search, |v| Added::read(&v));
            !f.stage.busy()
        });
        assert!(matches!(&f.stage, Stage::Choosing { failed: Some(e) } if e.contains("crashed")));
    }

    #[test]
    fn a_preview_never_shows_the_part_asked_for_before() {
        let ctx = egui::Context::default();
        let load = |s: &str| if s == "bad" { panic!("asked for") } else { Ok(s.to_string()) };
        let mut l = Loader::<String>::default();
        until(|| l.want("a", &ctx, load).is_some());
        assert_eq!(l.want("a", &ctx, load), Some(&Ok("a".to_string())));
        assert_ne!(l.want("b", &ctx, load), Some(&Ok("a".to_string())));
        until(|| l.want("b", &ctx, load).is_some());
        assert_eq!(l.want("b", &ctx, load), Some(&Ok("b".to_string())));
        until(|| l.want("bad", &ctx, load).is_some());
        assert!(l.error().is_some_and(|e| e.contains("crashed")));
        assert!(l.want("", &ctx, load).is_none());
    }

    #[test]
    fn a_search_reply_reads_into_candidates() {
        let v = serde_json::json!({ "candidates": [{
            "mpn": "150080BS75000", "manufacturer": "Wurth Elektronik",
            "description": "LED 0805 blue", "stock": 1200, "unit": [0.21, "EUR"],
            "at": ["Mouser", "Farnell"], "datasheet": "https://x/150080BS75000.pdf"
        }]});
        let c = &candidates(&v)[0];
        assert_eq!(
            (c.mpn.as_str(), c.stock, c.price.as_deref()),
            ("150080BS75000", 1200, Some("0.210 EUR"))
        );
        assert_eq!(c.at, vec!["Mouser", "Farnell"]);
    }

    #[test]
    fn the_add_form_passes_only_what_is_filled() {
        let f = AddPart {
            mpn: " 150080BS75000 ".into(),
            role: "led".into(),
            symbol: "Device:LED".into(),
            notes: "blue status".into(),
            ..Default::default()
        };
        assert_eq!(
            add_args(&f),
            [
                "library",
                "add",
                "150080BS75000",
                "--role",
                "led",
                "--symbol",
                "Device:LED",
                "--notes",
                "blue status"
            ]
        );
    }

    #[test]
    fn fix_match_searches_the_digikey_number_first() {
        let f = FixMatch::new("LED-Red", Some("73249841"), None, "WURTH (DigiKey 732-4984-1-ND)");
        assert_eq!(f.search.query, "732-4984-1-ND");
        let f = FixMatch::new("LED-Red", Some("73249841"), None, "");
        assert_eq!(f.search.query, "73249841");
    }

    #[test]
    fn an_asset_search_reply_reads_into_picks() {
        let v = serde_json::json!({
            "hits": [{ "source": "KiCad", "id": "Device:D_Zener", "title": "D_Zener", "detail": "Device" }],
            "errors": ["EasyEDA: offline"]
        });
        let f = take_found(&v, "zener");
        assert_eq!((f.hits[0].id.as_str(), f.errors.len()), ("Device:D_Zener", 1));
        assert_eq!(
            asset_steps("model", "zener sod-123")[0],
            ["library", "assets", "model", "zener", "sod-123", "--json", "--limit", "20"]
        );
    }
}
