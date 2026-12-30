use crate::edit::{Base, Editor};
use crate::task::{Step, Task, died};
use agentee_core::engine::{PHASES, default_phases};
use agentee_core::project::Project;
use agentee_core::units::{Length, trim};
use agentee_layout::negotiate::RouteResult;
use agentee_layout::pinswap::PinSwap;
use agentee_layout::score::Score;
use agentee_layout::start::Reset;
use agentee_layout::{Event, PhaseReport, Run, RunReport};
use egui::Ui;
use egui_bench::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Instant;
use toml_edit::{Item, Value};

pub const BUSY: &str = "wait for the running job to finish";

/// The one job that may change the document. Its inside is private and only `begin` fills it, so
/// no job can start over another.
#[derive(Default)]
pub(crate) struct Work(Kind);

#[derive(Default)]
enum Kind {
    #[default]
    Idle,
    Route(Task<Result<RouteResult, String>>),
    Place(Placing),
    Engine(Box<Job>),
}

impl Work {
    pub(crate) fn idle(&self) -> bool {
        matches!(self.0, Kind::Idle)
    }

    pub(crate) fn routing(&self) -> bool {
        matches!(self.0, Kind::Route(_))
    }

    /// The result will take the place of the whole document. A route only adds to it.
    pub(crate) fn replaces(&self) -> bool {
        matches!(self.0, Kind::Place(_) | Kind::Engine(_))
    }

    fn begin(&mut self, job: impl FnOnce() -> Kind) -> Result<(), String> {
        if !self.idle() {
            return Err(BUSY.into());
        }
        self.0 = job();
        Ok(())
    }

    /// Lets go of a running route, if there is one.
    pub(crate) fn stop_route(&mut self) -> bool {
        let routing = self.routing();
        if routing {
            self.0 = Kind::Idle;
        }
        routing
    }

    pub(crate) fn route(
        &mut self,
        spawn: impl FnOnce() -> Task<Result<RouteResult, String>>,
    ) -> Result<(), String> {
        self.begin(|| Kind::Route(spawn()))
    }
}

enum Progress {
    Start(String),
    Done(PhaseReport),
}

struct Placing {
    task: Task<Result<String, String>>,
    started: Instant,
    base: Base,
}

struct Job {
    task: Task<Result<RunReport, String>>,
    progress: mpsc::Receiver<Progress>,
    stop: Arc<AtomicBool>,
    started: Instant,
    phase: Option<(String, Instant)>,
    done: Vec<PhaseReport>,
    base: Base,
}

struct Last {
    phases: Vec<PhaseReport>,
    score: Score,
    skipped: Vec<String>,
    seconds: f32,
}

/// The pin swap of one part, from the search to the written schematic.
#[derive(Default)]
enum Swap {
    #[default]
    None,
    Searching(String, Task<Result<PinSwap, String>>),
    Found(String, Result<PinSwap, String>),
    Written(String, Result<String, String>),
}

#[derive(Default)]
pub struct Panel {
    pub from: Option<String>,
    pub to: Option<String>,
    last: Option<Last>,
    error: Option<String>,
    swap: Swap,
    pub reset: Option<ResetForm>,
}

#[derive(Clone, Copy)]
pub struct ResetForm {
    pub what: Reset,
    pub place: bool,
    pub seed: u64,
}

impl Default for ResetForm {
    fn default() -> Self {
        ResetForm {
            what: Reset { routing: true, via_rules: false, zones: false, labels: false },
            place: false,
            seed: 1,
        }
    }
}

#[derive(Clone, Copy)]
enum Knob {
    Mm(f64),
    /// A length that cannot be zero.
    Step(f64),
    Int(i64),
    Flag(bool),
}

