//! The window of the app that is being made. Its parts are the widgets that it will have; above
//! them lies a sheet that takes the pointer: it chooses, moves and resizes.

use std::collections::HashMap;

use alovira::prelude::*;
use alovira::{Response, icons, kit};

use crate::look::sign;
use crate::model::{GRID, Kind, MAX_PARTS, Page, Part, Project, Trait};
use crate::work::Work;

/// The title bar that is drawn above the page.
const BAR: f32 = 36.0;
/// How near something has to be to snap, in points of the screen.
const REACH: f32 = 6.0;
const HANDLE: f32 = 8.0;
/// The room at the edges of a page that things snap to.
const MARGIN: i32 = 24;
pub const LEAST: i32 = 12;

/// Left, top, width and height.
type Place = [i32; 4];

/// A line that something has snapped to: whether it goes down, where, and from where to where.
pub type Guide = (bool, i32, i32, i32);

enum Drag {
    /// From where, and where the parts were.
    Move(Vec2, Vec<(usize, i32, i32)>, bool),
    /// The part, from where, where it was, and which edges.
    Size(usize, Vec2, Place, (i32, i32)),
    Band(Vec2, Vec2),
}

#[derive(Default)]
pub struct Canvas {
    /// The sheet, which has the focus after a click on it.
    sheet: Option<Id>,
    drag: Option<Drag>,
    guides: Vec<Guide>,
    /// A new part on its way from the palette.
    pub carried: Option<Kind>,
    /// Where the page is, and its scale.
    origin: Vec2,
    scale: f32,
    pictures: HashMap<String, Option<(ImageId, Vec2)>>,
}

fn place(p: &Part) -> Place {
    [p.x, p.y, p.w, p.h]
}

/// The smallest place around all of them.
pub fn around(all: impl IntoIterator<Item = Place>) -> Option<Place> {
    let ends = |p: Place| [p[0], p[1], p[0] + p[2], p[1] + p[3]];
    let r = all.into_iter().map(ends).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])?;
    Some([r[0], r[1], r[2] - r[0], r[3] - r[1]])
}

/// How far `at` (some places of one thing) has to go to reach one of `wanted`.
fn nearest(at: &[i32], wanted: &[i32], reach: i32) -> Option<(i32, i32)> {
    at.iter().flat_map(|a| wanted.iter().map(move |w| (w - a, *w))).filter(|(d, _)| d.abs() <= reach).min_by_key(|(d, _)| d.abs())
}

/// Lines along one axis that things snap to.
fn lines(size: i32, axis: usize, others: &[Place]) -> Vec<i32> {
    let mut all = vec![MARGIN, size / 2, size - MARGIN];
    all.extend(others.iter().flat_map(|o| [o[axis], o[axis] + o[axis + 2] / 2, o[axis] + o[axis + 2]]));
    all
}

fn guide(axis: usize, line: i32, of: Place, others: &[Place], page: (i32, i32)) -> Guide {
    let across = 1 - axis;
    let touching = others.iter().copied().filter(|o| [o[axis], o[axis] + o[axis + 2] / 2, o[axis] + o[axis + 2]].contains(&line));
    let all = around(touching).and_then(|t| around([t, of]));
    let (from, to) = all.map_or((0, if axis == 0 { page.1 } else { page.0 }), |a| (a[across], a[across] + a[across + 2]));
    (axis == 0, line, from, to)
}

/// Where something of this size and place goes: to a line of another part, or to the grid.
pub fn snap(mut at: Place, others: &[Place], page: (i32, i32), reach: i32, free: bool) -> (Place, Vec<Guide>) {
    let mut guides = Vec::new();
    for axis in [0, 1] {
        let size = if axis == 0 { page.0 } else { page.1 };
        let from = at[axis];
        if !free {
            let all = lines(size, axis, others);
            // The margins are for edges, not for the middle of something.
            let edges = nearest(&[from, from + at[axis + 2]], &all, reach);
            let middle = nearest(&[from + at[axis + 2] / 2], &all[1..], reach).filter(|m| m.1 != size - MARGIN);
            match [edges, middle].into_iter().flatten().min_by_key(|n| n.0.abs()) {
                Some((by, line)) => {
                    at[axis] += by;
                    guides.push((axis, line));
                }
                None => at[axis] = (from as f32 / GRID as f32).round() as i32 * GRID,
            }
        }
        at[axis] = at[axis].min(size - at[axis + 2]).max(0);
    }
    (at, guides.into_iter().map(|(a, l)| guide(a, l, at, others, page)).collect())
}

