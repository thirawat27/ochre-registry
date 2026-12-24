//! The pages on the screen, and the keyboard and the pointer in them.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use alovira::access::{AccessNode, Role};
use alovira::prelude::*;
use alovira::{ImageId, Key, Response};
use notepad::parts::color;
use notepad::spell::Spell;

use crate::doc::{Cell, Doc, PICTURE, Pos, pos};
use crate::pages::{DARK, Pages, Piece};
use crate::work::{Does, Work};

/// Dots of the screen in a point of paper, at full size.
const FULL: f32 = 96.0 / 72.0;
/// Between two pages, and around them.
const GAP: f32 = 18.0;
const BLINK: (f64, f64) = (0.56, 1.06);
/// How long the pages may be laid out in one frame.
const BUDGET: Duration = Duration::from_millis(12);
/// Longest side of a picture on the screen, and how many are kept.
const SIDE: u32 = 1600;
const PICTURES: usize = 40;

/// What the pointer does while it is held.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Holds {
    #[default]
    Nothing,
    Text,
    /// The bar at the side, and where it was grabbed.
    Bar(f32),
    /// The line between two columns of a table: the table, the column before it, and how far.
    Edge(u32, usize, f32),
    /// The corner of a picture, with its size at the start.
    Corner(usize, Vec2, f32),
}

struct Drawn {
    image: Option<ImageId>,
    used: u64,
}

pub struct View {
    pub pages: Pages,
    /// How large the pages are. None fits their width into the window.
    pub zoom: Option<f32>,
    /// Places to mark.
    pub found: Vec<(usize, Range<usize>)>,
    /// Marks words that are wrong.
    pub spell: Option<Spell>,
    pub id: Option<Id>,
    y: f32,
    x: f32,
    way: f32,
    holds: Holds,
    reveal: bool,
    focus: bool,
    since: f64,
    /// Where up and down go to.
    goal: Option<f32>,
    drawn: HashMap<usize, (Arc<[u8]>, Drawn)>,
    turn: u64,
    /// For which document the pages are.
    of: Option<(u64, bool)>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            pages: Pages::default(),
            zoom: None,
            found: Vec::new(),
            spell: None,
            id: None,
            y: 0.0,
            x: 0.0,
            way: 0.0,
            holds: Holds::Nothing,
            reveal: false,
            focus: true,
            since: 0.0,
            goal: None,
            drawn: HashMap::new(),
            turn: 0,
            of: None,
        }
    }
}

/// Where the pages are on the screen.
#[derive(Clone, Copy)]
struct Seen {
    area: Rect,
    /// Dots for a point.
    k: f32,
    page: Vec2,
    origin: Vec2,
    count: usize,
}

impl Seen {
    fn step(&self) -> f32 {
        self.page.y * self.k + GAP
    }

    fn corner(&self, leaf: usize) -> Vec2 {
        vec2(self.origin.x, self.origin.y + self.step() * leaf as f32)
    }

    fn height(&self) -> f32 {
        self.step() * self.count as f32 + GAP
    }

    /// The page at a point, and the place on it.
    fn at(&self, p: Vec2) -> (usize, Vec2) {
        let leaf = (((p.y - self.origin.y + 0.5 * GAP) / self.step()).floor().max(0.0) as usize).min(self.count.saturating_sub(1));
        (leaf, (p - self.corner(leaf)) / self.k)
    }

    fn rect(&self, leaf: usize, r: Rect) -> Rect {
        let c = self.corner(leaf);
        Rect::from_min_max(c + r.min * self.k, c + r.max * self.k)
    }
}

impl View {
    pub fn show_caret(&mut self) {
        self.reveal = true;
    }

    pub fn take_focus(&mut self) {
        self.focus = true;
    }

    /// Goes to a place, wherever the view was.
    pub fn go_top(&mut self) {
        (self.x, self.y, self.way, self.goal) = (0.0, 0.0, 0.0, None);
    }

    /// The page with the caret, and how many there are.
    pub fn page_of(&self, w: &Work) -> (usize, usize) {
        (self.pages.caret(w.caret.para, w.caret.at).map_or(0, |c| c.0) + 1, self.pages.leaves.len())
    }