const KNOBS: &[(&str, &str, Knob, &str)] = &[
    ("", "rounds", Knob::Int(3), "global and detail repetitions"),
    ("", "place_rounds", Knob::Int(3), "placement passes driven by hot tiles"),
    ("place", "seed", Knob::Int(1), "seed of the placer, try others for other layouts"),
    ("access", "via_in_pad", Knob::Flag(false), "allow filled vias in BGA and SMD pads"),
    ("global", "tile", Knob::Step(1.0), "tile of the global route"),
    ("global", "rounds", Knob::Int(30), "negotiation rounds of the global route"),
    ("global", "via_cost", Knob::Mm(1.0), "track length a layer change costs in the global route"),
    ("detail", "grid", Knob::Step(0.05), "routing grid"),
    ("detail", "rounds", Knob::Int(30), "negotiation rounds of the detail route"),
    ("detail", "via_cost", Knob::Mm(3.0), "track length a via costs"),
    ("detail", "bend_cost", Knob::Mm(0.1), "track length a 45 degree bend costs"),
    ("detail", "fences", Knob::Flag(true), "keep foreign nets out of BGA fields"),
];

const TICK: std::time::Duration = std::time::Duration::from_millis(250);

pub fn running(ed: &Editor) -> bool {
    ed.work.replaces()
}

pub fn reset(ed: &mut Editor, ctx: &egui::Context, project: &Project, i: usize, form: ResetForm) {
    if !ed.idle() {
        ed.engine.error = Some(BUSY.into());
        return;
    }
    let text = match agentee_layout::start::reset(&ed.text(), &form.what) {
        Ok(t) => t,
        Err(e) => {
            ed.engine.error = Some(e);
            return;
        }
    };
    if !form.place {
        ed.replace_text(ctx, project, i, &text);
        return;
    }
    let inputs = match ed.inputs(project, i) {
        Ok(x) => x,
        Err(e) => {
            ed.engine.error = Some(e);
            return;
        }
    };
    let base = ed.base();
    let started = ed.work.begin(|| {
        let task = Task::spawn(ctx, move || {
            let opts = agentee_core::place::PlaceOptions { seed: form.seed, ..Default::default() };
            agentee_layout::start::place_text(&inputs, &text, &opts).map(|(t, _)| t)
        });
        Kind::Place(Placing { task, started: Instant::now(), base })
    });
    ed.engine.error = started.err();
}

pub fn reset_dialog(ui: &mut Ui, project: &Project, i: usize, ed: &mut Editor) {
    let Some(mut form) = ed.engine.reset else { return };
    let ctx = ui.ctx().clone();
    let mut apply = false;
    let mut close = false;
    egui::Modal::new(egui::Id::unique(("reset-layout", i)))
        .backdrop_color(egui::Color32::from_black_alpha(150))
        .show(&ctx, |ui| {
            ui.set_width(380.0);
            modal_title(ui, "reset layout");
            let w = &mut form.what;
            ui.checkbox(&mut w.routing, "routing: tracks, vias and the engine's plans");
            ui.checkbox(&mut w.via_rules, "via rules: [[fanouts]] and [[stitching]]");
            ui.checkbox(&mut w.zones, "zones and their stored fills");
            ui.checkbox(&mut w.labels, "silk label positions");
            ui.checkbox(&mut form.place, "placement: place every unlocked part again");
            if form.place {
                row(ui, "seed", |ui| {
                    ui.add(egui::DragValue::new(&mut form.seed).range(1..=1_000_000));
                });
            }
            ui.add_space(6.0);
            note(ui, "the result is unsaved in the window, ctrl+Z takes it back", LEGEND);
            footer(ui, |ui| {
                let any = form.place || form.what != Reset::default();
                if ui.add(Key::new("reset").solid(FAULT).min_width(100.0).enabled(any)).clicked() {
                    apply = true;
                }
                if ui.add(Key::new("cancel").outline(VALUE).min_width(100.0)).clicked() {
                    close = true;
                }
            });
        });
    ed.engine.reset = if apply || close { None } else { Some(form) };
    if apply {
        reset(ed, &ctx, project, i, form);
    }
}

