mod control_preview;
mod history;
mod manage;
mod settings;

use std::{borrow::Cow, cell::RefCell, error::Error, rc::Rc, sync::Arc};

use gpui::{
    div, img, prelude::*, px, rgb, size, App, Application, Bounds, Context, Div, FontWeight, Hsla,
    RenderImage, TitlebarOptions, Window, WindowAppearance, WindowBounds, WindowControlArea,
    WindowOptions,
};
use gpui_component::{
    button::{Button, ButtonCustomVariant, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
    Disableable, Root, Theme, ThemeMode,
};

use crate::config::AppTheme;

use super::{
    live::LiveDevice,
    management::DashboardBackend,
    window::{
        platform::{LiveUpdate, Signal, WindowSignals},
        worker::{Action, Confirmation, Reply, Snapshot, Worker},
        Page, WINDOW_TITLE,
    },
};

const UI_FONT_FAMILY: &str = "Verdana";

pub(super) struct Preview {
    pub(super) theme: AppTheme,
    pub(super) live: Vec<LiveDevice>,
    pub(super) cleanup: bool,
    pub(super) invalid_settings: bool,
    pub(super) typography: bool,
    pub(super) controls: bool,
    pub(super) history_state: Option<HistoryPreview>,
    pub(super) settings_section: Option<SettingsPreview>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HistoryPreview {
    ReadingsExpanded,
    ReadingsCollapsed,
    ChartExpanded,
}

#[derive(Clone, Copy)]
pub(super) enum SettingsPreview {
    Appearance,
    BatteryColors,
    Startup,
}

pub(super) fn open(
    backend: DashboardBackend,
    days: u32,
    page: Page,
    dimensions: Option<[u32; 2]>,
    preview: Option<Preview>,
) -> Result<(), Box<dyn Error>> {
    if !page.is_available() {
        return Err("This page requires the battery dashboard.".into());
    }
    let (wake, events) = async_channel::bounded(1);
    let wake = move || {
        let _ = wake.try_send(());
    };
    let signals = backend
        .is_local()
        .then(|| WindowSignals::start(wake.clone()))
        .transpose()?;
    let theme = preview.as_ref().map_or_else(
        || backend.config().unwrap_or_default().app_theme,
        |fixture| fixture.theme,
    );
    let backend = Arc::new(backend);
    let worker = Worker::start(wake.clone(), Arc::clone(&backend))?;
    let settings = settings::State::new(
        wake,
        Arc::clone(&backend),
        preview.as_ref().is_some_and(|p| p.invalid_settings),
        preview.as_ref().and_then(|p| p.settings_section),
    )?;
    let fixture_cleanup = preview.as_ref().is_some_and(|p| p.cleanup);
    let typography = preview.as_ref().is_some_and(|p| p.typography);
    let controls = preview.as_ref().is_some_and(|p| p.controls);
    let fixture = preview.is_some();
    let history_preview = preview.as_ref().and_then(|p| p.history_state);
    let live = preview.map(|p| p.live);
    let mut brand = image::load_from_memory_with_format(
        include_bytes!("../../assets/dashboard/brand.png"),
        image::ImageFormat::Png,
    )?
    .into_rgba8();
    for pixel in brand.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let brand = Arc::new(RenderImage::new(vec![image::Frame::new(brand)]));
    let [width, height] = dimensions.unwrap_or(if controls {
        [1000, 760]
    } else if typography {
        [900, 835]
    } else {
        [1240, 960]
    });
    let open_result = Rc::new(RefCell::new(None));
    let result = Rc::clone(&open_result);
    Application::new().run(move |cx| {
        gpui_component::init(cx);
        if typography {
            let fonts: [&[u8]; 3] = [
                include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
                include_bytes!("../../assets/fonts/Inter-Medium.ttf"),
                include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
            ];
            if let Err(error) = cx
                .text_system()
                .add_fonts(fonts.into_iter().map(Cow::Borrowed).collect())
            {
                *result.borrow_mut() = Some(error);
                cx.quit();
                return;
            }
        }
        let bounds = Bounds::centered(None, size(px(width as f32), px(height as f32)), cx);
        let opened = cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    appears_transparent: true,
                    title: Some(
                        if fixture {
                            "Volty UI Preview (Loading)"
                        } else {
                            WINDOW_TITLE
                        }
                        .into(),
                    ),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(660.), px(460.))),
                ..Default::default()
            },
            move |window, cx| {
                let view = cx.new(|cx: &mut Context<Dashboard>| {
                    let mut dashboard = Dashboard {
                        worker,
                        settings,
                        signals,
                        live,
                        theme,
                        days,
                        page,
                        fixture,
                        typography,
                        controls: controls.then(control_preview::State::default),
                        fixture_cleanup,
                        brand,
                        show_font_license: false,
                        snapshot: None,
                        loading: false,
                        refresh_pending: false,
                        busy: false,
                        close_after_export: false,
                        status: None,
                        confirmation: None,
                        history: history::State::with_preview(history_preview),
                        manage: Default::default(),
                        title_ready: false,
                    };
                    dashboard.refresh();
                    if page == Page::Settings {
                        dashboard.settings.load();
                    }
                    dashboard.sync_theme(window, cx);
                    cx.observe_window_appearance(window, |this, window, cx| {
                        this.sync_theme(window, cx);
                        cx.notify();
                    })
                    .detach();
                    let weak = cx.weak_entity();
                    window.on_window_should_close(cx, move |window, cx| {
                        weak.update(cx, |this, cx| this.can_close(window, cx))
                            .unwrap_or(true)
                    });
                    cx.spawn_in(window, async move |weak, cx| {
                        while events.recv().await.is_ok() {
                            if cx
                                .update(|window, cx| {
                                    weak.update(cx, |this, cx| this.update(window, cx))
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                    cx.spawn_in(window, async move |weak, cx| loop {
                        gpui::Timer::after(std::time::Duration::from_secs(60)).await;
                        if cx
                            .update(|_, cx| {
                                weak.update(cx, |this, cx| {
                                    if this.page == Page::History {
                                        cx.notify();
                                    }
                                })
                            })
                            .is_err()
                        {
                            break;
                        }
                    })
                    .detach();
                    dashboard
                });
                cx.new(|cx| Root::new(view, window, cx))
            },
        );
        if let Err(error) = opened {
            *result.borrow_mut() = Some(error);
            cx.quit();
            return;
        }
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
    if let Some(error) = open_result.take() {
        return Err(error.into());
    }
    Ok(())
}

struct Dashboard {
    brand: Arc<RenderImage>,
    show_font_license: bool,
    worker: Worker,
    settings: settings::State,
    signals: Option<WindowSignals>,
    history: history::State,
    manage: manage::State,
    theme: AppTheme,
    days: u32,
    page: Page,
    fixture: bool,
    typography: bool,
    controls: Option<control_preview::State>,
    fixture_cleanup: bool,
    title_ready: bool,
    live: Option<Vec<LiveDevice>>,
    snapshot: Option<Arc<Snapshot>>,
    loading: bool,
    refresh_pending: bool,
    busy: bool,
    close_after_export: bool,
    status: Option<Result<String, String>>,
    confirmation: Option<Confirmation>,
}

impl Dashboard {
    fn standalone_preview(&self) -> bool {
        self.typography || self.controls.is_some()
    }

    fn refresh(&mut self) {
        if self.standalone_preview() {
            return;
        }
        if self.loading {
            self.refresh_pending = true;
        } else {
            match self.worker.load(self.days, self.page == Page::Manage) {
                Ok(()) => self.loading = true,
                Err(error) => self.status = Some(Err(error.to_string())),
            }
        }
    }

    fn request(&mut self, action: Action) {
        if !self.busy {
            match self.worker.send(action) {
                Ok(()) => {
                    self.status = None;
                    self.busy = true;
                }
                Err(error) => self.status = Some(Err(error.to_string())),
            }
        }
    }

    fn update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(signals) = &self.signals {
            let changed = signals.take_change();
            let live = signals.take_live(|| {});
            let pending: Vec<_> = signals.receive.try_iter().collect();
            if let Some(LiveUpdate(live)) = live {
                self.live = live;
            }
            if changed {
                self.refresh();
            }
            for signal in pending {
                match signal {
                    Signal::Activate => {
                        window.activate_window();
                        self.refresh();
                    }
                    Signal::Navigate(page) => {
                        window.activate_window();
                        self.navigate(page, window, cx);
                        self.refresh();
                    }
                    Signal::Shutdown => {
                        if self.can_close(window, cx) {
                            window.remove_window();
                            return;
                        }
                    }
                    Signal::Appearance(theme) => {
                        self.theme = theme;
                        self.sync_theme(window, cx);
                    }
                }
            }
        }
        while let Some((days, result)) = self.worker.snapshot() {
            self.loading = false;
            if days == self.days {
                match result {
                    Ok(snapshot) => {
                        self.history.install(&snapshot.data, self.live.as_deref());
                        self.snapshot = Some(Arc::new(snapshot));
                    }
                    Err(error) => self.status = Some(Err(error)),
                }
            }
            if std::mem::take(&mut self.refresh_pending) {
                self.refresh();
            }
        }
        if std::mem::take(&mut self.fixture_cleanup) {
            self.request(Action::PreviewCleanup(
                super::management::CleanupKind::OlderThan,
                7,
            ));
        }
        while let Some(result) = self.worker.poll() {
            self.busy = false;
            match result {
                Ok(Reply::Confirm(confirmation)) => self.confirmation = Some(confirmation),
                Ok(Reply::Done(message, refresh)) => {
                    self.status = message.map(Ok);
                    if refresh {
                        self.refresh();
                    }
                }
                Err(failure) => {
                    self.status = Some(Err(failure.message));
                    if failure.refresh {
                        self.refresh();
                    }
                }
            }
        }
        while let Some(result) = self.worker.exported() {
            self.history.exporting = false;
            self.status = Some(result);
        }
        self.poll_settings(window, cx);
        if !self.history.exporting
            && std::mem::take(&mut self.close_after_export)
            && self.can_close(window, cx)
        {
            window.remove_window();
        }
        cx.notify();
    }

    fn navigate(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == page || !self.intercept_settings(page, window, cx) {
            return;
        }
        self.set_page(page);
        self.sync_theme(window, cx);
        cx.notify();
    }

    fn set_page(&mut self, page: Page) {
        self.page = page;
        match page {
            Page::Manage => self.refresh(),
            Page::Settings => self.settings.load(),
            _ => {}
        }
    }

    fn sync_theme(&self, window: &mut Window, cx: &mut App) {
        let dark = self.dark(window);
        Theme::change(
            if dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            Some(window),
            cx,
        );
        let palette = Colors::new(dark);
        let theme = Theme::global_mut(cx);
        theme.font_family = UI_FONT_FAMILY.into();
        theme.colors.primary = palette.accent;
        theme.colors.popover = palette.canvas;
        theme.colors.popover_foreground = palette.text;
        theme.colors.switch = palette.border;
        theme.colors.switch_thumb = if dark {
            palette.canvas
        } else {
            palette.surface
        };
    }

    fn dark(&self, window: &Window) -> bool {
        let theme = if self.page == Page::Settings {
            self.settings.theme().unwrap_or(self.theme)
        } else {
            self.theme
        };
        match theme {
            AppTheme::Light => false,
            AppTheme::Dark => true,
            AppTheme::System => matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        }
    }
}

impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Colors::new(self.dark(window));
        if self.fixture
            && !self.title_ready
            && (self.standalone_preview() || self.snapshot.is_some() || self.status.is_some())
            && (self.page != Page::Settings || self.settings.ready())
            && !self.busy
        {
            self.title_ready = true;
            let page = if self.controls.is_some() {
                "Controls"
            } else if self.typography {
                "Typography"
            } else {
                match self.page {
                    Page::Settings => "Settings",
                    Page::About => "About",
                    _ => "Dashboard",
                }
            };
            window.set_window_title(&format!("Volty UI Preview — {page}"));
        }
        let root = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(palette.canvas)
            .text_color(palette.text)
            .font_family(UI_FONT_FAMILY)
            .text_size(px(13.));
        let more = cx.weak_entity();
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .pl_2()
            .border_b_1()
            .border_color(palette.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pl_2()
                    .pr_3()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(21.))
                    .child(img(self.brand.clone()).size(px(18.)))
                    .child("Volty"),
            )
            .when(!self.standalone_preview(), |header| {
                header.children(
                    [
                        (Page::History, "Battery history"),
                        (Page::Manage, "Manage data"),
                        (Page::Settings, "Settings"),
                    ]
                    .into_iter()
                    .filter(|(page, _)| page.is_available())
                    .map(|(page, label)| {
                        let active = self.page == page;
                        div()
                            .id(label)
                            .group("navigation-tab")
                            .relative()
                            .mx_1()
                            .h_full()
                            .child(
                                Button::new(label)
                                    .custom(
                                        ButtonCustomVariant::new(cx)
                                            .hover(palette.surface)
                                            .active(palette.raised),
                                    )
                                    .border_0()
                                    .rounded_none()
                                    .h_full()
                                    .px_2()
                                    .child(
                                        div()
                                            .id("label")
                                            .group_hover("navigation-tab", |label| {
                                                label.text_color(palette.text)
                                            })
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if active {
                                                palette.text
                                            } else {
                                                palette.muted
                                            })
                                            .child(label),
                                    )
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.navigate(page, window, cx);
                                    })),
                            )
                            .when(active, |tab| {
                                tab.child(
                                    div()
                                        .absolute()
                                        .bottom_0()
                                        .left_0()
                                        .right_0()
                                        .h(px(2.))
                                        .rounded_full()
                                        .bg(palette.accent),
                                )
                            })
                    }),
                )
            })
            .h(px(49.))
            .child(
                div()
                    .id("title-bar-drag")
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .when(!self.standalone_preview(), |header| {
                header.child(
                    button("header-more", "⋯", palette, false, true)
                        .tooltip("More options")
                        .mr_3()
                        .dropdown_menu_with_anchor(gpui::Corner::TopRight, move |menu, _, _| {
                            let dashboard = more.clone();
                            menu.item(PopupMenuItem::new("About Volty").on_click(
                                move |_, window, cx| {
                                    let _ = dashboard.update(cx, |this, cx| {
                                        this.navigate(Page::About, window, cx)
                                    });
                                },
                            ))
                            .item(PopupMenuItem::new("Help").on_click(|_, _, cx| {
                                cx.open_url("https://github.com/PhilippPolterauer/volty-rs#readme");
                            }))
                            .item(
                                PopupMenuItem::new("Logs").on_click(|_, _, cx| {
                                    if let Some(directory) =
                                        crate::logging::log_directory().filter(|path| path.is_dir())
                                    {
                                        cx.reveal_path(&directory);
                                    }
                                }),
                            )
                        }),
                )
            })
            .children(
                [
                    ("minimize", "\u{e921}", WindowControlArea::Min),
                    if window.is_maximized() {
                        ("restore", "\u{e923}", WindowControlArea::Max)
                    } else {
                        ("maximize", "\u{e922}", WindowControlArea::Max)
                    },
                    ("close", "\u{e8bb}", WindowControlArea::Close),
                ]
                .map(|(id, glyph, area)| window_control(id, glyph, area, palette)),
            );
        if self.typography {
            return root.child(header).child(typography(palette));
        }
        if let Some(controls) = &self.controls {
            return root
                .child(header)
                .child(controls.render(palette, window, cx));
        }
        let content = match self.page {
            Page::History => self.history_page(palette, window, cx),
            Page::Manage => self.manage_page(palette, window, cx),
            Page::Settings => self.settings_page(palette, window, cx),
            Page::About => about(palette, self.brand.clone(), self.show_font_license, cx),
        };
        root.child(header)
            .when_some(
                self.status
                    .as_ref()
                    .and_then(|status| status.as_ref().err()),
                |root, error| {
                    root.child(
                        div()
                            .px_4()
                            .py_1()
                            .text_color(palette.danger)
                            .child(error.clone()),
                    )
                },
            )
            .child(div().flex_1().min_h_0().child(content))
            .when_some(
                self.status.as_ref().and_then(|status| status.as_ref().ok()),
                |root, message| {
                    root.child(
                        panel(palette)
                            .absolute()
                            .right_4()
                            .bottom_4()
                            .when(self.page == Page::Settings, |toast| toast.bottom(px(60.)))
                            .max_w(px(400.))
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .shadow_md()
                            .child(left_accent(palette.accent))
                            .child(div().min_w_0().child(message.clone()))
                            .child(
                                button("dismiss-status", "×", palette, false, true)
                                    .h(px(28.))
                                    .px(px(10.))
                                    .tooltip("Dismiss message")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.status = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                },
            )
            .when(self.confirmation.is_some(), |root| {
                root.child(self.confirmation_view(palette, cx))
            })
    }
}

fn window_control(
    id: &'static str,
    glyph: &'static str,
    area: WindowControlArea,
    palette: Colors,
) -> impl IntoElement {
    let close = area == WindowControlArea::Close;
    div()
        .id(id)
        .window_control_area(area)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(46.))
        .h_full()
        .font_family("Segoe MDL2 Assets")
        .text_size(px(10.))
        .hover(move |style| {
            if close {
                style.bg(rgb(0xc42b1c)).text_color(rgb(0xffffff))
            } else {
                style.bg(palette.raised)
            }
        })
        .child(glyph)
}

