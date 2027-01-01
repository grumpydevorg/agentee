use crate::pages::{PageState, page};
use agentee_core::Severity;
use agentee_core::project::{ItemRef, Kind, Project};
use egui::{Pos2, Rect, Sense, Stroke, Ui, Vec2};
use egui_bench::prelude::*;
use notify::{RecursiveMode, Watcher};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

fn changes_content(kind: &notify::EventKind) -> bool {
    use notify::EventKind;
    use notify::event::{AccessKind, AccessMode, ModifyKind};
    match kind {
        EventKind::Create(_) | EventKind::Remove(_) => true,
        EventKind::Modify(ModifyKind::Metadata(_)) => false,
        EventKind::Modify(_) => true,
        EventKind::Access(AccessKind::Close(AccessMode::Write)) => true,
        _ => false,
    }
}

type Row = (ItemRef, String, Option<Severity>, Option<f32>, bool);

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Item(Kind),
    Assembly,
    Library,
    TestPlan,
}

const PANELS: [(&str, &str); 3] = [
    ("list", "the list of items on the left"),
    ("details", "the details column on the right"),
    ("checks", "the check results along the bottom"),
];

fn tab_strip(
    ui: &mut Ui,
    current: &mut Tab,
    groups: &[Vec<(Tab, &str, Option<usize>)>],
    panels: &mut [bool; 3],
) {
    const TAB_H: f32 = 24.0;
    const GAP: f32 = 22.0;
    const SEAM: f32 = 40.0;
    const PANELS_W: f32 = 260.0;
    const ROW: f32 = TAB_H + 2.0;
    let width = ui.available_width();
    let origin = ui.cursor().min;
    let right_edge = origin.x + width;
    let mut at = Vec2::ZERO;
    let mut placed = Vec::new();
    let mut seams = Vec::new();
    for (g, group) in groups.iter().enumerate() {
        let mut seam = g > 0;
        for (tab, label, count) in group {
            let on = *current == *tab;
            let mut job = egui::text::LayoutJob::default();
            job.append(
                label,
                0.0,
                egui::TextFormat {
                    font_id: egui::FontId::proportional(14.0),
                    color: if on { VALUE } else { LEGEND },
                    ..Default::default()
                },
            );
            if let Some(n) = count {
                job.append(
                    &n.to_string(),
                    6.0,
                    egui::TextFormat {
                        font_id: egui_bench::theme::figure(11.0),
                        color: if on { READOUT } else { LEGEND.gamma_multiply(0.7) },
                        ..Default::default()
                    },
                );
            }
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            let w = galley.size().x;
            let gap = if std::mem::take(&mut seam) { SEAM - GAP } else { 0.0 };
            if at.x > 0.0 && origin.x + at.x + gap + w > right_edge {
                at = Vec2::new(0.0, at.y + ROW);
            } else if gap > 0.0 {
                seams.push(at + Vec2::new(SEAM / 2.0 - GAP, 0.0));
                at.x += gap;
            }
            placed.push((*tab, *label, galley, at));
            at.x += w + GAP;
        }
    }
    let inline = width - at.x >= PANELS_W;
    let (strip, _) = ui.allocate_exact_size(Vec2::new(width, at.y + ROW), Sense::hover());
    let p = ui.painter().clone();
    for seam in seams {
        let top = strip.min + seam;
        p.line_segment(
            [top + Vec2::new(0.0, 5.0), top + Vec2::new(0.0, TAB_H - 5.0)],
            Stroke::new(1.0, ETCH),
        );
    }
    p.rect_filled(
        Rect::from_min_size(Pos2::new(strip.left(), strip.bottom() - 1.0), Vec2::new(width, 1.0)),
        0.0,
        ETCH,
    );
    for (tab, label, galley, at) in placed {
        let on = *current == tab;
        let min = strip.min + at;
        let w = galley.size().x;
        let hit = Rect::from_min_size(min - Vec2::new(6.0, 0.0), Vec2::new(w + 12.0, TAB_H));
        let r = ui.interact(hit, ui.scope_id().with(("tab", label)), Sense::click());
        if r.hovered() && !on {
            p.rect_filled(hit, 3.0, BAND);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if r.clicked() {
            *current = tab;
        }
        p.galley(min + Vec2::new(0.0, (TAB_H - galley.size().y) / 2.0), galley, VALUE);
        if on {
            p.rect_filled(
                Rect::from_min_size(min + Vec2::new(0.0, TAB_H), Vec2::new(w, 2.0)),
                0.0,
                READOUT,
            );
        }
    }
    let mut toggles = |ui: &mut Ui, order: [usize; 3]| {
        for k in order {
            let (name, what) = PANELS[k];
            let verb = if panels[k] { "hide" } else { "show" };
            if toggle(ui, name, panels[k]).on_hover_text(format!("{verb} {what}")).clicked() {
                panels[k] = !panels[k];
            }
        }
    };
    if inline {
        let mut right = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_max(
                    Pos2::new(strip.left() + at.x, strip.bottom() - ROW),
                    Pos2::new(strip.right(), strip.bottom() - 2.0),
                ))
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        toggles(&mut right, [2, 1, 0]);
        right.label(legend("panels"));
    } else {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(legend("panels"));
            toggles(ui, [0, 1, 2]);
        });
    }
}

enum Leave {
    Quit,
    Open(PathBuf),
    Revision(egui_bench::revision::Revision),
    WorkingCopy,
}

struct Viewing {
    label: String,
    working: PathBuf,
}

const SUFFIXES: [&str; 6] = [
    agentee_core::project::BOARD_EXT,
    agentee_core::project::SYMBOL_EXT,
    agentee_core::project::FOOTPRINT_EXT,
    agentee_core::project::SCHEMATIC_EXT,
    agentee_core::project::LAYOUT_EXT,
    agentee_core::project::SIM_EXT,
];