pub fn start(
    ed: &mut Editor,
    ctx: &egui::Context,
    project: &Project,
    i: usize,
    from: Option<String>,
    to: Option<String>,
    only: Option<String>,
) {
    let inputs = match ed.inputs(project, i) {
        Ok(x) => x,
        Err(e) => {
            ed.engine.error = Some(e);
            return;
        }
    };
    let base = ed.base();
    let started = ed.work.begin(|| {
        let text = base.text.clone();
        let (tx, progress) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let halt = stop.clone();
        let wake = ctx.clone();
        let task = Task::spawn(ctx, move || {
            let watch = |e: Event| {
                let _ = tx.send(match e {
                    Event::Start(n) => Progress::Start(n.to_string()),
                    Event::Done(r) => Progress::Done(r.clone()),
                });
                wake.request_repaint();
            };
            let run = Run { from, to, only, watch: Some(&watch), stop: Some(&halt) };
            agentee_layout::run_text(&inputs, &text, &run)
        });
        Kind::Engine(Box::new(Job {
            task,
            progress,
            stop,
            started: Instant::now(),
            phase: None,
            done: Vec::new(),
            base,
        }))
    });
    ed.engine.error = started.err();
}

pub fn poll(ed: &mut Editor, ctx: &egui::Context, project: &Project, i: usize) {
    ed.engine.swap = match std::mem::take(&mut ed.engine.swap) {
        Swap::Searching(part, task) => match task.poll() {
            Step::Running(task) => Swap::Searching(part, task),
            Step::Done(r) => Swap::Found(part, r),
            Step::Died => Swap::Found(part, Err(died("pin swap"))),
        },
        other => other,
    };
    let busy = !ed.idle();
    // Taking the job leaves the editor idle, so every way out of here but `Running` frees it.
    match std::mem::take(&mut ed.work).0 {
        Kind::Idle => {}
        Kind::Route(task) => match task.poll() {
            Step::Running(task) => ed.work = Work(Kind::Route(task)),
            Step::Done(Ok(r)) => ed.apply_route(ctx, project, i, r.into_drawn()),
            Step::Done(Err(e)) => ed.note = Some(e),
            Step::Died => ed.note = Some(died("router")),
        },
        Kind::Place(Placing { task, started, base }) => match task.poll() {
            Step::Running(task) => {
                ed.work = Work(Kind::Place(Placing { task, started, base }));
                ctx.request_repaint_after(TICK);
            }
            Step::Done(Ok(t)) => ed.replace_since(ctx, project, i, base, &t),
            Step::Done(Err(e)) => ed.engine.error = Some(e),
            Step::Died => ed.engine.error = Some(died("placer")),
        },
        Kind::Engine(job) => {
            let mut job = *job;
            while let Ok(m) = job.progress.try_recv() {
                match m {
                    Progress::Start(n) => job.phase = Some((n, Instant::now())),
                    Progress::Done(r) => {
                        job.phase = None;
                        job.done.push(r);
                    }
                }
            }
            match job.task.poll() {
                Step::Running(task) => {
                    ed.work = Work(Kind::Engine(Box::new(Job { task, ..job })));
                    ctx.request_repaint_after(TICK);
                }
                Step::Done(Ok(r)) => {
                    if r.text != job.base.text {
                        ed.replace_since(ctx, project, i, job.base, &r.text);
                    }
                    ed.engine.last = Some(Last {
                        phases: r.phases,
                        score: r.score,
                        skipped: r.skipped,
                        seconds: job.started.elapsed().as_secs_f32(),
                    });
                }
                Step::Done(Err(e)) => ed.engine.error = Some(e),
                Step::Died => ed.engine.error = Some(died("layout engine")),
            }
        }
    }
    if busy && ed.idle() {
        for said in [&mut ed.note, &mut ed.engine.error] {
            said.take_if(|m| m == BUSY);
        }
    }
}