/// The same for an edge or a corner that is dragged.
pub fn stretch(was: Place, edges: (i32, i32), by: (i32, i32), others: &[Place], page: (i32, i32), reach: i32, free: bool) -> (Place, Vec<Guide>) {
    let mut at = was;
    let mut guides = Vec::new();
    for (axis, edge, by, size) in [(0, edges.0, by.0, page.0), (1, edges.1, by.1, page.1)] {
        if edge == 0 {
            continue;
        }
        let (from, to) = (was[axis], was[axis] + was[axis + 2]);
        let mut now = if edge < 0 { from + by } else { to + by };
        if !free {
            match nearest(&[now], &lines(size, axis, others), reach) {
                Some((d, line)) => {
                    now += d;
                    guides.push((axis, line));
                }
                None => now = (now as f32 / GRID as f32).round() as i32 * GRID,
            }
        }
        if edge < 0 {
            at[axis] = now.clamp(0, (to - LEAST).max(0));
            at[axis + 2] = to - at[axis];
        } else {
            at[axis + 2] = now.min(size).max(from + LEAST) - from;
        }
    }
    (at, guides.into_iter().map(|(a, l)| guide(a, l, at, others, page)).collect())
}

fn rgba(pixels: &[u32]) -> Vec<u8> {
    pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]).collect()
}

/// A free place for a new part: below what is there, or where something is left.
pub fn free_place(page: &Page, size: (i32, i32), window: (i32, i32)) -> (i32, i32) {
    let hits =
        |x: i32, y: i32| page.parts.iter().filter(|p| !p.kind.is_hidden()).any(|p| x < p.x + p.w && p.x < x + size.0 && y < p.y + p.h && p.y < y + size.1);
    for y in (16..(window.1 - size.1).max(17)).step_by(GRID as usize) {
        for x in (MARGIN..(window.0 - size.0).max(MARGIN + 1)).step_by(2 * GRID as usize) {
            if !hits(x, y) {
                return (x, y);
            }
        }
    }
    (MARGIN.min((window.0 - size.0).max(0)), MARGIN.min((window.1 - size.1).max(0)))
}

/// Where chosen parts are lined up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
    Across,
    Down,
    Width,
    Height,
}

pub fn align(page: &mut Page, chosen: &[usize], how: Align) {
    let mut own: Vec<usize> = chosen.iter().copied().filter(|i| page.parts.get(*i).is_some_and(|p| !p.kind.is_hidden())).collect();
    let Some(all) = around(own.iter().map(|i| place(&page.parts[*i]))) else { return };
    let (widest, highest) = own.iter().fold((0, 0), |m, i| (m.0.max(page.parts[*i].w), m.1.max(page.parts[*i].h)));
    if let Align::Across | Align::Down = how {
        // The first and the last one stay, and the gaps between become the same.
        let axis = usize::from(how == Align::Down);
        own.sort_by_key(|i| place(&page.parts[*i])[axis]);
        let sum: i32 = own.iter().map(|i| place(&page.parts[*i])[axis + 2]).sum();
        let gaps = own.len() as i32 - 1;
        let mut at = all[axis];
        let mut left = all[axis + 2] - sum;
        for (n, i) in own.iter().enumerate() {
            let p = &mut page.parts[*i];
            *(if axis == 0 { &mut p.x } else { &mut p.y }) = at.max(0);
            let gap = left / (gaps - n as i32).max(1);
            left -= gap;
            at += if axis == 0 { p.w } else { p.h } + gap;
        }
        return;
    }
    for i in own {
        let p = &mut page.parts[i];
        match how {
            Align::Left => p.x = all[0],
            Align::Center => p.x = all[0] + (all[2] - p.w) / 2,
            Align::Right => p.x = all[0] + all[2] - p.w,
            Align::Top => p.y = all[1],
            Align::Middle => p.y = all[1] + (all[3] - p.h) / 2,
            Align::Bottom => p.y = all[1] + all[3] - p.h,
            Align::Width => p.w = widest,
            Align::Height => p.h = highest,
            Align::Across | Align::Down => {}
        }
    }
}

