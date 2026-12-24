//! The sheet on the screen: its cells, the keyboard and the pointer in it. Only the cells that can
//! be seen are looked at, so a full sheet is as quick as an empty one.

use std::ops::Range;

use alovira::access::{AccessNode, Role};
use alovira::prelude::*;
use alovira::{Key, Response, icons};
use notepad::parts::{color, readable};

use crate::Act;
use crate::book::{Align, ChartKind, HEIGHTS, WIDTHS};
use crate::chart;
use crate::doc::Doc;
use crate::edit;
use crate::format::{Kind, Speaks};
use crate::formula;
use crate::functions;
use crate::line::{Line, Look};
use crate::place::{Area, COLUMNS, Place, ROWS, at, column_name};
use crate::value::Value;

const TEXT: f32 = 13.5;
const HEAD: f32 = 26.0;
const BAR: f32 = 14.0;
/// Letters of a cell that are laid out. More are not seen.
const SEEN: usize = 400;
/// Colors for the references of the formula that is being written.
pub const MARKS: [u32; 6] = [0x3b82f6, 0xe0532f, 0x8b5cf6, 0x16a34a, 0xd97706, 0xdb2777];

/// A cell that is being written.
pub struct Edit {
    pub line: Line,
    pub at: Place,
    pub sheet: u32,
    /// Typing began it, so the arrows leave the cell.
    pub quick: bool,
    /// It is written in the title bar.
    pub above: bool,
    /// The place that a click or an arrow has written: where it stands, and its corners.
    point: Option<(Range<usize>, Place, Place)>,
    /// Since when the caret stands where it is.
    pub since: f64,
    pub scroll: f32,
    /// The function that is chosen in the list below.
    pick: usize,
}

impl Edit {
    pub fn new(line: Line, at: Place, sheet: u32, quick: bool, since: f64) -> Self {
        Self { line, at, sheet, quick, above: false, point: None, since, scroll: 0.0, pick: 0 }
    }

    /// The functions that begin with what stands before the caret.
    fn names(&self) -> Vec<&'static functions::Function> {
        let Some(r) = self.line.name() else { return Vec::new() };
        let start = self.line.text[r].to_ascii_uppercase();
        let mut all: Vec<_> = functions::ALL.iter().filter(|f| f.name.starts_with(&start)).collect();
        // Those that are used most come first.
        const COMMON: [&str; 13] = ["SUM", "AVERAGE", "COUNT", "IF", "MAX", "MIN", "ROUND", "VLOOKUP", "SUMIF", "COUNTIF", "TODAY", "DATE", "CONCAT"];
        all.sort_by_key(|f| COMMON.iter().position(|c| *c == f.name).unwrap_or(COMMON.len()));
        all.truncate(7);
        all
    }

    fn accept(&mut self, f: &functions::Function) {
        if let Some(r) = self.line.name() {
            self.line.replace(r, &format!("{}(", f.name));
        }
        (self.pick, self.point) = (0, None);
    }

    /// Writes a place where one can stand, or changes the one that was written last.
    fn point_to(&mut self, sheet: Option<&str>, from: Place, to: Place) -> bool {
        let range = match &self.point {
            Some((r, ..)) if r.end == self.line.caret => r.clone(),
            _ if formula::takes_place(&self.line.text[..self.line.caret]) => self.line.caret..self.line.caret,
            _ => return false,
        };
        let text = formula::mention(sheet, Area::new(from, to));
        self.line.replace(range.clone(), &text);
        self.point = Some((range.start..range.start + text.len(), from, to));
        true
    }
}

/// What the pointer does while it is held.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Holds {
    #[default]
    Nothing,
    Cells,
    Columns(u32),
    Rows(u32),
    /// The edge of a column or a row, with its size and the place of the pointer at the start.
    Width(u32, f32, f32),
    Height(u32, f32, f32),
    /// The small square at the corner of the selection.
    Fill(Area, Area),
    Point,
    /// In the line of the cell that is written.
    Line,
    /// A scroll bar, and where it was grabbed.
    Bar(bool, f32),
    Chart(usize, Vec2, bool),
}

pub struct Grid {
    pub zoom: f32,
    pub edit: Option<Edit>,
    /// What was copied last, to show where it is.
    pub clip: Option<edit::Clip>,
    /// The chart that is selected.
    pub chart: Option<usize>,
    /// Places to mark.
    pub found: Vec<Place>,
    holds: Holds,
    /// A width or height while its edge is dragged.
    size: f32,
    reveal: bool,
    focus: bool,
    way: Vec2,
    /// The widget, which the title bar gives the keyboard to.
    pub id: Option<Id>,
}

/// Columns or rows that can be seen: which, where, and how large.
type Lines = Vec<(u32, f32, f32)>;

struct Seen {
    body: Rect,
    cols: Lines,
    rows: Lines,
    z: f32,
    x: f64,
    y: f64,
}

impl Seen {
    /// Where an area is on the screen. What is far outside is cut.
    fn rect(&self, doc: &Doc, a: Area) -> Rect {
        let s = doc.sheet();
        let x = |v: f64| ((v * f64::from(self.z) - self.x) as f32).clamp(-50.0, self.body.width() + 50.0) + self.body.min.x;
        let y = |v: f64| ((v * f64::from(self.z) - self.y) as f32).clamp(-50.0, self.body.height() + 50.0) + self.body.min.y;
        let end = |i: u32| i + 1;
        Rect::from_min_max(vec2(x(s.left(a.from.col)), y(s.top(a.from.row))), vec2(x(s.left(end(a.to.col))), y(s.top(end(a.to.row)))))
    }

    fn cell(&self, doc: &Doc, p: Vec2) -> Place {
        let s = doc.sheet();
        let x = (f64::from(p.x - self.body.min.x) + self.x) / f64::from(self.z);
        let y = (f64::from(p.y - self.body.min.y) + self.y) / f64::from(self.z);
        at(s.row_at(y), s.column_at(x))
    }
}

impl Grid {
    pub fn new(zoom: f32) -> Self {
        Self {
            zoom,
            edit: None,
            clip: None,
            chart: None,
            found: Vec::new(),
            holds: Holds::Nothing,
            size: 0.0,
            reveal: false,
            focus: true,
            way: Vec2::ZERO,
            id: None,
        }
    }

    pub fn show_cell(&mut self) {
        self.reveal = true;
    }

    pub fn take_focus(&mut self) {
        self.focus = true;
    }

    /// Begins to write in the active cell: over what is there, or behind it.
    pub fn begin(&mut self, doc: &Doc, typed: Option<&str>, now: f64) {
        let (s, sheet) = (doc.sight(), doc.sheet());
        let text = typed.map_or_else(|| doc.book.text(sheet.input(s.at), &sheet.style(s.at), Speaks::now()), Into::into);
        self.edit = Some(Edit::new(Line::new(text), s.at, sheet.id, typed.is_some(), now));
        (self.chart, self.reveal, self.focus) = (None, true, true);
    }

    fn seen(&self, doc: &Doc, area: Rect, letters: f32) -> Seen {
        let (s, sheet, z) = (doc.sight(), doc.sheet(), self.zoom);
        let wide = (letters + 18.0).max(36.0).round();
        let body = Rect::from_min_max(vec2(area.min.x + wide, area.min.y + HEAD), area.max);
        let (x, y) = (s.x, s.y);
        let lines = |first: u32, start: f64, most: u32, end: f32, from: f32, size: &dyn Fn(u32) -> f32| {
            let (mut all, mut i, mut p) = (Vec::new(), first, from + start as f32);
            while p < end && i < most {
                let w = size(i) * z;
                all.push((i, p, w));
                p += w;
                i += 1;
            }
            all
        };
        let (col, row) = (sheet.column_at(x / f64::from(z)), sheet.row_at(y / f64::from(z)));
        let cols = lines(col, sheet.left(col) * f64::from(z) - x, COLUMNS, body.max.x, body.min.x, &|i| sheet.width(i));
        let rows = lines(row, sheet.top(row) * f64::from(z) - y, ROWS, body.max.y, body.min.y, &|i| sheet.height(i));
        Seen { body, cols, rows, z, x, y }
    }

