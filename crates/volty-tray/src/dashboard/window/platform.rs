use std::{
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex, TryLockError,
    },
    thread,
};

use std::{ptr, sync::LazyLock};

use windows_sys::Win32::{
    Foundation::{CloseHandle, FILETIME, HANDLE, SYSTEMTIME, WAIT_FAILED, WAIT_OBJECT_0},
    Globalization::{GetLocaleInfoEx, GetNumberFormatEx, LOCALE_SDECIMAL},
    System::{
        Threading::{
            CreateEventW, OpenEventW, SetEvent, WaitForMultipleObjects, EVENT_MODIFY_STATE,
            INFINITE, SYNCHRONIZATION_SYNCHRONIZE,
        },
        Time::{
            FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTimeEx,
            TzSpecificLocalTimeToSystemTimeEx,
        },
    },
};

use super::super::live::{self, LiveDevice};
use crate::{
    config::{AppConfig, AppTheme},
    win32::to_wide,
};

const DATA_CHANGED: &str = "Local\\VoltyDashboardDataChanged";
const LIVE_CHANGED: &str = "Local\\VoltyLiveDevicesChanged";
const APPEARANCE_CHANGED: &str = "Local\\VoltyDashboardAppearanceChanged";

pub(crate) fn notify_dashboard() {
    signal_event(DATA_CHANGED);
}

pub(crate) fn notify_live() {
    signal_event(LIVE_CHANGED);
}

pub(crate) fn notify_appearance() {
    signal_event(APPEARANCE_CHANGED);
}

fn signal_event(name: &str) {
    let name = to_wide(name);
    // SAFETY: the name is NUL-terminated and only signaling access is requested.
    let handle = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) };
    if let Ok(event) = Event::from_handle(handle) {
        // SAFETY: the event is live and opened with modify access.
        unsafe { SetEvent(event.handle()) };
    }
}

pub(in crate::dashboard) enum Signal {
    Activate,
    Navigate(super::Page),
    Shutdown,
    Appearance(AppTheme),
}

pub(in crate::dashboard) struct LiveUpdate(pub(in crate::dashboard) Option<Vec<LiveDevice>>);

struct Event(HANDLE);

// SAFETY: Win32 event handles support signaling and waiting from any thread.
// The wrapper closes the handle only after its last owner drops it.
unsafe impl Send for Event {}
// SAFETY: shared access only exposes the handle to thread-safe Win32 event operations.
unsafe impl Sync for Event {}

impl Event {
    fn handle(&self) -> HANDLE {
        self.0
    }

    fn open(name: &str) -> io::Result<Self> {
        let name = to_wide(name);
        // SAFETY: the name is NUL-terminated and valid for the duration of the call.
        Self::from_handle(unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr()) })
    }

    fn from_handle(handle: HANDLE) -> io::Result<Self> {
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: this wrapper uniquely owns the valid handle.
        unsafe { CloseHandle(self.0) };
    }
}

pub(in crate::dashboard) struct WindowSignals {
    pub(in crate::dashboard) receive: mpsc::Receiver<Signal>,
    stop: Arc<Event>,
    changed: Arc<AtomicBool>,
    live: Arc<Mutex<Option<LiveUpdate>>>,
}

