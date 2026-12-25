//! Pixel Studio: small pictures and animations, drawn pixel by pixel. The last one is kept in
//! `/home/.pixels`.
//!
//! `pixels FILE` opens a `.pixels` file or a picture. From a terminal: `pixels --example FILE`,
//! `pixels --png IN OUT [TIMES]`, `pixels --sheet IN OUT [TIMES]`, `pixels --gif IN OUT [TIMES]`.

mod art;
mod export;

use std::sync::Arc;

use alovira::access::{AccessNode, Role};
use alovira::prelude::*;
use alovira::{FileDialog, ImageId, Key, icons, kit};
use notepad::parts::{more, tool};

use art::{Art, CLEAR, Canvas, Frame, MAX_COLORS, MAX_FRAMES, PALETTES, Pixel, Point, SIDES, SPEED, palette};

const KEPT: &str = "/home/.pixels";
const BEFORE: usize = 200;
const PICTURES: [&str; 6] = ["pixels", "png", "gif", "bmp", "jpg", "jpeg"];
const TIMES: [usize; 5] = [1, 2, 4, 8, 16];
/// Files to import are at most this large.
const LARGEST: u64 = 64 << 20;

fn log(s: &str) {
    rt::log(&format!("pixels: {s}"));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pen {
    Pencil,
    Eraser,
    Fill,
    Pick,
    Line,
    Frame,
    Ellipse,
    Move,
}

/// A line from corner to corner.
const LINE: Icon = Icon::solid("line", "M4.2 18.4 18.4 4.2 19.8 5.6 5.6 19.8Z");

/// The tools with their names and keys.
const PENS: [(Pen, Icon, &str, char); 8] = [
    (Pen::Pencil, icons::PENCIL, "Pencil", 'b'),
    (Pen::Eraser, icons::ERASER, "Eraser", 'e'),
    (Pen::Fill, icons::BUCKET, "Fill", 'g'),
    (Pen::Pick, icons::PIPETTE, "Pick a color", 'i'),
    (Pen::Line, LINE, "Line", 'l'),
    (Pen::Frame, icons::SQUARE, "Rectangle", 'r'),
    (Pen::Ellipse, icons::CIRCLE, "Ellipse", 'o'),
    (Pen::Move, icons::MOVE, "Move", 'v'),
];

/// What the pointer does between a press and its end.
struct Stroke {
    /// The state before, for shapes that change until the end, and to undo it all at once.
    old: Art,
    from: Point,
    last: Point,
    color: Pixel,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Png,
    Sheet,
    Gif,
}

const KINDS: [Kind; 3] = [Kind::Png, Kind::Sheet, Kind::Gif];

fn write(a: &Art, kind: Kind, frame: usize, k: usize) -> Vec<u8> {
    match kind {
        Kind::Png => export::still(a, frame, k),
        Kind::Sheet => export::sheet(a, k),
        Kind::Gif => export::gif(a, k),
    }
}

fn load(path: &str) -> Result<Art, String> {
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > LARGEST {
        return Err(tr("The file is too large.").into());
    }
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    if data.starts_with(b"pixels ") {
        return Art::parse(&String::from_utf8_lossy(&data)).ok_or_else(|| tr("The file is damaged.").into());
    }
    image::decode(&data).map(|i| art::import(&i)).map_err(|_| tr("This is not a picture that can be opened.").into())
}

/// Everything that a picture of the canvas depends on.
#[derive(Clone, PartialEq)]
struct View {
    frame: Frame,
    below: Option<Frame>,
    cell: usize,
    dark: bool,
}

struct Studio {
    art: Art,
    before: Vec<Art>,
    after: Vec<Art>,
    /// The slider changed the speed last. All its steps are undone at once.
    slid: bool,
    frame: usize,
    pen: Pen,
    color: Pixel,
    size: usize,
    mirror: bool,
    onion: bool,
    grid: bool,
    stroke: Option<Stroke>,
    /// Seconds since the animation began.
    playing: Option<f32>,
    /// The file that Ctrl+S writes to.
    path: Option<String>,
    shown: Option<(View, ImageId)>,
    small: Vec<(Frame, ImageId)>,
    /// The size of the new picture that is asked for.
    fresh: Option<usize>,
    /// Kind and size of the file that is written next.
    export: Option<(usize, usize)>,
    error: Option<(String, String)>,
}

impl Studio {
    fn new(file: Option<&String>) -> Self {
        let art = load(KEPT).unwrap_or_else(|_| Art::new(16, 16));
        let mut s = Self {
            color: art.palette.get(5).copied().unwrap_or(0xff00_0000),
            art,
            before: Vec::new(),
            after: Vec::new(),
            slid: false,
            frame: 0,
            pen: Pen::Pencil,
            size: 0,
            mirror: false,
            onion: true,
            grid: true,
            stroke: None,
            playing: None,
            path: None,
            shown: None,
            small: Vec::new(),
            fresh: None,
            export: None,
            error: None,
        };
        log("ready");
        if let Some(path) = file {
            s.open(path);
        }
        s
    }

    /// Keeps the state before a change.
    fn remember(&mut self, old: Art) {
        if old == self.art {
            return;
        }
        if self.before.len() == BEFORE {
            self.before.remove(0);
        }
        self.before.push(old);
        self.after.clear();
        self.settle();
    }

    fn settle(&mut self) {
        self.slid = false;
        self.frame = self.frame.min(self.art.frames.len() - 1);
        // Full disks do not stop the drawing, and saving under a name tells about them.
        _ = std::fs::write(KEPT, self.art.to_text());
    }

    fn change(&mut self, how: impl FnOnce(&mut Art)) {
        let old = self.art.clone();
        how(&mut self.art);
        self.remember(old);
    }

    fn set_speed(&mut self, speed: u32) {
        if self.slid {
            self.art.speed = speed;
            self.settle();
        } else {
            self.change(|a| a.speed = speed);
        }
        self.slid = true;
    }

    fn undo(&mut self, again: bool) {
        self.stroke = None;
        let (from, to) = if again { (&mut self.after, &mut self.before) } else { (&mut self.before, &mut self.after) };
        if let Some(a) = from.pop() {
            to.push(std::mem::replace(&mut self.art, a));
            self.settle();
        }
    }

    fn begin(&mut self, a: Art, path: Option<String>) {
        (self.frame, self.playing) = (0, None);
        self.color = a.palette.get(5).or(a.palette.last()).copied().unwrap_or(0xff00_0000);
        self.change(|old| *old = a);
        self.path = path;
    }

    fn open(&mut self, path: &str) {
        match load(path) {
            Ok(a) => {
                log(&format!("opened {}x{} with {} frames", a.w, a.h, a.frames.len()));
                self.begin(a, path.ends_with(".pixels").then(|| path.to_owned()));
            }
            Err(e) => self.error = Some((tr("Cannot open the file").into(), format!("{path}\n{e}"))),
        }
    }

    fn write(&mut self, ui: &mut Ui, path: &str, bytes: Vec<u8>) -> bool {
        match std::fs::write(path, bytes) {
            Ok(()) => {
                log("saved");
                ui.toast(format!("{} {path}", tr("Saved as")));
                true
            }
            Err(e) => {
                self.error = Some((tr("Cannot save").into(), format!("{path}\n{e}")));
                false
            }
        }
    }

    fn save(&mut self, ui: &mut Ui) {
        match self.path.clone() {
            Some(p) => _ = self.write(ui, &p, self.art.to_text().into_bytes()),
            None => self.save_as(ui.ctx),
        }
    }

    fn save_as(&self, ctx: &mut Context) {
        ctx.choose_files(FileDialog::save("save").title(tr("Save as…")).kind(tr("Pixel pictures"), &["pixels"]).starts_in("/home").file_name("picture.pixels"));
    }

    fn files(&mut self, ui: &mut Ui) {
        let mut first = |name: &str| ui.ctx.chosen_files(name).and_then(|f| f.into_iter().next()).map(|p| p.to_string_lossy().into_owned());
        let (open, save, export) = (first("open"), first("save"), first("export"));
        if let Some(p) = open.or_else(|| ui.ctx.input.files.first().map(|p| p.to_string_lossy().into_owned())) {
            self.open(&p);
        }
        if let Some(p) = save
            && self.write(ui, &p, self.art.to_text().into_bytes())
        {
            self.path = Some(p);
        }
        if let (Some(p), Some((kind, times))) = (export, self.export) {
            self.export = None;
            let bytes = write(&self.art, KINDS[kind], self.frame, TIMES[times]);
            self.write(ui, &p, bytes);
        }
    }

    fn show_frame(&mut self, i: usize) {
        (self.frame, self.playing) = (i.min(self.art.frames.len() - 1), None);
    }

    fn add_frame(&mut self, copy: bool) {
        if self.art.frames.len() < MAX_FRAMES {
            let i = self.frame;
            self.change(|a| {
                let f = if copy { a.frames[i].clone() } else { Arc::new(vec![CLEAR; a.w * a.h]) };
                a.frames.insert(i + 1, f);
            });
            self.show_frame(i + 1);
        }
    }

    fn remove_frame(&mut self) {
        if self.art.frames.len() > 1 {
            let i = self.frame;
            self.change(|a| _ = a.frames.remove(i));
            self.show_frame(i.saturating_sub(1));
        }
    }

    fn move_frame(&mut self, by: isize) {
        let (i, to) = (self.frame, self.frame.saturating_add_signed(by).min(self.art.frames.len() - 1));
        self.change(|a| a.frames.swap(i, to));
        self.show_frame(to);
    }

    fn play(&mut self) {
        self.playing = if self.playing.is_none() && self.art.frames.len() > 1 { Some(0.0) } else { None };
    }

    fn keys(&mut self, ui: &mut Ui) {
        if !ui.ctx.has_keyboard() || self.stroke.is_some() || self.fresh.is_some() || self.error.is_some() || self.export.is_some() {
            return;
        }
        let shift = ui.ctx.input.modifiers.shift;
        if ui.ctx.input.take_shortcut('z') {
            self.undo(shift);
        }
        if ui.ctx.input.take_shortcut('y') {
            self.undo(true);
        }
        if ui.ctx.input.take_shortcut('s') {
            self.save(ui);
        }
        if ui.ctx.input.take_shortcut('n') {
            self.fresh = Some(1);
        }
        if ui.ctx.input.take_shortcut('o') {
            Self::ask_open(ui.ctx);
        }
        if ui.ctx.input.modifiers.command || ui.ctx.focus().is_some() {
            return;
        }
        if ui.ctx.input.take_key(Key::Space) {
            self.play();
        }
        // Letters by their place, whatever language the keyboard types.
        for (pen, _, _, key) in PENS {
            let thai = match key {
                'b' => 'ิ',
                'e' => 'ำ',
                'g' => 'เ',
                'i' => 'ร',
                'l' => 'ส',
                'r' => 'พ',
                'o' => 'น',
                _ => 'อ',
            };
            if ui.ctx.input.take_key(Key::Char(key)) || ui.ctx.input.take_key(Key::Char(thai)) {
                self.pen = pen;
            }
        }
        if ui.ctx.input.take_key(Key::Char('m')) || ui.ctx.input.take_key(Key::Char('ท')) {
            self.mirror = !self.mirror;
        }
        let count = self.art.frames.len();
        if ui.ctx.input.take_key(Key::Left) {
            self.show_frame((self.frame + count - 1) % count);
        }
        if ui.ctx.input.take_key(Key::Right) {
            self.show_frame((self.frame + 1) % count);
        }
        if ui.ctx.input.take_key(Key::Delete) {
            let i = self.frame;
            self.change(|a| a.frames[i] = Arc::new(vec![CLEAR; a.w * a.h]));
        }
    }

    fn ask_open(ctx: &mut Context) {
        ctx.choose_files(FileDialog::open("open").title(tr("Open…")).kind(tr("Pictures"), &PICTURES).starts_in("/home"));
    }

    /// Draws with the tool from the last point to this one.
    fn draw(&mut self, to: Point) {
        let Some(s) = &mut self.stroke else { return };
        let (from, last, color) = (s.from, s.last, s.color);
        s.last = to;
        let (i, size, mirror, pen) = (self.frame, self.size as i32 + 1, self.mirror, self.pen);
        if matches!(pen, Pen::Line | Pen::Frame | Pen::Ellipse | Pen::Move) {
            // These begin anew with each move of the pointer.
            self.art = s.old.clone();
        }
        let mut c = Canvas { mirror, ..self.art.edit(i) };
        match pen {
            Pen::Pencil | Pen::Eraser => c.line(last, to, size, color),
            Pen::Line => c.line(from, to, size, color),
            Pen::Frame => c.frame(from, to, size, color),
            Pen::Ellipse => c.ellipse(from, to, size, color),
            Pen::Move => c.shift((to.0 - from.0, to.1 - from.1)),
            Pen::Fill | Pen::Pick => {}
        }
    }

    fn pick(&mut self, (x, y): Point) {
        if (0..self.art.w as i32).contains(&x) && (0..self.art.h as i32).contains(&y) {
            let c = self.art.frames[self.frame][y as usize * self.art.w + x as usize];
            if c != CLEAR {
                self.color = c;
            }
        }
    }

    fn pointer(&mut self, hit: &Response, at: Option<Point>) {
        let Some(p) = at else { return };
        if hit.secondary_clicked {
            return self.pick(p);
        }
        if hit.pressed && self.playing.take().is_none() {
            match self.pen {
                Pen::Pick => self.pick(p),
                Pen::Fill => {
                    let (i, c) = (self.frame, self.color);
                    self.change(|a| a.edit(i).fill(p, c));
                }
                pen => {
                    let color = if pen == Pen::Eraser { CLEAR } else { self.color };
                    self.stroke = Some(Stroke { old: self.art.clone(), from: p, last: p, color });
                    self.draw(p);
                }
            }
        } else if self.stroke.as_ref().is_some_and(|s| s.last != p) {
            self.draw(p);
        }
        if !hit.held && !hit.pressed {
            self.end();
        }
    }

    /// The pointer was let go.
    fn end(&mut self) {
        if let Some(s) = self.stroke.take() {
            self.remember(s.old);
        }
    }

    fn canvas(&mut self, ui: &mut Ui, room: Rect) {
        let (w, h) = (self.art.w, self.art.h);
        let cell = ((room.width() - 4.0) / w as f32).min((room.height() - 4.0) / h as f32).floor().max(1.0);
        let size = vec2(cell * w as f32, cell * h as f32);
        let r = Rect::from_min_size(vec2((room.center().x - 0.5 * size.x).round(), (room.center().y - 0.5 * size.y).round()), size);
        let hit = ui.interact(ui.id().with("canvas"), room, Sense::Drag);
        let at = hit.pointer.map(|p| (((p.x - r.min.x) / cell).floor() as i32, ((p.y - r.min.y) / cell).floor() as i32));
        let inside = at.filter(|p| hit.hovered && (0..w as i32).contains(&p.0) && (0..h as i32).contains(&p.1));
        self.pointer(&hit, at);
        if !hit.held && !hit.pressed {
            self.end();
        }
        if let Some(t) = &mut self.playing {
            *t += ui.ctx.dt();
            let step = 1.0 / self.art.speed as f32;
            self.frame = (*t / step) as usize % self.art.frames.len();
            let left = step - *t % step;
            ui.ctx.request_repaint_after(std::time::Duration::from_secs_f32(left.max(0.002)));
        }
        let still = self.playing.is_none();
        let below = (self.onion && still && self.frame > 0).then(|| self.art.frames[self.frame - 1].clone());
        let view = View { frame: self.art.frames[self.frame].clone(), below, cell: cell as usize, dark: ui.ctx.theme.dark };
        if self.shown.as_ref().is_none_or(|s| s.0 != view) {
            let rgba = compose(&view, w);
            let (wide, high) = ((w * view.cell) as u32, (h * view.cell) as u32);
            let id = match self.shown.take() {
                Some((_, id)) if ui.ctx.update_image(id, wide, high, rgba.clone()) => Some(id),
                _ => ui.ctx.add_image(wide, high, rgba),
            };
            self.shown = id.map(|id| (view, id));
        }
        let (edge, accent) = (ui.surface.separator(), ui.ctx.theme.accent);
        ui.painter().shadow(r, Corners::Sharp, 14.0, Color::BLACK.alpha(0.2));
        if let Some((_, id)) = &self.shown {
            ui.painter().image(r, Corners::Sharp, *id);
        }
        if self.grid && still && cell >= 7.0 {
            // Every eighth line is stronger.
            for (n, across) in [(w, true), (h, false)] {
                for k in 1..n {
                    let ink = Color::hex(0x808080).alpha(if k % 8 == 0 { 0.55 } else { 0.22 });
                    let d = (cell * k as f32).round();
                    let line = if across { rect(r.min.x + d, r.min.y, 1.0, size.y) } else { rect(r.min.x, r.min.y + d, size.x, 1.0) };
                    ui.painter().fill(line, Corners::Sharp, ink);
                }
            }
        }
        if self.mirror {
            ui.painter().fill(rect(r.center().x - 1.0, r.min.y, 2.0, size.y), Corners::Sharp, accent.alpha(0.7));
        }
        ui.painter().stroke(r.expand(1.0), Corners::Sharp, 1.0, edge);
        if let Some((x, y)) = inside.filter(|_| still) {
            let n = if matches!(self.pen, Pen::Fill | Pen::Pick | Pen::Move) { 1 } else { self.size as i32 + 1 };
            let from = (n - 1) / 2;
            let place = rect(r.min.x + cell * (x - from) as f32, r.min.y + cell * (y - from) as f32, cell * n as f32, cell * n as f32);
            // Seen on light and on dark.
            ui.painter().stroke(place.expand(1.0), Corners::Sharp, 1.0, Color::BLACK.alpha(0.7));
            ui.painter().stroke(place, Corners::Sharp, 1.0, Color::WHITE.alpha(0.9));
        }
    }

    fn pens(&mut self, ui: &mut Ui, r: Rect, upright: bool) {
        let side = 34.0f32.min(if upright { r.height() } else { r.width() } / PENS.len() as f32 - 2.0);
        for (i, (pen, icon, name, key)) in PENS.into_iter().enumerate() {
            let d = (side + 4.0).min(if upright { r.height() } else { r.width() } / PENS.len() as f32) * i as f32;
            let place = Rect::from_min_size(r.min + if upright { vec2(0.0, d) } else { vec2(d, 0.0) }, Vec2::splat(side));
            let id = ui.id().with(("pen", i));
            let hit = ui.interact(id, place, Sense::Click);
            let (s, chosen, accent) = (ui.surface, self.pen == pen, ui.ctx.theme.accent);
            let fill = if chosen {
                accent
            } else if hit.hovered {
                s.strong_fill()
            } else {
                s.fill()
            };
            ui.painter().fill(place, Corners::Smooth(10.0), fill);
            ui.painter().icon(place.center(), 18.0, icon, if chosen { Color::WHITE } else { s.text() });
            ui.describe(|| AccessNode::new(id, Role::Button, place, tr(name)).selected(chosen));
            if hit.tooltip(ui, &format!("{} ({})", tr(name), key.to_ascii_uppercase())).clicked {
                self.pen = pen;
                ui.ctx.request_repaint();
            }
        }
    }

    /// The colors to draw with, in rows of eight. Returns how high they are.
    fn colors(&mut self, ui: &mut Ui, r: Rect, columns: usize) -> f32 {
        let gap = 4.0;
        let side = ((r.width() + gap) / columns as f32 - gap).min(30.0);
        let place = |i: usize| rect(r.min.x + (side + gap) * (i % columns) as f32, r.min.y + (side + gap) * (i / columns) as f32, side, side);
        let mut remove = None;
        for (i, &c) in self.art.palette.iter().enumerate() {
            let at = place(i);
            let hit = ui.interact(ui.id().with(("color", i)), at, Sense::Click);
            let (edge, accent) = (ui.surface.separator(), ui.ctx.theme.accent);
            ui.painter().fill(at, Corners::Round(6.0), Color::hex(c & 0xff_ffff));
            ui.painter().stroke(at, Corners::Round(6.0), 1.0, edge);
            if self.color == c {
                ui.painter().stroke(at.expand(2.0), Corners::Round(8.0), 2.0, accent);
            }
            if hit.clicked {
                self.color = c;
                if matches!(self.pen, Pen::Eraser | Pen::Pick) {
                    self.pen = Pen::Pencil;
                }
                ui.ctx.request_repaint();
            }
            hit.context_menu(ui, |ui| {
                if ui.enabled(self.art.palette.len() > 1, |ui| ui.add(MenuItem::new(tr("Take out of the palette")).icon(icons::TRASH)).clicked) {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            self.change(|a| _ = a.palette.remove(i));
        }
        let rows = self.art.palette.len().div_ceil(columns);
        rows as f32 * (side + gap)
    }

    /// The color in use, which can be mixed, and a button to keep it.
    fn mix(&mut self, ui: &mut Ui) {
        let mut c = Color::hex(self.color & 0xff_ffff);
        let before = c;
        ui.add(ColorPicker::new(tr("Color"), &mut c).hex_field());
        if c != before {
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
            self.color = 0xff00_0000 | byte(c.r) << 16 | byte(c.g) << 8 | byte(c.b);
        }
        let new = !self.art.palette.contains(&self.color) && self.art.palette.len() < MAX_COLORS;
        let b = Button::icon_only(icons::PLUS).small().id("keep");
        if ui.enabled(new, |ui| ui.add(b).tooltip(ui, tr("Add this color to the palette")).clicked) {
            let c = self.color;
            self.change(|a| a.palette.push(c));
        }
    }

    fn side(&mut self, ui: &mut Ui, r: Rect) {
        ui.at(ui.id().with("mix"), rect(r.min.x, r.min.y, r.width(), 32.0), |ui| {
            ui.row(|ui| {
                self.mix(ui);
                ui.row_right(|ui| {
                    MenuButton::icon_only(icons::PALETTE).name(tr("Palettes")).show(ui, |ui| {
                        for (i, p) in PALETTES.iter().enumerate() {
                            if ui.add(MenuItem::new(tr(p.0))).clicked {
                                self.change(|a| a.palette = palette(i));
                            }
                        }
                    });
                });
            });
        });
        let high = self.colors(ui, rect(r.min.x, r.min.y + 46.0, r.width(), r.height()), 6);
        let rest = Rect::from_min_max(vec2(r.min.x, r.min.y + 46.0 + high + 8.0), r.max);
        ui.at(ui.id().with("rest"), rest, |ui| {
            Scroll::vertical().id("options").show(ui, |ui| {
                ui.spacing = 8.0;
                let width = ui.available_width();
                ui.caption(tr("Size of the pen"));
                ui.add(Segmented::new(&mut self.size, &["1", "2", "3"]).width(width));
                ui.add(Toggle::new(tr("Mirror"), &mut self.mirror)).tooltip(ui, "M");
                ui.add(Toggle::new(tr("Grid"), &mut self.grid));
                ui.add(Toggle::new(tr("Frame before"), &mut self.onion)).tooltip(ui, tr("The frame before shines through"));
            });
        });
    }

    fn frames(&mut self, ui: &mut Ui, r: Rect, narrow: bool) {
        self.thumbnails(ui.ctx);
        let bar = rect(r.min.x, r.min.y, r.width(), 32.0);
        ui.at(ui.id().with("bar"), bar, |ui| {
            ui.row(|ui| {
                ui.spacing = 6.0;
                let many = self.art.frames.len() > 1;
                let (icon, name) = if self.playing.is_some() { (icons::STOP, tr("Stop")) } else { (Icon::Play, tr("Play")) };
                if ui.enabled(many, |ui| ui.add(Button::icon_only(icon).small().id("play")).tooltip(ui, &format!("{name} (Space)")).clicked) {
                    self.play();
                }
                let mut act = None;
                let first = self.frame == 0;
                let last = self.frame + 1 == self.art.frames.len();
                let room = self.art.frames.len() < MAX_FRAMES;
                let buttons = [
                    (icons::PLUS, "New frame", room),
                    (icons::COPY, "Copy of this frame", room),
                    (icons::ARROW_LEFT, "Move to the left", !first),
                    (icons::ARROW_RIGHT, "Move to the right", !last),
                    (icons::TRASH, "Remove this frame", many),
                ];
                for (i, (icon, name, on)) in buttons.into_iter().enumerate() {
                    if ui.enabled(on, |ui| ui.add(Button::icon_only(icon).plain().small().id(("frame", i))).tooltip(ui, tr(name)).clicked) {
                        act = Some(i);
                    }
                }
                match act {
                    Some(0) => self.add_frame(false),
                    Some(1) => self.add_frame(true),
                    Some(2) => self.move_frame(-1),
                    Some(3) => self.move_frame(1),
                    Some(_) => self.remove_frame(),
                    None => {}
                }
                if !narrow {
                    ui.caption(format!("{} {}", self.art.speed, tr("frames a second")));
                }
                let mut speed = self.art.speed as f32;
                let wide = (ui.available_width() - 8.0).clamp(50.0, 140.0);
                ui.add(Slider::new(tr("Speed"), &mut speed, SPEED.0 as f32..=SPEED.1 as f32).step(1.0).width(wide));
                if speed as u32 != self.art.speed {
                    self.set_speed(speed as u32);
                }
            });
        });
        let strip = Rect::from_min_max(vec2(r.min.x, bar.max.y + 8.0), r.max);
        let mut to = None;
        ui.at(ui.id().with("strip"), strip, |ui| {
            Scroll::horizontal().id("frames").show(ui, |ui| {
                ui.row(|ui| {
                    ui.spacing = 8.0;
                    let side = strip.height() - 10.0;
                    for i in 0..self.art.frames.len() {
                        let hit = ui.allocate_response(ui.id().with(("thumb", i)), Vec2::splat(side), Sense::Press);
                        let (chosen, accent, edge) = (i == self.frame, ui.ctx.theme.accent, ui.surface.separator());
                        let paper = if ui.ctx.theme.dark { Color::hex(0x3a3a42) } else { Color::WHITE };
                        ui.painter().fill(hit.rect, Corners::Round(8.0), paper);
                        let k = (side - 8.0) / self.art.w.max(self.art.h) as f32;
                        let place = Rect::from_center_size(hit.rect.center(), vec2(k * self.art.w as f32, k * self.art.h as f32));
                        if let Some((_, id)) = self.small.get(i) {
                            ui.painter().image(place, Corners::Sharp, *id);
                        }
                        ui.painter().stroke(hit.rect, Corners::Round(8.0), if chosen { 2.5 } else { 1.0 }, if chosen { accent } else { edge });
                        ui.describe(|| AccessNode::new(hit.id, Role::ListItem, hit.rect, format!("{} {}", tr("Frame"), i + 1)).selected(chosen));
                        if hit.clicked {
                            to = Some(i);
                        }
                    }
                });
            });
        });
        if let Some(i) = to {
            self.show_frame(i);
            ui.ctx.request_repaint();
        }
    }

    /// Makes the small pictures of the frames that changed.
    fn thumbnails(&mut self, ctx: &mut Context) {
        let count = self.art.frames.len();
        while self.small.len() > count {
            if let Some((_, id)) = self.small.pop() {
                ctx.remove_image(id);
            }
        }
        for (i, f) in self.art.frames.iter().enumerate() {
            if self.small.get(i).is_some_and(|s| Arc::ptr_eq(&s.0, f)) {
                continue;
            }
            let k = (128 / self.art.w.max(self.art.h)).max(1);
            let view = View { frame: f.clone(), below: None, cell: k, dark: false };
            let rgba = enlarge(&view, self.art.w, |c, _, _| if c == CLEAR { [0; 4] } else { [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255] });
            let (wide, high) = ((self.art.w * k) as u32, (self.art.h * k) as u32);
            let id = match self.small.get(i) {
                Some((_, id)) if ctx.update_image(*id, wide, high, rgba.clone()) => Some(*id),
                _ => ctx.add_image(wide, high, rgba),
            };
            let Some(id) = id else { return };
            if i < self.small.len() {
                self.small[i] = (f.clone(), id);
            } else {
                self.small.push((f.clone(), id));
            }
        }
    }

    fn menu(&mut self, ui: &mut Ui, narrow: bool) {
        more(ui, tr("More"), 230.0, |ui| {
            if ui.add(MenuItem::new(tr("New…")).icon(icons::PLUS).shortcut("Ctrl+N")).clicked {
                self.fresh = Some(1);
            }
            if ui.add(MenuItem::new(tr("Open…")).icon(icons::FOLDER_OPEN).shortcut("Ctrl+O")).clicked {
                Self::ask_open(ui.ctx);
            }
            if ui.add(MenuItem::new(tr("Save")).icon(icons::SAVE).shortcut("Ctrl+S")).clicked {
                self.save(ui);
            }
            if ui.add(MenuItem::new(tr("Save as…")).icon(icons::DOWNLOAD)).clicked {
                self.save_as(ui.ctx);
            }
            if ui.add(MenuItem::new(tr("Flip the frame")).icon(icons::FLIP_HORIZONTAL)).clicked {
                let i = self.frame;
                self.change(|a| a.edit(i).flip());
            }
            if ui.add(MenuItem::new(tr("Open an example")).icon(icons::HEART)).clicked {
                self.begin(Art::example(), None);
            }
            if narrow {
                for (name, on) in [("Mirror", &mut self.mirror), ("Grid", &mut self.grid), ("Frame before", &mut self.onion)] {
                    if ui.add(MenuItem::new(tr(name)).checked(*on)).clicked {
                        *on = !*on;
                    }
                }
            }
        });
    }

    fn windows(&mut self, ui: &mut Ui) {
        if let Some(mut k) = self.fresh {
            let (mut open, mut done, mut cancel) = (true, false, false);
            ui.modal("new", &mut open, 380.0, |ui| {
                ui.heading(tr("New picture"));
                ui.caption(tr("Width and height in pixels"));
                let width = ui.available_width();
                ui.add(Segmented::new(&mut k, &["8", "16", "24", "32", "48", "64"]).width(width));
                ui.space(4.0);
                ui.secondary(tr("The picture before can be brought back with Ctrl+Z."));
                ui.space(4.0);
                ui.row_right(|ui| {
                    cancel = ui.add(Button::new(tr("Cancel"))).clicked;
                    done = ui.add(Button::new(tr("Create")).prominent()).clicked;
                });
            });
            done |= ui.ctx.input.take_key(Key::Enter);
            self.fresh = (open && !cancel && !done).then_some(k);
            if done {
                let palette = self.art.palette.clone();
                self.begin(Art { palette, ..Art::new(SIDES[k], SIDES[k]) }, None);
                ui.ctx.request_repaint();
            }
        }
        if let Some((mut kind, mut times)) = self.export {
            let (mut open, mut done, mut cancel) = (true, false, false);
            ui.modal("export", &mut open, 400.0, |ui| {
                ui.heading(tr("Export"));
                let width = ui.available_width();
                ui.add(Segmented::new(&mut kind, &["PNG", tr("All frames"), tr("Moving GIF")]).width(width));
                ui.caption(tr("Size of a pixel"));
                ui.add(Segmented::new(&mut times, &["1×", "2×", "4×", "8×", "16×"]).width(width));
                let wide = if KINDS[kind] == Kind::Sheet { self.art.frames.len() } else { 1 };
                let k = TIMES[times];
                ui.secondary(format!("{} × {} {}", self.art.w * wide * k, self.art.h * k, tr("pixels")));
                ui.space(4.0);
                ui.row_right(|ui| {
                    cancel = ui.add(Button::new(tr("Cancel"))).clicked;
                    done = ui.add(Button::new(tr("Save as…")).prominent()).clicked;
                });
            });
            // It stays known until the file has its name.
            self.export = (open && !cancel).then_some((kind, times));
            if done {
                let ending = if KINDS[kind] == Kind::Gif { "gif" } else { "png" };
                ui.ctx.choose_files(
                    FileDialog::save("export").title(tr("Export")).kind(tr("Pictures"), &[ending]).starts_in("/home").file_name(format!("picture.{ending}")),
                );
            }
        }
        if let Some((title, text)) = &self.error {
            let mut open = true;
            if ui.alert(&mut open, title, text, &[tr("OK")]).is_some() || !open {
                self.error = None;
            }
        }
    }
}

/// Every pixel as a square of the size of the view, in the color that `color` tells for it and for
/// the place in the picture.
fn enlarge(v: &View, w: usize, color: impl Fn(Pixel, usize, (usize, usize)) -> [u8; 4]) -> Vec<u8> {
    let k = v.cell;
    let mut out = Vec::with_capacity(4 * k * k * v.frame.len());
    for (y, row) in v.frame.chunks(w).enumerate() {
        for dy in 0..k {
            for (x, &c) in row.iter().enumerate() {
                for dx in 0..k {
                    out.extend(color(c, y * w + x, (x * k + dx, y * k + dy)));
                }
            }
        }
    }
    out
}

/// The canvas: squares where it is clear, the frame before faintly, and the frame itself.
fn compose(v: &View, w: usize) -> Vec<u8> {
    // Two squares for each pixel, so that they are not taken for drawn ones.
    let half = (v.cell / 2).max(4);
    let ground: [u8; 2] = if v.dark { [58, 66] } else { [255, 238] };
    enlarge(v, w, |c, i, (x, y)| {
        if c != CLEAR {
            return [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255];
        }
        let g = ground[(x / half + y / half) % 2];
        let old = v.below.as_ref().map_or(CLEAR, |b| b[i]);
        if old == CLEAR {
            return [g, g, g, 255];
        }
        let mix = |b: u32| ((u32::from(g) * 7 + (b & 255) * 3) / 10) as u8;
        [mix(old >> 16), mix(old >> 8), mix(old), 255]
    })
}

impl Program for Studio {
    fn header(&mut self, ui: &mut Ui) {
        self.keys(ui);
        let narrow = kit::is_narrow(ui);
        if !narrow {
            ui.secondary(format!("{} × {}", self.art.w, self.art.h));
        }
        ui.row_right(|ui| {
            if ui.enabled(!self.before.is_empty(), |ui| tool(ui, icons::UNDO, tr("Undo (Ctrl+Z)"))) {
                self.undo(false);
            }
            if ui.enabled(!self.after.is_empty(), |ui| tool(ui, icons::REDO, tr("Redo (Ctrl+Y)"))) {
                self.undo(true);
            }
            if narrow {
                if tool(ui, icons::UPLOAD, tr("Export")) {
                    self.export = Some((if self.art.frames.len() > 1 { 2 } else { 0 }, 3));
                }
            } else if ui.add(Button::new(tr("Export")).icon(icons::UPLOAD)).clicked {
                self.export = Some((if self.art.frames.len() > 1 { 2 } else { 0 }, 3));
            }
            self.menu(ui, narrow);
        });
    }

    fn ui(&mut self, ui: &mut Ui) {
        self.files(ui);
        let narrow = kit::is_narrow(ui);
        let all = ui.available().shrink(if narrow { 10.0 } else { 14.0 });
        let below = Rect::from_min_max(vec2(all.min.x, all.max.y - 104.0), all.max);
        let mut room = Rect::from_min_max(all.min, vec2(all.max.x, below.min.y - 10.0));
        if narrow {
            self.pens(ui, rect(all.min.x, all.min.y, all.width() - 100.0, 34.0), false);
            ui.at(ui.id().with("mix"), rect(all.max.x - 92.0, all.min.y + 2.0, 92.0, 32.0), |ui| ui.row(|ui| self.mix(ui)));
            let rows = self.art.palette.len().div_ceil(16) as f32;
            let side = (all.width() + 4.0) / 16.0;
            let colors = rect(all.min.x, room.max.y - rows * side.min(34.0), all.width(), rows * side);
            self.colors(ui, colors, 16);
            room = Rect::from_min_max(vec2(all.min.x, all.min.y + 44.0), vec2(all.max.x, colors.min.y - 8.0));
        } else {
            self.pens(ui, rect(all.min.x, all.min.y, 36.0, room.height()), true);
            let panel = rect(all.max.x - 186.0, all.min.y, 186.0, room.height());
            self.side(ui, panel);
            room = Rect::from_min_max(vec2(all.min.x + 48.0, all.min.y), vec2(panel.min.x - 14.0, room.max.y));
        }
        self.canvas(ui, room);
        self.frames(ui, below, narrow);
        self.windows(ui);
    }
}

/// Answers a command in the terminal, and writes the same to the log.
fn command(args: &[String]) -> i32 {
    match answer(args) {
        Some(Ok(s)) => {
            println!("pixels: {s}");
            log(&s);
            0
        }
        Some(Err(s)) => {
            println!("pixels: refused: {s}");
            log(&format!("refused: {s}"));
            1
        }
        None => {
            println!("usage: pixels [FILE | --example FILE | --png IN OUT [TIMES] | --sheet IN OUT [TIMES] | --gif IN OUT [TIMES]]");
            2
        }
    }
}

fn answer(args: &[String]) -> Option<Result<String, String>> {
    let kind = match args.first()?.as_str() {
        "--example" => {
            let made = std::fs::write(args.get(1)?, Art::example().to_text()).map_err(|e| e.to_string());
            return Some(made.map(|()| "wrote the example".into()));
        }
        "--png" => Kind::Png,
        "--sheet" => Kind::Sheet,
        "--gif" => Kind::Gif,
        _ => return None,
    };
    let (from, to) = (args.get(1)?, args.get(2)?);
    let times = args.get(3).map_or(Some(1), |s| s.parse::<usize>().ok()).filter(|k| (1..=16).contains(k));
    let Some(times) = times else { return Some(Err("a pixel becomes 1 to 16 pixels wide".into())) };
    Some(load(from).and_then(|a| {
        let bytes = write(&a, kind, 0, times);
        std::fs::write(to, &bytes).map_err(|e| e.to_string())?;
        Ok(format!("wrote {} frames of {}x{}, {times} times as large", if kind == Kind::Png { 1 } else { a.frames.len() }, a.w, a.h))
    }))
}

pub fn main() {
    alovira::add_words(include_str!("th.txt"));
    let args = rt::args();
    if args.first().is_some_and(|a| a.starts_with("--")) {
        std::process::exit(command(&args));
    }
    App::new(tr("Pixel Studio")).size(860.0, 640.0).run_program(Studio::new(args.first()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_goes_through_all_commands() {
        let base = std::env::temp_dir().join(format!("pixels-test-{}", std::process::id()));
        let name = |end: &str| format!("{}.{end}", base.to_string_lossy());
        let ask = |all: &[&str]| answer(&all.iter().map(|s| String::from(*s)).collect::<Vec<_>>());
        let (own, png, gif) = (name("pixels"), name("png"), name("gif"));
        assert_eq!(ask(&["--example", &own]), Some(Ok("wrote the example".into())));
        assert_eq!(ask(&["--gif", &own, &gif, "4"]), Some(Ok("wrote 4 frames of 16x16, 4 times as large".into())));
        assert_eq!(ask(&["--png", &own, &png]), Some(Ok("wrote 1 frames of 16x16, 1 times as large".into())));
        assert_eq!(load(&png).map(|a| a.frames[0].clone()), Ok(Art::example().frames[0].clone()), "and back again");
        assert!(matches!(ask(&["--gif", "/no/file", &gif]), Some(Err(_))));
        assert!(matches!(ask(&["--gif", &own, &gif, "0"]), Some(Err(_))));
        for f in [own, png, gif] {
            std::fs::remove_file(f).expect("removed");
        }
        assert_eq!([ask(&[]), ask(&["--gif", "x"]), ask(&["--what"]), ask(&["--example"])], [None, None, None, None]);
    }

    fn studio() -> Studio {
        let mut s = Studio::new(None);
        s.begin(Art::new(8, 8), None);
        (s.before, s.after) = (Vec::new(), Vec::new());
        s
    }

    fn count(s: &Studio) -> usize {
        s.art.frames[s.frame].iter().filter(|p| **p != CLEAR).count()
    }

    fn stroke(s: &mut Studio, points: &[Point]) {
        s.stroke = Some(Stroke { old: s.art.clone(), from: points[0], last: points[0], color: if s.pen == Pen::Eraser { CLEAR } else { s.color } });
        points.iter().for_each(|p| s.draw(*p));
        s.end();
    }

    #[test]
    fn a_stroke_is_undone_at_once() {
        let mut s = studio();
        stroke(&mut s, &[(0, 0), (4, 0), (4, 4)]);
        assert_eq!((count(&s), s.before.len()), (9, 1));
        s.pen = Pen::Eraser;
        stroke(&mut s, &[(4, 0), (4, 4)]);
        assert_eq!(count(&s), 4);
        s.undo(false);
        s.undo(false);
        assert_eq!((count(&s), s.after.len()), (0, 2));
        s.undo(true);
        assert_eq!(count(&s), 9);
        s.undo(false);
        s.undo(false);
        assert_eq!(count(&s), 0, "nothing more to undo");
    }

    #[test]
    fn shapes_follow_the_pointer() {
        let mut s = studio();
        s.pen = Pen::Line;
        stroke(&mut s, &[(0, 0), (7, 7), (3, 0)]);
        assert_eq!(count(&s), 4, "only the last one stays");
        s.pen = Pen::Move;
        stroke(&mut s, &[(0, 0), (5, 5), (0, 2)]);
        assert!(s.art.frames[0][16] != CLEAR && s.art.frames[0][0] == CLEAR);
    }

    #[test]
    fn the_speed_is_undone_at_once() {
        let mut s = studio();
        (7..20).for_each(|v| s.set_speed(v));
        assert_eq!((s.art.speed, s.before.len()), (19, 1));
        s.undo(false);
        assert_eq!(s.art.speed, 6);
        s.set_speed(9);
        assert_eq!((s.before.len(), s.after.len()), (1, 0));
    }

    #[test]
    fn frames_come_and_go() {
        let mut s = studio();
        stroke(&mut s, &[(1, 1)]);
        s.remove_frame();
        assert_eq!(s.art.frames.len(), 1, "the last one stays");
        s.add_frame(true);
        s.add_frame(false);
        assert_eq!((s.art.frames.len(), s.frame, count(&s)), (3, 2, 0));
        s.move_frame(-1);
        assert_eq!((s.frame, count(&s)), (1, 0));
        s.remove_frame();
        assert_eq!((s.frame, s.art.frames.len(), count(&s)), (0, 2, 1));
        s.show_frame(1);
        while !s.before.is_empty() {
            s.undo(false);
        }
        assert_eq!((s.frame, s.art.frames.len()), (0, 1), "the chosen frame is one that exists");
        s.play();
        assert!(s.playing.is_none(), "one frame does not move");
    }

    #[test]
    fn a_mixed_color_can_be_picked() {
        let mut s = studio();
        s.color = 0xff12_3456;
        stroke(&mut s, &[(2, 2)]);
        s.color = 0xffff_ffff;
        s.pick((7, 7));
        assert_eq!(s.color, 0xffff_ffff, "nothing is there");
        s.pick((2, 2));
        s.pick((99, -1));
        assert_eq!(s.color, 0xff12_3456);
    }
}