    fn seen(&self, doc: &Doc, area: Rect) -> Seen {
        let page = vec2(doc.page.width, doc.page.height);
        let fit = ((area.width() - 2.0 * GAP) / page.x).clamp(0.3 * FULL, FULL);
        let k = self.zoom.map_or(fit, |z| z * FULL);
        let free = area.width() - page.x * k;
        let x = if free >= 2.0 * GAP { 0.5 * free } else { GAP - self.x };
        Seen { area, k, page, origin: vec2((area.min.x + x).round(), area.min.y + GAP - self.y), count: self.pages.leaves.len().max(1) }
    }

    pub fn show(&mut self, ui: &mut Ui, w: &mut Work, area: Rect) -> Response {
        let id = ui.name("pages");
        self.id = Some(id);
        let mut r = ui.interact(id, area, Sense::Drag);
        ui.focusable(&r);
        if r.pressed || r.secondary_clicked || std::mem::take(&mut self.focus) {
            ui.ctx.set_focus(Some(id));
            r.focused = true;
        }
        self.layout(ui, w);
        let mut seen = self.seen(&w.doc, area);
        if r.focused && ui.ctx.has_keyboard() {
            self.keys(ui, w, &seen);
            self.layout(ui, w);
            seen = self.seen(&w.doc, area);
        }
        self.wheel(ui, id, area, &seen);
        self.bar(ui, id, &mut seen);
        self.pointer(ui, w, &r, &seen);
        self.layout(ui, w);
        if std::mem::take(&mut self.reveal) {
            self.scroll_to_caret(w, area);
        }
        self.glide(ui, &seen);
        seen = self.seen(&w.doc, area);
        let most = (seen.height() - area.height()).max(0.0);
        // While pages are still being made, the end is not known yet.
        if self.pages.ready {
            self.y = self.y.min(most);
        } else {
            ui.ctx.request_repaint();
        }
        self.x = self.x.clamp(0.0, (seen.page.x * seen.k + 2.0 * GAP - area.width()).max(0.0));
        seen = self.seen(&w.doc, area);
        ui.clipped(area, |ui| self.draw(ui, w, &seen, r.focused));
        ui.describe(|| AccessNode::new(id, Role::MultilineTextInput, area, tr("Text")).value(w.doc.para(w.caret.para).text.clone()));
        r
    }

    fn layout(&mut self, ui: &mut Ui, w: &Work) {
        let dark = ui.surface.darkness > 0.5;
        let of = Some((w.version(), dark));
        if self.of != of || !self.pages.ready {
            self.pages.update(ui, &w.doc, dark, BUDGET);
            self.of = of;
        }
    }

    /// The document is another one.
    pub fn forget(&mut self, ctx: &mut Context) {
        for (_, (_, d)) in self.drawn.drain() {
            if let Some(i) = d.image {
                ctx.remove_image(i);
            }
        }
        (self.of, self.pages) = (None, Pages::default());
        self.found.clear();
        self.go_top();
    }

    // ---- Scrolling ----

    fn wheel(&mut self, ui: &mut Ui, id: Id, area: Rect, seen: &Seen) {
        let d = ui.ctx.wheel(id, area.intersect(ui.clip()), true, true);
        if d == Vec2::ZERO {
            return;
        }
        if ui.ctx.input.modifiers.command {
            self.set_zoom(Some(seen.k / FULL * if d.y > 0.0 { 1.1 } else { 1.0 / 1.1 }), seen);
        } else {
            self.way -= d.y;
            self.x -= d.x;
        }
        ui.ctx.request_repaint();
    }

    fn set_zoom(&mut self, to: Option<f32>, seen: &Seen) {
        let old = seen.k;
        self.zoom = to.map(|z| z.clamp(0.3, 4.0));
        let new = self.zoom.map_or(old, |z| z * FULL);
        // What is in the middle stays there.
        let half = 0.5 * seen.area.height();
        self.y = ((self.y + half) * new / old - half).max(0.0);
    }

    pub fn zoom_by(&mut self, doc: &Doc, area: Rect, by: i32) {
        let seen = self.seen(doc, area);
        self.set_zoom((by != 0).then_some(seen.k / FULL + 0.1 * by as f32), &seen);
    }

