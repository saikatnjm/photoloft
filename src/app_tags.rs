//! The ratings, labels, captions and tags part of the main window: keys, the Info panel's fields,
//! the grid's badges, the right-click menus and the sidebar's TAGS list.
use super::{photos_word, side_row, App, Menu};
use crate::albums::Membership;
use crate::icons::{self, Icon};
use crate::library::Photo;
use crate::tags::{self, Tag, TagRow, LABELS};
use crate::theme;
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, FontId, Key, Layout, Modifiers, Rect, RichText, Sense, Stroke,
    StrokeKind, TextEdit,
};
use std::collections::{HashMap, HashSet};

/// What the window knows about tags and the fields being typed in.
#[derive(Default)]
pub struct Marks {
    pub tags: Vec<Tag>,
    /// Tag ids by photo id, so drawing and searching never ask the database.
    pub of_photo: HashMap<i64, Vec<i64>>,
    rows: Vec<TagRow>,
    /// The tag (and what is nested under it) being looked at.
    pub view: Option<String>,
    /// Is the sidebar's TAGS section open?
    pub open: bool,
    /// The tag being renamed in the sidebar: (id, text, wants focus).
    naming: Option<(i64, String, bool)>,
    pub confirm_delete: Option<i64>,
    /// The "add a tag" box: its text and the highlighted suggestion.
    input: String,
    choice: Option<usize>,
    /// "Add tag…" was chosen: the box takes the keyboard.
    pub focus_input: bool,
    /// The caption being edited: (photo, text, changed).
    caption: Option<(i64, String, bool)>,
    /// A rating, label or tag changed while a filter may depend on it.
    pub stale: bool,
}

const RATING_STEP: f32 = 10.0;

pub fn label_color(label: u8) -> Option<Color32> {
    theme::label_colors().get((label as usize).checked_sub(1)?).copied()
}

fn stars_word(n: u8) -> String {
    format!("{n} star{}", if n == 1 { "" } else { "s" })
}

impl App {
    pub(super) fn refresh_tags(&mut self) {
        let m = &mut self.marks;
        m.tags = self.lib.tags();
        m.of_photo = self.lib.photo_tags();
        m.rows = tags::rows(&m.tags, &m.of_photo);
        if let Some(view) = &m.view {
            if !m.rows.iter().any(|r| r.path.to_lowercase() == view.to_lowercase()) {
                m.view = None;
            }
        }
        self.groups_dirty = true;
        self.counts_dirty = true;
    }

    /// The photos of the tag being looked at.
    pub(super) fn tag_view_photos(&self) -> Option<HashSet<i64>> {
        let view = self.marks.view.as_ref()?.to_lowercase();
        let ids: HashSet<i64> =
            self.marks.tags.iter().filter(|t| tags::within(&t.name.to_lowercase(), &view)).map(|t| t.id).collect();
        Some(self.marks.of_photo.iter().filter(|(_, t)| t.iter().any(|t| ids.contains(t))).map(|(p, _)| *p).collect())
    }

    fn show_tag(&mut self, path: String) {
        self.show_view(None, false);
        self.marks.view = Some(path);
    }

    pub(super) fn rate(&mut self, ids: &[i64], rating: u8) {
        if ids.is_empty() {
            return;
        }
        let what = if rating == 0 { "no rating".into() } else { stars_word(rating) };
        let note = match self.lib.set_rating(ids, rating) {
            Ok(()) => {
                for id in ids {
                    if let Some(&i) = self.by_id.get(id) {
                        self.photos[i].rating = rating;
                    }
                }
                self.marks.stale = true;
                if ids.len() > 1 { format!("Rated {}: {what}", photos_word(ids.len())) } else { format!("Rating: {what}") }
            }
            Err(e) => format!("Could not save the rating: {e}"),
        };
        self.say(note);
    }

    pub(super) fn set_label(&mut self, ids: &[i64], label: u8) {
        if ids.is_empty() {
            return;
        }
        let name = LABELS[label as usize];
        let note = match self.lib.set_label(ids, label) {
            Ok(()) => {
                for id in ids {
                    if let Some(&i) = self.by_id.get(id) {
                        self.photos[i].label = label;
                    }
                }
                self.marks.stale = true;
                match (ids.len(), label) {
                    (1, 0) => "Label removed".into(),
                    (1, _) => format!("Label: {name}"),
                    (n, 0) => format!("Removed the label from {}", photos_word(n)),
                    (n, _) => format!("Labelled {} {name}", photos_word(n)),
                }
            }
            Err(e) => format!("Could not save the label: {e}"),
        };
        self.say(note);
    }

