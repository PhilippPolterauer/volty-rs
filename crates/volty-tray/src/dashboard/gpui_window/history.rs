mod plot;

use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use gpui::{
    canvas, div, img, point, prelude::*, px, rgb, uniform_list, Bounds, ClipboardItem, Context,
    Div, FontWeight, Hsla, PathBuilder, Pixels, RenderImage, UniformListScrollHandle, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
    scroll::{Scrollbar, ScrollbarShow},
    tooltip::Tooltip,
    IconName,
};

use super::controls::{button_style, checkbox, icon, icon_button, toggle};
use super::{
    button, caption, heading, metric, numeric_caption, panel,
    physical_pixels::snap_edge,
    tokens::{BORDER_WIDTH, PAGE_PADDING, SECTION_GAP},
    typography, Colors, Dashboard, Heading, HistoryPreview, Snapshot,
};
use crate::app::format_battery_eta;
use crate::dashboard::{
    live::{LiveDevice, LiveLevel, LiveReading},
    model::{DashboardData, DashboardDevice, DashboardPoint, SECONDS_PER_DAY},
    window::{
        chart::{forecast_available, voltage, Forecast, TimeRange},
        platform,
        worker::Export,
    },
};

#[derive(Default)]
pub(super) struct State {
    focused: Option<String>,
    focus_changed: Option<(Option<String>, Instant)>,
    compared: BTreeSet<String>,
    colors: BTreeMap<String, usize>,
    initialized: bool,
    query: Option<gpui::Entity<InputState>>,
    plot: Rc<Cell<Bounds<Pixels>>>,
    zoom: Option<TimeRange>,
    inspector: Option<gpui::Entity<plot::Inspector>>,
    base_chart: Option<gpui::Entity<plot::BaseChart>>,
    rate_hovered: Option<ForecastKind>,
    hover_readings_collapsed: bool,
    preview_readings: bool,
    selecting: bool,
    drag_start: Option<i64>,
    selection: Option<TimeRange>,
    interval_readings: bool,
    forecast_enabled: bool,
    hide_markers: bool,
    show_compact_devices: bool,
    cadence: Vec<Option<i64>>,
    hide_charging: bool,
    hide_thresholds: bool,
    fit_levels: bool,
    geometry: plot::GeometryCache,
    bridge_gaps: bool,
    expanded: bool,
    collapsed: bool,
    filter: usize,
    scope_changed: Option<Instant>,
    charging_only: bool,
    charging_changed: Option<Instant>,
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
struct ChartViewport<'a> {
    full: TimeRange,
    range: TimeRange,
    projections: &'a [(usize, Projection)],
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Projection {
    start_at: i64,
    level: u8,
    end_at: i64,
    target: u8,
    kind: ForecastKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ForecastKind {
    LiveDischarge,
    RecentDischarge,
    Charging,
    SinceCharge,
    LastCycle,
}

impl ForecastKind {
    const ALL: [Self; 5] = [
        Self::LiveDischarge,
        Self::RecentDischarge,
        Self::Charging,
        Self::SinceCharge,
        Self::LastCycle,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::LiveDischarge => "Live discharge",
            Self::RecentDischarge => "Recent discharge",
            Self::Charging => "Current charge",
            Self::SinceCharge => "Discharge since last charge",
            Self::LastCycle => "Previous discharge cycle",
        }
    }

    fn dashes(self) -> (f32, f32) {
        match self {
            Self::Charging => (4., 7.),
            Self::SinceCharge | Self::LastCycle => (1.5, 5.),
            _ => (7., 11.),
        }
    }

    fn legend_color(self, p: Colors) -> Hsla {
        if self == Self::Charging {
            charging_color(p)
        } else {
            p.text
        }
    }

    fn fit(self, snapshot: &Snapshot, device: usize) -> Option<Forecast> {
        let chart = &snapshot.charts[device];
        match self {
            Self::LiveDischarge => None,
            Self::RecentDischarge => chart.forecasts[1],
            Self::Charging => chart.forecasts[2],
            Self::SinceCharge => chart.forecasts[0],
            Self::LastCycle => chart.last_discharge,
        }
    }
}

impl Projection {
    fn remaining(self, now: i64) -> Duration {
        let start = if self.kind == ForecastKind::LiveDischarge {
            self.start_at
        } else {
            now
        };
        Duration::from_secs(self.end_at.saturating_sub(start).max(0) as u64)
    }

    fn rate_label(self) -> String {
        let rate =
            f64::from(self.level.abs_diff(self.target)) / (self.end_at - self.start_at) as f64;
        if self.target == 100 {
            format!("{:.1}%/hour", rate * 3600.)
        } else {
            format!("{:.1}%/day", rate * SECONDS_PER_DAY as f64)
        }
    }

    fn eta_label(self, now: i64) -> String {
        let duration = format_battery_eta(self.remaining(now));
        let date = platform::summary_date(self.end_at);
        match self.kind {
            ForecastKind::Charging => format!("Full in {duration} · {date}"),
            ForecastKind::LastCycle => format!("If unplugged: {duration} · {date}"),
            _ => format!("Empty in {duration} · {date}"),
        }
    }

    fn level_at(self, at: i64) -> Option<f64> {
        if !(self.start_at..=self.end_at).contains(&at) {
            return None;
        }
        let fraction = (at - self.start_at) as f64 / (self.end_at - self.start_at) as f64;
        Some(f64::from(self.level) + fraction * (f64::from(self.target) - f64::from(self.level)))
    }