    fn glide(&mut self, ui: &mut Ui, seen: &Seen) {
        if self.way == 0.0 {
            return;
        }
        let small = self.way.abs() < 1.0 || ui.ctx.theme.reduce_motion;
        let by = if small { self.way } else { self.way * (1.0 - (-18.0 * ui.ctx.dt()).exp()) };
        self.way = if small { 0.0 } else { self.way - by };
        self.y = (self.y + by).clamp(0.0, (seen.height() - seen.area.height()).max(0.0));
        ui.ctx.request_repaint();
    }

    fn scroll_to_caret(&mut self, w: &Work, area: Rect) {
        let Some((leaf, c)) = self.pages.caret(w.caret.para, w.caret.at) else {
            // Its page is not made yet.
            self.reveal = !self.pages.ready;
            return;
        };
        let seen = self.seen(&w.doc, area);
        let r = seen.rect(leaf, c);
        let margin = 24.0_f32.min(0.2 * area.height());
        if r.min.y < area.min.y + margin {
            self.y = (self.y - (area.min.y + margin - r.min.y)).max(0.0);
        } else if r.max.y > area.max.y - margin {
            self.y += (r.max.y - area.max.y + margin).min(r.min.y - area.min.y);
        }
        if r.min.x < area.min.x + GAP {
            self.x -= area.min.x + GAP - r.min.x;
        } else if r.min.x > area.max.x - 2.0 * GAP {
            self.x += r.min.x - area.max.x + 2.0 * GAP;
        }
        self.way = 0.0;
    }

    fn bar(&mut self, ui: &mut Ui, id: Id, seen: &mut Seen) {
        let (area, all) = (seen.area, seen.height());
        let holds = matches!(self.holds, Holds::Bar(_));
        if all <= area.height() + 1.0 && !holds {
            return;
        }
        let track = area.height() - 8.0;
        let length = (track * area.height() / all).clamp(28.0_f32.min(track), track);
        let most = (all - area.height()).max(1.0);
        let top = area.min.y + 4.0;
        let y = top + (track - length) * (self.y / most).clamp(0.0, 1.0);
        let r = ui.interact(id.with("bar"), rect(area.max.x - 14.0, area.min.y, 14.0, area.height()), Sense::Drag);
        let p = r.pointer.map_or(y, |p| p.y);
        if r.pressed {
            self.holds = Holds::Bar(if (y..y + length).contains(&p) { p - y } else { 0.5 * length });
        } else if holds && !r.held {
            self.holds = Holds::Nothing;
        }
        if let Holds::Bar(grab) = self.holds
            && (r.pressed || r.delta.y != 0.0)
        {
            (self.y, self.way) = (((p - grab - top) / (track - length).max(1.0)).clamp(0.0, 1.0) * most, 0.0);
            seen.origin.y = area.min.y + GAP - self.y;
            ui.ctx.request_repaint();
        }
        let on = ui.ctx.animate(id.with("bar on"), if r.hovered || r.held { 1.0 } else { 0.5 }, Motion::SMOOTH);
        let ink = Color::BLACK.alpha(0.38).lerp(Color::WHITE.alpha(0.45), ui.surface.darkness);
        let thumb = rect(area.max.x - 10.0, y, 7.0, length);
        ui.layer(alovira::context::Order::Bar, id.with("thumb"), thumb, ui.surface, |ui| {
            ui.painter().fill(thumb, Corners::Capsule, ink.fade(on.clamp(0.0, 1.0)))
        });
    }

    // ---- The pointer ----

    /// The line between two columns at a point.
    fn edge(&self, doc: &Doc, leaf: usize, p: Vec2, k: f32) -> Option<(u32, usize)> {
        let near = |c: &&(Cell, Rect)| (c.1.max.x - p.x).abs() < 4.0 / k && p.y >= c.1.min.y && p.y <= c.1.max.y;
        let (c, _) = self.pages.leaves.get(leaf)?.cells.iter().find(near)?;
        let last = doc.tables.get(&c.table)?.cols.len() - 1;
        (usize::from(c.col) < last).then_some((c.table, c.col.into()))
    }

    /// The corner of the picture that is selected.
    fn corner(&self, w: &Work, seen: &Seen) -> Option<(usize, Rect)> {
        let (from, to) = w.selection();
        if from.para != to.para || from == to || w.doc.para(from.para).picture.is_none() {
            return None;
        }
        let (leaf, i) = self.pages.piece_of(from.para, 0)?;
        Some((from.para, seen.rect(leaf, picture_of(&self.pages.leaves[leaf].pieces[i])?)))
    }

