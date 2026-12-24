//! Database Browser: looks into files of SQLite, changes them, and asks them in SQL.
//!
//! From a terminal: `dbbrowser --tables FILE`, `dbbrowser --sql FILE SQL`,
//! `dbbrowser --export FILE TABLE OUT.csv`, `dbbrowser --import FILE TABLE IN.csv`.

mod csv;
mod db;
mod shims;
mod sqlite;
mod vfs;
mod work;

use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;

use alovira::prelude::*;
use alovira::{FileDialog, icons, kit};
use codeview::{Buffer, Language, View};
use notepad::parts::{Row, more, tool};

use db::{Answer, Cell, Db, Field, Imported, Key, Kind, Order, PAGE, Page, Shape, Source, Table, is_text, written};
use sqlite::{Fault, Value};
use work::Work;

const ENDINGS: [&str; 5] = ["db", "sqlite", "sqlite3", "db3", "gpkg"];
/// Changes that can be taken back.
const BEFORE: usize = 100;

fn log(s: &str) {
    rt::log(&format!("dbbrowser: {s}"));
}

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

struct Info {
    path: String,
    tables: Vec<Table>,
    read_only: bool,
}

/// What the thread of the database says.
enum Told {
    Opened(Result<Info, (String, Fault)>),
    Tables(Result<Vec<Table>, Fault>),
    Page(String, Result<(Page, Shape), Fault>),
    /// A change was made, or not. `true` if it was one that is taken back.
    Changed(Result<Option<Change>, Fault>, bool),
    Whole(Result<String, Fault>),
    Answered(Result<Answer, Fault>, bool),
    Exported(Result<usize, Fault>, String),
    Imported(Result<Imported, Fault>, String),
}

/// A cell that got another value.
#[derive(Clone, Debug)]
struct Change {
    table: String,
    key: Key,
    column: String,
    old: Value,
    new: Value,
}

enum Ask {
    Import { path: String, table: String },
    Delete(Key),
    Whole(String),
    Add(Vec<(Field, String)>),
}

struct Browser {
    work: Work<Told>,
    info: Option<Info>,
    /// Why a file was not opened.
    trouble: Option<(String, String)>,
    error: Option<String>,
    chosen: Option<String>,
    tab: usize,
    page: Page,
    shape: Shape,
    order: Option<Order>,
    at: Option<GridCell>,
    widths: Vec<Option<f32>>,
    sql: Buffer,
    view: View,
    sql_height: f32,
    answer: Option<Result<Answer, Fault>>,
    answer_at: Option<GridCell>,
    answer_widths: Vec<Option<f32>>,
    in_transaction: bool,
    changes: Vec<Change>,
    ask: Option<Ask>,
    ended: bool,
}

/// Words for what SQLite says.
fn say(f: &Fault, path: &str) -> String {
    if f.is_busy() {
        return format!("{} {}", tr("Another program is using the database. If there is none, delete the folder"), vfs::lock_of(name_of(path)));
    }
    if f.is_stopped() { tr("Stopped").into() } else { f.text.clone() }
}

fn say_kind(t: &Table) -> &'static str {
    tr(match t.kind {
        Kind::Table => "Table",
        Kind::View => "View",
        Kind::Virtual => "Virtual table",
    })
}

impl Browser {
    fn new(path: Option<String>) -> Self {
        let mut view = View::small();
        view.set_language(Language::Sql);
        let mut b = Self {
            work: Work::new(),
            info: None,
            trouble: None,
            error: None,
            chosen: None,
            tab: 0,
            page: Page::default(),
            shape: Shape::default(),
            order: None,
            at: None,
            widths: Vec::new(),
            sql: Buffer::new(""),
            view,
            sql_height: 170.0,
            answer: None,
            answer_at: None,
            answer_widths: Vec::new(),
            in_transaction: false,
            changes: Vec::new(),
            ask: None,
            ended: false,
        };
        if let Some(p) = path {
            b.open(p, false);
        }
        b
    }

    fn open(&mut self, path: String, create: bool) {
        self.work.ask(move |db, stop| {
            let opened = Db::open(&path, create, stop.clone()).and_then(|new| {
                let info = Info { path: path.clone(), tables: new.tables()?, read_only: new.is_read_only() };
                *db = Some(new);
                Ok(info)
            });
            Told::Opened(opened.map_err(|e| (path, e)))
        });
    }

    /// Asks the open database.
    fn with(&mut self, job: impl FnOnce(&Db) -> Told + Send + 'static) {
        if self.info.is_some() {
            self.work.ask(move |db, _| match db {
                Some(db) => job(db),
                None => Told::Tables(Err(Fault::new("no database is open"))),
            });
        }
    }

    fn load(&mut self, first: usize) {
        let Some(table) = self.chosen.clone() else { return };
        let order = self.order;
        self.with(move |db| {
            let got = db.page(&table, first, order).and_then(|p| Ok((p, db.shape(&table)?)));
            Told::Page(table, got)
        });
    }

    fn choose(&mut self, table: Option<String>) {
        if self.chosen != table {
            (self.order, self.at, self.page, self.shape) = (None, None, Page::default(), Shape::default());
            self.widths.clear();
        }
        self.chosen = table;
        self.load(0);
    }

