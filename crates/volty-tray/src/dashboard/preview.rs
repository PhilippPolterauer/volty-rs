//! Disposable fixtures for iterating on the native renderers.

pub(super) mod frames;

use std::{
    error::Error,
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use eframe::egui::{FontId, Frame, RichText, Ui};

use crate::{
    config::AppTheme,
    history::{unix_now, HistoryStore},
    state::DeviceState,
};

use super::{
    live::{LiveDevice, LiveLevel, LiveReading},
    management::DashboardBackend,
    window,
};

const USAGE: &str =
    "Usage: volty ui-preview [history|manage|cleanup|settings|invalid-settings|about|typography]
                       [--theme dark|light|system] [--size WIDTHxHEIGHT] [--empty] [--renderer egui|gpui]
                       [--frame-directory PATH [--frames COUNT] [--frame-motion idle|chart-hover|chart-hold]]";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    History,
    Manage,
    Cleanup,
    Settings,
    InvalidSettings,
    About,
    Typography,
}

struct Options {
    view: View,
    theme: AppTheme,
    size: Option<[u32; 2]>,
    empty: bool,
    frame_directory: Option<PathBuf>,
    frame_count: usize,
    frame_motion: frames::Motion,
    gpui: bool,
}

impl Options {
    fn parse(args: &[String]) -> io::Result<Self> {
        let mut args = args.iter().map(String::as_str).peekable();
        let view = if args.peek().is_some_and(|arg| !arg.starts_with("--")) {
            match args.next().unwrap() {
                "history" => View::History,
                "manage" => View::Manage,
                "cleanup" => View::Cleanup,
                "settings" => View::Settings,
                "invalid-settings" => View::InvalidSettings,
                "about" => View::About,
                "typography" => View::Typography,
                value => return Err(invalid(format!("Unknown preview view {value:?}"))),
            }
        } else if cfg!(feature = "dashboard") {
            View::History
        } else {
            View::Settings
        };
        let mut options = Self {
            view,
            theme: AppTheme::Dark,
            size: None,
            empty: false,
            frame_directory: None,
            frame_count: 10,
            frame_motion: frames::Motion::Idle,
            gpui: false,
        };
        let mut frame_options = false;
        while let Some(arg) = args.next() {
            match arg {
                "--empty" => options.empty = true,
                "--theme" => {
                    options.theme = args
                        .next()
                        .and_then(AppTheme::parse)
                        .ok_or_else(|| invalid("Theme must be dark, light, or system"))?
                }
                "--size" => options.size = Some(parse_size(args.next().unwrap_or_default())?),
                "--renderer" => {
                    options.gpui = match args.next() {
                        Some("egui") => false,
                        Some("gpui") => true,
                        _ => return Err(invalid("Renderer must be egui or gpui")),
                    };
                }
                "--frame-directory" => {
                    options.frame_directory = Some(PathBuf::from(
                        args.next()
                            .filter(|path| !path.is_empty() && !path.starts_with("--"))
                            .ok_or_else(|| invalid("Expected a frame directory path"))?,
                    ));
                }
                "--frames" => {
                    frame_options = true;
                    options.frame_count = args
                        .next()
                        .and_then(|count| count.parse().ok())
                        .filter(|count| (2..=60).contains(count))
                        .ok_or_else(|| invalid("Frame count must be between 2 and 60"))?;
                }
                "--frame-motion" => {
                    frame_options = true;
                    options.frame_motion = match args.next() {
                        Some("idle") => frames::Motion::Idle,
                        Some("chart-hover") => frames::Motion::ChartHover,
                        Some("chart-hold") => frames::Motion::ChartHold,
                        _ => {
                            return Err(invalid(
                                "Frame motion must be idle, chart-hover, or chart-hold",
                            ))
                        }
                    };
                }
                value => return Err(invalid(format!("Unknown preview option {value:?}"))),
            }
        }
        if options.empty && options.view == View::Cleanup {
            return Err(invalid("The cleanup preview requires sample history"));
        }
        if frame_options && options.frame_directory.is_none() {
            return Err(invalid("Frame options require --frame-directory"));
        }
        if options.frame_motion != frames::Motion::Idle
            && (options.empty || options.view != View::History)
        {
            return Err(invalid(
                "Chart hover requires the History preview with sample data",
            ));
        }
        if options.gpui && !cfg!(feature = "gpui-dashboard") {
            return Err(invalid("Build with the gpui-dashboard feature"));
        }
        if options.gpui && options.frame_directory.is_some() {
            return Err(invalid("Framebuffer sequences require the egui preview"));
        }
        Ok(options)
    }
}

fn parse_size(value: &str) -> io::Result<[u32; 2]> {
    let size = value.split_once('x').and_then(|(width, height)| {
        let width = width.parse().ok()?;
        let height = height.parse().ok()?;
        ((660..=3840).contains(&width) && (460..=2160).contains(&height)).then_some([width, height])
    });
    size.ok_or_else(|| invalid("Size must be WIDTHxHEIGHT within 660x460 to 3840x2160"))
}

fn invalid(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, format!("{message}\n{USAGE}"))
}

