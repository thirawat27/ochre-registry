//! Writer: texts with headings, lists, tables and pictures on pages, for files of the kinds .docx,
//! .rtf and .txt.
//!
//! From a terminal: `writer --text FILE` shows the text of a file, `writer --count FILE` how much it
//! is, and `writer --convert FILE NEW` writes it in another format.

pub mod doc;
mod docx;
mod file;
pub mod pages;
mod rtf;
mod view;
mod work;

use std::ops::Range;
use std::sync::mpsc::{Receiver, Sender, channel};

use abi::{ev, key, mods};
use alovira::context::Command;
use alovira::prelude::*;
use alovira::{FileDialog, Response, drag, files, icons, kit, waker};
use notepad::parts::swatches;
use notepad::spell::Spell;

use doc::{Doc, Kind, List, Look, PICTURE, Page, Picture, Rgb, SIZES, Side, pos};
use docx::Lost;
use file::Stamp;
use view::View;
use work::{Does, Work};

/// Where new files go.
const FOLDER: &str = "/home/Documents";
/// Files up to this size are read at once, larger ones in the background.
const QUICK: u64 = 256 << 10;
/// Whether to check the spelling: the setting.
const SPELLING: &str = "writer.spelling";

/// What a menu or a key asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    New,
    Open,
    Save,
    SaveAs,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    PastePlain,
    SelectAll,
    Find,
    Replace,
    Next(bool),
    Kind(Kind),
    Bold,
    Italic,
    Underline,
    Strike,
    Size(f32),
    Larger(bool),
    Ink(Option<Rgb>),
    Marker(Option<Rgb>),
    Plain,
    Side(Side),
    List(List),
    GoesOn,
    Shift(bool),
    Picture,
    Table,
    Break,
    Grow(bool, bool),
    Shrink(bool),
    RemoveTable,
    Paper,
    Count,
    Spelling,
    Zoom(i32),
    Looks,
}

/// A question that has to be answered first.
enum Ask {
    /// Whether to save before something else takes the place of the document.
    Close(Next),
    /// The file is no longer the one that was read.
    Replace,
    /// The format of the file does not keep everything.
    Loses(String),
    Trouble(&'static str, String),
    Count,
}

/// What follows when the document may go.
#[derive(Clone, PartialEq)]
enum Next {
    Leave,
    New,
    Open(String),
    Choose,
}

#[derive(Default)]
struct Find {
    open: bool,
    replaces: bool,
    focus: bool,
    text: String,
    new: String,
    of: Option<(String, u64)>,
    all: Vec<(usize, Range<usize>)>,
}

/// The size of the paper, as it is typed.
struct PaperForm {
    size: usize,
    turned: usize,
    edges: usize,
}

struct TableForm {
    rows: f32,
    cols: f32,
}

/// The word that the menu is about: its paragraph, its place and its letters.
type Word = (usize, Range<usize>, String);
type News = (String, Result<(Doc, Lost), String>);

const SHEETS: [(&str, f32, f32); 5] = [("A4", 595.3, 841.9), ("A5", 419.5, 595.3), ("A3", 841.9, 1190.6), ("Letter", 612.0, 792.0), ("Legal", 612.0, 1008.0)];
/// Margins in points.
const EDGES: [(&str, f32); 4] = [("Normal", 72.0), ("Narrow", 36.0), ("Wide", 108.0), ("No margins", 0.0)];
const POINTS: [f32; 13] = [8.0, 9.0, 10.0, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 36.0, 48.0];

const INKS: [(Rgb, &str); 12] = [
    ([0x6b, 0x72, 0x80], "Gray"),
    ([0xc0, 0x2c, 0x2c], "Red"),
    ([0xd9, 0x6a, 0x12], "Orange"),
    ([0x9a, 0x74, 0x00], "Yellow"),
    ([0x23, 0x7a, 0x3b], "Green"),
    ([0x0f, 0x76, 0x6e], "Teal"),
    ([0x1d, 0x5f, 0xc4], "Blue"),
    ([0x3f, 0x3f, 0xb8], "Indigo"),
    ([0x7e, 0x3a, 0xb8], "Purple"),
    ([0xb8, 0x2a, 0x78], "Pink"),
    ([0x7a, 0x4a, 0x2a], "Brown"),
    ([0x3a, 0x3a, 0x3c], "Dark gray"),
];
const MARKERS: [(Rgb, &str); 6] = [
    ([0xff, 0xf0, 0x8a], "Yellow"),
    ([0xc6, 0xee, 0xb8], "Green"),
    ([0xb9, 0xe3, 0xf7], "Blue"),
    ([0xf9, 0xc8, 0xde], "Pink"),
    ([0xfd, 0xd5, 0xa5], "Orange"),
    ([0xe0, 0xd0, 0xf5], "Purple"),
];

const SIDES: [(&str, Icon, Side); 4] = [
    ("Left", icons::ALIGN_LEFT, Side::Left),
    ("Center", icons::ALIGN_CENTER, Side::Center),
    ("Right", icons::ALIGN_RIGHT, Side::Right),
    ("Both sides", icons::ALIGN_JUSTIFY, Side::Both),
];

struct Writer {
    work: Work,
    view: View,
    path: Option<String>,
    stamp: Option<Stamp>,
    lost: Lost,
    /// The user knows that the format of the file does not keep everything.
    knows: bool,
    asks: Option<Ask>,
    /// What happens once the document is saved.
    then: Option<Next>,
    reading: Option<String>,
    news: (Sender<News>, Receiver<News>),
    later: Option<Act>,
    /// The Tab key went down, and whether with Shift.
    tab: Option<bool>,
    /// The shelf with the looks of letters is open.
    looks: bool,
    find: Find,
    paper: Option<PaperForm>,
    table: Option<TableForm>,
    /// What was copied last, with its looks.
    clip: Option<(String, Doc)>,
    plain: bool,
    spelling: bool,
    spell: Option<Spell>,
    word: Option<Word>,
    /// What the title bar shows.
    told: Option<(doc::Pos, doc::Pos, u64, Look)>,
}

fn log(s: &str) {
    rt::log(&format!("writer: {s}"));
}

impl Writer {
    fn new(path: Option<&String>) -> Self {
        let mut w = Self {
            work: Work::new(Doc::default()),
            view: View::default(),
            path: None,
            stamp: None,
            lost: Lost::new(),
            knows: false,
            asks: None,
            then: None,
            reading: None,
            news: channel(),
            later: None,
            tab: None,
            looks: false,
            find: Find::default(),
            paper: None,
            table: None,
            clip: None,
            plain: false,
            spelling: rt::settings::get_str(SPELLING).as_deref() != Some("0"),
            spell: Some(Spell::default()),
            word: None,
            told: None,
        };
        if let Some(p) = path {
            w.open(p);
        }
        w
    }

