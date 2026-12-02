use gpui::{px, rgb, Hsla, Pixels, Rems};

pub(super) const PAGE_PADDING: Rems = Rems(1.);

pub(super) const SECTION_GAP: Rems = Rems(0.75);
pub(super) const PANEL_GAP: Rems = Rems(0.5);
pub(super) const PANEL_PADDING: Rems = Rems(0.75);
pub(super) const PANEL_RADIUS: Rems = Rems(0.5);
pub(super) const CONTROL_RADIUS: Pixels = px(6.);
pub(super) const SEGMENT_GAP: Rems = Rems(0.25);
pub(super) const SEGMENT_INSET: Rems = Rems(0.125);
pub(super) const BORDER_WIDTH: Pixels = px(1.);
pub(super) const ACCENT_WIDTH: Pixels = px(3.);

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Colors {
    pub(super) canvas: Hsla,
    pub(super) surface: Hsla,
    pub(super) raised: Hsla,
    pub(super) border: Hsla,
    pub(super) text: Hsla,
    pub(super) muted: Hsla,
    pub(super) accent: Hsla,
    pub(super) danger: Hsla,
    pub(super) dark: bool,
}

impl Colors {
    pub(super) fn new(dark: bool) -> Self {
        let color = |value| rgb(value).into();
        if dark {
            Self {
                canvas: color(0x191a1c),
                surface: color(0x212225),
                raised: color(0x2b2d31),
                border: color(0x3c3e43),
                text: color(0xeeeff1),
                muted: color(0xbfc1c6),
                accent: color(0x49c6e4),
                danger: color(0xff99a4),
                dark,
            }
        } else {
            Self {
                canvas: color(0xf3f3f3),
                surface: color(0xffffff),
                raised: color(0xf8f8f8),
                border: color(0xd7d7d7),
                text: color(0x1a1a1a),
                muted: color(0x444a51),
                accent: color(0x006395),
                danger: color(0xa42637),
                dark,
            }
        }
    }

    pub(super) fn panel_border(self) -> Hsla {
        self.border.opacity(0.6)
    }

    pub(super) fn history_controls(self) -> Self {
        if self.dark {
            Self {
                canvas: rgb(0x151618).into(),
                border: rgb(0x303236).into(),
                muted: rgb(0x96999f).into(),
                ..self
            }
        } else {
            Self {
                raised: rgb(0xe3e8ee).into(),
                ..self
            }
        }
    }
}
