use crate::task::{Step, Task};
use agentee_core::project::Project;
use egui::Ui;
use egui_bench::prelude::*;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct Form {
    pub name: String,
    pub board: String,
    pub schematic: String,
    pub place: bool,
    pub seed: u64,
    state: State,
}

enum State {
    Filling { failed: Option<String> },
    Placing { since: Instant, task: Task<Result<String, String>> },
}

pub enum Outcome {
    Open,
    Cancelled,
    Created(String),
}

impl Form {
    pub fn new(project: &Project) -> Form {
        let schematic = tops(project).first().cloned().unwrap_or_default();
        let board = project.boards.first().map(|b| b.name.clone()).unwrap_or_default();
        let taken = |n: &str| project.layouts.iter().any(|l| l.name == n);
        let name = (1..)
            .map(|k| if k == 1 { schematic.clone() } else { format!("{schematic}-{k}") })
            .find(|n| !n.is_empty() && !taken(n))
            .unwrap_or_else(|| "layout".into());
        let state = State::Filling { failed: None };
        Form { name, board, schematic, place: true, seed: 1, state }
    }

    /// Gives the name of the layout once it is written.
    fn poll(&mut self) -> Option<String> {
        let state = std::mem::replace(&mut self.state, State::Filling { failed: None });
        let failed = match state {
            State::Placing { since, task } => match task.poll() {
                Step::Running(task) => {
                    self.state = State::Placing { since, task };
                    return None;
                }
                Step::Done(Ok(name)) => return Some(name),
                Step::Done(Err(e)) => Some(e),
                Step::Died => Some("making the layout crashed and wrote nothing".into()),
            },
            State::Filling { failed } => failed,
        };
        self.state = State::Filling { failed };
        None
    }
}

fn tops(project: &Project) -> Vec<String> {
    project.schematics.iter().filter(|s| s.item.parent.is_none()).map(|s| s.name.clone()).collect()
}

fn file_stem(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' })
        .collect()
}

pub fn create(
    project: &Project,
    root: &Path,
    f: &Form,
) -> Result<(PathBuf, String, Option<agentee_core::project::LayoutInputs>), String> {
    let name = f.name.trim();
    if name.is_empty() {
        return Err("name the layout".into());
    }
    if project.layouts.iter().any(|l| l.name == name) {
        return Err(format!("a layout named `{name}` exists"));
    }
    let path =
        root.join(format!("{}{}", file_stem(name), agentee_core::project::Kind::Layout.ext()));
    if path.exists() {
        return Err(format!("{} exists", path.display()));
    }
    let board = project
        .boards
        .iter()
        .find(|b| b.name == f.board)
        .ok_or_else(|| format!("no board named `{}`", f.board))?;
    let sch = project
        .schematics
        .iter()
        .find(|s| s.name == f.schematic)
        .ok_or_else(|| format!("no schematic named `{}`", f.schematic))?;
    let text = agentee_layout::start::starter(name, &board.item, &sch.item);
    let inputs =
        if f.place { Some(project.inputs_for(&path, &f.board, &f.schematic)?) } else { None };
    Ok((path, text, inputs))
}

pub fn show(ctx: &egui::Context, project: &Project, root: &Path, f: &mut Form) -> Outcome {
    if let Some(name) = f.poll() {
        return Outcome::Created(name);
    }
    let mut out = Outcome::Open;
    egui::Modal::new(egui::Id::unique("new-layout"))
        .backdrop_color(egui::Color32::from_black_alpha(150))
        .show(ctx, |ui: &mut Ui| {
            ui.set_width(380.0);
            modal_title(ui, "new layout");
            let busy = matches!(f.state, State::Placing { .. });
            ui.add_enabled_ui(!busy, |ui| {
                row(ui, "name", |ui| {
                    field(ui, &mut f.name, "name");
                });
                row(ui, "board", |ui| {
                    choice(
                        ui,
                        "new-board",
                        &mut f.board,
                        project.boards.iter().map(|b| (b.name.clone(), b.name.clone())),
                    );
                });
                row(ui, "schematic", |ui| {
                    choice(
                        ui,
                        "new-sch",
                        &mut f.schematic,
                        tops(project).into_iter().map(|s| (s.clone(), s)),
                    );
                });
                ui.checkbox(&mut f.place, "place every part with the placer");
                if f.place {
                    row(ui, "seed", |ui| {
                        ui.add(egui::DragValue::new(&mut f.seed).range(1..=1_000_000));
                    });
                }
            });
            match &f.state {
                State::Placing { since, .. } => {
                    readouts(
                        ui,
                        &[("placing", format!("{:.0} s", since.elapsed().as_secs_f32()), READOUT)],
                    );
                    ctx.request_repaint_after(std::time::Duration::from_millis(250));
                }
                State::Filling { failed: Some(e) } => status(ui, false, e),
                State::Filling { failed: None } => {}
            }
            footer(ui, |ui| {
                if ui
                    .add(Key::new("create").solid(READOUT).min_width(100.0).enabled(!busy))
                    .clicked()
                {
                    f.state = match create(project, root, f) {
                        Ok((path, text, inputs)) => {
                            let (name, seed) = (f.name.trim().to_string(), f.seed);
                            let task = Task::spawn(ctx, move || {
                                write(&path, &text, inputs.as_ref(), seed).map(|_| name)
                            });
                            State::Placing { since: Instant::now(), task }
                        }
                        Err(e) => State::Filling { failed: Some(e) },
                    };
                }
                if ui
                    .add(Key::new("cancel").outline(VALUE).min_width(100.0).enabled(!busy))
                    .clicked()
                {
                    out = Outcome::Cancelled;
                }
            });
        });
    out
}

pub fn write(
    path: &Path,
    text: &str,
    inputs: Option<&agentee_core::project::LayoutInputs>,
    seed: u64,
) -> Result<(), String> {
    let text = match inputs {
        Some(inputs) => {
            let opts = agentee_core::place::PlaceOptions { seed, ..Default::default() };
            agentee_layout::start::place_text(inputs, text, &opts)?.0
        }
        None => text.to_string(),
    };
    agentee_core::vfs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::testing::{crash, until};

    #[test]
    fn a_crashed_placer_gives_the_form_back_and_says_so() {
        let ctx = egui::Context::default();
        let mut f = Form::new(&Project::default());
        f.state = State::Placing { since: Instant::now(), task: crash(&ctx) };
        until(|| {
            assert!(f.poll().is_none(), "nothing was created");
            matches!(f.state, State::Filling { .. })
        });
        assert!(matches!(&f.state, State::Filling { failed: Some(e) } if e.contains("crashed")));
    }
}
