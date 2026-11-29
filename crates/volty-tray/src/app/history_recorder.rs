use super::{wake, DeviceReading};
use crate::{
    history::{unix_now, HistorySample, HistoryStore},
    state::DeviceState,
};
use std::{
    error::Error,
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
        Arc,
    },
    thread::{self, JoinHandle},
};
use volty_battery::BatteryState;

const QUEUE_CAPACITY: usize = 32;

pub(super) struct HistoryRecorder {
    samples: SyncSender<HistorySample>,
    warnings: Receiver<String>,
    worker: JoinHandle<()>,
    stopping: Arc<AtomicBool>,
    queue_full: bool,
}

impl HistoryRecorder {
    pub(super) fn start() -> io::Result<Self> {
        Self::spawn(|| Ok((HistoryStore::open_local()?, DeviceState::open_local()?)))
    }

    fn spawn(
        open: impl FnOnce() -> Result<(HistoryStore, DeviceState), Box<dyn Error>> + Send + 'static,
    ) -> io::Result<Self> {
        let (samples, pending) = mpsc::sync_channel(QUEUE_CAPACITY);
        let (warning_tx, warnings) = mpsc::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let worker_stopping = Arc::clone(&stopping);
        let worker = thread::Builder::new()
            .name("volty-history-recorder".to_owned())
            .spawn(move || {
                let warn = |message| {
                    if warning_tx.send(message).is_ok() {
                        wake::signal();
                    }
                };
                match open() {
                    Ok((store, state)) => {
                        record_samples(store, &state, pending, &worker_stopping, warn)
                    }
                    Err(error) => warn(format!(
                        "Could not start battery history recording: {error}"
                    )),
                }
            })?;
        Ok(Self {
            samples,
            warnings,
            worker,
            stopping,
            queue_full: false,
        })
    }

    pub(super) fn enqueue(&mut self, reading: &DeviceReading) -> Option<String> {
        let recorded_at = match unix_now() {
            Ok(timestamp) => timestamp,
            Err(error) => {
                return Some(format!(
                    "Could not timestamp battery history for {}: {error}",
                    reading.label.display()
                ));
            }
        };
        self.enqueue_sample(HistorySample {
            identity: reading.id.as_str().to_owned(),
            name: reading.label.display(),
            recorded_at,
            percent: reading.battery.percentage.exact(),
            charging: matches!(
                reading.battery.state,
                BatteryState::Charging
                    | BatteryState::ChargingNearlyFull
                    | BatteryState::ChargingSlow
            ),
            voltage_mv: reading.battery.voltage_mv,
        })
    }

    fn enqueue_sample(&mut self, sample: HistorySample) -> Option<String> {
        match self.samples.try_send(sample) {
            Ok(()) => self.queue_full = false,
            Err(TrySendError::Full(_)) if !self.queue_full => {
                self.queue_full = true;
                return Some("Battery history queue is full; dropping new samples".to_owned());
            }
            Err(_) => {}
        }
        None
    }

    pub(super) fn warning(&self) -> Option<String> {
        self.warnings.try_recv().ok()
    }

    /// Flush pending samples and release both database connections.
    pub(super) fn shutdown(self) -> io::Result<Receiver<String>> {
        self.stopping.store(true, Ordering::Relaxed);
        drop(self.samples);
        self.worker
            .join()
            .map_err(|_| io::Error::other("battery history worker panicked"))?;
        Ok(self.warnings)
    }
}

fn record_samples(
    mut store: HistoryStore,
    state: &DeviceState,
    pending: Receiver<HistorySample>,
    stopping: &AtomicBool,
    warn: impl Fn(String),
) {
    let mut last_error = None;
    for sample in pending {
        let result = match state.history_recording_enabled(&sample.identity) {
            Ok(false) => continue,
            Ok(true) => store.record(&sample).map_err(|error| {
                format!(
                    "Could not record battery history for {}: {error}",
                    sample.name
                )
            }),
            Err(error) => Err(format!(
                "Could not read history recording preference for {}: {error}",
                sample.name
            )),
        };
        match result {
            Ok(_) => last_error = None,
            Err(message) => {
                if stopping.load(Ordering::Relaxed) {
                    warn(format!("{message}; stopped flushing battery history"));
                    break;
                }
                if last_error.as_ref() != Some(&message) {
                    warn(message.clone());
                    last_error = Some(message);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::{Connection, TransactionBehavior};
    use std::{
        fs,
        path::PathBuf,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    struct Databases {
        directory: PathBuf,
    }

    impl Databases {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let directory = std::env::temp_dir().join(format!(
                "volty-history-recorder-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir(&directory).unwrap();
            Self { directory }
        }

        fn history_path(&self) -> PathBuf {
            self.directory.join("history.db")
        }

        fn state_path(&self) -> PathBuf {
            self.directory.join("state.db")
        }

        fn open(&self) -> (HistoryStore, DeviceState) {
            (
                HistoryStore::open(&self.history_path()).unwrap(),
                DeviceState::open(&self.state_path()).unwrap(),
            )
        }
    }

    impl Drop for Databases {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }

    fn sample(identity: &str) -> HistorySample {
        HistorySample {
            identity: identity.to_owned(),
            name: "Test device".to_owned(),
            recorded_at: unix_now().unwrap(),
            percent: Some(80),
            charging: false,
            voltage_mv: None,
        }
    }

    #[test]
    fn a_locked_history_database_does_not_block_enqueueing_a_reading() {
        let databases = Databases::new();
        let stores = databases.open();
        let mut connection = Connection::open(databases.history_path()).unwrap();
        let lock = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();

        let mut recorder = HistoryRecorder::spawn(move || Ok(stores)).unwrap();
        let (sent, result) = mpsc::channel();
        let caller = thread::spawn(move || {
            sent.send(recorder.enqueue_sample(sample("hid:mouse")))
                .unwrap();
            recorder
        });
        let enqueue_result = result.recv_timeout(Duration::from_secs(1));
        lock.commit().unwrap();
        let recorder = caller.join().unwrap();

        assert_eq!(enqueue_result.unwrap(), None);
        assert_eq!(recorder.shutdown().unwrap().into_iter().count(), 0);
        let store = HistoryStore::open(&databases.history_path()).unwrap();
        assert_eq!(store.samples_since(0).unwrap().len(), 1);
    }

    #[test]
    fn queued_readings_use_current_preferences_and_the_queue_is_bounded() {
        let databases = Databases::new();
        let stores = databases.open();
        let (start, ready) = mpsc::channel();
        let mut recorder = HistoryRecorder::spawn(move || {
            ready.recv()?;
            Ok(stores)
        })
        .unwrap();

        assert_eq!(recorder.enqueue_sample(sample("hid:paused")), None);
        for _ in 1..QUEUE_CAPACITY {
            assert_eq!(recorder.enqueue_sample(sample("hid:enabled")), None);
        }
        assert!(recorder.enqueue_sample(sample("hid:dropped")).is_some());
        assert_eq!(recorder.enqueue_sample(sample("hid:dropped")), None);

        DeviceState::open(&databases.state_path())
            .unwrap()
            .set_history_recording_enabled("hid:paused", false)
            .unwrap();
        start.send(()).unwrap();
        assert_eq!(recorder.shutdown().unwrap().into_iter().count(), 0);

        let store = HistoryStore::open(&databases.history_path()).unwrap();
        let samples = store.samples_since(0).unwrap();
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0].identity, "hid:enabled");
    }
}