pub fn panel(ui: &mut Ui, project: &Project, i: usize, ed: &mut Editor) {
    let ctx = ui.ctx().clone();
    let configured = ed.layout(project, i).engine.phases();
    let busy = running(ed);
    let idle = ed.idle();
    card_frame(ui, busy, |ui| {
        let mut from = ed.engine.from.clone().unwrap_or_else(|| configured[0].clone());
        let mut to = ed.engine.to.clone().unwrap_or_else(|| configured.last().cloned().unwrap());
        if !configured.contains(&from) {
            from = configured[0].clone();
        }
        if !configured.contains(&to) {
            to = configured.last().cloned().unwrap_or_default();
        }
        let options = || configured.iter().map(|p| (p.clone(), p.clone()));
        row(ui, "from", |ui| {
            choice(ui, "engine-from", &mut from, options());
        });
        row(ui, "to", |ui| {
            choice(ui, "engine-to", &mut to, options());
        });
        ed.engine.from = Some(from.clone());
        ed.engine.to = Some(to.clone());
        ui.horizontal(|ui| {
            if ui
                .add(Key::new("run").solid(READOUT).enabled(idle))
                .on_hover_text("the phases from..to, the result lands in the editor unsaved")
                .clicked()
            {
                start(ed, &ctx, project, i, Some(from.clone()), Some(to.clone()), None);
            }
            if ui.add(Key::new(format!("run {from} only")).outline(VALUE).enabled(idle)).clicked() {
                start(ed, &ctx, project, i, None, None, Some(from.clone()));
            }
            if let Kind::Engine(job) = &ed.work.0
                && ui
                    .add(Key::new("stop").outline(FAULT))
                    .on_hover_text("stops after the phase that is running")
                    .clicked()
            {
                job.stop.store(true, Ordering::Relaxed);
            }
        });
        ui.horizontal(|ui| {
            let planes = !agentee_core::tie::plane_nets(ed.layout(project, i)).is_empty();
            if ui
                .add(Key::new("tie plane pads").outline(VALUE).enabled(!busy && planes))
                .on_hover_text("a stub and a via beside every SMD pad of a net with a zone")
                .on_disabled_hover_text("no net has a zone yet")
                .clicked()
            {
                ed.tie_planes(&ctx, project, i, &[]);
            }
        });
        if let Kind::Engine(job) = &ed.work.0 {
            let now = match &job.phase {
                Some((p, t)) => format!("{p}  {:.0} s", t.elapsed().as_secs_f32()),
                None => "starting".into(),
            };
            readouts(
                ui,
                &[
                    ("running", now, READOUT),
                    ("total", format!("{:.0} s", job.started.elapsed().as_secs_f32()), VALUE),
                ],
            );
            phase_table(ui, &job.done);
        }
        if let Kind::Place(p) = &ed.work.0 {
            let t = format!("{:.0} s", p.started.elapsed().as_secs_f32());
            readouts(ui, &[("placing", t, READOUT)]);
        }
        if let Some(e) = &ed.engine.error {
            status(ui, false, e);
        }
        if let Some(last) = &ed.engine.last
            && !busy
        {
            ui.add_space(4.0);
            Line::new()
                .legend("last run")
                .value(format!("{:.1} s, score {}", last.seconds, trim(last.score.total, 1)))
                .show(ui);
            egui::CollapsingHeader::new(legend("phase times")).id_salt("engine-times").show(
                ui,
                |ui| {
                    phase_table(ui, &last.phases);
                    for s in &last.skipped {
                        note(ui, s, LEGEND);
                    }
                },
            );
            egui::CollapsingHeader::new(legend("score terms"))
                .id_salt("engine-score")
                .show(ui, |ui| score_table(ui, &last.score));
        }
        ui.add_space(4.0);
        egui::CollapsingHeader::new(legend("phases to run")).id_salt("engine-phases").show(
            ui,
            |ui| {
                phases(ui, &ctx, project, i, ed, &configured);
            },
        );
        egui::CollapsingHeader::new(legend("settings")).id_salt("engine-knobs").show(ui, |ui| {
            knobs(ui, &ctx, project, i, ed);
        });
    });
}

fn card_frame(ui: &mut Ui, busy: bool, body: impl FnOnce(&mut Ui)) {
    card(
        ui,
        Some(if busy { READOUT } else { TRACE }),
        |ui| {
            Line::new().legend("layout engine").value("place and route").show(ui);
        },
        body,
    );
}

