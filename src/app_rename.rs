//! Renaming the selected photos: the dialog with its preview, and Undo.
use super::{photos_word, App};
use crate::icons::{self, Icon};
use crate::rename::{self, Item, Row, Rule};
use crate::theme;
use eframe::egui::{self, vec2, Align, Align2, Key, Layout, RichText, TextEdit};
use std::path::PathBuf;
use std::time::Instant;

/// Preview rows drawn; rows with a problem come first, so none hides below the cut.
const SHOWN: usize = 50;

pub struct Renaming {
    items: Vec<Item>,
    rule: Rule,
    rows: Vec<Row>,
    focus: bool,
    /// After a rename that did not fully work: what happened.
    report: Option<(usize, Vec<String>)>,
}

impl App {
    /// Work on other threads that reads or lists these files; renaming waits for it.
    fn rename_blocker(&self) -> Option<&'static str> {
        if self.scan_rx.is_some() {
            Some("looking for photos")
        } else if self.trashing.is_some() {
            Some("moving to the Trash")
        } else if self.exporting.is_some() {
            Some("exporting")
        } else if self.backup.progress().is_some() {
            Some("backing up")
        } else if self.takeout.running() {
            Some("importing")
        } else {
            None
        }
    }

    pub(super) fn ask_rename(&mut self) {
        let items: Vec<Item> = self
            .targets()
            .iter()
            .filter_map(|id| self.by_id.get(id))
            .map(|&i| {
                let p = &self.photos[i];
                Item { id: p.id, path: p.path.clone(), taken: p.taken.clone(), mtime: p.mtime }
            })
            .collect();
        let Some(first) = items.first() else { return };
        if let Some(what) = self.rename_blocker() {
            self.say(format!("Rename when Photoloft has finished {what}"));
            return;
        }
        let single = items.len() == 1;
        let pattern = if single {
            first.path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned())
        } else {
            "{date}_{n:3}".into()
        };
        let rule = Rule { pattern, start: 1, lower_ext: false, literal: single };
        let rows = rename::plan(&items, &rule);
        self.renaming = Some(Renaming { items, rule, rows, focus: true, report: None });
    }

    pub(super) fn rename_window(&mut self, ctx: &egui::Context) {
        let Some(d) = self.renaming.as_mut() else { return };
        let single = d.rule.literal;
        let (mut go, mut close) = (false, false);
        let before = d.rule.clone();
        let changes = d.rows.iter().filter(|r| r.changes()).count();
        let ready = changes > 0 && d.rows.iter().all(|r| r.problem.is_none());
        egui::Window::new("Rename")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(theme::dialog_frame())
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(if single { 380.0 } else { 560.0 });
                if let Some((done, errors)) = &d.report {
                    ui.label(RichText::new(format!("Renamed {}; some did not work", photos_word(*done))).size(17.0).strong());
                    ui.add_space(theme::S2);
                    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        for e in errors {
                            ui.add(egui::Label::new(RichText::new(e).color(theme::accent())).wrap());
                        }
                    });
                    ui.add_space(theme::S3);
                    close = icons::button_sized(ui, None, "Close", icons::Kind::Primary, 96.0).clicked();
                    return;
                }
                let title = if single { "Rename photo".into() } else { format!("Rename {}", photos_word(d.items.len())) };
                ui.label(RichText::new(title).size(17.0).strong());
                ui.add_space(theme::S2);
                let ext = d.items[0].path.extension().map_or_else(String::new, |e| format!(".{}", e.to_string_lossy()));
                ui.horizontal(|ui| {
                    let w = ui.available_width() - if single { 60.0 } else { 0.0 };
                    let field = ui.add(TextEdit::singleline(&mut d.rule.pattern).char_limit(200).desired_width(w));
                    if std::mem::take(&mut d.focus) {
                        field.request_focus();
                    }
                    if single {
                        ui.label(theme::muted(ext));
                    }
                });
                if single {
                    if let Some(why) = d.rows.first().and_then(|r| r.problem.as_ref()) {
                        ui.label(RichText::new(why).color(theme::accent()));
                    }
                } else {
                    ui.label(theme::muted("{name}  {date}  {time}  {n}  {n:3}  {folder}  ·  the extension is kept"));
                    ui.add_space(theme::S2);
                    ui.horizontal(|ui| {
                        ui.label("Start {n} at");
                        ui.add(egui::DragValue::new(&mut d.rule.start).range(0..=999_999));
                        ui.add_space(theme::S3);
                        ui.checkbox(&mut d.rule.lower_ext, "Lower-case extensions");
                    });
                    ui.add_space(theme::S2);
                    let mut order: Vec<&Row> = d.rows.iter().collect();
                    order.sort_by_key(|r| r.problem.is_none());
                    egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
                        egui::Grid::new("rename-preview").num_columns(3).spacing(vec2(10.0, 8.0)).min_col_width(16.0).max_col_width(260.0).show(ui, |ui| {
                            for r in order.iter().take(SHOWN) {
                                let old = r.old_name();
                                // Every cell top-aligned, so the old name sits on the new name's line.
                                ui.vertical(|ui| {
                                    ui.add(egui::Label::new(RichText::new(&old).color(theme::muted_color())).truncate()).on_hover_text(&old);
                                });
                                // A drawn arrow: the text fonts have no "→" (it would show as a box).
                                ui.vertical(|ui| {
                                    let (r, _) = ui.allocate_exact_size(egui::vec2(16.0, ui.text_style_height(&egui::TextStyle::Body)), egui::Sense::hover());
                                    icons::paint(ui.painter(), egui::Rect::from_center_size(r.center(), egui::vec2(14.0, 14.0)), Icon::ChevronRight, theme::muted_color());
                                });
                                ui.vertical(|ui| {
                                    ui.add(egui::Label::new(&r.to).truncate()).on_hover_text(&r.to);
                                    if let Some(why) = &r.problem {
                                        ui.add(egui::Label::new(RichText::new(why).size(11.5).color(theme::accent())).wrap());
                                    }
                                });
                                ui.end_row();
                            }
                        });
                    });
                    ui.add_space(theme::S2);
                    let bad = d.rows.iter().filter(|r| r.problem.is_some()).count();
                    let more = d.rows.len().saturating_sub(SHOWN);
                    let mut summary = format!("{} to rename", photos_word(changes));
                    if more > 0 {
                        summary += &format!(" · {more} more not listed");
                    }
                    if bad > 0 {
                        summary += &format!(" · {bad} with a problem");
                    }
                    ui.label(theme::muted(summary));
                }
                ui.add_space(theme::S3);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), icons::HIT), Layout::right_to_left(Align::Center), |ui| {
                    go = ui
                        .add_enabled_ui(ready, |ui| icons::button_sized(ui, Some(Icon::Rename), "Rename", icons::Kind::Primary, 120.0))
                        .inner
                        .clicked();
                    close = icons::button_sized(ui, None, "Cancel", icons::Kind::Secondary, 96.0).on_hover_text("Esc").clicked();
                });
            });
        let (enter, esc) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if d.rule != before {
            d.rows = rename::plan(&d.items, &d.rule);
            ctx.request_repaint();
        } else if d.report.is_none() && (go || (enter && ready)) {
            self.apply_rename();
            return;
        }
        if enter && !ready {
            d.focus = true; // nothing to do yet: stay in the box
        }
        if close || esc || (enter && d.report.is_some()) {
            self.renaming = None;
        }
    }

    fn apply_rename(&mut self) {
        if let Some(what) = self.rename_blocker() {
            self.renaming = None;
            self.say(format!("Rename when Photoloft has finished {what}"));
            return;
        }
        self.flush_caption();
        let Some(d) = self.renaming.as_mut() else { return };
        // Checked again against the disk as it is now.
        d.rows = rename::plan(&d.items, &d.rule);
        if d.rows.iter().any(|r| r.problem.is_some()) {
            return;
        }
        let (done, errors) = self.lib.apply_rename(&d.rows);
        let n = done.len();
        if errors.is_empty() {
            self.renaming = None;
        } else {
            d.report = Some((n, errors));
        }
        let was: Vec<(i64, PathBuf)> = done.iter().filter_map(|d| Some((d.id, d.moves.first()?.0.clone()))).collect();
        if n > 0 {
            self.renamed = Some((done, Instant::now()));
            self.rename_latest = true;
        }
        self.reload_renamed(was);
        self.note = format!("Renamed {}", photos_word(n));
    }

    /// Reloads after files changed names (`was`: each photo's path before). The pictures are the
    /// same, so what is drawn and cached for them stays.
    fn reload_renamed(&mut self, was: Vec<(i64, PathBuf)>) {
        let drawn: Vec<_> = was.iter().filter_map(|(id, _)| self.textures.remove_entry(id)).collect();
        self.reload();
        self.textures.extend(drawn);
        let cache = crate::paths::cache_dir().join("thumbs");
        for (id, old) in was {
            if let Some(p) = self.by_id.get(&id).map(|&i| &self.photos[i]) {
                if p.path != old {
                    crate::thumbs::renamed(&cache, &old, &p.path, p.mtime);
                }
            }
        }
    }

    /// Ctrl+Z or the button: the last rename's old names back.
    pub(super) fn undo_rename(&mut self) {
        if let Some(what) = self.rename_blocker() {
            self.say(format!("Undo the rename when Photoloft has finished {what}"));
            return;
        }
        let Some((done, _)) = self.renamed.take() else { return };
        self.flush_caption();
        let was: Vec<(i64, PathBuf)> = done.iter().filter_map(|d| Some((d.id, d.moves.first()?.1.clone()))).collect();
        // What could not go back is reported once, not tried again on every Ctrl+Z.
        let (back, _, errors) = self.lib.undo_rename(done);
        self.rename_latest = false;
        self.reload_renamed(was);
        self.say(match errors.first() {
            None => format!("Gave {} the old name{}", photos_word(back), if back == 1 { "" } else { "s" }),
            Some(e) => format!("Undid {back}; {} couldn't be undone ({e})", errors.len()),
        });
    }
}
