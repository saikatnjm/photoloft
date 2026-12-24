//! The Timeline grouping: month sections of day groups, the date scrubber on the right edge,
//! and the row layout both groupings scroll with (only the rows in view are drawn).
use super::{App, Group, GAP};
use crate::icons::{self, Icon};
use crate::library::Photo;
use crate::theme;
use eframe::egui::{self, pos2, vec2, Align2, FontId, Frame, Key, Margin, Rect, Sense, Stroke};
use std::cmp::Ordering;
use std::ops::Range;

/// Room kept free for the scrubber, right of the photos.
pub const SCRUBBER: f32 = 44.0;
const DAY_HEAD: f32 = 36.0;
/// Extra room above the first day of a month, for the month's name.
const MONTH_HEAD: f32 = 46.0;
const DAY_TAIL: f32 = 8.0;

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
];

/// A calendar day: (year, month, day).
pub type Date = (i32, u32, u32);

// ------------------------------------------------------------------------------- dates

/// The day in `YYYY:MM:DD HH:MM:SS`.
fn parse_day(taken: &str) -> Option<Date> {
    let y: i32 = taken.get(0..4)?.parse().ok()?;
    let m: u32 = taken.get(5..7)?.parse().ok()?;
    let d: u32 = taken.get(8..10)?.parse().ok()?;
    (y > 0 && (1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm).
fn day_number((y, m, d): Date) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let mp = i64::from((m + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// "Today", "Yesterday", "Saturday, 25 Dec", or "Saturday, 25 Dec 2021" for another year.
pub fn day_label(date: Option<Date>, today: Date) -> String {
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let Some(date @ (y, m, d)) = date else { return "No date".into() };
    let n = day_number(date);
    match day_number(today) - n {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => {
            let day = DAYS[(n + 4).rem_euclid(7) as usize];
            let month = &MONTHS[m as usize - 1][..3];
            if y == today.0 {
                format!("{day}, {d} {month}")
            } else {
                format!("{day}, {d} {month} {y}")
            }
        }
    }
}

/// "December 2025".
pub fn month_label(month: Option<(i32, u32)>) -> String {
    month.map_or_else(|| "No date".into(), |(y, m)| format!("{} {y}", MONTHS[m as usize - 1]))
}

/// What the status bar says for the months in view: one, or a range from top to bottom.
fn month_range(a: Option<(i32, u32)>, b: Option<(i32, u32)>) -> String {
    if a == b {
        month_label(a)
    } else {
        format!("{} – {}", month_label(a), month_label(b))
    }
}

/// Today's date on this computer's clock.
#[cfg(all(unix, target_pointer_width = "64"))]
pub fn today() -> Date {
    // `struct tm` begins with these ints on Linux and macOS; the padding holds the rest of it.
    #[repr(C)]
    struct Tm {
        head: [i32; 9],
        rest: [u64; 8],
    }
    extern "C" {
        fn localtime_r(time: *const i64, tm: *mut Tm) -> *mut Tm;
    }
    let now = unix_now();
    let mut tm = Tm { head: [0; 9], rest: [0; 8] };
    // SAFETY: both pointers are to live values, and `Tm` is larger than the C struct.
    if unsafe { localtime_r(&now, &mut tm) }.is_null() {
        return utc_today();
    }
    let [_, _, _, day, month, year, ..] = tm.head;
    (year + 1900, month as u32 + 1, day as u32)
}

#[cfg(windows)]
pub fn today() -> Date {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(time: *mut [u16; 8]);
    }
    let mut t = [0u16; 8];
    // SAFETY: SYSTEMTIME is eight 16-bit numbers.
    unsafe { GetLocalTime(&mut t) };
    (i32::from(t[0]), u32::from(t[1]), u32::from(t[3]))
}

#[cfg(not(any(windows, all(unix, target_pointer_width = "64"))))]
pub fn today() -> Date {
    utc_today()
}

#[cfg(not(windows))]
fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(not(windows))]
fn utc_today() -> Date {
    parse_day(&crate::library::format_unix(unix_now())).unwrap_or((1970, 1, 1))
}

// ------------------------------------------------------------------------------ grouping

/// A day's place in the timeline.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Day {
    /// (year, month); `None` for photos without a readable date.
    pub month: Option<(i32, u32)>,
    /// The first day of its month section: the month's name goes above it.
    pub first_of_month: bool,
}

/// One group per day, newest first when `desc`. `items` index into `photos`.
pub fn day_groups(photos: &[Photo], mut items: Vec<usize>, desc: bool, today: Date, names: impl Fn(&str, &str) -> Ordering) -> Vec<Group> {
    items.sort_by(|&a, &b| {
        let (a, b) = (&photos[a], &photos[b]);
        let o = a.taken.cmp(&b.taken).then_with(|| names(&a.name, &b.name));
        if desc {
            o.reverse()
        } else {
            o
        }
    });
    let mut groups: Vec<Group> = Vec::new();
    let (mut last, mut month) = (None, None);
    for i in items {
        let date = parse_day(&photos[i].taken);
        match groups.last_mut() {
            Some(g) if last == Some(date) => g.items.push(i),
            _ => {
                let this = date.map(|(y, m, _)| (y, m));
                let day = Day { month: this, first_of_month: month != Some(this) };
                groups.push(Group {
                    folder: String::new(),
                    name: day_label(date, today),
                    newest: photos[i].taken.clone(),
                    items: vec![i],
                    day: Some(day),
                });
                last = Some(date);
                month = Some(this);
            }
        }
    }
    groups
}

/// Each year and the position (in grid order) of its first photo.
pub fn year_starts(groups: &[Group]) -> Vec<(i32, usize)> {
    let mut out: Vec<(i32, usize)> = Vec::new();
    let mut at = 0;
    for g in groups {
        if let Some((y, _)) = g.day.and_then(|d| d.month) {
            if out.last().is_none_or(|&(last, _)| last != y) {
                out.push((y, at));
            }
        }
        at += g.items.len();
    }
    out
}

// -------------------------------------------------------------------------------- layout

/// Where every group and row sits, worked out once per rebuild (or size change), so a frame
/// only looks at what is in view.
pub struct Rows {
    pub cols: usize,
    pub cell: f32,
    /// Top of each group's header.
    pub tops: Vec<f32>,
    /// Top of each group's first row.
    pub body: Vec<f32>,
    /// Position of each group's first photo in grid order, then the total.
    starts: Vec<usize>,
    pub total: f32,
}

impl Rows {
    /// `groups`: (photos, header height, space after) for each.
    pub fn new(groups: impl Iterator<Item = (usize, f32, f32)>, cols: usize, cell: f32) -> Self {
        let cols = cols.max(1);
        let (mut tops, mut body, mut starts) = (Vec::new(), Vec::new(), vec![0]);
        let (mut y, mut n) = (6.0, 0);
        for (len, head, tail) in groups {
            tops.push(y);
            body.push(y + head);
            n += len;
            starts.push(n);
            y += head + len.div_ceil(cols) as f32 * (cell + GAP) + tail;
        }
        Self { cols, cell, tops, body, starts, total: y }
    }

    pub fn of(groups: &[Group], cols: usize, cell: f32) -> Self {
        Self::new(
            groups.iter().map(|g| match g.day {
                Some(d) => (g.items.len(), DAY_HEAD + if d.first_of_month { MONTH_HEAD } else { 0.0 }, DAY_TAIL),
                None => (g.items.len(), super::HEADER, 16.0),
            }),
            cols,
            cell,
        )
    }

    pub fn len(&self) -> usize {
        self.starts[self.tops.len()]
    }

    fn step(&self) -> f32 {
        self.cell + GAP
    }

    fn rows(&self, g: usize) -> usize {
        (self.starts[g + 1] - self.starts[g]).div_ceil(self.cols)
    }

    fn bottom(&self, g: usize) -> f32 {
        self.body[g] + self.rows(g) as f32 * self.step()
    }

    /// The groups that touch `lo..hi`.
    pub fn visible(&self, lo: f32, hi: f32) -> Range<usize> {
        let (mut a, mut b) = (0, self.tops.len());
        while a < b {
            let mid = (a + b) / 2;
            if self.bottom(mid) < lo {
                a = mid + 1;
            } else {
                b = mid;
            }
        }
        a..self.tops.partition_point(|&t| t <= hi).max(a)
    }

    /// The photos of group `g` (counted from its first) on rows that touch `lo..hi`.
    pub fn items(&self, g: usize, lo: f32, hi: f32) -> Range<usize> {
        let len = self.starts[g + 1] - self.starts[g];
        let first = ((lo - self.body[g] - self.cell) / self.step()).ceil().max(0.0) as usize;
        let end = ((hi - self.body[g]) / self.step()).floor() + 1.0;
        let a = first.saturating_mul(self.cols).min(len);
        let b = (end.max(0.0) as usize).saturating_mul(self.cols).min(len);
        a..b.max(a)
    }

    pub fn group_of(&self, i: usize) -> usize {
        self.starts.partition_point(|&s| s <= i).clamp(1, self.tops.len().max(1)) - 1
    }

    /// The scroll offset that puts photo `i`'s row at the top (with its header, for a first row).
    pub fn offset_of(&self, i: usize) -> f32 {
        if self.tops.is_empty() {
            return 0.0;
        }
        let g = self.group_of(i);
        match (i - self.starts[g]) / self.cols {
            0 if g == 0 => 0.0,
            0 => self.tops[g],
            row => self.body[g] + row as f32 * self.step(),
        }
    }

    /// The first photo of the first row at or below scroll offset `y`.
    pub fn index_at(&self, y: f32) -> usize {
        let y = y + 0.5;
        let g = self.tops.partition_point(|&t| t <= y).max(1) - 1;
        if self.tops.is_empty() {
            return 0;
        }
        let row = ((y - self.body[g] + GAP) / self.step()).floor().max(0.0) as usize;
        let i = if row >= self.rows(g) { self.starts[g + 1] } else { self.starts[g] + row * self.cols };
        i.min(self.len().saturating_sub(1))
    }

    /// The photo an arrow key moves to from `i`; up and down keep the column, across groups too.
    pub fn step_from(&self, i: usize, key: Key) -> usize {
        let n = self.len();
        if n == 0 {
            return 0;
        }
        let g = self.group_of(i);
        let (start, end) = (self.starts[g], self.starts[g + 1]);
        let k = i - start;
        let col = k % self.cols;
        match key {
            Key::ArrowLeft => i.saturating_sub(1),
            Key::ArrowRight => (i + 1).min(n - 1),
            Key::ArrowDown if k / self.cols + 1 < self.rows(g) => (i + self.cols).min(end - 1),
            Key::ArrowDown if end < n => (end + col).min(self.starts[g + 2] - 1),
            Key::ArrowUp if k >= self.cols => i - self.cols,
            Key::ArrowUp if g > 0 => {
                let above = self.starts[g - 1];
                let last_row = above + (start - above - 1) / self.cols * self.cols;
                (last_row + col).min(start - 1)
            }
            _ => i,
        }
    }
}

// ------------------------------------------------------------------------------ scrubber

/// The photo under a point `f` (0 to 1) down the scrubber's track: the track is measured in
/// photos, so a year with more of them gets more of it.
pub fn index_at_fraction(f: f32, n: usize) -> usize {
    ((f64::from(f.clamp(0.0, 1.0)) * n as f64) as usize).min(n.saturating_sub(1))
}

/// Where photo `i` of `n` sits on the track (0 to 1); the half keeps the round trip exact.
pub fn fraction_of(i: usize, n: usize) -> f32 {
    ((i as f64 + 0.5) / n.max(1) as f64) as f32
}

/// The scrubber's strip for one frame.
pub struct Scrubber {
    strip: Rect,
    resp: egui::Response,
}

impl Scrubber {
    fn track(&self) -> Range<f32> {
        self.strip.top() + 12.0..self.strip.bottom() - 12.0
    }

    fn fraction(&self, y: f32) -> f32 {
        let t = self.track();
        ((y - t.start) / (t.end - t.start).max(1.0)).clamp(0.0, 1.0)
    }

    /// Takes the pointer (before the grid is laid out, so a click lands in the same frame).
    /// Returns the scroll offset asked for.
    pub fn interact(ui: &mut egui::Ui, strip: Rect, rows: &Rows, offset: f32) -> (Self, Option<f32>) {
        let resp = ui.interact(strip, ui.scope_id().with("scrubber"), Sense::click_and_drag());
        let me = Self { strip, resp };
        let mut to = None;
        if me.resp.is_pointer_button_down_on() {
            if let Some(at) = me.resp.interact_pointer_pos() {
                to = Some(rows.offset_of(index_at_fraction(me.fraction(at.y), rows.len())));
                ui.ctx().request_repaint();
            }
        } else if me.resp.hovered() {
            let wheel = ui.input(|i| i.smooth_scroll_delta().y);
            if wheel != 0.0 {
                to = Some(offset - wheel);
            }
        }
        if me.resp.hovered() || me.resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        (me, to)
    }

    pub fn paint(&self, ui: &egui::Ui, rows: &Rows, groups: &[Group], years: &[(i32, usize)], offset: f32) {
        let n = rows.len();
        if n == 0 {
            return;
        }
        let p = ui.painter();
        let t = self.track();
        let at = |f: f32| t.start + f * (t.end - t.start);
        let x = self.strip.right() - 6.0;
        let pointer = self.resp.hover_pos().or_else(|| self.resp.interact_pointer_pos().filter(|_| self.resp.dragged()));
        let active = pointer.is_some();
        p.line_segment([pos2(x, t.start), pos2(x, t.end)], Stroke::new(2.0, if active { theme::hover() } else { theme::line() }));
        let color = if active { theme::text() } else { theme::muted_color() };
        let mut last = f32::NEG_INFINITY;
        for (k, &(year, start)) in years.iter().enumerate() {
            let mut y = at(start as f32 / n as f32);
            // A year with few photos nudges the next label down, if that one still has the room.
            if y - last < 20.0 {
                let next = years.get(k + 1).map_or(t.end + 20.0, |&(_, s)| at(s as f32 / n as f32));
                y = last + 20.0;
                if next - y < 20.0 {
                    continue;
                }
            }
            last = y;
            p.text(pos2(x - 7.0, y), Align2::RIGHT_CENTER, year, FontId::proportional(11.0), color);
        }
        // Where the view is now (the pointer, while dragging).
        let here = match pointer.filter(|_| self.resp.is_pointer_button_down_on()) {
            Some(at) => at.y.clamp(t.start, t.end),
            None => at(fraction_of(rows.index_at(offset), n)),
        };
        p.rect_filled(Rect::from_center_size(pos2(x, here), vec2(10.0, 4.0)), 2.0, theme::accent());
        if let Some(pt) = pointer {
            let y = pt.y.clamp(t.start, t.end);
            p.line_segment([pos2(x - 5.0, y), pos2(x + 4.0, y)], Stroke::new(1.0, theme::accent()));
            let g = rows.group_of(index_at_fraction(self.fraction(y), n));
            let text = month_label(groups[g].day.and_then(|d| d.month));
            egui::Area::new(egui::Id::unique("scrubber-bubble"))
                .order(egui::Order::Tooltip)
                .interactable(false)
                .pivot(Align2::RIGHT_CENTER)
                .fixed_pos(pos2(self.strip.left() - 4.0, y))
                .show(ui.ctx(), |ui| {
                    Frame::new()
                        .fill(theme::card())
                        .stroke(Stroke::new(1.0, theme::hover()))
                        .corner_radius(theme::PILL)
                        .inner_margin(Margin::symmetric(12, 5))
                        .shadow(ui.visuals().popup_shadow)
                        .show(ui, |ui| ui.add(egui::Label::new(egui::RichText::new(text).color(theme::strong())).extend()));
                });
        }
    }
}

// --------------------------------------------------------------------------------- app

impl App {
    /// The Folders / Timeline switch beside the sort control.
    pub(super) fn grouping_switch(&mut self, ui: &mut egui::Ui) {
        let was = self.timeline;
        Frame::new().fill(theme::card()).corner_radius(theme::RADIUS).show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if icons::icon_toggle(ui, Icon::Folder, !was, "Folders (group photos by folder)").clicked() {
                self.set_timeline(false);
            }
            if icons::icon_toggle(ui, Icon::Timeline, was, "Timeline (group photos by day and month)").clicked() {
                self.set_timeline(true);
            }
        });
    }

    pub(super) fn set_timeline(&mut self, on: bool) {
        if self.timeline == on {
            return;
        }
        self.timeline = on;
        self.lib.set_setting("timeline", if on { "1" } else { "0" });
        self.groups_dirty = true;
        self.to_top = true;
        self.current_group = None;
        self.visible_months = None;
    }

    /// The months between the top and bottom of the view, for the status bar.
    pub(super) fn note_months(&mut self, ctx: &egui::Context, rows: &Rows, height: f32) {
        let month = |y: f32| self.groups[rows.group_of(rows.index_at(y))].day.and_then(|d| d.month);
        let text = self.timeline.then(|| {
            // The last row that shows in full: a sliver of the next month does not count.
            month_range(month(self.grid_offset), month(self.grid_offset + (height - rows.cell).max(0.0)))
        });
        if text != self.visible_months {
            self.visible_months = text;
            ctx.request_repaint();
        }
    }

    /// Arrows move the focus across groups, Home and End go to the newest and oldest photo,
    /// PageUp and PageDown scroll a screen. Returns the scroll offset to go to.
    pub(super) fn grid_keys(&mut self, ctx: &egui::Context, rows: &Rows, height: f32) -> Option<f32> {
        let busy = ctx.memory(|m| m.focused().is_some())
            || egui::Popup::is_any_open(ctx)
            || self.confirm_trash.is_some()
            || self.export_dialog.is_some()
            || self.confirm_delete_album.is_some()
            || self.marks.confirm_delete.is_some()
            || self.show_about
            || self.show_folders
            || self.backup.open
            || self.takeout.open;
        if busy || rows.len() == 0 {
            return None;
        }
        let keys = [Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown, Key::Home, Key::End, Key::PageUp, Key::PageDown];
        let (key, mods) = ctx.input(|i| (keys.into_iter().find(|&k| i.key_pressed(k)), i.modifiers));
        let key = key.filter(|_| !mods.command && !mods.alt)?;
        let max = (rows.total - height).max(0.0);
        // Oldest first in the timeline puts the newest at the bottom.
        let flipped = self.timeline && !self.sort_desc;
        let to = match key {
            Key::PageUp => return Some((self.grid_offset - height * 0.9).max(0.0)),
            Key::PageDown => return Some((self.grid_offset + height * 0.9).min(max)),
            Key::Home => {
                if flipped {
                    rows.len() - 1
                } else {
                    0
                }
            }
            Key::End => {
                if flipped {
                    0
                } else {
                    rows.len() - 1
                }
            }
            arrow => match self.selected.and_then(|s| self.order.iter().position(|&i| i == s)) {
                Some(at) => rows.step_from(at, arrow),
                None => rows.index_at(self.grid_offset), // the first arrow picks what is at the top
            },
        };
        let id = *self.order.get(to)?;
        if !mods.shift {
            self.picked.clear();
        }
        self.picked.insert(id);
        self.selected = Some(id);
        // Scroll just enough to show it.
        let g = rows.group_of(to);
        let first = rows.offset_of(to);
        let row_top = if to - rows.starts[g] < rows.cols { rows.body[g] } else { first };
        let offset = if matches!(key, Key::Home) || matches!(key, Key::End) || first < self.grid_offset {
            first
        } else if row_top + rows.cell + GAP > self.grid_offset + height {
            row_top + rows.cell + GAP - height
        } else {
            return None;
        };
        Some(offset.clamp(0.0, max))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edits::Edits;

    const TODAY: Date = (2026, 1, 1);

    fn photo(id: i64, taken: &str) -> Photo {
        Photo {
            id,
            path: format!("/p/{id}.jpg").into(),
            folder: "/p".into(),
            name: format!("{id}.jpg"),
            mtime: 0,
            size: 0,
            ctime: 0,
            taken: taken.into(),
            star: false,
            edits: Edits::default(),
            rating: 0,
            label: 0,
            caption: String::new(),
        }
    }

    #[test]
    fn day_and_month_labels() {
        assert_eq!(day_label(Some((2026, 1, 1)), TODAY), "Today");
        assert_eq!(day_label(Some((2025, 12, 31)), TODAY), "Yesterday");
        assert_eq!(day_label(Some((2025, 12, 25)), TODAY), "Thursday, 25 Dec 2025");
        assert_eq!(day_label(Some((2025, 12, 27)), (2025, 12, 31)), "Saturday, 27 Dec");
        assert_eq!(day_label(None, TODAY), "No date");
        assert_eq!(month_label(Some((2025, 12))), "December 2025");
        assert_eq!(month_range(Some((2025, 12)), Some((2025, 10))), "December 2025 – October 2025");
        assert_eq!(parse_day("2025:12:25 07:30:00"), Some((2025, 12, 25)));
        assert_eq!(parse_day("0000:00:00 00:00:00"), None);
        assert_eq!(day_number((1970, 1, 1)), 0);
        assert_eq!(day_number((2000, 3, 1)), 11_017);
    }

    #[test]
    fn days_and_months_in_both_directions() {
        let photos = [
            photo(1, "2025:12:25 08:00:00"),
            photo(2, "2024:03:02 10:00:00"),
            photo(3, "2025:12:25 09:00:00"),
            photo(4, "2025:12:01 09:00:00"),
        ];
        let names = |a: &str, b: &str| a.cmp(b);
        let g = day_groups(&photos, vec![0, 1, 2, 3], true, TODAY, names);
        let items: Vec<_> = g.iter().map(|g| g.items.clone()).collect();
        assert_eq!(items, [vec![2, 0], vec![3], vec![1]]);
        let heads: Vec<_> = g.iter().map(|g| g.day.unwrap().first_of_month).collect();
        assert_eq!(heads, [true, false, true]);
        assert_eq!(year_starts(&g), [(2025, 0), (2024, 3)]);
        let g = day_groups(&photos, vec![0, 1, 2, 3], false, TODAY, names);
        let items: Vec<_> = g.iter().map(|g| g.items.clone()).collect();
        assert_eq!(items, [vec![1], vec![3], vec![0, 2]]);
        assert_eq!(year_starts(&g), [(2024, 0), (2025, 1)]);
    }

    /// Three groups of 7, 2 and 5 photos, 3 columns, 100 px cells.
    fn rows() -> Rows {
        Rows::new([(7, 80.0, 8.0), (2, 36.0, 8.0), (5, 36.0, 8.0)].into_iter(), 3, 100.0)
    }

    #[test]
    fn row_offsets_and_visible_range() {
        let r = rows();
        assert_eq!(r.tops, [6.0, 418.0, 570.0]);
        assert_eq!(r.body, [86.0, 454.0, 606.0]);
        assert_eq!(r.total, 830.0);
        assert_eq!(r.visible(0.0, 100.0), 0..1);
        assert_eq!(r.visible(430.0, 600.0), 1..3);
        assert_eq!(r.visible(5000.0, 6000.0), 3..3);
        assert_eq!(r.items(0, 0.0, 100.0), 0..3);
        assert_eq!(r.items(0, 200.0, 300.0), 3..6);
        assert_eq!(r.items(0, 200.0, 310.0), 3..7);
        assert_eq!(r.items(0, 0.0, 9999.0), 0..7);
        assert_eq!(r.items(2, 0.0, 100.0), 0..0);
        // Only the rows in view of a huge group.
        let big = Rows::new([(100_000, 52.0, 16.0)].into_iter(), 5, 100.0);
        assert!(big.items(0, 1_000_000.0, 1_000_800.0).len() <= 45);
    }

    #[test]
    fn scrubber_round_trip() {
        let r = rows();
        let n = r.len();
        assert_eq!(n, 14);
        assert_eq!(index_at_fraction(0.0, n), 0);
        assert_eq!(index_at_fraction(0.5, n), 7);
        assert_eq!(index_at_fraction(1.0, n), 13);
        for i in 0..n {
            assert_eq!(index_at_fraction(fraction_of(i, n), n), i);
            // Pointer to offset and back lands on the start of the photo's row.
            let row_start = r.index_at(r.offset_of(i));
            let g = r.group_of(i);
            assert_eq!(row_start, r.starts[g] + (i - r.starts[g]) / 3 * 3);
        }
    }

    #[test]
    fn arrows_cross_groups() {
        let r = rows();
        assert_eq!(r.step_from(1, Key::ArrowDown), 4);
        assert_eq!(r.step_from(5, Key::ArrowDown), 6); // short last row
        assert_eq!(r.step_from(6, Key::ArrowDown), 7); // into the next day, same column
        assert_eq!(r.step_from(8, Key::ArrowDown), 10);
        assert_eq!(r.step_from(13, Key::ArrowDown), 13);
        assert_eq!(r.step_from(8, Key::ArrowUp), 6);
        assert_eq!(r.step_from(9, Key::ArrowUp), 7);
        assert_eq!(r.step_from(0, Key::ArrowUp), 0);
        assert_eq!(r.step_from(6, Key::ArrowRight), 7);
        assert_eq!(r.step_from(0, Key::ArrowLeft), 0);
    }
}
