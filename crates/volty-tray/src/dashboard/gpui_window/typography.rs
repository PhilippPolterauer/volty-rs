use std::sync::{Arc, LazyLock};

use gpui::{font, px, Font, FontFeatures, FontWeight, Pixels};

pub(super) const FAMILY: &str = "Inter";
pub(super) const BODY: Pixels = px(13.);
pub(super) const CAPTION: Pixels = px(13.);
pub(super) const SMALL: Pixels = px(12.);
pub(super) const CHART_LABEL: Pixels = px(13.);
pub(super) const LABEL_WEIGHT: FontWeight = FontWeight::MEDIUM;
pub(super) const EMPHASIS_WEIGHT: FontWeight = FontWeight::SEMIBOLD;

#[derive(Clone, Copy)]
pub(super) enum Heading {
    Page,
    CompactPage,
    TitleBar,
    Dialog,
    Section,
    Label,
}

impl Heading {
    pub(super) fn size(self) -> Pixels {
        match self {
            Self::Page => px(24.),
            Self::CompactPage => px(22.),
            Self::TitleBar => px(21.),
            Self::Dialog => px(20.),
            Self::Section => px(17.),
            Self::Label => BODY,
        }
    }

    pub(super) fn weight(self) -> FontWeight {
        match self {
            Self::Label => LABEL_WEIGHT,
            _ => EMPHASIS_WEIGHT,
        }
    }
}

pub(super) fn metric_size(compact: bool) -> Pixels {
    if compact {
        px(17.)
    } else {
        px(21.)
    }
}

pub(super) fn tabular_font(weight: FontWeight) -> Font {
    static TABULAR_NUMERALS: LazyLock<FontFeatures> =
        LazyLock::new(|| FontFeatures(Arc::new(vec![(String::from("tnum"), 1)])));

    Font {
        weight,
        features: TABULAR_NUMERALS.clone(),
        ..font(FAMILY)
    }
}