pub(crate) fn run(args: &[String]) -> Result<(), Box<dyn Error>> {
    if args
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        println!("{USAGE}");
        return Ok(());
    }
    let options = Options::parse(args)?;
    if let Some(directory) = &options.frame_directory {
        fs::create_dir(directory)?;
    }
    let profile = Profile::create()?;
    let live = seed(
        &profile.0,
        options.theme,
        options.empty || options.view == View::Typography,
    )?;
    let backend = DashboardBackend::preview(profile.0.clone());
    #[cfg(feature = "gpui-dashboard")]
    if options.gpui {
        return super::gpui_window::open(
            backend,
            super::DEFAULT_DAYS,
            options.view.page(),
            options.size,
            Some(super::gpui_window::Preview {
                theme: options.theme,
                live,
                cleanup: options.view == View::Cleanup,
                invalid_settings: options.view == View::InvalidSettings,
                typography: options.view == View::Typography,
            }),
        );
    }
    let capture = options
        .frame_directory
        .as_ref()
        .map(|_| frames::Capture::new(options.frame_count, options.frame_motion));
    window::open_dashboard_window(
        backend,
        super::DEFAULT_DAYS,
        window::WindowOptions {
            size: options
                .size
                .or((options.view == View::Typography).then_some([700, 460])),
            page: options.view.page(),
            preview: Some(window::PreviewOptions {
                theme: options.theme,
                live,
                cleanup: options.view == View::Cleanup,
                invalid_settings: options.view == View::InvalidSettings,
                capture: capture.clone(),
                typography: options.view == View::Typography,
            }),
        },
    )?;
    if let Some((capture, directory)) = capture.zip(options.frame_directory) {
        capture.save(&directory)?;
    }
    Ok(())
}

pub(super) fn typography(ui: &mut Ui) {
    use super::design::{heading, medium};

    Frame::new()
        .fill(ui.visuals().window_fill)
        .inner_margin(24)
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.label(heading("Small text", 22.0));
            ui.add_space(8.0);
            ui.columns(2, |columns| {
                for (column, size) in columns.iter_mut().zip([12.0, 13.0]) {
                    column.label(heading(format!("{size:.0} pt"), 16.0));
                    for (weight, font) in [
                        ("Regular", FontId::proportional(size)),
                        ("Medium", medium(size)),
                    ] {
                        column.add_space(8.0);
                        column.label(heading(weight, 14.0));
                        for sample in [
                            "100%     75%     50%     25%     0%",
                            "23 Nov     24 Nov     25 Nov",
                            "Studio headset · 65% · Online",
                            "At cursor · 2026-11-25 14:36:06",
                        ] {
                            column.label(RichText::new(sample).font(font.clone()).weak());
                        }
                    }
                }
            });
        });
}

impl View {
    fn page(self) -> window::Page {
        match self {
            Self::History => window::Page::History,
            Self::Manage | Self::Cleanup => window::Page::Manage,
            Self::Settings | Self::InvalidSettings => window::Page::Settings,
            Self::About | Self::Typography => window::Page::About,
        }
    }
}

struct Profile(PathBuf);

impl Profile {
    fn create() -> io::Result<Self> {
        let root = fs::canonicalize(std::env::temp_dir())?;
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?;
        let directory = root.join(format!(
            "volty-ui-preview-{}-{}",
            std::process::id(),
            timestamp.as_nanos()
        ));
        fs::create_dir(&directory)?;
        Ok(Self(directory))
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        // This directory was created exclusively by this process under the resolved temp root.
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!(
                "Could not remove preview profile {}: {error}",
                self.0.display()
            );
        }
    }
}