    fn levels_in(self, range: TimeRange) -> Option<(u8, u8)> {
        let a = self.level_at(range.start.max(self.start_at))?;
        let b = self.level_at(range.end.min(self.end_at))?;
        Some((a.min(b).floor() as u8, a.max(b).ceil() as u8))
    }
}
#[derive(PartialEq, Eq)]
struct ReadingsKey {
    snapshot: usize,
    filter: usize,
    charging_only: bool,
    sort: usize,
    focused: Option<String>,
    compared: BTreeSet<String>,
    interval: Option<(i64, i64)>,
}

impl State {
    pub(super) fn with_preview(preview: Option<HistoryPreview>) -> Self {
        let collapsed = preview != Some(HistoryPreview::ReadingsExpanded);
        let mut state = Self {
            collapsed,
            hover_readings_collapsed: collapsed,
            preview_readings: matches!(
                preview,
                Some(HistoryPreview::ReadingsCollapsed | HistoryPreview::ReadingsExpanded)
            ),
            expanded: preview == Some(HistoryPreview::ChartExpanded),
            ..Self::default()
        };
        state.bridge_gaps = true;
        state
    }

    fn color_slot(&self, identity: &str) -> usize {
        self.colors.get(identity).copied().unwrap_or(usize::MAX)
    }
    pub(super) fn install(&mut self, data: &DashboardData, live: Option<&[LiveDevice]>) {
        if !self.focused.as_ref().is_some_and(|id| {
            data.devices.iter().any(|d| &d.identity == id)
                || data.inventory.iter().any(|d| &d.identity == id)
                || live.is_some_and(|live| live.iter().any(|d| &d.identity == id))
        }) {
            self.focus_changed = None;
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

    fn range(
        &self,
        snapshot: &Snapshot,
        projections: &[(usize, Projection)],
    ) -> (TimeRange, TimeRange) {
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
        let end = projections
            .iter()
            .map(|(_, projection)| projection.end_at)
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
        let scope = self.readings_scope(range);
        let key = ReadingsKey {
            snapshot: Arc::as_ptr(snapshot) as usize,
            filter: self.filter,
            charging_only: self.charging_only,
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
            if !self.includes_device(&device.identity) {
                continue;
            }
            let first = device.points.partition_point(|point| point.t < scope.start);
            let end = device.points.partition_point(|point| point.t <= scope.end);
            rows.extend(
                (first..end)
                    .filter(|&i| !self.charging_only || device.points[i].c)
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

    fn readings_scope(&self, range: TimeRange) -> TimeRange {
        if self.interval_readings {
            self.selection.unwrap_or(range)
        } else {
            range
        }
    }

    fn includes_device(&self, identity: &str) -> bool {
        if self.filter == 1 {
            self.focused.as_deref() == Some(identity)
        } else {
            self.compared.contains(identity)
        }
    }
}

impl Dashboard {
    fn device_forecasts(
        &self,
        snapshot: &Snapshot,
        index: Option<usize>,
        reading: Option<LiveReading>,
        charging: bool,
        now: i64,
    ) -> [Option<Projection>; 2] {
        let live_at = self.live_at.unwrap_or(snapshot.data.generated_at);
        let current_kind = if charging {
            ForecastKind::Charging
        } else {
            ForecastKind::RecentDischarge
        };
        let current_fit = index
            .and_then(|i| current_kind.fit(snapshot, i))
            .filter(|&fit| forecast_available(fit, now));
        let current = runtime_projection(reading, current_fit, current_kind, live_at, now);
        let cycle = index.and_then(|i| {
            if !charging {
                let kind = ForecastKind::SinceCharge;
                let fit = kind
                    .fit(snapshot, i)
                    .filter(|&fit| forecast_available(fit, now));
                return history_projection(reading, fit?, kind, now);
            }
            let device = &snapshot.data.devices[i];
            let kind = ForecastKind::LastCycle;
            let fit = kind.fit(snapshot, i)?;
            let level = reading
                .and_then(|r| r.level.value())
                .or(device.latest_percent)?;
            let start_at = if device.latest_percent == Some(level) {
                device.last_at
            } else {
                live_at.min(now)
            };
            let end_at = fit.eta_from(start_at, level);
            (end_at > now && start_at <= now).then_some(Projection {
                start_at,
                end_at,
                level,
                target: 0,
                kind,
            })
        });
        [current, cycle]
    }

    fn projections(&self, snapshot: &Snapshot, now: i64) -> Vec<(usize, Projection)> {
        if !self.history.forecast_enabled {
            return Vec::new();
        }
        snapshot
            .data
            .devices
            .iter()
            .enumerate()
            .filter(|(_, device)| self.history.compared.contains(&device.identity))
            .flat_map(|(i, device)| {
                let reading = self
                    .live
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .find(|live| live.identity == device.identity)
                    .and_then(|live| live.reading);
                let charging =
                    reading.map_or(device.charging && device.online, |reading| reading.charging);
                self.device_forecasts(snapshot, Some(i), reading, charging, now)
                    .into_iter()
                    .flatten()
                    .map(move |projection| (i, projection))
            })
            .collect()
    }

    pub(super) fn history_page(
        &mut self,
        p: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(snapshot) = self.snapshot.clone() else {
            return div()
                .p_4()
                .child(heading("Battery history", Heading::Page))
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
        if [
            self.history.focus_changed.as_ref().map(|(_, start)| *start),
            self.history.scope_changed,
            self.history.charging_changed,
        ]
        .into_iter()
        .flatten()
        .any(|start| start.elapsed() < SELECTION_FADE)
        {
            window.request_animation_frame();
        }
        let now = crate::history::unix_now().unwrap_or(snapshot.data.generated_at);
        let projections = self.projections(&snapshot, now);
        let (full, range) = self.history.range(&snapshot, &projections);
        let sidebar = self.device_sidebar(&snapshot, compact, p, window, cx);
        let content = div()
            .flex()
            .flex_col()
            .gap(PAGE_PADDING)
            .p(PAGE_PADDING)
            .when(compact, |content| content.px(SECTION_GAP).pt_1().gap_2())
            .child(self.summary(&snapshot, now, compact, p, cx))
            .when(!snapshot.data.devices.is_empty(), |div| {
                div.child(self.trend(
                    &snapshot,
                    ChartViewport {
                        full,
                        range,
                        projections: &projections,
                    },
                    p,
                    window,
                    cx,
                ))
                .child(self.readings_table(&snapshot, range, p, window, cx))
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
                        .border_r(BORDER_WIDTH)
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
        let show_devices = !compact || self.history.show_compact_devices;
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
                    .gap_2()
                    .when(!compact, |header| {
                        header.child(heading("Devices", Heading::Section))
                    })
                    .when(compact, |header| {
                        header.child(
                            button("toggle-compact-devices", "Devices", p, false, true, cx)
                                .flex_none()
                                .child(icon(
                                    if show_devices {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    },
                                    p.text,
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.history.show_compact_devices =
                                        !this.history.show_compact_devices;
                                    cx.notify();
                                })),
                        )
                    })
                    .when(compact && !show_devices, |header| {
                        header.child(
                            div()
                                .id("quick-devices")
                                .flex_1()
                                .min_w_0()
                                .overflow_x_scroll()
                                .flex()
                                .gap_1()
                                .children(items.iter().map(|&(id, name)| {
                                    let active = self.history.focused.as_deref() == Some(id);
                                    let accent = series_color(self.history.color_slot(id), p.dark);
                                    let focus = id.to_owned();
                                    Button::new(gpui::SharedString::from(format!("quick-{id}")))
                                        .custom(button_style(
                                            p,
                                            cx,
                                            if active {
                                                p.surface.blend(accent.opacity(0.12))
                                            } else {
                                                p.canvas
                                            },
                                            if active {
                                                accent.opacity(0.7)
                                            } else {
                                                p.panel_border()
                                            },
                                            if active { p.text } else { p.muted },
                                        ))
                                        .focus(move |style| style.border_color(p.accent))
                                        .h(px(32.))
                                        .max_w(px(154.))
                                        .flex_none()
                                        .px_2()
                                        .child(
                                            div()
                                                .flex_none()
                                                .size(px(5.))
                                                .rounded_full()
                                                .bg(accent),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(typography::BODY)
                                                .child(name.to_owned()),
                                        )
                                        .tooltip(name.to_owned())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.focus_history_device(&focus, cx);
                                        }))
                                })),
                        )
                    })
                    .when(!compact || show_devices, |header| {
                        header.child(caption(format!("{visible} visible"), p))
                    }),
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
                                    let accent = series_color(self.history.color_slot(id), p.dark);
                                    let active = self.history.focused.as_deref() == Some(id);
                                    let transition = self
                                        .history
                                        .focus_changed
                                        .as_ref()
                                        .filter(|(previous, _)| {
                                            active || previous.as_deref() == Some(id)
                                        })
                                        .map(|(_, start)| *start);
                                    let tint = selection_amount(active, transition);
                                    let fill = p.surface.blend(
                                        accent.opacity(tint * if p.dark { 0.14 } else { 0.09 }),
                                    );
                                    let border = p.border.blend(accent.opacity(0.55 * tint));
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
                                    let now = crate::history::unix_now()
                                        .unwrap_or(snapshot.data.generated_at);
                                    let [current, cycle] = self
                                        .device_forecasts(snapshot, index, reading, charging, now);
                                    let runtime = current
                                        .filter(|projection| {
                                            projection.kind != ForecastKind::RecentDischarge
                                        })
                                        .or(cycle.filter(|_| !charging))
                                        .or(current)
                                        .map(|projection| {
                                            let eta = format_battery_eta(projection.remaining(now));
                                            if charging {
                                                format!("Full in {eta}")
                                            } else {
                                                format!("{eta} left")
                                            }
                                        })
                                        .or_else(|| {
                                            recorded
                                                .filter(|device| !charging && flat_history(device))
                                                .map(|_| "No drain detected".to_owned())
                                        });
                                    let low = level.is_some_and(|level| {
                                        snapshot
                                            .thresholds
                                            .iter()
                                            .any(|&threshold| level <= threshold)
                                    });
                                    let (status, dot) = if charging {
                                        ("⚡ Charging", None)
                                    } else if reading.is_some() {
                                        ("Online", Some(p.accent))
                                    } else if live.is_some() {
                                        ("Detected", Some(p.muted))
                                    } else if recorded.is_some_and(|d| d.online) {
                                        ("Recently seen", Some(p.muted))
                                    } else if recorded.is_some() {
                                        ("Offline", Some(p.muted.opacity(0.45)))
                                    } else {
                                        ("Not detected", Some(p.muted.opacity(0.45)))
                                    };
                                    let status = div()
                                        .flex()
                                        .items_center()
                                        .min_w_0()
                                        .gap_1()
                                        .when(low, |row| {
                                            row.child(
                                                caption("Low", p)
                                                    .flex_none()
                                                    .mr(px(2.))
                                                    .text_size(typography::SMALL)
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.danger),
                                            )
                                        })
                                        .when_some(dot, |row, color| {
                                            row.child(
                                                div()
                                                    .size(px(5.))
                                                    .flex_none()
                                                    .rounded_full()
                                                    .bg(color),
                                            )
                                        })
                                        .child(
                                            caption(status, p)
                                                .text_size(typography::SMALL)
                                                .when(charging, |label| {
                                                    label.text_color(charging_color(p))
                                                })
                                                .truncate(),
                                        );
                                    let progress = div()
                                        .h(px(5.))
                                        .rounded_full()
                                        .overflow_hidden()
                                        .bg(p.raised.blend(p.text.opacity(0.10)))
                                        .when_some(
                                            level.filter(|&level| level > 0),
                                            |track, level| {
                                                track.child(
                                                    div().h_full().rounded_full().bg(accent).w(
                                                        gpui::relative(
                                                            f32::from(level.min(100)) / 100.,
                                                        ),
                                                    ),
                                                )
                                            },
                                        );
                                    panel(p)
                                        .px(px(11.))
                                        .py_2()
                                        .gap_1()
                                        .when(compact, |card| card.w(px(198.)).py_1().gap(px(3.)))
                                        .relative()
                                        .bg(fill)
                                        .border_color(border)
                                        .id(gpui::SharedString::from(format!("device-card-{id}")))
                                        .tooltip({
                                            let label = format!("Focus {name}");
                                            move |window, cx| {
                                                Tooltip::new(label.clone()).build(window, cx)
                                            }
                                        })
                                        .tab_index(0)
                                        .focus(move |card| card.border_color(p.accent))
                                        .cursor_pointer()
                                        .hover(move |card| {
                                            card.bg(fill.blend(p.text.opacity(0.045)))
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.focus_history_device(&focus, cx);
                                        }))
                                        .when(tint > 0., |card| {
                                            card.child(
                                                super::left_accent(accent.opacity(tint))
                                                    .left(px(3.))
                                                    .top_2()
                                                    .bottom_2()
                                                    .w(px(2.)),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(div().size(px(14.)).flex_none().children(
                                                    device_icon(id, name, p.dark).map(|icon| {
                                                        img(icon).size_full().opacity(0.8)
                                                    }),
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
                                                            typography::EMPHASIS_WEIGHT
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .child(name.to_owned()),
                                                )
                                                .child(
                                                    checkbox(
                                                        gpui::SharedString::from(format!(
                                                            "compare-{id}"
                                                        )),
                                                        checked,
                                                        index.is_some(),
                                                        p,
                                                        fill,
                                                    )
                                                    .tooltip(move |window, cx| {
                                                        Tooltip::new(if checked {
                                                            "Remove from comparison"
                                                        } else {
                                                            "Compare on chart"
                                                        })
                                                        .build(window, cx)
                                                    })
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
                                                .gap_1()
                                                .child(
                                                    metric(level_text, false)
                                                        .flex_none()
                                                        .line_height(px(24.))
                                                        .text_color(if level.is_some() {
                                                            accent
                                                        } else {
                                                            p.muted
                                                        }),
                                                )
                                                .child(status),
                                        )
                                        .child(progress)
                                        .when_some(runtime, |card, runtime| {
                                            card.child(
                                                numeric_caption(runtime, p).line_height(px(16.)),
                                            )
                                        })
                                }),
                        ),
                )
            })
    }