fn phase_table(ui: &mut Ui, phases: &[PhaseReport]) {
    if phases.is_empty() {
        return;
    }
    let cols = [("phase", 90.0), ("time", 60.0), ("score", 80.0), ("failed", 60.0)];
    Table::new(&cols, phases.len()).show(ui, |k, p, r, at| {
        let ph = &phases[k];
        let col = if ph.changed { VALUE } else { LEGEND };
        cell(p, r, at(0), cols[0].1, &ph.phase, col);
        cell(p, r, at(1), cols[1].1, &format!("{:.1} s", ph.ms as f32 / 1000.0), TRACE);
        let score = ph.score.as_ref().map(|s| trim(s.total, 1)).unwrap_or_default();
        cell(p, r, at(2), cols[2].1, &score, READOUT);
        let (n, c) = if ph.failed.is_empty() {
            ("".into(), OK)
        } else {
            (ph.failed.len().to_string(), FAULT)
        };
        cell(p, r, at(3), cols[3].1, &n, c);
    });
    let notes: Vec<String> = phases
        .iter()
        .flat_map(|ph| {
            let failed = ph.failed.iter().map(move |f| format!("{}: {f}", ph.phase));
            let notes = ph.notes.iter().map(move |n| format!("{}: {n}", ph.phase));
            failed.chain(notes)
        })
        .collect();
    if !notes.is_empty() {
        egui::CollapsingHeader::new(legend(format!("{} notes", notes.len())))
            .id_salt(("engine-notes", phases.len()))
            .show(ui, |ui| {
                for n in notes.iter().take(60) {
                    Line::new().value(n).size(11.0).wrapped(ui);
                }
            });
    }
}

fn score_table(ui: &mut Ui, score: &Score) {
    let mut terms: Vec<(&String, &agentee_layout::score::Term)> =
        score.terms.iter().filter(|(_, t)| t.measured && t.weighted != 0.0).collect();
    terms.sort_by(|a, b| b.1.weighted.total_cmp(&a.1.weighted));
    if terms.is_empty() {
        return;
    }
    let cols = [("term", 100.0), ("raw", 70.0), ("weight", 60.0), ("score", 80.0)];
    Table::new(&cols, terms.len().min(8)).show(ui, |k, p, r, at| {
        let (name, t) = terms[k];
        cell(p, r, at(0), cols[0].1, name, VALUE);
        cell(p, r, at(1), cols[1].1, &trim(t.raw, 2), TRACE);
        cell(p, r, at(2), cols[2].1, &trim(t.weight, 2), LEGEND);
        cell(p, r, at(3), cols[3].1, &trim(t.weighted, 1), READOUT);
    });
}

fn phases(
    ui: &mut Ui,
    ctx: &egui::Context,
    project: &Project,
    i: usize,
    ed: &mut Editor,
    configured: &[String],
) {
    let mut on: Vec<String> = configured.to_vec();
    ui.horizontal_wrapped(|ui| {
        for p in PHASES {
            let lit = on.iter().any(|x| x == p);
            if toggle(ui, p, lit).clicked() {
                if lit {
                    on.retain(|x| x != p);
                } else {
                    on.push(p.to_string());
                }
            }
        }
    });
    if on != configured && !on.is_empty() {
        let ordered: Vec<&str> =
            PHASES.iter().copied().filter(|p| on.iter().any(|x| x == p)).collect();
        let value = (ordered != default_phases()).then(|| {
            let mut a = toml_edit::Array::new();
            ordered.iter().for_each(|p| a.push(*p));
            Value::Array(a)
        });
        ed.engine_set(ctx, project, i, "", "phases", value);
    }
}

fn number(item: Option<&Item>) -> Option<f64> {
    let v = item?.as_value()?;
    v.as_float()
        .or_else(|| v.as_integer().map(|i| i as f64))
        .or_else(|| v.as_str().and_then(|s| Length::parse(s).ok()).map(Length::to_mm))
}