/// A part as the app will show it. It takes no input.
pub fn draw(ui: &mut Ui, p: &Part, thai: bool, picture: Option<(ImageId, Vec2)>) {
    let (w, h) = (p.w as f32, p.h as f32);
    let text = p.text.shown(thai);
    ui.spacing = 12.0;
    let (all, s) = (ui.area(), ui.surface);
    let titled = |ui: &mut Ui| {
        if !text.is_empty() {
            ui.secondary(text);
        }
    };
    let mut start = p.start;
    match p.kind {
        Kind::Label => {
            let size = [ui.ctx.theme.body_size, ui.ctx.theme.body_size, crate::basic::SMALL as f32, crate::basic::TITLE as f32][p.look.min(3)];
            let style = TextStyle::new(size).weight(if matches!(p.look, 1 | 3) { Weight::Bold } else { Weight::Regular });
            let l = ui.layout_text(if text.is_empty() { &p.name } else { text }, &style, Some(w));
            let ink = if text.is_empty() { ui.surface.tertiary() } else { p.ink.map_or(ui.surface.text(), Color::hex) };
            ui.painter().text(all.min, &l, ink);
        }
        Kind::Button => {
            let b = Button::new(text).width(w).id("button");
            ui.add(if p.look > 0 { b.prominent() } else { b });
        }
        Kind::Field => {
            ui.add(TextField::new(text, &mut String::new()).name(text).width(w));
        }
        Kind::Area => {
            let rows = ((h - 16.0) / 18.0).max(1.0) as usize;
            ui.add(TextField::new(text, &mut String::new()).name(text).width(w).rows(rows));
        }
        Kind::Number => {
            titled(ui);
            ui.add(NumberField::new(text, &mut start).range(p.low..=p.high.max(p.low)).width(w));
        }
        Kind::Check => _ = ui.checkbox(text, &mut { p.on }),
        Kind::Switch => _ = ui.toggle(text, &mut { p.on }),
        Kind::Slider => {
            titled(ui);
            ui.add(Slider::new(text, &mut start, p.low..=p.high.max(p.low)).width(w));
        }
        Kind::Choice => {
            titled(ui);
            let rows: Vec<&str> = p.items.shown(thai).split('|').collect();
            let mut now = if p.start >= 1.0 { p.start as usize - 1 } else { usize::MAX };
            ComboBox::new(text, &mut now, &rows).width(w).show(ui);
        }
        Kind::List => {
            let r = rect(all.min.x, all.min.y, w, h);
            ui.painter().fill(r, Corners::Round(10.0), s.fill());
            let style = ui.ctx.theme.body().max_lines(1);
            for (i, row) in p.items.shown(thai).split('|').enumerate() {
                let at = rect(r.min.x + 4.0, r.min.y + 4.0 + 30.0 * i as f32, w - 8.0, 30.0);
                if at.max.y > r.max.y {
                    break;
                }
                if p.start == (i + 1) as f64 {
                    ui.painter().fill(at, Corners::Round(8.0), s.strong_fill());
                }
                let l = ui.layout_text(row, &style, Some(at.width() - 20.0));
                ui.painter().text(vec2(at.min.x + 10.0, at.center().y - 0.5 * l.size.y), &l, s.text());
            }
        }
        Kind::Picture => {
            let r = rect(all.min.x, all.min.y, w, h);
            if let Some((image, size)) = picture {
                let k = (w / size.x).min(h / size.y);
                ui.painter().image(rect(all.min.x, all.min.y, size.x * k, size.y * k), Corners::Round(4.0), image);
            } else {
                ui.painter().fill(r, Corners::Round(10.0), s.fill());
                ui.painter().icon(r.center(), (0.4 * w.min(h)).clamp(12.0, 40.0), icons::PHOTO, s.tertiary());
            }
        }
        Kind::Progress => {
            ui.add(Progress::new(text, (p.start / 100.0) as f32).width(w));
        }
        Kind::Timer | Kind::Menu => {}
    }
}

impl Canvas {
    pub fn is_busy(&self) -> bool {
        self.drag.is_some() || self.carried.is_some()
    }

    /// Whether keys such as Delete are for what is chosen on the sheet.
    pub fn has_focus(&self, ctx: &Context) -> bool {
        self.sheet.is_some() && ctx.focus() == self.sheet
    }

