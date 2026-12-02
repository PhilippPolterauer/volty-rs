use std::time::Duration;

use gpui::{
    div, prelude::*, px, rgb, Animation, AnimationExt, Context, Div, Hsla, SharedString, Window,
};
use gpui_component::{
    button::{Button, ButtonCustomVariant, ButtonVariants},
    switch::Switch,
};

use super::{caption, heading, metric, panel, typography, AppTheme, Colors, Dashboard, Heading};

pub(super) struct State {
    samples: [Sample; 4],
    animate: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            samples: [Sample::default(); 4],
            animate: true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Device(bool),
    Settings(bool),
    Scope(bool),
    Charging,
}

#[derive(Clone, Copy, Default)]
struct Sample {
    headset: bool,
    alerts: bool,
    focused: bool,
    charging_only: bool,
    last_change: Option<Choice>,
    revision: usize,
}

impl Sample {
    fn choose(&mut self, choice: Choice) {
        let (current, value) = match choice {
            Choice::Device(value) => (&mut self.headset, value),
            Choice::Settings(value) => (&mut self.alerts, value),
            Choice::Scope(value) => (&mut self.focused, value),
            Choice::Charging => {
                let value = !self.charging_only;
                (&mut self.charging_only, value)
            }
        };
        if *current != value {
            *current = value;
            self.last_change = Some(choice);
            self.revision += 1;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Soft,
    Outline,
    Edge,
    Flat,
}

impl Style {
    const ALL: [Self; 4] = [Self::Soft, Self::Outline, Self::Edge, Self::Flat];

    fn description(self) -> (&'static str, &'static str) {
        match self {
            Self::Soft => (
                "Soft fill",
                "Tinted selections, soft corners, and a slight lift.",
            ),
            Self::Outline => ("Fine outline", "Crisp borders on quiet, flatter surfaces."),
            Self::Edge => (
                "Integrated edge",
                "An accent that follows the rounded border.",
            ),
            Self::Flat => (
                "Flat groups",
                "Shared surfaces with a minimal selection cue.",
            ),
        }
    }

    fn radius(self) -> f32 {
        match self {
            Self::Soft => 11.,
            Self::Outline => 5.,
            Self::Edge | Self::Flat => 8.,
        }
    }
}

impl State {
    pub(super) fn render(&self, p: Colors, window: &Window, cx: &mut Context<Dashboard>) -> Div {
        let columns = if window.viewport_size().width >= px(810.) {
            2
        } else {
            1
        };
        div().flex_1().min_h_0().child(
            div()
                .id("control-preview-scroll")
                .size_full()
                .overflow_y_scroll()
                .p_4()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .justify_between()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .child(heading("Buttons & cards", Heading::Page))
                                        .child(caption(
                                            "Try hover, press, and keyboard focus in each style.",
                                            p,
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_3()
                                        .child(
                                            super::segmented(p).children(
                                                [
                                                    ("Dark", AppTheme::Dark, p.dark),
                                                    ("Light", AppTheme::Light, !p.dark),
                                                ]
                                                .map(|(label, theme, selected)| {
                                                    super::segment(label, label, p, selected, true)
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.theme = theme;
                                                                this.sync_theme(window, cx);
                                                                cx.notify();
                                                            },
                                                        ))
                                                }),
                                            ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .gap_2()
                                                .items_center()
                                                .child(caption("Animations", p))
                                                .child(
                                                    Switch::new("control-preview-motion")
                                                        .checked(self.animate)
                                                        .on_click(cx.listener(
                                                            |this, on: &bool, _, cx| {
                                                                if let Some(state) =
                                                                    &mut this.controls
                                                                {
                                                                    state.animate = *on;
                                                                    for sample in &mut state.samples
                                                                    {
                                                                        sample.last_change = None;
                                                                    }
                                                                    cx.notify();
                                                                }
                                                            },
                                                        )),
                                                ),
                                        ),
                                ),
                        )
                        .children(Style::ALL.chunks(columns).enumerate().map(|(row, styles)| {
                            div().flex().gap_3().children(styles.iter().enumerate().map(
                                |(column, &style)| {
                                    let index = row * columns + column;
                                    Example {
                                        index,
                                        style,
                                        sample: self.samples[index],
                                        animate: self.animate,
                                        palette: p,
                                    }
                                    .render(cx)
                                },
                            ))
                        })),
                ),
        )
    }
}

struct Example {
    index: usize,
    style: Style,
    sample: Sample,
    animate: bool,
    palette: Colors,
}