    fn name(&self) -> &str {
        self.path.as_deref().map_or(tr("Untitled"), |p| p.rsplit('/').next().unwrap_or(p))
    }

    // ---- Files ----

    fn put(&mut self, path: Option<String>, doc: Doc, lost: Lost) {
        self.stamp = path.as_deref().and_then(Stamp::of);
        (self.work, self.path, self.lost, self.knows, self.reading) = (Work::new(doc), path, lost, false, None);
        self.find = Find::default();
        self.told = None;
        self.view.go_top();
        self.view.take_focus();
    }

    fn open(&mut self, path: &str) {
        match std::fs::metadata(path) {
            Ok(m) if m.len() > QUICK => {
                self.reading = Some(path.into());
                let (path, tell) = (path.to_owned(), self.news.0.clone());
                std::thread::spawn(move || {
                    let r = file::read(&path);
                    _ = tell.send((path, r));
                    waker().wake();
                });
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // A new file with this name, which exists once it is saved.
                self.put(Some(path.into()), Doc::default(), Lost::new());
                self.work.mark_unsaved();
            }
            _ => self.opened(path, file::read(path)),
        }
    }

    fn opened(&mut self, path: &str, r: Result<(Doc, Lost), String>) {
        self.reading = None;
        match r {
            Ok((doc, lost)) => self.put(Some(path.into()), doc, lost),
            Err(e) => self.asks = Some(Ask::Trouble("Cannot open file", format!("{path}\n{e}"))),
        }
    }

    fn save(&mut self, ctx: &mut Context, sure: bool) {
        let Some(path) = self.path.clone() else { return self.save_as(ctx) };
        if !sure && self.stamp.is_some() && Stamp::of(&path).is_some_and(|s| Some(s) != self.stamp) {
            self.asks = Some(Ask::Replace);
            return;
        }
        if !self.knows {
            let text = match () {
                () if file::is_text(&path) && file::loses(&self.work.doc) => {
                    tr("A file of this kind only has letters. Looks, tables and pictures are lost.").to_owned()
                }
                () if !file::is_text(&path) && !self.lost.is_empty() => {
                    let all: Vec<&str> = self.lost.iter().map(|l| tr(l)).collect();
                    format!("{}\n• {}", tr("This is in the file and will be lost:"), all.join("\n• "))
                }
                () => String::new(),
            };
            if !text.is_empty() {
                self.asks = Some(Ask::Loses(text));
                return;
            }
        }
        match file::bytes(&self.work.doc, &path).and_then(|b| files::replace(&path, b).map_err(|e| e.to_string())) {
            Ok(()) => {
                self.stamp = Stamp::of(&path);
                self.work.mark_saved();
                if let Some(next) = self.then.take() {
                    self.follow(ctx, next);
                }
            }
            Err(e) => {
                self.then = None;
                self.asks = Some(Ask::Trouble("Cannot save file", format!("{path}\n{e}")));
            }
        }
    }

    fn folder(&self) -> String {
        self.path.as_deref().and_then(|p| Some(p.rsplit_once('/')?.0.to_owned())).unwrap_or_else(|| FOLDER.into())
    }

    fn save_as(&mut self, ctx: &mut Context) {
        let name = if self.path.is_some() { self.name().to_owned() } else { format!("{}.docx", tr("Untitled")) };
        ctx.choose_files(FileDialog::save("save").title(tr("Save as…")).starts_in(self.folder()).file_name(name));
    }

    /// Does what comes after the document, or asks first whether to save it.
    fn leave_for(&mut self, ctx: &mut Context, next: Next) {
        if self.work.is_modified() {
            self.asks = Some(Ask::Close(next));
        } else {
            self.follow(ctx, next);
        }
    }

    fn follow(&mut self, ctx: &mut Context, next: Next) {
        match next {
            Next::Leave => ctx.command(Command::Close),
            Next::New => {
                self.view.forget(ctx);
                self.put(None, Doc::default(), Lost::new());
            }
            Next::Open(path) => {
                self.view.forget(ctx);
                self.open(&path);
            }
            Next::Choose => {
                ctx.choose_files(FileDialog::open("open").title(tr("Open")).starts_in(self.folder()).kind(tr("Documents"), &["docx", "rtf", "txt"]))
            }
        }
        ctx.request_repaint();
    }

    fn chosen(&mut self, ctx: &mut Context) {
        if let Some(path) = ctx.chosen_files("open").unwrap_or_default().first() {
            self.view.forget(ctx);
            self.open(&path.to_string_lossy());
        }
        if let Some(path) = ctx.chosen_files("picture").unwrap_or_default().first() {
            self.add_picture(ctx.time(), &path.to_string_lossy());
        }
        let Some(path) = ctx.chosen_files("save") else { return };
        self.view.take_focus();
        let Some(path) = path.first() else {
            self.then = None;
            return;
        };
        let mut path = path.to_string_lossy().into_owned();
        if file::ending(&path).is_empty() {
            path.push_str(".docx");
        }
        (self.path, self.stamp, self.knows) = (Some(path), None, false);
        self.save(ctx, true);
    }

    fn add_picture(&mut self, now: f64, path: &str) {
        let read = std::fs::metadata(path).and_then(|m| if m.len() > file::MOST { Err(std::io::ErrorKind::FileTooLarge.into()) } else { std::fs::read(path) });
        let found = read.map_err(|e| e.to_string()).and_then(|f| Ok((image::dimensions(&f).ok_or(tr("The file is damaged or of another kind."))?, f)));
        match found {
            Ok(((w, h), bytes)) => {
                // As large as on a screen, but not wider than the text.
                let room = self.work.doc.page.room().0;
                let wide = (0.75 * w as f32).min(room).max(1.0);
                let picture = Picture { file: bytes.into(), width: wide, height: (wide * h as f32 / w.max(1) as f32).max(1.0) };
                self.work.change(Does::Other, now, |w| {
                    w.caret = w.doc.put_picture(w.caret, picture);
                    w.anchor = w.caret;
                });
                self.view.show_caret();
            }
            Err(e) => self.asks = Some(Ask::Trouble("Cannot open file", format!("{path}\n{e}"))),
        }
    }

