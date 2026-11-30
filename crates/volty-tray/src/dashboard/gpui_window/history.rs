mod plot;

use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::{Arc, LazyLock},
};

use gpui::{
    canvas, div, fill, img, point, prelude::*, px, quad, rgb, size, uniform_list, Bounds,
    ClipboardItem, Context, Div, FontWeight, Hsla, PathBuilder, Pixels, RenderImage,
    UniformListScrollHandle, Window,
};
use gpui_component::{
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    scroll::{Scrollbar, ScrollbarShow},
    switch::Switch,
};

use super::{button, caption, heading, left_accent, panel, Colors, Dashboard, Snapshot};
use crate::dashboard::{
    live::{LiveDevice, LiveLevel},
    model::{DashboardData, DashboardPoint, SECONDS_PER_DAY},
    window::{
        chart::{forecast_available, voltage, TimeRange, FORECAST_NAMES},
        platform,
        worker::Export,
    },
};

#[derive(Default)]
pub(super) struct State {
    focused: Option<String>,
    compared: BTreeSet<String>,
    colors: BTreeMap<String, usize>,
    initialized: bool,
    query: Option<gpui::Entity<InputState>>,
    plot: Rc<Cell<Bounds<Pixels>>>,
    zoom: Option<TimeRange>,
    hovered: Option<i64>,
    hover_readings_collapsed: bool,
    selecting: bool,
    drag_start: Option<i64>,
    selection: Option<TimeRange>,
    interval_readings: bool,
    forecasts: [bool; 3],
    forecast_enabled: bool,
    hide_markers: bool,
    show_devices_in_short_window: bool,
    cadence: Vec<Option<i64>>,
    hide_charging: bool,
    hide_thresholds: bool,
    bridge_gaps: bool,
    expanded: bool,
    collapsed: bool,
    filter: usize,
    sort: usize,
    ascending: bool,
    scroll: UniformListScrollHandle,
    scroll_area: gpui::ScrollHandle,
    rows: Option<(ReadingsKey, Arc<Vec<Reading>>)>,
    selected: Option<(String, DashboardPoint)>,
    pub(super) exporting: bool,
}

type Reading = (usize, usize);

#[derive(Clone, Copy)]
struct ChartViewport {
    full: TimeRange,
    range: TimeRange,
    now: i64,
}

#[derive(PartialEq, Eq)]
struct ReadingsKey {
    snapshot: usize,
    filter: usize,
    sort: usize,
    focused: Option<String>,
    compared: BTreeSet<String>,
    interval: Option<(i64, i64)>,
}

impl State {
    fn color_slot(&self, identity: &str) -> usize {
        self.colors.get(identity).copied().unwrap_or(usize::MAX)
    }
    pub(super) fn install(&mut self, data: &DashboardData, live: Option<&[LiveDevice]>) {
        if !self.focused.as_ref().is_some_and(|id| {
            data.devices.iter().any(|d| &d.identity == id)
                || data.inventory.iter().any(|d| &d.identity == id)
                || live.is_some_and(|live| live.iter().any(|d| &d.identity == id))
        }) {
            self.focused = data
                .inventory
                .iter()
                .find(|d| d.pinned)
                .filter(|pinned| data.devices.iter().any(|d| d.identity == pinned.identity))
                .map(|d| d.identity.clone())
                .or_else(|| data.devices.first().map(|d| d.identity.clone()))
                .or_else(|| {
                    live.and_then(|live| live.first())
                        .map(|d| d.identity.clone())
                })
                .or_else(|| data.inventory.first().map(|d| d.identity.clone()));
        }
        if !self.initialized {
            self.initialized = true;
            self.compared.extend(self.focused.clone());
            self.compared.extend(
                data.devices
                    .iter()
                    .filter(|d| self.focused.as_ref() != Some(&d.identity))
                    .take(if self.focused.is_some() { 2 } else { 3 })
                    .map(|d| d.identity.clone()),
            );
        }
        if self.colors.is_empty() {
            self.colors.extend(self.focused.clone().map(|id| (id, 0)));
        }
        for id in data
            .inventory
            .iter()
            .map(|d| &d.identity)
            .chain(live.unwrap_or_default().iter().map(|d| &d.identity))
        {
            let next = self.colors.len();
            self.colors.entry(id.clone()).or_insert(next);
        }
        self.selected = self.selected.take().filter(|(id, point)| {
            data.devices
                .iter()
                .find(|device| &device.identity == id)
                .is_some_and(|device| device.points.iter().any(|current| current == point))
        });
        self.cadence = data
            .devices
            .iter()
            .map(|device| plot::sampling_cadence(&device.points))
            .collect();
        self.rows = None;
    }