    /// 0 to 5 rate; 6 to 9 label red, yellow, green, blue (pressed again, the label goes).
    pub(super) fn mark_keys(&mut self, ctx: &egui::Context, ids: &[i64]) {
        const KEYS: [Key; 10] = [
            Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9,
        ];
        let Some(n) = ctx.input(|i| KEYS.iter().position(|&k| i.modifiers.is_none() && i.key_pressed(k))) else { return };
        let n = n as u8;
        if n <= 5 {
            self.rate(ids, n);
        } else {
            let label = n - 5;
            let all = ids.iter().all(|id| self.by_id.get(id).is_some_and(|&i| self.photos[i].label == label));
            self.set_label(ids, if all { 0 } else { label });
        }
    }

    pub(super) fn add_tag(&mut self, name: &str, ids: &[i64]) {
        let result = self.lib.tag_photos(name, ids);
        self.refresh_tags();
        let note = match result {
            Ok((name, 0)) => format!("Already tagged “{name}”"),
            Ok((name, n)) => format!("Tagged {} “{name}”", photos_word(n)),
            Err(e) => format!("Could not add the tag: {e}"),
        };
        self.say(note);
    }

    fn remove_tag(&mut self, tag: i64, ids: &[i64]) {
        let name = self.marks.tags.iter().find(|t| t.id == tag).map_or(String::new(), |t| t.name.clone());
        let note = match self.lib.untag_photos(tag, ids) {
            Ok(n) => format!("Removed “{name}” from {}", photos_word(n)),
            Err(e) => format!("Could not remove the tag: {e}"),
        };
        self.refresh_tags();
        self.say(note);
    }

    // ---------------------------------------------------------------- Info panel