    // ---- Actions ----

    fn act(&mut self, ui: &mut Ui, act: Act) {
        let now = ui.ctx.time();
        let w = &mut self.work;
        let look = w.look();
        let set = w.doc.para(w.selection().0.para).set;
        match act {
            Act::New => self.leave_for(ui.ctx, Next::New),
            Act::Open => self.leave_for(ui.ctx, Next::Choose),
            Act::Save => self.save(ui.ctx, false),
            Act::SaveAs => self.save_as(ui.ctx),
            Act::Undo | Act::Redo => {
                if w.undo(act == Act::Redo) {
                    self.view.show_caret();
                }
            }
            Act::Cut | Act::Copy => {
                if w.has_selection() {
                    let (from, to) = w.selection();
                    let text = w.doc.text(from, to);
                    ui.ctx.copy_text(text.clone());
                    self.clip = Some((text, w.copied()));
                    if act == Act::Cut {
                        w.delete(true, false, now);
                    }
                }
            }
            Act::Paste | Act::PastePlain => {
                self.plain = act == Act::PastePlain;
                ui.ctx.command(Command::Paste);
            }
            Act::SelectAll => {
                w.go(pos(0, 0), false);
                w.go(w.doc.end(), true);
            }
            Act::Find | Act::Replace => {
                (self.find.open, self.find.focus) = (true, true);
                self.find.replaces |= act == Act::Replace;
                let (from, to) = w.selection();
                if from != to && from.para == to.para {
                    self.find.text = w.doc.text(from, to);
                }
            }
            Act::Next(_) if self.find.text.is_empty() => (self.find.open, self.find.focus) = (true, true),
            Act::Next(back) => self.next(back),
            Act::Kind(k) => w.arrange(now, &|s| s.kind = k),
            Act::Bold => w.restyle(now, &|l| l.bold = !look.bold),
            Act::Italic => w.restyle(now, &|l| l.italic = !look.italic),
            Act::Underline => w.restyle(now, &|l| l.underline = !look.underline),
            Act::Strike => w.restyle(now, &|l| l.strike = !look.strike),
            Act::Size(s) => w.restyle(now, &|l| l.size = Some(s)),
            Act::Larger(more) => {
                let size = look.size.unwrap_or(set.kind.size());
                let new = if more {
                    POINTS.iter().copied().find(|p| *p > size).unwrap_or(size + 12.0)
                } else {
                    POINTS.iter().rev().copied().find(|p| *p < size).unwrap_or(size - 1.0)
                };
                w.restyle(now, &|l| l.size = Some(new.clamp(SIZES.start, SIZES.end)));
            }
            Act::Ink(c) => w.restyle(now, &|l| l.color = c),
            Act::Marker(c) => w.restyle(now, &|l| l.marker = c),
            Act::Plain => w.restyle(now, &|l| *l = Look::PLAIN),
            Act::Side(side) => w.arrange(now, &|s| s.side = side),
            Act::List(list) => {
                let list = if set.list == list { List::None } else { list };
                w.arrange(now, &|s| (s.list, s.goes_on) = (list, false));
            }
            Act::GoesOn => w.arrange(now, &|s| s.goes_on = !set.goes_on),
            Act::Shift(right) => w.shift(right, now),
            Act::Picture => ui.ctx.choose_files(
                FileDialog::open("picture").title(tr("Picture")).starts_in("/home/Pictures").kind(tr("Pictures"), &["png", "jpg", "jpeg", "gif", "bmp"]),
            ),
            Act::Table => {
                if w.doc.para(w.caret.para).cell.is_some() {
                    ui.toast(tr("There cannot be a table in a cell."));
                } else {
                    self.table = Some(TableForm { rows: 3.0, cols: 3.0 });
                }
            }
            Act::Break => {
                w.enter(now);
                w.arrange(now, &|s| s.breaks = true);
                self.view.show_caret();
            }
            Act::Grow(rows, after) => {
                let mut done = false;
                w.change(Does::Other, now, |w| done = w.doc.grow_table(w.caret.para, rows, after));
                if !done {
                    ui.toast(tr("The table cannot be larger."));
                }
                w.anchor = w.caret;
            }
            Act::Shrink(rows) => w.change(Does::Other, now, |w| {
                w.caret = w.doc.shrink_table(w.caret.para, rows);
                w.anchor = w.caret;
            }),
            Act::RemoveTable => w.change(Does::Other, now, |w| {
                w.caret = w.doc.remove_table(w.caret.para);
                w.anchor = w.caret;
            }),
            Act::Paper => {
                let p = w.doc.page;
                let (short, long) = (p.width.min(p.height), p.width.max(p.height));
                let near = |a: f32, b: f32| (a - b).abs();
                let size = (0..SHEETS.len()).min_by(|a, b| {
                    let of = |i: usize| near(SHEETS[i].1, short) + near(SHEETS[i].2, long);
                    of(*a).total_cmp(&of(*b))
                });
                let edges = (0..EDGES.len()).min_by(|a, b| near(EDGES[*a].1, p.margins[0]).total_cmp(&near(EDGES[*b].1, p.margins[0])));
                self.paper = Some(PaperForm { size: size.unwrap_or(0), turned: usize::from(p.width > p.height), edges: edges.unwrap_or(0) });
            }
            Act::Count => self.asks = Some(Ask::Count),
            Act::Spelling => {
                self.spelling = !self.spelling;
                rt::settings::store(SPELLING, i64::from(self.spelling));
            }
            Act::Zoom(by) => {
                let area = ui.area();
                self.view.zoom_by(&self.work.doc, area, by);
            }
            Act::Looks => self.looks = !self.looks,
        }
        if !matches!(act, Act::Find | Act::Replace | Act::Next(_)) {
            self.view.take_focus();
        }
        ui.ctx.request_repaint();
    }