    fn range(&self, snapshot: &Snapshot, now: i64) -> (TimeRange, TimeRange) {
        let visible = || {
            snapshot
                .data
                .devices
                .iter()
                .filter(|device| self.compared.contains(&device.identity))
        };
        let latest = visible()
            .map(|d| d.last_at)
            .max()
            .unwrap_or(snapshot.data.generated_at);
        let generated = snapshot.data.generated_at.max(latest);
        let start = if snapshot.data.window_days == u32::MAX {
            visible().map(|d| d.first_at).min().unwrap_or(latest)
        } else {
            snapshot.data.generated_at - i64::from(snapshot.data.window_days) * SECONDS_PER_DAY
        }
        .min(latest - 60);
        let end = snapshot
            .charts
            .iter()
            .enumerate()
            .filter(|(i, _)| self.compared.contains(&snapshot.data.devices[*i].identity))
            .flat_map(|(_, chart)| chart.forecasts.into_iter().zip(self.forecasts))
            .filter(|_| self.forecast_enabled)
            .filter_map(|(fit, enabled)| {
                fit.filter(|fit| enabled && forecast_available(*fit, now))
                    .and_then(|fit| fit.eta())
            })
            .max()
            .unwrap_or(generated);
        let end = if end > generated {
            end.saturating_add(((end - generated) / 20).max(300))
        } else {
            generated
        };
        let full = TimeRange { start, end };
        let range = self
            .zoom
            .map(|zoom| TimeRange {
                start: zoom.start.max(start),
                end: zoom.end.min(end),
            })
            .filter(|zoom| zoom.start < zoom.end)
            .unwrap_or(full);
        (full, range)
    }

    fn readings(&mut self, snapshot: &Arc<Snapshot>, range: TimeRange) -> Arc<Vec<Reading>> {
        let scope = if self.interval_readings {
            self.selection.unwrap_or(range)
        } else {
            range
        };
        let key = ReadingsKey {
            snapshot: Arc::as_ptr(snapshot) as usize,
            filter: self.filter,
            sort: self.sort,
            focused: self.focused.clone(),
            compared: self.compared.clone(),
            interval: Some((scope.start, scope.end)),
        };
        if let Some((cached, rows)) = &self.rows {
            if cached == &key {
                return Arc::clone(rows);
            }
        }
        let mut rows = Vec::new();
        for (index, device) in snapshot.data.devices.iter().enumerate() {
            if (self.filter == 1 && self.focused.as_ref() != Some(&device.identity))
                || (self.filter != 1 && !self.compared.contains(&device.identity))
            {
                continue;
            }
            let first = device.points.partition_point(|point| point.t < scope.start);
            let end = device.points.partition_point(|point| point.t <= scope.end);
            rows.extend(
                (first..end)
                    .filter(|&i| self.filter != 2 || device.points[i].c)
                    .map(|i| (index, i)),
            );
        }
        rows.sort_by(|&(i, a), &(j, b)| {
            let (left, right) = (&snapshot.data.devices[i], &snapshot.data.devices[j]);
            let (a, b) = (left.points[a], right.points[b]);
            match self.sort {
                1 => left.name.cmp(&right.name),
                2 => a.p.cmp(&b.p),
                3 => a.v.cmp(&b.v),
                4 => a.c.cmp(&b.c),
                _ => a.t.cmp(&b.t),
            }
            .then(a.t.cmp(&b.t))
            .then(i.cmp(&j))
        });
        let rows = Arc::new(rows);
        self.rows = Some((key, Arc::clone(&rows)));
        rows
    }
}

impl Dashboard {
    pub(super) fn history_page(
        &mut self,
        p: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(snapshot) = self.snapshot.clone() else {
            return div()
                .p_6()
                .child(heading("Battery history", 27.))
                .child(caption(
                    if self.loading {
                        "Loading history…"
                    } else {
                        "History is unavailable."
                    },
                    p,
                ));
        };
        let compact = window.viewport_size().width < px(800.);
        let now = crate::history::unix_now().unwrap_or(snapshot.data.generated_at);
        let (full, range) = self.history.range(&snapshot, now);
        let sidebar = self.device_sidebar(&snapshot, compact, p, window, cx);
        let content = div()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .when(compact, |content| content.pt_1().gap_2())
            .child(self.summary(&snapshot, now, compact, p))
            .when(!snapshot.data.devices.is_empty(), |div| {
                div.child(self.trend(&snapshot, ChartViewport { full, range, now }, p, window, cx))
                    .child(self.readings_table(&snapshot, range, p, cx))
            });
        if compact {
            div()
                .size_full()
                .relative()
                .child(
                    div()
                        .id("compact-history")
                        .track_scroll(&self.history.scroll_area)
                        .size_full()
                        .overflow_y_scroll()
                        .child(sidebar)
                        .child(content),
                )
                .child(
                    div().absolute().inset_0().child(
                        Scrollbar::vertical(&self.history.scroll_area)
                            .scrollbar_show(ScrollbarShow::Always),
                    ),
                )
        } else {
            div()
                .size_full()
                .flex()
                .child(
                    sidebar
                        .w(px(218.))
                        .h_full()
                        .flex_none()
                        .border_r_1()
                        .border_color(p.border),
                )
                .child(
                    div()
                        .id("history-scroll")
                        .track_scroll(&self.history.scroll_area)
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_y_scroll()
                        .child(content),
                )
        }
    }

