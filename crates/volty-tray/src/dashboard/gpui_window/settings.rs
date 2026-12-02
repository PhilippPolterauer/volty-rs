use std::{io, sync::Arc};

use gpui::{
    div, img, point, prelude::*, px, rgb, Context, Div, Entity, Pixels, PromptLevel, RenderImage,
    ScrollHandle, Subscription, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    scroll::{Scrollbar, ScrollbarShow},
};

use crate::{
    config::{AppTheme, BatteryColorMap},
    state::{TrayIconStyle, TrayIconTheme},
};

use super::controls::{button_style, toggle};
use super::{
    button, caption, heading, panel, segment, segmented, snap_stroke_width,
    tokens::{ACCENT_WIDTH, BORDER_WIDTH, CONTROL_RADIUS, SECTION_GAP},
    typography, Colors, Dashboard, DashboardBackend, Heading, Page, SettingsPreview,
};
use crate::dashboard::{
    management::SettingsData,
    model::DashboardInventoryDevice,
    window::settings::{Action, Draft, Reply, Worker},
};

#[derive(Clone, Copy)]
enum Destination {
    Page(Page),
    Close,
}

const SETTINGS_SECTIONS: [&str; 5] = [
    "Battery alerts",
    "Appearance & tray",
    "Battery colors",
    "Windows startup",
    "About",
];
const ABOUT_SECTION: usize = SETTINGS_SECTIONS.len() - 1;

pub(super) struct State {
    worker: Worker,
    original: Option<Draft>,
    draft: Option<Draft>,
    inputs: Option<[Entity<InputState>; 7]>,
    input_subscriptions: Vec<Subscription>,
    inventory: Vec<DashboardInventoryDevice>,
    loading: bool,
    loaded: bool,
    saving: bool,
    testing: bool,
    prompting: bool,
    invalid_fixture: bool,
    after_save: Option<Destination>,
    icon_preview: Option<(IconKey, [Option<Arc<RenderImage>>; 2])>,
    icon_level: u8,
    scroll: ScrollHandle,
    category: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct IconKey {
    colors: BatteryColorMap,
    level: u8,
    theme: TrayIconTheme,
    style: TrayIconStyle,
    show_percentage: bool,
    size: u32,
}

impl State {
    pub(super) fn open_about(&mut self) {
        self.show_category(ABOUT_SECTION);
    }

    pub(super) fn is_about(&self) -> bool {
        self.category == ABOUT_SECTION
    }