    /// Takes what is on the clipboard: what was copied here with its looks, or a text.
    fn paste(&mut self, ui: &mut Ui) {
        let Some(text) = ui.ctx.input.paste.take() else { return };
        let now = ui.ctx.time();
        let plain = std::mem::take(&mut self.plain);
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        match &self.clip {
            Some((own, doc)) if *own == text && !plain => self.work.paste(doc, now),
            _ if !text.is_empty() => {
                let look = self.work.look();
                self.work.change(Does::Other, now, |w| {
                    let (from, to) = w.selection();
                    let at = w.doc.delete(from, to);
                    w.caret = w.doc.insert(at, &text, look);
                    w.anchor = w.caret;
                });
            }
            _ => {}
        }
        self.view.show_caret();
    }

    // ---- Finding ----

    fn search(&mut self) {
        let of = Some((self.find.text.clone(), self.work.version()));
        if self.find.of != of {
            self.find.all = self.work.doc.find(&self.find.text);
            self.find.of = of;
        }
    }

    fn next(&mut self, back: bool) {
        self.search();
        let (from, to) = self.work.selection();
        let all = &self.find.all;
        let start = |f: &(usize, Range<usize>)| pos(f.0, f.1.start);
        let found = if back { all.iter().rev().find(|f| start(f) < from).or(all.last()) } else { all.iter().find(|f| start(f) >= to).or(all.first()) };
        if let Some((i, r)) = found.cloned() {
            self.work.go(pos(i, r.start), false);
            self.work.go(pos(i, r.end), true);
            self.view.show_caret();
        }
    }

    /// Replaces what is selected if it was found, and goes to the next one.
    fn replace(&mut self, now: f64) {
        self.search();
        let (from, to) = self.work.selection();
        if self.find.all.iter().any(|(i, r)| (pos(*i, r.start), pos(*i, r.end)) == (from, to)) {
            let (new, look) = (self.find.new.clone(), self.work.look());
            self.work.change(Does::Other, now, |w| {
                w.doc.edit(from.para).replace(from.at..to.at, &new, look);
                w.caret = pos(from.para, from.at + new.len());
                w.anchor = w.caret;
            });
        }
        self.next(false);
    }

    fn finder(&mut self, ui: &mut Ui) {
        if !self.find.open {
            self.view.found.clear();
            return;
        }
        self.search();
        let area = ui.area();
        let height = ui.ctx.theme.control_height;
        let width = 380.0_f32.min(area.width() - 16.0);
        let place = rect(area.max.x - width - 18.0, area.min.y + 8.0, width, 16.0 + height + if self.find.replaces { height + 8.0 } else { 0.0 });
        let (from, to) = self.work.selection();
        let at = self.find.all.iter().position(|(i, r)| (pos(*i, r.start), pos(*i, r.end)) == (from, to));
        let count = match (self.find.all.len(), at) {
            _ if self.find.text.is_empty() => String::new(),
            (0, _) => tr("None").into(),
            (n, None) => n.to_string(),
            (n, Some(i)) => format!("{}/{n}", i + 1),
        };
        let (mut step, mut close) = (None, false);
        let now = ui.ctx.time();
        Panel::new("find", place).corners(Corners::Smooth(14.0)).padding(8.0).show(ui, |ui| {
            close = ui.ctx.take_escape();
            let small = ui.ctx.theme.control_height * 0.86;
            let room = ui.available_width();
            ui.row(|ui| {
                ui.spacing = 4.0;
                let more = if self.find.replaces { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT };
                if ui.add(Button::icon_only(more).clear().small().id("more")).tooltip(ui, tr("Replace")).clicked {
                    self.find.replaces = !self.find.replaces;
                }
                let field = TextField::new(tr("Find"), &mut self.find.text).suffix(count.as_str()).max_length(200);
                let r = ui.add(field.width((room - 4.0 * (small + 4.0)).max(90.0)));
                if std::mem::take(&mut self.find.focus) {
                    alovira::choose_all(ui.ctx, r.id);
                }
                if r.submitted(ui) {
                    step = Some(ui.ctx.input.modifiers.shift);
                }
                for (icon, name, back) in [(icons::ARROW_UP, "Find previous", true), (icons::ARROW_DOWN, "Find next", false)] {
                    if ui.add(Button::icon_only(icon).clear().small()).tooltip(ui, tr(name)).clicked {
                        step = Some(back);
                    }
                }
                close |= ui.add(Button::icon_only(icons::CLOSE).clear().small()).tooltip(ui, tr("Close")).clicked;
            });
            if self.find.replaces {
                ui.row(|ui| {
                    ui.spacing = 4.0;
                    ui.space(small);
                    let labels = [tr("Replace"), tr("All")];
                    let style = ui.ctx.theme.body();
                    let wide: f32 = labels.iter().map(|l| ui.layout_text(l, &style, None).size.x + 30.0).sum();
                    let r =
                        ui.add(TextField::new(tr("Replace with"), &mut self.find.new).max_length(1000).width((ui.available_width() - wide - 8.0).max(80.0)));
                    let one = r.submitted(ui) | ui.add(Button::new(labels[0]).small()).clicked;
                    if ui.add(Button::new(labels[1]).small()).clicked {
                        let n = self.work.replace_all(&self.find.text, &self.find.new, now);
                        ui.toast(format!("{}: {n}", tr("Replaced")));
                    } else if one {
                        self.replace(now);
                    }
                });
            }
        });
        if let Some(back) = step {
            self.next(back);
        }
        self.view.found = self.find.all.clone();
        if close {
            self.find.open = false;
            self.view.take_focus();
        }
    }

    // ---- Menus ----

    fn items(&mut self, ui: &mut Ui, all: &[(&str, Icon, &str, Act, bool)]) {
        for (name, icon, keys, act, on) in all {
            if ui.enabled(*on, |ui| ui.add(MenuItem::new(tr(name)).icon(*icon).shortcut(*keys)).clicked) {
                self.later = Some(*act);
                ui.ctx.request_repaint();
            }
        }
    }

    fn insert_items(&mut self, ui: &mut Ui) {
        self.items(
            ui,
            &[
                ("Picture…", icons::PHOTO, "", Act::Picture, true),
                ("Table…", icons::TABLE, "", Act::Table, self.work.doc.para(self.work.caret.para).cell.is_none()),
                ("New page", icons::NOTE_PLUS, "Ctrl+Enter", Act::Break, true),
            ],
        );
    }