    fn pointer(&mut self, ui: &mut Ui, w: &mut Work, r: &Response, seen: &Seen) {
        let Some(p) = r.pointer else { return };
        let now = ui.ctx.time();
        let (leaf, on) = seen.at(p);
        let corner = self.corner(w, seen);
        let on_corner = corner.is_some_and(|c| (c.1.max - p).length() < 12.0);
        let edge = self.edge(&w.doc, leaf, on, seen.k);
        if r.hovered || r.held {
            ui.ctx.set_cursor(match self.holds {
                Holds::Corner(..) => Cursor::ResizeDiagonal,
                Holds::Edge(..) => Cursor::ResizeHorizontal,
                Holds::Nothing if on_corner => Cursor::ResizeDiagonal,
                Holds::Nothing if edge.is_some() => Cursor::ResizeHorizontal,
                _ => Cursor::Text,
            });
        }
        let place = self.pages.at(leaf, on).map(|(para, at)| pos(para, at));
        if r.secondary_clicked {
            let (from, to) = w.selection();
            if let Some(q) = place.filter(|q| from == to || *q < from || *q > to) {
                w.go(q, false);
                self.select_picture(w, leaf, on);
            }
            return;
        }
        if r.pressed {
            (self.goal, self.since) = (None, now);
            if on_corner
                && let Some((i, _)) = corner
                && let Some(own) = &w.doc.para(i).picture
            {
                self.holds = Holds::Corner(i, vec2(own.width, own.height), p.x);
                return;
            }
            if let Some((table, col)) = edge {
                self.holds = Holds::Edge(table, col, 0.0);
                return;
            }
            let Some(q) = place else { return };
            if r.double_clicked {
                w.select_word(q);
                self.holds = Holds::Nothing;
                return;
            }
            w.go(q, ui.ctx.input.modifiers.shift);
            self.holds = Holds::Text;
            if !ui.ctx.input.modifiers.shift && self.select_picture(w, leaf, on) {
                self.holds = Holds::Nothing;
            }
            return;
        }
        match self.holds {
            Holds::Text if r.held => {
                // Going on past the edge keeps scrolling.
                let past = if p.y < seen.area.min.y { p.y - seen.area.min.y } else { (p.y - seen.area.max.y).max(0.0) };
                if past != 0.0 {
                    self.y = (self.y + (0.3 * past).clamp(-40.0, 40.0)).clamp(0.0, (seen.height() - seen.area.height()).max(0.0));
                    ui.ctx.request_repaint();
                }
                if let Some(q) = place.filter(|q| *q != w.caret && (r.delta != Vec2::ZERO || past != 0.0)) {
                    w.go(q, true);
                }
            }
            Holds::Edge(table, col, by) if r.held => self.holds = Holds::Edge(table, col, by + r.delta.x / seen.k),
            Holds::Edge(table, col, by) => {
                self.holds = Holds::Nothing;
                let part = by / w.doc.page.room().0;
                if part != 0.0 {
                    w.change(Does::Other, now, |w| {
                        if let Some(t) = w.doc.tables.get_mut(&table).map(Arc::make_mut) {
                            let (a, b) = (t.cols[col], t.cols[col + 1]);
                            let least = 0.03_f32.min(a).min(b);
                            let part = part.clamp(least - a, b - least);
                            (t.cols[col], t.cols[col + 1]) = (a + part, b - part);
                        }
                    });
                }
            }
            Holds::Corner(i, size, start) if !r.held => {
                self.holds = Holds::Nothing;
                let size = resized(size, (p.x - start) / seen.k);
                if size.x > 0.0 && p.x != start && w.doc.para(i).picture.is_some() {
                    w.change(Does::Other, now, |w| {
                        if let Some(own) = &mut w.doc.edit(i).picture {
                            (own.width, own.height) = (size.x, size.y);
                        }
                    });
                }
            }
            Holds::Text if !r.held => self.holds = Holds::Nothing,
            _ => {}
        }
    }

    /// Selects a picture that is at a point.
    fn select_picture(&self, w: &mut Work, leaf: usize, p: Vec2) -> bool {
        let of = |x: &&Piece| picture_of(x).is_some_and(|r| r.contains(p));
        let Some(i) = self.pages.leaves.get(leaf).and_then(|l| l.pieces.iter().find(of)).map(|x| x.para) else { return false };
        w.go(pos(i, 0), false);
        w.go(pos(i, PICTURE.len()), true);
        true
    }

