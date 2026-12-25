//! Sheets: a spreadsheet with formulas, several sheets and charts, for files of the kinds .xlsx and
//! .csv.
//!
//! From a terminal: `sheets --value FILE CELL` shows a value, and `sheets --convert FILE NEW` writes
//! a file in another format.

mod book;
mod calc;
mod chart;
mod csv;
mod doc;
mod edit;
mod file;
mod format;
mod formula;
mod functions;
mod line;
mod place;
mod value;
mod view;
mod xlsx;

use std::sync::mpsc::{Receiver, Sender, channel};

use abi::{ev, key, mods};
use alovira::context::Command;
use alovira::prelude::*;
use alovira::{FileDialog, Response, drag, files, icons, kit, waker};
use notepad::parts::swatches;

use book::{Align, Book, Chart as Drawn, ChartKind, Style};
use doc::Doc;
use edit::Clip;
use file::Stamp;
use format::{Format, Kind, Speaks};
use formula::Shift;
use line::Look;
use place::{Area, COLUMNS, ROWS, column_name};
use value::Value;
use view::Grid;
use xlsx::Lost;

/// Where new files go.
const FOLDER: &str = "/home/Documents";
/// Files up to this size are read at once, larger ones in the background.
const QUICK: u64 = 256 << 10;
/// Height of the strip with the sheets.
const STRIP: f32 = 40.0;

/// What a menu or a key asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    New,
    Open,
    Save,
    SaveAs,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    PasteValues,
    Clear,
    SelectAll,
    Find,
    Next(bool),
    GoTo,
    Bold,
    Italic,
    Underline,
    Side(Align),
    Kind(Kind),
    Decimals(bool),
    Ink(Option<[u8; 3]>),
    Fill(Option<[u8; 3]>),
    Plain,
    Sum,
    FillDown(bool),
    Insert(bool),
    Remove(bool),
    Fit,
    Sort(bool),
    SortBy,
    Chart,
    EditChart,
    DeleteChart,
    Functions,
    AddSheet,
    Rename,
    Duplicate,
    DeleteSheet,
    Move(bool),
    Zoom(i32),
    Today,
    Turn(bool),
    Looks,
}

/// A question that has to be answered first.
enum Ask {
    /// Whether to save before something else takes the place of the book.
    Close(Next),
    /// The file is no longer the one that was read.
    Replace,
    /// The format of the file does not keep everything.
    Loses(String),
    Trouble(&'static str, String),
}

/// What follows when the book may go.
#[derive(Clone, PartialEq)]
enum Next {
    Leave,
    New,
    Open(String),
    /// Choose a file to open.
    Choose,
}

#[derive(Default)]
struct Find {
    open: bool,
    focus: bool,
    text: String,
    /// For which text and which calculation the places were found.
    of: Option<(String, u32, u64)>,
    now: usize,
}

struct SortForm {
    area: Area,
    column: usize,
    order: usize,
    header: bool,
}

struct ChartForm {
    /// The one that is changed, or none for a new one.
    old: Option<usize>,
    kind: usize,
    title: String,
    area: String,
    wrong: bool,
}

type News = (String, Result<(Doc, Lost), String>);

struct Sheets {
    doc: Doc,
    grid: Grid,
    path: Option<String>,
    stamp: Option<Stamp>,
    lost: Lost,
    /// The user knows that the format of the file does not keep everything.
    knows: bool,
    asks: Option<Ask>,
    /// What happens once the book is saved.
    then: Option<Next>,
    /// A dialog for a file name is open.
    naming: bool,
    reading: Option<String>,
    news: (Sender<News>, Receiver<News>),
    later: Option<Act>,
    /// The Tab key went down, and whether with Shift.
    tab: Option<bool>,
    f2: bool,
    /// The shelf with the looks of cells is open.
    looks: bool,
    find: Find,
    go: Option<String>,
    rename: Option<(usize, String)>,
    sort: Option<SortForm>,
    chart: Option<ChartForm>,
    functions: Option<String>,
    /// What the title bar shows.
    told: Option<(usize, doc::Sight, u64, Option<line::Line>)>,
    /// Counts the changes, for what is looked up again after each.
    turn: u64,
    /// The sums of what is selected, and for what they are.
    sums: Option<((u32, Area, u64), edit::Sums)>,
}

const PALETTE: [([u8; 3], &str); 12] = [
    ([0x20, 0x20, 0x22], "Black"),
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
];
const LIGHT: [([u8; 3], &str); 12] = [
    ([0xff, 0xff, 0xff], "White"),
    ([0xe5, 0xe7, 0xeb], "Gray"),
    ([0xfb, 0xd0, 0xcd], "Red"),
    ([0xfd, 0xdc, 0xb5], "Orange"),
    ([0xff, 0xf0, 0xa8], "Yellow"),
    ([0xcb, 0xec, 0xc8], "Green"),
    ([0xc2, 0xea, 0xe4], "Teal"),
    ([0xcb, 0xe0, 0xfb], "Blue"),
    ([0xd5, 0xd6, 0xf8], "Indigo"),
    ([0xe6, 0xd3, 0xf5], "Purple"),
    ([0xf9, 0xd0, 0xe4], "Pink"),
    ([0xe8, 0xd6, 0xc6], "Brown"),
];

const KINDS: [(&str, Kind, f64); 10] = [
    ("Automatic", Kind::General, 1234.5),
    ("Number", Kind::Number, 1234.5),
    ("Without commas", Kind::Fixed, 1234.5),
    ("Percent", Kind::Percent, 0.125),
    ("Baht", Kind::Baht, 1234.5),
    ("Date", Kind::Date, 46380.0),
    ("Long date", Kind::LongDate, 46380.0),
    ("Date and time", Kind::DateTime, 46380.5625),
    ("Time", Kind::Time, 0.5625),
    ("Text", Kind::Text, 1234.5),
];

fn log(s: &str) {
    rt::log(&format!("sheets: {s}"));
}

fn blank() -> Doc {
    Doc::new(Book::new(&format!("{} 1", tr("Sheet"))))
}

/// Writes a number of the sums at the bottom.
fn short(n: f64, f: Format) -> String {
    let f = if f.kind == Kind::General || f.kind.is_date() { Format::default() } else { f };
    f.show(&format::round(n, 10).into(), 11, Speaks::now())
}

impl Sheets {
    fn new(path: Option<&String>) -> Self {
        let mut s = Self {
            doc: blank(),
            grid: Grid::new(1.0),
            path: None,
            stamp: None,
            lost: Lost::new(),
            knows: false,
            asks: None,
            then: None,
            naming: false,
            reading: None,
            news: channel(),
            later: None,
            tab: None,
            f2: false,
            looks: false,
            find: Find::default(),
            go: None,
            rename: None,
            sort: None,
            chart: None,
            functions: None,
            told: None,
            turn: 0,
            sums: None,
        };
        if let Some(p) = path {
            s.open(p);
        }
        s
    }

    fn name(&self) -> &str {
        self.path.as_deref().map_or(tr("Untitled"), |p| p.rsplit('/').next().unwrap_or(p))
    }