fn seed(directory: &Path, theme: AppTheme, empty: bool) -> Result<Vec<LiveDevice>, Box<dyn Error>> {
    fs::write(
        directory.join("config.toml"),
        format!("app_theme = \"{}\"\n", theme.as_str()),
    )?;
    if empty {
        return Ok(Vec::new());
    }

    let now = unix_now()? / 300 * 300;
    let history_path = directory.join("battery-history.sqlite3");
    drop(HistoryStore::open(&history_path)?);
    let mut history = rusqlite::Connection::open(&history_path)?;
    let transaction = history.transaction()?;
    let mut state = DeviceState::open(&directory.join("device-state.sqlite3"))?;
    let devices = [
        ("hid:fixture-mouse", "G502 X PLUS"),
        ("bluetooth:fixture-headset", "Studio headset"),
        ("xinput:fixture-controller", "Game controller"),
    ];
    {
        let mut insert = transaction.prepare(
            "INSERT INTO samples (identity, name, recorded_at, percent, charging, voltage_mv)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        const STEPS: i64 = 16 * 24 * 6;
        for (index, (identity, name)) in devices.into_iter().enumerate() {
            for step in 0..=STEPS {
                let minutes_ago = (STEPS - step) * 10;
                let hours_ago = minutes_ago / 60;
                let cycle = (step + 19 + index as i64 * 26) % 288;
                let (charging, level) = if hours_ago < 168 {
                    match index {
                        0 => {
                            if matches!(hours_ago, 7..=15 | 30..=45 | 55..=69 | 80..=101 | 112..=130 | 141..=147)
                            {
                                continue;
                            }
                            match minutes_ago {
                                9_661.. => (false, 16 + (minutes_ago - 9_661) / 100),
                                9_541..=9_660 => (true, 16 + (9_660 - minutes_ago) * 84 / 120),
                                _ => (false, 52 + minutes_ago * 48 / 9_540),
                            }
                        }
                        1 => {
                            if matches!(hours_ago, 8..=18 | 31..=49 | 57..=68 | 78..=99 | 111..=123 | 134..=145 | 153..=157)
                            {
                                continue;
                            }
                            if minutes_ago <= 120 {
                                (true, 68 - minutes_ago * 48 / 120)
                            } else {
                                (false, 19 + minutes_ago * 75 / 10_080)
                            }
                        }
                        _ => {
                            if !matches!(hours_ago, 0..=12 | 36..=48 | 98..=103 | 144..=156) {
                                continue;
                            }
                            (false, 37)
                        }
                    }
                } else if cycle < 24 {
                    (true, 36 + cycle * 2)
                } else {
                    (false, 84 - (cycle - 24) * 48 / 264)
                };
                let percent = Some(level);
                insert.execute(rusqlite::params![
                    identity,
                    name,
                    now - minutes_ago * 60,
                    percent,
                    charging,
                    (index == 0).then_some(3780),
                ])?;
            }
        }
    }
    transaction.commit()?;
    state.set_pinned_device(devices[0].0)?;
    state.set_history_recording_enabled(devices[2].0, false)?;
    let reports = directory.join("reports");
    fs::create_dir(&reports)?;
    fs::write(
        reports.join("volty-diagnose-preview.txt"),
        "Volty UI preview diagnostic fixture.\n",
    )?;

    let mut live = vec![
        LiveDevice {
            identity: devices[0].0.to_owned(),
            name: devices[0].1.to_owned(),
            reading: Some(LiveReading {
                level: LiveLevel::Exact(52),
                charging: false,
                remaining_seconds: None,
            }),
        },
        LiveDevice {
            identity: devices[1].0.to_owned(),
            name: devices[1].1.to_owned(),
            reading: Some(LiveReading {
                level: LiveLevel::Exact(68),
                charging: true,
                remaining_seconds: None,
            }),
        },
        LiveDevice {
            identity: devices[2].0.to_owned(),
            name: devices[2].1.to_owned(),
            reading: Some(LiveReading {
                level: LiveLevel::Exact(37),
                charging: false,
                remaining_seconds: None,
            }),
        },
    ];
    live.sort_by(|left, right| left.identity.cmp(&right.identity));
    Ok(live)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DashboardSettingsUpdate;

    #[test]
    fn preview_requires_history_for_cleanup_and_checks_dimensions() {
        assert!(Options::parse(&["cleanup".into(), "--empty".into()]).is_err());
        assert_eq!(parse_size("700x520").unwrap(), [700, 520]);
        assert!(parse_size("200x520").is_err());
    }

    #[test]
    fn fixture_runs_real_cleanup_and_saves_to_the_disposable_profile() {
        use super::super::management::CleanupKind;

        let profile = Profile::create().unwrap();
        let live = seed(&profile.0, AppTheme::Light, false).unwrap();
        assert!(matches!(
            live[0].reading.unwrap().level,
            LiveLevel::Exact(68)
        ));
        let backend = DashboardBackend::preview(profile.0.clone());
        let cleanup = backend
            .preview_cleanup(CleanupKind::OlderThan, Some(7), None)
            .unwrap();
        assert!(cleanup.samples > 0);
        assert!(backend.execute_cleanup(cleanup).unwrap().deleted);
        let settings = backend.get_settings_data().unwrap().settings.unwrap();
        assert_eq!(settings.app_theme, "light");
        backend
            .update_settings(&DashboardSettingsUpdate {
                app_theme: "dark".to_owned(),
                battery_color_red_max_percent: settings.battery_color_red_max_percent,
                battery_color_yellow_max_percent: settings.battery_color_yellow_max_percent,
                battery_color_red: settings.battery_color_red,
                battery_color_yellow: settings.battery_color_yellow,
                battery_color_green: settings.battery_color_green,
                low_battery_thresholds: settings.low_battery_thresholds,
                low_battery_cooldown_minutes: settings.low_battery_cooldown_minutes,
                notifications_enabled: settings.notifications_enabled,
                tray_icon_style: settings.tray_icon_style,
                tray_icon_theme: settings.tray_icon_theme,
                show_percentage_in_battery_icon: settings.show_percentage_in_battery_icon,
                pinned_device: settings.pinned_device,
                start_on_boot: Some(true),
            })
            .unwrap();
        let settings = backend.get_settings_data().unwrap().settings.unwrap();
        assert_eq!(settings.start_on_boot, Some(true));
        assert_eq!(settings.app_theme, "dark");
        let artifact = backend.list_artifacts().unwrap().pop().unwrap();
        assert!(backend.delete_artifact(&artifact.id).unwrap().deleted);
    }
}