#[derive(Clone, Copy, PartialEq)]
struct Colors {
    canvas: Hsla,
    surface: Hsla,
    raised: Hsla,
    border: Hsla,
    text: Hsla,
    muted: Hsla,
    accent: Hsla,
    danger: Hsla,
    dark: bool,
}

impl Colors {
    fn new(dark: bool) -> Self {
        let color = |[r, g, b]: [u8; 3]| rgb(u32::from_be_bytes([0, r, g, b])).into();
        let (canvas, surface, raised, border, text, muted, accent, danger) = if dark {
            (
                [22, 27, 36],
                [30, 37, 48],
                [37, 48, 60],
                [48, 59, 72],
                [237, 242, 248],
                [192, 203, 215],
                [73, 198, 228],
                [0xFF, 0x99, 0xA4],
            )
        } else {
            (
                [0xF3; 3],
                [0xFF; 3],
                [0xF8; 3],
                [0xD7; 3],
                [0x1A; 3],
                [68, 74, 81],
                [0x00, 0x63, 0x95],
                [0xA4, 0x26, 0x37],
            )
        };
        Self {
            canvas: color(canvas),
            surface: color(surface),
            raised: color(raised),
            border: color(border),
            text: color(text),
            muted: color(muted),
            accent: color(accent),
            danger: color(danger),
            dark,
        }
    }
}