    fn focus_history_device(&mut self, identity: &str, cx: &mut Context<Self>) {
        if self.history.focused.as_deref() != Some(identity) {
            let previous = self.history.focused.replace(identity.to_owned());
            self.history.focus_changed = selection_start().map(|start| (previous, start));
            cx.notify();
        }
    }

    fn summary(
        &self,
        snapshot: &Snapshot,
        now: i64,
        compact: bool,
        p: Colors,
        cx: &mut Context<Self>,
    ) -> Div {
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
        let Some((identity, name)) = focused.zip(name) else {
            return panel(p)
                .child(heading("Battery history", Heading::Page))
                .child(caption("No battery history recorded yet.", p));
        };
        let reading = live.and_then(|live| live.reading);
        let charging = reading.map_or_else(
            || device.is_some_and(|d| d.charging && d.online),
            |r| r.charging,
        );
        let [current, cycle] = self.device_forecasts(snapshot, recorded, reading, charging, now);
        let runtime = current
            .filter(|projection| projection.kind != ForecastKind::RecentDischarge)
            .or(cycle.filter(|_| !charging))
            .or(current);
        let level = reading
            .and_then(|reading| reading.level.value())
            .or_else(|| device.and_then(|device| device.latest_percent));
        let level_text = match reading.map(|reading| reading.level) {
            Some(LiveLevel::Estimated(level)) => format!("≈{level}%"),
            _ => percent(level),
        };
        let accent = series_color(self.history.color_slot(identity), p.dark);
        let status = if charging {
            "Charging"
        } else if reading.is_some() {
            "Online"
        } else if device.is_some_and(|device| device.online) {
            "Recently seen"
        } else if live.is_some() {
            "Detected"
        } else {
            "Offline"
        };
        let at = device.map(|device| device.last_at);
        let last_reading = at.map_or_else(
            || "No recorded history".into(),
            |at| {
                let age = now.saturating_sub(at).max(0);
                let relative = match age / 60 {
                    0 => "just now".into(),
                    minutes @ 1..=59 => format!("{minutes} min ago"),
                    hours @ 60..=1439 => format!("{} h ago", hours / 60),
                    days => format!("{} d ago", days / 1440),
                };
                format!("Last reading {relative}")
            },
        );
        panel(p)
            .bg(p.surface.blend(accent.opacity(if p.dark { 0.045 } else { 0.035 })))
            .gap_2()
            .when(compact, |summary| summary.py_1().gap_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(battery_gauge(level, level_text, accent, p, compact))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .children(device_icon(identity, name, p.dark).map(|icon| {
                                        img(icon).size(px(16.)).flex_none()
                                    }))
                                    .child(
                                        heading(name.to_owned(), Heading::CompactPage)
                                            .truncate(),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(caption(status, p).text_color(if charging {
                                        charging_color(p)
                                    } else {
                                        p.text
                                    }))
                                    .child(
                                        caption(last_reading, p)
                                            .id("last-reading")
                                            .truncate()
                                            .when_some(at, |label, at| {
                                                label.tooltip(move |window, cx| {
                                                    Tooltip::new(platform::exact_date(at))
                                                        .build(window, cx)
                                                })
                                            }),
                                    ),
                            ),
                    )
                    .when_some(runtime, |row, projection| {
                        row.child(
                            div()
                                .flex_none()
                                .text_right()
                                .child(caption(
                                    if charging { "Time to full" } else { "Time remaining" },
                                    p,
                                ))
                                .child(
                                    metric(format_battery_eta(projection.remaining(now)), false)
                                        .text_size(px(26.))
                                        .line_height(px(29.)),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .border_t(BORDER_WIDTH)
                    .border_color(p.panel_border())
                    .pt_2()
                    .when(compact, |metrics| metrics.pt_1())
                    .children([
                        ("Time online", recorded.map(|i| human_duration(snapshot.charts[i].online_seconds)),
                            device.map(|d| {
                                let period = if snapshot.data.window_days == u32::MAX { "of recorded history".to_owned() } else { format!("of {}d", snapshot.data.window_days) };
                                format!("{period} · {} readings", d.points.len())
                            }), None),
                        (current.map_or(if charging { "Current charge" } else { "Live discharge" }, |p| p.kind.label()),
                            current.map(|p| p.rate_label()), current.map(|p| p.eta_label(now)), current.map(|p| p.kind)),
                        (if charging { "Previous discharge cycle" } else { "Discharge since last charge" },
                            cycle.map(|p| p.rate_label()), cycle.map(|p| p.eta_label(now))
                                .or_else(|| device.filter(|device| !charging && flat_history(device)).map(|_| "No drain detected".to_owned())),
                            cycle.map(|p| p.kind)),
                    ].into_iter().enumerate().map(|(i, (label, value, detail, kind))| {
                        let fit = kind.and_then(|kind| recorded.and_then(|i| kind.fit(snapshot, i)));
                        let compact_detail = if compact { detail.clone() } else { None };
                        div()
                            .id(("history-stat", i))
                            .when(fit.is_some(), |card| card.on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                this.history.rate_hovered = if *hovered { kind } else { None };
                                cx.notify();
                            })))
                            .flex_1()
                            .min_w_0()
                            .pr_2()
                            .when(i != 0, |metric| metric.pl_3().border_l(BORDER_WIDTH).border_color(p.panel_border()))
                            .child(caption(label, p).text_color(kind.map_or(p.text, |kind| kind.legend_color(p))))
                            .child(metric(value.unwrap_or_else(|| "—".into()), true)
                                .id(("history-metric", i))
                                .line_height(px(21.))
                                .when(i != 0 || compact_detail.is_some(), |value| value.tooltip(move |window, cx| {
                                    let explanation = fit.map_or_else(|| "Battery percentage-point change per unit of time.".to_owned(),
                                        |fit| format!("{} · Rate measured from {} to {}.", fit.rate_label(), platform::summary_date(fit.start_at), platform::summary_date(fit.latest.t)));
                                    let tooltip = match (i, compact_detail.as_deref()) {
                                        (0, Some(detail)) => detail.to_owned(),
                                        (_, Some(detail)) => format!("{detail}\n{explanation}"),
                                        _ => explanation,
                                    };
                                    Tooltip::new(tooltip).build(window, cx)
                                })))
                            .when(!compact, |stat| {
                                stat.child(numeric_caption(detail.unwrap_or_else(|| " ".into()), p))
                            })
                    })),
            )
    }
    fn trend(
        &mut self,
        snapshot: &Arc<Snapshot>,
        viewport: ChartViewport<'_>,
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
        let chart = cx.weak_entity();
        let state = &self.history;
        type DisplayOption = (&'static str, bool, fn(&mut State));
        let display_options: [DisplayOption; 5] = [
            ("Fit Y-axis to data", state.fit_levels, |s| {
                s.fit_levels = !s.fit_levels
            }),
            ("Sample markers", !state.hide_markers, |s| {
                s.hide_markers = !s.hide_markers
            }),
            ("Bridge gaps", state.bridge_gaps, |s| {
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
        let view_menu = button(
            "chart-view",
            if state.fit_levels {
                "Chart view · Fit"
            } else {
                "Chart view"
            },
            p,
            false,
            true,
            cx,
        )
        .child(icon(IconName::ChevronDown, p.text))
        .dropdown_menu_with_anchor(gpui::Corner::TopRight, move |mut menu, _, _| {
            let item = |label, checked, change: fn(&mut State)| {
                let chart = chart.clone();
                PopupMenuItem::new(label)
                    .checked(checked)
                    .on_click(move |_, _, cx| {
                        let _ = chart.update(cx, |this, cx| {
                            change(&mut this.history);
                            cx.notify();
                        });
                    })
            };
            for (label, checked, change) in display_options {
                menu = menu.item(item(label, checked, change));
            }

            menu = menu
                .separator()
                .item(item(expand_label, false, |s| s.expanded = !s.expanded))
                .item(item(select_label, false, |s| s.selecting = !s.selecting));
            if can_reset_zoom {
                menu = menu.item(item("Reset zoom", false, |s| s.zoom = None));
            }

            menu
        });
        let toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(SECTION_GAP)
            .gap_y_2()
            .child(
                heading("Battery trend", Heading::Section)
                    .flex_1()
                    .min_w(px(110.)),
            )
            .child(history_track(p).children(
                [(1, "24h"), (7, "7d"), (30, "30d"), (u32::MAX, "All")].map(|(days, label)| {
                    history_segment(
                        format!("days-{days}"),
                        label,
                        p,
                        self.days == days,
                        None,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.days != days {
                            this.days = days;
                            this.history.zoom = None;
                            this.history.selection = None;
                            this.history.interval_readings = false;
                            if let Some(inspector) = &this.history.inspector {
                                inspector
                                    .update(cx, |inspector, cx| inspector.set_cursor(None, cx));
                            }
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
                        toggle("forecast", self.history.forecast_enabled, true, p, cx).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.history.forecast_enabled = !this.history.forecast_enabled;
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .child(view_menu);
        let plot = self.plot_element(snapshot, &visible, viewport, p, window, cx);
        panel(p)
            .relative()
            .child(toolbar)
            .when(!viewport.projections.is_empty(), |panel| {
                panel.child(
                    div().flex().flex_wrap().gap_x_4().gap_y_1().children(
                        ForecastKind::ALL
                            .into_iter()
                            .filter(|kind| {
                                viewport
                                    .projections
                                    .iter()
                                    .any(|(_, projection)| projection.kind == *kind)
                            })
                            .map(|kind| {
                                let (dash, step) = kind.dashes();
                                let color = kind.legend_color(p);
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(div().flex().gap(px(step - dash)).children(
                                        (0..if dash < 2. { 5 } else { 3 }).map(|_| {
                                            div().w(px(dash)).h(px(1.5)).rounded_full().bg(color)
                                        }),
                                    ))
                                    .child(caption(kind.label(), p).text_color(color))
                            }),
                    ),
                )
            })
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
                                    button(format!("interval-{i}"), label, p, false, true, cx)
                                        .on_click(cx.listener(move |this, _, _, cx| {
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
                                        }))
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
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let rows = self.history.readings(snapshot, range);
        let count = rows.len();
        let data = Arc::clone(snapshot);
        let displayed = Arc::clone(&rows);
        let order = self.history.ascending;
        let scope = self.history.readings_scope(range);
        let selected = self
            .history
            .selected
            .as_ref()
            .filter(|(identity, point)| {
                self.history.includes_device(identity)
                    && (scope.start..=scope.end).contains(&point.t)
                    && (!self.history.charging_only || point.c)
            })
            .cloned();
        let selected_copy = selected.clone();
        let entity = cx.weak_entity();
        let visible_rows = if window.viewport_size().height < px(640.) {
            4
        } else {
            6
        };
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
                        .child(table_row([
                            numeric_caption(platform::date(point.t), p),
                            caption(device.name.clone(), p),
                            numeric_caption(percent(point.p), p),
                            numeric_caption(voltage(point.v), p),
                            caption(if point.c { "Yes" } else { "No" }, p),
                            caption("Online", p),
                        ]))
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
        .h(READING_ROW_HEIGHT * count.min(visible_rows) as f32)
        .w_full();
        let export = Export {
            rows: Arc::clone(&rows),
            range: 0..count,
            oldest_first: order,
        };
        let export_snapshot = Arc::clone(snapshot);
        let enabled = count > 0 && !self.history.exporting;
        let controls = p.history_controls();
        panel(p)
            .gap_0()
            .when(self.history.collapsed, |panel| panel.py_1())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x_3()
                    .gap_y_2()
                    .when(!self.history.collapsed, |toolbar| toolbar.mb_3())
                    .child(
                        div()
                            .id("readings-heading")
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .child(heading(
                                "Readings",
                                if self.history.collapsed {
                                    Heading::Label
                                } else {
                                    Heading::Section
                                },
                            ))
                            .child(
                                caption(format!("{count} rows"), controls)
                                    .text_size(typography::SMALL)
                                    .when(!self.history.collapsed, |count| {
                                        count.rounded_full().bg(controls.canvas).px_2().py_0p5()
                                    }),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.history.collapsed = !this.history.collapsed;
                                cx.notify();
                            })),
                    )
                    .when(!self.history.collapsed, |toolbar| {
                        toolbar.child(
                            history_track(p).flex_none().children(
                                ["Visible devices", "Focused device"]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, label)| {
                                        let selected = self.history.filter == i;
                                        history_segment(
                                            format!("reading-filter-{i}"),
                                            label,
                                            p,
                                            selected,
                                            self.history.scope_changed,
                                            cx,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                if this.history.filter != i {
                                                    this.history.scope_changed = selection_start();
                                                }
                                                this.history.filter = i;
                                                this.history.selected = None;
                                                cx.notify();
                                            }),
                                        )
                                    }),
                            ),
                        )
                    })
                    .when(!self.history.collapsed, |toolbar| {
                        toolbar.child(
                            charging_filter(
                                p,
                                self.history.charging_only,
                                self.history.charging_changed,
                                cx,
                            )
                            .flex_none()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.history.charging_only = !this.history.charging_only;
                                this.history.charging_changed = selection_start();
                                this.history.selected = None;
                                cx.notify();
                            })),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap_1()
                            .ml(gpui::auto())
                            .child(
                                if self.history.exporting {
                                    button("export", "Exporting…", p, false, false, cx).h(px(28.))
                                } else {
                                    icon_button("export", IconName::ArrowDown, p, enabled, cx)
                                }
                                .tooltip("Export CSV")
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
                            .when(
                                !self.history.collapsed || selected_copy.is_some(),
                                |actions| {
                                    actions.child(
                                        icon_button(
                                            "copy-reading",
                                            IconName::Copy,
                                            p,
                                            selected_copy.is_some(),
                                            cx,
                                        )
                                        .tooltip(if selected_copy.is_some() {
                                            "Copy reading"
                                        } else {
                                            "Select a row to copy"
                                        })
                                        .on_click(
                                            cx.listener(move |_, _, _, cx| {
                                                if let Some((identity, reading)) = &selected_copy {
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(format!(
                                                            "{}\t{}\t{}\t{}\t{}",
                                                            platform::date(reading.t),
                                                            identity,
                                                            percent(reading.p),
                                                            voltage(reading.v),
                                                            reading.c
                                                        )),
                                                    );
                                                }
                                            }),
                                        ),
                                    )
                                },
                            )
                            .child(
                                icon_button(
                                    "collapse",
                                    if self.history.collapsed {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronUp
                                    },
                                    p,
                                    true,
                                    cx,
                                )
                                .tooltip(if self.history.collapsed {
                                    "Expand readings"
                                } else {
                                    "Collapse readings"
                                })
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.history.collapsed = !this.history.collapsed;
                                        cx.notify();
                                    },
                                )),
                            ),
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
                            if index == 5 {
                                return heading(label, Heading::Label).into_any_element();
                            }
                            Button::new(("sort", index))
                                .custom(button_style(p, cx, p.raised, p.border.opacity(0.), p.text))
                                .focus(move |style| style.border_color(p.accent))
                                .h(px(28.))
                                .px_0()
                                .w_full()
                                .justify_start()
                                .child(heading(label, Heading::Label).text_color(p.text))
                                .when(self.history.sort == index, |button| {
                                    let direction = if order {
                                        IconName::ArrowUp
                                    } else {
                                        IconName::ArrowDown
                                    };
                                    button.child(icon(direction, p.text))
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.history.ascending =
                                        this.history.sort != index || !this.history.ascending;
                                    this.history.sort = index;
                                    cx.notify();
                                }))
                                .into_any_element()
                        }),
                    )
                    .bg(p.raised),
                )
                .when(count > 0, |div| div.child(table))
                .when(count == 0, |div| {
                    div.child(caption("No readings match this view.", p).mt_2().px_2())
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

const SELECTION_FADE: Duration = Duration::from_millis(140);

fn selection_start() -> Option<Instant> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION,
    };

    let mut enabled = 0i32;
    // SAFETY: this query writes one Win32 BOOL into the supplied storage.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            std::ptr::from_mut(&mut enabled).cast(),
            0,
        )
    };
    (ok != 0 && enabled != 0).then(Instant::now)
}