    fn menu(&mut self, ui: &mut Ui, small: bool) {
        let (undo, redo) = (self.work.can_undo(), self.work.can_redo());
        MenuButton::icon_only(icons::MORE).name(tr("More")).menu_width(270.0).show(ui, |ui| {
            self.items(
                ui,
                &[
                    ("New", icons::PLUS, "Ctrl+N", Act::New, true),
                    ("Open…", icons::FOLDER_OPEN, "Ctrl+O", Act::Open, true),
                    ("Save", icons::SAVE, "Ctrl+S", Act::Save, true),
                    ("Save as…", icons::DOWNLOAD, "Ctrl+Shift+S", Act::SaveAs, true),
                ],
            );
            ui.separator();
            self.items(
                ui,
                &[
                    ("Undo", icons::UNDO, "Ctrl+Z", Act::Undo, undo),
                    ("Redo", icons::REDO, "Ctrl+Y", Act::Redo, redo),
                    ("Find and replace", icons::SEARCH, "Ctrl+H", Act::Replace, true),
                ],
            );
            ui.separator();
            if small {
                self.insert_items(ui);
                ui.separator();
            }
            self.items(
                ui,
                &[
                    ("Look of letters", icons::PALETTE, "Ctrl+1", Act::Looks, true),
                    ("Paper…", icons::RULER, "", Act::Paper, true),
                    ("Word count…", icons::HASH, "", Act::Count, true),
                ],
            );
            if ui.add(MenuItem::new(tr("Check spelling")).icon(icons::TEXT).checked(self.spelling)).clicked {
                self.later = Some(Act::Spelling);
            }
            ui.separator();
            for (name, icon, keys, by) in
                [("Zoom in", icons::ZOOM_IN, "Ctrl++", 1), ("Zoom out", icons::ZOOM_OUT, "Ctrl+-", -1), ("Fit width", icons::ARROWS_HORIZONTAL, "Ctrl+0", 0)]
            {
                if ui.add(MenuItem::new(tr(name)).icon(icon).shortcut(keys).keep_open()).clicked {
                    self.later = Some(Act::Zoom(by));
                }
            }
        });
    }

    fn list_items(&mut self, ui: &mut Ui) {
        let set = self.work.doc.para(self.work.selection().0.para).set;
        for (name, icon, keys, list) in
            [("Bullets", icons::LIST, "Ctrl+Shift+8", List::Bullets), ("Numbers", icons::NUMBERED_LIST, "Ctrl+Shift+7", List::Numbers)]
        {
            if ui.add(MenuItem::new(tr(name)).icon(icon).shortcut(keys).checked(set.list == list)).clicked {
                self.later = Some(Act::List(list));
            }
        }
        if set.list == List::Numbers && ui.add(MenuItem::new(tr("Go on counting")).icon(icons::HASH).checked(set.goes_on)).clicked {
            self.later = Some(Act::GoesOn);
        }
        ui.separator();
        self.items(
            ui,
            &[
                ("More to the right", icons::INDENT_MORE, "Tab", Act::Shift(true), true),
                ("More to the left", icons::INDENT_LESS, "Shift+Tab", Act::Shift(false), set.level > 0),
            ],
        );
    }

    /// The wrong word at a right click.
    fn wrong_word(&mut self) -> Option<Word> {
        let at = self.work.selection().0;
        let text = &self.work.doc.para(at.para).text;
        let spell = self.spell.as_mut().filter(|_| self.spelling)?;
        let (a, z) = spell.wrong_at(text, at.at)?;
        let word = text[a..z].to_owned();
        spell.look_up(&word);
        Some((at.para, a..z, word))
    }

    fn text_menu(&mut self, ui: &mut Ui, r: &Response) {
        if r.secondary_clicked {
            self.word = self.wrong_word();
        }
        let chosen = self.work.has_selection();
        let table = self.work.doc.para(self.work.caret.para).cell.is_some();
        r.context_menu(ui, |ui| {
            if let Some((para, at, word)) = self.word.clone() {
                let all = self.spell.as_ref().and_then(|s| s.suggestions(&word));
                if all.is_none() {
                    ui.caption(tr("Looking up…"));
                }
                for s in all.iter().flatten().take(4) {
                    if ui.add(MenuItem::new(s.as_str()).icon(icons::CHECK)).clicked {
                        let now = ui.ctx.time();
                        // The text may have changed since.
                        if self.work.doc.paras.get(para).is_some_and(|p| p.text.get(at.clone()) == Some(&word)) {
                            self.work.change(Does::Other, now, |w| {
                                let look = w.doc.para(para).look_at(at.start + 1);
                                w.doc.edit(para).replace(at.clone(), s, look);
                                w.caret = pos(para, at.start + s.len());
                                w.anchor = w.caret;
                            });
                        }
                    }
                }
                if let Some(spell) = &mut self.spell {
                    if ui.add(MenuItem::new(tr("Add to dictionary")).icon(icons::BOOK_PLUS)).clicked {
                        spell.add(&word);
                    }
                    if ui.add(MenuItem::new(tr("Ignore")).icon(icons::EYE_OFF)).clicked {
                        spell.ignore(&word);
                    }
                }
                ui.separator();
            }
            self.items(
                ui,
                &[
                    ("Cut", icons::CUT, "Ctrl+X", Act::Cut, chosen),
                    ("Copy", icons::COPY, "Ctrl+C", Act::Copy, chosen),
                    ("Paste", icons::PASTE, "Ctrl+V", Act::Paste, true),
                    ("Paste text only", icons::PASTE, "", Act::PastePlain, true),
                ],
            );
            ui.separator();
            if table {
                self.items(
                    ui,
                    &[
                        ("Row above", icons::ROWS, "", Act::Grow(true, false), true),
                        ("Row below", icons::ROWS, "", Act::Grow(true, true), true),
                        ("Column left", icons::COLUMNS, "", Act::Grow(false, false), true),
                        ("Column right", icons::COLUMNS, "", Act::Grow(false, true), true),
                    ],
                );
                ui.separator();
                self.items(
                    ui,
                    &[
                        ("Delete row", icons::TRASH, "", Act::Shrink(true), true),
                        ("Delete column", icons::TRASH, "", Act::Shrink(false), true),
                        ("Delete table", icons::TRASH, "", Act::RemoveTable, true),
                    ],
                );
            } else {
                self.insert_items(ui);
            }
        });
    }