    fn reload(&mut self) {
        self.with(|db| Told::Tables(db.tables()));
        self.load(self.page.first);
    }

    fn can_change(&self) -> bool {
        self.info.as_ref().is_some_and(|i| !i.read_only) && !self.page.keys.is_empty()
    }

    fn can_add(&self) -> bool {
        let table = self.info.as_ref().filter(|i| !i.read_only).and_then(|i| i.tables.iter().find(|t| Some(&t.name) == self.chosen.as_ref()));
        table.is_some_and(|t| t.kind != Kind::View)
    }

    fn set(&mut self, c: Change, back: bool) {
        self.with(move |db| {
            let done = db.set(&c.table, &c.key, &c.column, &c.old, &c.new).and_then(|()| Ok(Change { new: db.cell(&c.table, &c.key, &c.column)?, ..c }));
            Told::Changed(done.map(Some), back)
        });
    }

    fn undo(&mut self) {
        if let Some(c) = self.changes.pop() {
            self.set(Change { old: c.new, new: c.old, ..c }, true);
        }
    }

    fn write_cell(&mut self, at: GridCell, new: Option<String>) {
        let (Some(table), Some(field)) = (self.chosen.clone(), self.shape.fields.get(at.column)) else { return };
        let (Some(cell), Some(key)) = (self.page.rows.get(at.row).and_then(|r| r.get(at.column)), self.page.keys.get(at.row)) else { return };
        let new = match new {
            // Nothing is a text only where texts are kept.
            Some(t) if t.is_empty() && !is_text(&field.kind) && !matches!(cell.value, Value::Text(_)) => Value::Null,
            Some(t) if t.is_empty() && cell.value == Value::Null => Value::Null,
            Some(t) if t == cell.text() => return,
            Some(t) => written(&t, &cell.value, &field.kind),
            None => Value::Null,
        };
        if new != cell.value {
            self.set(Change { table, key: key.clone(), column: field.name.clone(), old: cell.value.clone(), new }, false);
        }
    }

    fn run_sql(&mut self) {
        let sql = if self.sql.has_selection() { self.sql.selected() } else { self.sql.text("\n") };
        if sql.trim().is_empty() || self.work.busy().is_some() {
            return;
        }
        self.view.marked.clear();
        self.with(move |db| {
            let answer = db.sql(&sql);
            Told::Answered(answer, db.is_open_ended())
        });
    }

    fn finish(&mut self, sql: &'static str) {
        self.with(move |db| Told::Answered(db.sql(sql), db.is_open_ended()));
    }

    fn take(&mut self, ui: &mut Ui, told: Told) {
        let path = self.info.as_ref().map_or(String::new(), |i| i.path.clone());
        match told {
            Told::Opened(Ok(info)) => {
                log(&format!("opened {} with {} tables", name_of(&info.path), info.tables.len()));
                let first = info.tables.first().map(|t| t.name.clone());
                (self.trouble, self.error, self.answer, self.in_transaction) = (None, None, None, false);
                self.changes.clear();
                self.chosen = None;
                self.tab = if first.is_none() { 2 } else { self.tab };
                self.info = Some(info);
                self.choose(first);
            }
            Told::Opened(Err((path, e))) => {
                log(&format!("cannot open {}: {}", name_of(&path), e.text));
                let text = format!("{path}\n{}", say(&e, &path));
                self.trouble = Some((tr("This file cannot be opened as a database").into(), text));
            }
            Told::Tables(Ok(tables)) => {
                let gone = self.chosen.as_ref().is_some_and(|c| !tables.iter().any(|t| t.name == *c));
                let first = tables.first().map(|t| t.name.clone());
                if let Some(i) = &mut self.info {
                    i.tables = tables;
                }
                if gone || self.chosen.is_none() {
                    self.choose(first);
                }
            }
            Told::Page(table, got) if self.chosen.as_ref() == Some(&table) => match got {
                Ok((page, shape)) => {
                    self.at = self.at.filter(|a| a.row < page.rows.len() && a.column < page.names.len());
                    (self.page, self.shape, self.error) = (page, shape, None);
                }
                Err(e) => self.error = Some(say(&e, &path)),
            },
            Told::Page(..) => {}
            Told::Changed(Ok(change), back) => {
                self.error = None;
                if back {
                    ui.toast(tr("Taken back"));
                } else if let Some(c) = change {
                    if self.shape.fields.iter().any(|f| f.key > 0 && f.name == c.column) {
                        // The row has another key now.
                        self.changes.clear();
                    } else {
                        self.changes.truncate(BEFORE - 1);
                        self.changes.push(c);
                    }
                }
                self.load(self.page.first);
            }
            Told::Changed(Err(e), _) | Told::Tables(Err(e)) => self.error = Some(say(&e, &path)),
            Told::Whole(Ok(text)) => self.ask = Some(Ask::Whole(text)),
            Told::Whole(Err(e)) => self.error = Some(say(&e, &path)),
            Told::Answered(answer, open) => {
                self.in_transaction = open;
                match &answer {
                    Ok(a) => log(&format!("ran {} statements, {} rows, {} changed", a.statements, a.rows.len(), a.changed)),
                    Err(e) => {
                        log(&format!("the SQL is wrong: {}", e.text));
                        // Counted in what was sent, which may be only a part of the text.
                        if let Some(at) = e.at.filter(|_| !self.sql.has_selection()) {
                            let line = self.sql.text("\n").as_bytes()[..].iter().take(at).filter(|b| **b == b'\n').count();
                            self.view.marked = vec![line];
                        }
                    }
                }
                (self.answer_at, self.answer) = (None, Some(answer));
                self.answer_widths.clear();
                self.changes.clear();
                self.reload();
            }
            Told::Exported(Ok(rows), to) => {
                log(&format!("wrote {rows} rows"));
                ui.toast(format!("{} {} ({rows})", tr("Written to"), name_of(&to)));
            }
            Told::Imported(Ok(i), table) => {
                log(&format!("read {} rows", i.rows));
                ui.toast(format!("{} {}", tr("Rows added:"), i.rows));
                self.with(|db| Told::Tables(db.tables()));
                self.choose(Some(table));
                self.tab = 0;
            }
            Told::Exported(Err(e), _) | Told::Imported(Err(e), _) => self.error = Some(say(&e, &path)),
        }
    }

