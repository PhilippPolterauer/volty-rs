use std::{
    error::Error,
    fs, io,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use eframe::egui::{self, ColorImage, Context, Id, Pos2, Rect, Ui};
use image::{Rgba, RgbaImage};
use serde::Serialize;

const MAX_CAPTURE_BYTES: usize = 256 * 1024 * 1024;
const WARMUP_FRAMES: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::dashboard) enum Motion {
    Idle,
    ChartHover,
    ChartHold,
}

impl Motion {
    fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::ChartHover => "chart-hover",
            Self::ChartHold => "chart-hold",
        }
    }
}

#[derive(Clone)]
pub(in crate::dashboard) struct Capture {
    count: usize,
    motion: Motion,
    started: Instant,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    warmup: usize,
    last_frame: Option<u64>,
    requested: usize,
    cursor: Option<Pos2>,
    first_frame: Option<Instant>,
    bytes: usize,
    frames: Vec<Frame>,
    error: Option<&'static str>,
}

struct Frame {
    image: Arc<ColorImage>,
    ui_frame: u64,
    cursor: Option<Pos2>,
    elapsed_ms: f64,
}

impl Capture {
    pub(super) fn new(count: usize, motion: Motion) -> Self {
        Self {
            count,
            motion,
            started: Instant::now(),
            state: Arc::default(),
        }
    }