    /// Shows the sheet in an area. What the keys ask for that is not done here is the answer.
    pub fn show(&mut self, ui: &mut Ui, doc: &mut Doc, area: Rect) -> (Response, Option<Act>) {
        let id = ui.name("cells");
        self.id = Some(id);
        let mut r = ui.interact(id, area, Sense::Drag);
        ui.focusable(&r);
        if r.pressed || r.secondary_clicked || std::mem::take(&mut self.focus) {
            ui.ctx.set_focus(Some(id));
            r.focused = true;
        }
        let head = TextStyle::new(ui.ctx.theme.caption_size);
        let bottom = doc.sheet().row_at((doc.sight().y + f64::from(area.height())) / f64::from(self.zoom)) + 1;
        let letters = ui.layout_text(&"0".repeat(bottom.to_string().len().max(2)), &head, None).size.x;
        self.wheel(ui, id, doc, area);
        let mut act = None;
        // A menu that is open has the keys for itself.
        if r.focused && ui.ctx.has_keyboard() {
            act = self.keys(ui, doc);
        }
        let mut seen = self.seen(doc, area, letters);
        if std::mem::take(&mut self.reveal) {
            self.reveal(doc, &seen);
            seen = self.seen(doc, area, letters);
        }
        if self.glide(ui, doc, &seen) {
            seen = self.seen(doc, area, letters);
        }
        self.bars(ui, id, doc, area, &seen);
        self.pointer(ui, doc, &r, area, &seen);
        seen = self.seen(doc, area, letters);
        self.draw(ui, doc, area, &seen, &head, r.focused);
        ui.clipped(seen.body, |ui| self.charts(ui, doc, &seen, &mut act));
        self.write(ui, doc, &seen);
        ui.describe(|| {
            let s = doc.sight();
            let text = doc.sheet().style(s.at).format.show(&doc.calc.value(doc.sheet(), s.at), 15, Speaks::now());
            AccessNode::new(id, Role::Group, area, doc.sheet().name.as_str()).value(format!("{} {text}", s.at.name()))
        });
        (r, act)
    }

    fn wheel(&mut self, ui: &mut Ui, id: Id, doc: &mut Doc, area: Rect) {
        let d = ui.ctx.wheel(id, area.intersect(ui.clip()), true, true);
        if d == Vec2::ZERO {
            return;
        }
        let m = ui.ctx.input.modifiers;
        if m.command {
            self.set_zoom(doc, self.zoom * if d.y > 0.0 { 1.1 } else { 1.0 / 1.1 });
        } else if m.shift && d.x == 0.0 {
            self.way.x -= d.y;
        } else {
            self.way += vec2(-d.x, -d.y);
        }
        ui.ctx.request_repaint();
    }

    pub fn set_zoom(&mut self, doc: &mut Doc, to: f32) {
        let old = self.zoom;
        self.zoom = to.clamp(0.4, 3.0);
        let k = f64::from(self.zoom / old);
        let s = doc.sight_mut();
        (s.x, s.y) = (s.x * k, s.y * k);
    }

    /// Goes a part of the way that is left, so that the eye can follow.
    fn glide(&mut self, ui: &mut Ui, doc: &mut Doc, seen: &Seen) -> bool {
        if self.way == Vec2::ZERO {
            return false;
        }
        let small = self.way.length() < 1.0 || ui.ctx.theme.reduce_motion;
        let part = if small { 1.0 } else { 1.0 - (-18.0 * ui.ctx.dt()).exp() };
        let by = self.way * part;
        self.way = if small { Vec2::ZERO } else { self.way - by };
        let (w, h) = self.whole(doc, seen);
        let s = doc.sight_mut();
        // What is behind the end can always be reached a little at a time.
        s.x = (s.x + f64::from(by.x)).clamp(0.0, w.max(s.x));
        s.y = (s.y + f64::from(by.y)).clamp(0.0, h.max(s.y));
        if self.way != Vec2::ZERO {
            ui.ctx.request_repaint();
        }
        true
    }

    /// How far one can scroll: to the end of the sheet, but the bars stand for what is used.
    fn whole(&self, doc: &Doc, seen: &Seen) -> (f64, f64) {
        let (s, z) = (doc.sheet(), f64::from(self.zoom));
        let most = |all: f64, body: f32| (all * z - f64::from(body)).max(0.0);
        (
            most(s.left(COLUMNS - 1) + f64::from(s.width(COLUMNS - 1)), seen.body.width() - BAR),
            most(s.top(ROWS - 1) + f64::from(s.height(ROWS - 1)), seen.body.height() - BAR),
        )
    }

    fn reveal(&mut self, doc: &mut Doc, seen: &Seen) {
        let sheet = doc.sheet();
        let p = self.edit.as_ref().filter(|e| e.sheet == sheet.id && e.point.is_none()).map_or(doc.sight().end, |e| e.at);
        let p = self.edit.as_ref().and_then(|e| Some(e.point.as_ref()?.2)).unwrap_or(p);
        let z = f64::from(self.zoom);
        let (x, y) = (sheet.left(p.col) * z, sheet.top(p.row) * z);
        let (w, h) = (f64::from(sheet.width(p.col)) * z, f64::from(sheet.height(p.row)) * z);
        let whole = doc.sight().area;
        let fit = |now: f64, from: f64, size: f64, room: f64| if from < now { from } else { now.max((from + size - room).min(from)) };
        let s = doc.sight_mut();
        // A whole column has no end to go to.
        if !whole.is_rows() {
            s.x = fit(s.x, x, w, f64::from(seen.body.width() - BAR));
        }
        if !whole.is_columns() {
            s.y = fit(s.y, y, h, f64::from(seen.body.height() - BAR));
        }
        self.way = Vec2::ZERO;
    }

    fn bars(&mut self, ui: &mut Ui, id: Id, doc: &mut Doc, area: Rect, seen: &Seen) {
        let used = doc.sheet().used().to;
        let z = f64::from(self.zoom);
        let (right, down) = (doc.sheet().left((used.col + 4).min(COLUMNS - 1)) * z, doc.sheet().top((used.row + 8).min(ROWS - 1)) * z);
        let s = doc.sight();
        for (flat, now, room, end) in [(true, s.x, seen.body.width() - BAR, right), (false, s.y, seen.body.height() - BAR, down)] {
            let all = end.max(now + f64::from(room));
            let holds = matches!(self.holds, Holds::Bar(f, _) if f == flat);
            if all <= f64::from(room) + 1.0 && !holds {
                continue;
            }
            let track = room - 8.0;
            let length = ((f64::from(track) * f64::from(room) / all) as f32).clamp(28.0_f32.min(track), track);
            let most = all - f64::from(room);
            let start = if flat { seen.body.min.x } else { seen.body.min.y } + 4.0;
            let place = start + (track - length) * if most > 0.0 { (now / most) as f32 } else { 0.0 };
            let (thumb, strip) = if flat {
                (rect(place, area.max.y - 10.0, length, 7.0), rect(seen.body.min.x, area.max.y - BAR, room, BAR))
            } else {
                (rect(area.max.x - 10.0, place, 7.0, length), rect(area.max.x - BAR, seen.body.min.y, BAR, room))
            };
            let r = ui.interact(id.with(("bar", flat)), strip, Sense::Drag);
            let p = r.pointer.map_or(place, |p| if flat { p.x } else { p.y });
            if r.pressed {
                self.holds = Holds::Bar(flat, if (place..place + length).contains(&p) { p - place } else { 0.5 * length });
            } else if holds && !r.held {
                self.holds = Holds::Nothing;
            }
            if let Holds::Bar(f, grab) = self.holds
                && f == flat
                && r.held
                && (r.pressed || r.delta != Vec2::ZERO)
            {
                let t = f64::from(((p - grab - start) / (track - length).max(1.0)).clamp(0.0, 1.0));
                let s = doc.sight_mut();
                *if flat { &mut s.x } else { &mut s.y } = t * most;
                self.way = Vec2::ZERO;
                ui.ctx.request_repaint();
            }
            let on = ui.ctx.animate(id.with(("bar on", flat)), if r.hovered || r.held { 1.0 } else { 0.5 }, Motion::SMOOTH);
            let ink = Color::BLACK.alpha(0.38).lerp(Color::WHITE.alpha(0.45), ui.surface.darkness);
            // Above the cells, which are drawn later.
            ui.layer(alovira::context::Order::Bar, id.with(("thumb", flat)), thumb, ui.surface, |ui| {
                ui.painter().fill(thumb, Corners::Capsule, ink.fade(on.clamp(0.0, 1.0)))
            });
        }
    }

    // ---- The pointer ----

    /// The edge of a column or a row at a point of the heads.
    fn edge(lines: &Lines, p: f32) -> Option<(u32, f32)> {
        lines.iter().find(|(_, x, w)| (x + w - p).abs() < 4.5).map(|(i, _, w)| (*i, *w))
    }