    fn files(&mut self, ui: &mut Ui) {
        let one = |ui: &mut Ui, name: &str| ui.ctx.chosen_files(name).and_then(|f| f.into_iter().next()).map(|p| p.to_string_lossy().into_owned());
        let dropped = ui.ctx.input.files.first().map(|p| p.to_string_lossy().into_owned());
        if let Some(p) = one(ui, "open").or(dropped) {
            self.open(p, false);
        }
        if let Some(p) = one(ui, "new") {
            if std::fs::exists(&p).unwrap_or(true) {
                self.trouble = Some((tr("The new database needs a name of its own").into(), p));
            } else {
                self.open(p, true);
            }
        }
        if let (Some(p), Some(t)) = (one(ui, "export"), self.chosen.clone()) {
            self.with(move |db| Told::Exported(db.export(&Source::Table(t), &p), p));
        }
        if let Some(p) = one(ui, "export answer") {
            let sql = if self.sql.has_selection() { self.sql.selected() } else { self.sql.text("\n") };
            self.with(move |db| Told::Exported(db.export(&Source::Sql(sql), &p), p));
        }
        if let Some(path) = one(ui, "import") {
            let table = name_of(&path).rsplit_once('.').map_or(name_of(&path), |(n, _)| n).to_owned();
            self.ask = Some(Ask::Import { path, table });
        }
    }

    fn choose_file(ctx: &mut Context) {
        ctx.choose_files(FileDialog::open("open").title(tr("Open a database")).kind(tr("Databases"), &ENDINGS).starts_in("/home"));
    }

    fn new_file(ctx: &mut Context) {
        ctx.choose_files(FileDialog::save("new").title(tr("New database")).kind(tr("Databases"), &["db"]).starts_in("/home").file_name("new.db"));
    }

    fn save_csv(ctx: &mut Context, kind: &'static str, name: &str) {
        ctx.choose_files(FileDialog::save(kind).title(tr("Save as CSV")).kind("CSV", &["csv"]).starts_in("/home").file_name(format!("{name}.csv")));
    }

    fn table_rows(&mut self, ui: &mut Ui) {
        let Some(info) = &self.info else { return };
        let mut now = None;
        ui.spacing = 2.0;
        ui.padded(6.0, |ui| ui.caption(name_of(&info.path.replace('\\', "/")).to_owned()));
        for t in &info.tables {
            let icon = match t.kind {
                Kind::Table => icons::TABLE,
                Kind::View => icons::EYE,
                Kind::Virtual => icons::SEARCH,
            };
            let r = Row { icon: Some(icon), title: &t.name, selected: self.chosen.as_ref() == Some(&t.name), ..Row::default() }.show(ui, &t.name);
            if r.clicked {
                now = Some(t.name.clone());
            }
            r.tooltip(ui, &format!("{}  ·  {} {}", say_kind(t), t.columns, tr("columns")));
        }
        if info.tables.is_empty() {
            ui.padded(6.0, |ui| ui.secondary(tr("Nothing in it yet")));
        }
        if now.is_some() {
            if self.tab == 2 {
                self.tab = 0;
            }
            self.choose(now);
        }
    }