fn button(
    id: impl Into<gpui::SharedString>,
    label: impl Into<gpui::SharedString>,
    p: Colors,
    selected: bool,
    enabled: bool,
) -> Button {
    Button::new(id.into())
        .disabled(!enabled)
        .px_3()
        .h(px(32.))
        .rounded_md()
        .border_1()
        .border_color(if selected && enabled {
            p.accent
        } else {
            p.border
        })
        .bg(p.raised)
        .text_color(if enabled {
            p.text
        } else {
            p.muted.opacity(0.55)
        })
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .child(label.into()),
        )
}

fn segmented(p: Colors) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1()
        .p_0p5()
        .rounded_md()
        .bg(p.canvas)
        .border_1()
        .border_color(p.border)
}

fn segment(
    id: impl Into<gpui::SharedString>,
    label: impl Into<gpui::SharedString>,
    p: Colors,
    selected: bool,
    enabled: bool,
) -> Button {
    button(id, label, p, selected, enabled)
        .border_0()
        .h(px(27.))
        .px_2()
        .bg(if selected { p.raised } else { p.canvas })
        .when(selected && enabled, |button| button.text_color(p.accent))
}

fn left_accent(color: Hsla) -> Div {
    div()
        .absolute()
        .left_0()
        .top_1()
        .bottom_1()
        .w(px(3.))
        .rounded_full()
        .bg(color)
}