    fn to_page(&self, at: Vec2) -> Vec2 {
        (at - self.origin) / self.scale.max(0.01)
    }

    #[cfg(test)]
    pub fn on_screen(&self, at: Vec2) -> Vec2 {
        self.origin + at * self.scale
    }

    fn to_screen(&self, p: Place) -> Rect {
        let k = self.scale;
        rect(self.origin.x + p[0] as f32 * k, self.origin.y + p[1] as f32 * k, p[2] as f32 * k, p[3] as f32 * k)
    }

    /// The picture of a part, which is read once.
    fn picture(&mut self, ui: &mut Ui, file: &str, folder: &str) -> Option<(ImageId, Vec2)> {
        if file.is_empty() {
            return None;
        }
        let name = file.trim_start_matches("app:");
        let path = if name.starts_with('/') { name.to_owned() } else { format!("{folder}/{name}") };
        if self.pictures.len() > 200 {
            for (i, _) in self.pictures.drain().filter_map(|p| p.1) {
                ui.ctx.remove_image(i);
            }
        }
        if !self.pictures.contains_key(&path) {
            let read = std::fs::metadata(&path).ok().filter(|m| m.len() < 32 << 20).and_then(|_| std::fs::read(&path).ok());
            let image = read.and_then(|data| image::decode(&data).ok()).and_then(|i| {
                let size = vec2(i.width as f32, i.height as f32);
                Some((ui.ctx.add_image(i.width, i.height, rgba(&i.pixels))?, size))
            });
            self.pictures.insert(path.clone(), image);
        }
        self.pictures[&path]
    }

    /// Pictures are read again, because a file may be another one now.
    pub fn forget_pictures(&mut self, ctx: &mut Context) {
        for (i, _) in self.pictures.drain().filter_map(|p| p.1) {
            ctx.remove_image(i);
        }
    }

    /// Shows a page and lets one work on it. Returns whether another part was double clicked.
    pub fn show(&mut self, ui: &mut Ui, work: &mut Work, page: usize, chosen: &mut Vec<usize>, thai: bool) -> bool {
        let area = ui.area();
        let folder = work.folder().to_owned();
        let project = &mut work.project;
        let (w, h) = (project.width as f32, project.height as f32);
        let Some(count) = project.pages.get(page).map(|p| p.parts.len()) else { return false };
        chosen.retain(|i| *i < count);
        let hidden: Vec<usize> = (0..count).filter(|i| project.pages[page].parts[*i].kind.is_hidden()).collect();
        let tray = if hidden.is_empty() { 0.0 } else { 44.0 };
        let room = vec2(area.width() - 28.0, area.height() - 28.0 - tray);
        self.scale = (room.x / w).min(room.y / (h + BAR)).clamp(0.1, 1.0);
        let k = self.scale;
        let from = vec2(area.center().x - 0.5 * w * k, area.min.y + 14.0 + 0.5 * (room.y - (h + BAR) * k).max(0.0));
        let frame = rect(from.x.round(), from.y.round(), w * k, (h + BAR) * k);
        self.origin = vec2(frame.min.x, frame.min.y + BAR * k);
        let whole = rect(self.origin.x, self.origin.y, w * k, h * k);

        // The sheet comes first in the order of names, but last in the order of input.
        let id = ui.id().with("sheet");
        self.sheet = Some(id);
        self.window(ui, frame, project, page, thai);
        let pictures: Vec<Option<(ImageId, Vec2)>> =
            (0..count).map(|i| project.pages[page].parts[i].file.clone()).collect::<Vec<_>>().iter().map(|f| self.picture(ui, f, &folder)).collect();
        ui.clipped(whole, |ui| {
            ui.at(id.with("page"), rect(self.origin.x, self.origin.y, w, h), |ui| {
                ui.reachable(false, |ui| {
                    ui.transformed(Transform::scale(k).around((0.0, 0.0)), |ui| {
                        let corner = ui.area().min;
                        for (i, p) in project.pages[page].parts.iter().enumerate().filter(|p| !p.1.kind.is_hidden()) {
                            let at = rect(corner.x + p.x as f32, corner.y + p.y as f32, p.w as f32, p.h as f32);
                            ui.at(id.with(("part", i)), at, |ui| {
                                ui.faded(
                                    if !p.visible {
                                        0.3
                                    } else if !p.enabled {
                                        0.55
                                    } else {
                                        1.0
                                    },
                                    |ui| draw(ui, p, thai, pictures[i]),
                                );
                            });
                        }
                        ui.allocate(vec2(w, h));
                    });
                });
            });
        });
        self.tray(ui, area, &hidden, project, page, chosen);

        let sheet = rect(area.min.x, area.min.y, area.width(), area.height() - tray);
        let r = ui.interact(id, sheet, Sense::Drag);
        ui.focusable(&r);
        let (number, page) = (page, &mut project.pages[page]);
        self.work(ui, &r, page, chosen, (project.width, project.height));
        self.marks(ui, page, chosen, whole);
        self.receive(ui, project, number, whole, chosen);
        r.double_clicked && chosen.len() == 1
    }