    /// Five stars and the label swatches, for one photo or the whole selection.
    pub(super) fn info_marks(&mut self, ui: &mut egui::Ui, ids: &[i64]) {
        let common = |f: fn(&Photo) -> u8| {
            let mut all = ids.iter().filter_map(|id| self.by_id.get(id)).map(|&i| f(&self.photos[i]));
            let first = all.next()?;
            all.all(|v| v == first).then_some(first)
        };
        let (rating, label) = (common(|p| p.rating), common(|p| p.label));
        let mut rate = None;
        let mut paint = None;

        ui.label(theme::section("Rating"));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let shown = rating.unwrap_or(0);
            let cells: Vec<_> = (1..=5).map(|n| (n, ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click()))).collect();
            let over = cells.iter().find(|(_, (_, r))| r.hovered()).map(|c| c.0);
            for (n, (rect, resp)) in cells {
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, stars_word(n)));
                let color = match over {
                    Some(o) if n <= o => theme::accent(),
                    _ if n <= shown => theme::text(),
                    _ => theme::press(),
                };
                icons::paint_star(ui.painter(), rect.center(), 9.0, color);
                if resp.has_focus() {
                    ui.painter().rect_stroke(rect, theme::RADIUS_SM, Stroke::new(1.5, theme::accent()), StrokeKind::Inside);
                }
                let tip = if n == shown { "Remove the rating (0)".into() } else { format!("{} ({n})", stars_word(n)) };
                if resp.on_hover_text(tip).clicked() {
                    rate = Some(if n == shown { 0 } else { n });
                }
            }
        });
        ui.add_space(theme::S2);

        ui.label(theme::section("Colour label"));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for n in 0..=5u8 {
                let (rect, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                let name = LABELS[n as usize];
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                let p = ui.painter();
                match label_color(n) {
                    Some(c) => {
                        p.circle_filled(rect.center(), 7.0, c);
                    }
                    None => {
                        p.circle_stroke(rect.center(), 6.5, Stroke::new(1.5, theme::muted_color()));
                        let d = vec2(4.0, -4.0);
                        p.line_segment([rect.center() - d, rect.center() + d], Stroke::new(1.5, theme::muted_color()));
                    }
                }
                if label == Some(n) {
                    p.circle_stroke(rect.center(), 11.0, Stroke::new(1.5, theme::text()));
                } else if resp.hovered() || resp.has_focus() {
                    p.circle_stroke(rect.center(), 11.0, Stroke::new(1.0, theme::muted_color()));
                }
                let key = if (1..=4).contains(&n) { format!(" ({})", n + 5) } else { String::new() };
                let tip = if n == 0 { "No label".into() } else { format!("{name}{key}") };
                if resp.on_hover_text(tip).clicked() {
                    paint = Some(n);
                }
            }
        });
        ui.add_space(theme::S2);
        if let Some(r) = rate {
            self.rate(ids, r);
        }
        if let Some(l) = paint {
            self.set_label(ids, l);
        }
    }

    /// Saved when the box loses the keyboard (or Ctrl+Enter); there is no save button.
    pub(super) fn info_caption(&mut self, ui: &mut egui::Ui, photo: &Photo) {
        if self.marks.caption.as_ref().is_none_or(|c| c.0 != photo.id) {
            self.flush_caption();
            self.marks.caption = Some((photo.id, photo.caption.clone(), false));
        }
        let Some((_, text, changed)) = self.marks.caption.as_mut() else { return };
        if !*changed {
            text.clone_from(&photo.caption);
        }
        ui.label(theme::section("Caption"));
        let id = egui::Id::unique(("caption", photo.id));
        let focused = ui.memory(|m| m.has_focus(id));
        let done = focused && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        let field = ui.add(
            TextEdit::multiline(text)
                .id(id)
                .hint_text("Add a caption…")
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::symmetric(8, 6)),
        );
        *changed |= field.changed();
        if done {
            field.surrender_focus();
        }
        if field.lost_focus() {
            ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        }
        if done || field.lost_focus() {
            self.flush_caption();
        }
        ui.add_space(theme::S2);
    }

    pub(super) fn flush_caption(&mut self) {
        let Some((id, text, changed)) = self.marks.caption.take() else { return };
        if !changed {
            return;
        }
        let text = text.trim().to_string();
        match self.lib.set_caption(id, &text) {
            Ok(()) => {
                if let Some(&i) = self.by_id.get(&id) {
                    self.photos[i].caption = text;
                    self.marks.stale = true;
                }
            }
            Err(e) => self.say(format!("Could not save the caption: {e}")),
        }
    }

    /// Saves a caption whose box has gone (another photo, the viewer, a closed panel).
    pub(super) fn keep_caption(&mut self) {
        let Some((id, ..)) = self.marks.caption else { return };
        let gone = !self.show_info || self.viewer.is_some() || self.compare.is_some() || self.slideshow.is_some() || self.dupes.open;
        if gone || self.selected != Some(id) || self.picked.len() > 1 {
            self.flush_caption();
        }
    }

    /// Chips with × and a box that suggests tags as you type; Enter tags all of `ids`.
    pub(super) fn info_tags(&mut self, ui: &mut egui::Ui, ids: &[i64]) {
        let mut have: HashMap<i64, usize> = HashMap::new();
        for id in ids {
            for t in self.marks.of_photo.get(id).into_iter().flatten() {
                *have.entry(*t).or_default() += 1;
            }
        }
        let mut add = None;
        let mut remove = None;
        ui.label(theme::section("Tags"));
        if !have.is_empty() {
            let before = ui.spacing().clone();
            ui.spacing_mut().interact_size.y = 24.0;
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            ui.horizontal_wrapped(|ui| {
                for t in &self.marks.tags {
                    let Some(&n) = have.get(&t.id) else { continue };
                    let some = n < ids.len();
                    let color = if some { theme::muted_color() } else { theme::text() };
                    let max = (ui.max_rect().width() - 34.0).max(40.0);
                    let mut job = egui::text::LayoutJob::simple_singleline(t.name.clone(), FontId::proportional(12.5), color);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(max);
                    let text = ui.painter().layout_job(job);
                    let (rect, resp) = ui.allocate_exact_size(vec2(text.size().x + 32.0, 24.0), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(rect, theme::PILL, if some { theme::panel() } else { theme::card() });
                    if some {
                        p.rect_stroke(rect, theme::PILL, Stroke::new(1.0, theme::press()), StrokeKind::Inside);
                    }
                    p.galley(pos2(rect.left() + 10.0, rect.center().y - text.size().y / 2.0), text, color);
                    if some {
                        resp.on_hover_text(format!("{}: on {n} of {}", t.name, ids.len()));
                    } else {
                        resp.on_hover_text(&t.name);
                    }
                    let x = Rect::from_center_size(pos2(rect.right() - 13.0, rect.center().y), vec2(20.0, 20.0));
                    let close = ui.interact(x, ui.scope_id().with(("untag", t.id)), Sense::click());
                    close.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Remove tag {}", t.name)));
                    if close.hovered() || close.has_focus() {
                        ui.painter().circle_filled(x.center(), 9.0, theme::press());
                    }
                    icons::paint(ui.painter(), Rect::from_center_size(x.center(), vec2(9.0, 9.0)), Icon::Close, theme::muted_color());
                    if close.on_hover_text("Remove").clicked() {
                        remove = Some(t.id);
                    }
                }
            });
            *ui.spacing_mut() = before;
            ui.add_space(theme::S1);
        }

        let id = egui::Id::unique("add-tag");
        let on_all: HashSet<i64> = have.iter().filter(|(_, n)| **n == ids.len()).map(|(t, _)| *t).collect();
        let found: Vec<String> = tags::suggest(&self.marks.tags, &self.marks.input, &on_all).iter().map(|t| t.name.clone()).collect();
        let m = &mut self.marks;
        m.choice = m.choice.filter(|&c| c < found.len());
        if ui.memory(|mem| mem.has_focus(id)) && !found.is_empty() {
            let (down, up) =
                ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::ArrowUp)));
            if down {
                m.choice = Some(m.choice.map_or(0, |c| (c + 1).min(found.len() - 1)));
            }
            if up {
                m.choice = m.choice.and_then(|c| c.checked_sub(1));
            }
        }
        let field = ui.add(
            TextEdit::singleline(&mut m.input)
                .id(id)
                .hint_text("Add a tag…")
                .char_limit(80)
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::symmetric(8, 6)),
        );
        if std::mem::take(&mut m.focus_input) {
            field.request_focus();
            field.scroll_to_me(None);
        }
        if field.changed() {
            m.choice = None;
        }
        if field.lost_focus() {
            let (enter, esc) =
                ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape)));
            if enter && !m.input.trim().is_empty() {
                add = Some(m.choice.map_or_else(|| m.input.clone(), |c| found[c].clone()));
                field.request_focus(); // ready for the next one
            }
            if esc {
                m.input.clear();
            }
        }
        for (i, name) in found.iter().enumerate() {
            if icons::menu_check(ui, m.choice == Some(i), name).clicked() {
                add = Some(name.clone());
                m.focus_input = true;
            }
        }
        ui.add_space(theme::S3);

        if let Some(name) = add {
            self.marks.input.clear();
            self.marks.choice = None;
            self.add_tag(&name, ids);
        }
        if let Some(tag) = remove {
            self.remove_tag(tag, ids);
        }
    }

    // ---------------------------------------------------------------- sidebar

    /// The TAGS part of the sidebar.
    pub(super) fn tag_list(&mut self, ui: &mut egui::Ui) {
        let (head, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Show or hide tags"));
        let color = if resp.hovered() || resp.has_focus() { theme::text() } else { theme::muted_color() };
        ui.painter().text(pos2(head.left() + 10.0, head.center().y), Align2::LEFT_CENTER, "TAGS", FontId::proportional(11.0), color);
        let chevron = Rect::from_center_size(pos2(head.right() - 16.0, head.center().y), vec2(11.0, 11.0));
        if self.marks.open {
            // The right-pointing chevron, turned to point down.
            let c = chevron.center();
            let pts = [c + vec2(-3.5, -1.5), c + vec2(0.0, 2.0), c + vec2(3.5, -1.5)];
            ui.painter().add(egui::Shape::line(pts.to_vec(), Stroke::new(1.5, color)));
        } else {
            icons::paint(ui.painter(), chevron, Icon::ChevronRight, color);
        }
        if resp.clicked() {
            self.marks.open = !self.marks.open;
            self.lib.set_setting("tags_open", if self.marks.open { "1" } else { "0" });
        }
        if !self.marks.open {
            return;
        }
        if self.marks.rows.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.label(theme::muted("Select photos, then Ctrl+K"));
            });
            return;
        }
        let view = self.marks.view.as_ref().map(|v| v.to_lowercase());
        let renaming = self.marks.naming.as_ref().map(|n| n.0);
        let (mut open, mut rename, mut delete, mut renamed) = (None, None, None, None);
        let rows = std::mem::take(&mut self.marks.rows);
        for row in &rows {
            if row.tag.is_some() && row.tag == renaming {
                renamed = self.tag_name_field(ui);
                continue;
            }
            let lit = view.as_ref() == Some(&row.path.to_lowercase());
            let resp = if row.nested {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(16.0);
                    side_row(ui, Icon::Tag, &row.label, row.count, lit, true)
                })
                .inner
            } else {
                side_row(ui, Icon::Tag, &row.label, row.count, lit, true)
            };
            if resp.clicked() {
                open = Some(row.path.clone());
            }
            if let Some(id) = row.tag {
                resp.context_menu(|ui| {
                    ui.set_min_width(190.0);
                    if icons::menu_item(ui, Some(Icon::Tag), "Rename", "").clicked() {
                        rename = Some((id, row.path.clone()));
                        ui.close();
                    }
                    icons::menu_separator(ui);
                    if icons::menu_item_danger(ui, Icon::Trash, "Delete tag", "").clicked() {
                        delete = Some(id);
                        ui.close();
                    }
                });
            }
        }
        self.marks.rows = rows;
        if let Some((id, name)) = renamed {
            self.rename_tag(id, &name);
        }
        if let Some(path) = open {
            self.show_tag(path);
        }
        if let Some((id, name)) = rename {
            self.marks.naming = Some((id, name, true));
        }
        if delete.is_some() {
            self.marks.confirm_delete = delete;
        }
    }

    /// Enter saves (merging with a tag of that name), Esc or clicking elsewhere gives up.
    fn tag_name_field(&mut self, ui: &mut egui::Ui) -> Option<(i64, String)> {
        let (id, text, focus) = self.marks.naming.as_mut()?;
        let id = *id;
        let field = ui.add(
            TextEdit::singleline(text).char_limit(80).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 6)),
        );
        if std::mem::take(focus) {
            field.request_focus();
            return None;
        }
        if !field.lost_focus() {
            return None;
        }
        let (enter, _) =
            ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape)));
        let (_, text, _) = self.marks.naming.take()?;
        enter.then_some((id, text))
    }

    fn rename_tag(&mut self, id: i64, name: &str) {
        let old = self.marks.tags.iter().find(|t| t.id == id).map(|t| t.name.to_lowercase());
        match self.lib.rename_tag(id, name) {
            Ok(new) => {
                if old.is_some_and(|old| self.marks.view.as_ref().is_some_and(|v| v.to_lowercase() == old)) {
                    self.marks.view = Some(new.clone());
                }
                self.refresh_tags();
                // Merged into another tag: photos waiting in the Trash come back with that one.
                let kept = self.marks.tags.iter().find(|t| t.name.eq_ignore_ascii_case(&new)).map(|t| t.id);
                if let Some(kept) = kept.filter(|&k| k != id) {
                    self.retag_undo(id, Some(kept));
                }
            }
            Err(why) => self.say(why),
        }
    }

    /// A tag that was merged (`Some`) or deleted (`None`) changes in the photos Undo can bring back.
    fn retag_undo(&mut self, from: i64, to: Option<i64>) {
        let Some((batch, _)) = self.undo.as_mut() else { return };
        for (_, _, was_in) in batch.iter_mut() {
            was_in.retain_mut(|m| match m {
                Membership::Tag(t) if *t == from => match to {
                    Some(to) => {
                        *t = to;
                        true
                    }
                    None => false,
                },
                _ => true,
            });
        }
    }

    pub(super) fn delete_tag_window(&mut self, ctx: &egui::Context) {
        let Some(id) = self.marks.confirm_delete else { return };
        let Some(name) = self.marks.tags.iter().find(|t| t.id == id).map(|t| t.name.clone()) else {
            self.marks.confirm_delete = None;
            return;
        };
        let (mut go, mut cancel) = (false, false);
        egui::Window::new("Delete tag")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(theme::dialog_frame())
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(360.0);
                ui.add(egui::Label::new(RichText::new(format!("Delete the tag “{name}”?")).size(17.0).strong()).wrap());
                ui.add_space(theme::S1);
                ui.label(theme::muted("It comes off every photo. The photos stay as they are."));
                ui.add_space(theme::S4);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), icons::HIT), Layout::right_to_left(Align::Center), |ui| {
                    go = icons::button_sized(ui, Some(Icon::Trash), "Delete tag", icons::Kind::Primary, 130.0).on_hover_text("Enter").clicked();
                    cancel = icons::button_sized(ui, None, "Cancel", icons::Kind::Secondary, 96.0).on_hover_text("Esc").clicked();
                });
            });
        let (enter, esc) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if go || enter {
            self.marks.confirm_delete = None;
            let note = match self.lib.delete_tag(id) {
                Ok(()) => {
                    self.retag_undo(id, None);
                    format!("Deleted the tag “{name}”")
                }
                Err(e) => format!("Could not delete the tag: {e}"),
            };
            self.refresh_tags();
            self.say(note);
        } else if cancel || esc {
            self.marks.confirm_delete = None;
        }
    }
}

