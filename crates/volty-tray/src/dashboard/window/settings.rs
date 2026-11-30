use std::{
    io,
    sync::{mpsc, Arc},
    thread,
};

use super::super::{
    management::{DashboardBackend, SettingsData},
    model::DashboardSettings,
};
use crate::config::{
    normalize_low_battery_thresholds, AppTheme, BatteryColorMap, DashboardSettingsUpdate,
};

mod validation;

pub(in crate::dashboard) enum Action {
    Load,
    Save(Box<DashboardSettingsUpdate>),
    Test,
}

pub(in crate::dashboard) enum Reply {
    Loaded(Result<SettingsData, String>),
    Saved(Result<SettingsData, String>),
    SaveFailed {
        error: String,
        stored: Option<SettingsData>,
    },
    Tested(Result<(), String>),
}

pub(in crate::dashboard) struct Worker {
    pub(in crate::dashboard) actions: mpsc::Sender<Action>,
    pub(in crate::dashboard) replies: mpsc::Receiver<Reply>,
}

impl Worker {
    pub(in crate::dashboard) fn start(
        wake: impl Fn() + Send + 'static,
        backend: Arc<DashboardBackend>,
    ) -> io::Result<Self> {
        let (actions, requests) = mpsc::channel();
        let (responses, replies) = mpsc::channel();
        thread::Builder::new()
            .name("volty-settings".into())
            .spawn(move || {
                while let Ok(action) = requests.recv() {
                    let load = || backend.get_settings_data().map_err(|err| err.to_string());
                    let reply = match action {
                        Action::Load => Reply::Loaded(load()),
                        Action::Save(update) => {
                            let result = backend
                                .update_settings(&update)
                                .map_err(|err| err.to_string());
                            backend.notify_preferences();
                            match result {
                                Ok(()) => Reply::Saved(load()),
                                Err(error) => Reply::SaveFailed {
                                    error,
                                    stored: load().ok(),
                                },
                            }
                        }
                        Action::Test => Reply::Tested(
                            backend.test_notification().map_err(|err| err.to_string()),
                        ),
                    };
                    if responses.send(reply).is_err() {
                        break;
                    }
                    wake();
                }
            })?;
        Ok(Self { actions, replies })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::dashboard) struct Draft {
    pub(in crate::dashboard) preferences: DashboardSettings,
    pub(in crate::dashboard) thresholds: String,
    pub(in crate::dashboard) repeat: String,
    pub(in crate::dashboard) red_at: String,
    pub(in crate::dashboard) yellow_at: String,
}

impl Draft {
    pub(in crate::dashboard) fn new(preferences: DashboardSettings) -> Self {
        Self {
            thresholds: preferences
                .low_battery_thresholds
                .iter()
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join(", "),
            repeat: preferences.low_battery_cooldown_minutes.to_string(),
            red_at: preferences.battery_color_red_max_percent.to_string(),
            yellow_at: preferences.battery_color_yellow_max_percent.to_string(),
            preferences,
        }
    }

    pub(in crate::dashboard) fn colors(&self) -> Result<BatteryColorMap, &'static str> {
        let p = &self.preferences;
        validation::validate_color_map(
            &self.red_at,
            &self.yellow_at,
            &p.battery_color_red,
            &p.battery_color_yellow,
            &p.battery_color_green,
        )
    }

    fn thresholds(&self) -> Result<Vec<u8>, &'static str> {
        let values = validation::validate_thresholds(&self.thresholds)?;
        let normalized = normalize_low_battery_thresholds(&values)
            .map_err(|_| "Enter percentages from 1 to 100.")?;
        if normalized.len() != values.len() {
            return Err("Enter each threshold only once.");
        }
        Ok(normalized)
    }

    pub(in crate::dashboard) fn theme(&self) -> AppTheme {
        AppTheme::parse(&self.preferences.app_theme).unwrap_or(AppTheme::System)
    }

    pub(in crate::dashboard) fn update(
        &self,
        original: &Self,
    ) -> Result<DashboardSettingsUpdate, &'static str> {
        let p = &self.preferences;
        let colors = self.colors()?;
        Ok(DashboardSettingsUpdate {
            app_theme: p.app_theme.clone(),
            battery_color_red_max_percent: colors.red_max_percent,
            battery_color_yellow_max_percent: colors.yellow_max_percent,
            battery_color_red: validation::hex_color(colors.red),
            battery_color_yellow: validation::hex_color(colors.yellow),
            battery_color_green: validation::hex_color(colors.green),
            low_battery_thresholds: self.thresholds()?,
            low_battery_cooldown_minutes: validation::validate_cooldown(&self.repeat)?,
            notifications_enabled: p.notifications_enabled,
            tray_icon_style: p.tray_icon_style.clone(),
            tray_icon_theme: p.tray_icon_theme.clone(),
            show_percentage_in_battery_icon: p.show_percentage_in_battery_icon,
            pinned_device: p.pinned_device.clone(),
            start_on_boot: p
                .start_on_boot
                .filter(|enabled| original.preferences.start_on_boot != Some(*enabled)),
        })
    }
}