pub struct App {
    path: PathBuf,
    project: Project,
    error: Option<String>,
    tab: Tab,
    selected: Option<(Kind, String)>,
    /// The file of what is selected, as two can have the same name.
    selected_file: PathBuf,
    assembly: Option<String>,
    show_list: bool,
    list_over: bool,
    library: crate::library::Shelf,
    plan: crate::testplan::State,
    last: std::collections::HashMap<Kind, (PathBuf, String)>,
    guides: std::collections::HashMap<String, crate::assembly::Guide>,
    filter: String,
    st: PageState,
    events: Option<Receiver<()>>,
    _watcher: Option<notify::RecommendedWatcher>,
    dirty: Option<Instant>,
    loading: Option<Receiver<Result<Project, String>>>,
    loaded: Instant,
    progress: std::collections::HashMap<String, agentee_core::sim::SimProgress>,
    polled: Instant,
    ctx: egui::Context,
    leaving: Option<Leave>,
    browser: Option<Browser>,
    history: Option<egui_bench::revision::Picker>,
    revision: Option<Viewing>,
    new_layout: Option<crate::newlayout::Form>,
    pending_select: Option<String>,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext,
        path: PathBuf,
        select: Option<String>,
        view_3d: bool,
        assemble: bool,
    ) -> Self {
        egui_bench::install(&cc.egui_ctx);
        if let Some(state) = &cc.wgpu_render_state {
            egui_bench::viewer3d::install(state);
        }
        let repaint = cc.egui_ctx.clone();
        agentee_3d::set_waker(move || repaint.request_repaint());
        let mut app = App {
            path: PathBuf::new(),
            project: Project::default(),
            error: None,
            tab: Tab::Item(Kind::Symbol),
            selected: None,
            selected_file: PathBuf::new(),
            assembly: None,
            show_list: true,
            list_over: false,
            library: Default::default(),
            plan: Default::default(),
            last: Default::default(),
            guides: Default::default(),
            filter: String::new(),
            st: PageState::default(),
            events: None,
            _watcher: None,
            dirty: None,
            loading: None,
            loaded: Instant::now(),
            progress: Default::default(),
            polled: Instant::now() - Duration::from_secs(5),
            ctx: cc.egui_ctx.clone(),
            leaving: None,
            browser: None,
            history: None,
            revision: None,
            new_layout: None,
            pending_select: None,
        };
        app.st.view_3d = view_3d;
        let tab = match select.as_deref() {
            Some("library") => Some(Tab::Library),
            Some("assembly") => Some(Tab::Assembly),
            Some("test plan") => Some(Tab::TestPlan),
            _ => None,
        };
        let select = select.filter(|_| tab.is_none());
        app.open(path, select.clone());
        if let Some(t) = tab {
            app.tab = t;
        }
        if assemble {
            app.tab = Tab::Assembly;
            app.pending_select = None;
            app.assembly = match (&app.selected, select) {
                (Some((Kind::Layout, name)), Some(_)) => Some(name.clone()),
                (_, Some(n)) => match n.split_once(':') {
                    Some(("board" | "sch" | "schematic", _)) => None,
                    Some((_, name)) => Some(name.to_string()),
                    None => Some(n),
                },
                _ => None,
            };
        }
        app
    }

    fn open(&mut self, path: PathBuf, select: Option<String>) {
        self.path = agentee_core::vfs::canonicalize(&path).unwrap_or(path);
        self.ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
            "agentee - {}",
            self.path.display()
        )));
        self.st = PageState { view_3d: self.st.view_3d, ..PageState::default() };
        self.project = Project::default();
        self.selected = None;
        self.assembly = None;
        self.guides.clear();
        self.plan = Default::default();
        self.filter.clear();
        self.progress.clear();
        self.polled = Instant::now() - Duration::from_secs(5);
        self._watcher = None;
        self.events = None;
        self.dirty = None;
        self.loading = None;
        self.new_layout = None;
        self.pending_select = None;
        self.reload();
        self.watch(self.ctx.clone());
        self.library = Default::default();
        let refs = self.project.all_refs();
        let first = |k: Kind| refs.iter().find(|r| r.kind() == k).copied();
        let pick = match &select {
            Some(n) => self.named(n),
            None => first(Kind::Layout)
                .or_else(|| first(Kind::Schematic))
                .or_else(|| refs.first().copied()),
        };
        match pick {
            Some(r) => self.select(r),
            None => {
                self.tab = Tab::Item(Kind::Layout);
                self.pending_select = select;
            }
        }
    }

    fn show_history(&mut self, ctx: &egui::Context) {
        let Some(h) = &mut self.history else { return };
        let revision = match h.show(ctx) {
            egui_bench::revision::Picked::Browsing => return,
            egui_bench::revision::Picked::Cancelled => None,
            egui_bench::revision::Picked::Revision(r) => Some(r),
        };
        self.history = None;
        if let Some(r) = revision {
            if self.st.dirty() > 0 {
                self.leaving = Some(Leave::Revision(r));
            } else {
                self.view_revision(r);
            }
        }
    }

    fn history_path(&self) -> PathBuf {
        match &self.revision {
            Some(v) => v.working.clone(),
            None => self.path.clone(),
        }
    }

    /// What is selected, or asked for and not there, as `open` takes it.
    fn selection(&self) -> Option<String> {
        let selected = self.selected.as_ref().map(|(k, n)| format!("{}:{n}", k.name()));
        selected.or_else(|| self.pending_select.clone())
    }

    fn view_revision(&mut self, r: egui_bench::revision::Revision) {
        let working = self.history_path();
        match egui_bench::revision::Snapshot::open(&working, &r.sha) {
            Ok(snapshot) => {
                let select = self.selection();
                agentee_core::vfs::set(Some(std::sync::Arc::new(crate::revision::Frozen(
                    snapshot,
                ))));
                self.open(working.clone(), select);
                self.revision = Some(Viewing { label: r.label(), working });
            }
            Err(e) => eprintln!("agentee: revision {}: {e}", r.short),
        }
    }

    fn back_to_working_copy(&mut self) {
        if let Some(v) = self.revision.take() {
            agentee_core::vfs::set(None);
            let select = self.selection();
            self.open(v.working, select);
        }
    }

    fn leave_revision(&mut self) {
        if self.revision.take().is_some() {
            agentee_core::vfs::set(None);
        }
    }

    fn browse(&mut self) {
        let dir = if self.path.is_dir() {
            self.path.clone()
        } else {
            self.path.parent().map(PathBuf::from).unwrap_or_default()
        };
        self.browser = Some(
            Browser::new("open a project folder or file", dir).suffixes(&SUFFIXES).folders(true),
        );
    }

    fn show_browser(&mut self, ctx: &egui::Context) {
        let Some(b) = &mut self.browser else { return };
        let target = match b.show(ctx) {
            Picked::Browsing => return,
            Picked::Cancelled => None,
            Picked::File(p) | Picked::Folder(p) => Some(p),
        };
        self.browser = None;
        match target {
            Some(p) if self.st.dirty() > 0 => self.leaving = Some(Leave::Open(p)),
            Some(p) => {
                self.leave_revision();
                self.open(p, None)
            }
            None => {}
        }
    }

    fn watch(&mut self, ctx: egui::Context) {
        let (tx, rx) = channel();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(e) = res else { return };
            if !changes_content(&e.kind) {
                return;
            }
            if e.paths.iter().any(|p| agentee_3d::is_model(p)) {
                agentee_3d::models_changed();
                ctx.request_repaint();
            }
            if e.paths
                .iter()
                .any(|p| Kind::of(p).is_some() || p.to_string_lossy().ends_with(".result.json"))
            {
                let _ = tx.send(());
                ctx.request_repaint();
            }
        });
        if let Ok(mut w) = watcher {
            let mode = if self.path.is_dir() {
                RecursiveMode::Recursive
            } else {
                RecursiveMode::NonRecursive
            };
            let target = if self.path.is_dir() {
                self.path.clone()
            } else {
                self.path.parent().map(PathBuf::from).unwrap_or_default()
            };
            if w.watch(&target, mode).is_ok() {
                self._watcher = Some(w);
                self.events = Some(rx);
            }
        }
    }

    fn reload(&mut self) {
        self.apply(Project::load(&self.path).map_err(|e| e.to_string()));
    }

    fn apply(&mut self, loaded: Result<Project, String>) {
        match loaded {
            Ok(p) => {
                self.project = p;
                self.error = None;
                self.st.sync(&self.ctx, &self.project);
                self.follow();
                if let Some(n) = self.pending_select.clone()
                    && let Some(r) = self.named(&n)
                {
                    self.select(r);
                }
            }
            Err(e) => self.error = Some(e),
        }
        self.loaded = Instant::now();
    }

    fn reload_in_background(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let (path, ctx) = (self.path.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Project::load(&path).map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
        self.loading = Some(rx);
    }

    /// The item of a name, unless two files have it.
    fn named(&self, name: &str) -> Option<ItemRef> {
        self.project.find(name).filter(|r| self.project.shared_name(*r).is_none())
    }

    fn select(&mut self, r: ItemRef) {
        self.tab = Tab::Item(r.kind());
        self.keep(r);
        self.pending_select = None;
    }

    fn keep(&mut self, r: ItemRef) {
        let (kind, name) = (r.kind(), self.project.name_of(r).to_string());
        self.selected_file = self.project.path_of(r).to_path_buf();
        self.last.insert(kind, (self.selected_file.clone(), name.clone()));
        self.selected = Some((kind, name));
    }

    /// Stays on the selected item when its file has another name in it, or was moved. One that does not open waits.
    fn follow(&mut self) {
        let Some((kind, name)) = &self.selected else { return };
        let failed = |d: &agentee_core::Diagnostic| d.file.as_ref() == Some(&self.selected_file);
        let moved = || match self.project.failures.iter().any(failed) {
            true => None,
            false => self.named(&format!("{}:{name}", kind.name())),
        };
        if let Some(r) = self.current().or_else(moved) {
            self.keep(r);
        }
    }

    fn current(&self) -> Option<ItemRef> {
        let (kind, _) = self.selected.as_ref()?;
        self.project
            .all_refs()
            .into_iter()
            .find(|r| r.kind() == *kind && self.project.path_of(*r) == self.selected_file)
    }

    fn poll_progress(&mut self, ctx: &egui::Context) {
        if self.polled.elapsed() >= Duration::from_millis(500) {
            self.polled = Instant::now();
            self.progress = self
                .project
                .sims
                .iter()
                .filter_map(|e| {
                    agentee_core::sim::SimProgress::load(&e.path).map(|p| (e.name.clone(), p))
                })
                .collect();
        }
        if !self.progress.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.events {
            while rx.try_recv().is_ok() {
                self.dirty = Some(Instant::now());
            }
        }
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(loaded) => {
                    self.loading = None;
                    self.apply(loaded);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.loading = None,
            }
        }
        if let Some(t) = self.dirty {
            let wait = Duration::from_millis(150);
            if t.elapsed() >= wait {
                self.dirty = None;
                self.reload_in_background(ctx);
            } else {
                ctx.request_repaint_after(wait - t.elapsed());
            }
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        let narrow = crate::narrow::narrow(ui.ctx());
        if narrow {
            Line::new().legend("agentee").value(self.path.display().to_string()).elided(ui);
        }
        ui.horizontal_wrapped(|ui| {
            if !narrow {
                Line::new().legend("agentee").value(self.path.display().to_string()).show(ui);
            }
            if toggle(ui, "open", self.browser.is_some())
                .on_hover_text("open another project folder or file, ctrl+O")
                .clicked()
            {
                self.browse();
            }
            if toggle(ui, "history", self.history.is_some())
                .on_hover_text("open the design as it was at an earlier commit, read only")
                .clicked()
            {
                self.history = Some(egui_bench::revision::Picker::new(
                    "open a past revision",
                    &self.history_path(),
                ));
            }
            if self.revision.is_some()
                && toggle(ui, "working copy", false)
                    .on_hover_text("go back to the files on disk")
                    .clicked()
            {
                if self.st.dirty() > 0 {
                    self.leaving = Some(Leave::WorkingCopy);
                } else {
                    self.back_to_working_copy();
                }
            }
            let mut lamps = |ui: &mut Ui| {
                if let Some(v) = &self.revision {
                    lamp(ui, &format!("rev {}", v.label), false, true).on_hover_text(
                        "a checkout of an earlier commit read from git into memory. Nothing is written to disk",
                    );
                }
                let e = self.project.count(Severity::Error);
                let w = self.project.count(Severity::Warning);
                let unsaved = self.st.dirty();
                if unsaved > 0 {
                    lamp(ui, &format!("{unsaved} unsaved"), false, true)
                        .on_hover_text("layouts with edits not written yet, ctrl+S saves");
                }
                lamp(ui, "live", self.events.is_some(), false).on_hover_text(format!(
                    "reloads on save, last {:.0}s ago",
                    self.loaded.elapsed().as_secs_f32()
                ));
                let checks = "show or hide the check results of the selected item";
                let warn = lamp(ui, &format!("{w} warn"), w == 0, false);
                let err = lamp(ui, &format!("{e} err"), e == 0, e > 0);
                if warn.interact(Sense::click()).on_hover_text(checks).clicked()
                    || err.interact(Sense::click()).on_hover_text(checks).clicked()
                {
                    self.st.show_checks = !self.st.show_checks;
                }
            };
            if narrow {
                ui.end_row();
                lamps(ui);
            } else {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), lamps);
            }
        });
        ui.add_space(6.0);
        let p = &self.project;
        let item = |k: Kind, label: &'static str, n: usize| (Tab::Item(k), label, Some(n));
        let groups = [
            vec![
                item(Kind::Schematic, "schematics", p.schematics.len()),
                item(Kind::Layout, "layouts", p.layouts.len()),
                item(Kind::Board, "boards", p.boards.len()),
                item(Kind::Sim, "sims", p.sims.len()),
                item(Kind::Symbol, "symbols", p.symbols.len()),
                item(Kind::Footprint, "footprints", p.footprints.len()),
            ],
            vec![(Tab::Assembly, "assembly", None)],
            vec![(Tab::TestPlan, "test plan", None)],
            vec![(Tab::Library, "library", None)],
        ];
        let mut tab = self.tab;
        let list = if narrow { &mut self.list_over } else { &mut self.show_list };
        let mut panels = [*list, self.st.show_details, self.st.show_checks];
        tab_strip(ui, &mut tab, &groups, &mut panels);
        [*list, self.st.show_details, self.st.show_checks] = panels;
        if tab != self.tab {
            self.switch(tab);
        }
    }

    fn switch(&mut self, tab: Tab) {
        self.pending_select = None;
        self.tab = tab;
        let Tab::Item(kind) = tab else { return };
        if self.selected.as_ref().is_some_and(|(k, _)| *k == kind) {
            return;
        }
        let refs = self.project.all_refs();
        let of_kind = |r: &&ItemRef| r.kind() == kind;
        let last = self.last.get(&kind).cloned();
        if let Some((file, name)) = &last
            && self.project.failures.iter().any(|d| d.file.as_ref() == Some(file))
        {
            self.pending_select = Some(format!("{}:{name}", kind.name()));
            self.selected = None;
            return;
        }
        let of_last = |by: &dyn Fn(ItemRef, &(PathBuf, String)) -> bool| {
            let last = last.as_ref()?;
            refs.iter().filter(of_kind).find(|r| by(**r, last))
        };
        let pick = of_last(&|r, (file, _)| self.project.path_of(r) == file)
            .or_else(|| of_last(&|r, (_, name)| self.project.name_of(r) == name))
            .or_else(|| refs.iter().find(of_kind))
            .copied();
        match pick {
            Some(r) => self.select(r),
            None => self.selected = None,
        }
    }

    fn assembly_list(&mut self, ui: &mut Ui) -> bool {
        ui.label(legend("boards to build"));
        ui.add_space(6.0);
        let current = self.assembly_layout().ok();
        let mut clicked = None;
        for (i, e) in self.project.layouts.iter().enumerate() {
            let resp = crate::pages::list_row(ui, &e.name, current == Some(i));
            let rect = resp.rect;
            if let Some((done, total)) = self.guides.get(&e.name).map(|g| g.progress()) {
                ui.painter().text(
                    Pos2::new(rect.right() - 8.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    format!("{done}/{total}"),
                    egui_bench::theme::figure(11.5),
                    if done == total && total > 0 { OK } else { READOUT },
                );
            }
            if resp.clicked() {
                clicked = Some(e.name.clone());
            }
        }
        let picked = clicked.is_some();
        if let Some(n) = clicked {
            self.assembly = Some(n);
        }
        picked
    }

    fn assembly_layout(&self) -> Result<usize, String> {
        let layouts = &self.project.layouts;
        match self.project.layout(self.assembly.as_deref()) {
            Ok(l) => Ok(layouts.iter().position(|e| e.name == l.name).unwrap_or_default()),
            Err(_) if self.assembly.is_none() && !layouts.is_empty() => {
                Err(crate::pages::pick_hint(&self.project, &[Kind::Layout], true))
            }
            Err(why) => Err(why),
        }
    }

    fn list_page(&mut self, ui: &mut Ui) {
        let picked = egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| self.list(ui))
            .inner;
        if picked {
            self.list_over = false;
        }
    }

    fn list(&mut self, ui: &mut Ui) -> bool {
        let tab = match self.tab {
            Tab::Item(k) => k,
            Tab::Assembly => return self.assembly_list(ui),
            Tab::Library => return crate::library::list(ui, &mut self.library, &self.project),
            Tab::TestPlan => return crate::testplan::list(ui, &mut self.plan, &self.project),
        };
        if tab == Kind::Layout {
            let dir = self.path.is_dir();
            if ui
                .add(Key::new("new layout").outline(VALUE).enabled(dir))
                .on_disabled_hover_text("open a project directory to add files to it")
                .clicked()
            {
                self.new_layout = Some(crate::newlayout::Form::new(&self.project));
            }
            ui.add_space(6.0);
        }
        field(ui, &mut self.filter, "filter");
        ui.add_space(6.0);
        let needle = self.filter.to_lowercase();
        let rows: Vec<Row> = self
            .project
            .all_refs()
            .into_iter()
            .filter(|r| r.kind() == tab)
            .map(|r| {
                let worst = self.project.diags_of(r).iter().map(|d| d.severity).max();
                let name = self.project.name_of(r).to_string();
                let (running, incomplete) = match r {
                    ItemRef::Sim(i) => {
                        let s = &self.project.sims[i].item;
                        (
                            self.progress.get(&name).map(|p| p.fraction()),
                            (s.result.is_none()
                                && s.maps.is_none()
                                && s.channel.is_none()
                                && s.logic_result.is_none()
                                && s.circuit_result.is_none())
                                || s.stale,
                        )
                    }
                    _ => (None, false),
                };
                (r, name, worst, running, incomplete)
            })
            .filter(|(_, n, _, _, _)| needle.is_empty() || n.to_lowercase().contains(&needle))
            .collect();
        let mut rows = rows;
        if tab == Kind::Schematic {
            for row in rows.iter_mut() {
                if let ItemRef::Schematic(i) = row.0
                    && let Some(parent) = &self.project.schematics[i].item.parent
                {
                    row.1 = format!("{parent} \u{203a} {}", row.1);
                }
            }
            rows.sort_by(|a, b| a.1.cmp(&b.1));
        }
        for row in rows.iter_mut() {
            if self.project.shared_name(row.0).is_some() {
                let path = self.project.path_of(row.0);
                let file = path.strip_prefix(&self.project.root).unwrap_or(path);
                row.1 = format!("{} ({})", row.1, file.display());
            }
        }
        let current = self.current();
        let mut clicked = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(
            ui,
            20.0,
            rows.len(),
            |ui, range| {
                for (r, name, worst, running, incomplete) in &rows[range] {
                    let (rect, resp) = ui
                        .allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::click());
                    let on = current == Some(*r);
                    let p = ui.painter();
                    if on {
                        p.rect_filled(rect, 0.0, PANEL);
                        p.rect_filled(
                            Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())),
                            0.0,
                            READOUT,
                        );
                    } else if resp.hovered() {
                        p.rect_filled(rect, 0.0, BAND);
                    }
                    let dot = match (worst, running, incomplete) {
                        (Some(Severity::Error), _, _) => FAULT,
                        (_, Some(_), _) => READOUT,
                        (Some(Severity::Warning), _, _) | (_, _, true) => WARN,
                        _ => OK,
                    };
                    if let Some(f) = running {
                        p.text(
                            Pos2::new(rect.right() - 6.0, rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            format!("{:.0}%", f * 100.0),
                            egui_bench::theme::figure(11.0),
                            READOUT,
                        );
                    }
                    p.circle_filled(Pos2::new(rect.left() + 12.0, rect.center().y), 3.0, dot);
                    let col = if on { VALUE } else { VALUE.gamma_multiply(0.85) };
                    p.with_clip_rect(rect).text(
                        Pos2::new(rect.left() + 22.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        name,
                        egui::FontId::proportional(12.5),
                        col,
                    );
                    if resp.clicked() {
                        clicked = Some(*r);
                    }
                }
            },
        );
        let picked = clicked.is_some();
        if let Some(r) = clicked {
            self.select(r);
        }
        picked
    }

    fn error_toast(&mut self, ctx: &egui::Context) {
        let Some(e) = self.error.clone() else { return };
        if egui_bench::toast::toast(ctx, "error", &e, egui_bench::toast::Tone::Fault) {
            self.error = None;
        }
    }
}