fn panel(p: Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .bg(p.surface)
        .border_1()
        .border_color(p.border.opacity(0.6))
        .rounded_lg()
}

fn heading(label: impl Into<gpui::SharedString>, size: f32) -> Div {
    div()
        .text_size(px(size))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into())
}

fn caption(label: impl Into<gpui::SharedString>, p: Colors) -> Div {
    div()
        .text_size(px(12.))
        .text_color(p.muted)
        .child(label.into())
}

fn about(p: Colors, brand: Arc<RenderImage>, license: bool, cx: &mut Context<Dashboard>) -> Div {
    div().size_full().flex().justify_center().p_6().child(
        div().max_w(px(660.)).w_full().min_h_0().flex().flex_col().gap_3()
            .child(panel(p).p_4()
                .child(div().flex().items_center().gap_3()
                    .child(img(brand).size(px(40.)))
                    .child(div().child(heading("Volty", 27.))
                        .child(caption(concat!("Version ", env!("CARGO_PKG_VERSION")), p))))
                .child("Volty monitors the battery level of supported devices from the Windows system tray.")
                .child(div().flex().child(button("github", "Star on GitHub", p, false, true)
                    .on_click(|_, _, cx| cx.open_url("https://github.com/PhilippPolterauer/volty-rs")))))
            .child(panel(p).min_h_0().items_start()
                .child(button("font-license-toggle", if license { "▾ Inter font license" } else { "▸ Inter font license" }, p, false, true)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_font_license = !this.show_font_license;
                        cx.notify();
                    })))
                .when(license, |panel| panel.child(div().id("font-license").min_h_0().overflow_y_scroll()
                    .child(caption(include_str!("../../assets/fonts/Inter-OFL.txt"), p))))),
    )
}

