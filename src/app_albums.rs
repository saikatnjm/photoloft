//! The albums part of the main window: the sidebar list, naming and deleting, adding photos by
//! menu or by dragging them onto an album.
use super::{photos_word, side_row, App, Menu};
use crate::albums::Album;
use crate::icons::{self, Icon};
use crate::theme;
use eframe::egui::{
    self, pos2, vec2, Align, Align2, FontId, Key, Layout, Modifiers, Rect, RichText, Sense, Stroke, StrokeKind, TextEdit,
};
use std::time::Duration;

/// The photos being dragged from the grid.
pub struct DragPhotos(Vec<i64>);

/// The name box in the sidebar.
pub struct Naming {
    /// The album being renamed; `None` for a new one.
    album: Option<i64>,
    text: String,
    /// Photos to put into the new album.
    photos: Vec<i64>,
    focus: bool,
}

enum Act {
    Open(i64),
    Slideshow(i64),
    Rename(i64, String),
    Delete(i64),
    Add(i64, Vec<i64>),
}

impl App {
    /// A line in the status bar, in front of a waiting "Undo" (Ctrl+Z still works).
    pub(super) fn say(&mut self, note: String) {
        if let Some((_, at)) = &mut self.undo {
            *at = at.checked_sub(Duration::from_secs(20)).unwrap_or(*at);
        }
        self.note = note;
    }

    pub(super) fn album_name(&self) -> Option<String> {
        self.albums.iter().find(|a| Some(a.id) == self.album).map(|a| a.name.clone())
    }

    /// The album, tag or smart album being looked at.
    pub(super) fn view_name(&self) -> Option<String> {
        let smart = || self.smart_album().map(|s| s.name.clone());
        self.album_name().or_else(|| self.marks.view.clone()).or_else(smart)
    }

    pub(super) fn refresh_albums(&mut self) {
        self.albums = self.lib.albums();
        if !self.albums.iter().any(|a| Some(a.id) == self.album) {
            self.album = None;
        }
        self.album_ids = self.album.map(|a| self.lib.album_members(a)).unwrap_or_default();
        self.groups_dirty = true;
        self.counts_dirty = true;
    }

    /// Switches between All photos, Starred and an album.
    pub(super) fn show_view(&mut self, album: Option<i64>, starred: bool) {
        self.album = album;
        self.marks.view = None;
        self.smart = None;
        self.starred_only = starred && album.is_none();
        self.clear_selection();
        self.to_top = true;
        self.refresh_albums();
    }

    pub(super) fn name_new_album(&mut self, photos: Vec<i64>) {
        self.naming = Some(Naming { album: None, text: String::new(), photos, focus: true });
    }

    pub(super) fn add_to_album(&mut self, album: i64, ids: &[i64]) {
        let result = self.lib.add_to_album(album, ids);
        self.refresh_albums();
        let name = self.albums.iter().find(|a| a.id == album).map_or("", |a| &a.name);
        let note = match result {
            Ok(0) => format!("Already in “{name}”"),
            Ok(n) => format!("Added {} to “{name}”", photos_word(n)),
            Err(e) => format!("Could not add to the album: {e}"),
        };
        self.say(note);
    }

    pub(super) fn remove_from_album(&mut self) {
        let Some(album) = self.album else { return };
        let ids = self.targets();
        let name = self.album_name().unwrap_or_default();
        let note = match self.lib.remove_from_album(album, &ids) {
            Ok(()) => format!("Removed {} from “{name}”", photos_word(ids.len())),
            Err(e) => format!("Could not remove from the album: {e}"),
        };
        self.say(note);
        self.clear_selection();
        self.refresh_albums();
    }

    /// Dragging a photo takes the whole selection with it if it is part of it.
    pub(super) fn start_drag(&mut self, ctx: &egui::Context, id: i64) {
        if !self.picked.contains(&id) {
            self.picked = [id].into();
            self.selected = Some(id);
        }
        egui::DragAndDrop::set_payload(ctx, DragPhotos(self.targets()));
    }

