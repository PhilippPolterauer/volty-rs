use std::{cell::RefCell, rc::Rc, sync::Arc};

use gpui::{
    canvas, div, fill, font, point, prelude::*, px, quad, rgb, size, Bounds, ContentMask, Context,
    FontWeight, Hsla, MouseButton, PathBuilder, Pixels, Point, TextRun, Window,
};
use gpui_component::button::{Button, ButtonCustomVariant, ButtonVariants};

use crate::dashboard::{
    model::{DashboardDevice, DashboardPoint, OFFLINE_AFTER_SECONDS},
    window::chart::nearest,
};

use super::super::UI_FONT_FAMILY;
use super::{
    forecast_available, platform, series_color, ChartViewport, Colors, Dashboard, Snapshot,
    TimeRange,
};

const LEFT_INSET: f32 = 122.;
const RIGHT_INSET: f32 = 51.;
const TOP_INSET: f32 = 7.;
const READINGS_INSET: f32 = 9.;

impl Dashboard {
    pub(super) fn plot_element(
        &self,
        snapshot: &Arc<Snapshot>,
        visible: &[usize],
        viewport: ChartViewport,
        p: Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ChartViewport { full, range, now } = viewport;
        let state = &self.history;
        let plot = Plot {
            snapshot: Arc::clone(snapshot),
            visible: visible
                .iter()
                .map(|&i| {
                    (
                        i,
                        series_color(state.color_slot(&snapshot.data.devices[i].identity), p.dark),
                    )
                })
                .collect(),
            range,
            now,
            colors: p,
            focused: state.focused.clone(),
            selection: state.selection,
            cursor: state.hovered,
            readings_collapsed: state.hover_readings_collapsed,
            markers: !state.hide_markers,
            cadence: state.cadence.clone(),
            forecasts: if state.forecast_enabled {
                state.forecasts
            } else {
                [false; 3]
            },
            charging: !state.hide_charging,
            thresholds: !state.hide_thresholds,
            fit_levels: state.fit_levels,
            geometry: state.geometry.clone(),
            bridge_gaps: state.bridge_gaps,
        };
        let bounds = state.plot.clone();
        let viewport_size = window.viewport_size();
        let height = f32::from(viewport_size.height);
        let graph = if state.expanded {
            (height - 160.).max(360.)
        } else if viewport_size.width < px(800.) {
            // Leave room above the plot for the stacked device cards and summary.
            (height * 0.6 - 190.).clamp(113., (height * 0.44).max(113.))
        } else {
            (height * 0.44).max(175.)
        };
        let activity = if visible.is_empty() {
            0.
        } else {
            41. + visible.len() as f32 * 21.
        };
        let being_selected = state.selecting;
        div()
            .id("history-plot")
            .relative()
            .flex_none()
            .w_full()
            .h(px(graph + activity))
            .when(being_selected, |view| view.cursor_crosshair())
            .child(
                canvas(
                    move |area, _, _| {
                        let graph = Bounds {
                            origin: area.origin + point(px(LEFT_INSET), px(TOP_INSET)),
                            size: size(
                                (area.size.width - px(LEFT_INSET + RIGHT_INSET)).max(px(1.)),
                                px(graph - 31.),
                            ),
                        };
                        bounds.set(graph);
                        graph
                    },
                    move |area, graph, window, cx| plot.paint(area, graph, window, cx),
                )
                .size_full(),
            )
            .when(state.hovered.is_some() && !visible.is_empty(), |view| {
                let collapsed = state.hover_readings_collapsed;
                view.child(
                    div()
                        .id("hover-readings-control")
                        .absolute()
                        .right(px(RIGHT_INSET + 6.))
                        .top(px(TOP_INSET + READINGS_INSET + 3.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            Button::new("toggle-hover-readings")
                                .custom(
                                    ButtonCustomVariant::new(cx)
                                        .color(p.raised)
                                        .border(p.border)
                                        .hover(p.border),
                                )
                                .size(px(24.))
                                .p_0()
                                .border_1()
                                .rounded_md()
                                .tooltip(if collapsed {
                                    "Show readings"
                                } else {
                                    "Hide readings"
                                })
                                .child(
                                    canvas(
                                        |_, _, _| (),
                                        move |bounds, _, window, _| {
                                            let center = bounds.center();
                                            let direction = if collapsed { -1. } else { 1. };
                                            let offset = px(2. * direction);
                                            let mut path = PathBuilder::stroke(px(1.5));
                                            path.move_to(center + point(-offset, -px(4.)));
                                            path.line_to(center + point(offset, px(0.)));
                                            path.line_to(center + point(-offset, px(4.)));
                                            if let Ok(path) = path.build() {
                                                window.paint_path(path, p.text);
                                            }
                                        },
                                    )
                                    .size(px(12.)),
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.history.hover_readings_collapsed =
                                        !this.history.hover_readings_collapsed;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .on_mouse_move(
                cx.listener(move |this, event: &gpui::MouseMoveEvent, _, cx| {
                    let bounds = this.history.plot.get();
                    let at = (event.position.x >= bounds.left()
                        && event.position.x <= bounds.right())
                    .then(|| time_at(range, bounds, event.position.x));
                    if let Some(start) = this.history.drag_start.filter(|_| event.dragging()) {
                        let end = time_at(range, bounds, event.position.x).min(
                            this.snapshot
                                .as_ref()
                                .map_or(i64::MAX, |snapshot| snapshot.data.generated_at),
                        );
                        this.history.selection = (start != end).then_some(TimeRange {
                            start: start.min(end),
                            end: start.max(end),
                        });
                    }
                    if this.history.hovered != at || this.history.drag_start.is_some() {
                        this.history.hovered = at;
                        cx.notify();
                    }
                }),
            )
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered && this.history.hovered.take().is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    let bounds = this.history.plot.get();
                    if event.position.x < bounds.left() || event.position.x > bounds.right() {
                        return;
                    }
                    let at = time_at(range, bounds, event.position.x);
                    if this.history.selecting && bounds.contains(&event.position) {
                        this.history.drag_start = Some(
                            at.min(
                                this.snapshot
                                    .as_ref()
                                    .map_or(i64::MAX, |snapshot| snapshot.data.generated_at),
                            ),
                        );
                        this.history.selection = None;
                        this.history.interval_readings = false;
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.history.drag_start = None;
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.history.drag_start = None;
                    cx.notify();
                }),
            )
            .on_scroll_wheel(
                cx.listener(move |this, event: &gpui::ScrollWheelEvent, _, cx| {
                    let pan = event.modifiers.shift;
                    if !pan && !event.modifiers.control && !event.modifiers.platform {
                        return;
                    }
                    let bounds = this.history.plot.get();
                    let delta = event.delta.pixel_delta(px(24.));
                    let scroll = f32::from(delta.y + delta.x);
                    let at = time_at(range, bounds, event.position.x);
                    this.history.zoom = Some(range.zoom(full, at, scroll, pan));
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }
}

struct Plot {
    snapshot: Arc<Snapshot>,
    visible: Vec<(usize, Hsla)>,
    range: TimeRange,
    now: i64,
    colors: Colors,
    focused: Option<String>,
    selection: Option<TimeRange>,
    cursor: Option<i64>,
    readings_collapsed: bool,
    markers: bool,
    cadence: Vec<Option<i64>>,
    forecasts: [bool; 3],
    charging: bool,
    thresholds: bool,
    fit_levels: bool,
    bridge_gaps: bool,
    geometry: GeometryCache,
}

#[derive(Clone, Default)]
pub(super) struct GeometryCache(Rc<RefCell<Option<Geometry>>>);

struct Geometry {
    snapshot: Arc<Snapshot>,
    visible: Vec<(usize, Hsla)>,
    focused: Option<String>,
    range: TimeRange,
    graph: Bounds<Pixels>,
    scale: (u8, u8),
    fit_levels: bool,
    forecasts: [bool; 3],
    paths: Vec<Option<gpui::Path<Pixels>>>,
}

fn battery_y(graph: Bounds<Pixels>, (low, high): (u8, u8), level: u8) -> Pixels {
    graph.bottom()
        - graph.size.height * ((f32::from(level.min(100)) - f32::from(low)) / f32::from(high - low))
}

impl Plot {
    fn samples<'a>(&self, device: &'a DashboardDevice, neighbors: bool) -> &'a [DashboardPoint] {
        let first = device.points.partition_point(|p| p.t < self.range.start);
        let last = device.points.partition_point(|p| p.t <= self.range.end);
        &device.points[first.saturating_sub(usize::from(neighbors))
            ..(last + usize::from(neighbors)).min(device.points.len())]
    }

    fn geometry(
        &self,
        graph: Bounds<Pixels>,
        x: impl Fn(i64) -> Pixels,
    ) -> std::cell::Ref<'_, Geometry> {
        let current = self.geometry.0.borrow();
        if current.as_ref().is_some_and(|cached| {
            Arc::ptr_eq(&cached.snapshot, &self.snapshot)
                && cached.visible == self.visible
                && cached.focused == self.focused
                && cached.range == self.range
                && cached.graph == graph
                && cached.fit_levels == self.fit_levels
                && cached.forecasts == self.forecasts
        }) {
            return std::cell::Ref::map(current, |cache| cache.as_ref().unwrap());
        }
        drop(current);
        let mut scale = (0, 100);
        if self.fit_levels {
            let mut bounds = None::<(u8, u8)>;
            for &(i, _) in &self.visible {
                let points = self.samples(&self.snapshot.data.devices[i], false);
                let forecasts = self.snapshot.charts[i]
                    .forecasts
                    .into_iter()
                    .zip(self.forecasts)
                    .filter_map(|(fit, enabled)| {
                        fit.filter(|fit| enabled && forecast_available(*fit, self.now))
                    })
                    .flat_map(|fit| [fit.latest.p, Some(fit.endpoint())]);
                for level in points
                    .iter()
                    .map(|point| point.p)
                    .chain(forecasts)
                    .flatten()
                {
                    let level = level.min(100);
                    bounds = Some(bounds.map_or((level, level), |(low, high)| {
                        (low.min(level), high.max(level))
                    }));
                }
            }
            if let Some((low, high)) = bounds {
                scale = (
                    low.saturating_sub(3) / 5 * 5,
                    (high.saturating_add(3).div_ceil(5) * 5).min(100),
                );
            }
        }
        let paths = self
            .visible
            .iter()
            .map(|&(i, _)| {
                let device = &self.snapshot.data.devices[i];
                let mut path = PathBuilder::stroke(trace_width(
                    self.focused.as_deref() == Some(device.identity.as_str()),
                ));
                let mut drawing = false;
                for pair in self.samples(device, true).windows(2) {
                    let [a, b] = [pair[0], pair[1]];
                    if connection(device, a, b, self.cadence[i]) == Connection::Observed {
                        if !drawing {
                            path.move_to(point(x(a.t), battery_y(graph, scale, a.p.unwrap())));
                        }
                        path.line_to(point(x(b.t), battery_y(graph, scale, b.p.unwrap())));
                        drawing = true;
                    } else {
                        drawing = false;
                    }
                }
                path.build().ok()
            })
            .collect();
        *self.geometry.0.borrow_mut() = Some(Geometry {
            snapshot: Arc::clone(&self.snapshot),
            visible: self.visible.clone(),
            focused: self.focused.clone(),
            range: self.range,
            graph,
            scale,
            fit_levels: self.fit_levels,
            forecasts: self.forecasts,
            paths,
        });
        std::cell::Ref::map(self.geometry.0.borrow(), |cache| cache.as_ref().unwrap())
    }

    fn paint(
        &self,
        area: Bounds<Pixels>,
        graph: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        let x = |at: i64| {
            graph.left()
                + graph.size.width
                    * ((at - self.range.start) as f64 / (self.range.end - self.range.start) as f64)
                        as f32
        };
        let geometry = self.geometry(graph, x);
        let (low, high) = geometry.scale;
        let y = |level: u8| battery_y(graph, geometry.scale, level);
        let p = self.colors;
        let charging_color = super::charging_color(p);
        let focused = self.visible.iter().map(|&(i, _)| i).find(|&i| {
            self.focused.as_deref() == Some(self.snapshot.data.devices[i].identity.as_str())
        });
        if let Some(i) = focused {
            for session in self.snapshot.data.devices[i]
                .sessions
                .iter()
                .filter(|s| !s.online)
            {
                span(
                    window,
                    graph,
                    x(session.start),
                    x(session.end),
                    p.muted.opacity(0.09),
                );
            }
        }
        if self.charging {
            for &(i, _) in &self.visible {
                for &(start, end) in &self.snapshot.charts[i].charging {
                    span(
                        window,
                        graph,
                        x(start),
                        x(end),
                        charging_color.opacity(0.23),
                    );
                }
            }
        }
        let step = match high - low {
            0..=20 => 5,
            21..=50 => 10,
            51..=85 => 20,
            _ => 25,
        };
        for level in (low..=high).filter(|&level| {
            level == low
                || level == high
                || (level % step == 0 && level - low >= 5 && high - level >= 5)
        }) {
            window.paint_quad(fill(
                Bounds::new(
                    point(graph.left(), y(level)),
                    size(graph.size.width, px(1.)),
                ),
                p.muted.opacity(0.14),
            ));
            text_at(
                format!("{level}%"),
                point(graph.left() - px(8.), y(level) - px(8.)),
                1.,
                p.muted,
                window,
                cx,
            );
        }
        for (at, label) in platform::chart_ticks(
            self.range.start,
            self.range.end,
            f32::from(graph.size.width),
        ) {
            text_at(
                label,
                point(x(at), graph.bottom() + px(5.)),
                0.5,
                p.muted,
                window,
                cx,
            );
        }
        if let Some(level) = self
            .snapshot
            .thresholds
            .iter()
            .max()
            .copied()
            .filter(|level| self.thresholds && focused.is_some() && (low..=high).contains(level))
        {
            dashed_horizontal(
                window,
                graph.left(),
                graph.right(),
                y(level),
                charging_color.opacity(0.52),
            );
            let label_y = if y(level) - graph.top() > px(16.) {
                y(level) - px(16.)
            } else {
                y(level)
            };
            text_at(
                format!("Alert {level}%"),
                point(graph.left() + px(5.), label_y),
                0.,
                charging_color,
                window,
                cx,
            );
        }
        window.with_content_mask(Some(ContentMask { bounds: graph }), |window| {
            let focus = self.focused.as_deref();
            let recorded_end = self.snapshot.data.generated_at;
            if recorded_end < self.range.end {
                span(
                    window,
                    graph,
                    x(recorded_end),
                    graph.right(),
                    p.raised.opacity(0.7),
                );
            }
            if let Some(selection) = self.selection {
                span(
                    window,
                    graph,
                    x(selection.start),
                    x(selection.end),
                    p.accent.opacity(0.22),
                );
            }
            for (row, &(i, color)) in self.visible.iter().enumerate() {
                let chart = &self.snapshot.charts[i];
                let device = &self.snapshot.data.devices[i];
                let focused = Some(device.identity.as_str()) == focus;
                let ink = color.opacity(if focused { 1. } else { 0.72 });
                let samples = self.samples(device, true);
                if let Some(path) = &geometry.paths[row] {
                    window.paint_path(path.clone(), ink);
                }
                if self.bridge_gaps {
                    for pair in samples.windows(2) {
                        let [a, b] = [pair[0], pair[1]];
                        if connection(device, a, b, self.cadence[i]) == Connection::ShortGap {
                            dashed_line(
                                window,
                                point(x(a.t), y(a.p.unwrap())),
                                point(x(b.t), y(b.p.unwrap())),
                                ink.opacity(0.38),
                                1.,
                                5.,
                            );
                        }
                    }
                }
                let mut last_marker = None::<Point<Pixels>>;
                for sample in samples.iter().filter(|point| point.c || self.markers) {
                    if let Some(level) = sample.p {
                        let center = point(x(sample.t), y(level));
                        if last_marker.is_none_or(|last| {
                            center.x - last.x >= px(5.)
                                || (sample.c && (center.y - last.y).abs() >= px(6.))
                        }) {
                            dot(
                                window,
                                center,
                                if focused { 1.35 } else { 1. },
                                ink.opacity(if sample.c { 0.62 } else { 1. }),
                            );
                            last_marker = Some(center);
                        }
                    }
                }
                for fit in chart
                    .forecasts
                    .into_iter()
                    .zip(self.forecasts)
                    .filter_map(|(fit, on)| fit.filter(|f| on && forecast_available(*f, self.now)))
                {
                    if let (Some(at), Some(level)) = (fit.eta(), fit.latest.p) {
                        dashed_line(
                            window,
                            point(x(fit.latest.t), y(level)),
                            point(x(at), y(fit.endpoint())),
                            ink.opacity(0.72),
                            5.,
                            9.,
                        );
                    }
                }
            }
        });
        let mut labels: Vec<(Pixels, Pixels)> = Vec::new();
        for &(i, color) in &self.visible {
            let device = &self.snapshot.data.devices[i];
            let last = device
                .points
                .partition_point(|sample| sample.t <= self.range.end);
            let Some(sample) = device.points[..last]
                .iter()
                .rev()
                .find(|sample| sample.p.is_some())
            else {
                continue;
            };
            if !(self.range.start..=self.range.end).contains(&sample.t) {
                continue;
            }
            let level = sample.p.unwrap();
            let center = point(x(sample.t), y(level));
            dot(window, center, 2.7, color);
            let right_aligned = center.x - graph.left() >= px(172.).min(graph.size.width / 2.);
            let label_x = if right_aligned {
                center.x - px(6.)
            } else {
                center.x + px(6.)
            };
            let label_y = [-12., 12., -28., 28.]
                .into_iter()
                .map(|offset| center.y - px(8.) + px(offset))
                .find(|at| {
                    *at >= graph.top() - px(8.)
                        && *at <= graph.bottom() - px(5.)
                        && labels.iter().all(|&(x, y)| {
                            (x - label_x).abs() >= px(172.) || (y - *at).abs() >= px(15.)
                        })
                });
            if let Some(label_y) = label_y {
                labels.push((label_x, label_y));
                text_at(
                    format!("{level}% · {}", device.name),
                    point(label_x, label_y),
                    if right_aligned { 1. } else { 0. },
                    color,
                    window,
                    cx,
                );
            }
        }
        let activity_y = graph.bottom() + px(38.);
        let offline_color = rgb(if p.dark { 0x536579 } else { 0x8a98a7 }).into();
        let online_color = rgb(if p.dark { 0xb5c4d2 } else { 0x526576 }).into();
        if !self.visible.is_empty() {
            window.paint_quad(fill(
                Bounds::new(
                    point(area.left(), activity_y - px(9.)),
                    size(area.size.width, px(1.)),
                ),
                p.border,
            ));

            text_at(
                "Device activity".into(),
                point(area.left(), activity_y),
                0.,
                p.text,
                window,
                cx,
            );
            let mut left = graph.right() - px(292.);
            for (label, color, width) in [
                ("Online", online_color, 68.),
                ("Charging", charging_color, 80.),
                ("Offline", offline_color, 66.),
                ("Unknown", p.canvas, 78.),
            ] {
                let origin = point(left, activity_y + px(3.));
                window.paint_quad(fill(Bounds::new(origin, size(px(11.), px(11.))), p.border));
                window.paint_quad(fill(
                    Bounds::new(origin + point(px(1.), px(1.)), size(px(9.), px(9.))),
                    color,
                ));
                text_at(
                    label.into(),
                    point(left + px(16.), activity_y),
                    0.,
                    p.muted,
                    window,
                    cx,
                );
                left += px(width);
            }
        }
        for (row, &(i, color)) in self.visible.iter().enumerate() {
            let device = &self.snapshot.data.devices[i];
            let top = activity_y + px(22. + row as f32 * 21.);
            let track = Bounds::new(
                point(graph.left(), top + px(2.)),
                size(graph.size.width, px(15.)),
            );
            let name_bounds = Bounds::new(
                point(area.left() + px(12.), top),
                size(graph.left() - area.left() - px(17.), px(19.)),
            );
            window.with_content_mask(
                Some(ContentMask {
                    bounds: name_bounds,
                }),
                |window| {
                    text_at(
                        device.name.clone(),
                        name_bounds.origin,
                        0.,
                        p.muted,
                        window,
                        cx,
                    );
                },
            );
            dot(window, point(area.left() + px(4.), top + px(9.)), 3., color);
            window.paint_quad(fill(track, p.canvas));
            let mut active_span = None;
            for session in &device.sessions {
                let fill = if session.online {
                    online_color
                } else {
                    offline_color
                };
                span(window, track, x(session.start), x(session.end), fill);
                if self
                    .cursor
                    .is_some_and(|at| (session.start..session.end).contains(&at))
                {
                    active_span = Some((session.start, session.end));
                }
            }
            if self.charging {
                for &(start, end) in &self.snapshot.charts[i].charging {
                    span(window, track, x(start), x(end), charging_color);
                    if self.cursor.is_some_and(|at| (start..end).contains(&at)) {
                        active_span = Some((start, end));
                    }
                }
            }
            if let Some((start, end)) = active_span {
                let left = x(start).max(track.left());
                let right = x(end).min(track.right());
                if left < right {
                    window.paint_quad(quad(
                        Bounds::new(
                            point(left, track.top()),
                            size(right - left, track.size.height),
                        ),
                        px(0.),
                        p.canvas.opacity(0.15),
                        px(1.),
                        p.text,
                        gpui::BorderStyle::Solid,
                    ));
                }
            }
        }
        if let Some(at) = self
            .cursor
            .filter(|at| (self.range.start..=self.range.end).contains(at))
        {
            let cursor_x = x(at);
            let bottom = if self.visible.is_empty() {
                graph.bottom()
            } else {
                activity_y + px(22. + self.visible.len() as f32 * 21.)
            };
            window.paint_quad(fill(
                Bounds::new(
                    point(cursor_x, graph.top()),
                    size(px(1.), bottom - graph.top()),
                ),
                p.text.opacity(0.42),
            ));
            let width = px(355.).min(graph.size.width);
            let left = graph.right() - width;
            let top = graph.top() + px(READINGS_INSET);
            let max_rows = ((f32::from(area.bottom() - top) - 60.) / 21.).max(1.) as usize;
            let count = self.visible.len().min(max_rows);
            let hidden = self.visible.len() - count;
            let height = 34. + (count + usize::from(hidden > 0)) as f32 * 21.;
            let readings: Vec<_> = self
                .visible
                .iter()
                .take(count)
                .map(|&(i, color)| {
                    let device = &self.snapshot.data.devices[i];
                    let (sample, value) = inspection(device, at, self.cadence[i]);
                    if let Some(sample) = sample
                        .filter(|sample| (self.range.start..=self.range.end).contains(&sample.t))
                    {
                        let center = point(x(sample.t), y(sample.p.unwrap()));
                        dot(window, center, 4., p.canvas);
                        dot(window, center, 2.9, color);
                    }
                    (&device.name, color, value)
                })
                .collect();
            if self.readings_collapsed || readings.is_empty() {
                return;
            }
            window.paint_quad(quad(
                Bounds::new(point(left, top), size(width, px(height))),
                px(6.),
                p.canvas,
                px(1.),
                p.border,
                gpui::BorderStyle::Solid,
            ));
            text_at(
                platform::exact_date(at),
                point(left + px(10.), top + px(8.)),
                0.,
                p.text,
                window,
                cx,
            );
            for (row, (device, color, value)) in readings.into_iter().enumerate() {
                let row_y = top + px(30. + row as f32 * 21.);
                dot(window, point(left + px(12.), row_y + px(8.)), 2.5, color);
                let name = Bounds::new(
                    point(left + px(21.), row_y),
                    size((width - px(174.)).max(px(65.)), px(18.)),
                );
                window.with_content_mask(Some(ContentMask { bounds: name }), |window| {
                    text_at(device.clone(), name.origin, 0., p.text, window, cx);
                });
                text_at(
                    value,
                    point(left + width - px(10.), row_y),
                    1.,
                    p.muted,
                    window,
                    cx,
                );
            }
            if hidden > 0 {
                text_at(
                    format!("+{hidden} more devices"),
                    point(left + px(10.), top + px(30. + count as f32 * 21.)),
                    0.,
                    p.muted,
                    window,
                    cx,
                );
            }
        }
    }
}

pub(super) fn trace_width(focused: bool) -> Pixels {
    px(if focused { 2.3 } else { 1.6 })
}

pub(super) fn sampling_cadence(points: &[DashboardPoint]) -> Option<i64> {
    let mut intervals: Vec<_> = points
        .windows(2)
        .rev()
        .filter_map(|pair| {
            let delta = pair[1].t.saturating_sub(pair[0].t);
            (pair[0].p.is_some()
                && pair[1].p.is_some()
                && (1..=OFFLINE_AFTER_SECONDS).contains(&delta))
            .then_some(delta)
        })
        .take(128)
        .collect();
    if intervals.len() < 3 {
        return None;
    }
    let middle = intervals.len() / 2;
    Some(*intervals.select_nth_unstable(middle).1)
}

#[derive(PartialEq, Eq)]
enum Connection {
    Observed,
    ShortGap,
    None,
}

fn online_at(device: &DashboardDevice, start: i64, end: i64) -> bool {
    let i = device
        .sessions
        .partition_point(|session| session.end <= start);
    device
        .sessions
        .get(i)
        .is_some_and(|session| session.online && session.start <= start && end <= session.end)
}

fn connection(
    device: &DashboardDevice,
    a: DashboardPoint,
    b: DashboardPoint,
    cadence: Option<i64>,
) -> Connection {
    let delta = b.t.saturating_sub(a.t);
    if a.c
        || b.c
        || a.p.is_none()
        || b.p.is_none()
        || delta > OFFLINE_AFTER_SECONDS
        || !online_at(device, a.t, b.t)
    {
        return Connection::None;
    }
    match cadence {
        Some(cadence) if delta > cadence * 3 / 2 => {
            if delta <= cadence * 3 {
                Connection::ShortGap
            } else {
                Connection::None
            }
        }
        _ => Connection::Observed,
    }
}

fn inspection(
    device: &DashboardDevice,
    at: i64,
    cadence: Option<i64>,
) -> (Option<DashboardPoint>, String) {
    let tolerance = (cadence.unwrap_or(120) / 2).min(OFFLINE_AFTER_SECONDS / 2) as u64;
    if let Some(sample) =
        nearest(&device.points, at).filter(|sample| sample.t.abs_diff(at) <= tolerance)
    {
        if let Some(value) = sample
            .p
            .filter(|_| sample.t == at || online_at(device, at.min(sample.t), at.max(sample.t)))
        {
            return (Some(sample), format!("{value}%"));
        }
        if sample.p.is_none() {
            return (None, "Unknown level".into());
        }
    }
    let prior = device.points.partition_point(|sample| sample.t <= at);
    match prior.checked_sub(1).map(|i| device.points[i]) {
        Some(sample) if sample.p.is_some() => (
            None,
            format!(
                "{}% · Stale ({})",
                sample.p.unwrap(),
                platform::summary_date(sample.t)
            ),
        ),
        _ => (None, "No reading".into()),
    }
}

fn time_at(range: TimeRange, bounds: Bounds<Pixels>, x: Pixels) -> i64 {
    let ratio = ((x - bounds.left()).to_f64() / bounds.size.width.to_f64()).clamp(0., 1.);
    range.start + (ratio * (range.end - range.start) as f64).round() as i64
}

fn span(window: &mut Window, rect: Bounds<Pixels>, start: Pixels, end: Pixels, color: Hsla) {
    let start = start.max(rect.left());
    let end = end.min(rect.right());
    if end > start {
        window.paint_quad(fill(
            Bounds::new(
                point(start, rect.top()),
                size(end - start, rect.size.height),
            ),
            color,
        ));
    }
}

fn dashed_horizontal(window: &mut Window, start: Pixels, end: Pixels, y: Pixels, color: Hsla) {
    let mut x = start;
    while x < end {
        window.paint_quad(fill(
            Bounds::new(point(x, y), size((end - x).min(px(3.)), px(1.))),
            color,
        ));
        x += px(8.);
    }
}

fn dot(window: &mut Window, center: Point<Pixels>, radius: f32, color: Hsla) {
    let r = px(radius);
    window.paint_quad(quad(
        Bounds::new(center - point(r, r), size(r * 2., r * 2.)),
        r,
        color,
        px(0.),
        color,
        gpui::BorderStyle::Solid,
    ));
}

fn dashed_line(
    window: &mut Window,
    start: Point<Pixels>,
    end: Point<Pixels>,
    color: Hsla,
    mark: f32,
    step: f32,
) {
    let delta = end - start;
    let length = f32::from(delta.x).hypot(f32::from(delta.y));
    let mut path = PathBuilder::stroke(px(1.2));
    let mut distance = 0.;
    while distance < length {
        path.move_to(start + delta * (distance / length));
        path.line_to(start + delta * ((distance + mark).min(length) / length));
        distance += step;
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn text_at(
    text: String,
    origin: Point<Pixels>,
    alignment: f32,
    color: Hsla,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let runs = [TextRun {
        len: text.len(),
        font: gpui::Font {
            weight: FontWeight::NORMAL,
            ..font(UI_FONT_FAMILY)
        },
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }];
    let shaped = window
        .text_system()
        .shape_line(text.into(), px(12.), &runs, None);
    let _ = shaped.paint(
        point(origin.x - shaped.width * alignment, origin.y),
        px(16.),
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dashboard::model::DashboardSession;

    fn sample(t: i64, level: Option<u8>) -> DashboardPoint {
        DashboardPoint {
            t,
            p: level,
            c: false,
            v: None,
        }
    }

    fn device() -> DashboardDevice {
        DashboardDevice {
            identity: "device".into(),
            name: "Device".into(),
            latest_percent: Some(52),
            charging: false,
            first_at: 0,
            last_at: 1500,
            online: true,
            sessions: vec![
                DashboardSession {
                    start: 0,
                    end: 850,
                    online: true,
                },
                DashboardSession {
                    start: 850,
                    end: 1500,
                    online: false,
                },
                DashboardSession {
                    start: 1500,
                    end: 1800,
                    online: true,
                },
            ],
            points: vec![
                sample(0, Some(60)),
                sample(60, Some(59)),
                sample(120, Some(58)),
                sample(180, Some(57)),
                sample(300, Some(56)),
                sample(1500, Some(52)),
            ],
        }
    }

    #[test]
    fn only_short_known_online_gaps_are_eligible_for_dots() {
        let device = device();
        let cadence = sampling_cadence(&device.points);
        assert_eq!(cadence, Some(60));
        let [a, b, c] = [device.points[2], device.points[3], device.points[4]];
        assert!(connection(&device, a, b, cadence) == Connection::Observed);
        assert!(connection(&device, b, c, cadence) == Connection::ShortGap);
        assert!(connection(&device, b, sample(420, Some(55)), cadence) == Connection::None);
        assert!(connection(&device, b, sample(240, None), cadence) == Connection::None);
        assert!(
            connection(
                &device,
                sample(840, Some(55)),
                sample(900, Some(55)),
                cadence
            ) == Connection::None
        );
        assert!(connection(&device, c, device.points[5], cadence) == Connection::None);
    }

    #[test]
    fn inspector_highlights_real_samples_and_keeps_gap_and_unknown_values_distinct() {
        let mut device = device();
        let cadence = sampling_cadence(&device.points);
        assert_eq!(inspection(&device, 185, cadence).0, Some(device.points[3]));
        let (highlight, value) = inspection(&device, 240, cadence);
        assert_eq!(highlight, None);
        assert!(value.starts_with("57% · Stale"));
        assert_eq!(
            inspection(&device, -300, cadence),
            (None, "No reading".into())
        );
        device.points.insert(4, sample(240, None));
        assert_eq!(
            inspection(&device, 240, cadence),
            (None, "Unknown level".into())
        );
    }
}