    fn pointer(&mut self, ui: &mut Ui, doc: &mut Doc, r: &Response, area: Rect, seen: &Seen) {
        if matches!(self.holds, Holds::Bar(..) | Holds::Chart(..)) {
            return;
        }
        let Some(p) = r.pointer else { return };
        let (over, side) = (p.y < seen.body.min.y, p.x < seen.body.min.x);
        let s = doc.sight();
        let handle = (self.edit.is_none() && !s.area.is_columns() && !s.area.is_rows()).then(|| {
            let b = seen.rect(doc, s.area);
            Rect::from_center_size(b.max, vec2(12.0, 12.0))
        });
        let on_handle = handle.is_some_and(|h| h.contains(p)) && !over && !side;
        if r.hovered || r.held {
            let on = match self.holds {
                Holds::Width(..) => Cursor::ResizeHorizontal,
                Holds::Height(..) => Cursor::ResizeVertical,
                Holds::Nothing if over && !side && Self::edge(&seen.cols, p.x).is_some() => Cursor::ResizeHorizontal,
                Holds::Nothing if side && !over && Self::edge(&seen.rows, p.y).is_some() => Cursor::ResizeVertical,
                Holds::Fill(..) => Cursor::Crosshair,
                Holds::Nothing if on_handle => Cursor::Crosshair,
                _ => Cursor::Arrow,
            };
            ui.ctx.set_cursor(on);
        }
        let cell = seen.cell(doc, vec2(p.x.max(seen.body.min.x), p.y.max(seen.body.min.y)));
        let shift = ui.ctx.input.modifiers.shift;
        if r.secondary_clicked && !(over && side) {
            // The menu is for what is selected, or for what was clicked.
            let a = match () {
                () if over => Area::new(at(0, cell.col), at(ROWS - 1, cell.col)),
                () if side => Area::new(at(cell.row, 0), at(cell.row, COLUMNS - 1)),
                () => Area::one(cell),
            };
            self.chart = None;
            if !self.finish(ui, doc, false) {
                return;
            }
            if !(s.area.has(a.from) && s.area.has(a.to)) {
                doc.sight_mut().at = a.from;
                doc.select(a);
            }
            return;
        }
        if r.pressed {
            self.holds = self.press(ui, doc, r, (p, cell), (over, side, on_handle, shift), seen);
        } else if r.held {
            self.drag(ui, doc, (p, cell), r.delta != Vec2::ZERO, area, seen);
        }
        if !r.held && self.holds != Holds::Nothing {
            let now = doc.now;
            match std::mem::take(&mut self.holds) {
                Holds::Width(i, w, _) if (self.size - w).abs() > 0.1 => {
                    let (size, a) = (self.size / self.zoom, doc.sight().area);
                    // All selected columns get the same width.
                    let all = if a.is_columns() && (a.from.col..=a.to.col).contains(&i) { a.from.col..=a.to.col } else { i..=i };
                    _ = doc.change(|d| {
                        let s = d.book.sheet(now);
                        all.for_each(|c| _ = s.widths.insert(c, size));
                        Ok::<_, ()>(())
                    });
                }
                Holds::Height(i, h, _) if (self.size - h).abs() > 0.1 => {
                    let (size, a) = (self.size / self.zoom, doc.sight().area);
                    let all = if a.is_rows() && (a.from.row..=a.to.row).contains(&i) && a.rows() <= 10_000 { a.from.row..=a.to.row } else { i..=i };
                    _ = doc.change(|d| {
                        let s = d.book.sheet(now);
                        all.for_each(|r| _ = s.heights.insert(r, size));
                        Ok::<_, ()>(())
                    });
                }
                Holds::Fill(from, to) if from != to => {
                    let done = doc.change(|d| edit::fill(&mut d.book, now, from, to));
                    match done {
                        Ok(()) => doc.select(to),
                        Err(e) => ui.toast(tr(e)),
                    }
                }
                _ => {}
            }
            ui.ctx.request_repaint();
        }
    }

    fn press(
        &mut self,
        ui: &mut Ui,
        doc: &mut Doc,
        r: &Response,
        (p, cell): (Vec2, Place),
        (over, side, on_handle, shift): (bool, bool, bool, bool),
        seen: &Seen,
    ) -> Holds {
        let now = ui.ctx.time();
        self.chart = None;
        if over
            && !side
            && let Some((i, w)) = Self::edge(&seen.cols, p.x)
        {
            if r.double_clicked {
                self.fit(ui, doc, i);
                return Holds::Nothing;
            }
            self.size = w;
            return Holds::Width(i, w, p.x);
        }
        if side
            && !over
            && let Some((i, h)) = Self::edge(&seen.rows, p.y)
        {
            if r.double_clicked {
                let sheet = doc.now;
                _ = doc.change(|d| {
                    d.book.sheet(sheet).heights.remove(&i);
                    Ok::<_, ()>(())
                });
                return Holds::Nothing;
            }
            self.size = h;
            return Holds::Height(i, h, p.y);
        }
        if let Some(e) = &mut self.edit {
            // A click in the cell itself moves the caret.
            if e.sheet == doc.sheet().id && !over && !side {
                let place = seen.rect(doc, Area::one(e.at));
                if place.contains(p) || (p.y > place.min.y && p.y < place.max.y && p.x > place.min.x && p.x < place.min.x + Self::width(ui, e, self.zoom)) {
                    let to = Self::look(self.zoom, ui, &[], None).at(ui, place.inset(Insets::symmetric(5.0, 0.0)), &e.line, 0.0, p.x);
                    e.line.go(to, shift);
                    (e.point, e.quick, e.since, e.above) = (None, false, now, false);
                    return Holds::Line;
                }
            }
            let own = e.sheet == doc.sheet().id;
            let name = (!own).then(|| doc.sheet().name.clone());
            let (from, to) = match () {
                () if over => (at(0, cell.col), at(ROWS - 1, cell.col)),
                () if side => (at(cell.row, 0), at(cell.row, COLUMNS - 1)),
                () => (cell, cell),
            };
            let from = if shift { e.point.as_ref().map_or(from, |p| p.1) } else { from };
            if e.point_to(name.as_deref(), from, to) {
                e.since = now;
                return Holds::Point;
            }
        }
        // Whoever clicks elsewhere has finished the cell.
        if self.edit.is_some() && !self.finish(ui, doc, false) {
            return Holds::Nothing;
        }
        match () {
            () if over && side => {
                doc.select(Area::all());
                Holds::Nothing
            }
            () if over => {
                if shift {
                    doc.extend(at(ROWS - 1, cell.col))
                } else {
                    doc.go(at(0, cell.col))
                }
                let from = doc.sight().at.col;
                doc.select(Area::new(at(0, from), at(ROWS - 1, cell.col)));
                Holds::Columns(from)
            }
            () if side => {
                if shift {
                    doc.extend(at(cell.row, COLUMNS - 1))
                } else {
                    doc.go(at(cell.row, 0))
                }
                let from = doc.sight().at.row;
                doc.select(Area::new(at(from, 0), at(cell.row, COLUMNS - 1)));
                Holds::Rows(from)
            }
            () if on_handle => {
                let a = doc.sight().area;
                Holds::Fill(a, a)
            }
            () if r.double_clicked => {
                doc.go(cell);
                self.begin(doc, None, now);
                Holds::Line
            }
            () => {
                if shift {
                    doc.extend(cell)
                } else {
                    doc.go(cell)
                }
                Holds::Cells
            }
        }
    }