    fn window(&self, ui: &mut Ui, frame: Rect, project: &Project, page: usize, thai: bool) {
        let (k, s) = (self.scale, ui.surface);
        let dark = ui.ctx.theme.dark;
        let round = Corners::Round(12.0 * k);
        ui.painter().shadow(frame, round, 18.0, Color::BLACK.alpha(if dark { 0.5 } else { 0.18 }));
        ui.painter().fill(frame, round, if dark { Color::hex(0x242428) } else { Color::hex(0xfcfcfd) });
        ui.painter().stroke(frame, round, 1.0, s.separator());
        let bar = rect(frame.min.x, frame.min.y, frame.width(), BAR * k);
        let style = TextStyle::new((13.0 * k).max(7.0)).weight(Weight::Semibold).max_lines(1);
        let title = ui.layout_text(project.title.shown(thai), &style, Some((bar.width() - 90.0 * k).max(20.0)));
        ui.painter().text(vec2(bar.min.x + 14.0 * k, bar.center().y - 0.5 * title.size.y), &title, s.text());
        let mut x = bar.min.x + 14.0 * k + title.size.x + 18.0 * k;
        for m in project.pages[page].parts.iter().filter(|p| p.kind == Kind::Menu) {
            let l = ui.layout_text(m.text.shown(thai), &style, None);
            if x + l.size.x > bar.max.x - 40.0 * k {
                break;
            }
            ui.painter().text(vec2(x, bar.center().y - 0.5 * l.size.y), &l, s.secondary());
            x += l.size.x + 14.0 * k;
        }
        ui.painter().icon(vec2(bar.max.x - 18.0 * k, bar.center().y), 14.0 * k, icons::CLOSE, s.tertiary());
    }

    /// Timers and menus, which have no place on the page.
    fn tray(&mut self, ui: &mut Ui, area: Rect, hidden: &[usize], project: &Project, page: usize, chosen: &mut Vec<usize>) {
        if hidden.is_empty() {
            return;
        }
        let id = ui.id().with("tray");
        ui.at(id, rect(area.min.x + 14.0, area.max.y - 44.0, area.width() - 28.0, 40.0), |ui| {
            Scroll::horizontal().id("tray").show(ui, |ui| {
                ui.endless_row(|ui| {
                    for i in hidden {
                        let p = &project.pages[page].parts[*i];
                        if ui.add(Chip::new(&*p.name).icon(sign(p.kind)).selected(chosen.contains(i))).clicked {
                            *chosen = vec![*i];
                        }
                    }
                })
            });
        });
    }