    fn show_category(&mut self, category: usize) {
        self.category = category;
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    pub(super) fn new(
        wake: impl Fn() + Send + 'static,
        backend: Arc<DashboardBackend>,
        invalid_fixture: bool,
        preview_section: Option<SettingsPreview>,
    ) -> io::Result<Self> {
        Ok(Self {
            worker: Worker::start(wake, backend)?,
            original: None,
            draft: None,
            inputs: None,
            input_subscriptions: Vec::new(),
            inventory: Vec::new(),
            loading: false,
            loaded: false,
            saving: false,
            testing: false,
            prompting: false,
            invalid_fixture,
            after_save: None,
            icon_preview: None,
            icon_level: 52,
            scroll: ScrollHandle::new(),
            category: match preview_section {
                None => 0,
                Some(SettingsPreview::Appearance) => 1,
                Some(SettingsPreview::BatteryColors) => 2,
                Some(SettingsPreview::Startup) => 3,
            },
        })
    }

    pub(super) fn load(&mut self) {
        if !self.loaded && !self.loading {
            self.loading = self.worker.actions.send(Action::Load).is_ok();
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.loaded
    }

    pub(super) fn theme(&self) -> Option<AppTheme> {
        self.draft.as_ref().map(Draft::theme)
    }

    fn install(&mut self, data: SettingsData, window: &mut Window, cx: &mut Context<Dashboard>) {
        self.inventory = data.inventory;
        self.original = data.settings.map(Draft::new);
        self.reset(window, cx);
        if std::mem::take(&mut self.invalid_fixture) {
            if let Some(inputs) = &self.inputs {
                inputs[0].update(cx, |input, cx| input.set_value("120", window, cx));
            }
        }
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Dashboard>) {
        self.draft.clone_from(&self.original);
        self.input_subscriptions.clear();
        self.inputs = self.draft.as_ref().map(|draft| {
            let values = [
                &draft.thresholds,
                &draft.repeat,
                &draft.red_at,
                &draft.yellow_at,
                &draft.preferences.battery_color_red,
                &draft.preferences.battery_color_yellow,
                &draft.preferences.battery_color_green,
            ];
            values.map(|value| {
                let input = cx.new(|cx| {
                    let mut input = InputState::new(window, cx);
                    input.set_value(value.clone(), window, cx);
                    input
                });
                self.input_subscriptions
                    .push(cx.subscribe(&input, |_, _, event, cx| {
                        if matches!(event, InputEvent::Change) {
                            cx.notify();
                        }
                    }));
                input
            })
        });
    }

    fn edit(&self, cx: &gpui::App) -> Option<Draft> {
        let mut draft = self.draft.clone()?;
        let inputs = self.inputs.as_ref()?;
        let [thresholds, repeat, red_at, yellow_at, red, yellow, green] = inputs
            .each_ref()
            .map(|input| input.read(cx).value().to_string());
        draft.thresholds = thresholds;
        draft.repeat = repeat;
        draft.red_at = red_at;
        draft.yellow_at = yellow_at;
        draft.preferences.battery_color_red = red;
        draft.preferences.battery_color_yellow = yellow;
        draft.preferences.battery_color_green = green;
        Some(draft)
    }

    fn dirty(&self, cx: &gpui::App) -> bool {
        self.edit(cx) != self.original
    }

    fn icons(&mut self, edit: &Draft, window: &mut Window) -> [Option<Arc<RenderImage>>; 2] {
        let prefs = &edit.preferences;
        let Ok(colors) = edit.colors() else {
            return Default::default();
        };
        let key = IconKey {
            colors,
            level: self.icon_level,
            theme: TrayIconTheme::parse(&prefs.tray_icon_theme).unwrap_or_default(),
            style: TrayIconStyle::parse(&prefs.tray_icon_style).unwrap_or_default(),
            show_percentage: prefs.show_percentage_in_battery_icon,
            size: if window.scale_factor() > 1. { 32 } else { 16 },
        };
        if let Some((previous, images)) = self.icon_preview.take() {
            if previous == key {
                self.icon_preview = Some((key, images.clone()));
                return images;
            }
            for image in images.into_iter().flatten() {
                let _ = window.drop_image(image);
            }
        }
        let images = [TrayIconTheme::Dark, TrayIconTheme::Light].map(|sample| {
            let theme = if key.theme == TrayIconTheme::System {
                sample
            } else {
                key.theme
            };
            let mut bytes = crate::tray::render_settings_preview(
                key.level,
                key.size,
                key.colors,
                theme,
                key.style,
                key.show_percentage,
            )
            .ok()?;
            for pixel in bytes.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            let image = image::RgbaImage::from_raw(key.size, key.size, bytes)?;
            Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
        });
        self.icon_preview = Some((key, images.clone()));
        images
    }
}

impl Dashboard {
    pub(super) fn poll_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Ok(reply) = self.settings.worker.replies.try_recv() {
            match reply {
                Reply::Loaded(result) => {
                    self.settings.loading = false;
                    self.settings.loaded = true;
                    match result {
                        Ok(data) => self.settings.install(data, window, cx),
                        Err(error) => self.status = Some(Err(error)),
                    }
                }
                Reply::Saved(result) => {
                    self.settings.saving = false;
                    let destination = self.settings.after_save.take();
                    match result {
                        Ok(data) => {
                            self.settings.install(data, window, cx);
                            self.theme = self.settings.theme().unwrap_or(self.theme);
                            self.refresh();
                            if let Some(destination) = destination {
                                self.leave_settings(destination, window, cx);
                            }
                        }
                        Err(error) => self.status = Some(Err(error)),
                    }
                }
                Reply::SaveFailed { error, stored } => {
                    self.settings.saving = false;
                    self.settings.after_save = None;
                    if let Some(stored) = stored {
                        self.settings.original = stored.settings.map(Draft::new);
                        self.settings.inventory = stored.inventory;
                    }
                    self.status = Some(Err(error));
                }
                Reply::Tested(result) => {
                    self.settings.testing = false;
                    self.status = Some(result.map(|()| "Test notification sent.".into()));
                }
            }
            self.sync_theme(window, cx);
        }
    }

    fn save_settings(&mut self, destination: Option<Destination>, cx: &mut Context<Self>) {
        if self.settings.saving || !self.settings.dirty(cx) {
            return;
        }
        let Some((edit, original)) = self.settings.edit(cx).zip(self.settings.original.as_ref())
        else {
            return;
        };
        if edit.preferences.config_error.is_some() {
            return;
        }
        match edit.update(original) {
            Ok(update) => match self
                .settings
                .worker
                .actions
                .send(Action::Save(Box::new(update)))
            {
                Ok(()) => {
                    self.settings.saving = true;
                    self.settings.after_save = destination;
                    self.status = None;
                }
                Err(error) => self.status = Some(Err(error.to_string())),
            },
            Err(error) => self.status = Some(Err(error.into())),
        }
        cx.notify();
    }

    pub(super) fn intercept_settings(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.can_leave(Destination::Page(page), window, cx)
    }

    pub(super) fn can_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.history.exporting {
            self.close_after_export = true;
            return false;
        }
        self.can_leave(Destination::Close, window, cx)
    }