fn knobs(ui: &mut Ui, ctx: &egui::Context, project: &Project, i: usize, ed: &mut Editor) {
    let mut change: Option<(&str, &str, Option<Value>)> = None;
    let mut section = None;
    for (sec, key, kind, help) in KNOBS {
        if section != Some(*sec) {
            section = Some(*sec);
            ui.add_space(4.0);
            Line::new().legend(if sec.is_empty() { "engine" } else { sec }).show(ui);
        }
        let item = ed.engine_get(sec, key);
        let set = item.is_some();
        row_help(ui, key, help, |ui| {
            let picked = match *kind {
                Knob::Mm(d) | Knob::Step(d) => {
                    let least = if matches!(kind, Knob::Step(_)) { 0.001 } else { 0.0 };
                    let mut v = number(item).unwrap_or(d);
                    let r = ui.add(
                        egui::DragValue::new(&mut v)
                            .speed(0.01)
                            .range(least..=100.0)
                            .max_decimals(3)
                            .suffix(" mm")
                            .update_while_editing(false),
                    );
                    r.changed().then(|| Value::from((v * 1e4).round() / 1e4))
                }
                Knob::Int(d) => {
                    let mut v = number(item).map(|x| x as i64).unwrap_or(d);
                    let r = ui.add(
                        egui::DragValue::new(&mut v)
                            .speed(0.2)
                            .range(0..=100000)
                            .update_while_editing(false),
                    );
                    r.changed().then(|| Value::from(v))
                }
                Knob::Flag(d) => {
                    let mut v = item.and_then(Item::as_bool).unwrap_or(d);
                    ui.checkbox(&mut v, "").changed().then(|| Value::from(v))
                }
            };
            if let Some(v) = picked {
                change = Some((sec, key, Some(v)));
            }
            if set && ui.add(Key::new("default").outline(VALUE)).clicked() {
                change = Some((sec, key, None));
            }
        });
    }
    if let Some((sec, key, v)) = change {
        ed.engine_set(ctx, project, i, sec, key, v);
    }
}

pub fn pinswap(ui: &mut Ui, project: &Project, i: usize, ed: &mut Editor, part: &str) {
    let ctx = ui.ctx().clone();
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let searching = matches!(ed.engine.swap, Swap::Searching(..));
        let busy = searching || running(ed);
        if ui
            .add(Key::new("pinswap").outline(VALUE).enabled(!busy))
            .on_hover_text("reassign swappable I/O of this chip to untangle the ratsnest")
            .clicked()
        {
            start_swap(ed, project, i, part, &ctx);
        }
        if searching {
            lamp(ui, "searching", true, false);
        }
    });
    match &ed.engine.swap {
        Swap::Written(who, Ok(n)) if who == part => note(ui, n, LEGEND),
        Swap::Written(who, Err(e)) if who == part => status(ui, false, e),
        Swap::Found(who, Err(e)) if who == part => status(ui, false, e),
        Swap::Found(who, Ok(s)) if who == part => {
            readouts(
                ui,
                &[
                    ("movable", s.movable_nets.to_string(), VALUE),
                    ("tangle", format!("{} > {}", trim(s.before, 1), trim(s.after, 1)), TRACE),
                    ("swaps", s.swaps.len().to_string(), READOUT),
                ],
            );
            if !s.swaps.is_empty()
                && ui.add(Key::new("write to the schematic").solid(READOUT)).clicked()
            {
                let swaps = s.swaps.clone();
                let written = ed
                    .inputs(project, i)
                    .and_then(|x| write_swaps(project, i, &x.schematic, part, &swaps));
                ed.engine.swap = Swap::Written(part.to_string(), written);
            }
        }
        _ => {}
    }
}