    fn device_sidebar(
        &mut self,
        snapshot: &Snapshot,
        compact: bool,
        p: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let short = compact && window.viewport_size().height < px(510.);
        let show_devices = !short || self.history.show_devices_in_short_window;
        let live = self.live.as_deref().unwrap_or_default();
        let devices = &snapshot.data.devices;
        let all = &snapshot.data.inventory;
        let count = all.len()
            + live
                .iter()
                .filter(|d| !all.iter().any(|item| item.identity == d.identity))
                .count();
        if count > 8 && self.history.query.is_none() {
            let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search devices"));
            cx.subscribe(&query, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            self.history.query = Some(query);
        }
        let query = self
            .history
            .query
            .as_ref()
            .map(|q| q.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        let mut items: Vec<_> = all
            .iter()
            .map(|d| (d.identity.as_str(), d.name.as_str()))
            .chain(
                live.iter()
                    .filter(|d| !all.iter().any(|item| item.identity == d.identity))
                    .map(|d| (d.identity.as_str(), d.name.as_str())),
            )
            .collect();
        items.sort_by_key(|(identity, _)| (self.history.color_slot(identity), *identity));
        let visible = devices
            .iter()
            .filter(|d| self.history.compared.contains(&d.identity))
            .count();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .when(compact, |view| view.py_1())
            .bg(p.canvas)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .when(!short, |header| header.child(heading("Devices", 16.)))
                    .when(short, |header| {
                        header.child(
                            button(
                                "toggle-short-window-devices",
                                if show_devices {
                                    "Devices ▾"
                                } else {
                                    "Devices ▸"
                                },
                                p,
                                false,
                                true,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.history.show_devices_in_short_window =
                                    !this.history.show_devices_in_short_window;
                                cx.notify();
                            })),
                        )
                    })
                    .when(compact && show_devices && count > 0, |header| {
                        header.child(caption("Select to focus · Check to compare", p))
                    })
                    .child(caption(format!("{visible} visible"), p)),
            )
            .when(show_devices && count > 8, |view| {
                view.children(self.history.query.as_ref().map(Input::new))
            })
            .when(show_devices, |sidebar| {
                sidebar.child(
                    div()
                        .id("devices-scroll")
                        .overflow_y_scroll()
                        .max_h(px(if compact { 153. } else { 650. }))
                        .flex()
                        .when(compact, |this| this.flex_wrap())
                        .when(!compact, |this| this.flex_col())
                        .gap_2()
                        .children(
                            items
                                .into_iter()
                                .filter(|(id, name)| {
                                    id.to_lowercase().contains(&query)
                                        || name.to_lowercase().contains(&query)
                                })
                                .map(|(id, name)| {
                                    let index =
                                        devices.iter().position(|device| device.identity == id);
                                    let recorded = index.map(|i| &devices[i]);
                                    let live = live.iter().find(|item| item.identity == id);
                                    let reading = live.and_then(|item| item.reading);
                                    let level =
                                        reading.and_then(|reading| reading.level.value()).or_else(
                                            || recorded.and_then(|device| device.latest_percent),
                                        );
                                    let status = if reading.is_some() {
                                        "Online"
                                    } else if live.is_some() {
                                        "Detected"
                                    } else if recorded.is_some_and(|d| d.online) {
                                        "Recently seen"
                                    } else if recorded.is_some() {
                                        "Offline"
                                    } else {
                                        "Not detected"
                                    };
                                    let accent = series_color(self.history.color_slot(id), p.dark);
                                    let active = self.history.focused.as_deref() == Some(id);
                                    let checked =
                                        index.is_some() && self.history.compared.contains(id);
                                    let focus = id.to_owned();
                                    let compare = focus.clone();
                                    let level_text = if let Some(LiveLevel::Estimated(value)) =
                                        reading.map(|reading| reading.level)
                                    {
                                        format!("≈{value}%")
                                    } else {
                                        percent(level)
                                    };
                                    let charging = reading.map_or_else(
                                        || recorded.is_some_and(|d| d.charging && d.online),
                                        |r| r.charging,
                                    );
                                    panel(p)
                                        .p_2()
                                        .gap_1()
                                        .when(compact, |card| card.w(px(198.)).py_1())
                                        .relative()
                                        .bg(if active { p.raised } else { p.surface })
                                        .border_color(p.surface)
                                        .child(left_accent(p, accent, active))
                                        .id(gpui::SharedString::from(format!("device-card-{id}")))
                                        .tab_index(0)
                                        .focus(move |card| card.border_color(p.accent))
                                        .cursor_pointer()
                                        .hover(move |card| card.bg(p.raised))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.history.focused = Some(focus.clone());
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .children(device_icon(id, name, p.dark).map(
                                                    |icon| img(icon).size(px(14.)).opacity(0.7),
                                                ))
                                                .child(
                                                    div()
                                                        .id(gpui::SharedString::from(format!(
                                                            "focus-{id}"
                                                        )))
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .cursor_pointer()
                                                        .font_weight(if active {
                                                            FontWeight::SEMIBOLD
                                                        } else {
                                                            FontWeight::MEDIUM
                                                        })
                                                        .child(name.to_owned()),
                                                )
                                                .child(
                                                    button(
                                                        format!("compare-{id}"),
                                                        if checked { "✓" } else { "" },
                                                        p,
                                                        checked,
                                                        index.is_some(),
                                                    )
                                                    .size(px(17.))
                                                    .px_0()
                                                    .rounded_sm()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        if index.is_some()
                                                            && !this
                                                                .history
                                                                .compared
                                                                .remove(&compare)
                                                        {
                                                            this.history
                                                                .compared
                                                                .insert(compare.clone());
                                                        }
                                                        cx.notify();
                                                    })),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .justify_between()
                                                .items_center()
                                                .child(
                                                    heading(level_text, 17.)
                                                        .text_color(accent)
                                                        .when(compact, |level| {
                                                            level.line_height(px(22.))
                                                        }),
                                                )
                                                .map(|div| {
                                                    div.child(caption(
                                                        if charging { "Charging" } else { status },
                                                        p,
                                                    ))
                                                }),
                                        )
                                        .child(div().rounded_md().h(px(4.)).bg(p.raised).child(
                                            div().h_full().rounded_md().bg(accent).w(
                                                gpui::relative(level.unwrap_or(0) as f32 / 100.),
                                            ),
                                        ))
                                }),
                        ),
                )
            })
            .when(!compact && count > 0, |sidebar| {
                sidebar.child(caption(
                    "Select a device to focus it. Check it to compare.",
                    p,
                ))
            })
    }

    fn summary(&self, snapshot: &Snapshot, now: i64, compact: bool, p: Colors) -> Div {
        let focused = self.history.focused.as_deref();
        let live = self.live.as_deref().and_then(|devices| {
            devices
                .iter()
                .find(|d| Some(d.identity.as_str()) == focused)
        });
        let recorded = snapshot
            .data
            .devices
            .iter()
            .position(|d| Some(d.identity.as_str()) == focused);
        let device = recorded.map(|i| &snapshot.data.devices[i]);
        let name = live
            .map(|d| d.name.as_str())
            .or_else(|| device.map(|d| d.name.as_str()));
        let Some(name) = name else {
            return panel(p)
                .child(heading("Battery history", 25.))
                .child(caption("No battery history recorded yet.", p));
        };
        let reading = live.and_then(|live| live.reading);
        let level = reading
            .and_then(|r| r.level.value())
            .or_else(|| device.and_then(|d| d.latest_percent));
        let charging = reading.map_or_else(
            || device.is_some_and(|d| d.charging && d.online),
            |r| r.charging,
        );
        let estimate = recorded.and_then(|i| {
            snapshot.charts[i]
                .forecasts
                .into_iter()
                .flatten()
                .find(|fit| fit.latest.c == charging && forecast_available(*fit, now))
        });
        let eta = estimate
            .and_then(|fit| fit.eta())
            .map(|end| human_duration(end - now))
            .or_else(|| {
                reading
                    .and_then(|r| r.remaining_seconds)
                    .map(|s| human_duration(s as i64))
            });
        let accent = series_color(self.history.color_slot(focused.unwrap_or_default()), p.dark);
        let battery_state = if charging {
            Some("Charging")
        } else if estimate.is_some() {
            Some("Discharging")
        } else {
            None
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .when(compact, |summary| summary.gap_1())
            .child(
                div()
                    .flex()
                    .gap_x_3()
                    .items_center()
                    .when(compact, |title| title.flex_wrap())
                    .when(!compact, |title| title.flex_col().items_start())
                    .child(heading(name.to_owned(), if compact { 22. } else { 26. }))
                    .child(caption(
                        device.map_or_else(
                            || "No recorded history".into(),
                            |d| format!("Last reading {}", platform::summary_date(d.last_at)),
                        ),
                        p,
                    )),
            )
            .child(
                panel(p)
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .when(compact, |metrics| metrics.py_2())
                    .child(battery_gauge(level, accent, p))
                    .children(
                        [
                            (
                                "Battery level",
                                if reading
                                    .is_some_and(|r| matches!(r.level, LiveLevel::Estimated(_)))
                                {
                                    format!("≈{}", percent(level))
                                } else {
                                    percent(level)
                                },
                            ),
                            (
                                if charging {
                                    "Estimated time to full"
                                } else {
                                    "Estimated time remaining"
                                },
                                eta.unwrap_or_else(|| "—".into()),
                            ),
                            (
                                if charging {
                                    "Charge rate"
                                } else {
                                    "Discharge rate"
                                },
                                estimate.map_or_else(|| "—".into(), |fit| fit.rate_label()),
                            ),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, (label, value))| {
                            div()
                                .flex_1()
                                .min_w_0()
                                .when(i != 0, |metric| {
                                    metric.pl_3().border_l_1().border_color(p.border)
                                })
                                .child(caption(label, p))
                                .child(
                                    heading(
                                        value,
                                        if i == 0 {
                                            34.
                                        } else if compact {
                                            22.
                                        } else {
                                            25.
                                        },
                                    )
                                    .line_height(px(if compact { 32. } else { 37. }))
                                    .when(i == 0, |value| value.text_color(accent)),
                                )
                                .when(i == 0, |metric| {
                                    metric.child(caption(
                                        battery_state.unwrap_or(
                                            if device.is_some_and(|d| !d.online)
                                                && reading.is_none()
                                            {
                                                "Offline"
                                            } else {
                                                "No trend"
                                            },
                                        ),
                                        p,
                                    ))
                                })
                        }),
                    ),
            )
    }

    fn trend(
        &mut self,
        snapshot: &Arc<Snapshot>,
        viewport: ChartViewport,
        p: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut visible: Vec<_> = snapshot
            .data
            .devices
            .iter()
            .enumerate()
            .filter(|(_, device)| self.history.compared.contains(&device.identity))
            .map(|(i, _)| i)
            .collect();
        visible.sort_by_key(|&i| self.history.color_slot(&snapshot.data.devices[i].identity));
        let interval = self.history.selection;
        let show_forecast_legend =
            self.history.forecast_enabled && self.history.forecasts.iter().any(|on| *on);
        let chart = cx.weak_entity();
        let state = &self.history;
        type DisplayOption = (&'static str, bool, fn(&mut State));
        let display_options: [DisplayOption; 4] = [
            ("Sample markers", !state.hide_markers, |s| {
                s.hide_markers = !s.hide_markers
            }),
            ("Dotted short gaps", state.bridge_gaps, |s| {
                s.bridge_gaps = !s.bridge_gaps
            }),
            ("Alert thresholds", !state.hide_thresholds, |s| {
                s.hide_thresholds = !s.hide_thresholds
            }),
            ("Charging bands", !state.hide_charging, |s| {
                s.hide_charging = !s.hide_charging
            }),
        ];
        let expand_label = if state.expanded {
            "Fit chart height"
        } else {
            "Expand chart"
        };
        let select_label = if state.selecting {
            "Stop selecting range"
        } else {
            "Select time range"
        };
        let can_reset_zoom = state.zoom.is_some();
        let forecasts = state.forecast_enabled.then_some(state.forecasts);
        let view_menu = button("chart-view", "View ▾", p, false, true).dropdown_menu_with_anchor(
            gpui::Corner::TopRight,
            move |mut menu, _, _| {
                let item = |label, checked, change: fn(&mut State)| {
                    let chart = chart.clone();
                    chart_menu_item(label, checked, p).on_click(move |_, _, cx| {
                        let _ = chart.update(cx, |this, cx| {
                            change(&mut this.history);
                            cx.notify();
                        });
                    })
                };
                for (label, checked, change) in display_options {
                    menu = menu.item(item(label, Some(checked), change));
                }

                menu = menu
                    .separator()
                    .item(item(expand_label, None, |s| s.expanded = !s.expanded))
                    .item(item(select_label, None, |s| s.selecting = !s.selecting));
                if can_reset_zoom {
                    menu = menu.item(item("Reset zoom", None, |s| s.zoom = None));
                }

                if let Some(forecasts) = forecasts {
                    menu = menu.separator().label("Forecast lines");
                    for (index, (label, checked)) in
                        FORECAST_NAMES.into_iter().zip(forecasts).enumerate()
                    {
                        let chart = chart.clone();
                        menu = menu.item(chart_menu_item(label, Some(checked), p).on_click(
                            move |_, _, cx| {
                                let _ = chart.update(cx, |this, cx| {
                                    this.history.forecasts[index] = !this.history.forecasts[index];
                                    cx.notify();
                                });
                            },
                        ));
                    }
                }
                menu
            },
        );
        let toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(heading("Battery trend", 17.).flex_1().min_w(px(110.)))
            .child(super::segmented(p).children(
                [(1, "24h"), (7, "7d"), (30, "30d"), (u32::MAX, "All")].map(|(days, label)| {
                    super::segment(format!("days-{days}"), label, p, self.days == days, true)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.days != days {
                                this.days = days;
                                this.history.zoom = None;
                                this.history.selection = None;
                                this.history.interval_readings = false;
                                this.history.hovered = None;
                                this.refresh();
                                cx.notify();
                            }
                        }))
                }),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(caption("Forecast", p))
                    .child(
                        Switch::new("forecast")
                            .checked(self.history.forecast_enabled)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.history.forecast_enabled = *on;
                                if *on && !this.history.forecasts.iter().any(|enabled| *enabled) {
                                    this.history.forecasts = [true; 3];
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(view_menu);
        let plot = self.plot_element(snapshot, &visible, viewport, p, window, cx);
        panel(p)
            .relative()
            .child(toolbar)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .children(visible.iter().map(|&i| {
                        let device = &snapshot.data.devices[i];
                        let color = series_color(self.history.color_slot(&device.identity), p.dark);
                        let focused = self.history.focused.as_deref() == Some(&device.identity);
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().w(px(17.)).h(plot::trace_width(focused)).bg(color))
                            .child(caption(device.name.clone(), p))
                    }))
                    .when(show_forecast_legend, |legend| {
                        legend.child(caption("Dashed · Forecast", p))
                    }),
            )
            .child(plot)
            .when_some(interval, |view, interval| {
                view.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(caption(
                            format!(
                                "{}–{}",
                                platform::summary_date(interval.start),
                                platform::summary_date(interval.end)
                            ),
                            p,
                        ))
                        .children(
                            ["Zoom to selection", "View readings", "Clear"]
                                .into_iter()
                                .enumerate()
                                .map(|(i, label)| {
                                    button(format!("interval-{i}"), label, p, false, true).on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            match i {
                                                0 => this.history.zoom = Some(interval),
                                                1 => {
                                                    this.history.interval_readings = true;
                                                    this.history.collapsed = false;
                                                    this.history.scroll_area.scroll_to_bottom();
                                                }
                                                _ => {
                                                    this.history.selection = None;
                                                    this.history.interval_readings = false;
                                                }
                                            }
                                            cx.notify();
                                        }),
                                    )
                                }),
                        ),
                )
            })
    }

    fn readings_table(
        &mut self,
        snapshot: &Arc<Snapshot>,
        range: TimeRange,
        p: Colors,
        cx: &mut Context<Self>,
    ) -> Div {
        let rows = self.history.readings(snapshot, range);
        let count = rows.len();
        let data = Arc::clone(snapshot);
        let displayed = Arc::clone(&rows);
        let order = self.history.ascending;
        let selected = self.history.selected.clone();
        let selected_copy = selected.clone();
        let entity = cx.weak_entity();
        let table = uniform_list("recorded-rows", count, move |indices, _, _| {
            indices
                .map(|index| {
                    let (i, j) = displayed[if order { index } else { count - index - 1 }];
                    let device = &data.data.devices[i];
                    let point = device.points[j];
                    let current = selected
                        .as_ref()
                        .is_some_and(|(id, value)| id == &device.identity && *value == point);
                    let id = device.identity.clone();
                    let click = entity.clone();
                    div()
                        .id(gpui::ElementId::named_usize("reading", index))
                        .cursor_pointer()
                        .bg(if current { p.raised } else { p.surface })
                        .hover(move |style| style.bg(p.raised))
                        .child(table_row(
                            [
                                platform::date(point.t),
                                device.name.clone(),
                                percent(point.p),
                                voltage(point.v),
                                if point.c { "Yes".into() } else { "No".into() },
                                "Online".into(),
                            ]
                            .into_iter()
                            .map(|value| caption(value, p)),
                        ))
                        .on_click(move |_, _, cx| {
                            let _ = click.update(cx, |this, cx| {
                                this.history.selected = Some((id.clone(), point));
                                cx.notify();
                            });
                        })
                })
                .collect()
        })
        .track_scroll(self.history.scroll.clone())
        .h(px(190.))
        .w_full();
        let export = Export {
            rows: Arc::clone(&rows),
            range: 0..count,
            oldest_first: order,
        };
        let export_snapshot = Arc::clone(snapshot);
        let enabled = count > 0 && !self.history.exporting;
        panel(p)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(heading("Readings", 16.))
                    .child(caption(format!("{count} rows"), p))
                    .children(
                        ["Visible devices", "Focused device", "Charging"]
                            .into_iter()
                            .enumerate()
                            .map(|(i, label)| {
                                button(
                                    format!("reading-filter-{i}"),
                                    label,
                                    p,
                                    self.history.filter == i,
                                    true,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.history.filter = i;
                                        cx.notify();
                                    },
                                ))
                            }),
                    )
                    .child(
                        button(
                            "export",
                            if self.history.exporting {
                                "Exporting…"
                            } else {
                                "Export CSV…"
                            },
                            p,
                            false,
                            enabled,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                if enabled {
                                    this.export_readings(
                                        Arc::clone(&export_snapshot),
                                        Export {
                                            rows: Arc::clone(&export.rows),
                                            range: export.range.clone(),
                                            oldest_first: export.oldest_first,
                                        },
                                        window,
                                        cx,
                                    );
                                }
                            },
                        )),
                    )
                    .child(
                        button(
                            "copy-reading",
                            "Copy reading",
                            p,
                            false,
                            selected_copy.is_some(),
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            if let Some((identity, reading)) = &selected_copy {
                                cx.write_to_clipboard(ClipboardItem::new_string(format!(
                                    "{}\t{}\t{}\t{}\t{}",
                                    platform::date(reading.t),
                                    identity,
                                    percent(reading.p),
                                    voltage(reading.v),
                                    reading.c
                                )));
                            }
                        })),
                    )
                    .child(
                        button(
                            "collapse",
                            if self.history.collapsed {
                                "Expand"
                            } else {
                                "Collapse"
                            },
                            p,
                            false,
                            true,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.history.collapsed = !this.history.collapsed;
                            cx.notify();
                        })),
                    ),
            )
            .when(!self.history.collapsed, |view| {
                view.child(
                    table_row(
                        [
                            "Local time",
                            "Device",
                            "Battery",
                            "Voltage",
                            "Charging",
                            "State",
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(index, label)| {
                            div()
                                .id(gpui::ElementId::named_usize("sort", index))
                                .cursor_pointer()
                                .child(heading(
                                    if self.history.sort == index {
                                        format!("{label} {}", if order { "↑" } else { "↓" })
                                    } else {
                                        label.into()
                                    },
                                    13.,
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if index < 5 {
                                        this.history.ascending =
                                            this.history.sort != index || !this.history.ascending;
                                        this.history.sort = index;
                                        cx.notify();
                                    }
                                }))
                        }),
                    )
                    .bg(p.raised),
                )
                .when(count > 0, |div| div.child(table))
                .when(count == 0, |div| {
                    div.child(caption("No readings match this view.", p))
                })
            })
    }

    fn export_readings(
        &mut self,
        snapshot: Arc<Snapshot>,
        rows: Export,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.history.exporting {
            return;
        }
        let directory = std::env::current_dir().unwrap_or_else(|_| std::env::temp_dir());
        let path = cx.prompt_for_new_path(&directory, Some("volty-battery-history.csv"));
        self.history.exporting = true;
        cx.spawn_in(window, async move |view, cx| {
            let result = path.await;
            let _ = cx.update(|_, cx| {
                view.update(cx, |this, cx| {
                    match result {
                        Ok(Ok(Some(path))) => {
                            if let Err(error) = this.worker.export(path, snapshot, rows) {
                                this.history.exporting = false;
                                this.status = Some(Err(error.to_string()));
                            }
                        }
                        Ok(Err(error)) => {
                            this.history.exporting = false;
                            this.status = Some(Err(error.to_string()));
                        }
                        _ => this.history.exporting = false,
                    }
                    cx.notify();
                })
            });
        })
        .detach();
        cx.notify();
    }
}