    // ---- Files ----

    fn put(&mut self, path: Option<String>, doc: Doc, lost: Lost) {
        self.stamp = path.as_deref().and_then(Stamp::of);
        (self.doc, self.path, self.lost, self.knows, self.reading) = (doc, path, lost, false, None);
        self.grid = Grid::new(self.grid.zoom);
        self.find = Find::default();
        self.turn += 1;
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
                self.put(Some(path.into()), blank(), Lost::new());
                self.doc.mark_unsaved();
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
                () if file::is_text(&path) && file::loses(&self.doc.book) => {
                    tr("A file of this kind only has the values of one sheet. Formulas, looks and charts are lost.").to_owned()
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
        let done = file::bytes(&self.doc.book, &self.doc.calc, self.doc.now, &path).and_then(|b| files::replace(&path, b).map_err(|e| e.to_string()));
        match done {
            Ok(()) => {
                self.stamp = Stamp::of(&path);
                self.doc.mark_saved();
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

    fn save_as(&mut self, ctx: &mut Context) {
        let (folder, name) = match &self.path {
            Some(p) => (p.rsplit_once('/').map_or("/", |p| p.0), self.name().to_owned()),
            None => (FOLDER, format!("{}.xlsx", tr("Untitled"))),
        };
        ctx.choose_files(FileDialog::save("save").title(tr("Save as…")).starts_in(folder).file_name(name));
        self.naming = true;
    }

    /// Does what comes after the book, or asks first whether to save it.
    fn leave_for(&mut self, ctx: &mut Context, next: Next) {
        if self.doc.is_modified() || self.grid.edit.is_some() {
            self.asks = Some(Ask::Close(next));
        } else {
            self.follow(ctx, next);
        }
    }

    fn follow(&mut self, ctx: &mut Context, next: Next) {
        match next {
            Next::Leave => ctx.command(Command::Close),
            Next::New => self.put(None, blank(), Lost::new()),
            Next::Open(path) => self.open(&path),
            Next::Choose => {
                let folder = self.path.as_deref().and_then(|p| Some(p.rsplit_once('/')?.0.to_owned())).unwrap_or_else(|| FOLDER.into());
                ctx.choose_files(FileDialog::open("open").title(tr("Open")).starts_in(folder).kind(tr("Tables"), &["xlsx", "csv", "tsv"]));
            }
        }
        ctx.request_repaint();
    }

    fn chosen(&mut self, ctx: &mut Context) {
        if let Some(path) = ctx.chosen_files("open").unwrap_or_default().first() {
            self.open(&path.to_string_lossy());
        }
        let Some(path) = ctx.chosen_files("save") else { return };
        self.naming = false;
        self.grid.take_focus();
        let Some(path) = path.first() else {
            self.then = None;
            return;
        };
        let mut path = path.to_string_lossy().into_owned();
        if !path.rsplit('/').next().unwrap_or("").contains('.') {
            path.push_str(".xlsx");
        }
        (self.path, self.stamp, self.knows) = (Some(path), None, false);
        self.save(ctx, true);
    }

    // ---- Actions ----

    /// Runs a change and says why when it fails.
    fn change<R>(&mut self, ui: &mut Ui, f: impl FnOnce(&mut Doc) -> Result<R, &'static str>) -> Option<R> {
        match self.doc.change(f) {
            Ok(r) => Some(r),
            Err(e) => {
                ui.toast_with(icons::WARNING, tr(e));
                None
            }
        }
    }

    fn restyle(&mut self, ui: &mut Ui, f: &dyn Fn(&mut Style)) {
        if let Err(e) = self.doc.restyle(f) {
            ui.toast_with(icons::WARNING, tr(e));
        }
    }

    fn act(&mut self, ui: &mut Ui, act: Act) {
        // Most of this is about whole cells, so what is being written is finished first.
        let stays = matches!(act, Act::Find | Act::Next(_) | Act::Zoom(_) | Act::Functions | Act::Paste | Act::Looks | Act::Turn(_));
        if !stays && self.grid.edit.is_some() && !self.grid.finish(ui, &mut self.doc, false) {
            return;
        }
        let (now, sight, style) = (self.doc.now, self.doc.sight(), self.doc.style());
        let area = sight.area;
        let speaks = Speaks::now();
        self.turn += 1;
        match act {
            Act::New => self.leave_for(ui.ctx, Next::New),
            Act::Open => self.leave_for(ui.ctx, Next::Choose),
            Act::Save => self.save(ui.ctx, false),
            Act::SaveAs => self.save_as(ui.ctx),
            Act::Undo | Act::Redo => {
                if self.doc.undo(act == Act::Redo) {
                    (self.grid.clip, self.grid.chart) = (None, None);
                    self.grid.show_cell();
                }
            }
            Act::Cut | Act::Copy => {
                let clip = Clip::new(&self.doc.book, &self.doc.calc, now, area, act == Act::Cut, speaks);
                ui.ctx.copy_text(clip.text.clone());
                self.grid.clip = Some(clip);
            }
            Act::Paste => ui.ctx.command(Command::Paste),
            Act::PasteValues => {
                let Some(clip) = &self.grid.clip else { return ui.ctx.command(Command::Paste) };
                let clip = clip.values();
                if let Some(a) = self.change(ui, |d| clip.paste(&mut d.book, now, area)) {
                    self.doc.select(a);
                }
            }
            Act::Clear => {
                _ = self.change(ui, |d| {
                    edit::clear(&mut d.book, now, area, false);
                    Ok(())
                })
            }
            Act::SelectAll => {
                // First the table around the cell, then all.
                let table = edit::table(self.doc.sheet(), sight.at);
                self.doc.select(if table.is_one() || area == table { Area::all() } else { table });
            }
            Act::Find => (self.find.open, self.find.focus) = (true, true),
            Act::Next(_) if self.find.text.is_empty() => (self.find.open, self.find.focus) = (true, true),
            Act::Next(back) => self.next(back),
            Act::GoTo => self.go = Some(String::new()),
            Act::Bold => self.restyle(ui, &|s| s.bold = !style.bold),
            Act::Italic => self.restyle(ui, &|s| s.italic = !style.italic),
            Act::Underline => self.restyle(ui, &|s| s.underline = !style.underline),
            Act::Side(a) => self.restyle(ui, &|s| s.align = if style.align == a { Align::Auto } else { a }),
            Act::Kind(k) => {
                let decimals = if k == Kind::Percent { 0 } else { 2 };
                self.restyle(ui, &|s| s.format = Format::new(k, if k.has_decimals() { decimals } else { 0 }));
            }
            Act::Decimals(more) => self.restyle(ui, &|s| {
                let d = s.format.decimals;
                if s.format.kind.has_decimals() {
                    s.format.decimals = if more { (d + 1).min(format::DECIMALS) } else { d.saturating_sub(1) };
                } else if !s.format.kind.is_date() {
                    s.format = Format::new(Kind::Number, u8::from(more));
                }
            }),
            Act::Ink(c) => self.restyle(ui, &|s| s.color = c),
            Act::Fill(c) => self.restyle(ui, &|s| s.fill = c),
            Act::Plain => self.restyle(ui, &|s| *s = Style::default()),
            Act::Sum => self.sum(ui),
            Act::FillDown(down) => {
                let from =
                    if down { Area { to: place::at(area.from.row, area.to.col), ..area } } else { Area { to: place::at(area.to.row, area.from.col), ..area } };
                let (from, to) = match () {
                    // One cell takes what is above or left of it.
                    () if from == area => match sight.at.moved(-i64::from(down), -i64::from(!down)) {
                        Some(p) => (Area::one(p), Area::new(p, sight.at)),
                        None => return,
                    },
                    () => (from, area),
                };
                _ = self.change(ui, |d| edit::fill(&mut d.book, now, from, to));
            }
            Act::Insert(rows) | Act::Remove(rows) => {
                let sheet = self.doc.sheet().id;
                let (at, n, all) = if rows { (area.from.row, area.rows(), ROWS) } else { (area.from.col, area.columns(), COLUMNS) };
                if n == all {
                    return ui.toast(tr("Choose some rows or columns, and not all."));
                }
                let count = if matches!(act, Act::Insert(_)) { i64::from(n) } else { -i64::from(n) };
                self.change(ui, |d| d.book.shift(Shift { sheet, rows, at, count }));
                self.grid.clip = None;
            }
            Act::Fit => self.grid.fit(ui, &mut self.doc, sight.at.col),
            Act::Sort(falling) => {
                let table = if area.is_one() { edit::table(self.doc.sheet(), sight.at) } else { area };
                let header = edit::has_header(self.doc.sheet(), &self.doc.calc, table);
                _ = self.change(ui, |d| {
                    edit::sort(&mut d.book, &d.calc, now, table, sight.at.col, falling, header);
                    Ok(())
                });
            }
            Act::SortBy => {
                let table = if area.is_one() { edit::table(self.doc.sheet(), sight.at) } else { area };
                let header = edit::has_header(self.doc.sheet(), &self.doc.calc, table);
                self.sort = Some(SortForm { area: table, column: (sight.at.col - table.from.col).min(63) as usize, order: 0, header });
            }
            Act::Chart => {
                let a = if area.is_one() { edit::table(self.doc.sheet(), sight.at) } else { area };
                self.chart = Some(ChartForm { old: None, kind: 0, title: String::new(), area: a.name(), wrong: false });
            }
            Act::EditChart => {
                if let Some((i, c)) = self.grid.chart.and_then(|i| Some((i, self.doc.sheet().charts.get(i)?))) {
                    let kind = [ChartKind::Bar, ChartKind::Line, ChartKind::Pie].iter().position(|k| *k == c.kind).unwrap_or(0);
                    self.chart = Some(ChartForm { old: Some(i), kind, title: c.title.clone(), area: c.area.name(), wrong: false });
                }
            }
            Act::DeleteChart => {
                if let Some(i) = self.grid.chart.take().filter(|i| *i < self.doc.sheet().charts.len()) {
                    self.change(ui, |d| Ok(d.book.sheet(now).charts.remove(i)));
                }
            }
            Act::Functions => self.functions = Some(String::new()),
            Act::AddSheet => {
                let name = format!("{} {}", tr("Sheet"), self.doc.book.sheets.len() + 1);
                if self.doc.book.sheets.len() < book::SHEETS && self.change(ui, |d| Ok(d.book.add(&name, now + 1))).is_some() {
                    self.doc.now = now + 1;
                }
            }
            Act::Rename => self.rename = Some((now, self.doc.sheet().name.clone())),
            Act::Duplicate => {
                if self.doc.book.count() + self.doc.sheet().count() > book::CELLS {
                    return ui.toast_with(icons::WARNING, tr(edit::NO_ROOM));
                }
                if self
                    .change(ui, |d| {
                        let _: () = d.book.duplicate(now);
                        Ok(())
                    })
                    .is_some()
                {
                    self.doc.now = now + 1;
                }
            }
            Act::DeleteSheet if self.doc.book.sheets.len() > 1 => {
                let name = self.doc.sheet().name.clone();
                self.change(ui, |d| Ok(d.book.sheets.remove(now)));
                (self.grid.clip, self.grid.chart) = (None, None);
                ui.toast(format!("{}: {name}", tr("Deleted sheet")));
            }
            Act::DeleteSheet => {}
            Act::Move(left) => {
                let to = if left { now.checked_sub(1) } else { Some(now + 1).filter(|i| *i < self.doc.book.sheets.len()) };
                if let Some(to) = to {
                    self.change(ui, |d| {
                        let _: () = d.book.sheets.swap(now, to);
                        Ok(())
                    });
                    self.doc.now = to;
                }
            }
            Act::Zoom(0) => self.grid.set_zoom(&mut self.doc, 1.0),
            Act::Zoom(by) => self.grid.set_zoom(&mut self.doc, self.grid.zoom + 0.1 * by as f32),
            Act::Today => {
                let text = Format::new(Kind::Date, 0).show(&format::now().floor().into(), 11, speaks);
                if self.doc.write(sight.at, &text, false).is_err() {
                    ui.toast_with(icons::WARNING, tr("This cannot be written here."));
                }
            }
            Act::Turn(back) => {
                let n = self.doc.book.sheets.len();
                self.show_sheet((now + if back { n - 1 } else { 1 }) % n);
            }
            Act::Looks => self.looks = !self.looks,
        }
        if !matches!(act, Act::Find | Act::Next(_)) {
            self.grid.take_focus();
        }
        ui.ctx.request_repaint();
    }

    fn show_sheet(&mut self, i: usize) {
        self.doc.now = i;
        self.grid.chart = None;
        self.grid.take_focus();
    }

    /// Writes a sum below the numbers that are selected, or in a cell for those before it.
    fn sum(&mut self, ui: &mut Ui) {
        let (now, s) = (self.doc.now, self.doc.sight());
        let (to, from) = if s.area.is_one() {
            (s.at, edit::before(self.doc.sheet(), &self.doc.calc, s.at))
        } else {
            let used = s.area.common(&self.doc.sheet().used()).unwrap_or(s.area);
            // Of several columns each gets its own sum.
            let Some(row) = used.to.row.checked_add(1).filter(|r| *r < ROWS) else { return };
            let done = self.change(ui, |d| {
                for col in used.from.col..=used.to.col {
                    let a = Area::new(place::at(used.from.row, col), place::at(used.to.row, col));
                    if edit::sums(&d.book.sheets[now], &d.calc, a).numbers > 0
                        && let Some(input) = edit::sum_of(&d.book, a)
                    {
                        let format = d.book.sheets[now].style(a.from).format;
                        let p = place::at(row, col);
                        let style = Style { format, bold: true, ..d.book.sheets[now].style(p) };
                        d.book.sheet(now).put(p, book::Cell { input, style });
                    }
                }
                Ok(())
            });
            if done.is_some() {
                self.doc.go(place::at(row, used.from.col));
                self.grid.show_cell();
            }
            return;
        };
        let text = from.map_or("=SUM(".to_owned(), |a| format!("=SUM({})", a.name()));
        self.doc.go(to);
        self.grid.begin(&self.doc, Some(&text), ui.ctx.time());
        if let Some(e) = &mut self.grid.edit {
            e.quick = false;
        }
    }

    /// Takes what is on the clipboard: cells that were copied here, a table, or a text.
    fn paste(&mut self, ui: &mut Ui) {
        let Some(text) = ui.ctx.input.paste.take_if(|_| self.grid.edit.is_none()) else { return };
        let (now, area) = (self.doc.now, self.doc.sight().area);
        self.turn += 1;
        let clean = |t: &str| t.replace("\r\n", "\n").trim_end_matches('\n').to_owned();
        if let Some(clip) = self.grid.clip.take_if(|c| clean(&c.text) == clean(&text)) {
            if let Some(a) = self.change(ui, |d| clip.paste(&mut d.book, now, area)) {
                self.doc.select(a);
            }
            // What was cut is only there once.
            self.grid.clip = Some(clip).filter(|c| !c.cut);
            return;
        }
        self.grid.clip = None;
        if text.is_empty() {
            return;
        }
        if let Some(a) = self.change(ui, |d| csv::paste(&mut d.book, now, area.from, &text, Speaks::now()).map_err(|_| edit::NO_ROOM)) {
            self.doc.select(a);
        }
    }

    // ---- Finding ----

    fn search(&mut self) {
        let of = Some((self.find.text.clone(), self.doc.sheet().id, self.turn));
        if self.find.of != of {
            self.grid.found = edit::find(&self.doc.book, &self.doc.calc, self.doc.now, &self.find.text, Speaks::now());
            self.find.of = of;
        }
    }

    fn next(&mut self, back: bool) {
        self.search();
        let (all, at) = (&self.grid.found, self.doc.sight().at);
        let to = if back { all.iter().rev().find(|p| **p < at).or(all.last()) } else { all.iter().find(|p| **p > at).or(all.first()) };
        if let Some(p) = to.copied() {
            self.find.now = all.iter().position(|x| *x == p).unwrap_or(0) + 1;
            self.doc.go(p);
            self.grid.show_cell();
        }
    }

    fn finder(&mut self, ui: &mut Ui) {
        if !self.find.open {
            self.grid.found.clear();
            self.find.of = None;
            return;
        }
        self.search();
        let area = ui.area();
        let width = 330.0_f32.min(area.width() - 16.0);
        let place = rect(area.max.x - width - 18.0, area.min.y + 32.0, width, 16.0 + ui.ctx.theme.control_height);
        let count = match self.grid.found.len() {
            _ if self.find.text.is_empty() => String::new(),
            0 => tr("None").into(),
            n if self.grid.found.get(self.find.now.wrapping_sub(1)) == Some(&self.doc.sight().at) => format!("{}/{n}", self.find.now),
            n => n.to_string(),
        };
        let (mut step, mut close) = (None, false);
        Panel::new("find", place).corners(Corners::Smooth(14.0)).padding(8.0).show(ui, |ui| {
            close = ui.ctx.take_escape();
            let small = ui.ctx.theme.control_height * 0.86;
            let room = ui.available_width();
            ui.row(|ui| {
                ui.spacing = 4.0;
                let r = ui.add(TextField::new(tr("Find"), &mut self.find.text).suffix(count.as_str()).max_length(200).width(room - 3.0 * (small + 4.0)));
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
        });
        if let Some(back) = step {
            self.next(back);
        }
        if close {
            self.find.open = false;
            self.grid.take_focus();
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

    fn menu(&mut self, ui: &mut Ui) {
        let (undo, redo) = (self.doc.can_undo(), self.doc.can_redo());
        MenuButton::icon_only(icons::MORE).name(tr("More")).menu_width(260.0).show(ui, |ui| {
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
                    ("Find", icons::SEARCH, "Ctrl+F", Act::Find, true),
                    ("Go to cell…", icons::ARROW_TO_RIGHT, "Ctrl+G", Act::GoTo, true),
                ],
            );
            ui.separator();
            self.items(
                ui,
                &[
                    ("Look of cells", icons::PALETTE, "Ctrl+1", Act::Looks, true),
                    ("Sum", icons::SIGMA, "Alt+=", Act::Sum, true),
                    ("Function…", icons::FUNCTION, "Shift+F3", Act::Functions, true),
                    ("Chart…", icons::BAR_CHART, "", Act::Chart, true),
                    ("Sort…", icons::SORT, "", Act::SortBy, true),
                ],
            );
            ui.separator();
            for (name, icon, keys, by) in [("Zoom in", icons::ZOOM_IN, "Ctrl++", 1), ("Zoom out", icons::ZOOM_OUT, "Ctrl+-", -1)] {
                if ui.add(MenuItem::new(tr(name)).icon(icon).shortcut(keys).keep_open()).clicked {
                    self.later = Some(Act::Zoom(by));
                }
            }
        });
    }

    fn cell_menu(&mut self, ui: &mut Ui, r: &Response) {
        let area = self.doc.sight().area;
        let (rows, columns) = (area.is_rows(), area.is_columns());
        r.context_menu(ui, |ui| {
            self.items(
                ui,
                &[
                    ("Cut", icons::CUT, "Ctrl+X", Act::Cut, true),
                    ("Copy", icons::COPY, "Ctrl+C", Act::Copy, true),
                    ("Paste", icons::PASTE, "Ctrl+V", Act::Paste, true),
                    ("Paste values", icons::PASTE, "", Act::PasteValues, self.grid.clip.is_some()),
                    ("Clear", icons::ERASER, "Del", Act::Clear, true),
                ],
            );
            ui.separator();
            if !columns {
                self.items(ui, &[("Insert rows", icons::ROWS, "", Act::Insert(true), true), ("Delete rows", icons::TRASH, "", Act::Remove(true), true)]);
            }
            if !rows {
                self.items(
                    ui,
                    &[("Insert columns", icons::COLUMNS, "", Act::Insert(false), true), ("Delete columns", icons::TRASH, "", Act::Remove(false), true)],
                );
            }
            ui.separator();
            if columns {
                self.items(ui, &[("Fit width", icons::ARROWS_HORIZONTAL, "", Act::Fit, true)]);
            }
            self.items(
                ui,
                &[
                    ("Sort up", icons::ARROW_UP, "", Act::Sort(false), !rows),
                    ("Sort down", icons::ARROW_DOWN, "", Act::Sort(true), !rows),
                    ("Chart…", icons::BAR_CHART, "", Act::Chart, true),
                ],
            );
        });
    }

    /// The bar with the looks of the cells that are selected.
    fn shelf(&mut self, ui: &mut Ui) {
        let (area, s) = (self.doc.sight().area, self.doc.style());
        let several = !area.is_one() && self.grid.edit.is_none() && !ui.ctx.input.down;
        let narrow = ui.area().width() < 560.0;
        let mut act = None;
        kit::shelf(ui, (self.looks || several) && self.grid.chart.is_none(), |ui| {
            ui.spacing = 2.0;
            for (icon, name, on, a) in [
                (icons::BOLD, "Bold (Ctrl+B)", s.bold, Act::Bold),
                (icons::ITALIC, "Italic (Ctrl+I)", s.italic, Act::Italic),
                (icons::UNDERLINE, "Underline (Ctrl+U)", s.underline, Act::Underline),
            ] {
                if ui.add(Button::icon_only(icon).clear().small().selected(on)).tooltip(ui, tr(name)).clicked {
                    act = Some(a);
                }
            }
            let sides = [("Left", icons::ALIGN_LEFT, Align::Left), ("Center", icons::ALIGN_CENTER, Align::Center), ("Right", icons::ALIGN_RIGHT, Align::Right)];
            let icon = sides.iter().find(|x| x.2 == s.align).map_or(icons::ALIGN_LEFT, |x| x.1);
            MenuButton::icon_only(icon).name(tr("Alignment")).menu_width(180.0).show(ui, |ui| {
                for (name, icon, a) in sides {
                    if ui.add(MenuItem::new(tr(name)).icon(icon).checked(s.align == a)).clicked {
                        act = Some(Act::Side(a));
                    }
                }
            });
            for (icon, name, now, colors, fills) in
                [(icons::BRUSH, "Text color", s.color, &PALETTE, false), (icons::PAINT_BUCKET, "Fill color", s.fill, &LIGHT, true)]
            {
                let of = |c| if fills { Act::Fill(c) } else { Act::Ink(c) };
                MenuButton::icon_only(icon).name(tr(name)).menu_width(230.0).show(ui, |ui| {
                    if ui.add(MenuItem::new(tr("None")).icon(icons::CLOSE).checked(now.is_none())).clicked {
                        act = Some(of(None));
                    }
                    if let Some(c) = swatches(ui, colors, now, 6) {
                        act = Some(of(Some(c)));
                        ui.close_popover();
                    }
                });
            }
            let kind = KINDS.iter().find(|k| k.1 == s.format.kind).map_or("Automatic", |k| k.0);
            let button = if narrow {
                MenuButton::icon_only(icons::HASH).name(tr("Number format"))
            } else {
                MenuButton::new(tr(kind)).name(tr("Number format")).chevron()
            };
            button.menu_width(280.0).show(ui, |ui| {
                for (name, kind, n) in KINDS {
                    let sample = Format::new(kind, if kind == Kind::Percent { 1 } else { 2 }).show(&n.into(), 11, Speaks::now());
                    if ui.add(MenuItem::new(tr(name)).shortcut(sample.as_str()).checked(s.format.kind == kind)).clicked {
                        act = Some(Act::Kind(kind));
                    }
                }
            });
            for (label, name, more) in [(".0", "Fewer decimals", false), (".00", "More decimals", true)] {
                if ui.add(Button::new(label).clear().small().id(name)).tooltip(ui, tr(name)).clicked {
                    act = Some(Act::Decimals(more));
                }
            }
            if ui.add(Button::icon_only(icons::ERASER).clear().small()).tooltip(ui, tr("Remove looks")).clicked {
                act = Some(Act::Plain);
            }
        });
        if act.is_some() {
            self.later = act;
            ui.ctx.request_repaint();
        }
    }

    /// The sheets, and at the end what the selected numbers come to.
    fn strip(&mut self, ui: &mut Ui, area: Rect) {
        let line = ui.surface.separator();
        ui.painter().fill(rect(area.min.x, area.min.y, area.width(), 1.0), Corners::Sharp, line);
        let key = (self.doc.sheet().id, self.doc.sight().area, self.turn);
        if self.sums.as_ref().is_none_or(|s| s.0 != key) {
            let sums = if key.1.is_one() { edit::Sums::default() } else { edit::sums(self.doc.sheet(), &self.doc.calc, key.1) };
            self.sums = Some((key, sums));
        }
        let sums = self.sums.as_ref().map(|s| s.1).unwrap_or_default();
        let format = self.doc.sheet().style(key.1.from).format;
        let mut parts = Vec::new();
        if sums.numbers > 0 {
            parts.push(format!("{} {}", tr("Sum"), short(sums.sum, format)));
            parts.push(format!("{} {}", tr("Average"), short(sums.sum / sums.numbers as f64, format)));
        }
        if sums.filled > 1 {
            parts.push(format!("{} {}", tr("Count"), sums.filled));
        }
        let style = ui.ctx.theme.caption();
        // The sum is the last to go when there is no room.
        let mut told = None;
        while !parts.is_empty() {
            let l = ui.layout_text(&parts.join("    "), &style, None);
            if l.size.x < 0.6 * area.width() {
                told = Some(l);
                break;
            }
            parts.pop();
        }
        let wide = told.as_ref().map_or(0.0, |l| l.size.x + 24.0);
        if let Some(l) = told {
            let ink = ui.surface.secondary();
            ui.painter().text(vec2(area.max.x - 14.0 - l.size.x, area.center().y - 0.5 * l.size.y), &l, ink);
        }
        let height = ui.ctx.theme.control_height * 0.86;
        let row = rect(area.min.x + 8.0, area.center().y - 0.5 * height, area.width() - wide - 16.0, height);
        let (mut to, mut act) = (None, None);
        let (count, now) = (self.doc.book.sheets.len(), self.doc.now);
        ui.at(ui.id().with("sheets"), row, |ui| {
            Scroll::horizontal().id("sheets").width(row.width()).height(height).fade_sides(10.0, 10.0).show(ui, |ui| {
                ui.spacing = 4.0;
                for (i, s) in self.doc.book.sheets.iter().enumerate() {
                    ui.keyed(s.id, |ui| {
                        let r = ui.add(Button::new(s.name.as_str()).small().clear().selected(i == now).id("sheet"));
                        if r.clicked {
                            to = Some(i);
                        }
                        if r.secondary_clicked {
                            to = Some(i);
                        }
                        r.context_menu(ui, |ui| {
                            let all = [
                                ("Rename…", icons::PENCIL, Act::Rename, true),
                                ("Duplicate", icons::COPY, Act::Duplicate, true),
                                ("Move left", icons::ARROW_LEFT, Act::Move(true), i > 0),
                                ("Move right", icons::ARROW_RIGHT, Act::Move(false), i + 1 < count),
                                ("Delete", icons::TRASH, Act::DeleteSheet, count > 1),
                            ];
                            for (name, icon, a, on) in all {
                                if ui.enabled(on, |ui| ui.add(MenuItem::new(tr(name)).icon(icon)).clicked) {
                                    act = Some(a);
                                }
                            }
                        });
                    });
                }
                if ui.add(Button::icon_only(icons::PLUS).small().clear()).tooltip(ui, tr("New sheet (Shift+F11)")).clicked {
                    act = Some(Act::AddSheet);
                }
            });
        });
        if let Some(i) = to {
            // A click on the sheet that is shown already gives it a name.
            self.show_sheet(i);
        }
        if act.is_some() {
            self.later = act;
            ui.ctx.request_repaint();
        }
    }

    // ---- Dialogs ----

    fn dialogs(&mut self, ui: &mut Ui) {
        self.go_dialog(ui);
        self.rename_dialog(ui);
        self.sort_dialog(ui);
        self.chart_dialog(ui);
        self.function_dialog(ui);
        self.questions(ui);
    }

    fn go_dialog(&mut self, ui: &mut Ui) {
        let Some(mut text) = self.go.take() else { return };
        let (mut open, mut done) = (true, false);
        ui.modal("go to cell", &mut open, 300.0, |ui| {
            ui.subheading(tr("Go to cell"));
            let r = ui.add(TextField::new("B3, A1:C9", &mut text).name(tr("Cell")).max_length(60));
            if r.id != ui.ctx.focus().unwrap_or(r.id.with("none")) && text.is_empty() {
                ui.ctx.set_focus(Some(r.id));
            }
            let entered = r.submitted(ui);
            ui.row_right(|ui| {
                done = ui.button(tr("Cancel")).clicked;
                if ui.prominent_button(tr("Go")).clicked || entered {
                    match Area::parse(text.trim()) {
                        Some(a) => {
                            self.doc.go(a.from);
                            self.doc.select(a);
                            self.grid.show_cell();
                            done = true;
                        }
                        None => ui.toast_with(icons::WARNING, tr("There is no such cell.")),
                    }
                }
            });
        });
        if open && !done {
            self.go = Some(text);
        } else {
            self.grid.take_focus();
        }
    }

    fn rename_dialog(&mut self, ui: &mut Ui) {
        let Some((i, mut name)) = self.rename.take() else { return };
        let (mut open, mut done) = (true, false);
        ui.modal("rename sheet", &mut open, 320.0, |ui| {
            ui.subheading(tr("Name of the sheet"));
            let fault = self.doc.book.name_fault(i, &name).map(tr);
            let mut field = TextField::new(tr("Name"), &mut name).max_length(book::NAME);
            if let Some(f) = fault {
                field = field.error(f);
            }
            let r = ui.add(field);
            if ui.ctx.focus().is_none() {
                ui.ctx.set_focus(Some(r.id));
            }
            let entered = r.submitted(ui);
            ui.row_right(|ui| {
                done = ui.button(tr("Cancel")).clicked;
                if (ui.enabled(fault.is_none(), |ui| ui.prominent_button(tr("Rename")).clicked) || entered) && fault.is_none() {
                    let new = name.trim().to_owned();
                    self.change(ui, |d| {
                        d.book.sheet(i).name = new;
                        Ok(())
                    });
                    done = true;
                }
            });
        });
        if open && !done {
            self.rename = Some((i, name));
        } else {
            self.grid.take_focus();
        }
    }

    fn sort_dialog(&mut self, ui: &mut Ui) {
        let Some(mut f) = self.sort.take() else { return };
        let (mut open, mut done, now) = (true, false, self.doc.now);
        let sheet = self.doc.sheet();
        let names: Vec<String> = (f.area.from.col..=f.area.to.col)
            .take(64)
            .map(|c| {
                let v = self.doc.calc.value(sheet, place::at(f.area.from.row, c)).plain();
                if f.header && !v.is_empty() {
                    format!("{} ({})", v.chars().take(24).collect::<String>(), column_name(c))
                } else {
                    format!("{} {}", tr("Column"), column_name(c))
                }
            })
            .collect();
        ui.modal("sort", &mut open, 380.0, |ui| {
            ui.subheading(format!("{} {}", tr("Sort"), f.area.common(&self.doc.sheet().used()).unwrap_or(f.area).name()));
            ui.setting(tr("By"), |ui| _ = ui.combo_sized(tr("By"), &mut f.column, &names, 200.0));
            ui.setting(tr("Order"), |ui| _ = ui.segmented(&mut f.order, &[tr("Up"), tr("Down")]));
            ui.toggle(tr("The first row has names"), &mut f.header);
            ui.row_right(|ui| {
                done = ui.button(tr("Cancel")).clicked;
                if ui.prominent_button(tr("Sort")).clicked {
                    let col = f.area.from.col + f.column as u32;
                    self.change(ui, |d| {
                        edit::sort(&mut d.book, &d.calc, now, f.area, col, f.order == 1, f.header);
                        Ok(())
                    });
                    done = true;
                }
            });
        });
        if open && !done {
            self.sort = Some(f);
        } else {
            (self.turn, _) = (self.turn + 1, self.grid.take_focus());
        }
    }

    fn chart_dialog(&mut self, ui: &mut Ui) {
        let Some(mut f) = self.chart.take() else { return };
        let (mut open, mut done, now) = (true, false, self.doc.now);
        ui.modal("chart", &mut open, 380.0, |ui| {
            ui.subheading(tr(if f.old.is_some() { "Change chart" } else { "New chart" }));
            ui.segmented(&mut f.kind, &[tr("Bars"), tr("Line"), tr("Pie")]);
            ui.add(TextField::new(tr("Title"), &mut f.title).max_length(100));
            let mut field = TextField::new("A1:C9", &mut f.area).name(tr("Cells")).prefix(tr("Cells")).max_length(40);
            if f.wrong {
                field = field.error(tr("There are no such cells."));
            }
            let entered = ui.add(field).submitted(ui);
            ui.caption(tr("The first row and the first column can have names."));
            ui.row_right(|ui| {
                done = ui.button(tr("Cancel")).clicked;
                if ui.prominent_button(tr("Done")).clicked || entered {
                    let Some(area) = Area::parse(f.area.trim()) else {
                        f.wrong = true;
                        return;
                    };
                    let kind = [ChartKind::Bar, ChartKind::Line, ChartKind::Pie][f.kind.min(2)];
                    let title = f.title.trim().to_owned();
                    // Beside its cells, or where one looks when there is no room.
                    let s = self.doc.sheet();
                    let shown = area.common(&s.used()).unwrap_or(area);
                    let sight = self.doc.sight();
                    let z = f64::from(self.grid.zoom);
                    let beside = s.left((shown.to.col + 1).min(COLUMNS - 1)) + 24.0;
                    let seen = f64::from(ui.ctx.screen().width()) / z;
                    let x = if beside + 200.0 < sight.x / z + seen { beside } else { sight.x / z + 40.0 };
                    let rect = [x as f32, (s.top(shown.from.row).max(sight.y / z) + 12.0) as f32, 440.0, 290.0];
                    let old = f.old;
                    let i = self.change(ui, |d| {
                        let s = d.book.sheet(now);
                        match old.and_then(|i| s.charts.get_mut(i)) {
                            Some(c) => (c.kind, c.area, c.title) = (kind, area, title),
                            None => s.charts.push(Drawn { kind, area, title, rect }),
                        }
                        Ok(old.unwrap_or(s.charts.len() - 1))
                    });
                    self.grid.chart = i;
                    done = true;
                }
            });
        });
        if open && !done {
            self.chart = Some(f);
        } else {
            self.grid.take_focus();
        }
    }

    fn function_dialog(&mut self, ui: &mut Ui) {
        let Some(mut text) = self.functions.take() else { return };
        let (mut open, mut chosen) = (true, None);
        ui.modal("functions", &mut open, 460.0, |ui| {
            ui.subheading(tr("Functions"));
            let r = ui.add(TextField::new(tr("Find"), &mut text).search().max_length(40));
            if ui.ctx.focus().is_none() {
                ui.ctx.set_focus(Some(r.id));
            }
            let entered = r.submitted(ui);
            let wanted = text.trim().to_lowercase();
            let all = functions::ALL
                .iter()
                .filter(|f| f.name.to_lowercase().contains(&wanted) || f.about.to_lowercase().contains(&wanted) || tr(f.about).contains(&wanted));
            let tall = (ui.ctx.screen().height() - 260.0).clamp(120.0, 340.0);
            Scroll::vertical().id("functions").height(tall).show(ui, |ui| {
                ui.spacing = 0.0;
                for (i, f) in all.enumerate() {
                    let r = notepad::parts::Row { title: &f.call(), detail: tr(f.about), ..Default::default() }.show(ui, f.name);
                    if r.clicked || entered && i == 0 {
                        chosen = Some(f.name);
                    }
                }
            });
        });
        if let Some(name) = chosen {
            let now = ui.ctx.time();
            if self.grid.edit.is_none() {
                self.grid.begin(&self.doc, None, now);
            }
            if let Some(e) = &mut self.grid.edit {
                if e.line.text.is_empty() {
                    e.line.insert("=");
                }
                if e.line.text.starts_with('=') {
                    e.line.insert(&format!("{name}("));
                } else {
                    e.line = line::Line::new(format!("={name}("));
                }
                e.since = now;
            }
            self.grid.take_focus();
        } else if open {
            self.functions = Some(text);
        } else {
            self.grid.take_focus();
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
        };
        let Some(answer) = answer else {
            if open {
                self.asks = Some(asks);
            } else {
                self.then = None;
                self.grid.take_focus();
            }
            return;
        };
        match (asks, answer) {
            (Ask::Close(next), 1) => {
                self.grid.edit = None;
                self.doc.mark_saved();
                self.follow(ui.ctx, next);
            }
            (Ask::Close(next), 2) => {
                if self.grid.finish(ui, &mut self.doc, false) {
                    self.then = Some(next);
                    self.save(ui.ctx, false);
                }
            }
            (Ask::Replace, 1) => self.save(ui.ctx, true),
            (Ask::Loses(_), 1) => self.save_as(ui.ctx),
            (Ask::Loses(_), 2) => {
                self.knows = true;
                self.save(ui.ctx, true);
            }
            _ => self.then = None,
        }
        self.grid.take_focus();
        ui.ctx.request_repaint();
    }

    fn shortcut(ctx: &mut Context) -> Option<Act> {
        let m = ctx.input.modifiers;
        if !ctx.has_keyboard() || !m.command || m.alt {
            return None;
        }
        let shift = m.shift;
        let all = [
            ('n', Act::New),
            ('o', Act::Open),
            ('s', if shift { Act::SaveAs } else { Act::Save }),
            ('f', Act::Find),
            ('g', Act::GoTo),
            ('1', Act::Looks),
            ('=', Act::Zoom(1)),
            ('+', Act::Zoom(1)),
            ('-', Act::Zoom(-1)),
            ('0', Act::Zoom(0)),
        ];
        all.into_iter().find(|(k, _)| ctx.input.take_shortcut(*k)).map(|a| a.1)
    }

    /// Shortcuts for cells, which a field for text has for itself.
    fn cell_shortcut(&self, ctx: &mut Context) -> Option<Act> {
        let m = ctx.input.modifiers;
        if ctx.focus() != self.grid.id || !ctx.has_keyboard() || !m.command || m.alt || self.grid.edit.is_some() {
            return None;
        }
        let shift = m.shift;
        let all = [
            ('z', if shift { Act::Redo } else { Act::Undo }),
            ('y', Act::Redo),
            ('x', Act::Cut),
            ('c', Act::Copy),
            ('a', Act::SelectAll),
            ('b', Act::Bold),
            ('i', Act::Italic),
            ('u', Act::Underline),
            ('d', Act::FillDown(true)),
            ('r', Act::FillDown(false)),
            (';', Act::Today),
        ];
        if shift && ctx.input.take_shortcut('v') {
            return Some(Act::PasteValues);
        }
        all.into_iter().find(|(k, _)| ctx.input.take_shortcut(*k)).map(|a| a.1)
    }
}

impl Program for Sheets {
    fn header(&mut self, ui: &mut Ui) {
        let narrow = kit::is_narrow(ui);
        let height = ui.ctx.theme.control_height;
        let sight = self.doc.sight();
        let name = match self.grid.edit.as_ref() {
            Some(e) => e.at.name(),
            None if sight.area.is_one() || sight.area.has(sight.at) && ui.ctx.input.down => sight.at.name(),
            None => sight.area.name(),
        };
        if ui.add(Button::new(name.as_str()).id("place").width(if name.len() > 8 { 118.0 } else { 74.0 })).tooltip(ui, tr("Go to cell (Ctrl+G)")).clicked {
            self.later = Some(Act::GoTo);
        }
        let buttons = if narrow { 1.0 } else { 3.0 };
        let room = ui.available_width() - buttons * (height + 8.0) - 8.0;
        if room > 70.0 {
            self.field(ui, room);
        }
        ui.row_right(|ui| {
            if !narrow {
                if ui.add(Button::icon_only(icons::PALETTE).selected(self.looks)).tooltip(ui, tr("Look of cells (Ctrl+1)")).clicked {
                    self.later = Some(Act::Looks);
                }
                if ui.add(Button::icon_only(icons::BAR_CHART)).tooltip(ui, tr("New chart")).clicked {
                    self.later = Some(Act::Chart);
                }
            }
            self.menu(ui);
        });
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        if self.doc.is_modified() || self.grid.edit.as_ref().is_some_and(|e| !e.line.text.is_empty()) {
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
        let (shift, ctrl) = (e.mods & mods::SHIFT != 0, e.mods & mods::CTRL != 0);
        let here = ctx.focus() == self.grid.id && self.grid.id.is_some();
        match e.code {
            key::TAB if here && !ctrl && e.mods & mods::ALT == 0 => self.tab = Some(shift),
            c if c == key::f(2) && here => self.f2 = true,
            c if c == key::f(4) && here => self.grid.fix_reference(&self.doc),
            c if c == key::f(3) => self.later = Some(if shift { Act::Functions } else { Act::Next(false) }),
            c if c == key::f(11) && shift => self.later = Some(Act::AddSheet),
            _ => return false,
        }
        ctx.request_repaint();
        true
    }

    fn ui(&mut self, ui: &mut Ui) {
        while let Ok((path, r)) = self.news.1.try_recv() {
            self.opened(&path, r);
        }
        self.chosen(ui.ctx);
        let dot = if self.doc.is_modified() { "• " } else { "" };
        ui.ctx.command(Command::SetTitle(if kit::is_narrow(ui) {
            format!("{dot}{}", self.name())
        } else {
            format!("{dot}{} — {}", self.name(), tr("Sheets"))
        }));
        if self.reading.is_some() {
            let place = Rect::from_center_size(ui.area().center(), vec2(40.0, 40.0));
            ui.at(ui.id().with("reading"), place, |ui| _ = ui.spinner());
            return self.questions(ui);
        }
        // A click beside everything takes the focus from the cells; typing still goes there.
        if ui.ctx.focus().is_none() {
            self.grid.take_focus();
        }
        let screen = ui.ctx.screen();
        if self.asks.is_none()
            && let Some(drag::Files(paths)) = drag::take(ui.ctx, screen, drag::Effect::Take)
            && let Some(p) = paths.first()
        {
            self.leave_for(ui.ctx, Next::Open(p.clone()));
        }
        let act = Self::shortcut(ui.ctx).or_else(|| self.cell_shortcut(ui.ctx)).or(self.later.take());
        if let Some(a) = act {
            self.act(ui, a);
        }
        if let Some(back) = self.tab.take() {
            self.grid.tab(ui, &mut self.doc, back);
            self.turn += 1;
        }
        if std::mem::take(&mut self.f2) {
            match &mut self.grid.edit {
                Some(e) => e.quick = !e.quick,
                None => self.grid.begin(&self.doc, None, ui.ctx.time()),
            }
        }
        let all = ui.area();
        ui.advance_to(all.max, all.max);
        let cells = Rect::from_min_max(all.min, vec2(all.max.x, all.max.y - STRIP));
        let undo = self.doc.can_undo();
        let version = self.doc.version();
        let (r, act) = ui.at(ui.id().with("grid"), cells, |ui| ui.clipped(cells, |ui| self.grid.show(ui, &mut self.doc, cells))).inner;
        if ui.ctx.focus() == self.grid.id {
            self.paste(ui);
        }
        if self.doc.version() != version || self.doc.can_undo() != undo {
            self.turn += 1;
        }
        // The title bar is drawn first, so it shows a change only the next time.
        let told = (self.doc.now, self.doc.sight(), self.doc.version(), self.grid.edit.as_ref().map(|e| e.line.clone()));
        if self.told.as_ref() != Some(&told) {
            self.told = Some(told);
            ui.ctx.request_repaint();
        }
        if let Some(a) = act {
            self.later = Some(a);
            ui.ctx.request_repaint();
        }
        if self.grid.chart.is_none() {
            self.cell_menu(ui, &r);
        }
        ui.at(ui.id().with("shelf"), cells, |ui| self.shelf(ui));
        self.strip(ui, Rect::from_min_max(vec2(all.min.x, all.max.y - STRIP), all.max));
        ui.at(ui.id().with("finder"), cells, |ui| self.finder(ui));
        self.dialogs(ui);
        if self.asks.is_none() && !self.naming && self.then.is_none() && self.stamp.is_none() && self.path.is_some() {
            self.stamp = self.path.as_deref().and_then(Stamp::of);
        }
    }
}

impl Sheets {
    /// The field in the title bar with what is in the active cell.
    fn field(&mut self, ui: &mut Ui, width: f32) {
        let height = ui.ctx.theme.control_height;
        let id = ui.name("formula");
        let r = ui.allocate_response(id, vec2(width, height), Sense::Drag);
        let place = r.rect;
        let s = ui.surface;
        let editing = self.grid.edit.as_ref().is_some_and(|e| e.above);
        ui.painter().fill(place, Corners::Capsule, if editing { s.strong_fill() } else { s.fill() });
        if r.hovered {
            ui.ctx.set_cursor(Cursor::Text);
        }
        let inner = place.inset(Insets { left: 14.0, top: 2.0, right: 12.0, bottom: 2.0 });
        let now = ui.ctx.time();
        if r.pressed && self.grid.edit.is_none() {
            self.grid.begin(&self.doc, None, now);
        }
        let (spans, _) = self.grid.marks(&self.doc);
        let style = ui.ctx.theme.body();
        if let Some(e) = &mut self.grid.edit {
            let look = Look { style, ink: s.text(), spans: &spans, since: e.above.then_some(e.since) };
            if r.held
                && let Some(p) = r.pointer
            {
                let to = look.at(ui, inner, &e.line, if e.above { e.scroll } else { 0.0 }, p.x);
                e.line.go(to, !r.pressed || ui.ctx.input.modifiers.shift);
                (e.quick, e.above, e.since) = (false, true, now);
                self.grid.take_focus();
            }
            let Some(e) = &mut self.grid.edit else { return };
            let mut scroll = if e.above { e.scroll } else { 0.0 };
            look.draw(ui, inner, &e.line, &mut scroll);
            if e.above {
                e.scroll = scroll;
            }
            return;
        }
        let (sheet, at) = (self.doc.sheet(), self.doc.sight().at);
        let text: String =
            self.doc.book.text(sheet.input(at), &sheet.style(at), Speaks::now()).chars().take(600).map(|c| if c.is_control() { ' ' } else { c }).collect();
        let fault = if let Value::Fault(f) = self.doc.calc.value(sheet, at) { Some(f) } else { None };
        let l = ui.layout_text(&text, &style, None);
        let ink = ui.surface.text();
        ui.painter().clipped(inner).text(vec2(inner.min.x, inner.center().y - 0.5 * l.size.y), &l, ink);
        if let Some(f) = fault {
            r.tooltip(ui, tr(f.meaning()));
        }
    }
}

fn command(args: &[String]) -> i32 {
    let a = |i: usize| args.get(i).map_or("", String::as_str);
    let open = |path: &str| {
        file::read(path).map(|d| d.0).map_err(|e| {
            println!("sheets: {path}: {e}");
            log(&format!("refused {path}"));
        })
    };
    match a(0) {
        "--value" if args.len() >= 3 => {
            let Ok(doc) = open(a(1)) else { return 1 };
            for cell in &args[2..] {
                let Some(v) = file::value(&doc, cell) else {
                    println!("sheets: there is no cell {cell:?}");
                    log("refused a cell");
                    return 1;
                };
                println!("{v}");
                log(&format!("{cell} is {v}"));
            }
            0
        }
        "--convert" if args.len() == 3 => {
            let Ok(doc) = open(a(1)) else { return 1 };
            match file::bytes(&doc.book, &doc.calc, 0, a(2)).and_then(|b| files::replace(a(2), b).map_err(|e| e.to_string())) {
                Ok(()) => {
                    log(&format!("wrote {}", a(2)));
                    0
                }
                Err(e) => {
                    println!("sheets: {}: {e}", a(2));
                    log(&format!("cannot write {}", a(2)));
                    1
                }
            }
        }
        _ => {
            println!("usage: sheets [FILE | --value FILE CELL... | --convert FILE NEW]");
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
    App::new("Sheets").size(1000.0, 660.0).run_program(Sheets::new(args.first()));
}
