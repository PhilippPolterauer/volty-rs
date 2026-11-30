use std::{collections::BTreeMap, io};

use crate::{
    history::{HistorySample, HistoryStore},
    provider::is_invalid_hidpp_slot,
};

pub(super) const OFFLINE_AFTER_SECONDS: i64 = 15 * 60;
pub(super) const SECONDS_PER_DAY: i64 = 86_400;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct DashboardData {
    pub(super) generated_at: i64,
    pub(super) window_days: u32,
    pub(super) management_allowed: bool,
    pub(super) devices: Vec<DashboardDevice>,
    pub(super) inventory: Vec<DashboardInventoryDevice>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DashboardSettings {
    pub(super) app_theme: String,
    pub(super) battery_color_red_max_percent: u8,
    pub(super) battery_color_yellow_max_percent: u8,
    pub(super) battery_color_red: String,
    pub(super) battery_color_yellow: String,
    pub(super) battery_color_green: String,
    pub(super) low_battery_thresholds: Vec<u8>,
    pub(super) low_battery_cooldown_minutes: u64,
    pub(super) notifications_enabled: bool,
    pub(super) tray_icon_style: String,
    pub(super) tray_icon_theme: String,
    pub(super) show_percentage_in_battery_icon: bool,
    pub(super) pinned_device: Option<String>,
    pub(super) start_on_boot: Option<bool>,
    pub(super) config_error: Option<String>,
    pub(super) startup_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DashboardInventoryDevice {
    pub(super) identity: String,
    pub(super) name: String,
    pub(super) samples: u64,
    pub(super) last_sample_at: Option<i64>,
    pub(super) monitored: Option<bool>,
    pub(super) history_recording_enabled: bool,
    pub(super) pinned: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct DashboardDevice {
    pub(super) identity: String,
    pub(super) name: String,
    pub(super) latest_percent: Option<u8>,
    pub(super) charging: bool,
    pub(super) first_at: i64,
    pub(super) last_at: i64,
    pub(super) online: bool,
    pub(super) sessions: Vec<DashboardSession>,
    pub(super) points: Vec<DashboardPoint>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DashboardSession {
    pub(super) start: i64,
    pub(super) end: i64,
    pub(super) online: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DashboardPoint {
    pub(super) t: i64,
    pub(super) p: Option<u8>,
    pub(super) c: bool,
    pub(super) v: Option<u16>,
}

pub(super) fn build_data(
    mut samples: Vec<HistorySample>,
    window_days: u32,
    generated_at: i64,
    window_start: i64,
    management_allowed: bool,
    mut inventory: Vec<DashboardInventoryDevice>,
) -> Result<DashboardData, io::Error> {
    samples.retain(|sample| !is_invalid_hidpp_slot(&sample.identity));
    inventory.retain(|device| !is_invalid_hidpp_slot(&device.identity));
    let summaries = HistoryStore::summaries_from_samples(&samples);
    let mut samples_by_identity = BTreeMap::<String, Vec<HistorySample>>::new();
    for sample in samples {
        samples_by_identity
            .entry(sample.identity.clone())
            .or_default()
            .push(sample);
    }

    let mut devices = Vec::with_capacity(summaries.len());
    for summary in summaries {
        let device_samples = samples_by_identity
            .remove(&summary.identity)
            .ok_or_else(|| io::Error::other("history summary has no matching samples"))?;
        let latest = device_samples
            .last()
            .ok_or_else(|| io::Error::other("history device has no latest sample"))?;
        let sessions = derive_sessions(&device_samples, generated_at, window_start);
        devices.push(DashboardDevice {
            identity: summary.identity,
            name: summary.name,
            latest_percent: summary.latest_percent,
            charging: latest.charging,
            first_at: summary.first_at,
            last_at: summary.last_at,
            online: is_online(summary.last_at, generated_at),
            sessions,
            points: device_samples
                .into_iter()
                .map(|sample| DashboardPoint {
                    t: sample.recorded_at,
                    p: sample.percent,
                    c: sample.charging,
                    v: sample.voltage_mv,
                })
                .collect(),
        });
    }

    Ok(DashboardData {
        generated_at,
        window_days,
        management_allowed,
        devices,
        inventory,
    })
}

fn derive_sessions(
    samples: &[HistorySample],
    generated_at: i64,
    window_start: i64,
) -> Vec<DashboardSession> {
    let Some(first_sample) = samples.first() else {
        return Vec::new();
    };

    let start = first_sample.recorded_at.max(window_start);
    let end = generated_at.max(start);
    let mut sessions = Vec::new();

    for (index, sample) in samples.iter().enumerate() {
        let sample_at = sample.recorded_at.max(start).min(end);
        let next_at = samples
            .get(index + 1)
            .map_or(end, |next| next.recorded_at.min(end));
        let online_until = sample
            .recorded_at
            .saturating_add(OFFLINE_AFTER_SECONDS)
            .min(next_at)
            .min(end);

        push_session(&mut sessions, sample_at, online_until, true);
        push_session(&mut sessions, online_until, next_at, false);
    }

    sessions
}

fn push_session(sessions: &mut Vec<DashboardSession>, start: i64, end: i64, online: bool) {
    if end <= start {
        return;
    }
    if let Some(previous) = sessions.last_mut() {
        if previous.online == online && previous.end == start {
            previous.end = end;
            return;
        }
    }
    sessions.push(DashboardSession { start, end, online });
}

fn is_online(last_at: i64, generated_at: i64) -> bool {
    last_at <= generated_at && generated_at.saturating_sub(last_at) <= OFFLINE_AFTER_SECONDS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(recorded_at: i64) -> HistorySample {
        HistorySample {
            identity: "hid:mouse".to_owned(),
            name: "Mouse".to_owned(),
            recorded_at,
            percent: Some(50),
            charging: false,
            voltage_mv: Some(3_800),
        }
    }

    #[test]
    fn dashboard_hides_old_wired_slot_aliases_and_keeps_receiver_slots() {
        let identities = [
            "hid:046d:c095:2:ff00:0002:serial#1",
            "hid:046d:c095:2:ff00:0002:serial#6",
            "hid:046d:c095:2:ff00:0002:serial#255",
            "hid:046d:c547:2:ff00:0002:-#1",
            "hid:046d:c547:2:ff00:0002:-#2",
        ];
        let samples = identities
            .iter()
            .map(|&identity| HistorySample {
                identity: identity.to_owned(),
                ..sample(1_000)
            })
            .collect();
        let inventory = identities
            .iter()
            .map(|&identity| DashboardInventoryDevice {
                identity: identity.to_owned(),
                name: "Mouse".to_owned(),
                samples: 1,
                last_sample_at: Some(1_000),
                monitored: Some(true),
                history_recording_enabled: true,
                pinned: false,
            })
            .collect();

        let data = build_data(samples, 7, 1_000, 0, true, inventory).unwrap();
        assert_eq!(
            data.devices
                .iter()
                .map(|device| device.identity.as_str())
                .collect::<Vec<_>>(),
            &identities[2..]
        );
        assert_eq!(
            data.inventory
                .iter()
                .map(|device| device.identity.as_str())
                .collect::<Vec<_>>(),
            &identities[2..]
        );
    }

    #[test]
    fn sessions_cover_the_window_and_split_long_gaps() {
        let samples = [sample(1_000), sample(1_600), sample(3_000)];
        let sessions = derive_sessions(&samples, 3_600, 900);

        assert_eq!(
            sessions,
            [
                DashboardSession {
                    start: 1_000,
                    end: 2_500,
                    online: true,
                },
                DashboardSession {
                    start: 2_500,
                    end: 3_000,
                    online: false,
                },
                DashboardSession {
                    start: 3_000,
                    end: 3_600,
                    online: true,
                },
            ]
        );
        assert!(is_online(3_000, 3_600));
        assert!(!is_online(2_000, 3_000));
    }
}
