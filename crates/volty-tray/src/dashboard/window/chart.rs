use super::super::model::{
    DashboardDevice, DashboardPoint, OFFLINE_AFTER_SECONDS, SECONDS_PER_DAY,
};

pub(in crate::dashboard) struct Chart {
    pub(in crate::dashboard) charging: Vec<(i64, i64)>,
    pub(in crate::dashboard) forecasts: [Option<Forecast>; 3],
    pub(in crate::dashboard) last_discharge: Option<Forecast>,
    pub(in crate::dashboard) online_seconds: i64,
}

#[derive(Clone, Copy, PartialEq)]
pub(in crate::dashboard) struct Forecast {
    pub(in crate::dashboard) start_at: i64,
    pub(in crate::dashboard) latest: DashboardPoint,
    pub(super) rate: f64,
}

impl Forecast {
    fn new(start: DashboardPoint, latest: DashboardPoint) -> Option<Self> {
        let elapsed = latest.t.saturating_sub(start.t);
        let change = f64::from(start.p?) - f64::from(latest.p?);
        (elapsed >= if latest.c { 300 } else { 3_600 }
            && if latest.c { change < 0.0 } else { change > 0.0 })
        .then(|| Self {
            start_at: start.t,
            latest,
            rate: change * SECONDS_PER_DAY as f64 / elapsed as f64,
        })
    }

    pub(in crate::dashboard) fn endpoint(self) -> u8 {
        if self.latest.c {
            100
        } else {
            0
        }
    }

    pub(in crate::dashboard) fn rate_label(self) -> String {
        if self.latest.c {
            format!("{:.1}%/hour", self.rate.abs() / 24.0)
        } else {
            format!("{:.1}%/day", self.rate)
        }
    }

    pub(in crate::dashboard) fn eta(self) -> Option<i64> {
        Some(self.eta_from(self.latest.t, self.latest.p?))
    }

    pub(in crate::dashboard) fn eta_from(self, at: i64, level: u8) -> i64 {
        let drop = f64::from(level) - f64::from(self.endpoint());
        at.saturating_add((drop * SECONDS_PER_DAY as f64 / self.rate).round() as i64)
    }
}

fn discharge_since_charge(points: &[DashboardPoint]) -> Option<Forecast> {
    let latest = *points.last()?;
    let last_charge = points.iter().rposition(|point| point.c)?;
    let cycle = &points[last_charge + 1..];
    if cycle.windows(2).any(|pair| {
        pair[0]
            .p
            .zip(pair[1].p)
            .is_none_or(|(left, right)| right > left)
    }) {
        return None;
    }
    Forecast::new(*cycle.first()?, latest)
}

fn forecast_expiry(fit: Forecast) -> Option<i64> {
    Some(
        fit.eta()?
            .min(fit.latest.t.saturating_add(OFFLINE_AFTER_SECONDS + 1)),
    )
}

pub(in crate::dashboard) fn forecast_available(fit: Forecast, now: i64) -> bool {
    fit.latest.t <= now && forecast_expiry(fit).is_some_and(|expiry| expiry > now)
}