impl Example {
    fn render(&self, cx: &Context<Dashboard>) -> Div {
        let p = self.palette;
        let (name, description) = self.style.description();
        panel(p)
            .flex_1()
            .min_w_0()
            .gap_3()
            .bg(p.canvas)
            .child(
                div()
                    .child(heading(name, Heading::Section))
                    .child(caption(description, p)),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .when(self.style == Style::Flat, |row| {
                        row.border_1().border_color(p.border).rounded_md().p_1()
                    })
                    .children([false, true].map(|headset| self.device(headset, cx))),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .when(self.style == Style::Flat, |row| {
                        row.border_b_1().border_color(p.border)
                    })
                    .child(self.control(
                        "Battery alerts",
                        Choice::Settings(true),
                        self.sample.alerts,
                        cx,
                    ))
                    .child(self.control(
                        "Appearance & tray",
                        Choice::Settings(false),
                        !self.sample.alerts,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        super::segmented(p)
                            .when(self.style == Style::Flat, |track| {
                                track.border_0().bg(p.canvas)
                            })
                            .child(self.control(
                                "Visible devices",
                                Choice::Scope(false),
                                !self.sample.focused,
                                cx,
                            ))
                            .child(self.control(
                                "Focused device",
                                Choice::Scope(true),
                                self.sample.focused,
                                cx,
                            )),
                    )
                    .child(self.control(
                        "Charging only",
                        Choice::Charging,
                        self.sample.charging_only,
                        cx,
                    )),
            )
    }

    fn device(&self, headset: bool, cx: &Context<Dashboard>) -> Button {
        let p = self.palette;
        let choice = Choice::Device(headset);
        let selected = headset == self.sample.headset;
        let (name, value, status, color) = if headset {
            (
                "Studio headset",
                68,
                "Charging",
                rgb(if p.dark { 0x83dcb0 } else { 0x167556 }).into(),
            )
        } else {
            ("G502 X PLUS", 52, "7d 4h left", p.accent)
        };
        let meter = div().h(px(3.)).w_full().rounded_full().bg(p.border);
        let fill = |fraction| {
            div()
                .h_full()
                .rounded_full()
                .bg(color)
                .w(gpui::relative(fraction))
        };
        let level = value as f32 / 100.;
        let meter = if self.animate && self.sample.last_change == Some(choice) {
            meter.child(fill(level).with_animation(
                ("control-meter", self.sample.revision),
                transition(),
                move |bar, t| bar.w(gpui::relative(level * (0.78 + 0.22 * t))),
            ))
        } else {
            meter.child(fill(level))
        };
        self.control_button(name, choice, selected, color, cx)
            .flex_1()
            .min_w_0()
            .h(px(86.))
            .px_3()
            .justify_start()
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(heading(name, Heading::Label).text_color(p.text))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_baseline()
                            .gap_1()
                            .child(metric(format!("{value}%"), true).text_color(color))
                            .child(
                                caption(status, p)
                                    .when(headset, |label| label.text_color(amber(p))),
                            ),
                    )
                    .child(meter),
            )
    }

    fn control(
        &self,
        label: &'static str,
        choice: Choice,
        selected: bool,
        cx: &Context<Dashboard>,
    ) -> Button {
        let p = self.palette;
        let accent = if choice == Choice::Charging {
            amber(p)
        } else {
            p.accent
        };
        let button = self
            .control_button(label, choice, selected, accent, cx)
            .h(px(28.))
            .px_2();
        let text = div()
            .text_size(typography::SMALL)
            .text_color(if selected {
                if choice == Choice::Charging {
                    accent
                } else {
                    p.text
                }
            } else {
                p.muted
            })
            .child(label);
        if self.animate && selected && self.sample.last_change == Some(choice) {
            button.child(text.with_animation(
                ("control-selection", self.sample.revision),
                transition(),
                |text, t| text.opacity(0.55 + 0.45 * t),
            ))
        } else {
            button.child(text)
        }
    }

    fn control_button(
        &self,
        label: &'static str,
        choice: Choice,
        selected: bool,
        accent: Hsla,
        cx: &Context<Dashboard>,
    ) -> Button {
        let p = self.palette;
        let edge =
            self.style == Style::Edge && matches!(choice, Choice::Device(_) | Choice::Settings(_));
        let card = matches!(choice, Choice::Device(_));
        let charging = choice == Choice::Charging;
        let fill = match (self.style, selected) {
            (_, true) if charging => p.surface.blend(accent.opacity(0.15)),
            (Style::Soft, true) => p.surface.blend(accent.opacity(0.18)),
            (Style::Outline, true) => p.surface,
            (_, true) => p.raised,
            (Style::Soft | Style::Edge, false) if card => p.surface,
            _ => p.canvas.opacity(0.),
        };
        let border = match self.style {
            _ if charging && selected => accent.opacity(0.55),
            Style::Edge if selected && edge => accent,
            Style::Outline if selected => accent,
            Style::Outline | Style::Edge if card || charging => p.border,
            Style::Soft if selected && card => accent.opacity(0.45),
            _ => p.border.opacity(0.),
        };
        let index = self.index;
        Button::new(SharedString::from(format!("control-{index}-{label}")))
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(fill)
                    .border(border)
                    .foreground(if selected && charging {
                        accent
                    } else if selected || card {
                        p.text
                    } else {
                        p.muted
                    })
                    .hover(if selected {
                        fill.blend(p.text.opacity(0.08))
                    } else {
                        p.raised.blend(p.text.opacity(0.06))
                    })
                    .active(p.raised.blend(accent.opacity(0.25)))
                    .shadow(self.style == Style::Soft && card),
            )
            .rounded(px(self.style.radius()))
            .border_1()
            .when(edge, |button| button.border_l(px(3.)))
            .when(
                self.style == Style::Flat && selected && matches!(choice, Choice::Settings(_)),
                |button| {
                    button
                        .border_color(accent)
                        .border_t_0()
                        .border_l_0()
                        .border_r_0()
                },
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(state) = &mut this.controls {
                    state.samples[index].choose(choice);
                    cx.notify();
                }
            }))
    }
}

fn transition() -> Animation {
    Animation::new(Duration::from_millis(180)).with_easing(|t| 1. - (1. - t).powi(3))
}

fn amber(p: Colors) -> Hsla {
    rgb(if p.dark { 0xf3cb6e } else { 0x86560a }).into()
}