    fn work(&mut self, ui: &mut Ui, r: &Response, page: &mut Page, chosen: &mut Vec<usize>, window: (i32, i32)) {
        let m = ui.ctx.input.modifiers;
        let Some(pointer) = r.pointer else {
            if !r.held {
                self.drag = None;
                self.guides.clear();
            }
            return;
        };
        let at = self.to_page(pointer);
        let handle = self.handle(page, chosen, pointer);
        if r.hovered && self.drag.is_none() {
            let over = self.hit(page, at);
            ui.ctx.set_cursor(match handle {
                Some((_, (x, y))) if x == y => Cursor::ResizeDiagonal,
                Some((_, (x, y))) if x == -y => Cursor::ResizeAntiDiagonal,
                Some((_, (0, _))) => Cursor::ResizeVertical,
                Some(_) => Cursor::ResizeHorizontal,
                None if over.is_some_and(|i| chosen.contains(&i)) => Cursor::Grab,
                None => Cursor::Arrow,
            });
        }
        if r.pressed {
            ui.ctx.set_focus(Some(r.id));
            self.drag = if let Some((i, edges)) = handle {
                Some(Drag::Size(i, at, place(&page.parts[i]), edges))
            } else if let Some(i) = self.hit(page, at) {
                if m.shift || m.command {
                    match chosen.iter().position(|c| *c == i) {
                        Some(n) => _ = chosen.remove(n),
                        None => chosen.push(i),
                    }
                } else if !chosen.contains(&i) {
                    *chosen = vec![i];
                }
                let own = chosen.iter().filter(|i| !page.parts[**i].kind.is_hidden());
                Some(Drag::Move(at, own.map(|i| (*i, page.parts[*i].x, page.parts[*i].y)).collect(), false))
            } else {
                if !(m.shift || m.command) {
                    chosen.clear();
                }
                Some(Drag::Band(at, at))
            };
        }
        let reach = (REACH / self.scale).ceil() as i32;
        self.guides.clear();
        match &mut self.drag {
            Some(Drag::Move(from, were, moved)) => {
                let by = at - *from;
                if *moved || by.length() * self.scale > 3.0 {
                    *moved = true;
                    let others: Vec<Place> =
                        page.parts.iter().enumerate().filter(|(i, p)| !p.kind.is_hidden() && !were.iter().any(|w| w.0 == *i)).map(|(_, p)| place(p)).collect();
                    let sizes = were.iter().map(|w| [w.1, w.2, page.parts[w.0].w, page.parts[w.0].h]);
                    if let Some(was) = around(sizes) {
                        let to = [was[0] + by.x.round() as i32, was[1] + by.y.round() as i32, was[2], was[3]];
                        let (to, guides) = snap(to, &others, window, reach, m.command);
                        for (i, x, y) in were {
                            (page.parts[*i].x, page.parts[*i].y) = (*x + to[0] - was[0], *y + to[1] - was[1]);
                        }
                        self.guides = guides;
                    }
                }
            }
            Some(Drag::Size(i, from, was, edges)) => {
                let by = at - *from;
                let others: Vec<Place> = page.parts.iter().enumerate().filter(|(n, p)| !p.kind.is_hidden() && n != i).map(|(_, p)| place(p)).collect();
                let (to, guides) = stretch(*was, *edges, (by.x.round() as i32, by.y.round() as i32), &others, window, reach, m.command);
                let p = &mut page.parts[*i];
                [p.x, p.y, p.w, p.h] = to;
                self.guides = guides;
            }
            Some(Drag::Band(from, to)) => {
                *to = at;
                let band = Rect::from_min_max(from.min(at), from.max(at));
                if band.width() + band.height() > 4.0 {
                    let hits = |p: &Part| !p.kind.is_hidden() && rect(p.x as f32, p.y as f32, p.w as f32, p.h as f32).intersects(band);
                    *chosen = (0..page.parts.len()).filter(|i| hits(&page.parts[*i])).collect();
                }
            }
            None => {}
        }
        if !r.held && self.drag.take().is_some() {
            self.guides.clear();
        }
    }

    fn hit(&self, page: &Page, at: Vec2) -> Option<usize> {
        page.parts.iter().rposition(|p| !p.kind.is_hidden() && rect(p.x as f32, p.y as f32, p.w as f32, p.h as f32).contains(at))
    }

    /// The part and the edges that a handle below the pointer is for.
    fn handle(&self, page: &Page, chosen: &[usize], at: Vec2) -> Option<(usize, (i32, i32))> {
        let [i] = chosen else { return None };
        let p = page.parts.get(*i).filter(|p| !p.kind.is_hidden())?;
        let r = self.to_screen(place(p));
        handles(r).into_iter().find(|(c, _)| (at.x - c.x).abs() <= HANDLE && (at.y - c.y).abs() <= HANDLE).map(|h| (*i, h.1))
    }