fn selection_amount(selected: bool, start: Option<Instant>) -> f32 {
    let time = start.map_or(1., |start| {
        (start.elapsed().as_secs_f32() / SELECTION_FADE.as_secs_f32()).min(1.)
    });
    let remaining = (1. - time).powi(3);
    if selected {
        1. - remaining
    } else {
        remaining
    }
}

fn history_track(p: Colors) -> Div {
    super::segmented(p.history_controls())
        .h(px(28.))
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(6.))
        .flex_nowrap()
}

fn history_segment(
    id: String,
    label: &'static str,
    p: Colors,
    selected: bool,
    transition: Option<Instant>,
    cx: &gpui::App,
) -> Button {
    let p = p.history_controls();
    let fill = p
        .canvas
        .blend(p.raised.opacity(selection_amount(selected, transition)));
    let p = Colors {
        canvas: fill,
        raised: fill,
        ..p
    };
    super::segment(id, label, p, selected, true, cx)
        .h(px(22.))
        .px(px(10.))
        .rounded(px(4.))
}

fn charging_filter(p: Colors, active: bool, transition: Option<Instant>, cx: &gpui::App) -> Button {
    let controls = p.history_controls();
    let amber: Hsla = rgb(0xeab308).into();
    let text = if !active {
        controls.muted
    } else if p.dark {
        rgb(0xfacc15).into()
    } else {
        charging_color(p)
    };
    let fill = controls.canvas.blend(
        p.surface
            .blend(amber.opacity(0.12))
            .opacity(selection_amount(active, transition)),
    );
    let border = if active {
        amber.opacity(0.35)
    } else {
        controls.border
    };
    Button::new("readings-charging")
        .custom(button_style(p, cx, fill, border, text))
        .h(px(28.))
        .px(px(10.))
        .rounded(px(6.))
        .border_1()
        .focus(move |style| style.border_color(p.accent))
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_size(typography::SMALL)
                .text_color(text)
                .font_weight(typography::LABEL_WEIGHT)
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let origin = bounds
                                .origin
                                .map(|edge| snap_edge(edge, window.scale_factor()));
                            let at = |x, y| origin + point(px(x), px(y));
                            let mut bolt = PathBuilder::fill();
                            bolt.move_to(at(6., 0.));
                            for (x, y) in [(1., 7.), (4.5, 7.), (4., 12.), (9., 5.), (5.5, 5.)] {
                                bolt.line_to(at(x, y));
                            }
                            bolt.close();
                            if let Ok(path) = bolt.build() {
                                window.paint_path(path, text);
                            }
                        },
                    )
                    .w(px(10.))
                    .h(px(12.)),
                )
                .child("Charging only"),
        )
}

