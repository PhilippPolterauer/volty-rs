use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

use gpui::{
    canvas, div, fill, point, prelude::*, px, quad, rgb, size, AppContext, Bounds, ContentMask,
    Context, FontWeight, Hsla, MouseButton, PathBuilder, Pixels, Point, TextRun, Window,
};
use gpui_component::IconName;

use crate::dashboard::{
    model::{DashboardDevice, DashboardPoint, OFFLINE_AFTER_SECONDS},
    window::chart::{nearest, Forecast},
};

use super::super::{
    controls::icon_button,
    physical_pixels::{snap_edge, snap_stroke_width},
    typography,
};
use super::{
    platform, series_color, ChartViewport, Colors, Dashboard, ForecastKind, Projection, Snapshot,
    TimeRange,
};

const LEFT_INSET: f32 = 122.;
const RIGHT_INSET: f32 = 156.;
const LABEL_HEIGHT: f32 = 17.;
const TOP_INSET: f32 = 7.;
const READINGS_INSET: f32 = 9.;

impl Dashboard {
    pub(super) fn plot_element(
        &mut self,
        snapshot: &Arc<Snapshot>,
        visible: &[usize],
        viewport: ChartViewport<'_>,
        p: Colors,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ChartViewport {
            full,
            range,
            projections,
        } = viewport;
        let state = &self.history;
        let pinned = (|| {
            if !state.preview_readings {
                return None;
            }
            snapshot
                .data
                .devices
                .iter()
                .map(|device| device.last_at)
                .max()
                .map(|latest| latest.saturating_sub(3600))
                .filter(|at| (range.start..=range.end).contains(at))
        })();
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
            colors: p,
            focused: state.focused.clone(),
            selection: state.selection,
            markers: !state.hide_markers,
            cadence: state.cadence.clone(),
            projections: projections.to_vec(),
            charging: !state.hide_charging,
            thresholds: !state.hide_thresholds,
            fit_levels: state.fit_levels,
            geometry: state.geometry.clone(),
            fit_overlay: state.rate_hovered.and_then(|kind| {
                let i = visible.iter().copied().find(|&i| {
                    state.focused.as_deref() == Some(snapshot.data.devices[i].identity.as_str())
                })?;
                kind.fit(snapshot, i).map(|fit| (i, fit))
            }),
            bridge_gaps: state.bridge_gaps,
        };
        let bounds = state.plot.clone();
        let viewport_size = window.viewport_size();
        let height = f32::from(viewport_size.height);
        let graph = if state.expanded {
            (height - 160.).max(360.)
        } else if viewport_size.width < px(800.) {
            // Give the plot the vertical space recovered above it in compact History.
            (height * 0.56 - 185.).clamp(113., (height * 0.37).max(113.)) + 16.
        } else {
            (height * 0.37).clamp(175., 380.)
        };
        let activity = if visible.is_empty() {
            0.
        } else {
            41. + visible.len() as f32 * 21.
        };
        let being_selected = state.selecting;
        let collapsed = state.hover_readings_collapsed;
        let plot = Rc::new(plot);
        let inspector = self
            .history
            .inspector
            .get_or_insert_with(|| {
                cx.new(|_| Inspector {
                    plot: plot.clone(),
                    graph_height: graph,
                    at: None,
                    pinned,
                    collapsed,
                })
            })
            .clone();
        inspector.update(cx, |inspector, _| {
            inspector.plot = plot.clone();
            inspector.graph_height = graph;
            inspector.pinned = pinned;
        });
        let leaving = inspector.clone();
        let cached = self.history.base_chart.as_ref().filter(|base| {
            let base = base.read(cx);
            base.graph_height == graph && base.plot.same_static_inputs(&plot)
        });
        let base = if let Some(base) = cached {
            base.clone()
        } else {
            // GPUI caches the view by entity ID. Replace it in this frame when
            // the plot changes, including changes that keep the same bounds.
            let base = cx.new(|_| BaseChart {
                plot,
                graph_height: graph,
                bounds,
            });
            self.history.base_chart = Some(base.clone());
            base
        };
        div()
            .id("history-plot")
            .relative()
            .flex_none()
            .w_full()
            .h(px(graph + activity))
            .when(being_selected, |view| view.cursor_crosshair())
            .child(gpui::AnyView::from(base).cached(div().size_full().style().clone()))
            .child(inspector.clone())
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
                        cx.notify();
                    }
                    inspector.update(cx, |hover, cx| hover.set_cursor(at, cx));
                }),
            )
            .on_hover(move |hovered, _, cx| {
                if !hovered {
                    leaving.update(cx, |hover, cx| hover.set_cursor(None, cx));
                }
            })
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

