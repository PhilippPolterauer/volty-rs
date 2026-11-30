use std::{
    io::{self, BufWriter, Write},
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc,
    },
    thread,
};

use crate::history::HistoryDeletion;

use super::{
    super::{
        management::{CleanupKind, CleanupResult, DashboardBackend, ManagedArtifact},
        model::{DashboardData, DashboardPoint},
    },
    chart::Chart,
    platform::grouped_integer,
};

pub(in crate::dashboard) struct Export {
    pub(in crate::dashboard) rows: Arc<Vec<(usize, usize)>>,
    pub(in crate::dashboard) range: Range<usize>,
    pub(in crate::dashboard) oldest_first: bool,
}

type ExportRequest = (PathBuf, Arc<Snapshot>, Export);
type BackendError = Box<dyn std::error::Error>;

pub(in crate::dashboard) struct Snapshot {
    pub(in crate::dashboard) data: DashboardData,
    pub(in crate::dashboard) charts: Vec<Chart>,
    pub(in crate::dashboard) thresholds: Vec<u8>,
    pub(in crate::dashboard) artifacts: Option<Result<Vec<ManagedArtifact>, String>>,
}

pub(in crate::dashboard) enum Action {
    Recording {
        identity: String,
        enabled: bool,
    },
    Monitoring {
        identity: String,
        enabled: bool,
    },
    PreviewDevice {
        identity: String,
        name: String,
        preferences: bool,
    },
    PreviewCleanup(CleanupKind, u32),
    ConfirmArtifacts(Vec<ManagedArtifact>),
    Execute(Operation),
}

pub(in crate::dashboard) enum Operation {
    Cleanup(Box<CleanupResult>),
    Forget {
        identity: String,
        preferences: bool,
        expected: HistoryDeletion,
    },
    DeleteArtifacts(Vec<ManagedArtifact>),
}

pub(in crate::dashboard) struct Confirmation {
    pub(in crate::dashboard) title: String,
    pub(in crate::dashboard) action: &'static str,
    pub(in crate::dashboard) description: String,
    pub(in crate::dashboard) impact: Vec<String>,
    pub(in crate::dashboard) operation: Operation,
}

pub(in crate::dashboard) enum Reply {
    Confirm(Confirmation),
    Done(Option<String>, bool),
}

pub(in crate::dashboard) struct Failure {
    pub(in crate::dashboard) message: String,
    pub(in crate::dashboard) refresh: bool,
}

pub(in crate::dashboard) struct Worker {
    send: mpsc::SyncSender<Action>,
    receive: mpsc::Receiver<Result<Reply, Failure>>,
    load: mpsc::SyncSender<(u32, bool)>,
    snapshots: mpsc::Receiver<(u32, Result<Snapshot, String>)>,
    export: mpsc::SyncSender<ExportRequest>,
    exports: mpsc::Receiver<Result<String, String>>,
}

impl Worker {
    pub(in crate::dashboard) fn start(
        wake: impl Fn() + Clone + Send + 'static,
        backend: Arc<DashboardBackend>,
    ) -> io::Result<Self> {
        let (send, requests) = mpsc::sync_channel(1);
        let (responses, receive) = mpsc::channel();
        let (load, loads) = mpsc::sync_channel(1);
        let (loaded, snapshots) = mpsc::channel();
        let (export, export_requests) = mpsc::sync_channel::<ExportRequest>(1);
        let (exported, exports) = mpsc::channel();
        let read_backend = Arc::clone(&backend);
        let repaint = wake.clone();
        thread::Builder::new()
            .name("volty-dashboard-history".to_owned())
            .spawn(move || {
                while let Ok((days, artifacts)) = loads.recv() {
                    let result = load_snapshot(&read_backend, days, artifacts)
                        .map_err(|error| error.to_string());
                    if loaded.send((days, result)).is_err() {
                        break;
                    }
                    repaint();
                }
            })?;
        let repaint = wake.clone();
        thread::Builder::new()
            .name("volty-dashboard-export".to_owned())
            .spawn(move || {
                while let Ok((path, snapshot, selection)) = export_requests.recv() {
                    let result = export_to_file(&path, &snapshot, selection)
                        .map(|()| format!("Exported {}", path.display()))
                        .map_err(|error| error.to_string());
                    if exported.send(result).is_err() {
                        break;
                    }
                    repaint();
                }
            })?;
        let repaint = wake.clone();
        thread::Builder::new()
            .name("volty-dashboard-data".to_owned())
            .spawn(move || {
                while let Ok(action) = requests.recv() {
                    let refresh = matches!(
                        action,
                        Action::Execute(_) | Action::Recording { .. } | Action::Monitoring { .. }
                    );
                    let response = handle(&backend, action).map_err(|error| Failure {
                        message: error.to_string(),
                        refresh,
                    });
                    if responses.send(response).is_err() {
                        break;
                    }
                    repaint();
                }
            })?;
        Ok(Self {
            send,
            receive,
            load,
            snapshots,
            export,
            exports,
        })
    }