    /// The rows of the table.
    fn rows(&mut self, ui: &mut Ui) {
        let can_change = self.can_change();
        let columns: Vec<Column> = self
            .shape
            .fields
            .iter()
            .map(|f| {
                let c = Column::new(f.name.as_str()).width(width_of(f)).sortable();
                let c = if can_change && !f.generated { c.editable() } else { c };
                if is_number(&f.kind) { c.at_end() } else { c }
            })
            .collect();
        if columns.is_empty() {
            if self.work.busy().is_none() {
                kit::empty(ui, icons::TABLE, tr("No table"), tr("Make one in SQL, or read a CSV file into a new one."), None);
            }
            return;
        }
        let all = ui.available();
        let bar = 44.0;
        let sort = self.order.map(|o| Sort { column: o.column, descending: o.descending });
        let rows = &self.page.rows;
        let grid = DataGrid::new("rows", &columns).sort(sort).selected(&mut self.at).widths(&mut self.widths).by_cell().row_height(30.0);
        let grid = grid.height(all.height() - bar).empty(tr("No rows")).draw(|ui, c| draw_null(ui, rows, c)).keys(|r| r + self.page.first);
        match grid.show(ui, rows.len(), |c| cell_text(rows, c)) {
            Some(GridEvent::Sorted(s)) => {
                self.order = Some(Order { column: s.column, descending: s.descending });
                self.load(0);
            }
            Some(GridEvent::Edited(c, text)) => {
                if self.page.rows.get(c.row).and_then(|r| r.get(c.column)).is_some_and(Cell::can_be_edited) {
                    self.write_cell(c, Some(text));
                } else {
                    ui.toast(tr("This value is too long, or no text. Change it in SQL."));
                }
            }
            _ => {}
        }
        self.pager(ui, rect(all.min.x, all.max.y - bar, all.width(), bar));
        let above = rect(all.min.x, all.min.y, all.width(), all.height() - bar + 8.0);
        ui.at(ui.id().with("above"), above, |ui| self.shelf(ui));
    }

    fn pager(&mut self, ui: &mut Ui, r: Rect) {
        let (first, count, total) = (self.page.first, self.page.rows.len(), self.page.total);
        let mut to = None;
        ui.at(ui.id().with("pager"), r.inset(Insets { left: 12.0, top: 6.0, right: 12.0, bottom: 6.0 }), |ui| {
            ui.row(|ui| {
                ui.secondary(if total == 0 {
                    tr("No rows").to_owned()
                } else {
                    format!("{}–{} {} {}", grouped(first + 1), grouped(first + count), tr("of"), grouped(total))
                });
                if total > PAGE {
                    ui.row_right(|ui| {
                        ui.spacing = 4.0;
                        let last = (total - 1) / PAGE * PAGE;
                        let all = [
                            (icons::CHEVRONS_LEFT, "First page", 0, first > 0),
                            (icons::CHEVRON_LEFT, "Page before", first.saturating_sub(PAGE), first > 0),
                            (icons::CHEVRON_RIGHT, "Next page", first + PAGE, first < last),
                            (icons::CHEVRONS_RIGHT, "Last page", last, first < last),
                        ];
                        for (icon, name, page, on) in all {
                            if ui.enabled(on, |ui| ui.add(Button::icon_only(icon).plain().small().id(name)).tooltip(ui, tr(name)).clicked) {
                                to = Some(page);
                            }
                        }
                    });
                }
            });
        });
        if let Some(to) = to {
            self.at = None;
            self.load(to);
        }
    }

    /// What can be done with the cell that is chosen.
    fn shelf(&mut self, ui: &mut Ui) {
        let at = self.at.filter(|a| self.page.rows.get(a.row).is_some_and(|r| a.column < r.len()));
        let (mut null, mut whole, mut delete) = (false, false, false);
        let can_change = self.can_change();
        kit::shelf(ui, at.is_some(), |ui| {
            whole = ui.add(Button::new(tr("Show whole")).icon(icons::MAXIMIZE).plain()).clicked;
            if can_change {
                let field = at.and_then(|a| self.shape.fields.get(a.column));
                let on = field.is_some_and(|f| !f.not_null && !f.generated);
                null = ui.enabled(on, |ui| ui.add(Button::new(tr("Set to NULL")).plain()).clicked);
                delete = ui.add(Button::new(tr("Delete row")).icon(icons::TRASH).plain()).clicked;
            }
        });
        let Some(at) = at else { return };
        if null {
            self.write_cell(at, None);
        }
        if delete && let Some(key) = self.page.keys.get(at.row) {
            self.ask = Some(Ask::Delete(key.clone()));
        }
        if whole {
            match (self.page.keys.get(at.row), self.chosen.clone(), self.page.names.get(at.column)) {
                (Some(key), Some(table), Some(name)) => {
                    let (key, name) = (key.clone(), name.clone());
                    self.with(move |db| Told::Whole(db.cell(&table, &key, &name).map(|v| whole_text(&v))));
                }
                _ => self.ask = Some(Ask::Whole(whole_text(&self.page.rows[at.row][at.column].value))),
            }
        }
    }

    fn structure(&mut self, ui: &mut Ui) {
        let shape = &self.shape;
        Scroll::vertical().id("structure").show(ui, |ui| {
            ui.padded(16.0, |ui| {
                ui.spacing = 12.0;
                let columns = [
                    Column::new(tr("Column")).fill(),
                    Column::new(tr("Type")).width(120.0),
                    Column::new(tr("Key")).width(60.0).at_end(),
                    Column::new(tr("Must have a value")).width(130.0),
                    Column::new(tr("If not given")).width(120.0),
                ];
                let height = 34.0 + 30.0 * shape.fields.len().max(1) as f32;
                DataGrid::new("fields", &columns).row_height(30.0).height(height).show(ui, shape.fields.len(), |c| {
                    let f = &shape.fields[c.row];
                    match c.column {
                        0 => f.name.as_str().into(),
                        1 if f.generated => format!("{} ({})", f.kind, tr("worked out")).into(),
                        1 => f.kind.as_str().into(),
                        2 if f.key > 0 => f.key.to_string().into(),
                        3 if f.not_null => tr("yes").into(),
                        4 => f.default.as_deref().unwrap_or("").into(),
                        _ => "".into(),
                    }
                });
                for f in &shape.foreign {
                    ui.row(|ui| {
                        ui.add(Badge::new(tr("Refers to")));
                        ui.label(f.as_str());
                    });
                }
                for (title, sql) in std::iter::once((String::new(), &shape.sql))
                    .chain(shape.parts.iter().filter(|p| !p.sql.is_empty()).map(|p| (format!("{} {}", p.kind, p.name), &p.sql)))
                {
                    if !title.is_empty() {
                        ui.strong(title);
                    }
                    if !sql.is_empty() {
                        code(ui, sql);
                    }
                }
            });
        });
    }