/// "Rating ▸", "Colour label ▸" and "Add tag…" in a photo's right-click menu. `now` is the
/// clicked photo's (rating, label), ticked unless several photos are selected.
pub(super) fn mark_menu(ui: &mut egui::Ui, now: Option<(u8, u8)>, menu: &mut Option<Menu>) {
    let sub = |ui: &mut egui::Ui, icon: Icon, text: &str, items: &mut dyn FnMut(&mut egui::Ui)| {
        let row = icons::menu_item(ui, Some(icon), text, "");
        let arrow = Rect::from_center_size(pos2(row.rect.right() - 14.0, row.rect.center().y), vec2(11.0, 11.0));
        icons::paint(ui.painter(), arrow, Icon::ChevronRight, theme::muted_color());
        egui::containers::menu::SubMenu::new().show(ui, &row, |ui| {
            ui.set_min_width(200.0);
            items(ui);
        });
    };
    sub(ui, Icon::Star, "Rating", &mut |ui| {
        for n in 0..=5u8 {
            let text = if n == 0 { "No rating".into() } else { stars_word(n) };
            let on = now.is_some_and(|m| m.0 == n);
            let row = icons::menu_item(ui, on.then_some(Icon::Check), &text, &n.to_string());
            if row.clicked() {
                *menu = Some(Menu::Rate(n));
                ui.close();
            }
        }
    });
    sub(ui, Icon::Photo, "Colour label", &mut |ui| {
        for n in 0..=5u8 {
            let key = if (1..=4).contains(&n) { (n + 5).to_string() } else { String::new() };
            let on = now.is_some_and(|m| m.1 == n);
            let text = format!("{}{}", LABELS[n as usize], if on { "  (now)" } else { "" });
            let row = icons::menu_item(ui, None, &text, &key);
            if let Some(c) = label_color(n) {
                let at = pos2(row.rect.left() + 15.5, row.rect.center().y);
                ui.painter().circle(at, 6.0, c, Stroke::new(1.0, Color32::from_black_alpha(160)));
            }
            if row.clicked() {
                *menu = Some(Menu::Label(n));
                ui.close();
            }
        }
    });
    if icons::menu_item(ui, Some(Icon::Tag), "Add tag…", "Ctrl+K").clicked() {
        *menu = Some(Menu::AddTag);
    }
}