    pub(in crate::dashboard) fn send(&self, action: Action) -> io::Result<()> {
        self.send.try_send(action).map_err(queue_error)
    }

    pub(in crate::dashboard) fn poll(&self) -> Option<Result<Reply, Failure>> {
        self.receive.try_recv().ok()
    }

    pub(in crate::dashboard) fn load(&self, days: u32, artifacts: bool) -> io::Result<()> {
        self.load.try_send((days, artifacts)).map_err(queue_error)
    }

    pub(in crate::dashboard) fn snapshot(&self) -> Option<(u32, Result<Snapshot, String>)> {
        self.snapshots.try_recv().ok()
    }

    pub(in crate::dashboard) fn export(
        &self,
        path: PathBuf,
        snapshot: Arc<Snapshot>,
        selection: Export,
    ) -> io::Result<()> {
        self.export
            .try_send((path, snapshot, selection))
            .map_err(queue_error)
    }

    pub(in crate::dashboard) fn exported(&self) -> Option<Result<String, String>> {
        self.exports.try_recv().ok()
    }
}

fn queue_error<T>(error: mpsc::TrySendError<T>) -> io::Error {
    match error {
        mpsc::TrySendError::Full(_) => io::Error::other("Dashboard worker is busy"),
        mpsc::TrySendError::Disconnected(_) => io::Error::other("Dashboard worker stopped"),
    }
}

fn load_snapshot(
    backend: &DashboardBackend,
    days: u32,
    include_artifacts: bool,
) -> Result<Snapshot, BackendError> {
    let data = backend.get_history_data(days)?;
    let charts = data.devices.iter().map(Chart::new).collect();
    let artifacts =
        include_artifacts.then(|| backend.list_artifacts().map_err(|err| err.to_string()));
    let config = backend.config().unwrap_or_default();
    Ok(Snapshot {
        data,
        charts,
        thresholds: config.low_battery_thresholds,
        artifacts,
    })
}