    // ---- The keyboard ----

    fn keys(&mut self, ui: &mut Ui, w: &mut Work, seen: &Seen) {
        let now = ui.ctx.time();
        let m = ui.ctx.input.modifiers;
        let mut left = Vec::new();
        let mut any = false;
        for key in ui.ctx.input.take_keys() {
            if self.key(ui, w, key, seen, now) {
                any = true;
            } else {
                left.push(key);
            }
        }
        for key in left {
            ui.ctx.input.apply(&alovira::input::Event::Key(key), now);
        }
        let typed: String = std::mem::take(&mut ui.ctx.input.text).chars().filter(|c| !c.is_control()).collect();
        if !typed.is_empty() && (!m.command || m.alt) {
            w.write(&typed, now);
            (any, self.goal) = (true, None);
        }
        if any {
            (self.reveal, self.since) = (true, now);
        }
    }

    fn key(&mut self, ui: &mut Ui, w: &mut Work, key: Key, seen: &Seen, now: f64) -> bool {
        let m = ui.ctx.input.modifiers;
        let word = m.ctrl || m.alt;
        if !matches!(key, Key::Up | Key::Down | Key::PageUp | Key::PageDown) {
            self.goal = None;
        }
        let (from, to) = w.selection();
        match key {
            Key::Left if from != to && !m.shift => w.go(from, false),
            Key::Right if from != to && !m.shift => w.go(to, false),
            Key::Left => w.go(w.before(w.caret, word), m.shift),
            Key::Right => w.go(w.after(w.caret, word), m.shift),
            Key::Up | Key::Down | Key::PageUp | Key::PageDown => {
                let up = matches!(key, Key::Up | Key::PageUp);
                let far = if matches!(key, Key::PageUp | Key::PageDown) { 0.85 * seen.area.height() / seen.k } else { 0.0 };
                self.layout(ui, w);
                let to = self.beside(w, up, far);
                w.go(to, m.shift);
            }
            Key::Home if m.ctrl => w.go(Pos::default(), m.shift),
            Key::End if m.ctrl => w.go(w.doc.end(), m.shift),
            Key::Home | Key::End => {
                self.layout(ui, w);
                let q = w.caret;
                let Some((leaf, i)) = self.pages.piece_of(q.para, q.at) else { return true };
                let laid = &self.pages.leaves[leaf].pieces[i].laid;
                let row = laid.row_of(q.at);
                let at = if key == Key::Home { laid.rows[row].range.start } else { laid.at(row, f32::MAX) };
                w.go(pos(q.para, at), m.shift);
            }
            Key::Enter if m.ctrl => {
                w.enter(now);
                w.arrange(now, &|s| s.breaks = true);
            }
            Key::Enter => w.enter(now),
            Key::Backspace | Key::Delete => w.delete(key == Key::Backspace, word, now),
            Key::Char(_) | Key::Space if !m.command => {}
            _ => return false,
        }
        true
    }