    fn sql(&mut self, ui: &mut Ui) {
        let mut height = self.sql_height;
        let mut run = false;
        Split::new("sql", &mut height).stacked().range(80.0..=600.0).show(ui, |ui, pane| match pane {
            Pane::First => {
                let r = ui.available();
                let field = r.inset(Insets { left: 12.0, top: 4.0, right: 12.0, bottom: 8.0 });
                let (fill, edge) = (ui.surface.fill().fade(0.5), ui.surface.separator());
                ui.painter().fill(field, Corners::Round(9.0), fill);
                ui.painter().stroke(field, Corners::Round(9.0), 1.0, edge);
                ui.at(ui.id().with("field"), field, |ui| {
                    ui.clipped(field, |ui| {
                        if self.view.show(ui, "SQL", &mut self.sql, &[]).changed {
                            self.view.marked.clear();
                        }
                    });
                });
                if self.sql.is_empty() {
                    let hint = ui.layout_text("SELECT …", &TextStyle::new(13.0).monospace(), None);
                    let ink = ui.surface.tertiary();
                    ui.painter().text(field.min + vec2(18.0, 8.0), &hint, ink);
                }
            }
            Pane::Second => self.result(ui),
        });
        self.sql_height = height;
        if ui.ctx.input.take_shortcut('r') {
            run = true;
        }
        if run {
            self.run_sql();
        }
    }

    fn result(&mut self, ui: &mut Ui) {
        if self.in_transaction {
            let mut end = None;
            ui.padded(8.0, |ui| {
                Banner::warning(tr("A transaction is open")).text(tr("What you changed is not in the file yet, and other programs have to wait.")).show(ui);
                ui.row(|ui| {
                    if ui.add(Button::new(tr("Commit")).prominent().small()).clicked {
                        end = Some("COMMIT");
                    }
                    if ui.add(Button::new(tr("Roll back")).small()).clicked {
                        end = Some("ROLLBACK");
                    }
                });
            });
            if let Some(sql) = end {
                self.finish(sql);
            }
        }
        match &self.answer {
            None => _ = kit::empty(ui, icons::TERMINAL, tr("Ask the database"), tr("Write SQL above and run it with Ctrl+R. Marked text runs alone."), None),
            Some(Err(e)) => {
                let place = e.at.map(|at| {
                    let text = self.sql.text("\n");
                    let before = &text.as_bytes()[..at.min(text.len())];
                    format!("{} {}", tr("In line"), before.iter().filter(|b| **b == b'\n').count() + 1)
                });
                ui.padded(12.0, |ui| Banner::error(say(e, "")).text(place.filter(|_| !self.sql.has_selection()).unwrap_or_default()).show(ui));
            }
            Some(Ok(a)) => {
                let mut said = vec![format!("{:.1} ms", a.ms)];
                if !a.names.is_empty() {
                    said.insert(0, format!("{}{} {}", grouped(a.rows.len()), if a.more { "+" } else { "" }, tr("rows")));
                }
                if a.changed > 0 {
                    said.insert(0, format!("{} {}", grouped(a.changed as usize), tr("rows changed")));
                }
                if a.more {
                    said.push(tr("only the first ones are shown").into());
                }
                ui.padded(12.0, |ui| ui.secondary(said.join("  ·  ")));
                if a.names.is_empty() {
                    return;
                }
                let columns: Vec<Column> = a
                    .names
                    .iter()
                    .enumerate()
                    .map(|(i, n)| {
                        let c = Column::new(n.as_str()).width(140.0);
                        if a.rows.first().is_some_and(|r| matches!(r[i].value, Value::Int(_) | Value::Real(_))) { c.at_end() } else { c }
                    })
                    .collect();
                let grid = DataGrid::new("answer", &columns).selected(&mut self.answer_at).widths(&mut self.answer_widths).by_cell().row_height(28.0);
                grid.empty(tr("No rows")).draw(|ui, c| draw_null(ui, &a.rows, c)).show(ui, a.rows.len(), |c| cell_text(&a.rows, c));
            }
        }
    }