    fn drag(&mut self, ui: &mut Ui, doc: &mut Doc, (p, cell): (Vec2, Place), moved: bool, area: Rect, seen: &Seen) {
        // Going on past the edge keeps scrolling.
        if matches!(self.holds, Holds::Cells | Holds::Fill(..) | Holds::Point | Holds::Columns(_) | Holds::Rows(_)) {
            let past = |v: f32, from: f32, to: f32| if v < from { v - from } else { (v - to).max(0.0) };
            let mut by = vec2(past(p.x, seen.body.min.x, area.max.x - BAR), past(p.y, seen.body.min.y, area.max.y - BAR));
            if matches!(self.holds, Holds::Columns(_)) {
                by.y = 0.0;
            }
            if matches!(self.holds, Holds::Rows(_)) {
                by.x = 0.0;
            }
            if by != Vec2::ZERO {
                let s = doc.sight_mut();
                s.x = (s.x + f64::from((0.3 * by.x).clamp(-40.0, 40.0))).max(0.0);
                s.y = (s.y + f64::from((0.3 * by.y).clamp(-40.0, 40.0))).max(0.0);
                ui.ctx.request_repaint();
            } else if !moved {
                return;
            }
        }
        match &mut self.holds {
            Holds::Cells => doc.extend(cell),
            Holds::Columns(from) => {
                let from = *from;
                doc.select(Area::new(at(0, from), at(ROWS - 1, cell.col)));
            }
            Holds::Rows(from) => {
                let from = *from;
                doc.select(Area::new(at(from, 0), at(cell.row, COLUMNS - 1)));
            }
            Holds::Width(_, w, x) => self.size = (*w + p.x - *x).clamp(WIDTHS.0 * self.zoom, WIDTHS.1 * self.zoom),
            Holds::Height(_, h, y) => self.size = (*h + p.y - *y).clamp(HEIGHTS.0 * self.zoom, HEIGHTS.1 * self.zoom),
            Holds::Fill(from, to) => {
                // Down or to the right, whichever is further.
                let (down, right) = (i64::from(cell.row) - i64::from(from.to.row), i64::from(cell.col) - i64::from(from.to.col));
                *to = match () {
                    () if down > 0 && down >= right => Area { to: at(cell.row, from.to.col), ..*from },
                    () if right > 0 => Area { to: at(from.to.row, cell.col), ..*from },
                    () => *from,
                };
            }
            Holds::Point => {
                if let Some(e) = &mut self.edit {
                    let own = e.sheet == doc.sheet().id;
                    let name = (!own).then(|| doc.sheet().name.clone());
                    if let Some((_, from, _)) = e.point.clone() {
                        e.point_to(name.as_deref(), from, cell);
                    }
                }
            }
            Holds::Line => {
                if let Some(e) = &mut self.edit {
                    let place = seen.rect(doc, Area::one(e.at));
                    let to = Self::look(self.zoom, ui, &[], None).at(ui, place.inset(Insets::symmetric(5.0, 0.0)), &e.line, 0.0, p.x);
                    e.line.go(to, true);
                }
            }
            _ => {}
        }
    }

    /// Makes a column as wide as what is in it.
    pub fn fit(&mut self, ui: &mut Ui, doc: &mut Doc, col: u32) {
        let a = doc.sight().area;
        let cols = if a.is_columns() && (a.from.col..=a.to.col).contains(&col) { a.from.col..=a.to.col.min(a.from.col + 200) } else { col..=col };
        let mut new = Vec::new();
        for c in cols {
            let sheet = doc.sheet();
            let texts: Vec<_> = sheet
                .cells(Area::new(at(0, c), at(ROWS - 1, c)))
                .filter(|(_, c)| !c.input.is_empty())
                .take(2000)
                .map(|(p, c)| (c.style, c.style.format.show(&doc.calc.value(sheet, p), 11, Speaks::now())))
                .collect();
            let wide = texts.iter().map(|(s, t)| {
                let style = TextStyle::new(TEXT).weight(if s.bold { Weight::Bold } else { Weight::Regular });
                ui.layout_text(&t.chars().take(SEEN).collect::<String>(), &style, None).size.x
            });
            new.push((c, wide.fold(0.0, f32::max)));
        }
        let now = doc.now;
        _ = doc.change(|d| {
            let s = d.book.sheet(now);
            for (c, w) in new {
                if w > 0.0 {
                    s.widths.insert(c, (w + 14.0).clamp(WIDTHS.0, WIDTHS.1))
                } else {
                    s.widths.remove(&c)
                };
            }
            Ok::<_, ()>(())
        });
    }

    // ---- The keyboard ----

    /// Writes what was typed into the cell. If it is wrong, it stays open and says why.
    pub fn finish(&mut self, ui: &mut Ui, doc: &mut Doc, all: bool) -> bool {
        let Some(e) = self.edit.take() else { return true };
        doc.now = doc.book.sheets.iter().position(|s| s.id == e.sheet).unwrap_or(doc.now);
        let done = doc.write(e.at, &e.line.text, all);
        self.focus = true;
        let Err(wrong) = done else { return true };
        let mut e = e;
        let text = match wrong {
            formula::Wrong::Unfinished => tr("The formula is not finished.").to_owned(),
            formula::Wrong::At(i) => {
                e.line.go((i + 1).min(e.line.text.len()), false);
                tr("The formula cannot be understood from here on.").into()
            }
            formula::Wrong::Count(name) => format!("{name}: {}", tr("The number of values in the brackets is wrong.")),
            formula::Wrong::TooLong => tr("The formula is too long.").into(),
        };
        (e.quick, e.point, e.since) = (false, None, ui.ctx.time());
        ui.toast_with(icons::WARNING, text);
        self.edit = Some(e);
        false
    }

    fn step(&mut self, doc: &mut Doc, rows: i64, cols: i64, extend: bool, far: bool) {
        let s = doc.sight();
        let from = if extend { s.end } else { s.at };
        let mut to = if far { doc.jump(from, rows.signum(), cols.signum()) } else { from.pushed(rows, cols) };
        // Whole columns stay whole.
        if extend && s.area.is_columns() {
            to.row = ROWS - 1;
            doc.select(Area::new(at(0, s.at.col), to));
        } else if extend {
            doc.extend(to);
        } else {
            doc.go(to);
        }
        self.reveal = true;
    }

    fn keys(&mut self, ui: &mut Ui, doc: &mut Doc) -> Option<Act> {
        let now = ui.ctx.time();
        let (m, mut act) = (ui.ctx.input.modifiers, None);
        let mut left = Vec::new();
        for key in ui.ctx.input.take_keys() {
            let more = if self.edit.is_some() { self.edit_key(ui, doc, key, now) } else { self.move_key(ui, doc, key, now, &mut act) };
            if !more {
                left.push(key);
            }
        }
        for key in left {
            ui.ctx.input.apply(&alovira::input::Event::Key(key), now);
        }
        let typed: String = std::mem::take(&mut ui.ctx.input.text).chars().filter(|c| !c.is_control()).collect();
        if !typed.is_empty() && !(m.command && !m.alt) {
            match &mut self.edit {
                Some(e) => {
                    e.line.insert(&typed);
                    (e.since, e.point, e.pick) = (now, None, 0);
                }
                None => self.begin(doc, Some(&typed), now),
            }
        }
        if let Some(e) = &mut self.edit
            && let Some(text) = ui.ctx.input.paste.take()
        {
            e.line.insert(text.trim_end_matches(['\n', '\r']));
            (e.since, e.point) = (now, None);
        }
        act
    }

    /// A key while a cell is written. Returns whether it did something.
    fn edit_key(&mut self, ui: &mut Ui, doc: &mut Doc, key: Key, now: f64) -> bool {
        let m = ui.ctx.input.modifiers;
        let page = 20;
        let Some(e) = &mut self.edit else { return false };
        let names = e.names();
        let word = m.ctrl || m.alt;
        let moves = match key {
            Key::Left => Some((0, -1)),
            Key::Right => Some((0, 1)),
            Key::Up => Some((-1, 0)),
            Key::Down => Some((1, 0)),
            _ => None,
        };
        e.since = now;
        if let (Some((rows, _)), false) = (moves.filter(|m| m.0 != 0), names.is_empty()) {
            e.pick = (e.pick as i64 + rows).rem_euclid(names.len() as i64) as usize;
            return true;
        }
        if let Some((rows, cols)) = moves.filter(|_| e.quick) {
            // In a formula the arrows choose a cell. Anywhere else they leave.
            let (from, to) = e.point.as_ref().filter(|p| p.0.end == e.line.caret).map_or((e.at, e.at), |p| (p.1, p.2));
            let to = if m.ctrl { doc.jump(to, rows, cols) } else { to.pushed(rows, cols) };
            let from = if m.shift { from } else { to };
            let name = (e.sheet != doc.sheet().id).then(|| doc.sheet().name.clone());
            if formula::is_formula(&format!("{} ", e.line.text)) && e.point_to(name.as_deref(), from, to) {
                self.reveal = true;
                return true;
            }
            if self.finish(ui, doc, false) {
                self.step(doc, rows, cols, false, false);
            }
            return true;
        }
        e.point = None;
        match key {
            Key::Escape => {
                doc.now = doc.book.sheets.iter().position(|s| s.id == e.sheet).unwrap_or(doc.now);
                self.edit = None;
            }
            Key::Enter if !names.is_empty() && e.pick > 0 => e.accept(names[e.pick.min(names.len() - 1)]),
            Key::Enter if m.alt => e.line.insert("\n"),
            Key::Enter => {
                if self.finish(ui, doc, m.ctrl) && !m.ctrl {
                    self.step(doc, if m.shift { -1 } else { 1 }, 0, false, false);
                }
            }
            Key::PageUp | Key::PageDown => {
                if self.finish(ui, doc, false) {
                    self.step(doc, if key == Key::PageUp { -page } else { page }, 0, false, false);
                }
            }
            Key::Left if !m.shift && !e.line.selection().is_empty() => e.line.go(e.line.selection().start, false),
            Key::Right if !m.shift && !e.line.selection().is_empty() => e.line.go(e.line.selection().end, false),
            Key::Left => e.line.go(e.line.before(word), m.shift),
            Key::Right => e.line.go(e.line.after(word), m.shift),
            Key::Home | Key::Up => e.line.go(0, m.shift),
            Key::End | Key::Down => e.line.go(e.line.text.len(), m.shift),
            Key::Backspace => e.line.delete(true, word),
            Key::Delete => e.line.delete(false, word),
            Key::Char('a') if m.command => (e.line.anchor, e.line.caret) = (0, e.line.text.len()),
            Key::Char('c' | 'x') if m.command => {
                if !e.line.selected().is_empty() {
                    ui.ctx.copy_text(e.line.selected());
                    if key == Key::Char('x') {
                        e.line.insert("");
                    }
                }
            }
            Key::Char(_) | Key::Space if !m.command => {}
            _ => return false,
        }
        true
    }