    fn can_leave(
        &mut self,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.page != Page::Settings {
            return true;
        }
        if self.settings.saving || self.settings.prompting {
            return false;
        }
        if !self.settings.dirty(cx) {
            return true;
        }
        self.settings.prompting = true;
        let answer = window.prompt(
            PromptLevel::Warning,
            "Unsaved settings",
            Some("Save your changes before leaving Settings?"),
            &["Save", "Discard", "Keep editing"],
            cx,
        );
        cx.spawn_in(window, async move |weak, cx| {
            let choice = answer.await;
            let _ = cx.update(|window, cx| {
                weak.update(cx, |this, cx| {
                    this.settings.prompting = false;
                    match choice {
                        Ok(0) => this.save_settings(Some(destination), cx),
                        Ok(1) => {
                            this.settings.reset(window, cx);
                            this.leave_settings(destination, window, cx);
                        }
                        _ => {}
                    }
                })
            });
        })
        .detach();
        false
    }

    fn leave_settings(
        &mut self,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match destination {
            Destination::Page(page) => {
                self.set_page(page);
                self.sync_theme(window, cx);
                cx.notify();
            }
            Destination::Close => window.remove_window(),
        }
    }

    pub(super) fn settings_page(
        &mut self,
        p: Colors,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let rule_width = snap_stroke_width(BORDER_WIDTH, window.scale_factor());
        if self.settings.is_about() {
            let about = super::about(p, self.brand.clone(), self.show_font_license, cx);
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.settings_body(p, about, rule_width, cx));
        }
        let Some(edit) = self.settings.edit(cx) else {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.settings_body(
                    p,
                    caption(
                        if self.settings.loading {
                            "Loading settings…"
                        } else {
                            "Settings are unavailable."
                        },
                        p,
                    ),
                    rule_width,
                    cx,
                ));
        };
        let icons = self.settings.icons(&edit, window);
        let sample_level = self.settings.icon_level;
        let draft = self.settings.draft.as_ref().unwrap();
        let inputs = self.settings.inputs.as_ref().unwrap();
        let model = &draft.preferences;
        let enabled = self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.data.management_allowed)
            && model.config_error.is_none()
            && !self.settings.saving;
        let input = |index: usize| {
            Input::new(&inputs[index])
                .disabled(!enabled)
                .w(px(180.))
                .when(enabled, |input| input.bg(p.canvas))
        };
        let idle = enabled && !self.settings.testing;
        let dirty = self.settings.dirty(cx);
        let invalid = self
            .settings
            .edit(cx)
            .zip(self.settings.original.as_ref())
            .and_then(|(edit, original)| edit.update(original).err());
        let notifications = panel(p)
            .gap_1()
            .child(heading("Battery alerts", Heading::Section))
            .child(row("Low-battery notifications", p).child(
                toggle("notify", model.notifications_enabled, enabled, p, cx).on_click(
                    cx.listener(move |this, _, _, cx| {
                        if enabled {
                            let draft = this.settings.draft.as_mut().unwrap();
                            draft.preferences.notifications_enabled =
                                !draft.preferences.notifications_enabled;
                            cx.notify();
                        }
                    }),
                ),
            ))
            .child(row("Alert thresholds (%)", p).child(input(0)))
            .child(row("Repeat interval (minutes)", p).child(input(1)))
            .child(row("Test notification", p).child(
                button("test", "Send test", p, false, idle, cx).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if idle {
                            this.settings.testing =
                                this.settings.worker.actions.send(Action::Test).is_ok();
                            cx.notify();
                        }
                    },
                )),
            ));
        let appearance = panel(p)
            .child(heading("Appearance & tray", Heading::Section))
            .child(options(
                "App theme",
                model.app_theme.as_str(),
                &[
                    ("system", "Match Windows"),
                    ("light", "Light"),
                    ("dark", "Dark"),
                ],
                p,
                enabled,
                cx,
                |d, value| d.preferences.app_theme = value.into(),
            ))
            .child(options(
                "Icon contents",
                model.tray_icon_style.as_str(),
                &[("battery", "Battery level"), ("percentage", "Percentage")],
                p,
                enabled,
                cx,
                |d, value| d.preferences.tray_icon_style = value.into(),
            ))
            .child(options(
                "Tray icon theme",
                model.tray_icon_theme.as_str(),
                &[
                    ("system", "Match Windows"),
                    ("light", "Light"),
                    ("dark", "Dark"),
                ],
                p,
                enabled,
                cx,
                |d, value| d.preferences.tray_icon_theme = value.into(),
            ))
            .child(
                row("Percentage inside battery icon", p).child(
                    toggle(
                        "icon-percent",
                        model.show_percentage_in_battery_icon,
                        enabled,
                        p,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if enabled {
                            let prefs = &mut this.settings.draft.as_mut().unwrap().preferences;
                            prefs.show_percentage_in_battery_icon =
                                !prefs.show_percentage_in_battery_icon;
                            cx.notify();
                        }
                    })),
                ),
            )
            .child(
                row("Tray battery", p).child(
                    segmented(p)
                        .justify_end()
                        .child(
                            segment(
                                "pin-auto",
                                "Automatic",
                                p,
                                model.pinned_device.is_none(),
                                enabled,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if enabled {
                                        this.settings
                                            .draft
                                            .as_mut()
                                            .unwrap()
                                            .preferences
                                            .pinned_device = None;
                                        cx.notify();
                                    }
                                },
                            )),
                        )
                        .children(self.settings.inventory.iter().map(|device| {
                            let identity = device.identity.clone();
                            segment(
                                format!("pin-{identity}"),
                                device.name.clone(),
                                p,
                                model.pinned_device.as_ref() == Some(&identity),
                                enabled,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if enabled {
                                        this.settings
                                            .draft
                                            .as_mut()
                                            .unwrap()
                                            .preferences
                                            .pinned_device = Some(identity.clone());
                                        cx.notify();
                                    }
                                },
                            ))
                        })),
                ),
            )
            .child(row("Live tray preview", p).child(tray_preview(icons.clone())));
        let colors = panel(p)
            .child(heading("Battery color map", Heading::Section))
            .when_some(edit.colors().ok(), |panel, map| {
                panel
                    .child(
                        div()
                            .flex()
                            .h(px(10.))
                            .rounded_md()
                            .overflow_hidden()
                            .children((0..=100).map(|level| {
                                let [r, g, b] = map.color_for(level);
                                div()
                                    .h_full()
                                    .flex_1()
                                    .bg(rgb(u32::from_be_bytes([0, r, g, b])))
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .child(caption("0%", p))
                            .child(caption(
                                format!(
                                    "Red ≤ {}% · Yellow ≤ {}%",
                                    map.red_max_percent, map.yellow_max_percent
                                ),
                                p,
                            ))
                            .child(caption("100%", p)),
                    )
            })
            .children(
                [
                    "Red maximum (%)",
                    "Yellow maximum (%)",
                    "Red color (hex)",
                    "Yellow color (hex)",
                    "Green color (hex)",
                ]
                .into_iter()
                .enumerate()
                .map(|(index, label)| row(label, p).child(input(index + 2))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(caption("Preview level", p))
                    .child(segmented(p).children([10, 25, 52, 80, 100].map(|level| {
                        segment(
                            format!("icon-level-{level}"),
                            format!("{level}%"),
                            p,
                            sample_level == level,
                            true,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings.icon_level = level;
                            cx.notify();
                        }))
                    })))
                    .child(tray_preview(icons.clone())),
            );
        let startup = panel(p)
            .child(heading("Windows startup", Heading::Section))
            .child(
                row("Start Volty on sign-in", p).child(
                    toggle(
                        "startup",
                        model.start_on_boot == Some(true),
                        enabled && model.start_on_boot.is_some(),
                        p,
                        cx,
                    )
                    .when(model.start_on_boot.is_none(), |toggle| {
                        toggle.child(caption("Unavailable", p))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if enabled {
                            let value = &mut this
                                .settings
                                .draft
                                .as_mut()
                                .unwrap()
                                .preferences
                                .start_on_boot;
                            *value = value.map(|value| !value);
                            cx.notify();
                        }
                    })),
                ),
            )
            .when_some(model.startup_error.as_ref(), |view, error| {
                view.child(div().text_color(p.danger).child(error.clone()))
            });
        let category = self.settings.category;
        let sections = [notifications, appearance, colors, startup];
        let section = div()
            .flex()
            .flex_col()
            .gap(SECTION_GAP)
            .when_some(model.config_error.as_ref(), |div, error| {
                div.child(error_text(error.clone(), p))
            })
            .children(sections.into_iter().nth(category));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.settings_body(p, section, rule_width, cx))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .px_6()
                    .py_2()
                    .border_t(rule_width)
                    .border_color(p.border)
                    .when_some(invalid, |bar, error| bar.child(error_text(error, p)))
                    .child(
                        button("discard", "Discard changes", p, false, dirty && enabled, cx)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if dirty && enabled {
                                    this.settings.reset(window, cx);
                                    this.sync_theme(window, cx);
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        button(
                            "save",
                            if self.settings.saving {
                                "Saving…"
                            } else {
                                "Save changes"
                            },
                            p,
                            true,
                            dirty && enabled && invalid.is_none(),
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if enabled {
                                this.save_settings(None, cx);
                            }
                        })),
                    ),
            )
    }

    fn settings_body(
        &self,
        p: Colors,
        content: Div,
        rule_width: Pixels,
        cx: &mut Context<Self>,
    ) -> Div {
        let category = self.settings.category;
        let categories = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .w(px(155.))
            .flex_none()
            .border_r(rule_width)
            .border_color(p.border)
            .child(heading("Settings", Heading::Page).px_1().pb_2())
            .children(
                SETTINGS_SECTIONS
                    .into_iter()
                    .enumerate()
                    .map(|(index, title)| {
                        let active = category == index;
                        let fill = if active { p.raised } else { p.canvas };
                        let border = if active {
                            p.accent
                        } else {
                            p.border.opacity(0.)
                        };
                        let text = if active { p.text } else { p.muted };
                        Button::new(("settings-category", index))
                            .custom(button_style(p, cx, fill, border, text))
                            .h(px(34.))
                            .w_full()
                            .justify_start()
                            .pl(px(9.))
                            .border_0()
                            .border_l(ACCENT_WIDTH)
                            .rounded(CONTROL_RADIUS)
                            .rounded(px(6.))
                            .focus(move |style| style.border_color(p.accent))
                            .child(caption(title, p).text_color(text))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings.show_category(index);
                                cx.notify();
                            }))
                    }),
            );
        div().flex().flex_1().min_h_0().child(categories).child(
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .relative()
                .child(
                    div()
                        .id("settings-scroll")
                        .track_scroll(&self.settings.scroll)
                        .size_full()
                        .overflow_y_scroll()
                        .p_4()
                        .child(content.max_w(px(640.))),
                )
                .child(
                    div().absolute().inset_0().child(
                        Scrollbar::vertical(&self.settings.scroll)
                            .scrollbar_show(ScrollbarShow::Always),
                    ),
                ),
        )
    }
}

