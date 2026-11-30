//! CLI orchestration for the native dashboard and standalone HTML export.

mod design;
#[cfg(feature = "gpui-dashboard")]
mod gpui_window;
pub(crate) mod live;
mod management;
mod model;
#[cfg(feature = "ui-preview")]
mod preview;
mod render;
mod window;

#[cfg(feature = "ui-preview")]
pub(crate) use preview::run as run_preview;
pub(crate) use window::{notify_appearance, notify_dashboard, Page, WINDOW_TITLE};

use std::{
    error::Error,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use crate::history::{unix_now, HistoryStore};
use management::DashboardBackend;
use render::render_dashboard;

const DEFAULT_DAYS: u32 = 7;
const SECONDS_PER_DAY: i64 = 86_400;
const EMPTY_MESSAGE: &str = "No battery history recorded yet.";

#[cfg(windows)]
const DASHBOARD_USAGE: &str =
    "Usage: volty dashboard [--window | --settings | --about] [--egui] [--days N] [--database PATH] [--output PATH] [--no-open]

Generates a self-contained local battery-history dashboard. Nothing is uploaded.

Options:
  --window         Show the native battery dashboard
  --settings       Open native Windows settings
  --about          Open About Volty
  --egui           Use the egui reference renderer for a native window
  --days N          Number of days to include (default 7)
  --database PATH   Read a specific SQLite database instead of the default
  --output PATH     Write the HTML file to PATH (default %TEMP%\\volty-dashboard.html)
  --no-open         Write the HTML file without opening it in the default browser";

#[derive(Clone, Debug, PartialEq, Eq)]
struct DashboardOptions {
    days: u32,
    database: Option<PathBuf>,
    output: Option<PathBuf>,
    no_open: bool,
    page: Option<Page>,
    egui: bool,
    help: bool,
}

impl Default for DashboardOptions {
    fn default() -> Self {
        Self {
            days: DEFAULT_DAYS,
            database: None,
            output: None,
            no_open: false,
            page: None,
            egui: false,
            help: false,
        }
    }
}

pub fn run_cli(args: &[String]) -> Result<(), Box<dyn Error>> {
    if !cfg!(feature = "dashboard") {
        return Err("The tray-only build provides the settings and about commands.".into());
    }
    let options = parse_args(args)?;
    if options.help {
        println!("{DASHBOARD_USAGE}");
        return Ok(());
    }
    if let Some(page) = options.page {
        return open_window(page, options.days, options.database, options.egui);
    }

    let database = options.database.map_or_else(HistoryStore::local_path, Ok)?;
    let output = options
        .output
        .unwrap_or_else(|| std::env::temp_dir().join("volty-dashboard.html"));
    let generated_at = unix_now()?;
    let samples = if database.exists() {
        let store = HistoryStore::open_read_only(&database)?;
        let window_start =
            generated_at.saturating_sub(i64::from(options.days).saturating_mul(SECONDS_PER_DAY));
        store.samples_since(window_start)?
    } else {
        Vec::new()
    };
    if samples.is_empty() {
        println!("{EMPTY_MESSAGE}");
        return Ok(());
    }
    let html = render_dashboard(samples, options.days, generated_at)?;
    fs::write(&output, html)?;
    println!("Wrote battery dashboard to {}", output.display());

    if !options.no_open {
        open_dashboard(&output)?;
    }
    Ok(())
}

pub(crate) fn open_local_window(page: Page) -> Result<(), Box<dyn Error>> {
    open_window(page, DEFAULT_DAYS, None, false)
}

fn open_window(
    page: Page,
    days: u32,
    database: Option<PathBuf>,
    _egui: bool,
) -> Result<(), Box<dyn Error>> {
    let local = database.is_none();
    let launch = || {
        let path = database.map_or_else(HistoryStore::local_path, Ok)?;
        #[cfg(feature = "gpui-dashboard")]
        if !_egui {
            return gpui_window::open(DashboardBackend::new(path, local), days, page, None, None);
        }
        window::open_dashboard_window(
            DashboardBackend::new(path, local),
            days,
            window::WindowOptions {
                page,
                ..Default::default()
            },
        )
    };
    if local {
        crate::run_local_dashboard(page, launch)
    } else {
        launch()
    }
}

fn open_dashboard(path: &Path) -> Result<(), Box<dyn Error>> {
    let status = Command::new("cmd")
        .arg("/c")
        .arg("start")
        .arg("")
        .arg(path)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!(
            "could not open dashboard in the default browser (cmd exited with {status})"
        ))
        .into());
    }
    Ok(())
}