fn typography(p: Colors) -> Div {
    let segoe = "Segoe UI";
    let variants = [
        (
            "A",
            segoe,
            "Previous · 12 px regular",
            12.,
            FontWeight::NORMAL,
            p.muted,
        ),
        (
            "B",
            segoe,
            "Higher contrast · 12 px regular",
            12.,
            FontWeight::NORMAL,
            p.text,
        ),
        (
            "C",
            segoe,
            "Heavier · 12 px semibold",
            12.,
            FontWeight::SEMIBOLD,
            p.muted,
        ),
        (
            "D",
            segoe,
            "Larger · 13 px regular",
            13.,
            FontWeight::NORMAL,
            p.muted,
        ),
        (
            "E",
            "Tahoma",
            "12 px regular",
            12.,
            FontWeight::NORMAL,
            p.muted,
        ),
        (
            "F",
            UI_FONT_FAMILY,
            "Current · 12 px regular",
            12.,
            FontWeight::NORMAL,
            p.muted,
        ),
        (
            "G",
            "Calibri",
            "12 px regular",
            12.,
            FontWeight::NORMAL,
            p.muted,
        ),
        (
            "H",
            "Inter",
            "12 px regular",
            12.,
            FontWeight::NORMAL,
            p.muted,
        ),
    ];
    div().flex_1().min_h_0().child(
        div()
            .id("typography-scroll")
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(heading("Typography comparison", 22.))
                    .children(variants.chunks(2).map(|row| {
                        div().flex().gap_3().children(row.iter().map(
                            |&(id, family, treatment, size, weight, color)| {
                                panel(p)
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(heading(format!("{id} · {family}"), 14.))
                                            .child(caption(treatment, p)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .font_family(family)
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_baseline()
                                                    .justify_between()
                                                    .child(heading("Battery trend", 17.))
                                                    .child(
                                                        heading("52%", 24.).text_color(p.accent),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .justify_between()
                                                    .text_color(color)
                                                    .text_size(px(size))
                                                    .font_weight(weight)
                                                    .children(["100%", "75%", "50%", "25%", "0%"]),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .justify_between()
                                                    .text_color(color)
                                                    .text_size(px(size))
                                                    .font_weight(weight)
                                                    .children([
                                                        "24 Nov", "26 Nov", "28 Nov", "30 Nov",
                                                    ]),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .justify_between()
                                                    .text_color(color)
                                                    .text_size(px(size))
                                                    .font_weight(weight)
                                                    .children([
                                                        "Studio headset",
                                                        "52% · Stale (26 Nov, 08:40)",
                                                    ]),
                                            ),
                                    )
                            },
                        ))
                    })),
            ),
    )
}