fn start_swap(ed: &mut Editor, project: &Project, i: usize, part: &str, ctx: &egui::Context) {
    let inputs = match ed.inputs(project, i) {
        Ok(x) => x,
        Err(e) => {
            ed.engine.swap = Swap::Found(part.to_string(), Err(e));
            return;
        }
    };
    let layout = ed.layout(project, i).clone();
    let text = ed.text();
    let who = part.to_string();
    let part = part.to_string();
    let task = Task::spawn(ctx, move || {
        agentee_core::project::parse::<agentee_core::layout::LayoutFile>(&text)
            .map_err(|(at, m)| format!("{at}: {m}"))
            .and_then(|file| {
                agentee_layout::pinswap::run(
                    &layout,
                    &inputs.board,
                    &inputs.schematic,
                    &file,
                    &part,
                    1,
                )
            })
    });
    ed.engine.swap = Swap::Searching(who, task);
}

fn write_swaps(
    project: &Project,
    i: usize,
    schematic: &agentee_core::schematic::Schematic,
    part: &str,
    swaps: &[agentee_layout::pinswap::Swap],
) -> Result<String, String> {
    let mut edited = Vec::new();
    for path in project.design_files(&project.layouts[i].item.schematic) {
        let at = |e: String| format!("{}: {e}", path.display());
        let src = agentee_core::vfs::read_to_string(&path).map_err(|e| at(e.to_string()))?;
        let out = agentee_layout::pinswap::rewrite(&src, schematic, part, swaps).map_err(at)?;
        edited.extend(out.map(|out| (path, out)));
    }
    for (path, out) in &edited {
        agentee_core::vfs::write(path, out).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(format!("{} swaps written into {} schematic files", swaps.len(), edited.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::task::testing::crash;

    fn lna() -> (egui::Context, Project, Editor) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/lna");
        let p = Project::load(&dir).unwrap();
        let e = Editor::open(&p, 0).unwrap();
        (egui::Context::default(), p, e)
    }

    fn wait(e: &mut Editor, ctx: &egui::Context, p: &Project) {
        let start = Instant::now();
        while !e.idle() {
            assert!(start.elapsed().as_secs() < 20, "the job never let go of the editor");
            std::thread::sleep(std::time::Duration::from_millis(5));
            poll(e, ctx, p, 0);
        }
    }

    #[test]
    fn a_crashed_job_gives_the_editor_back_and_says_so() {
        let (ctx, p, mut e) = lna();
        let before = e.text();

        e.work = Work(Kind::Route(crash(&ctx)));
        wait(&mut e, &ctx, &p);
        assert!(e.note.take().is_some_and(|n| n.contains("router crashed")));

        let base = e.base();
        e.work = Work(Kind::Place(Placing { task: crash(&ctx), started: Instant::now(), base }));
        wait(&mut e, &ctx, &p);
        assert!(e.engine.error.take().is_some_and(|n| n.contains("placer crashed")));

        e.work = Work(Kind::Engine(Box::new(Job {
            task: crash(&ctx),
            progress: mpsc::channel().1,
            stop: Default::default(),
            started: Instant::now(),
            phase: None,
            done: Vec::new(),
            base: e.base(),
        })));
        wait(&mut e, &ctx, &p);
        assert!(e.engine.error.take().is_some_and(|n| n.contains("layout engine crashed")));

        e.engine.swap = Swap::Searching("U1".into(), crash(&ctx));
        while matches!(e.engine.swap, Swap::Searching(..)) {
            poll(&mut e, &ctx, &p, 0);
        }
        assert!(matches!(&e.engine.swap, Swap::Found(_, Err(m)) if m.contains("crashed")));

        assert_eq!(e.text(), before);
        assert!(!e.dirty());
    }

    #[test]
    fn a_second_job_waits_its_turn() {
        let (ctx, p, mut e) = lna();
        let (release, hold) = mpsc::channel::<()>();
        e.work = Work(Kind::Route(Task::spawn(&ctx, move || {
            let _ = hold.recv();
            Err("released".into())
        })));
        start(&mut e, &ctx, &p, 0, None, None, None);
        assert!(e.routing() && !running(&e), "the route was replaced by the engine");
        assert_eq!(e.engine.error.as_deref(), Some(BUSY));
        drop(release);
        wait(&mut e, &ctx, &p);
        assert_eq!(e.note.as_deref(), Some("released"));
        assert_eq!(e.engine.error, None, "it still says to wait");
    }
}