fn battery_gauge(level: Option<u8>, label: String, accent: Hsla, p: Colors, compact: bool) -> Div {
    let diameter = px(if compact { 48. } else { 56. });
    let stroke = px(3.);
    let track = p.raised.blend(p.muted.opacity(0.12));
    div()
        .relative()
        .size(diameter)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let center = bounds.center();
                    let radius = (bounds.size.width - stroke) / 2.;
                    let radii = point(radius, radius);
                    let top = center - point(px(0.), radius);
                    let bottom = center + point(px(0.), radius);
                    let mut path = PathBuilder::stroke(stroke);
                    path.move_to(top);
                    path.arc_to(radii, px(0.), false, true, bottom);
                    path.arc_to(radii, px(0.), false, true, top);
                    path.close();
                    if let Ok(path) = path.build() {
                        window.paint_path(path, track);
                    }
                    if let Some(level) = level.filter(|level| *level > 0) {
                        let angle = std::f32::consts::TAU * f32::from(level.min(100)) / 100.;
                        let mut arc = PathBuilder::stroke(stroke);
                        arc.move_to(top);
                        if level > 50 {
                            arc.arc_to(radii, px(0.), false, true, bottom);
                        }
                        let end = center + point(radius * angle.sin(), -radius * angle.cos());
                        arc.arc_to(radii, px(0.), false, true, end);
                        if let Ok(path) = arc.build() {
                            window.paint_path(path, accent);
                        }
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .child(
            metric(label, true)
                .text_size(px(if compact { 14. } else { 16. }))
                .text_color(if level.is_some() { p.text } else { p.muted }),
        )
}

fn charging_color(p: Colors) -> Hsla {
    rgb(if p.dark { 0xe1b85a } else { 0x80530a }).into()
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

const READING_ROW_HEIGHT: Pixels = px(32.);

fn table_row<T: IntoElement>(cells: impl IntoIterator<Item = T>) -> Div {
    div()
        .h(READING_ROW_HEIGHT)
        .w_full()
        .flex()
        .items_center()
        .px_2()
        .children(
            cells
                .into_iter()
                .zip([0.27, 0.21, 0.13, 0.13, 0.16, 0.10])
                .map(|(cell, fraction)| {
                    div()
                        .w(gpui::relative(fraction))
                        .min_w_0()
                        .pr_1()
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

fn runtime_projection(
    reading: Option<LiveReading>,
    fit: Option<Forecast>,
    kind: ForecastKind,
    live_at: i64,
    now: i64,
) -> Option<Projection> {
    if reading.is_some_and(|reading| reading.level.value() == Some(100)) {
        return None;
    }
    if let Some(reading) = reading.filter(|reading| !reading.charging) {
        if let (Some(level @ 1..=99), Some(seconds)) =
            (reading.level.value(), reading.remaining_seconds)
        {
            let start_at = live_at.min(now);
            let end_at = start_at.checked_add(i64::try_from(seconds).ok()?)?;
            return (end_at > now).then_some(Projection {
                start_at,
                end_at,
                level,
                target: 0,
                kind: ForecastKind::LiveDischarge,
            });
        }
    }
    history_projection(reading, fit?, kind, now)
}

fn history_projection(
    reading: Option<LiveReading>,
    fit: Forecast,
    kind: ForecastKind,
    now: i64,
) -> Option<Projection> {
    let level = fit.latest.p?;
    if reading.is_some_and(|reading| {
        reading.charging != fit.latest.c
            || reading.level.value().is_some_and(|value| value != level)
    }) {
        return None;
    }
    let end_at = fit.eta()?;
    (end_at > now).then_some(Projection {
        start_at: fit.latest.t,
        level,
        end_at,
        target: fit.endpoint(),
        kind,
    })
}

fn flat_history(device: &DashboardDevice) -> bool {
    let Some(level) = device.latest_percent else {
        return false;
    };
    let mut recorded = device
        .points
        .iter()
        .rev()
        .take_while(|point| !point.c)
        .filter_map(|point| point.p);
    recorded.next() == Some(level)
        && recorded.next() == Some(level)
        && recorded.all(|point| point == level)
}

fn series_color(index: usize, dark: bool) -> Hsla {
    let colors = if dark {
        [0x49c6e4, 0x65d5ab, 0x9daafa, 0xe99bd4, 0xffb79f]
    } else {
        [0x00678a, 0x00774d, 0x3c4f9e, 0x913175, 0x995631]
    };
    rgb(colors[index % colors.len()]).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_projection_preserves_the_tray_duration_and_endpoint_across_renders() {
        let reading = LiveReading {
            level: LiveLevel::Exact(52),
            charging: false,
            remaining_seconds: Some(5_401),
        };
        let projection =
            runtime_projection(Some(reading), None, ForecastKind::RecentDischarge, 100, 120)
                .unwrap();
        assert_eq!(format_battery_eta(projection.remaining(120)), "1h 31m");
        assert_eq!(
            (
                projection.start_at,
                projection.end_at,
                projection.level,
                projection.target
            ),
            (100, 5_501, 52, 0)
        );
        assert_eq!(
            runtime_projection(Some(reading), None, ForecastKind::RecentDischarge, 100, 240)
                .map(|p| p.end_at),
            Some(5_501)
        );
        assert!(runtime_projection(
            Some(reading),
            None,
            ForecastKind::RecentDischarge,
            100,
            5_501
        )
        .is_none());
    }

    #[test]
    fn full_devices_omit_live_eta() {
        let full = LiveReading {
            level: LiveLevel::Exact(100),
            charging: false,
            remaining_seconds: Some(3600),
        };
        assert!(
            runtime_projection(Some(full), None, ForecastKind::RecentDischarge, 0, 0).is_none()
        );
    }

    #[test]
    fn fitted_axis_only_includes_the_visible_part_of_a_forecast() {
        let projection = Projection {
            start_at: 100,
            end_at: 200,
            level: 50,
            target: 0,
            kind: ForecastKind::SinceCharge,
        };
        assert_eq!(
            projection.levels_in(TimeRange {
                start: 130,
                end: 150
            }),
            Some((25, 35))
        );
        assert_eq!(projection.levels_in(TimeRange { start: 50, end: 90 }), None);
    }
}