    /// The bar with the looks of the letters that are selected.
    fn shelf(&mut self, ui: &mut Ui) {
        let w = &self.work;
        let (from, to) = w.selection();
        let picture = from.para == to.para && w.doc.para(from.para).text == PICTURE;
        let (look, kind) = (w.look(), w.doc.para(from.para).set.kind);
        let shown = (self.looks || from != to && !ui.ctx.input.down) && !picture;
        let small = ui.area().width() < 560.0;
        let mut act = None;
        kit::shelf(ui, shown, |ui| {
            ui.spacing = 2.0;
            let size = look.size.unwrap_or(kind.size());
            let label = format!("{size}");
            MenuButton::new(label.as_str()).name(tr("Size")).chevron().menu_width(120.0).show(ui, |ui| {
                Scroll::vertical().id("sizes").height(300.0).show(ui, |ui| {
                    ui.spacing = 0.0;
                    for p in POINTS {
                        if ui.add(MenuItem::new(format!("{p}")).checked(p == size)).clicked {
                            act = Some(Act::Size(p));
                        }
                    }
                });
            });
            for (icon, name, on, a) in [
                (icons::BOLD, "Bold (Ctrl+B)", look.bold, Act::Bold),
                (icons::ITALIC, "Italic (Ctrl+I)", look.italic, Act::Italic),
                (icons::UNDERLINE, "Underline (Ctrl+U)", look.underline, Act::Underline),
                (icons::STRIKETHROUGH, "Strike through", look.strike, Act::Strike),
            ] {
                if ui.add(Button::icon_only(icon).clear().small().selected(on)).tooltip(ui, tr(name)).clicked {
                    act = Some(a);
                }
            }
            for (icon, name, now, colors, marks) in
                [(icons::BRUSH, "Text color", look.color, &INKS[..], false), (icons::HIGHLIGHTER, "Marker", look.marker, &MARKERS[..], true)]
            {
                let of = |c| if marks { Act::Marker(c) } else { Act::Ink(c) };
                MenuButton::icon_only(icon).name(tr(name)).menu_width(230.0).show(ui, |ui| {
                    if ui.add(MenuItem::new(tr("No color")).icon(icons::CLOSE).checked(now.is_none())).clicked {
                        act = Some(of(None));
                    }
                    if let Some(c) = swatches(ui, colors, now, 6) {
                        act = Some(of(Some(c)));
                        ui.close_popover();
                    }
                });
            }
            let mut rest = vec![(icons::ERASER, "Remove looks", Act::Plain)];
            if from != to && !small {
                rest.extend([(icons::COPY, "Copy", Act::Copy), (icons::CUT, "Cut", Act::Cut)]);
            }
            for (icon, name, a) in rest {
                if ui.add(Button::icon_only(icon).clear().small()).tooltip(ui, tr(name)).clicked {
                    act = Some(a);
                }
            }
        });
        if act.is_some() {
            self.later = act;
            ui.ctx.request_repaint();
        }
    }

    // ---- Dialogs ----

    fn dialogs(&mut self, ui: &mut Ui) {
        self.paper_dialog(ui);
        self.table_dialog(ui);
        self.questions(ui);
    }

    fn paper_dialog(&mut self, ui: &mut Ui) {
        let Some(mut f) = self.paper.take() else { return };
        let (mut open, mut done) = (true, false);
        ui.modal("paper", &mut open, 360.0, |ui| {
            ui.subheading(tr("Paper"));
            let names: Vec<&str> = SHEETS.iter().map(|s| s.0).collect();
            let edges: Vec<&str> = EDGES.iter().map(|e| tr(e.0)).collect();
            ui.setting(tr("Size"), |ui| _ = ui.combo_sized(tr("Size"), &mut f.size, &names, 150.0));
            ui.setting(tr("Margins"), |ui| _ = ui.combo_sized(tr("Margins"), &mut f.edges, &edges, 150.0));
            ui.segmented(&mut f.turned, &[tr("Upright"), tr("Across")]);
            ui.row_right(|ui| {
                done = ui.button(tr("Cancel")).clicked;
                if ui.prominent_button(tr("Done")).clicked {
                    let (_, w, h) = SHEETS[f.size.min(SHEETS.len() - 1)];
                    let (width, height) = if f.turned == 1 { (h, w) } else { (w, h) };
                    let page = Page { width, height, margins: [EDGES[f.edges.min(EDGES.len() - 1)].1; 4] };
                    let now = ui.ctx.time();
                    self.work.change(Does::Other, now, |w| w.doc.page = page);
                    done = true;
                }
            });
        });
        if open && !done {
            self.paper = Some(f);
        } else {
            self.view.take_focus();
        }
    }

    fn table_dialog(&mut self, ui: &mut Ui) {
        let Some(mut f) = self.table.take() else { return };
        let (mut open, mut done) = (true, false);
        ui.modal("table", &mut open, 320.0, |ui| {
            ui.subheading(tr("New table"));
            ui.setting(format!("{}: {}", tr("Rows"), f.rows), |ui| _ = ui.stepper(tr("Rows"), &mut f.rows, 1.0..=100.0));
            ui.setting(format!("{}: {}", tr("Columns"), f.cols), |ui| _ = ui.stepper(tr("Columns"), &mut f.cols, 1.0..=20.0));
            ui.row_right(|ui| {
                done = ui.button(tr("Cancel")).clicked;
                if ui.prominent_button(tr("Insert")).clicked {
                    let now = ui.ctx.time();
                    self.work.put_table(f.rows as u16, f.cols as u16, now);
                    self.view.show_caret();
                    done = true;
                }
            });
        });
        if open && !done {
            self.table = Some(f);
        } else {
            self.view.take_focus();
        }
    }

