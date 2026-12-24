//! The Settings window, the choices it keeps in the library, and the update bar.
use super::{open_link, App};
use crate::icons::{self, Icon};
use crate::{paths, theme, update};
use eframe::egui::{self, vec2, Align, Align2, Frame, Key, Layout, Margin, Rect, RichText, Sense};
use std::sync::mpsc::{Receiver, TryRecvError};

const WIDTH: f32 = 420.0;
const CELL: std::ops::RangeInclusive<f32> = 110.0..=300.0;

/// Which view Photoloft opens in.
#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum StartIn {
    #[default]
    LastView,
    AllPhotos,
    Timeline,
}

impl StartIn {
    fn key(self) -> &'static str {
        match self {
            StartIn::LastView => "last",
            StartIn::AllPhotos => "all",
            StartIn::Timeline => "timeline",
        }
    }
    fn from_key(k: &str) -> Self {
        match k {
            "all" => StartIn::AllPhotos,
            "timeline" => StartIn::Timeline,
            _ => StartIn::LastView,
        }
    }
}

#[derive(Default)]
pub(super) struct Prefs {
    pub theme: theme::Choice,
    start_in: StartIn,
    /// Thumbnail size at start.
    cell: f32,
    pub confirm_trash: bool,
    check_updates: bool,
    last_check: i64,
    /// The newest release seen, and the one "Later" was pressed on.
    latest: String,
    dismissed: String,
    checking: Option<Receiver<Option<String>>>,
}

impl App {
    pub(super) fn load_prefs(&mut self) {
        let get = |key: &str| self.lib.setting(key).unwrap_or_default();
        let prefs = Prefs {
            theme: theme::Choice::from_key(&get("theme")),
            start_in: StartIn::from_key(&get("start_in")),
            cell: get("thumb_size").parse().ok().filter(|v| CELL.contains(v)).unwrap_or(self.cell),
            confirm_trash: get("confirm_trash") != "0",
            check_updates: get("check_updates") != "0",
            last_check: get("update_last_check").parse().unwrap_or(0),
            latest: get("update_latest"),
            dismissed: get("update_dismissed"),
            checking: None,
        };
        self.cell = prefs.cell;
        match prefs.start_in {
            StartIn::LastView => {}
            StartIn::AllPhotos => self.timeline = false,
            StartIn::Timeline => self.timeline = true,
        }
        self.prefs = prefs;
    }

    /// Once per frame, before anything is drawn. Photo viewing is always dark.
    pub(super) fn apply_theme(&mut self, ui: &mut egui::Ui) {
        let viewing = self.slideshow.is_some() || self.viewer.is_some() || self.compare.is_some();
        let choice = if viewing { theme::Choice::Dark } else { self.prefs.theme };
        if theme::show(ui.ctx(), choice) {
            ui.ctx().request_repaint();
        }
        // This frame's root was made before the choice: give it the current style.
        ui.set_style(ui.ctx().global_style());
        let typing = ui.memory(|m| m.focused().is_some());
        let dialog = self.confirm_trash.is_some()
            || self.export_dialog.is_some()
            || self.confirm_delete_album.is_some()
            || self.marks.confirm_delete.is_some()
            || self.renaming.is_some()
            || self.backup.open
            || self.takeout.open
            || self.dupes.open
            || self.show_folders
            || self.show_about;
        if !viewing && !typing && !dialog && ui.input(|i| i.modifiers.command && i.key_pressed(Key::Comma)) {
            self.show_settings = !self.show_settings;
        }
    }

    /// Starts the daily look when due, and takes its answer. Never schedules a repaint itself.
    pub(super) fn poll_update(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.prefs.checking {
            match rx.try_recv() {
                Ok(found) => {
                    if let Some(version) = found {
                        self.lib.set_setting("update_latest", &version);
                        self.prefs.latest = version;
                        ctx.request_repaint();
                    }
                    self.prefs.checking = None;
                }
                Err(TryRecvError::Disconnected) => self.prefs.checking = None,
                Err(TryRecvError::Empty) => {}
            }
            return;
        }
        let now = update::now();
        if !self.prefs.check_updates || self.shot.is_some() || !update::due(now, self.prefs.last_check) {
            return;
        }
        // Noted before the answer: a failed look also waits until tomorrow.
        self.prefs.last_check = now;
        self.lib.set_setting("update_last_check", &now.to_string());
        let wake = ctx.clone();
        self.prefs.checking = Some(update::check(move || wake.request_repaint()));
    }

