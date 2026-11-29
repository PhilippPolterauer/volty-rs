use std::sync::Arc;

use eframe::egui::{
    self,
    epaint::text::{FontTweak, HintingTarget, SmoothHinting},
    Color32, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke, TextStyle,
};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::{
        Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE},
        Gdi::{GetSysColor, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT},
    },
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        WindowsAndMessaging::{
            SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST,
        },
    },
};

pub(super) const SECTION_PADDING: i32 = 16;
pub(super) const SECTION_RADIUS: i32 = 8;
pub(super) const CONTROL_HEIGHT: i32 = 32;
pub(super) const GAP: i32 = 8;

pub(super) const BODY_SIZE: f32 = 14.0;
pub(super) const DESCRIPTION_SIZE: f32 = 13.0;
pub(super) const METADATA_SIZE: f32 = 12.0;
const MEDIUM: &str = "Inter Medium";
const SEMIBOLD: &str = "Inter SemiBold";

pub(super) fn install_typography(ctx: &egui::Context) {
    let mut definitions = FontDefinitions::default();
    let fallback = definitions.families[&FontFamily::Proportional].clone();
    let tweak = FontTweak {
        // Fit vertical stems to whole pixels while keeping grayscale antialiasing.
        hinting_target: HintingTarget::Smooth(SmoothHinting {
            light: false,
            symmetric_rendering: false,
            preserve_linear_metrics: false,
        }),
        ..Default::default()
    };
    for (family, name, bytes) in [
        (
            FontFamily::Proportional,
            "Inter Regular",
            &include_bytes!("../../assets/fonts/Inter-Regular.ttf")[..],
        ),
        (
            medium(BODY_SIZE).family,
            MEDIUM,
            &include_bytes!("../../assets/fonts/Inter-Medium.ttf")[..],
        ),
        (
            semibold(BODY_SIZE).family,
            SEMIBOLD,
            &include_bytes!("../../assets/fonts/Inter-SemiBold.ttf")[..],
        ),
    ] {
        let data = FontData::from_static(bytes).tweak(tweak.clone());
        definitions
            .font_data
            .insert(name.to_owned(), Arc::new(data));
        definitions.families.insert(
            family,
            std::iter::once(name.to_owned())
                .chain(fallback.clone())
                .collect(),
        );
    }
    ctx.set_fonts(definitions);
    ctx.tessellation_options_mut(|options| options.round_text_to_pixels = true);
    ctx.all_styles_mut(|style| {
        for (text_style, font) in [
            (TextStyle::Body, FontId::proportional(BODY_SIZE)),
            (TextStyle::Button, medium(BODY_SIZE)),
            (TextStyle::Heading, semibold(18.0)),
            (TextStyle::Small, FontId::proportional(METADATA_SIZE)),
            (TextStyle::Monospace, FontId::monospace(BODY_SIZE)),
        ] {
            style.text_styles.insert(text_style, font);
        }
    });
}

pub(super) fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MEDIUM.into()))
}

pub(super) fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

pub(super) fn heading(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(semibold(size))
}

pub(super) fn emphasis(text: impl Into<String>) -> RichText {
    RichText::new(text).font(medium(BODY_SIZE))
}

pub(super) fn description(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .font(FontId::proportional(DESCRIPTION_SIZE))
        .weak()
}

pub(super) fn metadata(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .font(FontId::proportional(METADATA_SIZE))
        .weak()
}