    /// The ALBUMS part of the sidebar.
    pub(super) fn album_list(&mut self, ui: &mut egui::Ui) {
        let mut act = None;
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        ui.painter().text(pos2(head.left() + 10.0, head.center().y), Align2::LEFT_CENTER, "ALBUMS", FontId::proportional(11.0), theme::muted_color());
        let plus = Rect::from_center_size(pos2(head.right() - 16.0, head.center().y), vec2(24.0, 24.0));
        let resp = ui.interact(plus, ui.scope_id().with("new-album"), Sense::click()).on_hover_text("New album");
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "New album"));
        if resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(plus, theme::RADIUS_SM, theme::hover());
        }
        let color = if resp.hovered() { theme::text() } else { theme::muted_color() };
        icons::paint(ui.painter(), Rect::from_center_size(plus.center(), vec2(12.0, 12.0)), Icon::Plus, color);
        if resp.clicked() {
            self.name_new_album(Vec::new());
        }

        let renaming = self.naming.as_ref().and_then(|n| n.album);
        for i in 0..self.albums.len() {
            let Album { id, ref name, count } = self.albums[i];
            if renaming == Some(id) {
                self.name_field(ui);
                continue;
            }
            let lit = self.album == Some(id);
            let resp = side_row(ui, Icon::Album, name, count, lit, true);
            if resp.dnd_hover_payload::<DragPhotos>().is_some() {
                drop_mark(ui, resp.rect);
            }
            if let Some(drag) = resp.dnd_release_payload::<DragPhotos>() {
                act = Some(Act::Add(id, drag.0.clone()));
            }
            if resp.clicked() {
                act = Some(Act::Open(id));
            }
            resp.context_menu(|ui| {
                ui.set_min_width(190.0);
                if icons::menu_item(ui, Some(Icon::Play), "Slideshow", "").clicked() {
                    act = Some(Act::Slideshow(id));
                    ui.close();
                }
                if icons::menu_item(ui, Some(Icon::Album), "Rename", "").clicked() {
                    act = Some(Act::Rename(id, name.clone()));
                    ui.close();
                }
                icons::menu_separator(ui);
                if icons::menu_item_danger(ui, Icon::Trash, "Delete album", "").clicked() {
                    act = Some(Act::Delete(id));
                    ui.close();
                }
            });
        }

        if self.naming.as_ref().is_some_and(|n| n.album.is_none()) {
            self.name_field(ui);
        } else if self.albums.is_empty() {
            // Nothing yet: a quiet row that makes one, by click or by dropping photos on it.
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Create an album"));
            if resp.hovered() {
                ui.painter().rect_filled(rect, theme::RADIUS, theme::hover());
            }
            if resp.dnd_hover_payload::<DragPhotos>().is_some() {
                drop_mark(ui, rect);
            }
            let icon = Rect::from_min_size(pos2(rect.left() + 10.0, rect.center().y - 7.5), vec2(15.0, 15.0));
            icons::paint(ui.painter(), icon, Icon::Album, theme::muted_color());
            ui.painter().text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, "Create an album", FontId::proportional(13.5), theme::muted_color());
            if let Some(drag) = resp.dnd_release_payload::<DragPhotos>() {
                self.name_new_album(drag.0.clone());
            } else if resp.clicked() {
                self.name_new_album(Vec::new());
            }
        }

        match act {
            Some(Act::Open(id)) => self.show_view(Some(id), false),
            Some(Act::Slideshow(id)) => {
                self.show_view(Some(id), false);
                self.rebuild_groups();
                self.start_slideshow(ui.ctx());
            }
            Some(Act::Rename(id, name)) => self.naming = Some(Naming { album: Some(id), text: name, photos: Vec::new(), focus: true }),
            Some(Act::Delete(id)) => self.confirm_delete_album = Some(id),
            Some(Act::Add(id, photos)) => self.add_to_album(id, &photos),
            None => {}
        }
    }

    /// Enter saves, Esc (or clicking elsewhere) gives up.
    fn name_field(&mut self, ui: &mut egui::Ui) {
        let Some(naming) = self.naming.as_mut() else { return };
        let field = ui.add(
            TextEdit::singleline(&mut naming.text)
                .hint_text("Album name")
                .char_limit(80)
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::symmetric(8, 6)),
        );
        if std::mem::take(&mut naming.focus) {
            field.request_focus();
            field.scroll_to_me(None);
            return;
        }
        if !field.lost_focus() {
            return;
        }
        // Taken here, so the grid does not also act on the key.
        let (enter, _) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape)));
        let Some(naming) = self.naming.take() else { return };
        if !enter || naming.text.trim().is_empty() {
            return;
        }
        let saved = match naming.album {
            Some(id) => self.lib.rename_album(id, &naming.text).map(|()| None),
            None => self.lib.create_album(&naming.text).map(Some),
        };
        match saved {
            Ok(new) => {
                self.refresh_albums();
                if let Some(id) = new {
                    if naming.photos.is_empty() {
                        self.show_view(Some(id), false);
                    } else {
                        self.add_to_album(id, &naming.photos);
                    }
                }
            }
            Err(why) => {
                self.say(why);
                self.naming = Some(Naming { focus: true, ..naming });
            }
        }
    }

    pub(super) fn delete_album_window(&mut self, ctx: &egui::Context) {
        let Some(id) = self.confirm_delete_album else { return };
        let Some(name) = self.albums.iter().find(|a| a.id == id).map(|a| a.name.clone()) else {
            self.confirm_delete_album = None;
            return;
        };
        let (mut go, mut cancel) = (false, false);
        egui::Window::new("Delete album")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(theme::dialog_frame())
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(360.0);
                ui.add(egui::Label::new(RichText::new(format!("Delete the album “{name}”?")).size(17.0).strong()).wrap());
                ui.add_space(theme::S1);
                ui.label(theme::muted("Your photos stay where they are."));
                ui.add_space(theme::S4);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), icons::HIT), Layout::right_to_left(Align::Center), |ui| {
                    go = icons::button_sized(ui, Some(Icon::Trash), "Delete album", icons::Kind::Primary, 130.0).on_hover_text("Enter").clicked();
                    cancel = icons::button_sized(ui, None, "Cancel", icons::Kind::Secondary, 96.0).on_hover_text("Esc").clicked();
                });
            });
        let (enter, esc) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if go || enter {
            self.confirm_delete_album = None;
            let note = match self.lib.delete_album(id) {
                Ok(()) => format!("Deleted the album “{name}”"),
                Err(e) => format!("Could not delete the album: {e}"),
            };
            self.say(note);
            if self.album == Some(id) {
                self.show_view(None, false);
            } else {
                self.refresh_albums();
            }
        } else if cancel || esc {
            self.confirm_delete_album = None;
        }
    }
}