    fn questions(&mut self, ui: &mut Ui) {
        let Some(asks) = self.asks.take() else { return };
        let (cancel, mut open) = (tr("Cancel"), true);
        let answer = match &asks {
            Ask::Close(_) => {
                let title = format!("{} {}?", tr("Do you want to save changes to"), self.name());
                ui.alert(&mut open, &title, tr("What is not saved is lost."), &[cancel, tr("Don't save"), tr("Save")])
            }
            Ask::Replace => {
                let title = format!("{}: {}", tr("Another program has changed the file"), self.name());
                ui.alert(&mut open, &title, tr("Saving replaces what it wrote."), &[cancel, tr("Replace")])
            }
            Ask::Loses(text) => ui.alert(&mut open, &format!("{} {}?", tr("Save"), self.name()), text, &[cancel, tr("Save as…"), tr("Save")]),
            Ask::Trouble(title, text) => ui.alert(&mut open, tr(title), text, &[tr("OK")]),
            Ask::Count => {
                let (words, letters) = file::count(&self.work.doc);
                let (page, pages) = self.view.page_of(&self.work);
                let mut text = format!("{}: {words}\n{}: {letters}\n{}: {pages} ({} {page})", tr("Words"), tr("Letters"), tr("Pages"), tr("now on page"));
                if self.work.has_selection() {
                    let (from, to) = self.work.selection();
                    let (words, letters) = self.work.doc.count(from, to);
                    text.push_str(&format!("\n\n{}\n{}: {words}\n{}: {letters}", tr("In the selection"), tr("Words"), tr("Letters")));
                }
                ui.alert(&mut open, tr("Word count"), &text, &[tr("OK")])
            }
        };
        let Some(answer) = answer else {
            if open {
                self.asks = Some(asks);
            } else {
                self.then = None;
                self.view.take_focus();
            }
            return;
        };
        match (asks, answer) {
            (Ask::Close(next), 1) => {
                self.work.mark_saved();
                self.follow(ui.ctx, next);
            }
            (Ask::Close(next), 2) => {
                self.then = Some(next);
                self.save(ui.ctx, false);
            }
            (Ask::Replace, 1) => self.save(ui.ctx, true),
            (Ask::Loses(_), 1) => self.save_as(ui.ctx),
            (Ask::Loses(_), 2) => {
                self.knows = true;
                self.save(ui.ctx, true);
            }
            _ => self.then = None,
        }
        self.view.take_focus();
        ui.ctx.request_repaint();
    }

    fn shortcut(ctx: &mut Context) -> Option<Act> {
        let m = ctx.input.modifiers;
        if !ctx.has_keyboard() || !m.command || m.alt {
            return None;
        }
        let all = [
            ('n', Act::New),
            ('o', Act::Open),
            ('s', if m.shift { Act::SaveAs } else { Act::Save }),
            ('f', Act::Find),
            ('h', Act::Replace),
            ('=', Act::Zoom(1)),
            ('+', Act::Zoom(1)),
            ('-', Act::Zoom(-1)),
            ('0', Act::Zoom(0)),
        ];
        all.into_iter().find(|(k, _)| ctx.input.take_shortcut(*k)).map(|a| a.1)
    }

    /// Shortcuts for the text, which a field has for itself.
    fn text_shortcut(&self, ctx: &mut Context) -> Option<Act> {
        let m = ctx.input.modifiers;
        if ctx.focus() != self.view.id || !ctx.has_keyboard() || !m.command {
            return None;
        }
        if m.alt {
            let kinds = [('0', Kind::Body), ('1', Kind::One), ('2', Kind::Two), ('3', Kind::Three)];
            return kinds.into_iter().find(|(k, _)| ctx.input.take_shortcut(*k)).map(|k| Act::Kind(k.1));
        }
        if m.shift {
            let all = [
                ('v', Act::PastePlain),
                ('x', Act::Strike),
                ('z', Act::Redo),
                ('7', Act::List(List::Numbers)),
                ('8', Act::List(List::Bullets)),
                ('.', Act::Larger(true)),
                (',', Act::Larger(false)),
            ];
            return all.into_iter().find(|(k, _)| ctx.input.take_shortcut(*k)).map(|a| a.1);
        }
        let all = [
            ('z', Act::Undo),
            ('y', Act::Redo),
            ('x', Act::Cut),
            ('c', Act::Copy),
            ('a', Act::SelectAll),
            ('b', Act::Bold),
            ('i', Act::Italic),
            ('u', Act::Underline),
            ('l', Act::Side(Side::Left)),
            ('e', Act::Side(Side::Center)),
            ('r', Act::Side(Side::Right)),
            ('j', Act::Side(Side::Both)),
            ('1', Act::Looks),
        ];
        all.into_iter().find(|(k, _)| ctx.input.take_shortcut(*k)).map(|a| a.1)
    }
}

impl Program for Writer {
    fn header(&mut self, ui: &mut Ui) {
        let one = ui.ctx.theme.control_height + 8.0;
        let room = ui.available_width();
        let w = &self.work;
        let set = w.doc.para(w.selection().0.para).set;
        let look = w.look();
        // What has no room is in the menu and on the shelf.
        let wide = 142.0;
        let small = room < wide + 4.0 * one + 8.0;
        let letters = room > wide + 7.0 * one + 8.0;
        let button = MenuButton::new(tr(set.kind.name())).name(tr("Kind of paragraph")).chevron();
        button.menu_width(230.0).show(ui, |ui| {
            for (i, k) in Kind::ALL.into_iter().enumerate() {
                let keys = ["Ctrl+Alt+0", "", "Ctrl+Alt+1", "Ctrl+Alt+2", "Ctrl+Alt+3"][i];
                if ui.add(MenuItem::new(tr(k.name())).shortcut(keys).checked(k == set.kind)).clicked {
                    self.later = Some(Act::Kind(k));
                }
            }
        });
        if letters {
            for (icon, name, on, a) in [
                (icons::BOLD, "Bold (Ctrl+B)", look.bold, Act::Bold),
                (icons::ITALIC, "Italic (Ctrl+I)", look.italic, Act::Italic),
                (icons::UNDERLINE, "Underline (Ctrl+U)", look.underline, Act::Underline),
            ] {
                if ui.add(Button::icon_only(icon).selected(on)).tooltip(ui, tr(name)).clicked {
                    self.later = Some(a);
                }
            }
        }
        ui.row_right(|ui| {
            let icon = if set.list == List::Numbers { icons::NUMBERED_LIST } else { icons::LIST };
            MenuButton::icon_only(icon).name(tr("List")).menu_width(250.0).show(ui, |ui| self.list_items(ui));
            let icon = SIDES.iter().find(|s| s.2 == set.side).map_or(icons::ALIGN_LEFT, |s| s.1);
            MenuButton::icon_only(icon).name(tr("Alignment")).menu_width(210.0).show(ui, |ui| {
                for ((name, icon, side), keys) in SIDES.into_iter().zip(["Ctrl+L", "Ctrl+E", "Ctrl+R", "Ctrl+J"]) {
                    if ui.add(MenuItem::new(tr(name)).icon(icon).shortcut(keys).checked(side == set.side)).clicked {
                        self.later = Some(Act::Side(side));
                    }
                }
            });
            if !small {
                MenuButton::icon_only(icons::PLUS).name(tr("Insert")).menu_width(220.0).show(ui, |ui| self.insert_items(ui));
            }
            self.menu(ui, small);
        });
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        if self.work.is_modified() {
            self.asks = Some(Ask::Close(Next::Leave));
            ctx.request_repaint();
            return false;
        }
        true
    }