    /// The place above or below the caret, a line or some points away.
    fn beside(&mut self, w: &Work, up: bool, far: f32) -> Pos {
        let Some((leaf, i)) = self.pages.piece_of(w.caret.para, w.caret.at) else { return w.caret };
        let piece = &self.pages.leaves[leaf].pieces[i];
        let c = piece.laid.caret(w.caret.at).translate(piece.at);
        let x = *self.goal.get_or_insert(c.min.x);
        let row = piece.laid.row_of(w.caret.at);
        // Within the paragraph on this page the line is known.
        if far == 0.0 {
            let next = if up { row.checked_sub(1) } else { Some(row + 1) };
            if let Some(next) = next.filter(|n| piece.rows.contains(n)) {
                return pos(piece.para, piece.laid.at(next, x - piece.at.x));
            }
        }
        let own = w.doc.para(w.caret.para).cell;
        let y = if up { c.min.y - far } else { c.max.y + far };
        // The nearest line in that direction, in the same column of a table before others.
        let near = |leaf: usize, y: f32| {
            let score = |p: &Piece| {
                let gap = if up { y - p.bottom() } else { p.top() - y };
                let cell = w.doc.para(p.para).cell;
                let side = u8::from(cell.is_some() && cell.zip(own).is_none_or(|(a, b)| a.table != b.table || a.col != b.col) && !self.holds_x(leaf, p, x));
                (side, gap)
            };
            let fits = |p: &&Piece| (if up { p.top() < y - 0.5 } else { p.bottom() > y + 0.5 }) && score(p).0 == 0;
            let gap = |p: &Piece| score(p).1.max(0.0);
            self.pages.leaves[leaf].pieces.iter().filter(fits).min_by(|a, b| gap(a).total_cmp(&gap(b)))
        };
        let found = near(leaf, y).or_else(|| {
            let (other, y) = if up { (leaf.checked_sub(1)?, f32::MAX) } else { (leaf + 1, f32::MIN) };
            (other < self.pages.leaves.len()).then(|| near(other, y))?
        });
        let Some(p) = found else { return if up { Pos::default() } else { w.doc.end() } };
        let rows = &p.laid.rows;
        let row = if up {
            p.rows.clone().rev().find(|r| p.at.y + rows[*r].top < y - 0.5).unwrap_or(p.rows.end - 1)
        } else {
            p.rows.clone().find(|r| p.at.y + rows[*r].top + rows[*r].height > y + 0.5).unwrap_or(p.rows.start)
        };
        pos(p.para, p.laid.at(row, x - p.at.x))
    }

    /// Whether the cell of a piece is above or below a place.
    fn holds_x(&self, leaf: usize, p: &Piece, x: f32) -> bool {
        let inside = |c: &&(Cell, Rect)| c.1.contains(vec2(p.at.x + 1.0, p.top() + 1.0));
        self.pages.leaves[leaf].cells.iter().find(inside).is_some_and(|c| x >= c.1.min.x && x < c.1.max.x)
    }

    // ---- Drawing ----

