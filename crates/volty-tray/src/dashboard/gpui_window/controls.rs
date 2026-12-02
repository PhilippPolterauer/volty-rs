use std::borrow::Cow;

use gpui::{
    div, prelude::*, px, App, AssetSource, Div, ElementId, Hsla, MouseButton, SharedString,
};
use gpui_component::{
    button::{Button, ButtonCustomVariant, ButtonVariants},
    checkbox::Checkbox,
    switch::Switch,
    Disableable, Icon, IconName, Sizable,
};

use super::{
    tokens::{BORDER_WIDTH, CONTROL_RADIUS, SEGMENT_GAP, SEGMENT_INSET},
    typography, Colors,
};

pub(super) fn button_style(
    p: Colors,
    cx: &App,
    fill: Hsla,
    border: Hsla,
    text: Hsla,
) -> ButtonCustomVariant {
    ButtonCustomVariant::new(cx)
        .color(fill)
        .border(border)
        .foreground(text)
        .hover(fill.blend(p.text.opacity(0.08)))
        .active(fill.blend(p.text.opacity(0.15)))
}

fn control(
    id: impl Into<ElementId>,
    p: Colors,
    cx: &App,
    fill: Hsla,
    border: Hsla,
    text: Hsla,
    enabled: bool,
) -> Button {
    Button::new(id)
        .custom(button_style(p, cx, fill, border, text))
        .disabled(!enabled)
        .rounded(CONTROL_RADIUS)
        .border(BORDER_WIDTH)
        .focus(move |style| style.border_color(p.accent))
        .when(!enabled, |control| control.bg(fill).border_color(border))
}

pub(super) fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    p: Colors,
    selected: bool,
    enabled: bool,
    cx: &App,
) -> Button {
    let (fill, border, text) = if !enabled {
        (p.surface, p.border, p.muted.opacity(0.6))
    } else if selected {
        (p.raised.blend(p.accent.opacity(0.08)), p.accent, p.text)
    } else {
        (p.raised, p.border, p.text)
    };
    control(id.into(), p, cx, fill, border, text, enabled)
        .h(px(32.))
        .px_3()
        .child(label_element(label, text))
}

pub(super) fn danger_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    p: Colors,
    enabled: bool,
    cx: &App,
) -> Button {
    let (fill, border, text) = if enabled {
        (p.raised, p.danger.opacity(0.65), p.danger)
    } else {
        (p.surface, p.border, p.muted.opacity(0.6))
    };
    control(id, p, cx, fill, border, text, enabled)
        .h(px(32.))
        .px_3()
        .child(label_element(label, text))
}

pub(super) fn segmented(p: Colors) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(SEGMENT_GAP)
        .p(SEGMENT_INSET)
        .rounded(CONTROL_RADIUS)
        .bg(p.canvas)
        .border(BORDER_WIDTH)
        .border_color(p.border)
}

pub(super) fn segment(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    p: Colors,
    selected: bool,
    enabled: bool,
    cx: &App,
) -> Button {
    let (fill, text) = if !enabled {
        (p.canvas, p.muted.opacity(0.6))
    } else if selected {
        (p.raised, p.accent)
    } else {
        (p.canvas, p.muted)
    };
    control(id.into(), p, cx, fill, p.border.opacity(0.), text, enabled)
        .h(px(27.))
        .px_2()
        .child(label_element(label, text))
}

fn label_element(label: impl Into<SharedString>, text: Hsla) -> Div {
    div()
        .text_size(typography::SMALL)
        .font_weight(typography::LABEL_WEIGHT)
        .text_color(text)
        .child(label.into())
}

pub(super) fn icon_button(
    id: impl Into<ElementId>,
    name: IconName,
    p: Colors,
    enabled: bool,
    cx: &App,
) -> Button {
    let text = if enabled {
        p.text
    } else {
        p.muted.opacity(0.6)
    };
    let fill = if enabled { p.raised } else { p.surface };
    control(id, p, cx, fill, p.border, text, enabled)
        .size(px(28.))
        .p_0()
        .child(icon(name, text))
}

pub(super) fn icon(name: IconName, text: Hsla) -> Icon {
    Icon::new(name).with_size(px(14.)).text_color(text)
}

pub(super) fn toggle(
    id: &'static str,
    checked: bool,
    enabled: bool,
    p: Colors,
    cx: &App,
) -> Button {
    control(id, p, cx, p.surface, p.border.opacity(0.), p.text, enabled)
        .h(px(28.))
        .px_1()
        .child(Switch::new("track").checked(checked).disabled(!enabled))
}

pub(super) fn checkbox(
    id: impl Into<ElementId>,
    checked: bool,
    enabled: bool,
    p: Colors,
    fill: Hsla,
) -> Checkbox {
    Checkbox::new(id)
        .checked(checked)
        .disabled(!enabled)
        .items_center()
        .rounded(px(4.))
        .p_0p5()
        .border_1()
        .border_color(p.border.opacity(0.))
        .focus(move |style| style.border_color(p.accent))
        .when(enabled, |checkbox| {
            checkbox
                .hover(move |style| style.bg(fill.blend(p.text.opacity(0.08))))
                .active(move |style| style.bg(fill.blend(p.text.opacity(0.15))))
        })
        .when(!enabled, |checkbox| {
            checkbox.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        })
}

// gpui-component resolves its icons through the application's asset source.
pub(super) struct ControlIcons;

impl AssetSource for ControlIcons {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let Some((_, shape)) = ICONS.iter().find(|(name, _)| *name == path) else {
            return Ok(None);
        };
        Ok(Some(Cow::Owned(format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path d="{shape}" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
        ).into_bytes())))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| (*name).into())
            .collect())
    }
}

const ICONS: &[(&str, &str)] = &[
    ("icons/arrow-down.svg", "M12 5v14m-5-5 5 5 5-5"),
    ("icons/arrow-up.svg", "M12 19V5m-5 5 5-5 5 5"),
    ("icons/check.svg", "m5 12 4 4L19 6"),
    ("icons/chevron-down.svg", "m6 9 6 6 6-6"),
    ("icons/chevron-up.svg", "m6 15 6-6 6 6"),
    ("icons/chevron-left.svg", "m15 6-6 6 6 6"),
    ("icons/chevron-right.svg", "m9 6 6 6-6 6"),
    ("icons/copy.svg", "M8 16H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v3M10 8h9a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-9a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2Z"),
    ("icons/close.svg", "m6 6 12 12M18 6 6 18"),
];