fn chart_menu_item(label: &'static str, checked: Option<bool>, p: Colors) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                caption(if checked == Some(true) { "✓" } else { "" }, p)
                    .w(px(12.))
                    .text_color(p.accent),
            )
            .child(caption(label, p).text_color(p.text))
    })
}

fn battery_gauge(level: Option<u8>, accent: Hsla, p: Colors) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let center = bounds.center();
            let r = px(27.);
            window.paint_quad(quad(
                Bounds::new(center - point(r, r), size(r * 2., r * 2.)),
                r,
                p.surface,
                px(3.),
                p.border,
                gpui::BorderStyle::Solid,
            ));
            if let Some(level) = level.filter(|level| *level > 0) {
                let mut arc = PathBuilder::stroke(px(3.));
                let segments = (usize::from(level) / 2).max(2);
                for i in 0..=segments {
                    let angle = std::f32::consts::TAU * i as f32 / segments as f32
                        * f32::from(level)
                        / 100.;
                    let pos = center + point(px(25.5 * angle.sin()), px(-25.5 * angle.cos()));
                    if i == 0 {
                        arc.move_to(pos);
                    } else {
                        arc.line_to(pos);
                    }
                }
                if let Ok(path) = arc.build() {
                    window.paint_path(path, accent);
                }
            }

            let origin = center - point(px(11.), px(6.));
            window.paint_quad(quad(
                Bounds::new(origin, size(px(20.), px(12.))),
                px(2.),
                p.surface,
                px(1.),
                accent,
                gpui::BorderStyle::Solid,
            ));
            window.paint_quad(fill(
                Bounds::new(origin + point(px(20.), px(4.)), size(px(2.), px(4.))),
                accent,
            ));
            if let Some(level) = level.filter(|level| *level > 0) {
                window.paint_quad(fill(
                    Bounds::new(
                        origin + point(px(2.), px(2.)),
                        size(px(16. * f32::from(level) / 100.), px(8.)),
                    ),
                    accent,
                ));
            }
        },
    )
    .size(px(58.))
    .flex_none()
}

