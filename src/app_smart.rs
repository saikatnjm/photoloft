//! Smart albums in the main window: the sidebar rows and naming or changing one.
use super::{side_row, App};
use crate::icons::{self, Icon};
use crate::search::Filter;
use crate::smart::Smart;
use eframe::egui::{self, Key, Modifiers, TextEdit};

/// The text box in the sidebar.
pub struct Editing {
    what: What,
    text: String,
    focus: bool,
}

enum What {
    /// Saving this search; the box holds its name.
    New(String),
    Name(Smart),
    Query(Smart),
}

enum Act {
    Open(i64),
    Rename(Smart),
    Edit(Smart),
    Delete(Smart),
}

impl App {
    /// A search as it applies to the library right now.
    pub(super) fn filter_for(&self, query: &str) -> Filter {
        Filter::new(query, &self.marks.tags, |name| {
            let album = self.albums.iter().find(|a| a.name.to_lowercase() == name);
            album.map(|a| self.lib.album_members(a.id)).unwrap_or_default()
        })
    }

    pub(super) fn smart_album(&self) -> Option<&Smart> {
        self.smarts.iter().find(|s| Some(s.id) == self.smart)
    }

    pub(super) fn count_smarts(&mut self) {
        self.counts_dirty = false;
        let none = Vec::new();
        self.smart_counts = self
            .smarts
            .iter()
            .map(|s| {
                let f = self.filter_for(&s.query);
                self.photos.iter().filter(|p| f.matches(p, self.marks.of_photo.get(&p.id).unwrap_or(&none))).count()
            })
            .collect();
    }

    fn refresh_smarts(&mut self) {
        self.smarts = self.lib.smart_albums();
        if self.smart_album().is_none() {
            self.smart = None;
        }
        self.groups_dirty = true;
        self.counts_dirty = true;
    }

    fn show_smart(&mut self, id: i64) {
        self.show_view(None, false);
        self.search.clear();
        self.smart = Some(id);
    }

    /// "Save as smart album": asks for a name in the sidebar.
    pub(super) fn save_search(&mut self) {
        let typed = self.search.trim();
        // Inside a smart album, what is shown is its search and the typed one together.
        let query = match self.smart_album() {
            Some(s) => format!("{} {typed}", s.query),
            None => typed.to_string(),
        };
        self.smart_edit = Some(Editing { text: query.clone(), what: What::New(query), focus: true });
    }

    /// The smart albums, under the albums.
    pub(super) fn smart_list(&mut self, ui: &mut egui::Ui) {
        let mut act = None;
        let editing = self.smart_edit.as_ref().and_then(|e| match &e.what {
            What::Name(s) | What::Query(s) => Some(s.id),
            What::New(_) => None,
        });
        for i in 0..self.smarts.len() {
            let s = self.smarts[i].clone();
            if editing == Some(s.id) {
                self.smart_field(ui);
                continue;
            }
            let count = self.smart_counts.get(i).copied().unwrap_or(0);
            let resp = side_row(ui, Icon::Funnel, &s.name, count, self.smart == Some(s.id), true).on_hover_text(&s.query);
            if resp.clicked() {
                act = Some(Act::Open(s.id));
            }
            resp.context_menu(|ui| {
                ui.set_min_width(190.0);
                if icons::menu_item(ui, Some(Icon::Rename), "Rename", "").clicked() {
                    act = Some(Act::Rename(s.clone()));
                    ui.close();
                }
                if icons::menu_item(ui, Some(Icon::Search), "Edit search", "").clicked() {
                    act = Some(Act::Edit(s.clone()));
                    ui.close();
                }
                icons::menu_separator(ui);
                if icons::menu_item_danger(ui, Icon::Trash, "Delete smart album", "").clicked() {
                    act = Some(Act::Delete(s.clone()));
                    ui.close();
                }
            });
        }
        if self.smart_edit.as_ref().is_some_and(|e| matches!(e.what, What::New(_))) {
            self.smart_field(ui);
        }
        match act {
            Some(Act::Open(id)) => self.show_smart(id),
            Some(Act::Rename(s)) => self.smart_edit = Some(Editing { text: s.name.clone(), what: What::Name(s), focus: true }),
            Some(Act::Edit(s)) => self.smart_edit = Some(Editing { text: s.query.clone(), what: What::Query(s), focus: true }),
            Some(Act::Delete(s)) => {
                let note = match self.lib.delete_smart(s.id) {
                    Ok(()) => format!("Deleted the smart album “{}” (no photos touched)", s.name),
                    Err(e) => format!("Could not delete the smart album: {e}"),
                };
                if self.smart == Some(s.id) {
                    self.show_view(None, false);
                }
                self.refresh_smarts();
                self.say(note);
            }
            None => {}
        }
    }

    /// Enter saves, Esc (or clicking elsewhere) gives up.
    fn smart_field(&mut self, ui: &mut egui::Ui) {
        let Some(edit) = self.smart_edit.as_mut() else { return };
        let hint = if matches!(edit.what, What::Query(_)) { "Search for" } else { "Smart album name" };
        let field = ui.add(
            TextEdit::singleline(&mut edit.text)
                .hint_text(hint)
                .char_limit(200)
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::symmetric(8, 6)),
        );
        if std::mem::take(&mut edit.focus) {
            field.request_focus();
            field.scroll_to_me(None);
            return;
        }
        if !field.lost_focus() {
            return;
        }
        // Taken here, so the grid does not also act on the key.
        let (enter, _) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape)));
        let Some(edit) = self.smart_edit.take() else { return };
        if !enter {
            return;
        }
        let saved = match &edit.what {
            What::New(query) => self.lib.create_smart(&edit.text, query).map(Some),
            What::Name(s) => self.lib.update_smart(s.id, &edit.text, &s.query).map(|()| None),
            What::Query(s) => self.lib.update_smart(s.id, &s.name, &edit.text).map(|()| None),
        };
        match saved {
            Ok(new) => {
                self.refresh_smarts();
                if let Some(id) = new {
                    self.show_smart(id);
                }
            }
            Err(why) => {
                self.say(why);
                self.smart_edit = Some(Editing { focus: true, ..edit });
            }
        }
    }
}