pub(super) fn animation_seconds() -> f32 {
    let mut animate = 0_i32;
    // SAFETY: the action writes a Win32 BOOL into the provided storage.
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animate).cast(), 0)
    };
    if ok != 0 && animate != 0 {
        0.12
    } else {
        0.0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Palette {
    pub canvas: [u8; 3],
    pub surface: [u8; 3],
    pub raised: [u8; 3],
    pub hover: [u8; 3],
    pub border: [u8; 3],
    pub text: [u8; 3],
    pub secondary: [u8; 3],
    pub accent: [u8; 3],
    pub on_accent: [u8; 3],
    pub destructive: [u8; 3],
}

impl Palette {
    pub(super) fn system_contrast() -> Option<Self> {
        let mut contrast = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        // SAFETY: the parameter points to a writable HIGHCONTRASTW of the documented size.
        let enabled = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                (&raw mut contrast).cast(),
                0,
            )
        } != 0
            && contrast.dwFlags & HCF_HIGHCONTRASTON != 0;
        if !enabled {
            return None;
        }
        // SAFETY: all four indices identify documented system colors.
        let [canvas, text, accent, on_accent] = unsafe {
            [
                COLOR_WINDOW,
                COLOR_WINDOWTEXT,
                COLOR_HIGHLIGHT,
                COLOR_HIGHLIGHTTEXT,
            ]
            .map(|index| GetSysColor(index).to_le_bytes()[..3].try_into().unwrap())
        };
        Some(Self {
            canvas,
            surface: canvas,
            raised: canvas,
            hover: canvas,
            border: text,
            text,
            secondary: text,
            accent,
            on_accent,
            destructive: text,
        })
    }

    pub(super) fn standard(dark: bool) -> Self {
        if dark {
            Self {
                canvas: [0x20; 3],
                surface: [0x27; 3],
                raised: [0x2D; 3],
                hover: [0x35; 3],
                border: [0x3D; 3],
                text: [0xF5; 3],
                secondary: [0xB4; 3],
                accent: [0x60, 0xCD, 0xFF],
                on_accent: [0x18; 3],
                destructive: [0xFF, 0x99, 0xA4],
            }
        } else {
            Self {
                canvas: [0xF3; 3],
                surface: [0xFF; 3],
                raised: [0xF8; 3],
                hover: [0xEC; 3],
                border: [0xD7; 3],
                text: [0x1A; 3],
                secondary: [0x58; 3],
                accent: [0x00, 0x63, 0x95],
                on_accent: [0xFF; 3],
                destructive: [0xA4, 0x26, 0x37],
            }
        }
    }
}

pub(super) fn apply_visuals(ctx: &egui::Context, contrast: Option<Palette>) {
    let color = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        let dark = theme == egui::Theme::Dark;
        let palette = contrast.unwrap_or_else(|| {
            let mut palette = Palette::standard(dark);
            if dark {
                palette.canvas = [20, 26, 35];
                palette.surface = [29, 37, 48];
                palette.raised = [37, 47, 60];
                palette.hover = [48, 61, 75];
                palette.border = [56, 68, 82];
                palette.text = [242, 245, 248];
                palette.secondary = [195, 207, 219];
                palette.accent = [57, 201, 237];
            }
            palette
        });
        let mut visual = if dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visual.text_options.font_hinting = true;
        visual.override_text_color = Some(color(palette.text));
        visual.panel_fill = color(palette.canvas);
        visual.window_fill = color(palette.surface);
        visual.extreme_bg_color = color(palette.canvas);
        visual.window_stroke = Stroke::new(1.0, color(palette.border));
        visual.error_fg_color = color(palette.destructive);
        visual.weak_text_color = Some(color(palette.secondary));
        visual.hyperlink_color = color(palette.accent);
        visual.selection.bg_fill = if contrast.is_some() {
            color(palette.accent)
        } else {
            color(palette.accent).linear_multiply(0.24)
        };
        visual.selection.stroke.color = color(if contrast.is_some() {
            palette.on_accent
        } else {
            palette.text
        });
        visual.widgets.noninteractive.fg_stroke.color = color(palette.secondary);
        visual.widgets.inactive.bg_fill = color(palette.raised);
        visual.widgets.noninteractive.bg_stroke.color = color(palette.border);
        visual.widgets.inactive.weak_bg_fill = color(palette.raised);
        for widget in [
            &mut visual.widgets.inactive,
            &mut visual.widgets.hovered,
            &mut visual.widgets.active,
        ] {
            widget.fg_stroke.color = color(palette.text);
            widget.bg_stroke = Stroke::new(1.0, color(palette.border));
            widget.corner_radius = egui::CornerRadius::same(5);
        }
        visual.widgets.hovered.bg_fill = color(palette.hover);
        visual.widgets.hovered.weak_bg_fill = color(palette.hover);
        visual.widgets.active.bg_stroke.color = color(palette.accent);
        visual.collapsing_header_frame = true;
        ctx.set_visuals_of(theme, visual);
    }
}

pub(super) fn apply_title_bar(window: HWND, dark: bool) {
    let dark = i32::from(dark);
    // SAFETY: callers supply a live HWND and the attribute takes a BOOL-sized buffer.
    unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&raw const dark).cast(),
            std::mem::size_of_val(&dark) as u32,
        );
    }
}