impl App {
    fn guard_close(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && self.st.dirty() > 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.leaving = Some(Leave::Quit);
        }
        if self.leaving.is_none() {
            return;
        }
        let mut close = false;
        egui::Modal::new(egui::Id::unique("unsaved-edits"))
            .backdrop_color(egui::Color32::from_black_alpha(150))
            .show(ctx, |ui| {
                ui.set_width(crate::narrow::modal_width(ui.ctx(), 440.0));
                modal_title(ui, "unsaved layout edits");
                note(
                    ui,
                    format!("{} layouts have edits that are not saved.", self.st.dirty()),
                    VALUE,
                );
                footer(ui, |ui| {
                    let verb = match self.leaving {
                        Some(Leave::Open(_) | Leave::Revision(_) | Leave::WorkingCopy) => "open",
                        _ => "quit",
                    };
                    if ui.add(Key::new(format!("save and {verb}")).solid(READOUT)).clicked() {
                        match self.st.save_all() {
                            Ok(()) => close = true,
                            Err(e) => self.error = Some(e),
                        }
                    }
                    if ui.add(Key::new(format!("{verb} without saving")).solid(FAULT)).clicked() {
                        self.st.editors.clear();
                        close = true;
                    }
                    if ui.add(Key::new("cancel").outline(VALUE)).clicked() {
                        self.leaving = None;
                    }
                });
            });
        if close {
            match self.leaving.take() {
                Some(Leave::Open(p)) => {
                    self.leave_revision();
                    self.open(p, None)
                }
                Some(Leave::Revision(r)) => self.view_revision(r),
                Some(Leave::WorkingCopy) => self.back_to_working_copy(),
                _ => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            }
        }
    }
}