    /// What lies above the page: frames, handles and guides.
    fn marks(&self, ui: &mut Ui, page: &Page, chosen: &[usize], whole: Rect) {
        let accent = ui.ctx.theme.accent;
        for i in chosen {
            let Some(p) = page.parts.get(*i).filter(|p| !p.kind.is_hidden()) else { continue };
            let r = self.to_screen(place(p));
            ui.painter().stroke(r.expand(1.0), Corners::Round(3.0), 1.5, accent);
            if chosen.len() == 1 {
                for (c, _) in handles(r) {
                    let h = Rect::from_center_size(c, Vec2::splat(HANDLE));
                    ui.painter().fill(h, Corners::Round(2.5), Color::WHITE);
                    ui.painter().stroke(h, Corners::Round(2.5), 1.5, accent);
                }
            }
        }
        let rose = Color::hex(0xe0_457b);
        for (down, at, from, to) in &self.guides {
            let line = |v: i32, o: f32| (o + v as f32 * self.scale).round();
            let (a, b) = if *down {
                (vec2(line(*at, whole.min.x), line(*from, whole.min.y)), vec2(line(*at, whole.min.x), line(*to, whole.min.y)))
            } else {
                (vec2(line(*from, whole.min.x), line(*at, whole.min.y)), vec2(line(*to, whole.min.x), line(*at, whole.min.y)))
            };
            ui.painter().line(a, b, 1.0, rose);
        }
        if let Some(Drag::Band(a, b)) = &self.drag {
            let on = |p: Vec2| self.origin + p * self.scale;
            let r = Rect::from_min_max(on(a.min(*b)), on(a.max(*b)));
            ui.painter().fill(r, 0.0, accent.alpha(0.12));
            ui.painter().stroke(r, 0.0, 1.0, accent);
        }
    }

    /// Takes a new part that is dragged here from the palette.
    fn receive(&mut self, ui: &mut Ui, project: &mut Project, page: usize, whole: Rect, chosen: &mut Vec<usize>) {
        let Some(kind) = self.carried else { return };
        let Some(at) = ui.ctx.input.pointer else { return };
        let size = kind.size();
        let page_size = (project.width, project.height);
        let id = ui.id().with("carried");
        let surface = ui.surface;
        let p = Part::new(kind, String::new());
        let ghost =
            rect(at.x - 0.5 * size.0 as f32 * self.scale, at.y - 0.5 * size.1 as f32 * self.scale, size.0 as f32 * self.scale, size.1 as f32 * self.scale);
        let thai = alovira::is_thai();
        let k = self.scale;
        ui.layer(alovira::context::Order::Tooltip, id, ghost, surface, |ui| {
            ui.faded(0.8, |ui| {
                ui.reachable(false, |ui| {
                    if kind.is_hidden() {
                        ui.painter().icon(at, 24.0, sign(kind), surface.text());
                    } else {
                        ui.transformed(Transform::scale(k).around((0.0, 0.0)), |ui| {
                            ui.allocate(vec2(size.0 as f32, size.1 as f32));
                            let r = rect(ghost.min.x, ghost.min.y, size.0 as f32, size.1 as f32);
                            ui.at(id.with("part"), r, |ui| draw(ui, &p, thai, None));
                        });
                    }
                })
            })
        });
        if ui.ctx.input.down {
            return;
        }
        self.carried = None;
        if whole.expand(20.0).contains(at) {
            let to = self.to_page(at);
            let to = [(to.x - 0.5 * size.0 as f32) as i32, (to.y - 0.5 * size.1 as f32) as i32, size.0, size.1];
            chosen.clear();
            let [x, y, ..] = snap(to, &[], page_size, 0, false).0;
            chosen.extend(add(project, page, kind, Some((x, y))));
        }
    }
}

/// Puts a new part on a page. Returns its number.
pub fn add(project: &mut Project, page: usize, kind: Kind, at: Option<(i32, i32)>) -> Option<usize> {
    if project.pages.iter().map(|p| p.parts.len()).sum::<usize>() >= MAX_PARTS {
        return None;
    }
    let name = project.free_name(kind.word());
    let window = (project.width, project.height);
    let page = project.pages.get_mut(page)?;
    let mut p = Part::new(kind, name);
    (p.w, p.h) = (p.w.min(window.0), p.h.min(window.1));
    if !kind.is_hidden() {
        (p.x, p.y) = at.unwrap_or_else(|| free_place(page, (p.w, p.h), window));
    }
    if p.kind.has(Trait::File) {
        p.file.clear();
    }
    page.parts.push(p);
    Some(page.parts.len() - 1)
}