    fn draw(&mut self, ui: &mut Ui, w: &Work, seen: &Seen, focused: bool) {
        self.turn += 1;
        let dark = ui.surface.darkness > 0.5;
        let (paper, ink) = if dark { (DARK, Color::hex(0xecebe9)) } else { (Color::WHITE, Color::hex(0x1c1b1a)) };
        let accent = ui.ctx.theme.accent;
        let first = seen.at(seen.area.min).0;
        let last = seen.at(seen.area.max).0;
        let (from, to) = w.selection();
        let mut spell = self.spell.take();
        let danger = ui.ctx.theme.danger;
        for leaf in first..=last.min(self.pages.leaves.len().saturating_sub(1)) {
            let place = Rect::from_min_size(seen.corner(leaf), seen.page * seen.k);
            ui.painter().shadow(place, Corners::Round(2.0), 10.0, Color::BLACK.alpha(if dark { 0.4 } else { 0.13 }));
            ui.painter().fill(place, Corners::Round(2.0), paper);
            let line = ink.alpha(0.38);
            for (a, b) in &self.pages.leaves[leaf].rules {
                let r = seen.rect(leaf, Rect::from_min_max(*a, *b));
                ui.painter().fill(Rect::from_min_max(r.min - vec2(0.5, 0.5), r.max + vec2(0.5, 0.5)), Corners::Sharp, line);
            }
            for i in 0..self.pages.leaves[leaf].pieces.len() {
                let p = self.pages.leaves[leaf].pieces[i].clone();
                let shown = seen.rect(leaf, Rect::from_min_max(vec2(p.at.x, p.top()), vec2(p.at.x + 1.0, p.bottom())));
                if shown.max.y < seen.area.min.y - 20.0 || shown.min.y > seen.area.max.y + 20.0 {
                    continue;
                }
                let para = &w.doc.paras[p.para];
                let at = seen.corner(leaf) + p.at * seen.k;
                let k = seen.k;
                let strip = |row: usize, part: &Range<usize>, top: f32, high: f32| {
                    let (a, b) = p.laid.span(row, part);
                    Rect::from_min_max(at + vec2(a, top) * k, at + vec2(b.max(a), top + high) * k)
                };
                if let Some(own) = &para.picture {
                    let Some(mut r) = picture_of(&p).map(|r| seen.rect(leaf, r)) else { continue };
                    if let Holds::Corner(n, size, start) = self.holds
                        && n == p.para
                        && let Some(at) = ui.ctx.input.pointer
                    {
                        r.max = r.min + resized(size, (at.x - start) / k) * k;
                    }
                    match self.image(ui.ctx, &own.file) {
                        Some(i) => ui.painter().image(r, Corners::Sharp, i),
                        None => ui.painter().fill(r, Corners::Sharp, ink.alpha(0.12)),
                    }
                    if from < to && from <= pos(p.para, 0) && to >= pos(p.para, para.len()) {
                        ui.painter().fill(r, Corners::Sharp, accent.alpha(0.18));
                        ui.painter().stroke(r, Corners::Sharp, 2.0, accent);
                        if from.para == to.para {
                            let knob = Rect::from_center_size(r.max, vec2(12.0, 12.0));
                            ui.painter().fill(knob, Corners::Capsule, accent);
                            ui.painter().stroke(knob, Corners::Capsule, 2.0, paper);
                        }
                    }
                    continue;
                }
                // What is behind the letters.
                for row in p.rows.clone() {
                    let line = &p.laid.rows[row];
                    for (r, look) in para.parts(line.range.clone()) {
                        if let Some(c) = look.marker {
                            let area = strip(row, &r, line.top, line.height);
                            ui.painter().fill(area, Corners::Sharp, color(c));
                        }
                    }
                    let all = self.found.partition_point(|f| f.0 < p.para);
                    for (_, f) in self.found[all..].iter().take_while(|f| f.0 == p.para) {
                        let part = f.start.max(line.range.start)..f.end.min(line.range.end);
                        if part.start < part.end {
                            let mark = ui.ctx.theme.warning.alpha(0.35);
                            ui.painter().fill(strip(row, &part, line.top, line.height), Corners::Round(2.0), mark);
                        }
                    }
                    let (a, b) = (from.max(pos(p.para, line.range.start)), to.min(pos(p.para, line.range.end)));
                    let ends = to.para > p.para && row + 1 == p.laid.rows.len() && from <= pos(p.para, para.len());
                    if a < b || ends {
                        let mut r = strip(row, &(if a < b { a.at..b.at } else { para.len()..para.len() }), line.top, line.height);
                        // The end of a paragraph is a letter too.
                        r.max.x += if ends { 5.0 } else { 0.0 };
                        ui.painter().fill(r, Corners::Round(2.0), accent.alpha(if focused { 0.32 } else { 0.2 }));
                    }
                }
                if let Some(sign) = &p.sign {
                    let look = para.look_at(0);
                    let size = look.size.unwrap_or(para.set.kind.size());
                    let l = ui.layout_text(
                        sign,
                        &TextStyle::new(size).weight(if look.bold || para.set.kind.is_bold() { Weight::Semibold } else { Weight::Regular }),
                        None,
                    );
                    let base = l.glyphs.first().map_or(0.8 * l.size.y, |g| g.position.y);
                    let x = p.laid.caret(0).min.x.min(p.laid.indent) - 6.0 - l.size.x;
                    ui.painter().text_scaled(at + vec2(x, p.laid.rows[0].base - base) * k, &l, ink, k);
                }
                ui.painter().text_scaled(at + vec2(p.laid.indent, 0.0) * k, &p.text, ink, k);
                for row in p.rows.clone() {
                    let line = &p.laid.rows[row];
                    // A line under the space at the end would stand out.
                    let seen_end = line.range.start + para.text[line.range.clone()].trim_end().len();
                    for (r, look) in para.parts(line.range.start..seen_end) {
                        let size = look.size.unwrap_or(para.set.kind.size());
                        let thick = (0.07 * size).max(1.0 / k);
                        let own = look.color.map_or(ink, |c| notepad::parts::readable(color(c), look.marker.map_or(paper, color)));
                        for (on, y) in [(look.underline, 0.13), (look.strike, -0.3)] {
                            if on {
                                ui.painter().fill(strip(row, &r, line.base + y * size, thick), Corners::Sharp, own);
                            }
                        }
                    }
                    if let Some(spell) = &mut spell {
                        // The word that is being typed is not finished.
                        let writes = (w.caret.para == p.para && from == to).then_some(w.caret.at);
                        for (a, z) in spell.wrong(&para.text, line.range.start, seen_end).into_iter().filter(|x| Some(x.1) != writes) {
                            let r = strip(row, &(a.max(line.range.start)..z.min(line.range.end)), line.base + 1.6, 1.8);
                            let n = (r.width() / (2.0 * r.height())).floor().max(1.0);
                            for i in 0..n as usize {
                                let c = vec2(r.min.x + r.width() * (i as f32 + 0.5) / n, r.center().y);
                                ui.painter().fill(Rect::from_center_size(c, vec2(r.height(), r.height())), Corners::Capsule, danger);
                            }
                        }
                    }
                }
            }
        }
        if let Some(mut spell) = spell {
            spell.ask();
            self.spell = Some(spell);
        }
        if let Holds::Edge(table, col, by) = self.holds {
            for (leaf, l) in self.pages.leaves.iter().enumerate().take(last + 1).skip(first) {
                for (_, r) in l.cells.iter().filter(|c| c.0.table == table && usize::from(c.0.col) == col) {
                    let r = seen.rect(leaf, rect(r.max.x + by, r.min.y, 0.0, r.height()));
                    ui.painter().fill(rect(r.min.x - 1.0, r.min.y, 2.0, r.height()), Corners::Sharp, accent);
                }
            }
        }
        self.caret(ui, w, seen, focused, accent);
        self.tidy(ui.ctx);
    }

