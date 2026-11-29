use eframe::egui::{self, Align, Color32, Layout, RichText, ScrollArea, Ui};

use super::{analytics::heading, assets::Icon, card, settings, GAP};

const GITHUB_URL: &str = "https://github.com/PhilippPolterauer/volty-rs";

pub(super) fn show(ui: &mut Ui) {
    ScrollArea::vertical()
        .id_salt("about")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            let available = ui.available_width();
            let width = (available - 40.0).min(720.0);
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                ui.add_space(28.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(width, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing.y = GAP as f32;
                        ui.label(heading(ui, "About Volty", 27.0));
                        ui.add_space(4.0);
                        card(ui, |ui| {
                            ui.horizontal(|ui| {
                                Icon::Brand.show(ui, 48.0, Color32::WHITE);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.label(heading(ui, "Volty", 20.0));
                                    ui.label(
                                        RichText::new(concat!("Version ", env!("CARGO_PKG_VERSION")))
                                            .weak(),
                                    );
                                });
                            });
                            ui.label("Volty monitors the battery level of supported devices from the Windows system tray.");
                            ui.separator();
                            settings::responsive_row(
                                ui,
                                "GitHub",
                                "Browse the source, releases, and issues.",
                                120.0,
                                |ui| { ui.hyperlink_to("Star on GitHub", GITHUB_URL); },
                            );
                        });
                    },
                );
            });
        });
}