    fn dialogs(&mut self, ui: &mut Ui) {
        let Some(mut ask) = self.ask.take() else { return };
        let mut open = true;
        let mut done = false;
        match &mut ask {
            Ask::Delete(key) => {
                if ui.alert(&mut open, tr("Delete this row?"), tr("It cannot be brought back."), &[tr("Cancel"), tr("Delete row")]) == Some(1) {
                    if let Some(table) = self.chosen.clone() {
                        let key = key.clone();
                        self.at = None;
                        self.with(move |db| Told::Changed(db.remove(&table, &key).map(|()| None), false));
                    }
                    done = true;
                }
            }
            Ask::Whole(text) => {
                ui.modal("whole", &mut open, 560.0, |ui| {
                    ui.heading(tr("Value"));
                    let width = ui.available_width();
                    ui.add(TextField::new("", text).rows(12).width(width).read_only().name(tr("Value")));
                    ui.row_right(|ui| {
                        if ui.add(Button::new(tr("Copy")).icon(icons::COPY)).clicked {
                            ui.ctx.copy_text(text.clone());
                        }
                        done = ui.add(Button::new(tr("Close")).prominent()).clicked;
                    });
                });
            }
            Ask::Import { path, table } => {
                let mut go = false;
                ui.modal("import", &mut open, 420.0, |ui| {
                    ui.heading(tr("Read a CSV file"));
                    ui.secondary(name_of(path).to_owned());
                    let width = ui.available_width();
                    ui.caption(tr("Into this table"));
                    go = ui.add(TextField::new(tr("Name of the table"), table).width(width).max_length(100)).submitted(ui);
                    let there = self.info.as_ref().is_some_and(|i| i.tables.iter().any(|t| t.name.eq_ignore_ascii_case(table.trim())));
                    ui.secondary(tr(if there {
                        "The rows are added to those in it. The first line of the file names the columns."
                    } else {
                        "It will be a new table. The first line of the file names its columns."
                    }));
                    ui.row_right(|ui| {
                        done = ui.add(Button::new(tr("Cancel"))).clicked;
                        go |= ui.enabled(!table.trim().is_empty(), |ui| ui.add(Button::new(tr("Read")).prominent()).clicked);
                    });
                });
                if go && !table.trim().is_empty() {
                    let (path, table) = (path.clone(), table.trim().to_owned());
                    self.with(move |db| Told::Imported(db.import(&path, &table), table));
                    done = true;
                }
            }
            Ask::Add(fields) => {
                let mut go = false;
                ui.modal("add", &mut open, 460.0, |ui| {
                    ui.heading(tr("New row"));
                    ui.secondary(tr("Fields that stay empty get what the table gives them."));
                    let high = (fields.len() as f32 * 62.0).min(ui.ctx.screen().height() - 260.0);
                    Scroll::vertical().id("fields").height(high).show(ui, |ui| {
                        let width = ui.available_width() - 14.0;
                        for (f, text) in fields.iter_mut() {
                            ui.caption(if f.kind.is_empty() { f.name.clone() } else { format!("{}  ·  {}", f.name, f.kind) });
                            ui.add(TextField::new(f.default.as_deref().unwrap_or(""), text).width(width).name(f.name.as_str()));
                        }
                    });
                    ui.row_right(|ui| {
                        done = ui.add(Button::new(tr("Cancel"))).clicked;
                        go = ui.add(Button::new(tr("Add")).prominent()).clicked;
                    });
                });
                if go && let Some(table) = self.chosen.clone() {
                    let given: Vec<(String, Value)> =
                        fields.iter().filter(|f| !f.1.is_empty()).map(|(f, t)| (f.name.clone(), written(t, &Value::Null, &f.kind))).collect();
                    self.with(move |db| Told::Changed(db.add(&table, &given).map(|()| None), false));
                    done = true;
                }
            }
        }
        if open && !done && self.ask.is_none() {
            self.ask = Some(ask);
        }
    }

    fn shortcuts(&mut self, ui: &mut Ui) {
        if self.ask.is_some() {
            return;
        }
        if ui.ctx.input.take_shortcut('o') {
            Self::choose_file(ui.ctx);
        }
        if self.info.is_some() && self.tab != 2 && ui.ctx.input.take_shortcut('z') {
            self.undo();
        }
        if self.at.is_some() && self.tab == 0 && ui.ctx.focus().is_none() && ui.ctx.take_escape() {
            self.at = None;
        }
    }
}

/// Code that cannot be changed, as high as it is.
fn code(ui: &mut Ui, sql: &str) {
    let style = TextStyle::new(12.5).monospace();
    let width = ui.available_width();
    let l = codeview::layout(ui, Language::Sql, sql, &style, width - 24.0);
    let r = ui.allocate(vec2(width, l.size.y + 20.0));
    let (fill, ink) = (ui.surface.fill(), ui.surface.text());
    ui.painter().fill(r, Corners::Round(9.0), fill);
    ui.painter().text(r.min + vec2(12.0, 10.0), &l, ink);
}

fn whole_text(v: &Value) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::Int(n) => n.to_string(),
        Value::Real(n) => db::real(*n),
        Value::Text(t) => t.clone(),
        // Sixteen bytes in a line, and not more than a person looks at.
        Value::Blob(b) => b.chunks(16).take(4096).map(|l| db::hex(l) + "\n").collect(),
    }
}