fn tray_preview(icons: [Option<Arc<RenderImage>>; 2]) -> Div {
    div().flex().flex_wrap().gap_2().children(
        icons
            .into_iter()
            .zip([
                ("Dark taskbar", 0x1d2128, 0xffffff),
                ("Light taskbar", 0xe3e7ed, 0x1e1e1e),
            ])
            .filter_map(|(icon, (label, background, text))| {
                icon.map(|icon| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded_md()
                        .px_2()
                        .h(px(30.))
                        .bg(rgb(background))
                        .text_color(rgb(text))
                        .text_size(typography::SMALL)
                        .child(label)
                        .child(img(icon).size(px(21.)))
                })
            }),
    )
}

fn row(label: &'static str, p: Colors) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .min_h(px(32.))
        .child(caption(label, p))
}

fn options(
    label: &'static str,
    current: &str,
    options: &[(&'static str, &'static str)],
    p: Colors,
    enabled: bool,
    cx: &mut Context<Dashboard>,
    edit: fn(&mut Draft, &'static str),
) -> Div {
    row(label, p).child(segmented(p).justify_end().children(options.iter().map(
        |&(value, choice)| {
            segment(
                format!("{label}-{value}"),
                choice,
                p,
                current == value,
                enabled,
                cx,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if enabled {
                    edit(this.settings.draft.as_mut().unwrap(), value);
                    this.sync_theme(window, cx);
                    cx.notify();
                }
            }))
        },
    )))
}

fn error_text(message: impl Into<gpui::SharedString>, p: Colors) -> Div {
    div().text_color(p.danger).child(message.into())
}