    /// F4: `A1`, `$A$1`, `A$1`, `$A1` in turn.
    pub fn fix_reference(&mut self, doc: &Doc) {
        let Some(e) = &mut self.edit else { return };
        let all = formula::references(&e.line.text, &doc.book);
        let Some((range, ..)) = all.into_iter().rfind(|(r, ..)| r.start <= e.line.caret && e.line.caret <= r.end) else { return };
        let text = &e.line.text[range.clone()];
        let (sheet, cells) = text.rsplit_once('!').map_or(("", text), |(s, c)| (s, c));
        let turned: Vec<String> = cells
            .split(':')
            .map(|c| match crate::place::Reference::parse(c) {
                Some(mut r) => {
                    (r.fixed_col, r.fixed_row) = match (r.fixed_col, r.fixed_row) {
                        (false, false) => (true, true),
                        (true, true) => (false, true),
                        (false, true) => (true, false),
                        (true, false) => (false, false),
                    };
                    r.name()
                }
                None => c.into(),
            })
            .collect();
        let new = format!("{sheet}{}{}", if sheet.is_empty() { "" } else { "!" }, turned.join(":"));
        e.line.replace(range, &new);
        e.point = None;
    }

    /// Tab: takes the name that is offered, or goes on to the next cell.
    pub fn tab(&mut self, ui: &mut Ui, doc: &mut Doc, back: bool) {
        if let Some(e) = &mut self.edit {
            let names = e.names();
            if let Some(f) = names.get(e.pick) {
                e.accept(f);
                return;
            }
        }
        if self.finish(ui, doc, false) {
            self.step(doc, 0, if back { -1 } else { 1 }, false, false);
        }
    }

    /// A key while no cell is written.
    fn move_key(&mut self, ui: &mut Ui, doc: &mut Doc, key: Key, now: f64, act: &mut Option<Act>) -> bool {
        let m = ui.ctx.input.modifiers;
        if m.alt && matches!(key, Key::Char('=')) {
            *act = Some(Act::Sum);
            return true;
        }
        let page = 20;
        match key {
            Key::Left => self.step(doc, 0, -1, m.shift, m.ctrl),
            Key::Right => self.step(doc, 0, 1, m.shift, m.ctrl),
            Key::Up => self.step(doc, -1, 0, m.shift, m.ctrl),
            Key::Down => self.step(doc, 1, 0, m.shift, m.ctrl),
            Key::PageUp | Key::PageDown if m.ctrl => *act = Some(Act::Turn(key == Key::PageUp)),
            Key::PageUp => self.step(doc, -page, 0, m.shift, false),
            Key::PageDown => self.step(doc, page, 0, m.shift, false),
            Key::Home | Key::End => {
                let (s, used) = (doc.sight(), doc.sheet().used().to);
                let row = if m.shift { s.end.row } else { s.at.row };
                let to = match (key, m.ctrl) {
                    (Key::Home, true) => at(0, 0),
                    (Key::Home, _) => at(row, 0),
                    (_, true) => used,
                    _ => at(
                        row,
                        doc.sheet()
                            .cells(Area::new(at(row, 0), at(row, COLUMNS - 1)))
                            .filter(|(_, c)| !c.input.is_empty())
                            .map(|(p, _)| p.col)
                            .max()
                            .unwrap_or(0),
                    ),
                };
                if m.shift {
                    doc.extend(to)
                } else {
                    doc.go(to)
                }
                self.reveal = true;
            }
            Key::Enter => self.step(doc, if m.shift { -1 } else { 1 }, 0, false, false),
            Key::Delete if self.chart.is_some() => *act = Some(Act::DeleteChart),
            Key::Backspace if self.chart.is_some() => *act = Some(Act::DeleteChart),
            Key::Delete => *act = Some(Act::Clear),
            Key::Backspace => self.begin(doc, Some(""), now),
            Key::Escape if self.clip.is_some() || self.chart.is_some() => (self.clip, self.chart) = (None, None),
            Key::Space if m.ctrl || m.shift => {
                let a = doc.sight().area;
                doc.select(if m.ctrl { Area::new(at(0, a.from.col), at(ROWS - 1, a.to.col)) } else { Area::new(at(a.from.row, 0), at(a.to.row, COLUMNS - 1)) });
                // The space itself is no text.
                ui.ctx.input.text.clear();
            }
            Key::Char(_) | Key::Space if !m.command => {}
            _ => return false,
        }
        true
    }

    // ---- Drawing ----

    /// The colors of the references of the cell that is written, in its text and on the sheet.
    pub fn marks(&self, doc: &Doc) -> (Vec<Span>, Vec<(u32, Area, Color)>) {
        let (mut spans, mut areas) = (Vec::new(), Vec::new());
        let Some(e) = self.edit.as_ref().filter(|e| e.line.text.starts_with('=')) else { return (spans, areas) };
        for (range, sheet, area) in formula::references(&e.line.text, &doc.book).into_iter().take(40) {
            let key = (sheet.unwrap_or(e.sheet), area);
            let c = areas.iter().find(|(s, a, _)| (*s, *a) == key).map_or_else(|| Color::hex(MARKS[areas.len() % MARKS.len()]), |x: &(u32, Area, Color)| x.2);
            areas.push((key.0, key.1, c));
            spans.push(Span::new(range, Mark { color: Some(c), ..Mark::PLAIN }));
        }
        (spans, areas)
    }