impl App {
    fn assembly_page(&mut self, ui: &mut Ui) {
        let i = match self.assembly_layout() {
            Ok(i) => i,
            Err(why) => return crate::pages::nothing_shown(ui, &why),
        };
        let name = self.project.layouts[i].name.clone();
        let guide = self
            .guides
            .entry(name)
            .or_insert_with(|| crate::assembly::Guide::new(&self.project, i));
        crate::assembly::page(ui, &self.project, i, guide);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _f: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.guard_close(&ctx);
        self.poll(&ctx);
        self.show_browser(&ctx);
        self.show_history(&ctx);
        self.error_toast(&ctx);
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::O)) {
            self.browse();
        }
        if let Some(f) = &mut self.new_layout {
            match crate::newlayout::show(&ctx, &self.project, &self.project.root, f) {
                crate::newlayout::Outcome::Open => {}
                crate::newlayout::Outcome::Cancelled => self.new_layout = None,
                crate::newlayout::Outcome::Created(name) => {
                    self.new_layout = None;
                    self.pending_select = Some(format!("pcb:{name}"));
                    self.dirty = Some(Instant::now());
                }
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F)) && !ctx.egui_wants_keyboard_input() {
            self.st.view.fitted = false;
        }
        egui::Panel::top("header")
            .frame(egui::Frame::NONE.fill(CHASSIS).inner_margin(egui::Margin {
                left: 12,
                right: 12,
                top: 8,
                bottom: 2,
            }))
            .show(ui, |ui| self.header(ui));
        let narrow = crate::narrow::narrow(&ctx);
        if self.show_list && !narrow {
            egui::Panel::left("items")
                .resizable(true)
                .default_size(240.0)
                .min_size(180.0)
                .frame(egui::Frame::NONE.fill(CHASSIS).inner_margin(egui::Margin::symmetric(10, 8)))
                .show(ui, |ui| {
                    self.list(ui);
                });
        }
        let current = self.current();
        self.poll_progress(&ctx);
        self.st.runs.poll();
        if self.st.runs.any() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        self.st.sim_progress = match current {
            Some(r @ ItemRef::Sim(_)) => self.progress.get(self.project.name_of(r)).cloned(),
            _ => None,
        };
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let r = ui.max_rect();
            ui.painter().rect_filled(r, 0.0, CHASSIS);
            ui.painter().line_segment([r.left_top(), r.left_bottom()], Stroke::new(1.0, ETCH));
            if narrow && self.list_over {
                return self.list_page(ui);
            }
            match self.tab {
                Tab::Assembly => return self.assembly_page(ui),
                Tab::Library => {
                    return crate::library::page(
                        ui,
                        &mut self.library,
                        &self.project,
                        self.st.show_details,
                    );
                }
                Tab::TestPlan => {
                    return crate::testplan::page(
                        ui,
                        &mut self.plan,
                        &self.project,
                        self.st.show_details,
                    );
                }
                Tab::Item(_) => {}
            }
            match current {
                Some(item) => page(ui, &self.project, item, &mut self.st),
                None => {
                    if !self.project.failures.is_empty() {
                        egui::Panel::bottom("diagnostics")
                            .resizable(true)
                            .default_size(150.0)
                            .frame(
                                egui::Frame::NONE
                                    .fill(CHASSIS)
                                    .inner_margin(egui::Margin::symmetric(10, 6)),
                            )
                            .show(ui, |ui| {
                                crate::pages::diagnostics(
                                    ui,
                                    &crate::pages::with_failures(&self.project, &[]),
                                    true,
                                )
                            });
                    }
                    let why = match &self.pending_select {
                        Some(n) => {
                            let shared =
                                self.project.find(n).and_then(|r| self.project.shared_name(r));
                            let why = shared.unwrap_or_else(|| format!("`{n}` is not there"));
                            format!("{why}. Pick an item in the list.")
                        }
                        None => "Nothing selected. Pick an item in the list.".to_string(),
                    };
                    crate::pages::nothing_shown(ui, &why);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(shape: &egui::Shape, clip: Rect, out: &mut Vec<(String, Rect, Rect)>) {
        match shape {
            egui::Shape::Text(t) => {
                let rect = t.galley.rect.translate(t.pos.to_vec2());
                out.push((t.galley.text().to_string(), rect, clip));
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, clip, out)),
            _ => {}
        }
    }

    fn run(
        ctx: &egui::Context,
        app: &mut App,
        frame: &mut eframe::Frame,
        width: f32,
        events: Vec<egui::Event>,
    ) -> Vec<(String, Rect, Rect)> {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 844.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| eframe::App::ui(app, ui, frame));
        out.textures_delta.clear();
        let mut seen = Vec::new();
        out.shapes.iter().for_each(|s| texts(&s.shape, s.clip_rect, &mut seen));
        seen
    }

    fn open(dir: &std::path::Path, select: &str) -> (egui::Context, App, eframe::Frame) {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&cc, dir.to_path_buf(), Some(select.to_string()), false, false);
        app.library.global = Some(fixture_library());
        let mut frame = eframe::Frame::_new_kittest();
        for _ in 0..200 {
            run(&ctx, &mut app, &mut frame, 390.0, Vec::new());
            if app.loading.is_none() && !app.project.all_refs().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        (ctx, app, frame)
    }

    fn fixture_library() -> PathBuf {
        static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        DIR.get_or_init(|| {
            let preamp = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/preamp");
            let lib = std::env::temp_dir().join(format!("agentee-phone-{}", std::process::id()));
            let footprint = "C_Rect_L4.6mm_W3.8mm_P2.50mm_MKS02_FKP02.fp.toml";
            for (name, value) in [("C320C104K5R5TA", "100n"), ("CEM-1205-IC", "5 V buzzer")] {
                let part = lib.join(name);
                std::fs::create_dir_all(&part).unwrap();
                let symbol = preamp.join("symbols/C320C104K5R5TA.sym.toml");
                std::fs::copy(symbol, part.join("part.sym.toml")).unwrap();
                let drawing = preamp.join("footprints").join(footprint);
                std::fs::copy(drawing, part.join(footprint)).unwrap();
                let toml = format!(
                    "role = \"capacitor\"\nvalue = \"{value}\"\nmpn = \"{name}\"\n\
                     manufacturer = \"KEMET\"\npreferred = true\n\
                     symbol = \"part.sym.toml\"\nfootprint = \"{footprint}\"\n"
                );
                std::fs::write(part.join("part.toml"), toml).unwrap();
            }
            lib
        })
        .clone()
    }

    fn layout(
        dir: &std::path::Path,
        width: f32,
        select: &str,
        list: bool,
    ) -> Vec<(String, Rect, Rect)> {
        let (ctx, mut app, mut frame) = open(dir, select);
        app.list_over = list;
        let mut seen = Vec::new();
        for _ in 0..3 {
            seen = run(&ctx, &mut app, &mut frame, width, Vec::new());
        }
        seen
    }

    const PAGES: [&str; 9] = [
        "pcb:preamp",
        "sch:preamp",
        "board:preamp",
        "sim:preamp-ac",
        "symbol:1N4148TR",
        "footprint:D_DO-35_SOD27_P7.62mm_Horizontal",
        "assembly",
        "test plan",
        "library",
    ];

    fn dialog(width: f32, mut show: impl FnMut(&egui::Context)) -> Vec<(String, Rect, Rect)> {
        let ctx = egui::Context::default();
        egui_bench::install(&ctx);
        let mut seen = Vec::new();
        for _ in 0..4 {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 844.0));
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| show(ui.ctx()));
            out.textures_delta.clear();
            seen.clear();
            out.shapes.iter().for_each(|s| texts(&s.shape, s.clip_rect, &mut seen));
        }
        seen
    }

    #[test]
    fn every_dialog_fits_a_phone_width() {
        use crate::partdialog::{AddPart, FixMatch, add_part, fix_match};
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/preamp");
        let project = Project::load(&dir).unwrap();
        let mut bad = Vec::new();
        for width in [390.0, 412.0] {
            let mut add = AddPart::default();
            let mut fix = FixMatch::new("R_10k", Some("MFR-25FBF52-10K"), Some("Yageo"), "");
            let mut layout = crate::newlayout::Form::new(&project);
            let dialogs = [
                (
                    "add part",
                    dialog(width, |c| drop(add_part(c, &dir, &["resistor".to_string()], &mut add))),
                ),
                ("fix match", dialog(width, |c| drop(fix_match(c, &dir, &mut fix)))),
                (
                    "new layout",
                    dialog(width, |c| drop(crate::newlayout::show(c, &project, &dir, &mut layout))),
                ),
            ];
            for (name, seen) in dialogs {
                assert!(seen.len() > 3, "{name} drew nothing");
                for (t, r, c) in seen {
                    let shown = r.intersect(c).is_positive();
                    if shown && (r.left() < 0.0 || r.right() > width || r.right() > c.right() + 1.0)
                    {
                        bad.push(format!("{width} {name}: cut {t:?} {r:?} in {c:?}"));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    #[test]
    fn tapping_list_then_an_item_shows_it_on_a_phone() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/preamp");
        let (ctx, mut app, mut frame) = open(&dir, "sch:preamp");
        let tap = |app: &mut App, frame: &mut eframe::Frame, text: &str| {
            let seen = run(&ctx, app, frame, 390.0, Vec::new());
            let at = seen.iter().rfind(|(t, ..)| t == text).expect(text).1.center();
            for pressed in [true, false] {
                let button = egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                };
                run(&ctx, app, frame, 390.0, vec![egui::Event::PointerMoved(at), button]);
            }
        };
        for _ in 0..2 {
            tap(&mut app, &mut frame, "LIST");
            assert!(app.list_over);
            tap(&mut app, &mut frame, "preamp");
            assert!(!app.list_over);
        }
        assert!(app.show_list);
    }

    /// The files of a kind, its own `preamp` and a second one, each there and open, broken or missing. Then what is
    /// meant when none is picked: its own, or a file that has to be fixed first.
    const STATES: [(&str, &str, Option<&str>, &str); 6] = [
        ("opens", "", Some("preamp"), ""),
        ("opens", "opens", None, ""),
        ("broken", "opens", None, "preamp"),
        ("broken", "", None, "preamp"),
        ("opens", "broken", None, "other"),
        ("", "", None, ""),
    ];

    /// A copy of the preamp with its files of a kind in a state. `J2` is a test point, and the other layout has it at
    /// 5.5 mm instead of 3.5.
    fn preamp(kind: Kind, own: &str, other: &str) -> PathBuf {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let k = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("agentee-pick-{}-{k}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let from = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/preamp");
        for sub in ["", "symbols", "footprints"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
            for e in std::fs::read_dir(from.join(sub)).unwrap() {
                let path = e.unwrap().path();
                let name = path.file_name().unwrap().to_str().unwrap();
                if name.ends_with(".toml") && !name.ends_with(".sim.toml") {
                    let src = std::fs::read_to_string(&path).unwrap().replace("J2", "TP9");
                    std::fs::write(dir.join(sub).join(name), src).unwrap();
                }
            }
        }
        let path = |name: &str| dir.join(format!("{name}{}", kind.ext()));
        let src = std::fs::read_to_string(path("preamp")).unwrap();
        std::fs::remove_file(path("preamp")).unwrap();
        let second = src.replacen("name = \"preamp\"", "name = \"other\"", 1).replacen(
            "at = [3.5,",
            "at = [5.5,",
            1,
        );
        for (name, state, src) in [("preamp", own, src), ("other", other, second)] {
            match state {
                "opens" => std::fs::write(path(name), src).unwrap(),
                "broken" => std::fs::write(path(name), src + "\n[broken\n").unwrap(),
                _ => {}
            }
        }
        dir
    }

    struct Opened {
        ctx: egui::Context,
        app: App,
        frame: eframe::Frame,
    }

    impl Opened {
        fn new(dir: &std::path::Path, select: &str) -> Opened {
            let (ctx, mut app, frame) = open(dir, select);
            app.guides.clear();
            app.st.show_details = true;
            Opened { ctx, app, frame }
        }

        /// What the window says, in lower case.
        fn text(&mut self) -> String {
            let mut seen = Vec::new();
            for _ in 0..3 {
                seen = run(&self.ctx, &mut self.app, &mut self.frame, 1400.0, Vec::new());
            }
            let all: Vec<String> = seen.into_iter().map(|(t, ..)| t.to_lowercase()).collect();
            all.join("\n")
        }

        /// Clicks an item in the list on the left.
        fn pick(&mut self, name: &str) {
            let seen = run(&self.ctx, &mut self.app, &mut self.frame, 1400.0, Vec::new());
            let in_list = |r: &Rect| r.left() < 180.0 && r.top() > 60.0;
            let Some((_, at, _)) = seen.iter().find(|(t, r, _)| t == name && in_list(r)) else {
                return;
            };
            let pos = at.center();
            for pressed in [true, false] {
                let button = egui::PointerButton::Primary;
                let modifiers = Default::default();
                let click = egui::Event::PointerButton { pos, button, pressed, modifiers };
                let events = vec![egui::Event::PointerMoved(pos), click];
                run(&self.ctx, &mut self.app, &mut self.frame, 1400.0, events);
            }
        }

        /// The layout of the page that is open, from what the page shows.
        fn layout(&mut self, tab: &str) -> (Option<&'static str>, String) {
            self.app.guides.clear();
            let text = self.text();
            let shows = |name: &str, x: &str| match tab {
                "assembly" => self.app.guides.contains_key(name),
                _ => text.contains(&format!("{x}, 20 mm")),
            };
            let layout =
                [("preamp", "3.5"), ("other", "5.5")].into_iter().find(|(n, x)| shows(n, x));
            (layout.map(|(n, _)| n), text)
        }
    }

    /// The assembly page takes parts off the stock, and the test plan says where to put the probe.
    #[test]
    fn a_page_of_a_layout_shows_no_other_one() {
        let mut wrong = Vec::new();
        for tab in ["assembly", "test plan"] {
            for (own, other, want, broken) in STATES {
                let dir = preamp(Kind::Layout, own, other);
                let mut o = Opened::new(&dir, tab);
                let (got, text) = o.layout(tab);
                let says = broken.is_empty() || text.contains(&format!("{broken}.pcb.toml"));
                if got != want || !says {
                    wrong.push(format!("{tab}, {own:?} and {other:?}: {got:?}, says {says}"));
                }
                // Each one that opens can be picked, and stays the one that is meant when it breaks.
                for (name, state) in [("preamp", own), ("other", other)] {
                    if state != "opens" {
                        continue;
                    }
                    o.pick(name);
                    let (got, _) = o.layout(tab);
                    if got != Some(name) {
                        wrong.push(format!("{tab}, {own:?} and {other:?}, {name} picked: {got:?}"));
                    }
                }
                let last = if other == "opens" { "other" } else { "preamp" };
                let path = dir.join(format!("{last}.pcb.toml"));
                if path.exists() && !(own == "opens" && other.is_empty()) {
                    std::fs::write(&path, "[broken\n").unwrap();
                    o.app.reload();
                    let (got, text) = o.layout(tab);
                    if got.is_some() || !text.contains(&format!("{last}.pcb.toml")) {
                        wrong.push(format!("{tab}, {own:?} and {other:?}, {last} breaks: {got:?}"));
                    }
                }
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
        assert!(wrong.is_empty(), "{} states are wrong\n{}", wrong.len(), wrong.join("\n"));
    }

    #[test]
    fn an_item_that_does_not_open_is_not_swapped_for_another() {
        let mut wrong = Vec::new();
        for kind in [Kind::Board, Kind::Schematic, Kind::Layout] {
            for own in ["broken", ""] {
                let dir = preamp(kind, own, "opens");
                let mut o = Opened::new(&dir, &format!("{}:preamp", kind.name()));
                if let Some(other) = &o.app.selected {
                    wrong.push(format!("{} {own:?}: {other:?}", kind.name()));
                }
                let text = o.text();
                if !text.contains(&format!("{}:preamp", kind.name())) {
                    wrong.push(format!("{} {own:?}: does not say it is missing", kind.name()));
                }
                // It opens as soon as the file does.
                let good = std::fs::read_to_string(dir.join(format!("other{}", kind.ext())));
                let good = good.unwrap().replacen("name = \"other\"", "name = \"preamp\"", 1);
                std::fs::write(dir.join(format!("preamp{}", kind.ext())), good).unwrap();
                o.app.reload();
                if o.app.selected != Some((kind, "preamp".to_string())) {
                    wrong.push(format!("{} {own:?} mended: {:?}", kind.name(), o.app.selected));
                }
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
        assert!(wrong.is_empty(), "{} states are wrong\n{}", wrong.len(), wrong.join("\n"));
    }

    /// `view --assemble` with a layout that does not open, or without one.
    #[test]
    fn assembling_a_layout_that_does_not_open_shows_no_other_one() {
        let dir = preamp(Kind::Layout, "broken", "opens");
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        for select in [Some("pcb:preamp"), Some("PCB:preamp"), None] {
            let app = App::new(&cc, dir.clone(), select.map(String::from), false, true);
            assert_eq!(app.assembly_layout().ok(), None, "{select:?}");
        }
        let gone = preamp(Kind::Layout, "", "opens");
        for select in ["pcb:preamp", "preamp", "preapm", "PCB:preamp"] {
            let app = App::new(&cc, gone.clone(), Some(select.into()), false, true);
            assert_eq!(app.assembly_layout().ok(), None, "{select}");
        }
        let app = App::new(&cc, gone.clone(), Some("sch:preamp".into()), false, true);
        let i = app.assembly_layout().ok().expect("its only layout");
        assert_eq!(app.project.layouts[i].name, "other");
        let _ = std::fs::remove_dir_all(&gone);
        let app = App::new(&cc, dir.clone(), Some("pcb:OTHER".into()), false, true);
        let i = app.assembly_layout().ok().unwrap();
        assert_eq!(app.project.layouts[i].name, "other");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_mended_file_does_not_take_the_user_off_another_page() {
        let dir = preamp(Kind::Layout, "broken", "opens");
        let mend = || {
            let src = std::fs::read_to_string(dir.join("other.pcb.toml")).unwrap();
            let src = src.replacen("name = \"other\"", "name = \"preamp\"", 1);
            std::fs::write(dir.join("preamp.pcb.toml"), src).unwrap();
        };
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        let mut left = App::new(&cc, dir.clone(), Some("pcb:preamp".into()), false, false);
        left.switch(Tab::Assembly);
        let mut assembles = App::new(&cc, dir.clone(), Some("pcb:preamp".into()), false, true);
        mend();
        for app in [&mut left, &mut assembles] {
            app.reload();
            assert!(app.tab == Tab::Assembly);
        }
        let i = assembles.assembly_layout().ok().unwrap();
        assert_eq!(assembles.project.layouts[i].name, "preamp");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn leaving_a_revision_stays_on_the_same_item() {
        let back = |o: &mut Opened, dir: &std::path::Path| {
            o.app.revision = Some(Viewing { label: String::new(), working: dir.to_path_buf() });
            o.app.back_to_working_copy();
        };
        let dir = preamp(Kind::Layout, "opens", "");
        let mut o = Opened::new(&dir, "sch:preamp");
        back(&mut o, &dir);
        assert_eq!(o.app.selected, Some((Kind::Schematic, "preamp".to_string())));
        let _ = std::fs::remove_dir_all(&dir);

        let dir = preamp(Kind::Layout, "broken", "opens");
        let mut o = Opened::new(&dir, "pcb:preamp");
        back(&mut o, &dir);
        assert_eq!(o.app.selected, None);
        assert!(o.text().contains("pcb:preamp"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn another_project_starts_without_the_board_that_was_picked() {
        let dirs = [(); 2].map(|_| preamp(Kind::Layout, "opens", "opens"));
        let mut o = Opened::new(&dirs[0], "test plan");
        o.pick("other");
        assert_eq!(o.layout("test plan").0, Some("other"));
        o.app.open(dirs[1].clone(), None);
        o.app.tab = Tab::TestPlan;
        assert_eq!(o.layout("test plan").0, None);
        dirs.iter().for_each(|d| drop(std::fs::remove_dir_all(d)));
    }

    /// The only layout does not open, so there is none to pick and no way round fixing it.
    #[test]
    fn a_test_plan_offers_no_pick_that_does_not_help() {
        let dir = preamp(Kind::Layout, "broken", "");
        let mut o = Opened::new(&dir, "test plan");
        for _ in 0..2 {
            let text = o.text();
            assert!(text.contains("`preamp.pcb.toml` did not load"), "{text}");
            assert!(!text.contains("pick one") && !text.contains("name one"), "{text}");
            o.pick("preamp");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two layouts named `preamp`, in `other.pcb.toml` and `preamp.pcb.toml`.
    fn copied() -> PathBuf {
        let dir = preamp(Kind::Layout, "opens", "opens");
        let other = dir.join("other.pcb.toml");
        let src = std::fs::read_to_string(&other).unwrap();
        std::fs::write(&other, src.replacen("name = \"other\"", "name = \"preamp\"", 1)).unwrap();
        dir
    }

    /// The page of a layout edits its file.
    #[test]
    fn a_picked_layout_is_not_another_with_its_name() {
        let dir = copied();
        let mut o = Opened::new(&dir, "board:preamp");
        for r in [ItemRef::Layout(0), ItemRef::Layout(1)] {
            o.app.select(r);
            assert_eq!(o.app.current(), Some(r));
            o.app.reload();
            assert_eq!(o.app.current(), Some(r), "after a reload");
            o.app.switch(Tab::Item(Kind::Board));
            o.app.switch(Tab::Item(Kind::Layout));
            assert_eq!(o.app.current(), Some(r), "back on the tab");
        }
        let at = |o: &Opened| o.app.current().map(|r| o.app.project.path_of(r).to_path_buf());
        let file = at(&o).unwrap();
        let src = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, format!("{src}\n[broken\n")).unwrap();
        o.app.reload();
        assert_eq!(at(&o), None, "its file does not open");
        std::fs::write(&file, src).unwrap();
        o.app.reload();
        assert_eq!(at(&o), Some(file));
    }

    #[test]
    fn what_is_selected_follows_its_file_and_then_its_name() {
        let dir = copied();
        let other = dir.join("other.pcb.toml");
        let mut o = Opened::new(&dir, "board:preamp");
        o.app.select(ItemRef::Layout(0));
        o.app.switch(Tab::Assembly);
        let at = |o: &Opened| o.app.current().map(|r| o.app.project.path_of(r).to_path_buf());
        assert!(at(&o).unwrap().ends_with("other.pcb.toml"));

        // A copy gets its own name, and the history opens that one.
        let src = std::fs::read_to_string(&other).unwrap();
        let renamed = src.replacen("name = \"preamp\"", "name = \"second\"", 1);
        std::fs::write(&other, renamed).unwrap();
        o.app.reload();
        assert!(at(&o).unwrap().ends_with("other.pcb.toml"));
        assert_eq!(o.app.selection().as_deref(), Some("layout:second"));

        // The file is moved, and what is in it stays.
        std::fs::rename(&other, dir.join("second.pcb.toml")).unwrap();
        o.app.reload();
        assert!(at(&o).unwrap().ends_with("second.pcb.toml"));
        assert!(o.app.tab == Tab::Assembly, "a reload leaves the tab");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_that_two_layouts_have_opens_once_it_is_the_name_of_one() {
        let dir = copied();
        let mut o = Opened::new(&dir, "pcb:preamp");
        o.app.reload();
        assert_eq!(o.app.current(), None);
        let other = dir.join("other.pcb.toml");
        let src = std::fs::read_to_string(&other).unwrap();
        std::fs::write(&other, src.replacen("name = \"preamp\"", "name = \"other\"", 1)).unwrap();
        o.app.reload();
        let at = o.app.current().map(|r| o.app.project.path_of(r).to_path_buf());
        assert!(at.unwrap().ends_with("preamp.pcb.toml"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Either of them can be the broken one.
    #[test]
    fn a_layout_is_not_opened_for_one_with_its_name_that_is_broken() {
        for broken in ["preamp", "other"] {
            let dir = copied();
            let file = format!("{broken}.pcb.toml");
            let src = std::fs::read_to_string(dir.join(&file)).unwrap();
            std::fs::write(dir.join(&file), src + "\n[broken\n").unwrap();
            let mut o = Opened::new(&dir, "pcb:preamp");
            assert_eq!(o.app.current(), None, "{file}");
            let text = o.text();
            assert!(text.contains(&format!("`{file}` did not load")), "{text}");
            o.app.assembly = Some("preamp".into());
            assert!(o.app.assembly_layout().is_err(), "{file}");
            o.app.select(ItemRef::Layout(0));
            assert_eq!(o.app.current(), Some(ItemRef::Layout(0)), "a click says which one");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_tab_does_not_open_another_item_for_one_that_broke() {
        for other in ["preamp", "other"] {
            let dir = copied();
            edit_name(&dir.join("other.pcb.toml"), other);
            let mut o = Opened::new(&dir, "board:preamp");
            let own = dir.join("preamp.pcb.toml");
            let at = |o: &Opened| o.app.current().map(|r| o.app.project.path_of(r).to_path_buf());
            o.app.select(ItemRef::Layout(1));
            assert_eq!(at(&o), Some(own.clone()));
            o.app.switch(Tab::Item(Kind::Board));
            let src = std::fs::read_to_string(&own).unwrap();
            std::fs::write(&own, format!("{src}\n[broken\n")).unwrap();
            o.app.reload();
            o.app.switch(Tab::Item(Kind::Layout));
            assert_eq!(at(&o), None, "beside `{other}`");
            let text = o.text();
            assert!(text.contains("preamp") && text.contains("pick an item in the list"), "{text}");
            std::fs::write(&own, src).unwrap();
            edit_name(&dir.join("other.pcb.toml"), "other");
            o.app.reload();
            assert_eq!(at(&o), Some(own), "once it is fixed");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    fn edit_name(path: &std::path::Path, name: &str) {
        let src = std::fs::read_to_string(path).unwrap();
        let rest = src.split_once('\n').unwrap().1;
        assert!(src.starts_with("name = "));
        std::fs::write(path, format!("name = \"{name}\"\n{rest}")).unwrap();
    }

    #[test]
    fn a_name_that_two_layouts_have_opens_neither() {
        let dir = copied();
        let mut o = Opened::new(&dir, "pcb:preamp");
        assert_eq!(o.app.current(), None);
        let text = o.text();
        for file in ["other.pcb.toml", "preamp.pcb.toml"] {
            assert!(text.contains(&format!("`{file}`")), "{text}");
            assert!(
                text.contains(&format!("preamp ({file})")),
                "the list tells them apart: {text}"
            );
        }
        o.app.switch(Tab::Assembly);
        o.app.assembly = Some("preamp".into());
        assert!(o.app.assembly_layout().is_err());
    }

    #[test]
    fn a_new_layout_starts_with_the_only_board_and_schematic() {
        use crate::newlayout::{Form, create};
        let mut wrong = Vec::new();
        for kind in [Kind::Board, Kind::Schematic] {
            for (own, other, want, broken) in STATES {
                let dir = preamp(kind, own, other);
                let project = Project::load(&dir).unwrap();
                let mut form = Form::new(&project);
                (form.place, form.name) = (false, "fresh".to_string());
                let got = match kind {
                    Kind::Board => form.board.clone(),
                    _ => form.schematic.clone(),
                };
                let why = create(&project, &dir, &form).err().unwrap_or_default();
                let says = why.contains(&format!("{broken}{}", kind.ext()));
                if got != want.unwrap_or_default()
                    || want.is_some() != why.is_empty()
                    || !(broken.is_empty() || says)
                {
                    let what = kind.name();
                    wrong.push(format!("{what} {own:?} and {other:?}: starts with {got:?}, {why}"));
                }
                if other == "opens" {
                    match kind {
                        Kind::Board => form.board = "other".into(),
                        _ => form.schematic = "other".into(),
                    }
                    let (_, text, _) = create(&project, &dir, &form).unwrap();
                    assert!(text.contains(&format!("{} = \"other\"", kind.name())), "{text}");
                }
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
        assert!(wrong.is_empty(), "{} states are wrong\n{}", wrong.len(), wrong.join("\n"));
    }

    #[test]
    fn every_example_item_fits_a_phone_width() {
        let examples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let mut bad = Vec::new();
        for example in ["lna", "sdr", "logic", "hdi"] {
            let dir = examples.join(example);
            let project = Project::load(&dir).unwrap();
            for r in project.all_refs() {
                if !matches!(r, ItemRef::Sim(_) | ItemRef::Board(_)) {
                    continue;
                }
                let kind = if matches!(r, ItemRef::Sim(_)) { "sim" } else { "board" };
                let select = format!("{kind}:{}", project.name_of(r));
                check(&mut bad, &dir, 390.0, &select, false);
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    #[test]
    fn every_page_fits_a_phone_width() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/preamp");
        let mut bad = Vec::new();
        for width in [390.0, 412.0] {
            for (select, list) in PAGES.iter().flat_map(|p| [(*p, false), (*p, true)]) {
                check(&mut bad, &dir, width, select, list);
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    fn check(bad: &mut Vec<String>, dir: &std::path::Path, width: f32, select: &str, list: bool) {
        let seen = layout(dir, width, select, list);
        assert!(seen.len() > 10, "{select} drew nothing");
        let shown: Vec<(&str, Rect)> = seen
            .iter()
            .filter(|(_, r, c)| r.intersect(*c).is_positive())
            .map(|(t, r, c)| {
                let past_right = r.right() > c.right() + 1.0 && c.right() > width - 16.0;
                let past_left = r.left() < c.left() - 1.0 && c.left() < 16.0;
                if past_right || past_left || c.right() > width + 1.0 {
                    bad.push(format!("{width} {select} {list}: cut {t:?} {r:?} in {c:?}"));
                }
                (t.as_str(), r.intersect(*c).shrink(1.0))
            })
            .collect();
        for (k, (a, ra)) in shown.iter().enumerate() {
            for (b, rb) in &shown[k + 1..] {
                if a != b && ra.intersects(*rb) {
                    bad.push(format!("{width} {select} {list}: {a:?} over {b:?}"));
                }
            }
        }
    }
}

pub fn run(
    path: PathBuf,
    select: Option<String>,
    view_3d: bool,
    assemble: bool,
) -> eframe::Result<()> {
    let title = format!("agentee - {}", path.display());
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1500.0, 950.0])
            .with_title(title.clone())
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png"))
                    .unwrap_or_default(),
            ),
        ..Default::default()
    };
    eframe::run_native(
        &title,
        opts,
        Box::new(move |cc| Ok(Box::new(App::new(cc, path, select, view_3d, assemble)))),
    )
}