pub(super) struct BaseChart {
    plot: Rc<Plot>,
    graph_height: f32,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl gpui::Render for BaseChart {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let plot = self.plot.clone();
        let height = self.graph_height;
        let bounds = self.bounds.clone();
        canvas(
            move |area, _, _| {
                let graph = chart_bounds(area, height);
                bounds.set(graph);
                graph
            },
            move |area, graph, window, cx| plot.paint(area, graph, window, cx),
        )
        .size_full()
    }
}

pub(super) struct Inspector {
    plot: Rc<Plot>,
    graph_height: f32,
    at: Option<i64>,
    pinned: Option<i64>,
    collapsed: bool,
}

impl Inspector {
    pub(super) fn set_cursor(&mut self, at: Option<i64>, cx: &mut Context<Self>) {
        if self.at != at {
            self.at = at;
            cx.notify();
        }
    }
}

impl gpui::Render for Inspector {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let at = self.pinned.or(self.at);
        let plot = self.plot.clone();
        let painted = plot.clone();
        let p = plot.colors;
        let collapsed = self.collapsed;
        let graph_height = self.graph_height;
        div()
            .absolute()
            .inset_0()
            .child(
                canvas(
                    move |area, _, _| chart_bounds(area, graph_height),
                    move |area, graph, window, cx| {
                        painted.paint_hover(area, graph, at, collapsed, window, cx)
                    },
                )
                .size_full(),
            )
            .when(at.is_some() && !plot.visible.is_empty(), |view| {
                view.child(
                    div()
                        .id("hover-readings-control")
                        .absolute()
                        .right(px(RIGHT_INSET + 6.))
                        .top(px(TOP_INSET + READINGS_INSET + 3.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            icon_button(
                                "toggle-hover-readings",
                                if collapsed {
                                    IconName::ChevronLeft
                                } else {
                                    IconName::ChevronRight
                                },
                                p,
                                true,
                                cx,
                            )
                            .size(px(24.))
                            .tooltip(if collapsed {
                                "Show chart inspector"
                            } else {
                                "Hide chart inspector"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.collapsed = !this.collapsed;
                                cx.notify();
                            })),
                        ),
                )
            })
    }
}

struct Plot {
    snapshot: Arc<Snapshot>,
    visible: Vec<(usize, Hsla)>,
    range: TimeRange,
    colors: Colors,
    focused: Option<String>,
    selection: Option<TimeRange>,
    markers: bool,
    cadence: Vec<Option<i64>>,
    projections: Vec<(usize, Projection)>,
    charging: bool,
    thresholds: bool,
    fit_levels: bool,
    bridge_gaps: bool,
    geometry: GeometryCache,
    fit_overlay: Option<(usize, Forecast)>,
}

#[derive(Clone, Default)]
pub(super) struct GeometryCache(Rc<RefCell<Option<Geometry>>>);

struct Geometry {
    snapshot: Arc<Snapshot>,
    visible: Vec<(usize, Hsla)>,
    focused: Option<String>,
    range: TimeRange,
    graph: Bounds<Pixels>,
    pixel_scale: f32,
    scale: (u8, u8),
    fit_levels: bool,
    bridge_gaps: bool,
    projections: Vec<(usize, Projection)>,
    paths: Vec<Option<gpui::Path<Pixels>>>,
    fills: Vec<Option<gpui::Path<Pixels>>>,
    labels: Vec<EndLabel>,
}

struct EndLabel {
    anchor: Point<Pixels>,
    row: Pixels,
    level: u8,
    name: String,
    color: Hsla,
    focused: bool,
}

fn space_labels(labels: &mut [EndLabel], top: Pixels, bottom: Pixels) {
    labels.sort_by(|a, b| a.anchor.y.to_f64().total_cmp(&b.anchor.y.to_f64()));
    let gap = px(LABEL_HEIGHT);
    let mut next = top;
    for label in &mut *labels {
        label.row = label.anchor.y.max(next);
        next = label.row + gap;
    }
    let mut next = bottom;
    for label in labels.iter_mut().rev() {
        label.row = label.row.min(next);
        next = label.row - gap;
    }
}

fn chart_bounds(area: Bounds<Pixels>, height: f32) -> Bounds<Pixels> {
    Bounds::new(
        area.origin + point(px(LEFT_INSET), px(TOP_INSET)),
        size(
            (area.size.width - px(LEFT_INSET + RIGHT_INSET)).max(px(1.)),
            px(height - 31.),
        ),
    )
}