impl WindowSignals {
    pub(in crate::dashboard) fn start(wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        let activation = Event::open(crate::DASHBOARD_ACTIVATION_EVENT)?;
        let shutdown = Event::open(crate::DASHBOARD_SHUTDOWN_EVENT)?;
        let settings = Event::open(crate::DASHBOARD_SETTINGS_ACTIVATION_EVENT)?;
        let about = Event::open(crate::DASHBOARD_ABOUT_ACTIVATION_EVENT)?;
        let named_event = |name| {
            let name = to_wide(name);
            // SAFETY: name is terminated and the remaining arguments select an auto-reset event.
            Event::from_handle(unsafe { CreateEventW(ptr::null(), 0, 0, name.as_ptr()) })
        };
        let changed_event = named_event(DATA_CHANGED)?;
        let live_event = named_event(LIVE_CHANGED)?;
        let appearance_event = named_event(APPEARANCE_CHANGED)?;
        // SAFETY: null pointers request default security attributes and an unnamed event.
        let stop = Arc::new(Event::from_handle(unsafe {
            CreateEventW(ptr::null(), 1, 0, ptr::null())
        })?);
        let thread_stop = Arc::clone(&stop);
        let changed = Arc::new(AtomicBool::new(false));
        let thread_changed = Arc::clone(&changed);
        let live = Arc::new(Mutex::new(None));
        let thread_live = Arc::clone(&live);
        let (send, receive) = mpsc::channel();
        thread::Builder::new()
            .name("volty-dashboard-events".to_owned())
            .spawn(move || {
                let update_live = || {
                    let state = live::read();
                    *thread_live.lock().unwrap() = Some(LiveUpdate(state));
                    wake();
                };
                let update_appearance = || {
                    if let Ok(config) = AppConfig::load() {
                        let _ = send.send(Signal::Appearance(config.app_theme));
                        wake();
                    }
                };
                update_live();
                update_appearance();
                let handles = [
                    thread_stop.handle(),
                    shutdown.handle(),
                    activation.handle(),
                    changed_event.handle(),
                    live_event.handle(),
                    appearance_event.handle(),
                    settings.handle(),
                    about.handle(),
                ];
                loop {
                    // SAFETY: all event handles stay valid for the lifetime of this thread.
                    match unsafe {
                        WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE)
                    } {
                        WAIT_OBJECT_0 => break,
                        result if result == WAIT_OBJECT_0 + 1 => {
                            let _ = send.send(Signal::Shutdown);
                            wake();
                            break;
                        }
                        result if result == WAIT_OBJECT_0 + 2 => {
                            if send.send(Signal::Activate).is_err() {
                                break;
                            }
                            wake();
                            update_live();
                            update_appearance();
                        }
                        result if result == WAIT_OBJECT_0 + 3 => {
                            if !thread_changed.swap(true, Ordering::AcqRel) {
                                wake();
                            }
                        }
                        result if result == WAIT_OBJECT_0 + 4 => update_live(),
                        result if result == WAIT_OBJECT_0 + 5 => update_appearance(),
                        result if result == WAIT_OBJECT_0 + 6 || result == WAIT_OBJECT_0 + 7 => {
                            let page = if result == WAIT_OBJECT_0 + 6 {
                                super::Page::Settings
                            } else {
                                super::Page::About
                            };
                            if send.send(Signal::Navigate(page)).is_err() {
                                break;
                            }
                            wake();
                        }
                        WAIT_FAILED => {
                            eprintln!(
                                "Dashboard event wait failed: {}",
                                io::Error::last_os_error()
                            );
                            break;
                        }
                        result => {
                            eprintln!("Unexpected dashboard event wait result: {result}");
                            break;
                        }
                    }
                }
            })?;
        Ok(Self {
            receive,
            stop,
            changed,
            live,
        })
    }

    pub(in crate::dashboard) fn take_change(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }

    pub(in crate::dashboard) fn take_live(&self, wake: impl FnOnce()) -> Option<LiveUpdate> {
        match self.live.try_lock() {
            Ok(mut live) => live.take(),
            Err(TryLockError::WouldBlock) => {
                wake();
                None
            }
            Err(TryLockError::Poisoned(_)) => None,
        }
    }
}

impl Drop for WindowSignals {
    fn drop(&mut self) {
        // SAFETY: stop remains valid until both the window and the listener release it.
        unsafe { SetEvent(self.stop.0) };
    }
}

pub(in crate::dashboard) fn grouped_integer(value: u64) -> String {
    static DECIMAL_SEPARATOR: LazyLock<Vec<u16>> = LazyLock::new(|| {
        let mut buffer = [0; 8];
        // SAFETY: the null locale name selects the current user, and the buffer can hold the stated length.
        let len = unsafe {
            GetLocaleInfoEx(
                ptr::null(),
                LOCALE_SDECIMAL,
                buffer.as_mut_ptr(),
                buffer.len() as i32,
            )
        };
        buffer[..len.saturating_sub(1).max(0) as usize].to_vec()
    });
    let plain = value.to_string();
    let input = crate::win32::to_wide(&plain);
    let mut output = [0; 128];
    // SAFETY: input is NUL-terminated and the output buffer can hold the stated length.
    let len = unsafe {
        GetNumberFormatEx(
            ptr::null(),
            0,
            input.as_ptr(),
            ptr::null(),
            output.as_mut_ptr(),
            output.len() as i32,
        )
    };
    if len <= 1 || DECIMAL_SEPARATOR.is_empty() {
        return plain;
    }
    let output = &output[..len as usize - 1];
    let end = output
        .windows(DECIMAL_SEPARATOR.len())
        .rposition(|part| part == *DECIMAL_SEPARATOR)
        .unwrap_or(output.len());
    String::from_utf16_lossy(&output[..end])
}