fn device_icon(identity: &str, name: &str, dark: bool) -> Option<Arc<RenderImage>> {
    static ICONS: LazyLock<[[Arc<RenderImage>; 2]; 3]> = LazyLock::new(|| {
        let bytes: [&[u8]; 3] = [
            include_bytes!("../../../assets/dashboard/mouse.png"),
            include_bytes!("../../../assets/dashboard/headset.png"),
            include_bytes!("../../../assets/dashboard/pad.png"),
        ];
        bytes.map(|bytes| {
            let icon = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
                .expect("embedded device icon is a PNG")
                .into_rgba8();
            [65, 255].map(|ink| {
                let mut icon = icon.clone();
                for pixel in icon.pixels_mut() {
                    pixel.0[..3].fill(ink);
                }
                Arc::new(RenderImage::new(vec![image::Frame::new(icon)]))
            })
        })
    });
    let name = name.to_ascii_lowercase();
    let icon = if name.contains("mouse") || name.contains("g502") {
        0
    } else if name.contains("headset") || name.contains("headphone") {
        1
    } else if identity.starts_with("xinput:")
        || name.contains("gamepad")
        || name.contains("controller")
    {
        2
    } else {
        return None;
    };
    Some(ICONS[icon][usize::from(dark)].clone())
}

fn table_row<T: IntoElement>(cells: impl IntoIterator<Item = T>) -> Div {
    div()
        .h(px(32.))
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .children(
            cells
                .into_iter()
                .zip([2., 2., 1., 1., 1., 1.])
                .map(|(cell, width)| {
                    div()
                        .w(gpui::relative(width / 8.))
                        .min_w_0()
                        .truncate()
                        .child(cell)
                }),
        )
}

fn percent(value: Option<u8>) -> String {
    value.map_or_else(|| "—".into(), |value| format!("{value}%"))
}

fn human_duration(seconds: i64) -> String {
    let minutes = seconds.max(0) / 60;
    if minutes >= 1440 {
        format!("{}d {}h", minutes / 1440, minutes / 60 % 24)
    } else if minutes >= 60 {
        format!("{}h {}m", minutes / 60, minutes % 60)
    } else {
        format!("{minutes}m")
    }
}

fn series_color(index: usize, dark: bool) -> Hsla {
    let colors = if dark {
        [0x49c6e4, 0x65d5ab, 0x9daafa, 0xe99bd4, 0xffb79f]
    } else {
        [0x00678a, 0x00774d, 0x3c4f9e, 0x913175, 0x995631]
    };
    rgb(colors[index % colors.len()]).into()
}
