use egui::{Color32, Context, FontId, Painter, Rect, Ui, Vec2};
use egui_bench::table::Table;
use egui_bench::theme::CHASSIS;

pub const NARROW_W: f32 = 900.0;
const STACKED_SHARE: f32 = 0.3;
const MODAL_MARGIN: f32 = 32.0;

pub fn narrow(ctx: &Context) -> bool {
    ctx.content_rect().width() < NARROW_W
}

pub fn modal_width(ctx: &Context, want: f32) -> f32 {
    want.min(ctx.content_rect().width() - MODAL_MARGIN)
}

pub fn side_panel(
    ui: &mut Ui,
    id: &'static str,
    width: f32,
    min_width: f32,
    interactive: bool,
    body: impl FnOnce(&mut Ui),
) {
    let frame = egui::Frame::NONE.fill(CHASSIS).inner_margin(egui::Margin::symmetric(10, 8));
    let panel = if interactive && narrow(ui.ctx()) {
        egui::Panel::bottom(egui::Id::unique((id, "below")))
            .default_size(ui.available_height() * STACKED_SHARE)
    } else {
        egui::Panel::right(egui::Id::unique(id)).default_size(width).min_size(min_width)
    };
    panel.resizable(interactive).frame(frame).show(ui, body);
}

pub fn table(
    ui: &mut Ui,
    cols: &[(&str, f32)],
    rows: usize,
    row: impl FnMut(usize, &Painter, Rect, &dyn Fn(usize) -> f32),
) {
    let need: f32 = cols.iter().map(|c| c.1).sum::<f32>() + 6.0;
    wide(ui, need, |ui| {
        Table::new(cols, rows).show(ui, row);
    });
}

pub fn wide(ui: &mut Ui, need: f32, body: impl FnOnce(&mut Ui)) {
    if narrow(ui.ctx()) && need > ui.available_width() {
        egui::ScrollArea::horizontal().id_salt(ui.next_auto_id()).show(ui, |ui| {
            ui.set_min_width(need);
            body(ui);
        });
    } else {
        body(ui);
    }
}

pub fn canvas_hint(p: &Painter, rect: Rect, lift: f32, text: String, size: f32, color: Color32) {
    if !narrow(p.ctx()) {
        canvas_caption(p, rect, lift, text, size, color);
    }
}

pub fn canvas_caption(p: &Painter, rect: Rect, lift: f32, text: String, size: f32, color: Color32) {
    let galley = p.layout(text, FontId::proportional(size), color, rect.width() - 16.0);
    let at = rect.left_bottom() + Vec2::new(8.0, -lift - galley.size().y);
    p.galley(at, galley, color);
}