    fn system_event(&mut self, ctx: &mut Context, e: &abi::Event) -> bool {
        if e.kind != ev::KEY_DOWN || !ctx.has_keyboard() {
            return false;
        }
        let shift = e.mods & mods::SHIFT != 0;
        let here = ctx.focus() == self.view.id && self.view.id.is_some();
        match e.code {
            key::TAB if here && e.mods & (mods::ALT | mods::CTRL) == 0 => self.tab = Some(shift),
            c if c == key::f(3) => self.later = Some(Act::Next(shift)),
            _ => return false,
        }
        ctx.request_repaint();
        true
    }

    fn ui(&mut self, ui: &mut Ui) {
        while let Ok((path, r)) = self.news.1.try_recv() {
            self.opened(&path, r);
        }
        if let Some((what, why)) = self.spell.as_mut().and_then(Spell::hear) {
            ui.toast(format!("{}: {why}", tr(what)));
        }
        self.chosen(ui.ctx);
        let dot = if self.work.is_modified() { "• " } else { "" };
        ui.ctx.command(Command::SetTitle(if kit::is_narrow(ui) {
            format!("{dot}{}", self.name())
        } else {
            format!("{dot}{} — {}", self.name(), tr("Writer"))
        }));
        if self.reading.is_some() {
            let place = Rect::from_center_size(ui.area().center(), vec2(40.0, 40.0));
            ui.at(ui.id().with("reading"), place, |ui| _ = ui.spinner());
            return self.questions(ui);
        }
        // A click beside everything takes the focus from the text; typing still goes there.
        if ui.ctx.focus().is_none() {
            self.view.take_focus();
        }
        let screen = ui.ctx.screen();
        if self.asks.is_none()
            && let Some(drag::Files(paths)) = drag::take(ui.ctx, screen, drag::Effect::Take)
            && let Some(p) = paths.first()
        {
            // A picture goes into the text, anything else is opened.
            if files::kind(p) == Some("image") {
                self.add_picture(ui.ctx.time(), p);
            } else {
                self.leave_for(ui.ctx, Next::Open(p.clone()));
            }
        }
        if let Some(a) = Self::shortcut(ui.ctx).or_else(|| self.text_shortcut(ui.ctx)).or(self.later.take()) {
            self.act(ui, a);
        }
        if let Some(back) = self.tab.take() {
            let now = ui.ctx.time();
            self.work.tab(back, now);
            self.view.show_caret();
        }
        if ui.ctx.focus() == self.view.id {
            self.paste(ui);
        }
        let all = ui.area();
        ui.advance_to(all.max, all.max);
        if self.spelling {
            self.view.spell = self.spell.take();
        }
        let r = ui.at(ui.id().with("paper"), all, |ui| self.view.show(ui, &mut self.work, all)).inner;
        if let Some(spell) = self.view.spell.take() {
            self.spell = Some(spell);
        }
        let told = (self.work.caret, self.work.anchor, self.work.version(), self.work.look());
        if self.told != Some(told) {
            // The title bar is drawn first, so it shows a change only the next time.
            self.told = Some(told);
            ui.ctx.request_repaint();
        }
        self.text_menu(ui, &r);
        ui.at(ui.id().with("shelf"), all, |ui| self.shelf(ui));
        ui.at(ui.id().with("finder"), all, |ui| self.finder(ui));
        self.dialogs(ui);
    }
}

fn command(args: &[String]) -> i32 {
    let a = |i: usize| args.get(i).map_or("", String::as_str);
    let open = |path: &str| {
        file::read(path).map(|d| d.0).map_err(|e| {
            println!("writer: {path}: {e}");
            log(&format!("refused {path}"));
        })
    };
    match (a(0), args.len()) {
        ("--text", 2) => {
            let Ok(doc) = open(a(1)) else { return 1 };
            let text = file::text(&doc);
            println!("{text}");
            for line in text.lines().take(20) {
                log(&format!("text: {line}"));
            }
            0
        }
        ("--count", 2) => {
            let Ok(doc) = open(a(1)) else { return 1 };
            let (words, letters) = file::count(&doc);
            println!("{words} words, {letters} letters");
            log(&format!("{words} words, {letters} letters"));
            0
        }
        ("--convert", 3) => {
            let Ok(doc) = open(a(1)) else { return 1 };
            match file::bytes(&doc, a(2)).and_then(|b| files::replace(a(2), b).map_err(|e| e.to_string())) {
                Ok(()) => {
                    log(&format!("wrote {}", a(2)));
                    0
                }
                Err(e) => {
                    println!("writer: {}: {e}", a(2));
                    log(&format!("cannot write {}", a(2)));
                    1
                }
            }
        }
        _ => {
            println!("usage: writer [FILE | --text FILE | --count FILE | --convert FILE NEW]");
            2
        }
    }
}

pub fn main() {
    alovira::add_words(include_str!("th.txt"));
    let args = rt::args();
    if args.first().is_some_and(|a| a.starts_with("--")) {
        std::process::exit(command(&args));
    }
    log("ready");
    App::new("Writer").size(980.0, 720.0).run_program(Writer::new(args.first()));
}
