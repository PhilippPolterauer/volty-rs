use std::sync::Arc;

use eframe::egui::{vec2, Color32, FontId, Galley, Rect, Response, Shape, Stroke, StrokeKind, Ui};

use super::super::design::{medium, semibold};
use super::accent;

pub(super) const RADIUS: u8 = 6;
pub(super) const SIDEBAR_INSET: f32 = 10.0;

pub(super) fn label_font(size: f32, selected: bool) -> FontId {
    if selected {
        semibold(size)
    } else {
        medium(size)
    }
}

pub(super) fn tab_label(ui: &Ui, label: &str, size: f32, selected: bool) -> (Arc<Galley>, f32) {
    let layout = |selected| {
        ui.painter().layout_no_wrap(
            label.to_owned(),
            label_font(size, selected),
            Color32::PLACEHOLDER,
        )
    };
    let text = layout(selected);
    // Reserve both weights so tabs stay in place when selection changes.
    let width = text.size().x.max(layout(!selected).size().x);
    (text, width)
}

pub(super) fn surface(
    ui: &Ui,
    rect: Rect,
    response: &Response,
    base: Color32,
    selected: bool,
) -> Shape {
    let visuals = ui.visuals();
    let accent = accent(ui);
    let pressed = response.is_pointer_button_down_on();
    let hovered = response.hovered();
    let fill = match (selected, pressed, hovered) {
        (true, true, _) => base.lerp_to_gamma(accent, 0.22),
        (true, false, true) => base.lerp_to_gamma(accent, 0.14),
        (true, false, false) => base.lerp_to_gamma(accent, 0.09),
        (false, true, _) => visuals.widgets.hovered.bg_fill.lerp_to_gamma(accent, 0.14),
        (false, false, true) => visuals.widgets.hovered.weak_bg_fill,
        (false, false, false) => base,
    };
    let border = if response.has_focus() {
        Stroke::new(2.0, accent)
    } else if selected {
        Stroke::new(1.0, visuals.window_stroke.color.lerp_to_gamma(accent, 0.32))
    } else {
        Stroke::NONE
    };
    let background = Shape::rect_filled(rect, RADIUS, fill);
    let outline = Shape::rect_stroke(rect, RADIUS, border, StrokeKind::Inside);
    let mark = if selected {
        let indicator_rect = Rect::from_min_size(
            rect.left_top() + vec2(1.0, 5.0),
            vec2(3.0, rect.height() - 10.0),
        );
        Shape::rect_filled(indicator_rect, 2, accent)
    } else {
        Shape::Noop
    };
    Shape::Vec(vec![background, outline, mark])
}

pub(super) fn icon_color(ui: &Ui, selected: bool) -> Color32 {
    if selected {
        accent(ui)
    } else {
        ui.visuals().weak_text_color()
    }
}