fn time_x(range: TimeRange, graph: Bounds<Pixels>, at: i64) -> Pixels {
    graph.left()
        + graph.size.width * ((at - range.start) as f64 / (range.end - range.start) as f64) as f32
}

fn battery_y(graph: Bounds<Pixels>, (low, high): (u8, u8), level: u8) -> Pixels {
    graph.bottom()
        - graph.size.height * ((f32::from(level.min(100)) - f32::from(low)) / f32::from(high - low))
}

impl Plot {
    fn projections(&self, device: usize) -> impl DoubleEndedIterator<Item = Projection> + '_ {
        let start = self.projections.partition_point(|(i, _)| *i < device);
        let end = self.projections.partition_point(|(i, _)| *i <= device);
        self.projections[start..end]
            .iter()
            .map(|(_, projection)| *projection)
    }

    fn same_static_inputs(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.snapshot, &other.snapshot)
            && self.visible == other.visible
            && self.range == other.range
            && self.colors == other.colors
            && self.focused == other.focused
            && self.selection == other.selection
            && self.markers == other.markers
            && self.projections == other.projections
            && self.charging == other.charging
            && self.thresholds == other.thresholds
            && self.fit_levels == other.fit_levels
            && self.bridge_gaps == other.bridge_gaps
            && self.fit_overlay == other.fit_overlay
    }
    fn samples<'a>(&self, device: &'a DashboardDevice, neighbors: bool) -> &'a [DashboardPoint] {
        let first = device.points.partition_point(|p| p.t < self.range.start);
        let last = device.points.partition_point(|p| p.t <= self.range.end);
        &device.points[first.saturating_sub(usize::from(neighbors))
            ..(last + usize::from(neighbors)).min(device.points.len())]
    }

    fn geometry(
        &self,
        graph: Bounds<Pixels>,
        pixel_scale: f32,
        x: impl Fn(i64) -> Pixels,
    ) -> std::cell::Ref<'_, Geometry> {
        let current = self.geometry.0.borrow();
        if current.as_ref().is_some_and(|cached| {
            Arc::ptr_eq(&cached.snapshot, &self.snapshot)
                && cached.visible == self.visible
                && cached.focused == self.focused
                && cached.range == self.range
                && cached.graph == graph
                && cached.pixel_scale == pixel_scale
                && cached.fit_levels == self.fit_levels
                && cached.bridge_gaps == self.bridge_gaps
                && cached.projections == self.projections
        }) {
            return std::cell::Ref::map(current, |cache| cache.as_ref().unwrap());
        }
        drop(current);
        let mut scale = (0, 100);
        if self.fit_levels {
            let mut bounds = None::<(u8, u8)>;
            for &(i, _) in &self.visible {
                let points = self.samples(&self.snapshot.data.devices[i], false);
                let forecast_levels = self
                    .projections(i)
                    .filter_map(|projection| projection.levels_in(self.range))
                    .flat_map(|(low, high)| [Some(low), Some(high)]);
                for level in points
                    .iter()
                    .map(|point| point.p)
                    .chain(forecast_levels)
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
                let focused = self.focused.as_deref() == Some(device.identity.as_str());
                let width = snap_stroke_width(trace_width(focused), pixel_scale);
                let trace_y =
                    |level| stroke_center(battery_y(graph, scale, level), width, pixel_scale);
                let mut path = PathBuilder::stroke(width);
                let mut drawing = false;
                let mut points = Vec::<Point<Pixels>>::new();
                for pair in self.samples(device, true).windows(2) {
                    let [a, b] = [pair[0], pair[1]];
                    let connection = connection(device, a, b, self.cadence[i]);
                    if matches!(connection, Connection::Observed)
                        || (self.bridge_gaps && connection == Connection::ShortGap)
                    {
                        let start = point(x(a.t), trace_y(a.p.unwrap()));
                        let end = point(x(b.t), trace_y(b.p.unwrap()));
                        if !drawing {
                            path.move_to(start);
                            points.push(start);
                        }
                        points.push(end);
                        drawing = true;
                    } else {
                        drawing = false;
                        if points.len() >= 2 {
                            smooth_monotone_segment(&mut path, &points);
                        }
                        points.clear();
                    }
                }
                if points.len() >= 2 {
                    smooth_monotone_segment(&mut path, &points);
                }
                path.build().ok()
            })
            .collect();
        let fills = self
            .visible
            .iter()
            .map(|&(i, _)| {
                let device = &self.snapshot.data.devices[i];
                if self.focused.as_deref() != Some(device.identity.as_str()) {
                    return None;
                }
                let width = snap_stroke_width(trace_width(true), pixel_scale);
                let trace_y =
                    |level| stroke_center(battery_y(graph, scale, level), width, pixel_scale);
                let mut fill = PathBuilder::fill();
                let mut points = Vec::<Point<Pixels>>::new();
                let mut drawing = false;
                for pair in self.samples(device, true).windows(2) {
                    let [a, b] = [pair[0], pair[1]];
                    let connection = connection(device, a, b, self.cadence[i]);
                    if matches!(connection, Connection::Observed)
                        || (self.bridge_gaps && connection == Connection::ShortGap)
                    {
                        let start = point(x(a.t), trace_y(a.p.unwrap()));
                        let end = point(x(b.t), trace_y(b.p.unwrap()));
                        if !drawing {
                            points.clear();
                            points.push(start);
                        }
                        points.push(end);
                        drawing = true;
                    } else {
                        drawing = false;
                        if points.len() >= 2 {
                            fill.move_to(points[0]);
                            smooth_monotone_segment(&mut fill, &points);
                            fill.line_to(point(points.last().unwrap().x, graph.bottom()));
                            fill.line_to(point(points[0].x, graph.bottom()));
                            fill.close();
                        }
                        points.clear();
                    }
                }
                if points.len() >= 2 {
                    fill.move_to(points[0]);
                    smooth_monotone_segment(&mut fill, &points);
                    fill.line_to(point(points.last().unwrap().x, graph.bottom()));
                    fill.line_to(point(points[0].x, graph.bottom()));
                    fill.close();
                }
                fill.build().ok()
            })
            .collect();
        let mut labels: Vec<_> = self
            .visible
            .iter()
            .filter_map(|&(i, color)| {
                let device = &self.snapshot.data.devices[i];
                let (sample, level) = self
                    .samples(device, false)
                    .iter()
                    .rev()
                    .find_map(|sample| Some((sample, sample.p?)))?;
                let focused = self.focused.as_deref() == Some(device.identity.as_str());
                let width = snap_stroke_width(trace_width(focused), pixel_scale);
                Some(EndLabel {
                    anchor: point(
                        x(sample.t),
                        stroke_center(battery_y(graph, scale, level), width, pixel_scale),
                    ),
                    row: px(0.),
                    level,
                    name: device.name.clone(),
                    color,
                    focused,
                })
            })
            .collect();
        let label_top = graph.top() + px(8.);
        let label_bottom = graph.bottom() - px(8.);
        let capacity = 1 + (f32::from(label_bottom - label_top) / LABEL_HEIGHT).floor() as usize;
        labels.sort_by_key(|label| !label.focused);
        labels.truncate(capacity);
        space_labels(&mut labels, label_top, label_bottom);
        *self.geometry.0.borrow_mut() = Some(Geometry {
            snapshot: Arc::clone(&self.snapshot),
            visible: self.visible.clone(),
            focused: self.focused.clone(),
            range: self.range,
            graph,
            pixel_scale,
            scale,
            fit_levels: self.fit_levels,
            bridge_gaps: self.bridge_gaps,
            projections: self.projections.clone(),
            paths,
            fills,
            labels,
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
        let x = |at| time_x(self.range, graph, at);
        let pixel_scale = window.scale_factor();
        let geometry = self.geometry(graph, pixel_scale, x);
        let (low, high) = geometry.scale;
        let y = |level: u8| battery_y(graph, geometry.scale, level);
        let p = self.colors;
        let charging_color = super::charging_color(p);
        let focused = self.visible.iter().map(|&(i, _)| i).find(|&i| {
            self.focused.as_deref() == Some(self.snapshot.data.devices[i].identity.as_str())
        });
        let has_focus = focused.is_some();
        let recorded_end = self.snapshot.data.generated_at;
        if !self.projections.is_empty() && recorded_end < self.range.end {
            let boundary = x(recorded_end).max(graph.left());
            span(
                window,
                graph,
                boundary,
                graph.right(),
                p.muted.opacity(0.045),
            );
            if recorded_end > self.range.start {
                vertical_rule(
                    window,
                    boundary,
                    graph.top(),
                    graph.bottom(),
                    p.muted.opacity(0.21),
                );
            }
            if graph.right() - boundary > px(95.) {
                text_at(
                    "Forecast".into(),
                    point(graph.right() - px(8.), graph.top() + px(5.)),
                    1.,
                    p.muted,
                    window,
                    cx,
                );
            }
        }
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
                    p.muted.opacity(0.015),
                );
            }
        }
        if self.charging {
            for &(i, color) in &self.visible {
                for &(start, end) in &self.snapshot.charts[i].charging {
                    if start >= self.range.end || end <= self.range.start {
                        continue;
                    }
                    let left = x(start).max(graph.left());
                    let right = x(end).min(graph.right());
                    if Some(i) == focused {
                        span(window, graph, left, right, charging_color.opacity(0.055));
                        span(
                            window,
                            graph,
                            left,
                            (left + px(2.)).min(right),
                            charging_color.opacity(0.65),
                        );
                    } else {
                        let rail = Bounds::new(
                            point(graph.left(), graph.bottom() - px(4.)),
                            size(graph.size.width, px(3.)),
                        );
                        span(
                            window,
                            rail,
                            left,
                            (right.max(left + px(2.))).min(graph.right()),
                            color.opacity(0.65),
                        );
                    }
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
            let axis_level = level == low || level == high;
            horizontal_rule(
                window,
                graph.left(),
                graph.right(),
                y(level),
                p.muted.opacity(if level == low { 0.24 } else { 0.09 }),
            );
            text_at(
                format!("{level}%"),
                point(graph.left() - px(9.), y(level) - px(8.)),
                1.,
                p.muted.opacity(if axis_level { 0.95 } else { 0.90 }),
                window,
                cx,
            );
        }
        let ticks = platform::chart_ticks(
            self.range.start,
            self.range.end,
            f32::from(graph.size.width),
        );
        let guides = if self.range.end - self.range.start <= 31 * super::SECONDS_PER_DAY {
            platform::midnight_guides(self.range.start, self.range.end)
        } else {
            ticks.iter().map(|(at, _)| *at).collect()
        };
        for at in guides {
            vertical_rule(
                window,
                x(at),
                graph.top(),
                graph.bottom(),
                p.muted.opacity(0.075),
            );
        }
        vertical_rule(
            window,
            graph.left(),
            graph.top(),
            graph.bottom(),
            p.muted.opacity(0.24),
        );
        for (at, label) in ticks {
            let tick_x = x(at);
            vertical_rule(
                window,
                tick_x,
                graph.bottom(),
                graph.bottom() + px(4.),
                p.muted.opacity(0.24),
            );
            text_at(
                label,
                point(tick_x, graph.bottom() + px(6.)),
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
            .filter(|level| self.thresholds && has_focus && (low..=high).contains(level))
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
            if let Some((i, fit)) = self.fit_overlay {
                let device = &self.snapshot.data.devices[i];
                let first = device
                    .points
                    .partition_point(|sample| sample.t < fit.start_at);
                if let Some((start, end)) = device
                    .points
                    .get(first)
                    .and_then(|sample| sample.p.zip(fit.latest.p))
                {
                    span(
                        window,
                        graph,
                        x(fit.start_at),
                        x(fit.latest.t),
                        p.accent.opacity(0.13),
                    );
                    dashed_line(
                        window,
                        point(x(fit.start_at), y(start)),
                        point(x(fit.latest.t), y(end)),
                        p.accent,
                        6.,
                        10.,
                    );
                }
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
            let series = self.visible.iter().enumerate();
            let ordered = series
                .clone()
                .filter(|&(_, &(i, _))| Some(i) != focused)
                .chain(series.filter(|&(_, &(i, _))| Some(i) == focused));
            for (row, &(i, color)) in ordered {
                let device = &self.snapshot.data.devices[i];
                let focused = Some(i) == focused;
                let opacity = series_opacity(has_focus, focused);
                let ink = color.opacity(opacity);
                let width = snap_stroke_width(trace_width(focused), pixel_scale);
                let samples = self.samples(device, true);
                if focused {
                    if let Some(path) = &geometry.fills[row] {
                        window.paint_path(path.clone(), ink.opacity(0.045));
                    }
                }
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
                for sample in samples.iter().filter(|_| self.markers) {
                    if let Some(level) = sample.p {
                        let center =
                            point(x(sample.t), stroke_center(y(level), width, pixel_scale));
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
                for projection in self.projections(i).rev() {
                    let start = point(x(projection.start_at), y(projection.level));
                    let end = point(x(projection.end_at), y(projection.target));
                    let color = if projection.kind == ForecastKind::Charging {
                        charging_color.opacity(opacity)
                    } else {
                        ink
                    };
                    let (dash, step) = projection.kind.dashes();
                    dashed_line(window, start, end, color.opacity(0.9), dash, step);
                    if graph.contains(&start) && projection.kind == ForecastKind::LiveDischarge {
                        dot(window, start, 2.4, color);
                    }
                }
            }
        });
        for &(i, color) in &self.visible {
            for projection in self.projections(i) {
                let end = point(x(projection.end_at), y(projection.target));
                if graph.contains(&end) {
                    let ink = if projection.kind == ForecastKind::Charging {
                        super::charging_color(p)
                    } else {
                        color
                    };
                    let ink = ink.opacity(series_opacity(has_focus, Some(i) == focused));
                    dot(window, end, 3.6, ink);
                    dot(window, end, 1.8, p.canvas);
                }
            }
        }
        for label in &geometry.labels {
            let ink = label
                .color
                .opacity(series_opacity(has_focus, label.focused));
            let radius = if label.focused { 4.5 } else { 3.5 };
            let halo = radius + 1.5;
            // Inset the marker's footprint only. Its data coordinate and the trace stay aligned.
            let inset = px(halo)
                .min(graph.size.width / 2.)
                .min(graph.size.height / 2.);
            let center = point(
                label
                    .anchor
                    .x
                    .clamp(graph.left() + inset, graph.right() - inset),
                label
                    .anchor
                    .y
                    .clamp(graph.top() + inset, graph.bottom() - inset),
            );
            if graph.right() - label.anchor.x <= px(24.) {
                let one_pixel = px(1. / pixel_scale);
                let center_y = stroke_center(center.y, one_pixel, pixel_scale);
                let elbow_x = graph.right() + px(4.);
                let mut leader = PathBuilder::stroke(one_pixel);
                leader.move_to(point(center.x, center_y));
                leader.line_to(point(elbow_x, center_y));
                let row_y = stroke_center(label.row, one_pixel, pixel_scale);
                leader.line_to(point(graph.right() + px(10.), row_y));
                if let Ok(path) = leader.build() {
                    window.paint_path(path, ink.opacity(0.70));
                }
            }
            dot(window, center, halo, p.surface);
            dot(window, center, radius, label.color);
            let origin = point(
                snap_edge(graph.right() + px(14.), pixel_scale),
                snap_edge(label.row - px(8.), pixel_scale),
            );
            let value = format!("{}% · ", label.level);
            let text = format!("{value}{}", label.name);
            let mut value_run = plot_text_run(&value, ink);
            value_run.font.weight = FontWeight::SEMIBOLD;
            let name_run = plot_text_run(&label.name, if label.focused { p.text } else { p.muted });
            let mut runs = vec![value_run, name_run];
            let font_size = typography::CHART_LABEL;
            let text = window
                .text_system()
                .line_wrapper(runs[1].font.clone(), font_size)
                .truncate_line(text.into(), px(RIGHT_INSET - 16.), "…", &mut runs);
            let shaped = window
                .text_system()
                .shape_line(text, font_size, &runs, None);
            let _ = shaped.paint(origin, px(16.), window, cx);
        }
        let activity_y = graph.bottom() + px(38.);
        let offline_color = rgb(if p.dark { 0x536579 } else { 0x8a98a7 }).into();
        let online_color = rgb(if p.dark { 0xb5c4d2 } else { 0x526576 }).into();
        if !self.visible.is_empty() {
            horizontal_rule(
                window,
                area.left(),
                area.right(),
                activity_y - px(9.),
                p.border,
            );

            text_at(
                "Device activity".into(),
                point(area.left(), activity_y),
                0.,
                p.text,
                window,
                cx,
            );
            let mut left = area.right() - px(292.);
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
            for session in &device.sessions {
                let fill = if session.online {
                    p.surface
                        .blend(online_color.opacity(0.72))
                        .blend(color.opacity(0.18))
                } else {
                    offline_color
                };
                span(window, track, x(session.start), x(session.end), fill);
            }
            if self.charging {
                for &(start, end) in &self.snapshot.charts[i].charging {
                    span(window, track, x(start), x(end), charging_color);
                }
            }
        }
    }

    fn paint_hover(
        &self,
        area: Bounds<Pixels>,
        graph: Bounds<Pixels>,
        at: Option<i64>,
        collapsed: bool,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        let Some(at) = at.filter(|at| (self.range.start..=self.range.end).contains(at)) else {
            return;
        };
        let x = |at| time_x(self.range, graph, at);
        let geometry = self.geometry(graph, window.scale_factor(), x);
        let y = |level| battery_y(graph, geometry.scale, level);
        let p = self.colors;
        let activity_y = graph.bottom() + px(38.);
        for (row, &(i, _)) in self.visible.iter().enumerate() {
            let device = &self.snapshot.data.devices[i];
            let session = device
                .sessions
                .get(device.sessions.partition_point(|session| session.end <= at))
                .filter(|session| session.start <= at)
                .map(|session| (session.start, session.end));
            let charging = &self.snapshot.charts[i].charging;
            let active_span = if self.charging {
                charging
                    .get(charging.partition_point(|&(_, end)| end <= at))
                    .copied()
                    .filter(|&(start, _)| start <= at)
                    .or(session)
            } else {
                session
            };
            let track = Bounds::new(
                point(graph.left(), activity_y + px(24. + row as f32 * 21.)),
                size(graph.size.width, px(15.)),
            );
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
        {
            let cursor_x = x(at) - px(0.5 / window.scale_factor());
            let bottom = if self.visible.is_empty() {
                graph.bottom()
            } else {
                activity_y + px(22. + self.visible.len() as f32 * 21.)
            };
            vertical_rule(window, cursor_x, graph.top(), bottom, p.text.opacity(0.42));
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
                    let mut forecasts = self.projections(i).filter_map(|projection| {
                        if at <= device.last_at {
                            return None;
                        }
                        let level = projection.level_at(at)?;
                        let name = match projection.kind {
                            ForecastKind::LiveDischarge => "Live",
                            ForecastKind::RecentDischarge => "Recent",
                            ForecastKind::Charging => "Charging",
                            ForecastKind::SinceCharge => "Since charge",
                            ForecastKind::LastCycle => "If unplugged",
                        };
                        Some(format!("{name} ≈{level:.0}%"))
                    });
                    let (sample, value) = if let Some(first) = forecasts.next() {
                        (
                            None,
                            forecasts.fold(first, |value, next| format!("{value} · {next}")),
                        )
                    } else if at > self.snapshot.data.generated_at {
                        (None, "No forecast".into())
                    } else {
                        inspection(device, at, self.cadence[i])
                    };
                    if let Some(sample) = sample.filter(|sample| {
                        !collapsed
                            && (!sample.c
                                || self.focused.as_deref() == Some(device.identity.as_str()))
                            && (self.range.start..=self.range.end).contains(&sample.t)
                    }) {
                        let center = point(x(sample.t), y(sample.p.unwrap()));
                        dot(window, center, 4., p.canvas);
                        dot(window, center, 2.9, color);
                    }
                    (&device.name, color, value)
                })
                .collect();
            if collapsed || readings.is_empty() {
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
    px(if focused { 2.25 } else { 1.25 })
}

fn series_opacity(has_focus: bool, focused: bool) -> f32 {
    if focused {
        1.
    } else if has_focus {
        0.78
    } else {
        0.85
    }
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
    if a.c != b.c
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

fn stroke_center(y: Pixels, width: Pixels, scale: f32) -> Pixels {
    let half_width = width / 2.;
    snap_edge(y - half_width, scale) + half_width
}

fn horizontal_rule(window: &mut Window, start: Pixels, end: Pixels, y: Pixels, color: Hsla) {
    let scale = window.scale_factor();
    let start = snap_edge(start, scale);
    let end = snap_edge(end, scale);
    window.paint_quad(fill(
        Bounds::new(
            point(start, snap_edge(y, scale)),
            size(end - start, px(1. / scale)),
        ),
        color,
    ));
}

fn vertical_rule(window: &mut Window, x: Pixels, start: Pixels, end: Pixels, color: Hsla) {
    let scale = window.scale_factor();
    let start = snap_edge(start, scale);
    let end = snap_edge(end, scale);
    window.paint_quad(fill(
        Bounds::new(
            point(snap_edge(x, scale), start),
            size(px(1. / scale), end - start),
        ),
        color,
    ));
}

fn dashed_horizontal(window: &mut Window, start: Pixels, end: Pixels, y: Pixels, color: Hsla) {
    let y = y - px(0.5 / window.scale_factor());
    let mut x = start;
    while x < end {
        horizontal_rule(window, x, (x + px(3.)).min(end), y, color);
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

fn smooth_monotone_segment(path: &mut PathBuilder, points: &[Point<Pixels>]) {
    if points.len() < 2 {
        return;
    }
    let segments: Vec<_> = points
        .windows(2)
        .map(|pair| {
            let dx = f32::from(pair[1].x - pair[0].x);
            let slope = if dx > 0. {
                f32::from(pair[1].y - pair[0].y) / dx
            } else {
                0.
            };
            (dx, slope)
        })
        .collect();
    let mut tangents = vec![0.; points.len()];
    tangents[0] = segments[0].1;
    for (index, pair) in segments.windows(2).enumerate() {
        let [(left_width, left_slope), (right_width, right_slope)] = [pair[0], pair[1]];
        if left_slope != 0. && right_slope != 0. && left_slope.signum() == right_slope.signum() {
            // Fritsch–Butland's weighted harmonic mean accounts for unequal sample spacing.
            let left_weight = 2. * right_width + left_width;
            let right_weight = right_width + 2. * left_width;
            tangents[index + 1] = (left_weight + right_weight)
                / (left_weight / left_slope + right_weight / right_slope);
        }
    }
    tangents[points.len() - 1] = segments[segments.len() - 1].1;

    for (index, &(width, _)) in segments.iter().enumerate() {
        let a = points[index];
        let b = points[index + 1];
        let dx = width / 3.;
        path.cubic_bezier_to(
            b,
            point(
                px(f32::from(a.x) + dx),
                px(f32::from(a.y) + tangents[index] * dx),
            ),
            point(
                px(f32::from(b.x) - dx),
                px(f32::from(b.y) - tangents[index + 1] * dx),
            ),
        );
    }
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
    let bounds = window.content_mask().bounds;
    let mut from = 0.0_f32;
    let mut to = 1.0_f32;
    for (origin, step, low, high) in [
        (start.x, delta.x, bounds.left(), bounds.right()),
        (start.y, delta.y, bounds.top(), bounds.bottom()),
    ] {
        if step == px(0.) {
            if origin < low || origin > high {
                return;
            }
        } else {
            let a = f32::from(low - origin) / f32::from(step);
            let b = f32::from(high - origin) / f32::from(step);
            from = from.max(a.min(b));
            to = to.min(a.max(b));
        }
    }
    if from >= to {
        return;
    }
    let start = start + delta * from;
    let delta = delta * (to - from);
    let length = f32::from(delta.x).hypot(f32::from(delta.y));
    let mut path = PathBuilder::stroke(snap_stroke_width(px(1.2), window.scale_factor()));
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
    let scale = window.scale_factor();
    let runs = [plot_text_run(&text, color)];
    let shaped = window
        .text_system()
        .shape_line(text.into(), typography::CHART_LABEL, &runs, None);
    let _ = shaped.paint(
        point(
            snap_edge(origin.x - shaped.width * alignment, scale),
            snap_edge(origin.y, scale),
        ),
        px(16.),
        window,
        cx,
    );
}

fn plot_text_run(text: &str, color: Hsla) -> TextRun {
    TextRun {
        len: text.len(),
        font: typography::tabular_font(FontWeight::NORMAL),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dashboard::model::DashboardSession;

    #[test]
    fn clustered_endpoint_labels_stay_inside_the_plot() {
        for (anchors, expected) in [
            ([1., 3., 4.], [8., 25., 42.]),
            ([96., 98., 99.], [58., 75., 92.]),
        ] {
            let mut labels = anchors.map(|y| EndLabel {
                anchor: point(px(0.), px(y)),
                row: px(0.),
                level: 0,
                name: String::new(),
                color: rgb(0).into(),
                focused: false,
            });
            space_labels(&mut labels, px(8.), px(92.));
            assert_eq!(labels.map(|label| label.row), expected.map(px));
        }
    }

    #[test]
    fn trace_edges_align_at_fractional_scaling() {
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            let normal = snap_stroke_width(trace_width(false), scale);
            let focused = snap_stroke_width(trace_width(true), scale);
            assert!(focused > normal);
            for width in [normal, focused] {
                let y = px(17.3);
                let center = stroke_center(y, width, scale);
                assert!(f32::from(center - y).abs() * scale <= 0.5001);
                for edge in [center - width / 2., center + width / 2.] {
                    let physical = f32::from(edge) * scale;
                    assert!((physical - physical.round()).abs() < 0.0001);
                }
            }
        }
    }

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
    fn charging_readings_connect_within_an_online_run() {
        let device = device();
        let charging = |t, level| DashboardPoint {
            c: true,
            ..sample(t, Some(level))
        };
        let a = charging(60, 30);
        let b = charging(120, 35);
        assert!(connection(&device, a, b, Some(60)) == Connection::Observed);
        assert!(connection(&device, b, sample(180, Some(36)), Some(60)) == Connection::None);
        assert!(connection(&device, b, charging(300, 50), Some(60)) == Connection::ShortGap);
        assert!(
            connection(&device, charging(840, 68), charging(900, 70), Some(60)) == Connection::None
        );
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