    pub(in crate::dashboard) fn advance(
        &self,
        ctx: &Context,
        input: &mut egui::RawInput,
        ready: bool,
    ) {
        let mut state = self.state.lock().unwrap();
        if state.frames.len() == self.count || state.error.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.started.elapsed() > Duration::from_secs(15) {
            state.error = Some("Timed out waiting for the preview to render the requested frames");
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        let plot = if self.motion != Motion::Idle {
            ctx.data_mut(|data| *data.get_temp_mut_or_default::<Option<Rect>>(chart_id()))
        } else {
            None
        };
        ctx.request_repaint();

        // Keep the injected interaction independent of the physical pointer.
        input.events.clear();
        state.cursor = plot
            .filter(|_| ready && state.warmup >= WARMUP_FRAMES)
            .map(|plot| {
                let fraction = if self.motion == Motion::ChartHold {
                    0.5
                } else {
                    state.frames.len() as f32 / (self.count - 1) as f32
                };
                egui::pos2(
                    egui::lerp(plot.x_range().shrink(plot.width() * 0.15), fraction),
                    plot.center().y,
                )
            });
        input.events.push(
            state
                .cursor
                .map_or(egui::Event::PointerGone, egui::Event::PointerMoved),
        );
    }

    pub(in crate::dashboard) fn rendered(&self, ctx: &Context, ready: bool) {
        let mut state = self.state.lock().unwrap();
        let frame = ctx.cumulative_frame_nr();
        if !ready || state.last_frame == Some(frame) || state.error.is_some() {
            return;
        }
        state.last_frame = Some(frame);
        if state.warmup < WARMUP_FRAMES {
            state.warmup += 1;
            return;
        }
        if state.requested == self.count || (self.motion != Motion::Idle && state.cursor.is_none())
        {
            return;
        }
        // Glow handles viewport screenshot commands after painting, then reads back
        // the next frame. Queue one command per UI frame and label the image at readback.
        state.requested += 1;
        let shared = Arc::clone(&self.state);
        ctx.request_screenshot(move |image| {
            let mut state = shared.lock().unwrap();
            let bytes = image.as_raw().len();
            if state.bytes + bytes > MAX_CAPTURE_BYTES {
                state.error =
                    Some("Frame capture exceeded 256 MiB. Use fewer frames or a smaller window");
                return;
            }
            state.bytes += bytes;
            let now = Instant::now();
            let elapsed_ms = (now - *state.first_frame.get_or_insert(now)).as_secs_f64() * 1000.0;
            let ui_frame = state.last_frame.unwrap_or(frame);
            let cursor = state.cursor;
            state.frames.push(Frame {
                image,
                ui_frame,
                cursor,
                elapsed_ms,
            });
        });
    }

    pub(super) fn save(self, directory: &Path) -> Result<(), Box<dyn Error>> {
        let mut state = self.state.lock().unwrap();
        if let Some(error) = state.error {
            return Err(io::Error::other(error).into());
        }
        if state.frames.len() != self.count {
            return Err(io::Error::other(format!(
                "Preview closed after capturing {} of {} frames",
                state.frames.len(),
                self.count
            ))
            .into());
        }
        let frames = std::mem::take(&mut state.frames);
        drop(state);
        if frames
            .windows(2)
            .any(|pair| pair[1].ui_frame != pair[0].ui_frame + 1)
        {
            return Err(io::Error::other(
                "Renderer skipped a frame during capture. Keep the preview visible",
            )
            .into());
        }
        let mut report = Vec::with_capacity(frames.len());
        for (index, frame) in frames.iter().enumerate() {
            let number = index + 1;
            let [width, height] = frame.image.size.map(|value| value as u32);
            image::save_buffer(
                directory.join(format!("frame-{number:03}.png")),
                frame.image.as_raw(),
                width,
                height,
                image::ColorType::Rgba8,
            )?;
            let mut delta = None;
            if let Some(previous) = index.checked_sub(1).map(|index| &frames[index]) {
                let (diff, stats) = difference(&previous.image, &frame.image)?;
                diff.save(directory.join(format!("diff-{number:03}.png")))?;
                delta = Some(stats);
            }
            report.push(FrameSummary {
                ui_frame: frame.ui_frame,
                elapsed_ms: frame.elapsed_ms,
                cursor: frame.cursor.map(|pos| [pos.x, pos.y]),
                size: [width, height],
                delta,
            });
        }
        let html = include_str!("frames.html")
            .replace("__FRAME_MOTION__", self.motion.name())
            .replace("__FRAME_DATA__", &serde_json::to_string(&report)?);
        fs::write(directory.join("index.html"), html)?;
        Ok(())
    }
}

fn chart_id() -> Id {
    Id::unique("preview frame capture chart")
}

pub(in crate::dashboard) fn register_chart(ui: &Ui, plot: Rect) {
    let visible = plot.intersect(ui.clip_rect());
    if visible.width() >= 2.0 && visible.height() >= 2.0 {
        ui.ctx().data_mut(|data| {
            if data.get_temp::<Option<Rect>>(chart_id()).is_some() {
                data.insert_temp(chart_id(), Some(visible));
            }
        });
    }
}

#[derive(Serialize)]
struct FrameSummary {
    ui_frame: u64,
    elapsed_ms: f64,
    cursor: Option<[f32; 2]>,
    size: [u32; 2],
    delta: Option<Delta>,
}

#[derive(Default, Serialize, PartialEq, Eq, Debug)]
struct Delta {
    pixels: usize,
    bounds: Option<[u32; 4]>,
}

fn difference(previous: &ColorImage, current: &ColorImage) -> io::Result<(RgbaImage, Delta)> {
    if previous.size != current.size {
        return Err(io::Error::other(
            "Preview resized during capture. Keep the window size fixed",
        ));
    }
    let [width, height] = current.size.map(|value| value as u32);
    let mut diff = RgbaImage::new(width, height);
    let mut delta = Delta::default();
    for ((x, y, pixel), (before, after)) in diff
        .enumerate_pixels_mut()
        .zip(previous.pixels.iter().zip(&current.pixels))
    {
        if before != after {
            *pixel = Rgba([255, 65, 164, 255]);
            delta.pixels += 1;
            let [left, top, right, bottom] = delta.bounds.get_or_insert([x, y, x, y]);
            *left = (*left).min(x);
            *top = (*top).min(y);
            *right = (*right).max(x);
            *bottom = (*bottom).max(y);
        } else {
            // Keep enough of the original frame visible to identify the changed region.
            *pixel = Rgba([after.r() / 3, after.g() / 3, after.b() / 3, 255]);
        }
    }
    Ok((diff, delta))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differences_count_only_changed_pixels_and_report_inclusive_bounds() {
        let before = ColorImage::filled([4, 3], egui::Color32::WHITE);
        let mut after = before.clone();
        after[(1, 0)] = egui::Color32::BLACK;
        after[(3, 2)] = egui::Color32::BLACK;
        let (image, delta) = difference(&before, &after).unwrap();
        assert_eq!(
            delta,
            Delta {
                pixels: 2,
                bounds: Some([1, 0, 3, 2])
            }
        );
        assert_eq!(image[(1, 0)], Rgba([255, 65, 164, 255]));
        assert_eq!(image[(0, 0)], Rgba([85, 85, 85, 255]));
        assert_eq!(difference(&before, &before).unwrap().1, Delta::default());
    }
}