    fn caret(&self, ui: &mut Ui, w: &Work, seen: &Seen, focused: bool, accent: Color) {
        if !focused || !ui.ctx.input.focused || w.has_selection() {
            return;
        }
        let Some((leaf, c)) = self.pages.caret(w.caret.para, w.caret.at) else { return };
        let r = seen.rect(leaf, c);
        let t = (ui.ctx.time() - self.since).rem_euclid(BLINK.1);
        if t < BLINK.0 {
            // As high as the letters that come next, and not as the line.
            let kind = w.doc.para(w.caret.para).set.kind;
            let high = (1.25 * w.look().size.unwrap_or(kind.size()) * seen.k).min(r.height());
            let slant = if w.look().bold { 2.6 } else { 2.0 };
            ui.painter().fill(rect(r.min.x - 1.0, r.max.y - high - 0.5 * (r.height() - high).min(4.0), slant, high), Corners::Round(1.0), accent);
        }
        let next = if t < BLINK.0 { BLINK.0 - t } else { BLINK.1 - t };
        ui.ctx.request_repaint_after(Duration::from_secs_f64(next.max(0.001)));
        ui.ctx.set_text_caret(rect(r.min.x, r.min.y, 1.0, r.height()));
    }

    /// The picture for the screen, which is read when it is first seen.
    fn image(&mut self, ctx: &mut Context, file: &Arc<[u8]>) -> Option<ImageId> {
        let turn = self.turn;
        let (_, d) = self.drawn.entry(file.as_ptr() as usize).or_insert_with(|| {
            let image = image::decode(file).ok().and_then(|i| {
                let k = SIDE as f32 / i.width.max(i.height) as f32;
                let i = if k < 1.0 { i.scaled(((i.width as f32 * k) as u32).max(1), ((i.height as f32 * k) as u32).max(1)) } else { i };
                let rgba = i.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]).collect();
                ctx.add_image(i.width, i.height, rgba)
            });
            (file.clone(), Drawn { image, used: turn })
        });
        d.used = turn;
        d.image
    }

    /// Lets go of the pictures that were not seen for the longest time.
    fn tidy(&mut self, ctx: &mut Context) {
        while self.drawn.len() > PICTURES {
            let Some(old) = self.drawn.iter().filter(|d| d.1.1.used < self.turn).min_by_key(|d| d.1.1.used).map(|d| *d.0) else { return };
            if let Some(i) = self.drawn.remove(&old).and_then(|d| d.1.image) {
                ctx.remove_image(i);
            }
        }
    }
}

/// Where the picture of a piece is on its page.
fn picture_of(p: &Piece) -> Option<Rect> {
    let size = p.laid.picture?;
    let c = p.laid.caret(0);
    Some(Rect::from_min_size(p.at + c.min, size))
}

/// The size of a picture when its corner is moved.
fn resized(size: Vec2, by: f32) -> Vec2 {
    let wide = (size.x + by).clamp(12.0, 2000.0);
    vec2(wide, size.y * wide / size.x.max(1.0))
}
