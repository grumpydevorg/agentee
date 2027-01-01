use crate::pages::{list_row, nothing_shown, pick_hint};
use agentee_core::project::{Kind, Project};
use agentee_core::testplan::{self, Expect, Plan, Row};
use agentee_core::units::trim;
use egui::{Pos2, Rect, RichText, Sense, Ui, Vec2};
use egui_bench::prelude::*;
use egui_bench::theme::{figure, legend_font};

/// A schematic to plan for, and the layout that has its pads.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub schematic: String,
    pub layout: Option<String>,
}

impl Choice {
    fn label(&self) -> &str {
        self.layout.as_ref().unwrap_or(&self.schematic)
    }
}

#[derive(Default)]
pub struct State {
    generation: Option<u64>,
    choices: Vec<Choice>,
    picked: Option<Choice>,
    plan: Option<Result<Plan, String>>,
    pub selected: Option<String>,
}

fn choices(project: &Project) -> Vec<Choice> {
    let mut all = Vec::new();
    for s in project.schematics.iter().filter(|s| s.item.parent.is_none()) {
        let places = project.layouts.iter().filter(|l| l.item.schematic == s.name);
        let before = all.len();
        all.extend(
            places.map(|l| Choice { schematic: s.name.clone(), layout: Some(l.name.clone()) }),
        );
        if all.len() == before {
            all.push(Choice { schematic: s.name.clone(), layout: None });
        }
    }
    all
}

/// The plan for what is picked, or for the only schematic and its layout.
pub fn plan_for(project: &Project, picked: Option<&Choice>) -> Result<Plan, String> {
    let sch = project.top_schematic(picked.map(|c| c.schematic.as_str()))?;
    testplan::plan_for(project, sch, picked.and_then(|c| c.layout.as_deref()))
}

pub fn bring_up_order(plan: &Plan) -> Vec<&Row> {
    let mut rows: Vec<&Row> = plan.rows.iter().collect();
    rows.sort_by(|a, b| {
        a.order
            .cmp(&b.order)
            .then_with(|| agentee_core::footprint::natural_cmp(&a.reference, &b.reference))
    });
    rows
}

pub fn expected(row: &Row) -> String {
    match &row.expect {
        Expect::Unknown(u) if u == agentee_core::testplan::FIRMWARE => u.clone(),
        Expect::Unknown(_) => "unknown".to_string(),
        Expect::Logic(l) => {
            let t = l.text();
            if t.is_empty() { "logic level".to_string() } else { t }
        }
        Expect::Reading(r) => format!("{} to {} {}", trim(r.min, 3), trim(r.max, 3), r.unit),
    }
}

impl State {
    pub fn load(&mut self, project: &Project) {
        if self.generation == Some(project.generation) {
            return;
        }
        self.generation = Some(project.generation);
        self.choices = choices(project);
        let plan = plan_for(project, self.picked.as_ref());
        // Without a layout picked there is a list to point at. What `plan_for` says names the options of a command.
        let listed = match &self.picked {
            None => !self.choices.is_empty(),
            Some(c) => {
                c.layout.is_none() && self.choices.iter().any(|o| o.schematic == c.schematic)
            }
        };
        let helps = self.choices.iter().any(|c| c.layout.is_some())
            || project.unopened(Kind::Layout).is_empty();
        self.plan = Some(plan.map_err(|why| match listed {
            true => pick_hint(project, &[Kind::Schematic, Kind::Layout], helps),
            false => why,
        }));
        if self.row().is_none() {
            self.selected = None;
        }
    }

    fn plan(&self) -> Option<&Plan> {
        self.plan.as_ref()?.as_ref().ok()
    }

    fn row(&self) -> Option<&Row> {
        let name = self.selected.as_ref()?;
        self.plan()?.rows.iter().find(|r| &r.reference == name)
    }

    fn current(&self) -> Option<&Row> {
        self.row().or_else(|| self.plan().and_then(|p| bring_up_order(p).first().copied()))
    }
}

fn tint(row: &Row) -> egui::Color32 {
    if row.is_unknown() {
        WARN
    } else if row.is_assumed() {
        READOUT
    } else {
        OK
    }
}

