use std::collections::BTreeSet;

use gpui::{div, prelude::*, px, rgb, rgba, Context, Div, Entity, SharedString, Window};
use gpui_component::{
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    IconName,
};

use super::controls::{button_style, checkbox, danger_button, icon};
use super::{
    button, caption, heading, panel, segment, segmented, snap_stroke_width,
    tokens::{BORDER_WIDTH, SECTION_GAP},
    typography, Action, Colors, Dashboard, Heading,
};
use crate::dashboard::{management::CleanupKind, window::platform};

pub(super) struct State {
    selected: Option<String>,
    artifacts: BTreeSet<String>,
    reset_preferences: bool,
    days: [u32; 2],
    filter: usize,
    query: Option<Entity<InputState>>,
    sort: usize,
    reverse: bool,
}

const READINGS_WIDTH: f32 = 95.;
const RECORDING_WIDTH: f32 = 112.;
const LAST_READING_WIDTH: f32 = 122.;

impl Default for State {
    fn default() -> Self {
        Self {
            selected: None,
            artifacts: BTreeSet::new(),
            reset_preferences: false,
            days: [7, 7],
            filter: 0,
            query: None,
            sort: 0,
            reverse: false,
        }
    }
}

impl Dashboard {
    pub(super) fn manage_page(
        &mut self,
        p: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return div()
                .p_6()
                .child(heading("Manage data", Heading::Page))
                .child(caption("Loading history…", p));
        };
        let inventory = &snapshot.data.inventory;
        let allowed = snapshot.data.management_allowed
            && !self.busy
            && !self.loading
            && self.confirmation.is_none();
        let total = inventory.iter().map(|d| d.samples).sum::<u64>();
        let selected = self
            .manage
            .selected
            .as_ref()
            .and_then(|id| inventory.iter().find(|d| &d.identity == id));
        let query = self.manage.query.get_or_insert_with(|| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search devices"));
            cx.subscribe(&input, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            input
        });
        let search = query.read(cx).value().trim().to_lowercase();
        let mut listed: Vec<_> = inventory
            .iter()
            .filter(|d| {
                let monitored = d.monitored.unwrap_or(true);
                (self.manage.filter == 0 || (self.manage.filter == 1) == monitored)
                    && (d.name.to_lowercase().contains(&search)
                        || d.identity.to_lowercase().contains(&search))
            })
            .collect();
        listed.sort_by(|a, b| {
            let order = match self.manage.sort {
                1 => a.samples.cmp(&b.samples),
                2 => a.last_sample_at.cmp(&b.last_sample_at),
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            }
            .then_with(|| a.identity.cmp(&b.identity));
            if self.manage.reverse {
                order.reverse()
            } else {
                order
            }
        });
        let no_matches = listed.is_empty();
        let sort_header = |column, label: &'static str| {
            let active = self.manage.sort == column;
            Button::new(("manage-sort", column))
                .custom(button_style(p, cx, p.surface, p.border.opacity(0.), p.text))
                .focus(move |style| style.border_color(p.accent))
                .h(px(30.))
                .px_0()
                .justify_start()
                .when(column == 1, |button| button.justify_end())
                .child(caption(label, p).when(active, |label| label.text_color(p.text)))
                .when(active, |button| {
                    let direction = if self.manage.reverse {
                        IconName::ArrowDown
                    } else {
                        IconName::ArrowUp
                    };
                    button.child(icon(direction, p.text))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.manage.reverse = this.manage.sort == column && !this.manage.reverse;
                    this.manage.sort = column;
                    cx.notify();
                }))
        };
        let rule_width = snap_stroke_width(BORDER_WIDTH, window.scale_factor());
        let devices = panel(p)
            .child(heading("Devices", Heading::Section))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(
                        ["All devices", "Monitored", "Paused"]
                            .into_iter()
                            .enumerate()
                            .map(|(filter, label)| {
                                button(
                                    format!("manage-filter-{filter}"),
                                    label,
                                    p,
                                    self.manage.filter == filter,
                                    true,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.manage.filter = filter;
                                        cx.notify();
                                    },
                                ))
                            }),
                    )
                    .child(div().flex_1())
                    .child(Input::new(query).w(px(240.)).bg(p.canvas)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_2()
                    .border_b(rule_width)
                    .border_color(p.border)
                    .child(div().flex_1().child(sort_header(0, "Device")))
                    .child(
                        div()
                            .w(px(READINGS_WIDTH))
                            .flex()
                            .justify_end()
                            .child(sort_header(1, "Readings")),
                    )
                    .child(caption("Status", p).w(px(RECORDING_WIDTH)))
                    .child(
                        div()
                            .w(px(LAST_READING_WIDTH))
                            .child(sort_header(2, "Last reading")),
                    ),
            )
            .child(
                div()
                    .id("management-device-list")
                    .max_h(px(250.))
                    .overflow_y_scroll()
                    .children(listed.into_iter().map(|device| {
                        let identity = device.identity.clone();
                        let active = self.manage.selected.as_ref() == Some(&identity);
                        let (status, status_color) = if !device.monitored.unwrap_or(true) {
                            (
                                "Paused",
                                rgb(if p.dark { 0xe1b85a } else { 0x8a5c15 }).into(),
                            )
                        } else if device.history_recording_enabled {
                            (
                                "Recording",
                                rgb(if p.dark { 0x65d5ab } else { 0x087d51 }).into(),
                            )
                        } else {
                            ("Not recording", p.muted)
                        };
                        div()
                            .id(gpui::SharedString::from(format!("manage-{identity}")))
                            .h(px(42.))
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_2()
                            .border_b(rule_width)
                            .border_color(p.border.opacity(0.65))
                            .bg(if active { p.raised } else { p.surface })
                            .cursor_pointer()
                            .hover(move |style| style.bg(p.raised))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(typography::LABEL_WEIGHT)
                                    .child(device.name.clone()),
                            )
                            .child(
                                caption(platform::grouped_integer(device.samples), p)
                                    .w(px(READINGS_WIDTH))
                                    .text_right(),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .w(px(RECORDING_WIDTH))
                                    .child(
                                        div()
                                            .size(px(6.))
                                            .flex_none()
                                            .rounded_full()
                                            .bg(status_color),
                                    )
                                    .child(caption(status, p)),
                            )
                            .child(
                                caption(
                                    device
                                        .last_sample_at
                                        .map_or_else(|| "No readings".into(), platform::date),
                                    p,
                                )
                                .w(px(LAST_READING_WIDTH)),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.manage.selected = Some(identity.clone());
                                this.manage.reset_preferences = false;
                                cx.notify();
                            }))
                    })),
            )
            .when(no_matches, |div| {
                div.child(
                    caption(
                        if inventory.is_empty() {
                            "No known devices."
                        } else {
                            "No matching devices."
                        },
                        p,
                    )
                    .px_2()
                    .py_2(),
                )
            });
        let details = selected.map(|device| {
            let identity = device.identity.clone();
            let history_id = identity.clone();
            let delete_id = identity.clone();
            let name = device.name.clone();
            let monitored = device.monitored.unwrap_or(true);
            let recording = device.history_recording_enabled;
            let preferences = self.manage.reset_preferences;
            panel(p)
                .child(heading("Device details", Heading::Section))
                .child(heading(device.name.clone(), Heading::Label))
                .child(caption(identity.clone(), p))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            button(
                                "monitor",
                                if monitored {
                                    "Pause monitoring"
                                } else {
                                    "Resume monitoring"
                                },
                                p,
                                false,
                                allowed,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if allowed {
                                        this.request(Action::Monitoring {
                                            identity: identity.clone(),
                                            enabled: !monitored,
                                        });
                                        cx.notify();
                                    }
                                },
                            )),
                        )
                        .child(
                            button(
                                "record",
                                if recording {
                                    "Pause history recording"
                                } else {
                                    "Resume history recording"
                                },
                                p,
                                false,
                                allowed,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if allowed {
                                        this.request(Action::Recording {
                                            identity: history_id.clone(),
                                            enabled: !recording,
                                        });
                                        cx.notify();
                                    }
                                },
                            )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            checkbox("reset-preferences", preferences, allowed, p, p.surface)
                                .child(caption("Reset device preferences", p))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if allowed {
                                        this.manage.reset_preferences =
                                            !this.manage.reset_preferences;
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            danger_button("forget-device", "Review deletion", p, allowed, cx)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if allowed {
                                        this.request(Action::PreviewDevice {
                                            identity: delete_id.clone(),
                                            name: name.clone(),
                                            preferences,
                                        });
                                        cx.notify();
                                    }
                                })),
                        ),
                )
        });
        let cleanup_title = heading("History cleanup", Heading::Section);
        let cleanup = panel(p).child(cleanup_title).children(
            [
                (
                    "Old readings",
                    CleanupKind::OlderThan,
                    &[1, 3, 7, 14, 21, 30][..],
                ),
                (
                    "Inactive devices",
                    CleanupKind::InactiveDevices,
                    &[7, 14, 21][..],
                ),
            ]
            .into_iter()
            .enumerate()
            .map(|(index, (label, kind, choices))| {
                let selected = self.manage.days[index];
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(label))
                    .child(segmented(p).children(choices.iter().map(|&days| {
                        segment(
                            format!("cleanup-{index}-{days}"),
                            format!("{days}d"),
                            p,
                            days == selected,
                            allowed,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if allowed {
                                this.manage.days[index] = days;
                                cx.notify();
                            }
                        }))
                    })))
                    .child(
                        danger_button(
                            SharedString::from(format!("cleanup-{index}")),
                            "Review deletion",
                            p,
                            allowed,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if allowed {
                                this.request(Action::PreviewCleanup(kind, selected));
                                cx.notify();
                            }
                        })),
                    )
            }),
        );
        let diagnostics = match &snapshot.artifacts {
            Some(Ok(files)) => {
                let selected: Vec<_> = files
                    .iter()
                    .filter(|file| self.manage.artifacts.contains(&file.id))
                    .cloned()
                    .collect();
                panel(p)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(heading("Diagnostic files", Heading::Section))
                            .when(!files.is_empty(), |header| {
                                let files = files.clone();
                                header.child(
                                    danger_button(
                                        "delete-all-diagnostics",
                                        "Delete all…",
                                        p,
                                        allowed,
                                        cx,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if allowed {
                                                this.request(Action::ConfirmArtifacts(
                                                    files.clone(),
                                                ));
                                                cx.notify();
                                            }
                                        },
                                    )),
                                )
                            }),
                    )
                    .when(files.is_empty(), |view| {
                        view.child(caption("No diagnostic files.", p))
                    })
                    .children(files.iter().map(|file| {
                        let id = file.id.clone();
                        let checked = self.manage.artifacts.contains(&id);
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                checkbox(
                                    SharedString::from(format!("artifact-{id}")),
                                    checked,
                                    allowed,
                                    p,
                                    p.surface,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if allowed && !this.manage.artifacts.remove(&id) {
                                            this.manage.artifacts.insert(id.clone());
                                        }
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(div().flex_1().min_w_0().truncate().child(file.name.clone()))
                            .child(caption(format!("{} · {} bytes", file.kind, file.bytes), p))
                    }))
                    .when(!selected.is_empty(), |view| {
                        view.child(
                            danger_button(
                                "delete-diagnostics",
                                "Review selected files",
                                p,
                                allowed,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if allowed {
                                        this.request(Action::ConfirmArtifacts(selected.clone()));
                                        cx.notify();
                                    }
                                },
                            )),
                        )
                    })
            }
            Some(Err(error)) => panel(p)
                .child(heading("Diagnostic files", Heading::Section))
                .child(div().text_color(p.danger).child(error.clone())),
            None => panel(p)
                .child(heading("Diagnostic files", Heading::Section))
                .child(caption("Loading files…", p)),
        };
        div().size_full().child(
            div()
                .id("manage-scroll")
                .size_full()
                .overflow_y_scroll()
                .px_6()
                .py_4()
                .flex()
                .flex_col()
                .gap(SECTION_GAP)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(heading("Manage data", Heading::Page))
                        .child(caption(
                            format!(
                                "{} recorded readings · {} devices",
                                platform::grouped_integer(total),
                                platform::grouped_integer(inventory.len() as u64)
                            ),
                            p,
                        )),
                )
                .when(!snapshot.data.management_allowed, |view| {
                    view.child(caption("This database is read-only.", p))
                })
                .child(devices)
                .children(details)
                .child(cleanup)
                .child(diagnostics),
        )
    }

    pub(super) fn confirmation_view(&self, p: Colors, cx: &mut Context<Self>) -> Div {
        let Some(confirmation) = &self.confirmation else {
            return div();
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000088))
            .child(
                div()
                    .id("confirmation-overlay")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude(),
            )
            .child(
                panel(p)
                    .w(px(460.))
                    .max_w_full()
                    .child(heading(confirmation.title.clone(), Heading::Dialog))
                    .child(confirmation.description.clone())
                    .when(!confirmation.impact.is_empty(), |view| {
                        view.child(
                            div()
                                .id("confirmation-impact")
                                .max_h(px(150.))
                                .overflow_y_scroll()
                                .children(
                                    confirmation
                                        .impact
                                        .iter()
                                        .map(|name| caption(name.clone(), p)),
                                ),
                        )
                    })
                    .child(
                        div()
                            .text_color(p.danger)
                            .child("This action is permanent and cannot be undone."),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                button("cancel-operation", "Cancel", p, false, true, cx).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.confirmation = None;
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                danger_button(
                                    "confirm-operation",
                                    confirmation.action,
                                    p,
                                    true,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        if let Some(answer) = this.confirmation.take() {
                                            this.request(Action::Execute(answer.operation));
                                        }
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            )
    }
}