    fn look<'a>(zoom: f32, ui: &Ui, spans: &'a [Span], since: Option<f64>) -> Look<'a> {
        Look { style: TextStyle::new(TEXT * zoom), ink: ui.surface.text(), spans, since }
    }

    /// How wide the cell that is written has to be.
    fn width(ui: &mut Ui, e: &Edit, zoom: f32) -> f32 {
        Self::look(zoom, ui, &[], None).layout(ui, &e.line).size.x + 16.0
    }

    fn draw(&mut self, ui: &mut Ui, doc: &Doc, area: Rect, seen: &Seen, head: &TextStyle, focused: bool) {
        let (sheet, s, z) = (doc.sheet(), doc.sight(), self.zoom);
        let accent = ui.ctx.theme.accent;
        let (line, ink) = (ui.surface.separator(), ui.surface.text());
        let ground = if ui.surface.darkness > 0.5 { Color::hex(0x1c1c1e) } else { Color::WHITE };
        let dark = ui.surface.darkness > 0.5;
        let body = seen.body.intersect(ui.clip());
        let hair = 1.0 / ui.ctx.pixels_per_point().max(1.0);
        ui.painter().fill(body, Corners::Sharp, ground);
        for (_, x, w) in &seen.cols {
            ui.painter().clipped(body).fill(rect(x + w - hair, body.min.y, hair, body.height()), Corners::Sharp, line);
        }
        for (_, y, h) in &seen.rows {
            ui.painter().clipped(body).fill(rect(body.min.x, y + h - hair, body.width(), hair), Corners::Sharp, line);
        }
        let speaks = Speaks::now();
        // Fills first, or they would cover texts that reach over from the next cell.
        for (row, y, h) in &seen.rows {
            for (col, x, w) in &seen.cols {
                if let Some(c) = sheet.style(at(*row, *col)).fill {
                    ui.painter().clipped(body).fill(
                        rect(*x - hair, *y - hair, *w + hair, *h + hair),
                        Corners::Sharp,
                        color(c).fade(if dark { 0.85 } else { 1.0 }),
                    );
                }
            }
        }
        for p in &self.found {
            if let (Some((_, x, w)), Some((_, y, h))) = (seen.cols.iter().find(|c| c.0 == p.col), seen.rows.iter().find(|r| r.0 == p.row)) {
                let mark = ui.ctx.theme.warning.alpha(0.3);
                ui.painter().clipped(body).fill(rect(*x, *y, *w - hair, *h - hair), Corners::Sharp, mark);
            }
        }
        let first = seen.cols.first().map_or(0, |c| c.0);
        for (row, y, h) in &seen.rows {
            // A long text left of what is seen may reach into it.
            let before = (first.saturating_sub(12)..first).rev().find(|c| !sheet.input(at(*row, *c)).is_empty()).map(|c| {
                let x = seen.cols.first().map_or(0.0, |f| f.1) - ((sheet.left(first) - sheet.left(c)) * f64::from(z)) as f32;
                (c, x, sheet.width(c) * z)
            });
            for (col, x, w) in before.iter().chain(&seen.cols) {
                let p = at(*row, *col);
                let Some(cell) = sheet.cell(p).filter(|c| !c.input.is_empty()) else { continue };
                if self.edit.as_ref().is_some_and(|e| e.at == p && e.sheet == sheet.id) {
                    continue;
                }
                let v = doc.calc.value(sheet, p);
                let look = cell.style;
                let style = TextStyle::new(TEXT * z);
                let mark = Mark { weight: look.bold.then_some(Weight::Bold), italic: look.italic, underline: look.underline, ..Mark::PLAIN };
                let set = |ui: &mut Ui, text: &str| {
                    if mark == Mark::PLAIN {
                        ui.layout_text(text, &style, None)
                    } else {
                        ui.layout_marked(text, &[Span::new(0..text.len(), mark)], &style, None)
                    }
                };
                let pad = 5.0 * z.min(1.5);
                let room = w - 2.0 * pad;
                let is_number = matches!(v, Value::Number(_));
                let mut text: String = look.format.show(&v, 11, speaks);
                if text.len() > SEEN || text.contains(['\n', '\r', '\t']) {
                    text = text.chars().take(SEEN).map(|c| if c.is_control() { ' ' } else { c }).collect();
                }
                let mut layout = set(ui, &text);
                if is_number && layout.size.x > room + 1.0 {
                    // Fewer digits behind the point, and if that is not enough, no number at all.
                    let shorter = (look.format.kind == Kind::General).then(|| {
                        (3..11).rev().find_map(|d| {
                            let l = set(ui, &look.format.show(&v, d, speaks));
                            let Value::Number(n) = v else { return None };
                            (l.size.x <= room + 1.0 && (n.abs() < 10f64.powi(d as i32) || n.abs() >= 1e11)).then_some(l)
                        })
                    });
                    layout = shorter.flatten().unwrap_or_else(|| {
                        let one = set(ui, "#").size.x.max(1.0);
                        set(ui, &"#".repeat(((room / one) as usize).clamp(1, 60)))
                    });
                }
                let side = match (look.align, &v) {
                    (Align::Auto, Value::Number(_)) | (Align::Right, _) => 1.0,
                    (Align::Auto, Value::Truth(_) | Value::Fault(_)) | (Align::Center, _) => 0.5,
                    _ => 0.0,
                };
                // Texts go on over cells that are empty.
                let (mut left, mut right) = (*x, x + w);
                if matches!(v, Value::Text(_)) && layout.size.x > room {
                    let free = |c: u32| sheet.input(at(*row, c)).is_empty() && self.edit.as_ref().is_none_or(|e| e.at != at(*row, c) || e.sheet != sheet.id);
                    let mut c = *col;
                    while side < 1.0 && right < body.max.x && right < x + layout.size.x + 2.0 * pad && c + 1 < COLUMNS && free(c + 1) {
                        c += 1;
                        right += sheet.width(c) * z;
                    }
                    let mut c = *col;
                    while side > 0.0 && left > body.min.x && left > x + w - layout.size.x - 2.0 * pad && c > 0 && free(c - 1) {
                        c -= 1;
                        left -= sheet.width(c) * z;
                    }
                }
                let place =
                    vec2(x + pad + side * (room - layout.size.x).max(if side == 0.0 { 0.0 } else { room - layout.size.x }), y + 0.5 * (h - layout.size.y));
                let clip = Rect::from_min_max(vec2(left + 1.0, *y), vec2(right - 1.0, y + h)).intersect(body);
                let under = look.fill.map(|c| ground.lerp(color(c), if dark { 0.85 } else { 1.0 }));
                let own = match (look.color, under) {
                    (Some(c), u) => readable(color(c), u.unwrap_or(ground)),
                    (None, Some(u)) => u.contrasting(),
                    _ if matches!(v, Value::Fault(_)) => ui.ctx.theme.danger,
                    _ => ink,
                };
                ui.painter().clipped(clip).text(place, &layout, own);
            }
        }
        // What is selected.
        let mut paint = |a: Area, c: Color, fill: f32, width: f32| {
            let r = seen.rect(doc, a);
            let r = Rect::from_min_max(vec2(r.min.x - 1.0, r.min.y - 1.0), r.max);
            ui.painter().clipped(body).fill(r, Corners::Sharp, c.alpha(fill));
            ui.painter().clipped(body).stroke(r, Corners::Round(2.0), width, c);
        };
        let (_, marks) = self.marks(doc);
        for (_, a, c) in marks.iter().filter(|m| m.0 == sheet.id) {
            paint(*a, *c, 0.1, 1.5);
        }
        if let Some(c) = self.clip.as_ref().filter(|c| c.sheet == sheet.id && self.edit.is_none()) {
            paint(c.area, accent.lerp(ground, 0.35), 0.0, 1.5);
        }
        let quiet = if focused { accent } else { accent.lerp(ground, 0.4) };
        if self.edit.is_none() && self.chart.is_none() {
            if let Holds::Fill(_, to) = self.holds {
                paint(to, quiet, 0.06, 1.5);
            }
            if !s.area.is_one() {
                paint(s.area, quiet, 0.12, 1.5);
            }
            paint(Area::one(s.at), quiet, 0.0, 2.0);
            if !s.area.is_columns() && !s.area.is_rows() {
                let corner = seen.rect(doc, s.area).max;
                let r = Rect::from_center_size(corner, vec2(8.0, 8.0));
                ui.painter().clipped(body.expand(4.0)).fill(r, Corners::Round(2.0), quiet);
                ui.painter().clipped(body.expand(4.0)).stroke(r, Corners::Round(2.0), 1.0, ground);
            }
        }
        self.heads(ui, doc, area, seen, head);
    }

    /// The letters above the columns and the numbers beside the rows.
    fn heads(&self, ui: &mut Ui, doc: &Doc, area: Rect, seen: &Seen, head: &TextStyle) {
        let (s, accent) = (doc.sight(), ui.ctx.theme.accent);
        let (over, side) = (rect(area.min.x, area.min.y, area.width(), HEAD), rect(area.min.x, area.min.y, seen.body.min.x - area.min.x, area.height()));
        let (fill, line, ink) = (ui.surface.fill(), ui.surface.separator(), ui.surface.secondary());
        for r in [over, Rect::from_min_max(vec2(side.min.x, over.max.y), side.max)] {
            ui.painter().fill(r, Corners::Sharp, fill.fade(0.6));
        }
        let strong = accent.lerp(ui.surface.text(), 0.35);
        let bold = (*head).weight(Weight::Semibold);
        let clip = Rect::from_min_max(vec2(seen.body.min.x, area.min.y), area.max).intersect(ui.clip());
        for (i, x, w) in &seen.cols {
            let on = (s.area.from.col..=s.area.to.col).contains(i);
            let r = rect(*x, area.min.y, *w, HEAD);
            if on {
                ui.painter().clipped(clip).fill(r, Corners::Sharp, accent.alpha(if s.area.is_columns() { 0.3 } else { 0.14 }));
            }
            ui.painter().clipped(clip).fill(rect(r.max.x - 0.5, r.min.y + 6.0, 1.0, HEAD - 12.0), Corners::Sharp, line);
            let l = ui.layout_text(&column_name(*i), if on { &bold } else { head }, None);
            ui.painter().clipped(r.intersect(clip)).text_centered(r, &l, if on { strong } else { ink }, 1.0);
        }
        let clip = Rect::from_min_max(vec2(area.min.x, seen.body.min.y), area.max).intersect(ui.clip());
        for (i, y, h) in &seen.rows {
            let on = (s.area.from.row..=s.area.to.row).contains(i);
            let r = rect(area.min.x, *y, side.width(), *h);
            if on {
                ui.painter().clipped(clip).fill(r, Corners::Sharp, accent.alpha(if s.area.is_rows() { 0.3 } else { 0.14 }));
            }
            let l = ui.layout_text(&(i + 1).to_string(), if on { &bold } else { head }, None);
            ui.painter().clipped(r.intersect(clip)).text_centered(r, &l, if on { strong } else { ink }, 1.0);
        }
        for r in [rect(area.min.x, over.max.y - 1.0, area.width(), 1.0), rect(side.max.x - 1.0, area.min.y, 1.0, area.height())] {
            ui.painter().fill(r, Corners::Sharp, line);
        }
        // Where the edge goes that is dragged.
        match self.holds {
            Holds::Width(i, ..) => {
                if let Some((_, x, _)) = seen.cols.iter().find(|c| c.0 == i) {
                    ui.painter().fill(rect(x + self.size - 1.0, area.min.y, 2.0, area.height()), Corners::Sharp, accent);
                }
            }
            Holds::Height(i, ..) => {
                if let Some((_, y, _)) = seen.rows.iter().find(|c| c.0 == i) {
                    ui.painter().fill(rect(area.min.x, y + self.size - 1.0, area.width(), 2.0), Corners::Sharp, accent);
                }
            }
            _ => {}
        }
    }

    /// The cell that is being written, with help for its formula.
    fn write(&mut self, ui: &mut Ui, doc: &Doc, seen: &Seen) {
        let (spans, _) = self.marks(doc);
        let zoom = self.zoom;
        let Some(e) = &mut self.edit else { return };
        if e.sheet != doc.sheet().id {
            return;
        }
        let cell = seen.rect(doc, Area::one(e.at));
        let wide = Self::width(ui, e, zoom).max(cell.width()).min((seen.body.max.x - cell.min.x - 4.0).max(cell.width()));
        let place = rect(cell.min.x - 1.0, cell.min.y - 1.0, wide + 1.0, cell.height() + 1.0);
        let (accent, ground) = (ui.ctx.theme.accent, if ui.surface.darkness > 0.5 { Color::hex(0x2a2a2d) } else { Color::WHITE });
        let clip = seen.body;
        ui.clipped(clip, |ui| {
            ui.painter().shadow(place, Corners::Round(3.0), 10.0, Color::BLACK.alpha(0.2));
            ui.painter().fill(place, Corners::Round(3.0), ground);
            ui.painter().stroke(place, Corners::Round(3.0), 2.0, accent);
            let look = Self::look(zoom, ui, &spans, (!e.above).then_some(e.since));
            let mut scroll = if e.above { 0.0 } else { e.scroll };
            look.draw(ui, place.inset(Insets::symmetric(6.0, 1.0)), &e.line, &mut scroll);
            if !e.above {
                e.scroll = scroll;
            }
        });
        self.help(ui, place, seen.body);
    }

    /// Functions to choose from, or what the one that is written needs.
    fn help(&mut self, ui: &mut Ui, cell: Rect, body: Rect) {
        let Some(e) = &mut self.edit else { return };
        let names = e.names();
        let call = if names.is_empty() && e.line.text.starts_with('=') { formula::open_call(&e.line.text[..e.line.caret]) } else { None };
        let rows = names.len().max(usize::from(call.is_some()));
        if rows == 0 {
            return;
        }
        const ROW: f32 = 30.0;
        let width = 380.0_f32.min(ui.area().width() - 16.0);
        let tall = if call.is_some() { 58.0 } else { ROW * rows as f32 + 12.0 };
        let below = cell.max.y + 6.0 + tall < body.max.y;
        let x = cell.min.x.min(ui.area().max.x - width - 8.0).max(ui.area().min.x + 8.0);
        let place = rect(x, if below { cell.max.y + 6.0 } else { (cell.min.y - 6.0 - tall).max(body.min.y) }, width, tall);
        let mut chosen = None;
        Panel::new("functions", place).corners(Corners::Smooth(12.0)).padding(6.0).show(ui, |ui| {
            let (body, small) = (ui.ctx.theme.body().max_lines(1), ui.ctx.theme.caption().max_lines(1));
            let (ink, quiet) = (ui.surface.text(), ui.surface.secondary());
            if let Some(f) = call {
                let area = ui.available();
                let a = ui.layout_text(&f.call(), &body.weight(Weight::Semibold), Some(area.width() - 12.0));
                let b = ui.layout_text(tr(f.about), &small, Some(area.width() - 12.0));
                ui.painter().text(vec2(area.min.x + 6.0, area.min.y + 2.0), &a, ink);
                ui.painter().text(vec2(area.min.x + 6.0, area.min.y + 5.0 + a.size.y), &b, quiet);
                return;
            }
            ui.spacing = 0.0;
            for (i, f) in names.iter().enumerate() {
                let id = ui.name(("function", i));
                let r = ui.allocate_response(id, vec2(ui.available_width(), ROW), Sense::Press);
                if i == e.pick || r.hovered {
                    let fill = if i == e.pick { ui.surface.strong_fill() } else { ui.surface.fill() };
                    ui.painter().fill(r.rect, Corners::Round(8.0), fill);
                }
                let name = ui.layout_text(f.name, &body.weight(Weight::Medium), None);
                ui.painter().text(vec2(r.rect.min.x + 8.0, r.rect.center().y - 0.5 * name.size.y), &name, ink);
                let x = r.rect.min.x + 8.0 + name.size.x.max(80.0) + 10.0;
                let about = ui.layout_text(tr(f.about), &small, Some((r.rect.max.x - x - 6.0).max(20.0)));
                ui.painter().text(vec2(x, r.rect.center().y - 0.5 * about.size.y), &about, quiet);
                if r.clicked {
                    chosen = Some(*f);
                }
            }
        });
        if let Some(f) = chosen {
            e.accept(f);
            e.since = ui.ctx.time();
            self.focus = true;
        }
    }

    // ---- Charts ----

    fn charts(&mut self, ui: &mut Ui, doc: &mut Doc, seen: &Seen, act: &mut Option<Act>) {
        const TITLE: f32 = 34.0;
        let now = doc.now;
        let (sheet, all) = (doc.sheet().id, doc.sheet().charts.clone());
        for (i, c) in all.iter().enumerate() {
            let z = self.zoom;
            let mut place = rect(
                (f64::from(c.rect[0] * z) - seen.x) as f32 + seen.body.min.x,
                (f64::from(c.rect[1] * z) - seen.y) as f32 + seen.body.min.y,
                c.rect[2] * z,
                c.rect[3] * z,
            );
            if let Holds::Chart(k, by, sizes) = self.holds
                && k == i
            {
                if sizes {
                    place.max = vec2((place.max.x + by.x).max(place.min.x + 200.0 * z), (place.max.y + by.y).max(place.min.y + 150.0 * z));
                } else {
                    place =
                        place.translate(vec2(by.x.max(seen.body.min.x - seen.x as f32 - place.min.x), by.y.max(seen.body.min.y - seen.y as f32 - place.min.y)));
                }
            }
            if !place.intersects(seen.body) {
                continue;
            }
            let id = ui.name(("chart", i));
            let r = ui.interact(id, place, Sense::Drag);
            let corner = ui.interact(id.with("corner"), Rect::from_center_size(place.max, vec2(20.0, 20.0)), Sense::Drag);
            if corner.hovered || corner.held {
                ui.ctx.set_cursor(Cursor::ResizeDiagonal);
            }
            if r.pressed || corner.pressed || r.secondary_clicked {
                (self.chart, self.focus) = (Some(i), true);
            }
            for (r, sizes) in [(&r, false), (&corner, true)] {
                if r.held {
                    let by = if let Holds::Chart(k, by, s) = self.holds
                        && k == i
                        && s == sizes
                    {
                        by
                    } else {
                        Vec2::ZERO
                    };
                    self.holds = Holds::Chart(i, by + r.delta, sizes);
                } else if matches!(self.holds, Holds::Chart(k, _, s) if k == i && s == sizes) {
                    if let Holds::Chart(_, by, _) = std::mem::take(&mut self.holds)
                        && by != Vec2::ZERO
                    {
                        let x = (f64::from(place.min.x - seen.body.min.x) + seen.x) as f32 / z;
                        let y = (f64::from(place.min.y - seen.body.min.y) + seen.y) as f32 / z;
                        _ = doc.change(|d| {
                            d.book.sheet(now).charts[i].rect = [x.max(0.0), y.max(0.0), place.width() / z, place.height() / z];
                            Ok::<_, ()>(())
                        });
                    }
                    ui.ctx.request_repaint();
                }
            }
            if r.double_clicked {
                *act = Some(Act::EditChart);
            }
            let dark = ui.surface.darkness > 0.5;
            let (ground, corners) = (if dark { Color::hex(0x29292c) } else { Color::WHITE }, Corners::Smooth(14.0));
            ui.painter().shadow(place, corners, 14.0, Color::BLACK.alpha(if dark { 0.4 } else { 0.16 }));
            ui.painter().fill(place, corners, ground);
            let edge = if self.chart == Some(i) { (2.0, ui.ctx.theme.accent) } else { (1.0, ui.surface.separator()) };
            ui.painter().stroke(place, corners, edge.0, edge.1);
            let data = chart::data(&doc.book, sheet, &doc.calc, c, Speaks::now());
            let style = ui.ctx.theme.body().weight(Weight::Semibold).max_lines(1);
            let title = if c.title.is_empty() { tr(kind_name(c.kind)) } else { c.title.as_str() };
            let l = ui.layout_text(title, &style, Some((place.width() - 60.0).max(20.0)));
            let ink = ui.surface.text();
            ui.painter().text(vec2(place.min.x + 16.0, place.min.y + 0.5 * (TITLE - l.size.y) + 2.0), &l, ink);
            let menu = rect(place.max.x - 36.0, place.min.y + 5.0, 28.0, 28.0);
            ui.at(id.with("menu"), menu, |ui| {
                MenuButton::icon_only(icons::MORE).name(tr("Chart")).menu_width(200.0).show(ui, |ui| {
                    if ui.add(MenuItem::new(tr("Change chart…")).icon(icons::PENCIL)).clicked {
                        (self.chart, *act) = (Some(i), Some(Act::EditChart));
                    }
                    if ui.add(MenuItem::new(tr("Remove chart")).icon(icons::TRASH)).clicked {
                        (self.chart, *act) = (Some(i), Some(Act::DeleteChart));
                    }
                });
            });
            let inner = Rect::from_min_max(vec2(place.min.x + 14.0, place.min.y + TITLE + 4.0), vec2(place.max.x - 14.0, place.max.y - 12.0));
            ui.at(id.with("body"), inner, |ui| if c.kind == ChartKind::Pie { pie(ui, &data, inner) } else { plot(ui, title, c.kind, &data, inner) });
        }
    }
}

