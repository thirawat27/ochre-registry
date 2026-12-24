//! What the browser does with a database. Values always go to SQLite as parameters. Names of tables
//! and columns cannot be parameters: only names that the database itself has told are taken, and
//! [`quote`] writes them.

use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use crate::csv;
use crate::sqlite::{Database, Fault, Statement, Value};

/// Rows of a table that are read at once.
pub const PAGE: usize = 200;
/// Rows of an answer that are kept.
pub const MOST_ROWS: usize = 5000;
/// Bytes of a cell that are shown.
pub const MOST_CELL: usize = 2000;
/// Bytes that all cells of an answer may have.
const MOST_ANSWER: usize = 64 << 20;

type Done<T> = Result<T, Fault>;

/// A name as SQL takes it.
pub fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Table,
    View,
    Virtual,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub name: String,
    pub kind: Kind,
    /// It has no hidden number for each row.
    pub without_rowid: bool,
    pub columns: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    pub name: String,
    pub kind: String,
    pub not_null: bool,
    pub default: Option<String>,
    /// Its place in the primary key, from 1.
    pub key: usize,
    /// SQLite works it out from the others.
    pub generated: bool,
}

/// Something that belongs to a table.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub kind: String,
    pub name: String,
    pub sql: String,
}

#[derive(Clone, Debug, Default)]
pub struct Shape {
    pub fields: Vec<Field>,
    /// What made it.
    pub sql: String,
    /// Indexes and triggers.
    pub parts: Vec<Part>,
    pub foreign: Vec<String>,
}

/// A cell as it is shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub value: Value,
    /// Bytes that it has. More than are in `value` if it is long.
    pub size: usize,
}

impl Cell {
    fn of(s: &Statement, i: usize) -> Self {
        let (value, size) = s.cell(i, MOST_CELL);
        Self { value, size }
    }

    /// Whether all of it is here.
    pub fn is_whole(&self) -> bool {
        match &self.value {
            Value::Text(t) => t.len() == self.size,
            Value::Blob(b) => b.len() == self.size,
            _ => true,
        }
    }

    pub fn can_be_edited(&self) -> bool {
        self.is_whole() && !matches!(self.value, Value::Blob(_))
    }

    /// In one line.
    pub fn text(&self) -> String {
        match &self.value {
            Value::Null => "NULL".into(),
            Value::Int(n) => n.to_string(),
            Value::Real(n) => real(*n),
            Value::Text(t) if self.is_whole() => t.clone(),
            Value::Text(t) => format!("{t}…"),
            Value::Blob(b) => format!("{}{}  ({} B)", hex(&b[..b.len().min(16)]), if self.size > 16 { "…" } else { "" }, self.size),
        }
    }
}