pub fn list(ui: &mut Ui, st: &mut State, project: &Project) -> bool {
    st.load(project);
    if st.choices.is_empty() {
        ui.add(egui::Label::new(legend("This project has no schematic to plan tests for.")).wrap());
        return false;
    }
    if st.choices.len() > 1 || st.picked.is_some() || st.plan().is_none() {
        ui.label(legend("boards to test"));
        ui.add_space(6.0);
        let mut picked = None;
        for c in &st.choices {
            if list_row(ui, c.label(), st.picked.as_ref() == Some(c)).clicked() {
                picked = Some(c.clone());
            }
        }
        if picked.is_some() {
            st.picked = picked;
            st.generation = None;
            return true;
        }
        ui.add_space(12.0);
    }
    let Some(plan) = st.plan() else { return false };
    ui.label(legend("pads in bring-up order"));
    ui.add_space(6.0);
    let current = st.current().map(|r| r.reference.clone());
    let rows = bring_up_order(plan);
    if rows.is_empty() {
        ui.add(egui::Label::new(legend("The schematic has no test points.")).wrap());
        return false;
    }
    let mut clicked = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(
        ui,
        24.0,
        rows.len(),
        |ui, range| {
            for r in &rows[range] {
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
                let on = current.as_deref() == Some(r.reference.as_str());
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
                p.circle_filled(Pos2::new(rect.left() + 12.0, rect.center().y), 3.0, tint(r));
                p.text(
                    Pos2::new(rect.left() + 22.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    format!("{}  {}", r.order, r.reference),
                    figure(12.0),
                    if on { VALUE } else { VALUE.gamma_multiply(0.85) },
                );
                p.with_clip_rect(rect).text(
                    Pos2::new(rect.right() - 8.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    &r.net,
                    egui::FontId::proportional(11.5),
                    LEGEND,
                );
                if resp.clicked() {
                    clicked = Some(r.reference.clone());
                }
            }
        },
    );
    let picked = clicked.is_some();
    if picked {
        st.selected = clicked;
    }
    picked
}

pub fn page(ui: &mut Ui, st: &mut State, project: &Project, details: bool) {
    st.load(project);
    let plan = match &st.plan {
        Some(Ok(plan)) => plan,
        Some(Err(why)) => return nothing_shown(ui, why),
        None => return,
    };
    let current = st.current().cloned();
    if details && let Some(row) = &current {
        crate::narrow::side_panel(ui, "test-plan-details", 380.0, 320.0, true, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                side(ui, row);
            });
        });
    }
    let mut clicked = None;
    egui::CentralPanel::no_frame().show(ui, |ui| {
        egui::Frame::NONE
            .inner_margin(egui::Margin { left: 18, right: 14, top: 12, bottom: 0 })
            .show(ui, |ui| {
                ui.label(RichText::new(&plan.design).font(figure(26.0)).color(VALUE));
                ui.label(RichText::new(&plan.summary).font(legend_font(13.0)).color(LEGEND));
                ui.add_space(10.0);
                let rows = bring_up_order(plan);
                let cols = [
                    ("step", 44.0),
                    ("pad", 56.0),
                    ("net", 110.0),
                    ("measure", 80.0),
                    ("expected", 180.0),
                ];
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    let top = ui.cursor().top();
                    crate::narrow::table(ui, &cols, rows.len(), |i, p, r, at| {
                        let row = rows[i];
                        cell(p, r, at(0), cols[0].1, &row.order.to_string(), READOUT);
                        cell(p, r, at(1), cols[1].1, &row.reference, VALUE);
                        cell(p, r, at(2), cols[2].1, &row.net, LEGEND);
                        cell(p, r, at(3), cols[3].1, &row.measure, LEGEND);
                        cell(p, r, at(4), cols[4].1, &expected(row), tint(row));
                    });
                    let rect = ui.min_rect();
                    let resp =
                        ui.interact(rect, ui.make_persistent_id("plan-rows"), Sense::click());
                    if resp.clicked()
                        && let Some(pos) = resp.interact_pointer_pos()
                    {
                        let i = ((pos.y - top - egui_bench::table::ROW_H)
                            / egui_bench::table::ROW_H)
                            .floor();
                        if i >= 0.0 && (i as usize) < rows.len() {
                            clicked = Some(rows[i as usize].reference.clone());
                        }
                    }
                });
            });
    });
    if clicked.is_some() {
        st.selected = clicked;
    }
}

fn side(ui: &mut Ui, row: &Row) {
    card(
        ui,
        Some(tint(row)),
        |ui| {
            Line::new().legend("test point").value(&row.reference).elided(ui);
        },
        |ui| {
            match &row.expect {
                Expect::Reading(r) => {
                    readouts(
                        ui,
                        &[
                            (
                                "nominal",
                                r.nominal.map(|n| trim(n, 3)).unwrap_or_else(|| "-".into()),
                                READOUT,
                            ),
                            ("min", trim(r.min, 3), VALUE),
                            ("max", trim(r.max, 3), VALUE),
                        ],
                    );
                    reading(ui, "unit", r.unit.clone());
                    reading(ui, "basis", r.basis.clone());
                }
                Expect::Logic(l) => {
                    chip(ui, "logic level", OK, true);
                    ui.add(egui::Label::new(legend(&l.text())).wrap());
                    reading(ui, "basis", l.basis.clone());
                }
                Expect::Unknown(why) if why == agentee_core::testplan::FIRMWARE => {
                    chip(ui, why, READOUT, true);
                }
                Expect::Unknown(why) => {
                    chip(ui, "unknown", WARN, true);
                    ui.add(egui::Label::new(legend(why)).wrap());
                }
            }
            reading(ui, "step", row.order.to_string());
            reading(ui, "net", row.net.clone());
            reading(ui, "role", row.role.clone());
            reading(ui, "measure", row.measure.clone());
            if let Some(l) = &row.location {
                reading(
                    ui,
                    "location",
                    format!("{}, {} mm, {}", trim(l.x, 2), trim(l.y, 2), l.side),
                );
            }
            if let Some(n) = &row.nearest {
                reading(ui, "nearest", n.clone());
            }
            if let Some(r) = &row.reason {
                reading(ui, "reason", r.clone());
            }
        },
    );
    if !row.conditions.is_empty() {
        ui.add_space(8.0);
        ui.label(legend("conditions"));
        for c in &row.conditions {
            ui.add(egui::Label::new(RichText::new(c).size(12.5).color(VALUE)).wrap());
        }
    }
    if !row.unpowered.is_empty() {
        ui.add_space(8.0);
        ui.label(legend("unpowered until"));
        for c in &row.unpowered {
            ui.add(egui::Label::new(RichText::new(c).size(12.5).color(WARN)).wrap());
        }
    }
    if !row.source.is_empty() {
        ui.add_space(8.0);
        ui.label(legend("sources"));
        for s in &row.source {
            ui.horizontal_wrapped(|ui| {
                let tone = if s.confidence == "assumed" { READOUT } else { OK };
                chip(ui, &s.confidence, tone, true);
                ui.label(
                    RichText::new(format!("{}: {}", s.kind, s.detail)).size(12.0).color(LEGEND),
                );
            });
        }
    }
}