/// The outline of the row photos are held over.
fn drop_mark(ui: &egui::Ui, rect: Rect) {
    ui.painter().rect_filled(rect, theme::RADIUS, theme::accent().gamma_multiply(0.22));
    ui.painter().rect_stroke(rect, theme::RADIUS, Stroke::new(1.5, theme::accent()), StrokeKind::Inside);
}

/// "Add to album ▸" in a photo's right-click menu.
pub(super) fn add_to_menu(ui: &mut egui::Ui, albums: &[Album], menu: &mut Option<Menu>) {
    let row = icons::menu_item(ui, Some(Icon::Album), "Add to album", "");
    let arrow = Rect::from_center_size(pos2(row.rect.right() - 14.0, row.rect.center().y), vec2(11.0, 11.0));
    icons::paint(ui.painter(), arrow, Icon::ChevronRight, theme::muted_color());
    egui::containers::menu::SubMenu::new().show(ui, &row, |ui| {
        ui.set_min_width(200.0);
        ui.set_max_width(260.0);
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for a in albums {
                if icons::menu_item(ui, Some(Icon::Album), &a.name, "").clicked() {
                    *menu = Some(Menu::AddTo(a.id));
                    ui.close();
                }
            }
        });
        if !albums.is_empty() {
            icons::menu_separator(ui);
        }
        if icons::menu_item(ui, Some(Icon::Plus), "New album…", "").clicked() {
            *menu = Some(Menu::NewAlbum);
            ui.close();
        }
    });
}

/// What follows the pointer while photos are dragged.
pub(super) fn drag_badge(ctx: &egui::Context) {
    let Some(drag) = egui::DragAndDrop::payload::<DragPhotos>(ctx) else { return };
    let Some(at) = ctx.pointer_latest_pos() else { return };
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drag-badge")));
    let text = painter.layout_no_wrap(photos_word(drag.0.len()), FontId::proportional(12.5), egui::Color32::WHITE);
    let rect = Rect::from_min_size(at + vec2(14.0, 10.0), text.size() + vec2(20.0, 10.0));
    painter.rect_filled(rect, theme::RADIUS, theme::ACCENT_DEEP);
    painter.galley(rect.min + vec2(10.0, 5.0), text, egui::Color32::WHITE);
}
