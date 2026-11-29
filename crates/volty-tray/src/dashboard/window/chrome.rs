use eframe::egui::{
    self, pos2, vec2, PointerButton, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui,
    ViewportCommand, WidgetInfo,
};

use super::super::design::{semibold, BODY_SIZE, DESCRIPTION_SIZE};

pub(super) const DRAG_SENSE: Sense = Sense::CLICK.union(Sense::DRAG);
pub(super) const HEADER_HEIGHT: f32 = super::CONTROL_HEIGHT as f32 + 20.0;

pub(super) fn tab(ui: &mut Ui, label: &str, active: bool, compact: bool) -> Response {
    let size = if compact { DESCRIPTION_SIZE } else { BODY_SIZE };
    let padding = if compact { 10.0 } else { 14.0 };
    let normal = egui::FontId::proportional(size);
    let selected = semibold(size);

    let painter = ui.painter();
    let inactive_text =
        painter.layout_no_wrap(label.to_owned(), normal, egui::Color32::PLACEHOLDER);
    let active_text =
        painter.layout_no_wrap(label.to_owned(), selected, egui::Color32::PLACEHOLDER);
    let label_width = inactive_text.size().x.max(active_text.size().x);
    let (rect, response) = ui.allocate_exact_size(
        vec2(label_width + padding * 2.0, HEADER_HEIGHT),
        Sense::click(),
    );
    response.widget_info(|| WidgetInfo::selected(Role::Tab, ui.is_enabled(), active, label));

    let painter = ui.painter();
    let highlight = rect.shrink2(vec2(1.0, 4.0));
    let accent = super::accent(ui);
    if response.has_focus() {
        painter.rect_stroke(highlight, 4, Stroke::new(1.0, accent), StrokeKind::Inside);
    }

    let text = if active { active_text } else { inactive_text };
    let color = if response.is_pointer_button_down_on() {
        accent
    } else if active || response.hovered() {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    painter.galley(rect.center() - text.size() * 0.5, text, color);

    let progress = ui.ctx().animate_bool(response.id.with("underline"), active);
    if active {
        let width = (label_width + 8.0) * (0.85 + 0.15 * progress);
        let indicator =
            Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 2.5), vec2(width, 3.0));
        painter.rect_filled(indicator, 2, accent);
    }
    response
}

pub(super) fn drag(response: Response) {
    if response.double_clicked_by(PointerButton::Primary) {
        let maximized = response
            .ctx
            .input(|input| input.viewport().maximized.unwrap_or(false));
        response
            .ctx
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if response.drag_started_by(PointerButton::Primary) {
        response.ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

pub(super) fn controls(ui: &mut Ui) {
    let maximized = ui.input(|input| input.viewport().maximized.unwrap_or(false));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (icon, label, command) in [
            (Icon::Close, "Close window", ViewportCommand::Close),
            if maximized {
                (
                    Icon::Restore,
                    "Restore window",
                    ViewportCommand::Maximized(false),
                )
            } else {
                (
                    Icon::Maximize,
                    "Maximize window",
                    ViewportCommand::Maximized(true),
                )
            },
            (
                Icon::Minimize,
                "Minimize window",
                ViewportCommand::Minimized(true),
            ),
        ] {
            let (rect, response) =
                ui.allocate_exact_size(vec2(34.0, super::CONTROL_HEIGHT as f32), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
            let visual = ui.style().interact(&response);
            let color = if matches!(icon, Icon::Close) && response.hovered() {
                ui.visuals().error_fg_color
            } else {
                visual.fg_stroke.color
            };
            let painter = ui.painter();
            if response.hovered() || response.is_pointer_button_down_on() {
                painter.rect_filled(rect, visual.corner_radius, visual.bg_fill);
            }
            if response.has_focus() {
                painter.rect_stroke(
                    rect,
                    visual.corner_radius,
                    Stroke::new(1.0, super::accent(ui)),
                    StrokeKind::Inside,
                );
            }
            let mark = Rect::from_center_size(rect.center(), vec2(10.0, 10.0));
            let stroke = Stroke::new(1.0, color);
            match icon {
                Icon::Close => {
                    painter.line_segment([mark.left_top(), mark.right_bottom()], stroke);
                    painter.line_segment([mark.right_top(), mark.left_bottom()], stroke);
                }
                Icon::Minimize => {
                    painter.hline(mark.x_range(), mark.center().y, stroke);
                }
                Icon::Maximize => {
                    painter.rect_stroke(mark, 0, stroke, StrokeKind::Middle);
                }
                Icon::Restore => {
                    let front =
                        Rect::from_min_max(mark.min + vec2(0.0, 2.0), mark.max - vec2(2.0, 0.0));
                    painter.rect_stroke(front, 0, stroke, StrokeKind::Middle);
                    painter.line(
                        vec![
                            pos2(front.left() + 2.0, front.top()),
                            pos2(front.left() + 2.0, mark.top()),
                            mark.right_top(),
                            pos2(mark.right(), front.bottom() - 2.0),
                            pos2(front.right(), front.bottom() - 2.0),
                        ],
                        stroke,
                    );
                }
            }
            if response.clicked() {
                ui.ctx().send_viewport_cmd(command);
            }
            response.on_hover_text(label);
        }
    });
}

enum Icon {
    Minimize,
    Maximize,
    Restore,
    Close,
}