/// With a space between thousands.
fn grouped(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn is_number(kind: &str) -> bool {
    let k = kind.to_ascii_uppercase();
    ["INT", "REAL", "FLOA", "DOUB", "NUM", "DEC"].iter().any(|t| k.contains(t))
}

fn width_of(f: &Field) -> f32 {
    let base: f32 = if is_number(&f.kind) { 90.0 } else { 170.0 };
    base.max(8.5 * f.name.chars().count().min(24) as f32 + 34.0)
}

fn cell_text<'a>(rows: &'a [Vec<Cell>], c: GridCell) -> Cow<'a, str> {
    let Some(cell) = rows.get(c.row).and_then(|r| r.get(c.column)) else { return "".into() };
    match &cell.value {
        Value::Null => "".into(),
        Value::Text(t) if cell.is_whole() => t.as_str().into(),
        _ => cell.text().into(),
    }
}

/// Nothing is written faintly, so that it is not taken for a text.
fn draw_null(ui: &mut Ui, rows: &[Vec<Cell>], c: GridCell) -> bool {
    let is_null = rows.get(c.row).and_then(|r| r.get(c.column)).is_some_and(|c| c.value == Value::Null);
    if is_null {
        let (style, ink) = (ui.ctx.theme.caption(), ui.surface.tertiary());
        ui.text("NULL", &style, ink);
    }
    is_null
}

impl Program for Browser {
    fn header(&mut self, ui: &mut Ui) {
        if self.info.is_none() {
            return;
        }
        if kit::is_narrow(ui) {
            let name = self.chosen.clone().unwrap_or_else(|| tr("Tables").into());
            MenuButton::new(name.as_str()).icon(icons::TABLE).chevron().show(ui, |ui| self.table_rows(ui));
        }
        ui.row_right(|ui| {
            let busy = self.work.busy();
            if busy.is_some_and(|s| s > 0.4) {
                ui.add(Spinner::default().diameter(18.0));
                if ui.add(Button::new(tr("Stop")).small()).clicked {
                    self.work.stop();
                }
            } else if busy.is_some() {
                ui.ctx.request_repaint_after(Duration::from_millis(410));
            }
            if tool(ui, icons::FOLDER, tr("Open… (Ctrl+O)")) {
                Self::choose_file(ui.ctx);
            }
            more(ui, tr("More"), 240.0, |ui| {
                if ui.add(MenuItem::new(tr("New database…")).icon(icons::PLUS)).clicked {
                    Self::new_file(ui.ctx);
                }
                let writes = self.info.as_ref().is_some_and(|i| !i.read_only);
                if ui.enabled(writes, |ui| ui.add(MenuItem::new(tr("Read a CSV file…")).icon(icons::DOWNLOAD)).clicked) {
                    ui.ctx.choose_files(FileDialog::open("import").title(tr("Read a CSV file")).kind("CSV", &["csv", "tsv", "txt"]).starts_in("/home"));
                }
                if let Some(t) = self.chosen.clone()
                    && ui.add(MenuItem::new(tr("Save table as CSV…")).icon(icons::UPLOAD)).clicked
                {
                    Self::save_csv(ui.ctx, "export", &t);
                }
                if ui.enabled(!self.changes.is_empty(), |ui| ui.add(MenuItem::new(tr("Undo")).icon(icons::UNDO).shortcut("Ctrl+Z")).clicked) {
                    self.undo();
                }
                if ui.add(MenuItem::new(tr("Load again")).icon(icons::REFRESH)).clicked {
                    self.reload();
                }
            });
        });
    }

    fn ui(&mut self, ui: &mut Ui) {
        while let Some(t) = self.work.next() {
            self.take(ui, t);
        }
        self.files(ui);
        self.shortcuts(ui);
        if let Some((title, text)) = &self.trouble {
            let (mut open, title, text) = (true, title.clone(), text.clone());
            if ui.alert(&mut open, &title, &text, &[tr("OK")]).is_some() || !open {
                self.trouble = None;
            }
        }
        if self.info.is_none() {
            let hint = tr("Tables, cells and SQL of a SQLite file. You can also drop one here.");
            if self.work.busy().is_none() && kit::empty(ui, icons::DATABASE, tr("Open a database"), hint, Some(tr("Open…"))) {
                Self::choose_file(ui.ctx);
            }
            return;
        }
        // The side column and the page need the program one after the other.
        let mut side = std::mem::take(&mut self.error);
        let this = std::cell::RefCell::new(self);
        kit::beside(
            ui,
            |ui| this.borrow_mut().table_rows(ui),
            0.0,
            |_| {},
            |ui| {
                let this = &mut **this.borrow_mut();
                ui.spacing = 0.0;
                if let Some(e) = &side {
                    let mut shown = true;
                    ui.padded(8.0, |ui| Banner::error(e.as_str()).dismissible(&mut shown).show(ui));
                    if !shown {
                        side = None;
                    }
                }
                this.tabs(ui);
                match this.tab {
                    0 => this.rows(ui),
                    1 => this.structure(ui),
                    _ => this.sql(ui),
                }
                if this.error.is_none() {
                    this.error = side.take();
                }
            },
        );
        let this = this.into_inner();
        this.dialogs(ui);
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        if self.in_transaction && !self.ended {
            // The user sees the question once.
            (self.ended, self.tab) = (true, 2);
            ctx.request_repaint();
            return false;
        }
        true
    }
}

