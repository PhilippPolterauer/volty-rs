pub(super) mod chart;
pub(super) mod platform;
pub(super) mod settings;
pub(super) mod worker;

pub(crate) use platform::{notify_appearance, notify_dashboard, notify_live};

pub(crate) const WINDOW_TITLE: &str = if cfg!(feature = "dashboard") {
    "Volty Dashboard"
} else {
    "Volty"
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Page {
    #[default]
    History,
    Manage,
    Settings,
    About,
}

impl Page {
    pub(super) fn is_available(self) -> bool {
        cfg!(feature = "dashboard") || matches!(self, Self::Settings | Self::About)
    }
}