fn parse_args(args: &[String]) -> Result<DashboardOptions, Box<dyn Error>> {
    let mut options = DashboardOptions::default();
    let mut index = 0;
    while index < args.len() {
        let argument = &args[index];
        match argument.as_str() {
            "-h" | "--help" | "help" => options.help = true,
            "--no-open" => options.no_open = true,
            "--egui" => options.egui = true,
            "--window" => {
                options.page.get_or_insert(Page::History);
            }
            "--settings" => options.page = Some(Page::Settings),
            "--about" => options.page = Some(Page::About),
            "--days" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| usage_error("--days requires a value"))?;
                options.days = parse_days(value)?;
            }
            value if value.starts_with("--days=") => {
                options.days = parse_days(&value["--days=".len()..])?;
            }
            "--database" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| usage_error("--database requires a path"))?;
                options.database = Some(parse_path("--database", value)?);
            }
            value if value.starts_with("--database=") => {
                options.database = Some(parse_path("--database", &value["--database=".len()..])?);
            }
            "--output" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| usage_error("--output requires a path"))?;
                options.output = Some(parse_path("--output", value)?);
            }
            value if value.starts_with("--output=") => {
                options.output = Some(parse_path("--output", &value["--output=".len()..])?);
            }
            other => return Err(usage_error(format!("unexpected argument {other:?}"))),
        }
        index += 1;
    }
    if options.egui && options.page.is_none() && !options.help {
        return Err(usage_error("--egui requires a native window option"));
    }
    Ok(options)
}

fn parse_days(value: &str) -> Result<u32, Box<dyn Error>> {
    let days = value
        .parse::<u32>()
        .map_err(|_| usage_error(format!("invalid --days value {value:?}")))?;
    if days == 0 {
        return Err(usage_error("--days must be at least 1"));
    }
    Ok(days)
}

fn parse_path(option: &str, value: &str) -> Result<PathBuf, Box<dyn Error>> {
    if value.trim().is_empty() {
        return Err(usage_error(format!("{option} requires a path")));
    }
    Ok(PathBuf::from(value))
}

fn usage_error(message: impl std::fmt::Display) -> Box<dyn Error> {
    io::Error::other(format!("{message}\n{DASHBOARD_USAGE}")).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_option_keeps_days_argument() {
        let options =
            parse_args(&["--window".to_owned(), "--days".to_owned(), "14".to_owned()]).unwrap();

        assert_eq!(options.page, Some(Page::History));
        assert_eq!(options.days, 14);
    }

    #[test]
    fn egui_reference_requires_a_native_window() {
        let options = parse_args(&["--window".to_owned(), "--egui".to_owned()]).unwrap();
        assert!(options.egui);
        assert_eq!(options.page, Some(Page::History));
        assert!(parse_args(&["--egui".to_owned()]).is_err());
    }

    #[test]
    fn settings_option_selects_the_settings_page() {
        let options = parse_args(&["--settings".to_owned()]).unwrap();

        assert_eq!(options.page, Some(Page::Settings));
    }

    #[test]
    fn about_option_selects_the_about_page() {
        let options = parse_args(&["--about".to_owned()]).unwrap();
        assert_eq!(options.page, Some(Page::About));
    }
}