impl Browser {
    fn tabs(&mut self, ui: &mut Ui) {
        let read_only = self.info.as_ref().is_some_and(|i| i.read_only);
        ui.padded(Insets { left: 12.0, top: 8.0, right: 12.0, bottom: 8.0 }, |ui| {
            ui.row(|ui| {
                let before = self.tab;
                ui.add(Segmented::new(&mut self.tab, &[tr("Rows"), tr("Structure"), "SQL"]).width(ui.available_width().min(270.0)));
                if before != self.tab {
                    ui.ctx.request_repaint();
                    if self.tab == 2 {
                        self.view.take_focus();
                    }
                }
                if read_only {
                    ui.add(Badge::new(tr("Read only")));
                }
                ui.row_right(|ui| match self.tab {
                    0 if self.can_add() => {
                        if ui.add(Button::new(tr("New row")).icon(icons::PLUS)).clicked {
                            self.ask = Some(Ask::Add(self.shape.fields.iter().filter(|f| !f.generated).map(|f| (f.clone(), String::new())).collect()));
                        }
                    }
                    2 => {
                        let rows = matches!(&self.answer, Some(Ok(a)) if !a.names.is_empty() && a.statements == 1);
                        if rows && ui.add(Button::icon_only(icons::UPLOAD).plain()).tooltip(ui, tr("Save answer as CSV…")).clicked {
                            Self::save_csv(ui.ctx, "export answer", "answer");
                        }
                        let on = !self.sql.is_empty() && self.work.busy().is_none();
                        if ui.enabled(on, |ui| ui.add(Button::new(tr("Run")).icon(icons::PLAY).prominent()).tooltip(ui, "Ctrl+R").clicked) {
                            self.run_sql();
                        }
                    }
                    _ => {}
                });
            });
        });
    }
}

/// Answers a command in the terminal, and writes the same to the log.
fn command(args: &[String]) -> i32 {
    match answer(args) {
        Some(Ok(s)) => {
            println!("dbbrowser: {s}");
            log(&s);
            0
        }
        Some(Err(s)) => {
            println!("dbbrowser: refused: {s}");
            log(&format!("refused: {s}"));
            1
        }
        None => {
            println!("usage: dbbrowser [FILE | --tables FILE | --sql FILE SQL | --export FILE TABLE OUT.csv | --import FILE TABLE IN.csv]");
            2
        }
    }
}

/// `path` from the root, as SQLite wants it.
fn whole_path(path: &str) -> String {
    std::path::absolute(path).map_or_else(|_| path.to_owned(), |p| p.to_string_lossy().into_owned())
}

fn answer(args: &[String]) -> Option<Result<String, String>> {
    let arg = |i: usize| args.get(i).map(String::as_str);
    let needs = [("--tables", 2), ("--sql", 3), ("--export", 4), ("--import", 4)];
    let kind = needs.iter().find(|(k, n)| arg(0) == Some(k) && args.len() == *n)?.0;
    let (path, second, third) = (whole_path(arg(1)?), arg(2).unwrap_or(""), arg(3).unwrap_or(""));
    // SQL may make a new database, as with the program `sqlite`.
    let creates = matches!(kind, "--sql" | "--import");
    let done = Db::open(&path, creates, Arc::default()).and_then(|db| match kind {
        "--tables" => {
            let all = db.tables()?;
            all.iter().for_each(|t| println!("{}", t.name));
            Ok(format!("{} tables", all.len()))
        }
        "--sql" => {
            let a = db.sql(second)?;
            for row in &a.rows {
                println!("{}", row.iter().map(Cell::text).collect::<Vec<_>>().join("  "));
            }
            Ok(format!("{} rows, {} changed", a.rows.len(), a.changed))
        }
        "--export" => Ok(format!("wrote {} rows", db.export(&Source::Table(second.into()), third)?)),
        _ => Ok(format!("read {} rows", db.import(third, second)?.rows)),
    });
    Some(done.map_err(|e| e.text))
}

pub fn main() {
    alovira::add_words(include_str!("th.txt"));
    let mut args = rt::args();
    if args.first().is_some_and(|a| a.starts_with("--")) {
        std::process::exit(command(&args));
    }
    log(&format!("ready with SQLite {}", sqlite::version()));
    let path = args.drain(..).next().map(|p| whole_path(&p));
    App::new(tr("Database Browser")).size(900.0, 620.0).run_program(Browser::new(path));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_that_make_no_sense_say_how() {
        for line in ["", "--tables", "--sql a.db", "--what 1", "--export a b"] {
            let args: Vec<String> = line.split_whitespace().map(String::from).collect();
            assert_eq!(answer(&args), None, "{line}");
        }
        assert!(answer(&["--tables".into(), "/no/such/file.db".into()]).unwrap().is_err());
    }

    #[test]
    fn numbers_are_easy_to_read() {
        assert_eq!([0, 999, 1000, 1234567].map(grouped), ["0", "999", "1,000", "1,234,567"]);
    }

    #[test]
    fn a_blob_is_shown_in_lines() {
        assert_eq!(whole_text(&Value::Blob(vec![0xab; 17])), format!("{}\nab\n", "ab".repeat(16)));
    }
}