/// Where the five rating stars sit on a thumbnail.
pub(super) fn rating_strip(image: Rect, starred: bool) -> Rect {
    // On a narrow picture the favourite star needs the corner: the rating moves up.
    let lift = if starred && image.width() < 90.0 { 24.0 } else { 0.0 };
    let at = pos2(image.left() + 4.0, image.bottom() - 20.0 - lift);
    Rect::from_min_size(at, vec2(5.0 * RATING_STEP + 6.0, 16.0))
}

/// Which star of the strip is at `x`.
pub(super) fn star_at(strip: Rect, x: f32) -> u8 {
    (((x - strip.left() - 3.0) / RATING_STEP).floor() as i32 + 1).clamp(1, 5) as u8
}

/// The label dot (top left) and the rating (bottom left). Hovering shows all five stars.
pub(super) fn badges(painter: &egui::Painter, image: Rect, p: &Photo, hover: Option<egui::Pos2>) {
    if let Some(c) = label_color(p.label) {
        let at = image.left_top() + vec2(11.0, 11.0);
        painter.circle_filled(at, 8.0, Color32::from_black_alpha(190));
        painter.circle_filled(at, 5.5, c);
    }
    if p.rating == 0 && hover.is_none() {
        return;
    }
    let mut strip = rating_strip(image, p.star);
    let over = hover.filter(|at| strip.contains(*at)).map(|at| star_at(strip, at.x));
    let slots = if hover.is_some() { 5 } else { p.rating };
    let first = strip.left() + 3.0 + RATING_STEP / 2.0;
    strip.set_width(f32::from(slots) * RATING_STEP + 6.0);
    painter.rect_filled(strip, theme::PILL, Color32::from_black_alpha(165));
    for n in 1..=slots {
        let color = match over {
            Some(o) if n <= o => theme::ACCENT_ON_DARK,
            _ if n <= p.rating => Color32::WHITE,
            _ => Color32::from_white_alpha(70),
        };
        let at = pos2(first + f32::from(n - 1) * RATING_STEP, strip.center().y);
        icons::paint_star(painter, at, 4.6, color);
    }
}