pub fn kind_name(k: ChartKind) -> &'static str {
    match k {
        ChartKind::Bar => "Bar chart",
        ChartKind::Line => "Line chart",
        ChartKind::Pie => "Pie chart",
    }
}

/// Colors of the rows of numbers of a chart.
fn series_color(i: usize) -> Color {
    const ALL: [u32; 8] = [0xd98324, 0x2f7fb8, 0x4f9d69, 0xb5485d, 0x7a5cb8, 0x2a9d9a, 0xc9a227, 0x7d7469];
    Color::hex(ALL[i % ALL.len()])
}

fn plot(ui: &mut Ui, title: &str, kind: ChartKind, data: &chart::Data, area: Rect) {
    let numbers: Vec<Vec<f32>> = data.series.iter().map(|(_, v)| v.iter().map(|n| *n as f32).collect()).collect();
    let labels: Vec<&str> = data.labels.iter().map(String::as_str).collect();
    let named = data.series.iter().any(|(n, _)| !n.is_empty());
    let decimals = if data.format.kind.has_decimals() { usize::from(data.format.decimals) } else { 2 };
    let most = data.series.iter().flat_map(|(_, v)| v).fold(0.0f64, |m, v| m.max(v.fract().abs()));
    let mut c = Chart::new(title).labels(&labels).height(area.height()).decimals(if most == 0.0 { 0 } else { decimals });
    for (i, ((name, _), v)) in data.series.iter().zip(&numbers).enumerate() {
        c = if kind == ChartKind::Bar { c.bars(name.as_str(), v) } else { c.line(name.as_str(), v) }.color(series_color(i));
    }
    ui.add(if named { c.legend() } else { c });
}