fn handle(backend: &DashboardBackend, action: Action) -> Result<Reply, BackendError> {
    Ok(match action {
        Action::Recording { identity, enabled } => {
            backend.set_history_recording(&identity, enabled)?;
            Reply::Done(
                Some(
                    if enabled {
                        "History recording resumed."
                    } else {
                        "History recording paused."
                    }
                    .to_owned(),
                ),
                true,
            )
        }
        Action::Monitoring { identity, enabled } => {
            backend.set_monitored(&identity, enabled)?;
            Reply::Done(
                Some(
                    if enabled {
                        "Monitoring enabled."
                    } else {
                        "Monitoring paused."
                    }
                    .to_owned(),
                ),
                true,
            )
        }
        Action::PreviewDevice {
            identity,
            name,
            preferences,
        } => {
            let preview =
                backend.preview_cleanup(CleanupKind::DeviceHistory, None, Some(&identity))?;
            let mut description = format!("{name}\n{}", preview_text(&preview, preferences));
            if preferences {
                description.push_str("\nVolty will reset the saved monitoring, recording, and tray preferences. The device can appear again if discovered.");
            } else {
                description.push_str("\nDevice preferences stay in place. Volty can record new readings while monitoring and recording are enabled.");
            }
            Reply::Confirm(Confirmation {
                action: if preferences {
                    "Forget device"
                } else {
                    "Delete history"
                },
                title: if preferences {
                    "Forget device?"
                } else {
                    "Delete device history?"
                }
                .to_owned(),
                description,
                impact: Vec::new(),
                operation: Operation::Forget {
                    identity,
                    preferences,
                    expected: preview.counts(),
                },
            })
        }
        Action::PreviewCleanup(kind, days) => {
            let preview = backend.preview_cleanup(kind, Some(days), None)?;
            if preview.samples == 0 {
                Reply::Done(Some("No history matches this cleanup.".to_owned()), false)
            } else {
                let title = match kind {
                    CleanupKind::OlderThan => format!("Delete readings older than {days} days?"),
                    CleanupKind::InactiveDevices => {
                        format!("Delete history for devices inactive for {days} days?")
                    }
                    CleanupKind::DeviceHistory => {
                        unreachable!("device history has a separate action")
                    }
                };
                Reply::Confirm(Confirmation {
                    title,
                    action: "Delete readings",
                    description: preview_text(&preview, false),
                    impact: preview
                        .affected
                        .iter()
                        .map(|device| {
                            format!(
                                "{} · {} readings",
                                device.name,
                                grouped_integer(device.samples)
                            )
                        })
                        .collect(),
                    operation: Operation::Cleanup(Box::new(preview)),
                })
            }
        }
        Action::ConfirmArtifacts(files) => {
            let mut description = files
                .iter()
                .take(5)
                .map(|file| file.name.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            if files.len() > 5 {
                description.push_str(&format!("\nAnd {} more", files.len() - 5));
            }

            Reply::Confirm(Confirmation {
                action: if files.len() == 1 {
                    "Delete file"
                } else {
                    "Delete files"
                },
                title: format!(
                    "Delete {} diagnostic file{}?",
                    files.len(),
                    if files.len() == 1 { "" } else { "s" }
                ),
                description,
                impact: Vec::new(),
                operation: Operation::DeleteArtifacts(files),
            })
        }
        Action::Execute(operation) => Reply::Done(Some(execute(backend, operation)?), true),
    })
}

fn preview_text(preview: &CleanupResult, includes_preferences: bool) -> String {
    let range = match (preview.first_at, preview.last_at) {
        (Some(first), Some(last)) => format!(
            "\n{} to {}",
            super::platform::date(first),
            super::platform::date(last)
        ),
        _ => String::new(),
    };
    format!(
        "{} {} across {} {}.{range}",
        grouped_integer(preview.samples),
        if preview.samples == 1 {
            "reading"
        } else {
            "readings"
        },
        if includes_preferences {
            1
        } else {
            preview.devices
        },
        if includes_preferences || preview.devices == 1 {
            "device"
        } else {
            "devices"
        }
    )
}

fn execute(backend: &DashboardBackend, operation: Operation) -> Result<String, BackendError> {
    match operation {
        Operation::Cleanup(preview) => {
            let deleted = backend.execute_cleanup(*preview)?;
            Ok(format!(
                "Deleted {} samples across {} device(s).",
                deleted.samples, deleted.devices
            ))
        }
        Operation::Forget {
            identity,
            preferences,
            expected,
        } => {
            let result = backend.forget_device(&identity, preferences, expected)?;
            let suffix = if preferences {
                " Device preferences reset."
            } else {
                ""
            };
            Ok(format!(
                "Deleted {} samples.{suffix}",
                result.deleted_samples
            ))
        }
        Operation::DeleteArtifacts(files) => {
            let mut failures = Vec::new();
            for file in &files {
                if let Err(error) = backend.delete_artifact(&file.id) {
                    failures.push(format!("{}: {error}", file.name));
                }
            }
            if failures.is_empty() {
                return Ok(format!("Deleted {} diagnostic file(s).", files.len()));
            }
            Err(io::Error::other(format!(
                "Deleted {} of {} diagnostic files. {}",
                files.len() - failures.len(),
                files.len(),
                failures.join("\n"),
            ))
            .into())
        }
    }
}

fn export_to_file(path: &Path, snapshot: &Snapshot, export: Export) -> io::Result<()> {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let destination_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing CSV filename"))?
        .to_string_lossy();
    let (temporary, mut file) = loop {
        let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let name = format!(".volty-export-{}-{id}.tmp", std::process::id());
        if destination_name
            .trim_end_matches([' ', '.'])
            .eq_ignore_ascii_case(&name)
        {
            continue;
        }
        let candidate = path.with_file_name(name);
        match std::fs::File::create_new(&candidate) {
            Ok(file) => break (candidate, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };

    let written =
        write_export(BufWriter::new(&mut file), snapshot, export).and_then(|()| file.sync_all());
    drop(file);
    // A same-directory rename replaces the destination on Windows without copying data.
    let result = written.and_then(|()| std::fs::rename(&temporary, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

fn write_export(mut writer: impl Write, snapshot: &Snapshot, export: Export) -> io::Result<()> {
    let rows = &export.rows[export.range];
    let multi_device = rows
        .first()
        .is_some_and(|&(first, _)| rows.iter().any(|&(device, _)| device != first));
    let indices = 0..rows.len();
    let readings = indices.map(|index| {
        let (device, point) = rows[if export.oldest_first {
            index
        } else {
            rows.len() - 1 - index
        }];
        let device = &snapshot.data.devices[device];
        (
            multi_device.then_some((device.identity.as_str(), device.name.as_str())),
            device.points[point],
        )
    });
    write_csv(&mut writer, readings, multi_device)
}

fn write_csv<'a>(
    mut writer: impl Write,
    points: impl IntoIterator<Item = (Option<(&'a str, &'a str)>, DashboardPoint)>,
    multi_device: bool,
) -> io::Result<()> {
    if multi_device {
        write!(writer, "identity,device,")?;
    }
    writeln!(writer, "time,percent,charging,millivolts\r")?;
    for (device, point) in points {
        if let Some((identity, name)) = device {
            write!(writer, "\"{}\",\"{}\",", csv_text(identity), csv_text(name))?;
        }
        let percent = point.p.map(|value| value.to_string()).unwrap_or_default();
        let voltage = point.v.map(|value| value.to_string()).unwrap_or_default();
        writeln!(
            writer,
            "{},{},{},{}\r",
            super::platform::date(point.t),
            percent,
            point.c,
            voltage
        )?;
    }
    writer.flush()
}

fn csv_text(value: &str) -> String {
    let mut escaped = value.replace('"', "\"\"");
    if value.starts_with(['\t', '\r', '\n'])
        || value
            .trim_start_matches(|ch: char| {
                ch.is_whitespace() || ch.is_control() || ch == '\u{feff}'
            })
            .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
    {
        escaped.insert(0, '\'');
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::HistoryStore;
    use std::time::{Duration, Instant};

    #[test]
    fn export_uses_displayed_snapshot_while_history_read_waits_for_sqlite() {
        let directory =
            std::env::temp_dir().join(format!("volty-dashboard-workers-{}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        let database = directory.join("history.sqlite3");
        drop(HistoryStore::open(&database).unwrap());
        let writer = rusqlite::Connection::open(&database).unwrap();
        writer
            .execute_batch(
                "PRAGMA journal_mode = DELETE;
             WITH RECURSIVE counter(n) AS (
                 SELECT 1 UNION ALL SELECT n + 1 FROM counter WHERE n < 100000
             )
             INSERT INTO samples (identity, name, recorded_at, percent, charging)
             SELECT 'hid:fixture', 'Fixture', unixepoch() - 100000 + n, n % 101, (n / 200) % 2
             FROM counter;",
            )
            .unwrap();
        let backend = DashboardBackend::new(database, false);
        let start = Instant::now();
        let snapshot = Arc::new(load_snapshot(&backend, 7, false).unwrap());
        assert_eq!(snapshot.data.devices[0].points.len(), 100_000);
        eprintln!(
            "100,000 readings loaded and chart prepared in {:?}",
            start.elapsed()
        );

        writer.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let worker = Worker::start(|| {}, Arc::new(backend)).unwrap();
        worker.load(1, false).unwrap();
        let export = directory.join("history.csv");
        std::fs::write(&export, "previous export").unwrap();
        worker
            .export(
                export.clone(),
                Arc::clone(&snapshot),
                Export {
                    rows: Arc::new((0..100_000).map(|point| (0, point)).collect()),
                    range: 0..100_000,
                    oldest_first: true,
                },
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let result = loop {
            if let Some(result) = worker.exported() {
                break result;
            }
            assert!(Instant::now() < deadline, "CSV worker did not finish");
            thread::sleep(Duration::from_millis(5));
        };
        assert!(result.is_ok(), "{result:?}");
        assert!(std::fs::read_to_string(&export)
            .unwrap()
            .starts_with("time,percent,charging,millivolts\r\n"));
        writer.execute_batch("ROLLBACK").unwrap();
        let loaded = loop {
            if let Some((days, result)) = worker.snapshot() {
                assert_eq!(days, 1);
                break result;
            }
            assert!(Instant::now() < deadline, "History worker did not finish");
            thread::sleep(Duration::from_millis(5));
        };
        let readings = loaded.unwrap().data.devices[0].points.len();
        assert!(readings < 100_000);
        drop(worker);
        drop(writer);
        std::fs::remove_file(export).unwrap();
        std::fs::remove_file(directory.join("history.sqlite3")).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn csv_text_neutralizes_formulas_and_preserves_quotes() {
        assert_eq!(csv_text(" =\"formula\""), "' =\"\"formula\"\"");
        assert_eq!(csv_text("@device"), "'@device");
        assert_eq!(csv_text("\tdevice"), "'\tdevice");
        assert_eq!(csv_text("Mouse, \"Pro\""), "Mouse, \"\"Pro\"\"");
    }

    #[test]
    fn export_matches_the_filtered_readings_and_escapes_device_names() {
        use crate::history::HistorySample;

        let samples = [
            (0, "hid:a", "Excluded"),
            (1, "hid:a", "Mouse, \"Pro\""),
            (2, "xinput:b", "Controller"),
        ]
        .into_iter()
        .map(|(at, identity, name)| HistorySample {
            identity: identity.to_owned(),
            name: name.to_owned(),
            recorded_at: 1_800_000_000 + at * 600,
            percent: Some(60),
            charging: false,
            voltage_mv: None,
        })
        .collect();
        let data =
            super::super::super::model::build_data(samples, 7, 1_800_002_000, 0, false, vec![])
                .unwrap();
        let snapshot = Snapshot {
            data,
            charts: vec![],
            thresholds: vec![],
            artifacts: None,
        };
        let mut buffer = Vec::new();
        write_export(
            &mut buffer,
            &snapshot,
            Export {
                rows: Arc::new(vec![(0, 0), (0, 1), (1, 0)]),
                range: 1..3,
                oldest_first: false,
            },
        )
        .unwrap();
        let text = String::from_utf8(buffer).unwrap();
        let rows: Vec<_> = text.lines().collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], "identity,device,time,percent,charging,millivolts");
        assert!(rows[1].starts_with("\"xinput:b\",\"Controller\","));
        // Dashboard names come from the latest sample for each identity.
        assert!(rows[2].starts_with("\"hid:a\",\"Mouse, \"\"Pro\"\"\","));
    }

    #[test]
    fn csv_preserves_missing_readings_and_the_dashboard_column_order() {
        let points = [
            DashboardPoint {
                t: 1_800_000_000,
                p: None,
                c: false,
                v: Some(3750),
            },
            DashboardPoint {
                t: 1_800_000_000,
                p: Some(75),
                c: true,
                v: None,
            },
        ];
        let mut bytes = Vec::new();
        write_csv(
            &mut bytes,
            points.into_iter().map(|point| (None, point)),
            false,
        )
        .unwrap();
        let time = super::super::platform::date(points[0].t);
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            format!(
                "time,percent,charging,millivolts\r\n{time},,false,3750\r\n{time},75,true,\r\n"
            ),
        );
    }
}
