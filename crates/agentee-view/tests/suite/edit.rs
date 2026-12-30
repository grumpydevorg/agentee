use agentee_core::project::{ItemRef, Project};
use agentee_view::edit::{SaveError, Sel, Tool};
use agentee_view::pages::{PageState, page};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::path::{Path, PathBuf};

const SIZE: Vec2 = Vec2::new(1200.0, 800.0);

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if p.is_dir() && (name == "footprints" || name == "symbols") {
            copy(&p, &to.join(&name));
        } else if p.is_file() && !name.contains(".sim.") && name.ends_with(".toml") {
            std::fs::copy(&p, to.join(&name)).unwrap();
        }
    }
}

fn lna() -> PathBuf {
    example("lna")
}

fn example(name: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let k = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("agentee-edit-{}-{k}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(name);
    copy(&root, &dir);
    dir
}

struct Harness {
    ctx: egui::Context,
    st: PageState,
    project: Project,
    item: ItemRef,
    time: f64,
    path: PathBuf,
}

impl Harness {
    fn new(dir: &Path) -> Harness {
        let project = Project::load(dir).unwrap();
        let item = ItemRef::Layout(0);
        let path = project.layouts[0].path.clone();
        let st = PageState { panels: false, ..Default::default() };
        let ctx = egui::Context::default();
        egui_bench::install(&ctx);
        let mut h = Harness { ctx, st, project, item, time: 0.0, path };
        h.frame(vec![]);
        h.frame(vec![]);
        h
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.05;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (project, item, st) = (&self.project, self.item, &mut self.st);
        self.ctx.run_ui(raw, |ui| page(ui, project, item, st)).textures_delta.clear();
    }

    fn screen(&self, mm: [f64; 2]) -> Pos2 {
        self.st.view.xf(Rect::from_min_size(Pos2::ZERO, SIZE)).world(mm)
    }

    fn button(&mut self, at: Pos2, pressed: bool) {
        self.frame(vec![Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }

    fn click(&mut self, mm: [f64; 2]) {
        let at = self.screen(mm);
        self.frame(vec![Event::PointerMoved(at)]);
        self.button(at, true);
        self.button(at, false);
    }

    fn drag(&mut self, from: [f64; 2], to: [f64; 2]) {
        let (a, b) = (self.screen(from), self.screen(to));
        self.frame(vec![Event::PointerMoved(a)]);
        self.button(a, true);
        for k in 1..=8 {
            self.frame(vec![Event::PointerMoved(a + (b - a) * (k as f32 / 8.0))]);
        }
        self.button(b, false);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        let at = self.screen([18.0, 12.0]);
        self.frame(vec![
            Event::PointerMoved(at),
            Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers },
        ]);
    }

    fn settle(&mut self) {
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_secs(300) {
            self.frame(vec![]);
            if !self.ed().checking()
                && !self.ed().routing()
                && !agentee_view::engine::running(self.ed())
            {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the editor never settled");
    }

    fn ed(&self) -> &agentee_view::edit::Editor {
        self.st.editors.get(&self.path).expect("an editor for the layout")
    }

    fn select(&mut self) {
        self.ed_mut().tool = Tool::Select;
    }

    fn ed_mut(&mut self) -> &mut agentee_view::edit::Editor {
        self.st.editors.get_mut(&self.path).unwrap()
    }

    fn file(&self) -> String {
        std::fs::read_to_string(&self.path).unwrap()
    }
}

fn part_at(p: &Project, r: &str) -> [f64; 2] {
    p.layouts[0].item.parts.iter().find(|x| x.reference == r).unwrap().at.to_mm()
}

#[test]
fn dragging_a_part_moves_it_and_saves_on_ctrl_s() {
    let dir = lna();
    let mut h = Harness::new(&dir);
    h.select();
    let before = h.file();
    let pad = {
        let l = &h.project.layouts[0].item;
        let c1 = l.parts.iter().find(|p| p.reference == "C1").unwrap();
        let mut b = agentee_core::graphic::Bounds::EMPTY;
        c1.pads[0].outlines.iter().flatten().for_each(|q| b.add(*q));
        b.center()
    };
    h.drag(pad, [pad[0] + 1.0, pad[1] - 2.0]);
    assert_eq!(h.ed().sel, Some(Sel::Part("C1".into())));
    h.settle();
    assert!(h.ed().dirty());
    assert_eq!(h.file(), before, "nothing is written before save");
    let shown = h.ed().layout(&h.project, 0).parts.iter().find(|p| p.reference == "C1").unwrap();
    let at = shown.at.to_mm();
    assert!((at[0] - 9.5).abs() < 0.03 && (at[1] - 10.0).abs() < 0.03, "{at:?}");
    h.key(Key::S, Modifiers::COMMAND);
    assert!(!h.ed().dirty());
    let saved = Project::load(&dir).unwrap();
    let moved = part_at(&saved, "C1");
    assert_eq!(moved, at);
    assert!(h.file().contains("label = { at = [9.5"), "the label follows the part");
}

#[test]
fn undo_and_redo_walk_the_edits() {
    let dir = lna();
    let mut h = Harness::new(&dir);
    let start = part_at(&h.project, "C1");
    h.ed_mut().sel = Some(Sel::Part("C1".into()));
    h.key(Key::R, Modifiers::NONE);
    h.settle();
    let turned = |h: &Harness| {
        h.ed().layout(&h.project, 0).parts.iter().find(|p| p.reference == "C1").unwrap().rotation
    };
    assert_eq!(turned(&h), 90.0);
    h.key(Key::Z, Modifiers::COMMAND);
    h.settle();
    assert_eq!(turned(&h), 0.0);
    assert!(!h.ed().dirty());
    h.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    h.settle();
    assert_eq!(turned(&h), 90.0);
    assert_eq!(part_at(&h.project, "C1"), start);
}

#[test]
fn undoing_every_edit_of_a_file_with_an_inline_list_leaves_it_clean() {
    let dir = lna();
    let path = dir.join("lna.pcb.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    let list = "keepouts = [{ points = [[1, 1], [2, 1], [2, 2]] }]\n\n[[footprints]]";
    std::fs::write(&path, text.replacen("[[footprints]]", list, 1)).unwrap();
    let mut h = Harness::new(&dir);
    h.ed_mut().sel = Some(Sel::Part("C1".into()));
    h.key(Key::R, Modifiers::NONE);
    h.settle();
    assert!(h.ed().dirty());
    h.key(Key::Z, Modifiers::COMMAND);
    h.settle();
    assert!(!h.ed().dirty());

    h.key(Key::R, Modifiers::NONE);
    h.settle();
    h.ed_mut().revert();
    assert!(h.ed().text().contains("[[keepouts]]"), "opened as at the start");
    assert!(!h.ed().dirty());
}

#[test]
fn the_layer_being_routed_is_always_drawn() {
    let dir = example("preamp");
    let mut h = Harness::new(&dir);
    let pad = part_at(&h.project, "R5");
    let from = h.project.layouts[0]
        .item
        .tracks
        .iter()
        .map(|t| t.points[0])
        .min_by(|a, b| {
            agentee_core::geom::dist(*a, pad).total_cmp(&agentee_core::geom::dist(*b, pad))
        })
        .unwrap();
    assert!(!h.st.pcb_layers.shows("B.Cu"));
    h.key(Key::X, Modifiers::NONE);
    h.click(from);
    h.key(Key::V, Modifiers::NONE);
    assert_eq!(h.ed().layer, "B.Cu");
    assert!(h.st.pcb_layers.shows("B.Cu"), "after a via");
    h.st.pcb_layers.toggle("B.Cu");
    h.frame(vec![]);
    assert!(h.st.pcb_layers.shows("B.Cu"), "while a draft is on it");
    // The second via is where its leg starts, so that leg has no track.
    h.key(Key::V, Modifiers::NONE);
    assert_eq!(h.ed().layer, "F.Cu");
    for (layer, vias) in [("B.Cu", 1), ("F.Cu", 0)] {
        h.key(Key::Backspace, Modifiers::NONE);
        assert_eq!(h.ed().layer, layer, "a via taken back");
        assert_eq!(h.ed().draft.as_ref().unwrap().legs.len(), vias);
    }
    h.key(Key::Escape, Modifiers::NONE);
    for key in [Key::PageDown, Key::PageUp] {
        h.st.pcb_layers.hidden.extend(["F.Cu".into(), "B.Cu".into()]);
        h.key(key, Modifiers::NONE);
        let layer = h.ed().layer.clone();
        assert!(h.st.pcb_layers.shows(&layer), "after {key:?} to {layer}");
    }
    h.st.pcb_layers.hidden.push(h.ed().layer.clone());
    h.frame(vec![]);
    assert!(!h.st.pcb_layers.shows(&h.ed().layer), "hiding it with no draft is allowed");
}

#[test]
fn route_tool_draws_a_track_between_pads() {
    let dir = lna();
    let mut h = Harness::new(&dir);
    let tracks = h.project.layouts[0].item.tracks.len();
    let (a, b, net) = h.project.layouts[0].item.ratsnest.first().copied().unwrap_or_default();
    let routed = !h.project.layouts[0].item.ratsnest.is_empty();
    let (from, to) = if routed {
        (a, b)
    } else {
        let l = &h.project.layouts[0].item;
        let t = &l.tracks[0];
        (t.points[0], *t.points.last().unwrap())
    };
    h.key(Key::X, Modifiers::NONE);
    assert_eq!(h.ed().tool, Tool::Route);
    h.click(from);
    assert!(h.ed().draft.is_some(), "the route starts on copper");
    let mid = [(from[0] + to[0]) / 2.0, from[1]];
    h.click(mid);
    h.click(to);
    if h.ed().draft.is_some() {
        h.key(Key::Enter, Modifiers::NONE);
    }
    h.settle();
    let l = h.ed().layout(&h.project, 0);
    assert_eq!(l.tracks.len(), tracks + 1);
    let added = l.tracks.iter().max_by_key(|t| t.source.entry()).unwrap();
    if routed {
        assert_eq!(added.net, net);
    }
    assert!(added.points.len() >= 2);
}

#[test]
fn deleting_a_track_and_undoing_restores_the_file_text() {
    let dir = lna();
    let mut h = Harness::new(&dir);
    h.select();
    let n = h.project.layouts[0].item.tracks.len();
    let t = h.project.layouts[0].item.tracks[0].clone();
    let mid = [(t.points[0][0] + t.points[1][0]) / 2.0, (t.points[0][1] + t.points[1][1]) / 2.0];
    h.click(mid);
    assert!(matches!(h.ed().sel, Some(Sel::Track(_))), "{:?}", h.ed().sel);
    h.key(Key::Delete, Modifiers::NONE);
    h.settle();
    assert_eq!(h.ed().layout(&h.project, 0).tracks.len(), n - 1);
    h.key(Key::Z, Modifiers::COMMAND);
    h.settle();
    assert_eq!(h.ed().layout(&h.project, 0).tracks.len(), n);
    assert!(!h.ed().dirty());
}

#[test]
fn a_file_change_under_unsaved_edits_is_a_conflict() {
    let dir = lna();
    let mut h = Harness::new(&dir);
    h.ed_mut().sel = Some(Sel::Part("C1".into()));
    h.key(Key::R, Modifiers::NONE);
    h.settle();
    let text =
        h.file().replace("ref = \"C2\"\nat = [18.8, 12.0]", "ref = \"C2\"\nat = [18.9, 12.0]");
    std::fs::write(&h.path, text).unwrap();
    h.project = Project::load(&dir).unwrap();
    let ctx = h.ctx.clone();
    h.st.sync(&ctx, &h.project);
    assert!(h.ed().conflict());
    assert!(matches!(h.ed_mut().save(), Err(SaveError::Conflict)));
    assert!(h.file().contains("at = [18.9, 12.0]"), "saved over an open conflict");
    h.ed_mut().take_theirs();
    assert!(!h.ed().dirty() && !h.ed().conflict());
    assert!(h.ed().text().contains("at = [18.9, 12.0]"));
}

#[test]
fn saving_never_overwrites_a_change_the_watcher_has_not_reported() {
    let dir = lna();
    let mut h = Harness::new(&dir);
    h.ed_mut().sel = Some(Sel::Part("C1".into()));
    h.key(Key::R, Modifiers::NONE);
    h.settle();
    let mine = h.ed().text();
    let theirs = format!("# theirs\n{}", h.file());
    std::fs::write(&h.path, &theirs).unwrap();
    assert!(matches!(h.ed_mut().save(), Err(SaveError::Conflict)));
    assert_eq!(h.file(), theirs);
    assert_eq!(h.ed().text(), mine);
    assert!(h.st.save_all().is_err(), "quitting would have dropped one of the two");
    h.ed_mut().keep_mine();
    h.ed_mut().save().unwrap();
    assert_eq!(h.file(), mine);
}

#[test]
fn loading_a_broken_file_keeps_the_conflict_open() {
    let dir = lna();
    let mut h = Harness::new(&dir);
    h.ed_mut().sel = Some(Sel::Part("C1".into()));
    h.key(Key::R, Modifiers::NONE);
    h.settle();
    let mine = h.ed().text();
    std::fs::write(&h.path, "name = \"half wri").unwrap();
    assert!(h.ed_mut().save().is_err());
    h.ed_mut().take_theirs();
    assert!(h.ed().conflict() && h.ed().error.is_some());
    assert_eq!(h.ed().text(), mine);
}

#[test]
fn an_engine_result_raises_a_conflict_with_a_file_that_changed_meanwhile() {
    let dir = example("hdi");
    let mut h = Harness::new(&dir);
    let ctx = h.ctx.clone();
    let project = Project::load(&dir).unwrap();
    agentee_view::engine::start(h.ed_mut(), &ctx, &project, 0, None, None, None);
    let theirs = format!("# theirs\n{}", h.file());
    std::fs::write(&h.path, &theirs).unwrap();
    h.project = Project::load(&dir).unwrap();
    h.st.sync(&ctx, &h.project);
    assert!(h.ed().text().starts_with("# theirs"));
    h.settle();
    assert!(h.ed().text().contains("# plan route"), "the result is kept");
    assert!(h.ed().conflict(), "their change went without a word");
    h.reload();
    assert!(h.ed().conflict(), "the next reload settled it");
    assert!(h.ed_mut().save().is_err());
    assert_eq!(h.file(), theirs);
    h.ed_mut().take_theirs();
    assert_eq!(h.ed().text(), theirs);
}

impl Harness {
    fn reload(&mut self) {
        self.project = Project::load(self.path.parent().unwrap()).unwrap();
        let ctx = self.ctx.clone();
        self.st.sync(&ctx, &self.project);
    }

    fn edited(dir: &Path) -> Harness {
        let mut h = Harness::new(dir);
        h.ed_mut().sel = Some(Sel::Part("C1".into()));
        h.key(Key::R, Modifiers::NONE);
        h.settle();
        assert!(h.ed().dirty());
        h
    }
}

#[test]
fn only_the_user_settles_a_conflict() {
    let mut h = Harness::edited(&lna());
    let theirs = format!("# theirs\n{}", h.file());
    std::fs::write(&h.path, &theirs).unwrap();
    h.reload();
    for key in [Modifiers::NONE, Modifiers::COMMAND] {
        h.key(if key == Modifiers::NONE { Key::R } else { Key::Z }, key);
        h.settle();
        assert!(h.ed().conflict(), "an edit or undo settled it");
    }
    h.key(Key::Z, Modifiers::COMMAND);
    h.settle();
    assert!(h.ed().conflict(), "undo to the old file text settled it");
    h.reload();
    assert!(h.ed().conflict() && h.st.save_all().is_err());
    assert_eq!(h.file(), theirs);
}

#[test]
fn a_conflict_ends_when_the_file_is_what_it_was_or_what_i_have() {
    let mut h = Harness::edited(&lna());
    let (base, mine) = (h.file(), h.ed().text());
    std::fs::write(&h.path, format!("# theirs\n{base}")).unwrap();
    h.reload();
    assert!(h.ed().conflict());
    std::fs::write(&h.path, &base).unwrap();
    h.reload();
    assert!(!h.ed().conflict() && h.ed().dirty());
    std::fs::write(&h.path, &mine).unwrap();
    h.reload();
    assert!(!h.ed().conflict() && !h.ed().dirty());
    assert_eq!(h.ed().text(), mine);
}

#[test]
fn keeping_mine_holds_only_against_the_version_it_was_said_of() {
    let mut h = Harness::edited(&lna());
    h.ed_mut().keep_mine();
    assert!(h.ed().dirty(), "without a conflict it changes nothing");
    let base = h.file();
    std::fs::write(&h.path, format!("# one\n{base}")).unwrap();
    h.reload();
    h.ed_mut().keep_mine();
    let two = format!("# two\n{base}");
    std::fs::write(&h.path, &two).unwrap();
    assert!(matches!(h.ed_mut().save(), Err(SaveError::Conflict)));
    assert_eq!(h.file(), two);
}

#[test]
fn edits_can_be_saved_when_their_file_has_left_the_project() {
    for broken in [&b"name = \"half wri"[..], &[0xff, 0xfe, 0x00]] {
        let mut h = Harness::edited(&lna());
        let mine = h.ed().text();
        std::fs::write(&h.path, broken).unwrap();
        h.reload();
        assert_eq!((h.project.layouts.len(), h.st.dirty()), (0, 1));
        assert!(h.st.save_all().is_err() && h.ed().conflict(), "the quit dialog can ask");
        h.ed_mut().keep_mine();
        h.st.save_all().unwrap();
        assert_eq!(h.file(), mine);
    }
    let mut h = Harness::edited(&lna());
    let mine = h.ed().text();
    std::fs::write(&h.path, format!("# theirs\n{}", h.file())).unwrap();
    h.reload();
    std::fs::remove_file(&h.path).unwrap();
    h.reload();
    h.st.save_all().unwrap();
    assert_eq!(h.file(), mine);
}

#[test]
fn nothing_edits_a_layout_that_is_about_to_be_replaced() {
    let dir = example("hdi");
    let mut h = Harness::new(&dir);
    let ctx = h.ctx.clone();
    let project = Project::load(&dir).unwrap();
    h.ed_mut().engine_set(&ctx, &project, 0, "detail", "rounds", Some(12.into()));
    let before = h.ed().text();
    agentee_view::engine::start(h.ed_mut(), &ctx, &project, 0, None, None, None);
    h.ed_mut().engine_set(&ctx, &project, 0, "detail", "rounds", Some(9.into()));
    assert_eq!(h.ed_mut().note.take().as_deref(), Some(agentee_view::engine::BUSY));
    h.ed_mut().undo(&ctx);
    h.ed_mut().revert();
    assert_eq!(h.ed().text(), before);
    h.ed_mut().save().unwrap();
    h.settle();
    assert!(h.ed().text().contains("rounds = 12") && h.ed().text().contains("# plan route"));
    assert!(!h.ed().conflict(), "saving during the run is not somebody else's change");
}

#[test]
fn a_task_wakes_the_window_once_its_outcome_can_be_read() {
    use agentee_view::task::{Step, Task};
    use std::time::Duration;
    let woken = |ctx: &egui::Context| {
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        ctx.set_request_repaint_callback(move |_| {
            let _ = tx.lock().unwrap().send(());
        });
        rx
    };
    for k in 0..100 {
        let ctx = egui::Context::default();
        let wake = woken(&ctx);
        let fine = k % 4 != 0;
        let task = Task::spawn(&ctx, move || if fine { k } else { panic!("asked for") });
        wake.recv_timeout(Duration::from_secs(5)).expect("the window sleeps on");
        match task.poll() {
            Step::Done(v) => assert!(fine && v == k),
            Step::Died => assert!(!fine),
            Step::Running(_) => panic!("woke before the outcome, run {k}"),
        }
    }
}

#[test]
fn a_layout_that_would_not_open_is_not_saved() {
    let dir = lna();
    let mut h = Harness::new(&dir);
    h.select();
    let (before, project, ctx) = (h.file(), Project::load(&dir).unwrap(), h.ctx.clone());
    h.ed_mut().engine_set(&ctx, &project, 0, "detail", "rounds", Some((-1).into()));
    assert!(h.ed().text().contains("rounds = -1"), "the edit was not made");
    assert!(h.ed_mut().save().is_err());
    assert_eq!(h.file(), before);
    h.ed_mut().engine_set(&ctx, &project, 0, "detail", "rounds", Some(5.into()));
    h.ed_mut().save().unwrap();
    assert!(h.file().contains("rounds = 5"));
}

#[test]
fn dragging_a_fanout_via_takes_it_out_of_the_rule() {
    use agentee_core::geom::dist;
    use agentee_core::layout::ViaSource;
    let dir = example("hdi");
    let mut h = Harness::new(&dir);
    h.select();
    for l in ["In1.Cu", "In2.Cu", "B.Cu"] {
        h.st.pcb_layers.hidden.retain(|x| x != l);
    }
    let l = &h.project.layouts[0].item;
    let v = l.vias.iter().find(|v| matches!(v.source, ViaSource::Fanout(_))).unwrap().clone();
    let to = [v.at[0] + 0.25, v.at[1] + 0.25];
    h.drag(v.at, to);
    h.settle();
    let l = h.ed().layout(&h.project, 0);
    let moved = l.vias.iter().find(|x| dist(x.at, to) < 1e-6).unwrap();
    assert!(matches!(moved.source, ViaSource::File { .. }), "{:?}", moved.source);
    assert!(!l.vias.iter().any(|x| dist(x.at, v.at) < 1e-6));
    h.ed_mut().save().unwrap();
    assert!(h.file().contains("skip_at = [["), "{}", h.file());
    let saved = Project::load(&dir).unwrap();
    let vias = &saved.layouts[0].item.vias;
    assert!(vias.iter().any(|x| dist(x.at, to) < 1e-6 && x.name == v.name));
    assert!(!vias.iter().any(|x| dist(x.at, v.at) < 1e-6));
}

#[test]
fn routing_one_connection_closes_it() {
    let dir = lna();
    let mut h = Harness::new(&dir);
    let l = &h.project.layouts[0].item;
    let t = l.tracks.iter().find(|t| l.nets[t.net].name == "LED_A").unwrap();
    let t = t.source.entry().unwrap();
    let ctx = h.ctx.clone();
    let project = Project::load(&dir).unwrap();
    h.ed_mut().delete_track(&ctx, &project, 0, t);
    h.settle();
    let open = h.ed().layout(&h.project, 0).ratsnest.clone();
    assert_eq!(open.len(), 1, "{open:?}");
    let (a, b, n) = open[0];
    h.ed_mut().route_connection(&ctx, &project, 0, n, Some((a, b)));
    h.settle();
    h.settle();
    assert!(h.ed().note.is_none(), "{:?}", h.ed().note);
    assert!(h.ed().layout(&h.project, 0).ratsnest.is_empty());
}

/// A new net at the front moves the index of every other one.
fn add_a_net_in_front(dir: &Path) {
    let path = dir.join("lna.sch.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    let new = "[[nets]]\nname = \"NEW\"\npins = []\n\n[[nets]]";
    std::fs::write(&path, text.replacen("[[nets]]", new, 1)).unwrap();
}

#[test]
fn a_route_does_not_land_on_another_net_when_the_schematic_changes() {
    let dir = lna();
    let mut h = Harness::new(&dir);
    let l = &h.project.layouts[0].item;
    let t = l.tracks.iter().find(|t| l.nets[t.net].name == "LED_A").unwrap();
    let t = t.source.entry().unwrap();
    let ctx = h.ctx.clone();
    let project = Project::load(&dir).unwrap();
    h.ed_mut().delete_track(&ctx, &project, 0, t);
    h.settle();
    h.ed_mut().save().unwrap();
    let before = h.ed().text();
    let (a, b, n) = h.ed().layout(&h.project, 0).ratsnest[0];
    h.ed_mut().route_connection(&ctx, &project, 0, n, Some((a, b)));
    add_a_net_in_front(&dir);
    h.reload();
    h.settle();
    assert_eq!(h.ed().layout(&h.project, 0).nets[0].name, "NEW");
    assert!(h.ed().text() == before, "{}", h.ed().text());
    assert!(h.ed().note.as_deref().unwrap().contains("other nets"), "{:?}", h.ed().note);
}

#[test]
fn a_draft_does_not_change_net_when_the_schematic_changes() {
    let dir = lna();
    let mut h = Harness::new(&dir);
    let start = h.project.layouts[0].item.tracks[0].points[0];
    h.key(Key::X, Modifiers::NONE);
    h.click(start);
    assert!(h.ed().draft.is_some(), "the route starts on copper");
    add_a_net_in_front(&dir);
    h.reload();
    h.frame(vec![]);
    assert!(h.ed().draft.is_none() && h.ed().note.is_some(), "{:?}", h.ed().note);
}

#[test]
fn a_selected_track_over_a_pad_drags_before_the_pad() {
    let dir = lna();
    let mut h = Harness::new(&dir);
    h.select();
    let l = &h.project.layouts[0].item;
    let (t, part) = l
        .tracks
        .iter()
        .find_map(|t| {
            let p0 = t.points[0];
            let part = l.parts.iter().find(|p| {
                p.pads
                    .iter()
                    .any(|q| q.outlines.iter().any(|o| agentee_core::geom::point_in_polygon(p0, o)))
            })?;
            Some((t.clone(), part.reference.clone()))
        })
        .expect("a track that ends in a pad");
    let before = part_at(&h.project, &part);
    h.click(t.points[0]);
    assert_eq!(h.ed().sel, Some(Sel::Part(part.clone())), "the pad wins the first click");
    h.click(t.points[0]);
    assert_eq!(h.ed().sel, t.source.entry().map(Sel::Track), "a second click cycles to the track");
    let to = [t.points[0][0], t.points[0][1] + 0.5];
    h.drag(t.points[0], to);
    h.settle();
    let l = h.ed().layout(&h.project, 0);
    let moved = l.tracks.iter().find(|x| x.source == t.source).unwrap();
    assert!(agentee_core::geom::dist(moved.points[0], to) < 0.03, "{:?}", moved.points[0]);
    let p = l.parts.iter().find(|p| p.reference == part).unwrap();
    assert_eq!(p.at.to_mm(), before);
}

#[test]
fn the_engine_runs_into_the_editor_and_waits_for_save() {
    let dir = example("hdi");
    let mut h = Harness::new(&dir);
    let before = h.file();
    let ctx = h.ctx.clone();
    let project = Project::load(&dir).unwrap();
    h.ed_mut().engine_set(&ctx, &project, 0, "detail", "rounds", Some(12.into()));
    agentee_view::engine::start(h.ed_mut(), &ctx, &project, 0, None, None, None);
    assert!(agentee_view::engine::running(h.ed()));
    h.settle();
    assert!(h.ed().dirty());
    assert_eq!(h.file(), before);
    let text = h.ed().text();
    assert!(text.contains("[engine.detail]\nrounds = 12"), "{text}");
    assert!(text.contains("# plan route"), "the engine wrote its route plan");
    h.key(Key::Z, Modifiers::COMMAND);
    h.settle();
    assert!(!h.ed().text().contains("# plan route"), "one undo takes the run back");
}

#[test]
fn reset_clears_routing_and_places_again_in_one_undo() {
    use agentee_layout::start::Reset;
    use agentee_view::engine::ResetForm;
    let dir = lna();
    let mut h = Harness::new(&dir);
    let ctx = h.ctx.clone();
    let project = Project::load(&dir).unwrap();
    let before = part_at(&project, "C1");
    let form =
        ResetForm { what: Reset { routing: true, ..Default::default() }, place: true, seed: 3 };
    agentee_view::engine::reset(h.ed_mut(), &ctx, &project, 0, form);
    h.settle();
    let l = h.ed().layout(&h.project, 0);
    assert!(l.tracks.is_empty() && !l.ratsnest.is_empty());
    let after = l.parts.iter().find(|p| p.reference == "C1").unwrap().at.to_mm();
    assert_ne!(after, before, "the placer ran");
    assert!(h.ed().layout(&h.project, 0).vias.is_empty());
    h.key(Key::Z, Modifiers::COMMAND);
    h.settle();
    assert!(!h.ed().dirty());
}

#[test]
fn a_new_layout_comes_with_every_part_placed() {
    let dir = lna();
    let project = Project::load(&dir).unwrap();
    let mut form = agentee_view::newlayout::Form::new(&project);
    assert_eq!(form.name, "lna-2");
    form.seed = 2;
    let (path, text, inputs) = agentee_view::newlayout::create(&project, &dir, &form).unwrap();
    agentee_view::newlayout::write(&path, &text, inputs.as_ref(), form.seed).unwrap();
    let p = Project::load(&dir).unwrap();
    let l = p.layouts.iter().find(|l| l.name == "lna-2").unwrap();
    assert_eq!(l.item.parts.len(), project.layouts[0].item.parts.len());
    let unplaced: Vec<_> = l.diags.iter().filter(|d| d.message.contains("is not placed")).collect();
    assert!(unplaced.is_empty(), "{unplaced:?}");
    assert!(agentee_view::newlayout::create(&p, &dir, &form).is_err(), "names stay unique");
}

#[test]
fn the_vias_of_a_split_row_are_numbered_as_in_the_file() {
    use agentee_core::layout::{Layout, ViaSource};
    use agentee_view::edit::Editor;
    let numbers = |l: &Layout| {
        let mut v: Vec<String> =
            l.vias.iter().map(|v| format!("{:?} {:.3?} {}", v.source, v.at, v.net)).collect();
        v.sort();
        v
    };
    let ctx = egui::Context::default();
    let dir = lna();
    let path = dir.join("lna.pcb.toml");
    let row = |x: f64| {
        format!("[[vias]]\nnet = \"GND\"\nat = [{x}, 1.0]\ncount = 5\npitch = [0.0, 1.0]\n\n")
    };
    // One row drawn by hand and one in the section of the layout engine, with other vias after each.
    let rows = format!("{}# plan route\n{}# end plan route\n\n[[vias]]", row(1.0), row(2.0));
    let text = std::fs::read_to_string(&path).unwrap().replacen("[[vias]]", &rows, 1);
    for index in [0, 1] {
        for k in 0..5 {
            for how in ["delete", "move", "set"] {
                std::fs::write(&path, &text).unwrap();
                let p = Project::load(&dir).unwrap();
                let mut e = Editor::open(&p, 0).unwrap();
                let source = ViaSource::File { index, k };
                let v = e.layout(&p, 0).vias.iter().find(|v| v.source == source).unwrap().clone();
                match how {
                    "delete" => e.delete_via(&ctx, &p, 0, source, v.at),
                    "move" => e.move_via(&ctx, &p, 0, source, v.at, [v.at[0] + 0.5, v.at[1]]),
                    _ => e.set_via(&ctx, &p, 0, source, v.at, v.net, Some(v.name.clone())),
                }
                let shown = numbers(e.layout(&p, 0));
                assert_ne!(shown, numbers(&p.layouts[0].item), "{how} {source:?} did nothing");
                e.save().unwrap();
                let saved = Project::load(&dir).unwrap();
                assert_eq!(shown, numbers(&saved.layouts[0].item), "{how} {source:?}");
                let file = std::fs::read_to_string(&path).unwrap();
                let engine = file.split("# plan route").nth(1).unwrap();
                let engine = engine.split("# end plan route").next().unwrap();
                let left = if index == 1 { 4 } else { 5 };
                let count: i64 = engine
                    .split("[[vias]]")
                    .skip(1)
                    .map(|t| t.split("count = ").nth(1).map_or(1, |c| c[..1].parse().unwrap()))
                    .sum();
                assert_eq!(count, left, "{how} {source:?}: {engine}");
            }
        }
    }
}