    /// The slim bar above the grid when a newer release is out.
    pub(super) fn update_bar(&mut self, ui: &mut egui::Ui) {
        let latest = &self.prefs.latest;
        if !self.prefs.check_updates || *latest == self.prefs.dismissed || !update::newer(latest, env!("CARGO_PKG_VERSION")) {
            return;
        }
        let text = format!("Photoloft {latest} is available");
        let mut later = false;
        egui::Panel::top("update")
            .frame(Frame::new().fill(theme::selected()).inner_margin(Margin::symmetric(16, 4)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(text).color(theme::text()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        later = icons::button(ui, None, "Later", icons::Kind::Ghost).on_hover_text("Hide until the next version").clicked();
                        if icons::primary_button(ui, None, "Update now").clicked() {
                            open_link(update::INSTALL_PAGE);
                        }
                    });
                });
            });
        if later {
            self.prefs.dismissed = self.prefs.latest.clone();
            self.lib.set_setting("update_dismissed", &self.prefs.dismissed);
        }
    }

    /// Shown in Settings and in About.
    pub(super) fn update_toggle(&mut self, ui: &mut egui::Ui) {
        let tip = "Once a day, asks GitHub for the latest version. Nothing about your photos is sent.";
        if ui.checkbox(&mut self.prefs.check_updates, "Check for updates daily").on_hover_text(tip).changed() {
            self.lib.set_setting("check_updates", if self.prefs.check_updates { "1" } else { "0" });
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = true;
        let height = (ctx.content_rect().height() - 140.0).max(200.0);
        egui::Window::new("Settings")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(theme::dialog_frame())
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(WIDTH);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(22.0, icons::HIT), Sense::hover());
                    icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(20.0, 20.0)), Icon::Sun, theme::accent());
                    ui.label(RichText::new("Settings").size(18.0).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icons::icon_button(ui, Icon::Close, "Close (Esc)").clicked() {
                            open = false;
                        }
                    });
                });
                egui::ScrollArea::vertical().max_height(height).show(ui, |ui| self.settings_rows(ui));
            });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            open = false;
        }
        self.show_settings = open;
    }

    fn settings_rows(&mut self, ui: &mut egui::Ui) {
        heading(ui, "Appearance");
        ui.horizontal(|ui| {
            for choice in theme::Choice::ALL {
                if pick(ui, choice.label(), self.prefs.theme == choice) {
                    self.prefs.theme = choice;
                    self.lib.set_setting("theme", choice.key());
                    ui.ctx().request_repaint();
                }
            }
        });
        ui.label(theme::muted("The viewer, compare and slideshow are always dark."));

        heading(ui, "Library");
        ui.label("Thumbnail size");
        let slider = egui::Slider::new(&mut self.cell, CELL).show_value(false).handle_shape(egui::style::HandleShape::Circle);
        if ui.add(slider).changed() {
            self.prefs.cell = self.cell;
            self.lib.set_setting("thumb_size", &format!("{:.0}", self.cell));
        }
        ui.add_space(theme::S1);
        ui.label("Start in");
        ui.horizontal(|ui| {
            for (start, label) in [(StartIn::LastView, "Last view"), (StartIn::AllPhotos, "All photos"), (StartIn::Timeline, "Timeline")] {
                if pick(ui, label, self.prefs.start_in == start) {
                    self.prefs.start_in = start;
                    self.lib.set_setting("start_in", start.key());
                }
            }
        });
        ui.add_space(theme::S1);
        if ui.checkbox(&mut self.prefs.confirm_trash, "Ask before moving more than 10 photos to the Trash").changed() {
            self.lib.set_setting("confirm_trash", if self.prefs.confirm_trash { "1" } else { "0" });
        }
        ui.add_space(theme::S1);
        let tip = "Where Photoloft keeps its index. Your photos stay where they are.";
        if icons::button(ui, Some(Icon::FolderOpen), "Open library folder", icons::Kind::Secondary).on_hover_text(tip).clicked() {
            open_link(&paths::data_dir().to_string_lossy());
        }

        heading(ui, "Updates");
        self.update_toggle(ui);
        ui.label(theme::muted(format!("This is version {}.", env!("CARGO_PKG_VERSION"))));
    }
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(theme::S3);
    ui.label(theme::section(text));
    ui.add_space(theme::S1);
}

/// One option in a row of choices.
fn pick(ui: &mut egui::Ui, label: &str, on: bool) -> bool {
    let kind = if on { icons::Kind::Toggled } else { icons::Kind::Secondary };
    icons::button_sized(ui, None, label, kind, 96.0).clicked()
}