pub(in crate::dashboard) fn date(timestamp: i64) -> String {
    format_date(timestamp, false)
}

pub(in crate::dashboard) fn exact_date(timestamp: i64) -> String {
    format_date(timestamp, true)
}

fn format_date(timestamp: i64, with_seconds: bool) -> String {
    let Some(time) = local_time(timestamp) else {
        return "—".to_owned();
    };
    let mut date = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute
    );
    if with_seconds {
        use std::fmt::Write;
        let _ = write!(date, ":{:02}", time.wSecond);
        if let Some(offset) = unix_time(&time).map(|wall| (wall - timestamp) / 60) {
            let sign = if offset < 0 { '-' } else { '+' };
            let minutes = offset.unsigned_abs();
            let _ = write!(date, " UTC{sign}{:02}:{:02}", minutes / 60, minutes % 60);
        }
    }
    date
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

pub(in crate::dashboard) fn summary_date(timestamp: i64) -> String {
    let Some(time) = local_time(timestamp) else {
        return "—".to_owned();
    };
    format!(
        "{} {}, {:02}:{:02}",
        time.wDay,
        MONTHS[usize::from(time.wMonth - 1)],
        time.wHour,
        time.wMinute
    )
}

fn local_time(timestamp: i64) -> Option<SYSTEMTIME> {
    let utc = utc_time(timestamp)?;
    let mut local = SYSTEMTIME::default();
    // SAFETY: the input and output are initialized, separate structures.
    unsafe {
        if SystemTimeToTzSpecificLocalTimeEx(ptr::null(), &utc, &mut local) != 0 {
            Some(local)
        } else {
            Some(utc)
        }
    }
}

fn utc_time(timestamp: i64) -> Option<SYSTEMTIME> {
    let ticks = timestamp
        .checked_add(11_644_473_600)
        .and_then(|seconds| u64::try_from(seconds).ok())
        .and_then(|seconds| seconds.checked_mul(10_000_000));
    let ticks = ticks?;
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    // SAFETY: the input and output are initialized, separate structures.
    (unsafe { FileTimeToSystemTime(&file_time, &mut utc) } != 0).then_some(utc)
}

fn unix_time(time: &SYSTEMTIME) -> Option<i64> {
    let mut file = FILETIME::default();
    // SAFETY: the input and output are initialized, separate structures.
    (unsafe { SystemTimeToFileTime(time, &mut file) } != 0).then(|| {
        let ticks = u64::from(file.dwHighDateTime) << 32 | u64::from(file.dwLowDateTime);
        (ticks / 10_000_000) as i64 - 11_644_473_600
    })
}

pub(in crate::dashboard) fn midnight_guides(start: i64, end: i64) -> Vec<i64> {
    const DAY: i64 = 86_400;
    let Some(wall_start) = local_time(start).as_ref().and_then(unix_time) else {
        return vec![];
    };
    let Some(wall_end) = local_time(end).as_ref().and_then(unix_time) else {
        return vec![];
    };
    let first = wall_start.div_euclid(DAY) * DAY;
    (first..=wall_end)
        .step_by(DAY as usize)
        .filter_map(|wall| {
            let local = utc_time(wall)?;
            let mut utc = SYSTEMTIME::default();
            // SAFETY: null selects the system zone. Input and output have separate storage.
            if unsafe { TzSpecificLocalTimeToSystemTimeEx(ptr::null(), &local, &mut utc) } == 0 {
                return None;
            }
            unix_time(&utc).filter(|&at| {
                (start..=end).contains(&at)
                    && local_time(at).as_ref().and_then(unix_time) == Some(wall)
            })
        })
        .collect()
}

