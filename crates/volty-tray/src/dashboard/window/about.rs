use eframe::egui::{self, Align, Color32, Layout, ScrollArea, Ui};

use super::{
    super::design::{heading, metadata},
    assets::Icon,
    card, settings, GAP,
};

const GITHUB_URL: &str = "https://github.com/PhilippPolterauer/volty-rs";
const INTER_LICENSE: &str = include_str!("../../../assets/fonts/Inter-OFL.txt");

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
                        ui.label(heading("About Volty", 27.0));
                        ui.add_space(4.0);
                        card(ui, |ui| {
                            ui.horizontal(|ui| {
                                Icon::Brand.show(ui, 48.0, Color32::WHITE);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.label(heading("Volty", 20.0));
                                    ui.label(metadata(concat!("Version ", env!("CARGO_PKG_VERSION"))));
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
                            ui.collapsing(metadata("Inter font license"), |ui| {
                                ui.label(INTER_LICENSE);
                            });
                        });
                    },
                );
            });
        });
}