impl Chart {
    pub(super) fn new(device: &DashboardDevice) -> Self {
        let charging = device
            .points
            .iter()
            .enumerate()
            .filter(|(_, point)| point.c)
            .fold(Vec::<(i64, i64)>::new(), |mut intervals, (index, point)| {
                let end = device
                    .points
                    .get(index + 1)
                    .map_or_else(
                        || {
                            device
                                .sessions
                                .last()
                                .map_or(point.t, |session| session.end)
                        },
                        |next| next.t,
                    )
                    .min(point.t.saturating_add(OFFLINE_AFTER_SECONDS));
                match intervals.last_mut() {
                    Some((_, previous_end)) if *previous_end == point.t => *previous_end = end,
                    _ => intervals.push((point.t, end)),
                }
                intervals
            });
        let mut forecasts = [None; 3];
        let mut last_discharge = None;
        if let Some((index, &latest)) = device
            .points
            .iter()
            .enumerate()
            .rfind(|(_, p)| p.p.is_some())
        {
            let eligible = &device.points[..=index];
            let charging_now = device.points[index..].iter().any(|point| point.c);
            let since_charge = device
                .points
                .iter()
                .rposition(|p| p.c)
                .filter(|&charge| charge < index)
                .map(|charge| &eligible[charge + 1..]);
            let discharge = since_charge.unwrap_or(eligible);
            let discontinuity = discharge.windows(2).rposition(|pair| {
                pair[0]
                    .p
                    .zip(pair[1].p)
                    .is_none_or(|(left, right)| right > left)
            });
            forecasts[0] = discharge_since_charge(eligible);
            let discharge = discontinuity.map_or(discharge, |index| &discharge[index + 1..]);
            let cutoff = latest.t.saturating_sub(SECONDS_PER_DAY);
            let recent = discharge.partition_point(|p| p.t < cutoff);
            if let Some(first) = discharge[recent..].iter().find(|p| p.p.is_some()) {
                forecasts[1] = Forecast::new(*first, latest);
            }
            if charging_now {
                forecasts = [None; 3];
                let before_charge = eligible
                    .iter()
                    .rposition(|point| !point.c)
                    .map_or(0, |index| index + 1);
                last_discharge = discharge_since_charge(&eligible[..before_charge]);
                if latest.c {
                    let start = eligible
                        .windows(2)
                        .rposition(|pair| {
                            !pair[0].c
                                || pair[0].p.zip(pair[1].p).is_none_or(|(a, b)| a > b)
                                || pair[1].t - pair[0].t > OFFLINE_AFTER_SECONDS
                        })
                        .map_or(0, |index| index + 1);
                    forecasts[2] = Forecast::new(eligible[start], latest);
                }
            }
        }
        Self {
            charging,
            forecasts,
            last_discharge,
            online_seconds: device
                .sessions
                .iter()
                .filter(|session| session.online)
                .map(|session| session.end - session.start)
                .sum(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::dashboard) struct TimeRange {
    pub(in crate::dashboard) start: i64,
    pub(in crate::dashboard) end: i64,
}

impl TimeRange {
    pub(in crate::dashboard) fn zoom(
        self,
        full: Self,
        anchor: i64,
        scroll: f32,
        pan: bool,
    ) -> Self {
        let span = self.end - self.start;
        let max_span = full.end - full.start;
        let (span, start) = if pan {
            (
                span,
                self.start - (scroll as f64 * span as f64 / 700.0) as i64,
            )
        } else {
            let new_span = (span as f64 * (-f64::from(scroll) / 400.0).exp()) as i64;
            let new_span = new_span.clamp(max_span.min(900), max_span);
            let offset = fraction(self.start, self.end, anchor) * new_span as f64;
            (new_span, anchor - offset as i64)
        };
        let start = start.clamp(full.start, full.end - span);
        Self {
            start,
            end: start + span,
        }
    }
}

fn fraction(start: i64, end: i64, time: i64) -> f64 {
    time.saturating_sub(start) as f64 / end.saturating_sub(start).max(1) as f64
}

pub(in crate::dashboard) fn nearest(
    points: &[DashboardPoint],
    time: i64,
) -> Option<DashboardPoint> {
    let index = points.partition_point(|point| point.t < time);
    let previous = index.checked_sub(1).and_then(|i| points.get(i));
    previous
        .into_iter()
        .chain(points.get(index))
        .min_by_key(|point| time.abs_diff(point.t))
        .copied()
}

pub(in crate::dashboard) fn voltage(value: Option<u16>) -> String {
    value.map_or_else(
        || "—".to_owned(),
        |v| format!("{:.3} V", f32::from(v) / 1000.0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discharge_forecasts_use_the_latest_cycle_and_ignore_earlier_charging() {
        use crate::history::HistorySample;
        let hour = 3_600;
        let samples = |latest_charging| {
            [
                (0, 40, false),
                (1, 99, true),
                (2, 96, false),
                (26, 80, false),
                (50, 72, latest_charging),
            ]
            .into_iter()
            .map(|(offset, percent, charging)| HistorySample {
                identity: "hid:forecast-fixture".to_owned(),
                name: "Forecast fixture".to_owned(),
                recorded_at: offset * hour,
                percent: Some(percent),
                charging,
                voltage_mv: None,
            })
            .collect()
        };
        let build = |charging| {
            super::super::super::model::build_data(
                samples(charging),
                7,
                50 * hour,
                0,
                false,
                vec![],
            )
            .unwrap()
        };
        let data = build(false);
        let [cycle, recent, charge] = Chart::new(&data.devices[0]).forecasts;
        assert!(charge.is_none());
        let (cycle, recent) = (cycle.unwrap(), recent.unwrap());
        assert_eq!(cycle.start_at, 2 * hour);
        assert_eq!(cycle.rate, 12.0);
        assert_eq!(recent.start_at, 26 * hour);
        assert_eq!(recent.rate, 8.0);
        assert_eq!(recent.eta(), Some(266 * hour));
        let charging = Chart::new(&build(true).devices[0]);
        assert!(charging.forecasts.iter().all(Option::is_none));
        let last_discharge = charging.last_discharge.unwrap();
        assert_eq!(last_discharge.start_at, 2 * hour);
        assert_eq!(last_discharge.rate, 16.0);
        assert_eq!(last_discharge.eta_from(50 * hour, 72), 158 * hour);
    }

    #[test]
    fn charging_forecast_uses_only_the_current_observed_session() {
        use crate::history::HistorySample;
        let samples = [
            (0, 10, true),
            (1800, 20, true), // The gap cuts off the earlier charging reading.
            (2400, 40, true),
            (3000, 60, true),
        ]
        .into_iter()
        .map(|(recorded_at, percent, charging)| HistorySample {
            identity: "hid:charging-fixture".to_owned(),
            name: "Charging fixture".to_owned(),
            recorded_at,
            percent: Some(percent),
            charging,
            voltage_mv: None,
        })
        .collect();
        let data =
            super::super::super::model::build_data(samples, 7, 3000, 0, false, vec![]).unwrap();
        let [cycle, recent, charge] = Chart::new(&data.devices[0]).forecasts;
        assert!(cycle.is_none() && recent.is_none());
        let charge = charge.unwrap();
        assert_eq!(charge.start_at, 1800);
        assert_eq!(charge.endpoint(), 100);
        assert_eq!(charge.eta(), Some(4200));
        assert_eq!(charge.rate_label(), "120.0%/hour");
    }

    #[test]
    fn hover_chooses_the_closest_original_reading() {
        let sample = |t| DashboardPoint {
            t,
            p: Some(50),
            c: false,
            v: None,
        };
        let points = [sample(20), sample(40), sample(80)];
        assert_eq!(nearest(&points, 2), Some(points[0]));
        assert_eq!(nearest(&points, 54), Some(points[1]));
        assert_eq!(nearest(&points, 74), Some(points[2]));
        assert_eq!(nearest(&points, 90), Some(points[2]));
    }
}