pub(in crate::dashboard) fn chart_ticks(start: i64, end: i64, width: f32) -> Vec<(i64, String)> {
    const HOUR: i64 = 3600;
    const DAY: i64 = 24 * HOUR;
    let Some(wall_start) = local_time(start).as_ref().and_then(unix_time) else {
        return vec![];
    };
    let span = (end - start).max(1);
    let spacing = span as f64 * 82.0 / f64::from(width.max(82.0));
    let monthly = span > 60 * DAY;
    let hourly = span <= 2 * DAY;
    let step = if span <= 4 * HOUR {
        [1, 5, 10, 15, 30, 60]
            .into_iter()
            .map(|n| n * 60)
            .find(|&step| step as f64 >= spacing)
            .unwrap_or(HOUR)
    } else if hourly {
        [1, 2, 3, 4, 6, 8, 12, 24]
            .into_iter()
            .map(|n| n * HOUR)
            .find(|&step| step as f64 >= spacing)
            .unwrap_or(DAY)
    } else {
        [1, 2, 3, 5, 7, 14]
            .into_iter()
            .map(|n| n * DAY)
            .find(|&step| step as f64 >= spacing)
            .unwrap_or(14 * DAY)
    };
    let month_step = (spacing / (28 * DAY) as f64).ceil().max(1.0) as i64;
    let mut local = if monthly {
        let Some(mut time) = utc_time(wall_start) else {
            return vec![];
        };
        time.wDay = 1;
        time.wHour = 0;
        time.wMinute = 0;
        time.wSecond = 0;
        time
    } else {
        let Some(time) = utc_time(wall_start.div_euclid(step) * step) else {
            return vec![];
        };
        time
    };
    let mut ticks: Vec<(i64, String)> = Vec::new();
    while let Some(wall) = unix_time(&local) {
        if wall > end.saturating_add(2 * DAY) {
            break;
        }
        let mut utc = SYSTEMTIME::default();
        // SAFETY: null selects the system time zone, and the time structures are separate.
        if unsafe { TzSpecificLocalTimeToSystemTimeEx(ptr::null(), &local, &mut utc) } != 0 {
            if let Some(at) = unix_time(&utc).filter(|&at| {
                (start..=end).contains(&at)
                    && local_time(at).as_ref().and_then(unix_time) == Some(wall)
            }) {
                let text = if monthly {
                    format!("{} {}", MONTHS[usize::from(local.wMonth - 1)], local.wYear)
                } else if hourly {
                    format!("{:02}:{:02}", local.wHour, local.wMinute)
                } else {
                    format!("{} {}", local.wDay, MONTHS[usize::from(local.wMonth - 1)])
                };
                let spaced = ticks
                    .last()
                    .is_none_or(|(last, _)| (at - last) as f64 >= spacing * 0.82);
                if spaced && !ticks.iter().any(|(_, label)| *label == text) {
                    ticks.push((at, text));
                }
            }
        }
        if monthly {
            let next = i64::from(local.wYear) * 12 + i64::from(local.wMonth - 1) + month_step;
            let Ok(year) = u16::try_from(next / 12) else {
                break;
            };
            local.wYear = year;
            local.wMonth = (next % 12 + 1) as u16;
        } else if let Some(next) = utc_time(wall.saturating_add(step)) {
            local = next;
        } else {
            break;
        }
    }
    ticks
}

#[cfg(test)]
mod tick_tests {
    use super::*;

    #[test]
    fn midnight_guides_are_independent_of_label_spacing() {
        let start = 1_792_824_400; // A range spanning the autumn DST transition in Europe.
        let end = start + 7 * 86_400;
        let guides = midnight_guides(start, end);
        assert!((6..=8).contains(&guides.len()));
        assert!(guides.iter().all(|&at| {
            local_time(at)
                .is_some_and(|time| time.wHour == 0 && time.wMinute == 0 && time.wSecond == 0)
        }));
        assert!(guides.len() > chart_ticks(start, end, 300.).len());
    }

    #[test]
    fn chart_ticks_are_calendar_aligned_unique_and_width_aware() {
        let end = 1_795_845_600;
        for days in [1, 7, 30, 365] {
            let start = end - days * 86_400;
            let narrow = chart_ticks(start, end, 390.0);
            let wide = chart_ticks(start, end, 1050.0);
            assert!(!narrow.is_empty());
            assert!(narrow.len() <= wide.len());
            assert!(wide.windows(2).all(|pair| pair[0].0 < pair[1].0));
            let mut seen = std::collections::HashSet::new();
            for (at, label) in wide {
                assert!((start..=end).contains(&at));
                assert!(seen.insert(label));
                let local = local_time(at).unwrap();
                assert_eq!(local.wMinute, 0);
                if days > 1 {
                    assert_eq!(local.wHour, 0);
                }
                if days == 365 {
                    assert_eq!(local.wDay, 1);
                }
            }
        }
    }
}