/// A ring with a part for each number, and what the parts are beside it.
fn pie(ui: &mut Ui, data: &chart::Data, area: Rect) {
    let Some((_, all)) = data.series.first() else { return };
    let sum: f64 = all.iter().filter(|n| **n > 0.0).sum();
    if sum <= 0.0 {
        let l = ui.layout_text(tr("There are no numbers above zero."), &ui.ctx.theme.body(), Some(area.width()));
        let ink = ui.surface.secondary();
        ui.painter().text_centered(area, &l, ink, 1.0);
        return;
    }
    let beside = area.width() > 1.3 * area.height();
    let size = if beside { area.height().min(0.5 * area.width()) } else { area.width().min(0.6 * area.height()) };
    let center = if beside { vec2(area.min.x + 0.5 * size, area.center().y) } else { vec2(area.center().x, area.min.y + 0.5 * size) };
    let width = 0.2 * size;
    let radius = 0.5 * size - 0.5 * width;
    // The ends are round, so each part ends a little earlier.
    let round = std::f32::consts::TAU * (0.5 * width / (std::f32::consts::TAU * radius));
    let mut from = 0.0f32;
    let mut parts: Vec<(usize, f64)> = all.iter().copied().enumerate().filter(|(_, n)| *n > 0.0).collect();
    // Many small ones become one.
    let mut rest = 0.0;
    if parts.len() > 8 {
        parts.sort_by(|a, b| b.1.total_cmp(&a.1));
        rest = parts.drain(7..).map(|p| p.1).sum();
    }
    let mut shown: Vec<(String, f64)> = parts.iter().map(|(i, n)| (data.labels.get(*i).cloned().unwrap_or_default(), *n)).collect();
    if rest > 0.0 {
        shown.push((tr("Others").into(), rest));
    }
    for (i, (_, n)) in shown.iter().enumerate() {
        let sweep = (n / sum) as f32 * std::f32::consts::TAU;
        let c = series_color(i);
        if shown.len() == 1 {
            ui.painter().arc(center, radius, width, 0.0, std::f32::consts::TAU, [c, c]);
        } else {
            let own = (sweep - 2.0 * round - 0.03).max(0.005);
            let w = if sweep < 2.0 * round { (width * sweep / (2.0 * round)).max(3.0) } else { width };
            ui.painter().arc(center, radius, w, from + 0.5 * (sweep - own), own, [c, c]);
        }
        from += sweep;
    }
    let (left, top, room) =
        if beside { (area.min.x + size + 20.0, area.min.y, area.width() - size - 20.0) } else { (area.min.x, area.min.y + size + 12.0, area.width()) };
    let style = ui.ctx.theme.caption().max_lines(1);
    let row = 20.0;
    let fits = ((area.max.y - top) / row).floor().max(1.0) as usize;
    let mut y = if beside { (area.center().y - 0.5 * row * shown.len().min(fits) as f32).max(top) } else { top };
    let (ink, quiet) = (ui.surface.text(), ui.surface.secondary());
    for (i, (name, n)) in shown.iter().enumerate().take(fits) {
        ui.painter().fill(Rect::from_center_size(vec2(left + 5.0, y + 0.5 * row), vec2(10.0, 10.0)), Corners::Capsule, series_color(i));
        let end = ui.layout_text(&format!("{:.0}%", 100.0 * n / sum), &style, None);
        ui.painter().text(vec2(left + room - end.size.x, y + 0.5 * (row - end.size.y)), &end, quiet);
        let l = ui.layout_text(name, &style, Some((room - end.size.x - 26.0).max(10.0)));
        ui.painter().text(vec2(left + 16.0, y + 0.5 * (row - l.size.y)), &l, ink);
        y += row;
    }
}