fn handles(r: Rect) -> [(Vec2, (i32, i32)); 8] {
    let c = r.center();
    [
        (r.min, (-1, -1)),
        (r.max, (1, 1)),
        (vec2(r.max.x, r.min.y), (1, -1)),
        (vec2(r.min.x, r.max.y), (-1, 1)),
        (vec2(r.min.x, c.y), (-1, 0)),
        (vec2(r.max.x, c.y), (1, 0)),
        (vec2(c.x, r.min.y), (0, -1)),
        (vec2(c.x, r.max.y), (0, 1)),
    ]
}

/// Nothing is on a page yet.
pub fn hint(ui: &mut Ui) {
    kit::empty(ui, icons::SHAPES, tr("An empty page"), tr("Drag something here from the left, or click it there."), None);
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: (i32, i32) = (400, 300);

    #[test]
    fn parts_snap_to_each_other_and_to_the_grid() {
        let other = [100, 40, 80, 20];
        // Two points off its left edge, and nothing near across.
        let (at, guides) = snap([102, 113, 50, 30], &[other], PAGE, 6, false);
        assert_eq!(at, [100, 112, 50, 30]);
        assert_eq!(guides, [(true, 100, 40, 142)]);
        // The middle of the page.
        assert_eq!(snap([172, 5, 60, 30], &[], PAGE, 4, false).0, [170, 4, 60, 30]);
        // Free of the grid, but never outside.
        assert_eq!(snap([-20, 290, 50, 30], &[other], PAGE, 6, true).0, [0, 270, 50, 30]);
        assert_eq!(snap([103, 133, 50, 30], &[other], PAGE, 6, true), ([103, 133, 50, 30], vec![]));
    }

    #[test]
    fn edges_snap_and_never_cross() {
        let was = [40, 40, 100, 30];
        assert_eq!(stretch(was, (1, 0), (57, 99), &[[196, 0, 20, 20]], PAGE, 6, false).0, [40, 40, 156, 30]);
        assert_eq!(stretch(was, (-1, 1), (500, -500), &[], PAGE, 0, true).0, [128, 40, 12, 12]);
        assert_eq!(stretch(was, (-1, -1), (-500, -500), &[], PAGE, 0, true).0, [0, 0, 140, 70]);
        assert_eq!(stretch(was, (1, 1), (900, 900), &[], PAGE, 0, true).0, [40, 40, 360, 260]);
    }

    #[test]
    fn chosen_parts_line_up() {
        let part = |x, y, w, h| Part { x, y, w, h, ..Part::new(Kind::Button, String::new()) };
        let new = || Page { parts: vec![part(10, 10, 50, 20), part(100, 40, 30, 30), part(300, 90, 60, 40)], ..Page::default() };
        let after = |how| {
            let mut p = new();
            align(&mut p, &[0, 1, 2, 77], how);
            p.parts.iter().map(place).collect::<Vec<_>>()
        };
        assert_eq!(after(Align::Left).iter().map(|p| p[0]).collect::<Vec<_>>(), [10, 10, 10]);
        assert_eq!(after(Align::Right).iter().map(|p| p[0]).collect::<Vec<_>>(), [310, 330, 300]);
        assert_eq!(after(Align::Bottom).iter().map(|p| p[1]).collect::<Vec<_>>(), [110, 100, 90]);
        assert_eq!(after(Align::Across).iter().map(|p| p[0]).collect::<Vec<_>>(), [10, 165, 300]);
        assert_eq!(after(Align::Width).iter().map(|p| p[2]).collect::<Vec<_>>(), [60, 60, 60]);
        assert_eq!(after(Align::Down).iter().map(|p| p[1]).collect::<Vec<_>>(), [10, 45, 90]);
    }

    #[test]
    fn new_parts_find_room() {
        let mut p = Project::default();
        for k in Kind::ALL {
            add(&mut p, 0, *k, None).unwrap();
        }
        let all: Vec<Place> = p.pages[0].parts.iter().filter(|p| !p.kind.is_hidden()).map(place).collect();
        assert!(all.iter().all(|a| a[0] >= 0 && a[1] >= 0 && a[0] + a[2] <= 400 && a[1] + a[3] <= 300), "{all:?}");
        let [a, b, ..] = all[..] else { panic!() };
        assert!(a[1] + a[3] <= b[1] || a[0] + a[2] <= b[0]);
        assert_eq!(p.pages[0].parts[1].name, "button1");
        assert_eq!(add(&mut p, 9, Kind::Label, None), None);
    }
}