/// So that it reads as a number with a fraction again.
pub fn real(n: f64) -> String {
    let s = format!("{n:?}");
    if s.contains(['.', 'e', 'N', 'i']) { s } else { s + ".0" }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// What tells a row apart from all others.
#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    /// Its hidden number.
    Row(i64),
    /// The values of its primary key.
    Primary(Vec<Value>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Order {
    pub column: usize,
    pub descending: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub names: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
    /// One for each row, or none if rows cannot be told apart.
    pub keys: Vec<Key>,
    pub first: usize,
    pub total: usize,
}

/// What came of SQL.
#[derive(Clone, Debug, Default)]
pub struct Answer {
    /// Of the last statement that had columns.
    pub names: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
    /// There are more rows than are kept.
    pub more: bool,
    pub statements: usize,
    pub changed: i64,
    pub ms: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Imported {
    pub rows: usize,
    pub new_table: bool,
}

pub struct Db {
    db: Database,
}

impl Db {
    pub fn open(path: &str, create: bool, stop: Arc<AtomicBool>) -> Done<Self> {
        let db = Self { db: Database::open(path, create, stop)? };
        // Only now SQLite looks into the file.
        db.db.number("SELECT count(*) FROM sqlite_schema", &[])?;
        Ok(db)
    }

    pub fn is_read_only(&self) -> bool {
        self.db.is_read_only()
    }

    pub fn is_open_ended(&self) -> bool {
        self.db.is_open_ended()
    }

    pub fn tables(&self) -> Done<Vec<Table>> {
        let sql = "SELECT name, type, wr, ncol FROM pragma_table_list WHERE schema = 'main' AND type <> 'shadow' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' \
                   ORDER BY type = 'view', name COLLATE NOCASE";
        let mut s = self.db.ask(sql, &[])?;
        let mut all = Vec::new();
        while s.step()? {
            let kind = match s.text(1).as_str() {
                "view" => Kind::View,
                "virtual" => Kind::Virtual,
                _ => Kind::Table,
            };
            all.push(Table { name: s.text(0), kind, without_rowid: s.int(2) != 0, columns: s.int(3) as usize });
        }
        Ok(all)
    }

    fn table(&self, name: &str) -> Done<Table> {
        self.tables()?.into_iter().find(|t| t.name == name).ok_or_else(|| Fault::new(format!("there is no table {name} any more")))
    }

    fn fields(&self, table: &str) -> Done<Vec<Field>> {
        // 1 is a column of a virtual table that is not shown.
        let mut s = self.db.ask("SELECT name, type, \"notnull\", dflt_value, pk, hidden FROM pragma_table_xinfo(?1) WHERE hidden <> 1", &[text(table)])?;
        let mut all = Vec::new();
        while s.step()? {
            all.push(Field {
                name: s.text(0),
                kind: s.text(1),
                not_null: s.int(2) != 0,
                default: (!s.is_null(3)).then(|| s.text(3)),
                key: s.int(4) as usize,
                generated: s.int(5) > 1,
            });
        }
        Ok(all)
    }

    pub fn shape(&self, table: &str) -> Done<Shape> {
        let mut shape = Shape { fields: self.fields(table)?, ..Shape::default() };
        let mut s =
            self.db.ask("SELECT type, name, coalesce(sql, '') FROM sqlite_schema WHERE tbl_name = ?1 COLLATE NOCASE ORDER BY type, name", &[text(table)])?;
        while s.step()? {
            let part = Part { kind: s.text(0), name: s.text(1), sql: s.text(2) };
            if matches!(part.kind.as_str(), "table" | "view") { shape.sql = part.sql } else { shape.parts.push(part) }
        }
        let mut s = self.db.ask("SELECT \"from\", \"table\", \"to\" FROM pragma_foreign_key_list(?1) ORDER BY id, seq", &[text(table)])?;
        while s.step()? {
            let to = s.text(2);
            shape.foreign.push(format!("{} → {}{}", s.text(0), s.text(1), if to.is_empty() { to } else { format!(".{to}") }));
        }
        Ok(shape)
    }

    /// What stands in front of the columns to tell rows apart, and in `WHERE`.
    fn key(&self, t: &Table, fields: &[Field]) -> Option<Vec<String>> {
        if t.kind != Kind::View && !t.without_rowid {
            // A column may have one of these names and mean something else.
            let free = ["rowid", "_rowid_", "oid"].into_iter().find(|n| !fields.iter().any(|f| f.name.eq_ignore_ascii_case(n)));
            if let Some(n) = free {
                return Some(vec![n.to_owned()]);
            }
        }
        let mut keys: Vec<&Field> = fields.iter().filter(|f| f.key > 0).collect();
        keys.sort_by_key(|f| f.key);
        (!keys.is_empty() && t.kind != Kind::View).then(|| keys.iter().map(|f| quote(&f.name)).collect())
    }

    pub fn page(&self, table: &str, first: usize, order: Option<Order>) -> Done<Page> {
        let t = self.table(table)?;
        let fields = self.fields(table)?;
        let from = quote(&t.name);
        let total = self.db.number(&format!("SELECT count(*) FROM {from}"), &[])? as usize;
        let first = if total == 0 { 0 } else { first.min(total - 1) / PAGE * PAGE };
        let keys = self.key(&t, &fields);
        let count = keys.as_ref().map_or(0, Vec::len);
        let columns: Vec<String> = keys.iter().flatten().cloned().chain(fields.iter().map(|f| quote(&f.name))).collect();
        let mut by: Vec<String> = Vec::new();
        if let Some((o, f)) = order.and_then(|o| Some((o, fields.get(o.column)?))) {
            by.push(format!("{} {}", quote(&f.name), if o.descending { "DESC" } else { "ASC" }));
        }
        // Pages do not overlap when equal rows always come in the same order.
        by.extend(keys.iter().flatten().cloned());
        let by = if by.is_empty() { String::new() } else { format!(" ORDER BY {}", by.join(", ")) };
        let mut s = self.db.ask(&format!("SELECT {} FROM {from}{by} LIMIT ?1 OFFSET ?2", columns.join(", ")), &[number(PAGE), number(first)])?;
        let mut page = Page { names: fields.into_iter().map(|f| f.name).collect(), first, total, ..Page::default() };
        while s.step()? {
            page.rows.push((count..s.columns()).map(|i| Cell::of(&s, i)).collect());
            match &keys {
                Some(k) if k.len() == 1 && !k[0].starts_with('"') => page.keys.push(Key::Row(s.int(0))),
                Some(k) => page.keys.push(Key::Primary((0..k.len()).map(|i| s.cell(i, usize::MAX).0).collect())),
                None => {}
            }
        }
        Ok(page)
    }

    /// The condition that finds one row, with parameters from `from` on, and their values.
    fn condition(&self, t: &Table, fields: &[Field], key: &Key, from: usize) -> Done<(String, Vec<Value>)> {
        let names = self.key(t, fields).ok_or_else(|| Fault::new("rows of it cannot be told apart"))?;
        let values = match key {
            Key::Row(n) => vec![Value::Int(*n)],
            Key::Primary(v) => v.clone(),
        };
        if names.len() != values.len() {
            return Err(Fault::new("the table has changed"));
        }
        let all: Vec<String> = names.iter().enumerate().map(|(i, n)| format!("{n} IS ?{}", from + i)).collect();
        Ok((all.join(" AND "), values))
    }

    /// Reads one cell with all of its bytes.
    pub fn cell(&self, table: &str, key: &Key, column: &str) -> Done<Value> {
        let (t, fields) = (self.table(table)?, self.fields(table)?);
        let f = field(&fields, column)?;
        let (when, values) = self.condition(&t, &fields, key, 1)?;
        let mut s = self.db.ask(&format!("SELECT {} FROM {} WHERE {when}", quote(&f.name), quote(&t.name)), &values)?;
        if s.step()? { Ok(s.cell(0, usize::MAX).0) } else { Err(Fault::new("the row is not there any more")) }
    }

    /// Changes one cell, if it still has the value that the user saw.
    pub fn set(&self, table: &str, key: &Key, column: &str, old: &Value, new: &Value) -> Done<()> {
        let (t, fields) = (self.table(table)?, self.fields(table)?);
        let f = field(&fields, column)?;
        let name = quote(&f.name);
        let (when, values) = self.condition(&t, &fields, key, 3)?;
        let all: Vec<Value> = [new.clone(), old.clone()].into_iter().chain(values).collect();
        self.db.whole(|| match self.db.run(&format!("UPDATE {} SET {name} = ?1 WHERE {when} AND {name} IS ?2", quote(&t.name)), &all)? {
            1 => Ok(()),
            0 => Err(Fault::new("another program has changed this row")),
            _ => Err(Fault::new("more than one row has this key")),
        })
    }

    pub fn remove(&self, table: &str, key: &Key) -> Done<()> {
        let (t, fields) = (self.table(table)?, self.fields(table)?);
        let (when, values) = self.condition(&t, &fields, key, 1)?;
        self.db.whole(|| match self.db.run(&format!("DELETE FROM {} WHERE {when}", quote(&t.name)), &values)? {
            1 => Ok(()),
            0 => Err(Fault::new("the row is not there any more")),
            _ => Err(Fault::new("more than one row has this key")),
        })
    }

    /// Adds a row. Columns that are not named get what the table gives them.
    pub fn add(&self, table: &str, given: &[(String, Value)]) -> Done<()> {
        let (t, fields) = (self.table(table)?, self.fields(table)?);
        let names = given.iter().map(|(n, _)| field(&fields, n).map(|f| quote(&f.name))).collect::<Done<Vec<_>>>()?;
        let values: Vec<Value> = given.iter().map(|g| g.1.clone()).collect();
        self.db.run(&insert(&t.name, &names), &values).map(drop)
    }

    /// Runs all statements of a text. Those before a mistake have done their work.
    pub fn sql(&self, sql: &str) -> Done<Answer> {
        let (began, before) = (Instant::now(), self.db.total_changes());
        let (mut answer, mut at) = (Answer::default(), 0);
        while at < sql.len() {
            let (s, next) = self.db.prepare(sql, at)?;
            let Some(mut s) = s else {
                at = next.max(at + 1);
                continue;
            };
            if s.parameters() > 0 {
                let lead = sql[at..].len() - sql[at..].trim_start().len();
                return Err(Fault { at: Some(at + lead), ..Fault::new("write the values into the statement: there is nothing to put in place of ? or :name") });
            }
            answer.statements += 1;
            let columns = s.columns();
            if columns > 0 {
                answer.names = (0..columns).map(|i| s.name(i)).collect();
                (answer.rows, answer.more) = (Vec::new(), false);
            }
            let mut size = 0;
            while s.step()? {
                if columns == 0 {
                    continue;
                }
                if answer.rows.len() == MOST_ROWS || size > MOST_ANSWER {
                    answer.more = true;
                    break;
                }
                let row: Vec<Cell> = (0..columns).map(|i| Cell::of(&s, i)).collect();
                size += row.iter().map(|c| c.size.min(MOST_CELL) + 48).sum::<usize>();
                answer.rows.push(row);
            }
            at = next;
        }
        if answer.statements == 0 {
            return Err(Fault::new("there is no statement"));
        }
        answer.changed = self.db.total_changes() - before;
        answer.ms = began.elapsed().as_secs_f64() * 1000.0;
        Ok(answer)
    }

    /// Writes a table, or the answer to one statement, as CSV. Returns the number of rows.
    pub fn export(&self, what: &Source, path: &str) -> Done<usize> {
        let sql = match what {
            Source::Table(name) => {
                let t = self.table(name)?;
                let columns: Vec<String> = self.fields(name)?.iter().map(|f| quote(&f.name)).collect();
                format!("SELECT {} FROM {}", columns.join(", "), quote(&t.name))
            }
            Source::Sql(sql) => sql.clone(),
        };
        let mut s = self.db.ask(&sql, &[])?;
        if s.columns() == 0 {
            return Err(Fault::new("this statement has no rows to write"));
        }
        let disk = |e: std::io::Error| Fault::new(format!("{path}: {e}"));
        // The old file stays until the new one is whole.
        let new = format!("{path}.new");
        let write = |s: &mut Statement| {
            let mut out = BufWriter::new(File::create(&new).map_err(disk)?);
            csv::write_row(&mut out, (0..s.columns()).map(|i| s.name(i))).map_err(disk)?;
            let mut rows = 0;
            while s.step()? {
                let fields = (0..s.columns()).map(|i| match s.cell(i, usize::MAX).0 {
                    Value::Null => String::new(),
                    Value::Int(n) => n.to_string(),
                    Value::Real(n) => real(n),
                    Value::Text(t) => t,
                    Value::Blob(b) => format!("x'{}'", hex(&b)),
                });
                csv::write_row(&mut out, fields).map_err(disk)?;
                rows += 1;
            }
            out.flush().and_then(|()| out.get_ref().sync_all()).map_err(disk)?;
            Ok(rows)
        };
        let done = write(&mut s).and_then(|n| std::fs::rename(&new, path).map(|()| n).map_err(disk));
        if done.is_err() {
            _ = std::fs::remove_file(&new);
        }
        done
    }

    /// Reads a CSV file into a table, all of it or nothing. Its first line has the names of the
    /// columns. A table that does not exist is made.
    pub fn import(&self, path: &str, table: &str) -> Done<Imported> {
        let open = || File::open(path).and_then(|f| csv::Rows::new(BufReader::with_capacity(64 << 10, f))).map_err(|e| Fault::new(format!("{path}: {e}")));
        let mut rows = open()?;
        let head = rows.next().map_err(Fault::new)?.ok_or_else(|| Fault::new("the file is empty"))?;
        let exists = self.tables()?.into_iter().find(|t| t.name.eq_ignore_ascii_case(table));
        if exists.as_ref().is_some_and(|t| t.kind == Kind::View) {
            return Err(Fault::new("a view cannot take rows"));
        }
        self.db.whole(|| {
            let (name, fields) = match &exists {
                Some(t) => (t.name.clone(), self.fields(&t.name)?),
                None => (table.to_owned(), self.make_table(table, &head, open()?)?),
            };
            let targets = if exists.is_some() { head.iter().map(|h| field(&fields, h.trim())).collect::<Done<Vec<_>>>()? } else { fields.iter().collect() };
            if let Some(f) = targets.iter().enumerate().find(|(i, f)| targets[..*i].iter().any(|o| o.name == f.name)).map(|(_, f)| f) {
                return Err(Fault::new(format!("the file has the column {} twice", f.name)));
            }
            let names: Vec<String> = targets.iter().map(|f| quote(&f.name)).collect();
            let mut s = self.db.ask(&insert(&name, &names), &[])?;
            let mut count = 0;
            while let Some(row) = rows.next().map_err(Fault::new)? {
                if row.len() != targets.len() {
                    return Err(Fault::new(format!("line {}: it has {} fields and not {}", rows.line, row.len(), targets.len())));
                }
                // Nothing is a missing number, but may be a text.
                let values: Vec<Value> =
                    row.into_iter().zip(&targets).map(|(v, f)| if v.is_empty() && !is_text(&f.kind) { Value::Null } else { Value::Text(v) }).collect();
                s.again(&values)?;
                let place = |e: Fault| if e.is_stopped() { e } else { Fault { text: format!("line {}: {}", rows.line, e.text), at: None, ..e } };
                while s.step().map_err(place)? {}
                count += 1;
            }
            Ok(Imported { rows: count, new_table: exists.is_none() })
        })
    }

    /// Makes a table for the columns of a CSV file. Their types are those that all values have.
    fn make_table(&self, name: &str, head: &[String], mut rows: csv::Rows<BufReader<File>>) -> Done<Vec<Field>> {
        if name.trim().is_empty() || name.to_ascii_lowercase().starts_with("sqlite_") {
            return Err(Fault::new("a table cannot have this name"));
        }
        let mut names: Vec<String> = Vec::new();
        for (i, h) in head.iter().enumerate() {
            let base = if h.trim().is_empty() { format!("column{}", i + 1) } else { h.trim().to_owned() };
            let taken = |n: &str| names.iter().any(|o| o.eq_ignore_ascii_case(n));
            let free = if taken(&base) { (2..).map(|k| format!("{base}_{k}")).find(|n| !taken(n)).unwrap_or(base) } else { base };
            names.push(free);
        }
        // 0: nothing seen, 1: whole numbers, 2: numbers, 3: text.
        let mut kinds = vec![0u8; names.len()];
        rows.next().map_err(Fault::new)?;
        while let Some(row) = rows.next().map_err(Fault::new)? {
            for (k, v) in kinds.iter_mut().zip(&row).filter(|(_, v)| !v.is_empty()) {
                *k = (*k).max(kind_of(v));
            }
        }
        let fields: Vec<Field> = names
            .into_iter()
            .zip(kinds)
            .map(|(name, k)| Field { name, kind: ["TEXT", "INTEGER", "REAL", "TEXT"][usize::from(k)].into(), ..Field::default() })
            .collect();
        let columns: Vec<String> = fields.iter().map(|f| format!("{} {}", quote(&f.name), f.kind)).collect();
        self.db.run(&format!("CREATE TABLE {} ({})", quote(name), columns.join(", ")), &[])?;
        Ok(fields)
    }
}

/// Where rows for a file come from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Table(String),
    Sql(String),
}

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

fn number(n: usize) -> Value {
    Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

fn field<'a>(fields: &'a [Field], name: &str) -> Done<&'a Field> {
    fields.iter().find(|f| f.name.eq_ignore_ascii_case(name)).ok_or_else(|| Fault::new(format!("the table has no column {name}")))
}

/// Puts a row into a table. `names` are quoted.
fn insert(table: &str, names: &[String]) -> String {
    if names.is_empty() {
        return format!("INSERT INTO {} DEFAULT VALUES", quote(table));
    }
    let marks: Vec<String> = (1..=names.len()).map(|i| format!("?{i}")).collect();
    format!("INSERT INTO {} ({}) VALUES ({})", quote(table), names.join(", "), marks.join(", "))
}

/// Whether a column with this type keeps texts.
pub fn is_text(kind: &str) -> bool {
    let k = kind.to_ascii_uppercase();
    !k.contains("INT") && ["CHAR", "CLOB", "TEXT"].iter().any(|t| k.contains(t))
}

/// 1 for a whole number, 2 for a number, 3 for a text. `007` and `+66` are no numbers: they would
/// not come back as they were.
fn kind_of(v: &str) -> u8 {
    let digits = v.strip_prefix('-').unwrap_or(v);
    let plain = digits.starts_with(|c: char| c.is_ascii_digit()) && !(digits.len() > 1 && digits.starts_with('0') && !digits.starts_with("0."));
    if plain && v.parse::<i64>().is_ok() {
        1
    } else if plain && digits.bytes().all(|b| b.is_ascii_digit() || b"+-.eE".contains(&b)) && v.parse::<f64>().is_ok_and(f64::is_finite) && digits.len() < 17 {
        2
    } else {
        3
    }
}

/// What the user wrote into a cell. SQLite makes a number of it where the column wants one. In a
/// column without a type, a number stays a number.
pub fn written(new: &str, old: &Value, kind: &str) -> Value {
    let free = kind.is_empty() || kind.to_ascii_uppercase().contains("BLOB");
    if free && !matches!(old, Value::Text(_)) {
        if let Ok(n) = new.parse::<i64>() {
            return Value::Int(n);
        }
        if let Some(n) = new.parse::<f64>().ok().filter(|_| kind_of(new) == 2) {
            return Value::Real(n);
        }
    }
    Value::Text(new.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let p = std::env::temp_dir().join(format!("dbbrowser-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }

        fn path(&self, name: &str) -> String {
            self.0.join(name).to_string_lossy().into_owned()
        }

        fn open(&self) -> Db {
            Db::open(&self.path("a.db"), true, Arc::default()).unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn shown(rows: &[Vec<Cell>]) -> Vec<Vec<String>> {
        rows.iter().map(|r| r.iter().map(Cell::text).collect()).collect()
    }

    #[test]
    fn pages_follow_each_other() {
        let f = Folder::new();
        let db = f.open();
        db.sql("CREATE TABLE t(a INTEGER PRIMARY KEY, b TEXT); WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<450) INSERT INTO t SELECT i, 'x' FROM n").unwrap();
        let p = db.page("t", 0, None).unwrap();
        assert_eq!((p.rows.len(), p.total, p.first), (PAGE, 450, 0));
        let last = db.page("t", 449, None).unwrap();
        assert_eq!((last.rows.len(), last.first, last.rows[49][0].text()), (50, 400, "450".into()));
        // Behind the end is the last page.
        assert_eq!(db.page("t", 9999, None).unwrap().first, 400);
        let down = db.page("t", 0, Some(Order { column: 0, descending: true })).unwrap();
        assert_eq!(down.rows[0][0].text(), "450");
        // All are equal in this one, and still each comes once.
        let by = Some(Order { column: 1, descending: false });
        let mut all: Vec<i64> =
            [0, 200, 400].iter().flat_map(|f| db.page("t", *f, by).unwrap().keys).map(|k| if let Key::Row(n) = k { n } else { 0 }).collect();
        all.dedup();
        assert_eq!(all, (1..=450).collect::<Vec<_>>());
    }

    #[test]
    fn odd_names_are_only_names() {
        let f = Folder::new();
        let db = f.open();
        db.sql("CREATE TABLE \"a\"\"; DROP TABLE x; --\" (\"b c\" TEXT, \"rowid\" INT, \"select\" INT); CREATE TABLE x(y)").unwrap();
        let t = "a\"; DROP TABLE x; --";
        db.add(t, &[("b c".into(), Value::Text("'; DROP TABLE x; --".into())), ("select".into(), Value::Int(1))]).unwrap();
        let p = db.page(t, 0, Some(Order::default())).unwrap();
        assert_eq!(shown(&p.rows), [["'; DROP TABLE x; --", "NULL", "1"]]);
        db.set(t, &p.keys[0], "select", &Value::Int(1), &Value::Text("5".into())).unwrap();
        assert_eq!(db.page(t, 0, None).unwrap().rows[0][2].value, Value::Int(5));
        assert_eq!(db.tables().unwrap().len(), 2);
        assert!(db.page("nope", 0, None).is_err() && db.add(t, &[("no\"pe".into(), Value::Null)]).is_err());
    }

    #[test]
    fn a_cell_changes_only_if_it_is_as_it_was() {
        let f = Folder::new();
        let db = f.open();
        db.sql("CREATE TABLE t(n INT CHECK (n < 10), b BLOB); INSERT INTO t VALUES (1, x'00ff'), (2, NULL)").unwrap();
        let p = db.page("t", 0, None).unwrap();
        db.set("t", &p.keys[0], "n", &Value::Int(1), &Value::Null).unwrap();
        assert!(db.set("t", &p.keys[0], "n", &Value::Int(1), &Value::Int(3)).unwrap_err().text.contains("another program"));
        assert!(db.set("t", &p.keys[1], "n", &Value::Int(2), &Value::Int(30)).unwrap_err().text.contains("CHECK"));
        assert!(db.set("t", &Key::Row(77), "n", &Value::Null, &Value::Int(3)).is_err());
        assert_eq!(p.rows[0][1].text(), "00ff  (2 B)");
        assert!(!p.rows[0][1].can_be_edited());
        db.remove("t", &p.keys[0]).unwrap();
        assert!(db.remove("t", &p.keys[0]).is_err() && db.page("t", 0, None).unwrap().total == 1);
    }

    #[test]
    fn tables_without_a_row_number_and_views() {
        let f = Folder::new();
        let db = f.open();
        db.sql("CREATE TABLE w(a TEXT, b INT, c, PRIMARY KEY (b, a)) WITHOUT ROWID; INSERT INTO w VALUES ('x', 1, 2.5), ('y', 1, 3); CREATE VIEW v AS SELECT c FROM w").unwrap();
        let p = db.page("w", 0, None).unwrap();
        assert_eq!(p.keys[1], Key::Primary(vec![Value::Int(1), Value::Text("y".into())]));
        db.set("w", &p.keys[1], "c", &Value::Int(3), &written("4", &Value::Int(3), "")).unwrap();
        assert_eq!(db.cell("w", &p.keys[1], "c").unwrap(), Value::Int(4));
        let v = db.page("v", 0, None).unwrap();
        assert_eq!((shown(&v.rows), v.keys.len()), (vec![vec!["2.5".into()], vec!["4".into()]], 0));
        assert_eq!(db.tables().unwrap().iter().map(|t| t.kind).collect::<Vec<_>>(), [Kind::Table, Kind::View]);
    }

    #[test]
    fn the_shape_of_a_table() {
        let f = Folder::new();
        let db = f.open();
        db.sql("CREATE TABLE p(id INTEGER PRIMARY KEY); CREATE TABLE c(n TEXT NOT NULL DEFAULT 'a', p INT REFERENCES p(id), twice AS (p * 2)); CREATE INDEX i ON c(n)").unwrap();
        let s = db.shape("c").unwrap();
        assert_eq!((s.fields[0].not_null, s.fields[0].default.as_deref(), s.fields[2].generated), (true, Some("'a'"), true));
        assert_eq!((s.foreign, s.parts.len(), s.parts[0].name.as_str()), (vec!["p → p.id".to_owned()], 1, "i"));
        assert!(s.sql.starts_with("CREATE TABLE c"));
    }

    #[test]
    fn mistakes_have_their_place() {
        let f = Folder::new();
        let db = f.open();
        let e = db.sql("CREATE TABLE t(a);\nSELECT nope FROM t").unwrap_err();
        assert_eq!((e.text.as_str(), e.at), ("no such column: nope", Some(26)));
        // The first one has done its work.
        assert_eq!(db.tables().unwrap().len(), 1);
        assert_eq!(db.sql("  SELECT ?1").unwrap_err().at, Some(2));
        assert!(db.sql(" -- nothing\n ;; ").is_err());
        assert!(db.sql("SELECT \"text\"").is_err());
        let a = db.sql("INSERT INTO t VALUES (1), (2); SELECT a AS n FROM t; -- end").unwrap();
        assert_eq!((a.statements, a.changed, a.names, shown(&a.rows)), (2, 2, vec!["n".to_owned()], vec![vec!["1".into()], vec!["2".into()]]));
    }

    #[test]
    fn answers_have_an_end() {
        let f = Folder::new();
        let db = f.open();
        let a = db.sql("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n) SELECT i FROM n").unwrap();
        assert!(a.more && a.rows.len() == MOST_ROWS);
        let long = db.sql("SELECT printf('%.*c', 5000, 'ก'), zeroblob(9000)").unwrap();
        assert!(!long.rows[0][0].can_be_edited() && long.rows[0][1].text().ends_with("(9000 B)"));
    }

    #[test]
    fn what_goes_on_can_be_stopped() {
        let f = Folder::new();
        let stop: Arc<AtomicBool> = Arc::default();
        let db = Db::open(&f.path("a.db"), true, stop.clone()).unwrap();
        db.sql("CREATE TABLE t(a)").unwrap();
        let other = std::thread::spawn({
            let stop = stop.clone();
            move || {
                std::thread::sleep(std::time::Duration::from_millis(50));
                stop.store(true, Ordering::Relaxed);
            }
        });
        let e = db.sql("INSERT INTO t WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n) SELECT i FROM n").unwrap_err();
        other.join().unwrap();
        assert!(e.is_stopped(), "{e:?}");
        stop.store(false, Ordering::Relaxed);
        assert_eq!(db.page("t", 0, None).unwrap().total, 0);
    }

    #[test]
    fn csv_goes_out_and_comes_back() {
        let f = Folder::new();
        let db = f.open();
        db.sql("CREATE TABLE t(a INT, b TEXT, c REAL); INSERT INTO t VALUES (1, 'ก,\"x\"\ny', 2.0), (NULL, '', -0.5)").unwrap();
        let out = f.path("t.csv");
        assert_eq!(db.export(&Source::Table("t".into()), &out).unwrap(), 2);
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "a,b,c\r\n1,\"ก,\"\"x\"\"\ny\",2.0\r\n,,-0.5\r\n");
        assert_eq!(db.import(&out, "t").unwrap(), Imported { rows: 2, new_table: false });
        assert_eq!(db.import(&out, "new").unwrap(), Imported { rows: 2, new_table: true });
        let (a, b) = (db.page("t", 0, None).unwrap(), db.page("new", 0, None).unwrap());
        assert_eq!((shown(&a.rows[2..]), shown(&a.rows[..2])), (shown(&b.rows), shown(&b.rows)));
        assert_eq!(db.shape("new").unwrap().fields.iter().map(|f| f.kind.clone()).collect::<Vec<_>>(), ["INTEGER", "TEXT", "REAL"]);
        assert!(db.export(&Source::Sql("DELETE FROM t".into()), &out).is_err());
        assert_eq!(db.export(&Source::Sql("SELECT 1 AS n".into()), &out).unwrap(), 1);
    }

    #[test]
    fn a_wrong_csv_changes_nothing() {
        let f = Folder::new();
        let db = f.open();
        db.sql("CREATE TABLE t(a INT NOT NULL, b)").unwrap();
        for (text, says) in [
            ("a,b\n1,2\n3\n", "line 3: it has 1 fields and not 2"),
            ("a,c\n1,2\n", "no column c"),
            ("a,A\n1,2\n", "twice"),
            ("a,b\n1,2\n,2\n", "line 3: NOT NULL"),
            ("", "empty"),
            ("a,b\n1,\"2\n", "not closed"),
        ] {
            std::fs::write(f.path("x.csv"), text).unwrap();
            let e = db.import(&f.path("x.csv"), "t").unwrap_err();
            assert!(e.text.contains(says), "{text:?}: {}", e.text);
            assert_eq!(db.page("t", 0, None).unwrap().total, 0);
        }
        assert!(db.import(&f.path("none.csv"), "t").is_err());
        std::fs::write(f.path("x.csv"), ",a,A\n007,1,\n8,1.5,x\n").unwrap();
        db.import(&f.path("x.csv"), "made up").unwrap();
        let s = db.shape("made up").unwrap();
        assert_eq!(s.fields.iter().map(|f| (f.name.as_str(), f.kind.as_str())).collect::<Vec<_>>(), [("column1", "TEXT"), ("a", "REAL"), ("A_2", "TEXT")]);
    }

    #[test]
    fn files_that_are_no_database() {
        let f = Folder::new();
        std::fs::write(f.path("no.db"), "this is a text and not a database, whatever its name says.".repeat(20)).unwrap();
        assert_eq!(Db::open(&f.path("no.db"), false, Arc::default()).err().unwrap().text, "file is not a database");
        assert!(Db::open(&f.path("missing.db"), false, Arc::default()).is_err() && !std::fs::exists(f.path("missing.db")).unwrap());
        assert!(Db::open(&f.path(""), false, Arc::default()).is_err());
        // One that was cut off.
        let db = f.open();
        db.sql("CREATE TABLE t(a); INSERT INTO t VALUES (zeroblob(60000))").unwrap();
        drop(db);
        let whole = std::fs::read(f.path("a.db")).unwrap();
        for cut in [50, 600, 5000, whole.len() / 2] {
            std::fs::write(f.path("cut.db"), &whole[..cut]).unwrap();
            if let Ok(db) = Db::open(&f.path("cut.db"), false, Arc::default()) {
                db.tables().iter().flatten().for_each(|t| _ = db.page(&t.name, 0, None));
            }
        }
    }

    #[test]
    fn one_program_at_a_time() {
        let f = Folder::new();
        let (a, b) = (f.open(), f.open());
        a.sql("CREATE TABLE t(a)").unwrap();
        a.sql("BEGIN IMMEDIATE; INSERT INTO t VALUES (1)").unwrap();
        assert!(a.is_open_ended() && b.page("t", 0, None).unwrap_err().is_busy());
        a.sql("COMMIT").unwrap();
        assert_eq!(b.page("t", 0, None).unwrap().total, 1);
        assert!(!std::fs::exists(f.path("a.db.lock")).unwrap());
    }

    #[test]
    fn a_change_that_was_cut_off_is_taken_back() {
        let f = Folder::new();
        let db = f.open();
        db.sql("CREATE TABLE t(a); INSERT INTO t VALUES ('old')").unwrap();
        db.sql("PRAGMA cache_size = 5; BEGIN; UPDATE t SET a = 'new'; INSERT INTO t WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<3000) SELECT zeroblob(500) FROM n").unwrap();
        // What a computer that lost its power would find.
        std::fs::copy(f.path("a.db"), f.path("b.db")).unwrap();
        std::fs::copy(f.path("a.db-journal"), f.path("b.db-journal")).unwrap();
        let after = Db::open(&f.path("b.db"), false, Arc::default()).unwrap().page("t", 0, None).unwrap();
        assert_eq!(shown(&after.rows), [["old"]]);
    }

    #[test]
    fn numbers_and_what_only_looks_like_one() {
        assert_eq!(
            ["0", "-12", "1.5", "007", "+66", "1e3", "12345678901234567890", "", "nan", "0.1.2", "-", "1-2"].map(kind_of),
            [1, 1, 2, 3, 3, 2, 3, 3, 3, 3, 3, 3]
        );
        assert_eq!((written("5", &Value::Text("4".into()), ""), written("5", &Value::Null, "")), (Value::Text("5".into()), Value::Int(5)));
    }

    #[test]
    fn dates_and_texts_work() {
        let f = Folder::new();
        let a =
            f.open().sql("SELECT date(0, 'unixepoch'), upper('a') || 'ข', strftime('%Y', 'now') > '2024', datetime('now','localtime') IS NOT NULL").unwrap();
        assert_eq!(shown(&a.rows), [["1970-01-01", "Aข", "1", "1"]]);
        f.open()
            .sql("CREATE VIRTUAL TABLE s USING fts5(b); INSERT INTO s VALUES ('red fox'), ('dog'); SELECT * FROM s WHERE s MATCH 'fox' ORDER BY rank")
            .unwrap();
    }
}
