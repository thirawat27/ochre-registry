//! A book: its sheets and what is written in their cells. A copy of a book shares all that is not
//! changed, so each step that can be undone is simply a copy.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::format::{self, Format, Kind, Speaks};
use crate::formula::{self, Expr, Names, Shift, Wrong};
use crate::place::{Area, COLUMNS, Place, ROWS, at};
use crate::value::{Fault, Value};

/// Most cells of a book.
pub const CELLS: usize = 1_000_000;
pub const SHEETS: usize = 255;
/// Longest name of a sheet, as other programs have it.
pub const NAME: usize = 31;
pub const WIDTH: f32 = 96.0;
pub const HEIGHT: f32 = 26.0;
/// What a column or row may measure.
pub const WIDTHS: (f32, f32) = (16.0, 900.0);
pub const HEIGHTS: (f32, f32) = (14.0, 400.0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    /// Numbers to the right, texts to the left.
    #[default]
    Auto,
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub format: Format,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub align: Align,
    pub color: Option<[u8; 3]>,
    pub fill: Option<[u8; 3]>,
}

#[derive(Debug)]
pub struct Formula {
    /// As it was written, without `=`. It is only used when it could not be understood.
    pub text: String,
    pub expr: Option<Expr>,
    /// What a file says that the value is, for what cannot be calculated here.
    pub cached: Option<Value>,
}

impl Formula {
    pub fn of(expr: Expr) -> Input {
        Input::Formula(Arc::new(Self { text: String::new(), expr: Some(expr), cached: None }))
    }

    /// Whether the value comes from here and not from the file.
    pub fn is_calculated(&self) -> bool {
        self.expr.as_ref().is_some_and(|e| self.cached.is_none() || e.is_known())
    }
}

#[derive(Clone, Debug, Default)]
pub enum Input {
    #[default]
    Empty,
    Value(Value),
    Formula(Arc<Formula>),
}

impl PartialEq for Input {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Empty, Self::Empty) => true,
            (Self::Value(a), Self::Value(b)) => a == b,
            (Self::Formula(a), Self::Formula(b)) => Arc::ptr_eq(a, b) || (a.expr == b.expr && a.text == b.text),
            _ => false,
        }
    }
}

impl Input {
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    /// The formula of the cell, if it is one that could be read.
    pub fn expr(&self) -> Option<&Expr> {
        if let Self::Formula(f) = self { f.expr.as_ref() } else { None }
    }

    /// The same cell with another formula. What could not be read stays as it is.
    pub fn with(&self, change: impl FnOnce(&Expr) -> Expr) -> Input {
        self.expr().map_or_else(|| self.clone(), |e| Formula::of(change(e)))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub input: Input,
    pub style: Style,
}

/// 256 cells of a column, only those that have something.
type Tile = Vec<(u8, Cell)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChartKind {
    #[default]
    Bar,
    Line,
    Pie,
}

/// A chart that lies on a sheet and shows an area of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub kind: ChartKind,
    pub area: Area,
    pub title: String,
    /// Left, top, width and height on the sheet.
    pub rect: [f32; 4],
}

#[derive(Clone, Debug)]
pub struct Sheet {
    pub id: u32,
    pub name: String,
    tiles: BTreeMap<(u32, u32), Arc<Tile>>,
    count: usize,
    pub widths: BTreeMap<u32, f32>,
    pub heights: BTreeMap<u32, f32>,
    /// The look of cells that are not there: of rows, of columns, and of all others.
    pub rows: BTreeMap<u32, Style>,
    pub columns: BTreeMap<u32, Style>,
    pub base: Style,
    pub charts: Vec<Chart>,
}

impl Sheet {
    pub fn new(id: u32, name: &str) -> Self {
        let (tiles, widths, heights, rows, columns) = Default::default();
        Self { id, name: name.into(), tiles, count: 0, widths, heights, rows, columns, base: Style::default(), charts: Vec::new() }
    }

    pub fn cell(&self, p: Place) -> Option<&Cell> {
        let tile = self.tiles.get(&(p.col, p.row >> 8))?;
        tile.binary_search_by_key(&(p.row as u8), |(r, _)| *r).ok().map(|i| &tile[i].1)
    }

    /// How a cell looks that is not there.
    fn plain(&self, p: Place) -> Style {
        self.rows.get(&p.row).or_else(|| self.columns.get(&p.col)).copied().unwrap_or(self.base)
    }

    pub fn style(&self, p: Place) -> Style {
        self.cell(p).map_or_else(|| self.plain(p), |c| c.style)
    }

    pub fn input(&self, p: Place) -> &Input {
        self.cell(p).map_or(&Input::Empty, |c| &c.input)
    }

    pub fn put(&mut self, p: Place, cell: Cell) {
        let gone = cell.input.is_empty() && cell.style == self.plain(p);
        let key = (p.col, p.row >> 8);
        if gone && !self.tiles.contains_key(&key) {
            return;
        }
        let tile = Arc::make_mut(self.tiles.entry(key).or_default());
        match (tile.binary_search_by_key(&(p.row as u8), |(r, _)| *r), gone) {
            (Ok(i), false) => tile[i].1 = cell,
            (Err(i), false) => {
                tile.insert(i, (p.row as u8, cell));
                self.count += 1;
            }
            (Ok(i), true) => {
                tile.remove(i);
                self.count -= 1;
            }
            (Err(_), true) => {}
        }
        if tile.is_empty() {
            self.tiles.remove(&key);
        }
    }

    pub fn set(&mut self, p: Place, input: Input) {
        let style = self.style(p);
        self.put(p, Cell { input, style });
    }

    /// The cells of an area that have something, column by column.
    pub fn cells(&self, a: Area) -> impl Iterator<Item = (Place, &Cell)> {
        // Areas can be a whole sheet, and only few tiles are there.
        let (from, to) = (a.from.row >> 8, a.to.row >> 8);
        self.tiles.range((a.from.col, from)..=(a.to.col, to)).filter(move |((_, t), _)| (from..=to).contains(t)).flat_map(move |((col, t), tile)| {
            tile.iter().map(move |(r, c)| (at((t << 8) | u32::from(*r), *col), c)).filter(move |(p, _)| (a.from.row..=a.to.row).contains(&p.row))
        })
    }

    pub fn tiles(&self) -> &BTreeMap<(u32, u32), Arc<Tile>> {
        &self.tiles
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// From the first cell to the last one that holds something.
    pub fn used(&self) -> Area {
        let mut to = Place::default();
        for ((col, t), tile) in &self.tiles {
            if let Some((r, _)) = tile.iter().rev().find(|(_, c)| !c.input.is_empty()) {
                to = at(to.row.max((t << 8) | u32::from(*r)), to.col.max(*col));
            }
        }
        Area { from: at(0, 0), to }
    }

    /// Changes the look of an area.
    pub fn restyle(&mut self, a: Area, f: &dyn Fn(&mut Style)) -> Result<(), TooMany> {
        let changed = |mut s: Style| {
            f(&mut s);
            s
        };
        if a.is_columns() || a.is_rows() {
            // Cells that are there have their own look, and so have the crossings of rows and columns.
            if a == Area::all() {
                f(&mut self.base);
                self.rows.values_mut().chain(self.columns.values_mut()).for_each(f);
            } else if a.is_columns() {
                let crossing: Vec<_> = self.rows.iter().flat_map(|(r, s)| (a.from.col..=a.to.col).map(|c| (at(*r, c), *s))).take(CELLS).collect();
                for col in a.from.col..=a.to.col {
                    let s = self.columns.get(&col).copied().unwrap_or(self.base);
                    self.columns.insert(col, changed(s));
                }
                self.cross(crossing)?;
            } else {
                let crossing: Vec<_> = self.columns.iter().flat_map(|(c, s)| (a.from.row..=a.to.row).map(|r| (at(r, *c), *s))).take(CELLS).collect();
                self.cross(crossing)?;
                for row in a.from.row..=a.to.row {
                    let s = self.rows.get(&row).copied().unwrap_or(self.base);
                    self.rows.insert(row, changed(s));
                }
            }
            for (key, tile) in &mut self.tiles {
                let rows = (key.1 << 8, (key.1 << 8) | 255);
                if (a.from.col..=a.to.col).contains(&key.0) && rows.1 >= a.from.row && rows.0 <= a.to.row {
                    for (r, c) in Arc::make_mut(tile) {
                        if (a.from.row..=a.to.row).contains(&(rows.0 | u32::from(*r))) {
                            f(&mut c.style);
                        }
                    }
                }
            }
            return Ok(());
        }
        if a.count() > (CELLS - self.count.min(CELLS)) as u64 {
            return Err(TooMany);
        }
        for col in a.from.col..=a.to.col {
            for row in a.from.row..=a.to.row {
                let p = at(row, col);
                let (input, style) = (self.input(p).clone(), changed(self.style(p)));
                self.put(p, Cell { input, style });
            }
        }
        Ok(())
    }

    /// Gives the crossings of rows and columns cells of their own, which keep their look.
    fn cross(&mut self, all: Vec<(Place, Style)>) -> Result<(), TooMany> {
        if self.count + all.len() > CELLS {
            return Err(TooMany);
        }
        for (p, style) in all {
            if self.cell(p).is_none() {
                let key = (p.col, p.row >> 8);
                let tile = Arc::make_mut(self.tiles.entry(key).or_default());
                if let Err(i) = tile.binary_search_by_key(&(p.row as u8), |(r, _)| *r) {
                    tile.insert(i, (p.row as u8, Cell { input: Input::Empty, style }));
                    self.count += 1;
                }
            }
        }
        Ok(())
    }

    pub fn width(&self, col: u32) -> f32 {
        self.widths.get(&col).copied().unwrap_or(WIDTH)
    }

    pub fn height(&self, row: u32) -> f32 {
        self.heights.get(&row).copied().unwrap_or(HEIGHT)
    }

    /// Where a column begins.
    pub fn left(&self, col: u32) -> f64 {
        along(&self.widths, WIDTH, col)
    }

    pub fn top(&self, row: u32) -> f64 {
        along(&self.heights, HEIGHT, row)
    }

    pub fn column_at(&self, x: f64) -> u32 {
        at_length(&self.widths, WIDTH, COLUMNS, x)
    }

    pub fn row_at(&self, y: f64) -> u32 {
        at_length(&self.heights, HEIGHT, ROWS, y)
    }

    /// Moves all cells, sizes and looks when rows or columns are inserted or removed. The formulas
    /// are not changed here.
    fn shift(&mut self, by: &Shift) {
        let old = std::mem::take(&mut self.tiles);
        self.count = 0;
        for ((col, t), tile) in old {
            // Tiles that stay where they are need no work.
            if if by.rows { ((t << 8) | 255) < by.at } else { col < by.at } {
                self.count += tile.len();
                self.tiles.insert((col, t), tile);
                continue;
            }
            for (r, cell) in Arc::unwrap_or_clone(tile) {
                let row = (t << 8) | u32::from(r);
                let to = if by.rows { by.moved(row).map(|row| at(row, col)) } else { by.moved(col).map(|col| at(row, col)) };
                if let Some(p) = to {
                    let tile = Arc::make_mut(self.tiles.entry((p.col, p.row >> 8)).or_default());
                    // They come in order.
                    if let Err(i) = tile.binary_search_by_key(&(p.row as u8), |(r, _)| *r) {
                        tile.insert(i, (p.row as u8, cell));
                        self.count += 1;
                    }
                }
            }
        }
        fn along<T: Copy>(all: &mut BTreeMap<u32, T>, by: &Shift) {
            // New rows look like the one above them.
            let above = by.at.checked_sub(1).and_then(|i| all.get(&i).copied());
            *all = all.iter().filter_map(|(i, v)| Some((by.moved(*i)?, *v))).collect();
            if let Some(v) = above {
                all.extend((by.at..).take(by.count.clamp(0, 10_000) as usize).map(|i| (i, v)));
            }
        }
        if by.rows {
            along(&mut self.heights, by);
            along(&mut self.rows, by);
        } else {
            along(&mut self.widths, by);
            along(&mut self.columns, by);
        }
        self.charts.retain_mut(|c| {
            let (i, k) = if by.rows { (&mut c.area.from.row, &mut c.area.to.row) } else { (&mut c.area.from.col, &mut c.area.to.col) };
            by.span(*i, *k).map(|new| (*i, *k) = new).is_some()
        });
    }
}

fn along(own: &BTreeMap<u32, f32>, usual: f32, i: u32) -> f64 {
    let (n, sum) = own.range(..i).fold((0u32, 0.0), |(n, sum), (_, w)| (n + 1, sum + f64::from(*w)));
    sum + f64::from(i - n) * f64::from(usual)
}

fn at_length(own: &BTreeMap<u32, f32>, usual: f32, most: u32, x: f64) -> u32 {
    let (mut i, mut left) = (0u32, x.max(0.0));
    for (k, w) in own {
        let before = f64::from(k - i) * f64::from(usual);
        if left < before {
            break;
        }
        left -= before;
        i = *k;
        if left < f64::from(*w) {
            return i;
        }
        left -= f64::from(*w);
        i += 1;
    }
    (f64::from(i) + (left / f64::from(usual)).floor()).min(f64::from(most) - 1.0) as u32
}

/// The book would have more cells than it can.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooMany;

#[derive(Clone, Debug)]
pub struct Book {
    pub sheets: Vec<Arc<Sheet>>,
    next: u32,
}

impl Names for Book {
    fn id_of(&self, name: &str) -> Option<u32> {
        self.sheets.iter().find(|s| s.name == name).or_else(|| self.sheets.iter().find(|s| s.name.to_lowercase() == name.to_lowercase())).map(|s| s.id)
    }

    fn name_of(&self, id: u32) -> Option<&str> {
        self.by_id(id).map(|s| s.name.as_str())
    }
}

impl Book {
    /// A book without any sheet, which is only good for adding some.
    pub fn empty() -> Self {
        Self { sheets: Vec::new(), next: 0 }
    }

    pub fn new(name: &str) -> Self {
        let mut b = Self::empty();
        b.add(name, 0);
        b
    }

    pub fn by_id(&self, id: u32) -> Option<&Arc<Sheet>> {
        self.sheets.iter().find(|s| s.id == id)
    }

    /// The sheet to change.
    pub fn sheet(&mut self, i: usize) -> &mut Sheet {
        Arc::make_mut(&mut self.sheets[i])
    }

    /// Adds an empty sheet and answers its number.
    pub fn add(&mut self, name: &str, at: usize) -> u32 {
        let id = self.next;
        self.next += 1;
        let name = self.free_name(name);
        self.sheets.insert(at.min(self.sheets.len()), Arc::new(Sheet::new(id, &name)));
        id
    }

    /// A copy of a sheet behind it. Formulas that mean their own sheet mean the copy.
    pub fn duplicate(&mut self, i: usize) {
        let mut copy = Sheet::clone(&self.sheets[i]);
        (copy.id, copy.name) = (self.next, self.free_name(&copy.name));
        self.next += 1;
        self.sheets.insert(i + 1, Arc::new(copy));
    }

    /// A name that no sheet has, made from this one.
    pub fn free_name(&self, wanted: &str) -> String {
        let name: String = wanted.chars().filter(|c| !is_forbidden(*c)).take(NAME).collect();
        let name = name.trim().trim_matches('\'');
        let name = if name.is_empty() { "Sheet" } else { name };
        if self.id_of(name).is_none() {
            return name.into();
        }
        let base = name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
        let base = if base.is_empty() { name } else { base };
        (2..).map(|n| format!("{} {n}", base.chars().take(NAME - 6).collect::<String>())).find(|n| self.id_of(n).is_none()).unwrap_or_default()
    }

    /// Why a sheet cannot have this name.
    pub fn name_fault(&self, i: usize, name: &str) -> Option<&'static str> {
        match () {
            () if name.trim().is_empty() => Some("Type a name."),
            () if name.chars().count() > NAME => Some("The name is too long."),
            () if name.contains(is_forbidden) || name.starts_with('\'') || name.ends_with('\'') => Some("A name cannot have : \\ / ? * [ ] in it."),
            () if self.sheets.iter().enumerate().any(|(k, s)| k != i && s.name.to_lowercase() == name.trim().to_lowercase()) => {
                Some("Another sheet has this name.")
            }
            () => None,
        }
    }

    pub fn count(&self) -> usize {
        self.sheets.iter().map(|s| s.count()).sum()
    }

    /// Runs `change` over all formulas and keeps those that are different.
    pub fn each_formula(&mut self, change: &dyn Fn(u32, &Expr) -> Expr) {
        for sheet in &mut self.sheets {
            let id = sheet.id;
            let new: Vec<_> = sheet
                .cells(Area::all())
                .filter_map(|(p, c)| c.input.expr().map(|e| (p, e, change(id, e))))
                .filter(|(_, old, new)| *old != new)
                .map(|(p, _, e)| (p, e))
                .collect();
            if !new.is_empty() {
                let sheet = Arc::make_mut(sheet);
                for (p, e) in new {
                    sheet.set(p, Formula::of(e));
                }
            }
        }
    }

    /// Inserts or removes rows or columns, and all formulas follow.
    pub fn shift(&mut self, by: Shift) -> Result<(), &'static str> {
        let Some(i) = self.sheets.iter().position(|s| s.id == by.sheet) else { return Ok(()) };
        let used = self.sheets[i].used().to;
        if by.count > 0 && by.moved(if by.rows { used.row } else { used.col }).is_none() {
            return Err("There is no room for more cells.");
        }
        self.sheet(i).shift(&by);
        self.each_formula(&|own, e| e.shifted(own, &by));
        Ok(())
    }

    /// What a cell gets when this is typed into it, and the format that belongs to it.
    pub fn typed(&self, text: &str, style: &Style, s: Speaks) -> Result<(Input, Option<Format>), Wrong> {
        if let Some(rest) = text.strip_prefix('\'') {
            return Ok((Input::Value(rest.into()), None));
        }
        if style.format.kind == Kind::Text && !text.is_empty() {
            return Ok((Input::Value(text.into()), None));
        }
        if formula::is_formula(text) {
            return formula::parse(&text[1..], self).map(|e| (Formula::of(e), None));
        }
        Ok(match format::read(text, s) {
            _ if is_code(text) => (Input::Value(text.into()), None),
            (Value::Empty, _) => (Input::Empty, None),
            (v, f) => (Input::Value(v), f),
        })
    }

    /// The text to edit in a cell. Typed again it gives the same.
    pub fn text(&self, input: &Input, style: &Style, s: Speaks) -> String {
        match input {
            Input::Empty => String::new(),
            Input::Formula(f) => format!("={}", f.expr.as_ref().map_or_else(|| f.text.clone(), |e| e.text(self, false))),
            Input::Value(Value::Text(t)) => {
                let same = style.format.kind == Kind::Text
                    || (!formula::is_formula(t) && !t.starts_with('\'') && (is_code(t) || matches!(format::read(t, s).0, Value::Text(_))));
                if same { t.to_string() } else { format!("'{t}") }
            }
            Input::Value(v @ Value::Number(n)) => {
                // A date is edited as a date, when nothing of it is lost.
                let shown = match style.format.kind {
                    Kind::Date | Kind::LongDate => Format::new(Kind::Date, 0).show(v, 15, s),
                    Kind::Time | Kind::DateTime => format::by_code(v, if style.format.kind == Kind::Time { "hh:mm:ss" } else { "d/m/yyyy hh:mm:ss" }, s),
                    Kind::Percent => format::general(n * 100.0, 15) + "%",
                    _ => return format::general(*n, 17),
                };
                let again = format::read(&shown, s).0;
                if matches!(again, Value::Number(m) if (m - n).abs() < 1e-9) { shown } else { format::general(*n, 17) }
            }
            Input::Value(v) => v.plain(),
        }
    }

    /// The format that a formula has when nobody chose one: a sum of baht is baht.
    pub fn natural(&self, sheet: u32, e: &Expr) -> Option<Format> {
        let of =
            |s: &Option<u32>, p: Place| self.by_id(s.unwrap_or(sheet)).map(|s| s.style(p).format).filter(|f| !matches!(f.kind, Kind::General | Kind::Text));
        match e {
            Expr::Cell(s, r) => of(s, r.place),
            Expr::Area(s, a, _) => of(s, a.place),
            Expr::Minus(e) | Expr::Plus(e) | Expr::Brackets(e) => self.natural(sheet, e),
            Expr::Pair(..) => {
                use formula::Sign;
                let (mut rest, mut left) = (Vec::new(), e);
                while let Expr::Pair(sign, two) = left {
                    rest.push((*sign, &two[1]));
                    left = &two[0];
                }
                let mut a = self.natural(sheet, left);
                for (sign, right) in rest.into_iter().rev() {
                    let b = self.natural(sheet, right);
                    let is_date = |f: Option<Format>| f.is_some_and(|f| f.kind.is_date());
                    a = match sign {
                        // The time between two days is no day.
                        Sign::Subtract if is_date(a) && is_date(b) => None,
                        Sign::Add | Sign::Subtract => a.or(b),
                        Sign::Multiply => [a, b].into_iter().flatten().find(|f| f.kind == Kind::Baht),
                        Sign::Divide => a.filter(|f| f.kind == Kind::Baht && b.is_none()),
                        _ => None,
                    };
                }
                a
            }
            Expr::Call(f, args) => match f.name {
                "TODAY" | "DATE" | "EDATE" | "EOMONTH" | "WORKDAY" => Some(Format::new(Kind::Date, 0)),
                "NOW" => Some(Format::new(Kind::DateTime, 0)),
                "TIME" => Some(Format::new(Kind::Time, 0)),
                "SUM" | "MIN" | "MAX" | "AVERAGE" | "MEDIAN" | "LARGE" | "SMALL" | "ABS" | "ROUND" | "SUMIFS" | "MAXIFS" | "MINIFS" | "INDEX" => {
                    args.first().and_then(|a| self.natural(sheet, a))
                }
                "SUMIF" | "AVERAGEIF" => args.get(2).or(args.first()).and_then(|a| self.natural(sheet, a)),
                "IF" => args.get(1).and_then(|a| self.natural(sheet, a)),
                _ => None,
            },
            _ => None,
        }
    }

    /// Writes something typed into a cell, with its format.
    pub fn write(&mut self, i: usize, p: Place, text: &str, s: Speaks) -> Result<(), Wrong> {
        let mut style = self.sheets[i].style(p);
        let (input, format) = self.typed(text, &style, s)?;
        if style.format.kind == Kind::General {
            let natural = || input.expr().and_then(|e| self.natural(self.sheets[i].id, e));
            style.format = format.or_else(natural).unwrap_or(style.format);
        }
        self.sheet(i).put(p, Cell { input, style });
        Ok(())
    }
}

/// Whether digits are a telephone number or the like, and no number: they begin with a zero, or
/// they are more than a number keeps.
fn is_code(t: &str) -> bool {
    t.len() > 1 && t.bytes().all(|b| b.is_ascii_digit()) && (t.starts_with('0') || t.len() > 15)
}

fn is_forbidden(c: char) -> bool {
    matches!(c, ':' | '\\' | '/' | '?' | '*' | '[' | ']' | '!') || c.is_control()
}

/// The value of a cell that no calculation changes.
pub fn constant(input: &Input) -> Option<Value> {
    match input {
        Input::Empty => Some(Value::Empty),
        Input::Value(v) => Some(v.clone()),
        Input::Formula(f) if f.is_calculated() => None,
        Input::Formula(f) => Some(f.cached.clone().unwrap_or(Fault::Name.into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Speaks = Speaks { thai: false, era: false };

    fn place(t: &str) -> Place {
        Place::parse(t).expect("a place")
    }

    fn area(t: &str) -> Area {
        Area::parse(t).expect("an area")
    }

    fn book(cells: &[(&str, &str)]) -> Book {
        let mut b = Book::new("Sheet 1");
        for (p, t) in cells {
            b.write(0, place(p), t, S).expect("a cell");
        }
        b
    }

    fn text(b: &Book, p: &str) -> String {
        b.text(b.sheets[0].input(place(p)), &b.sheets[0].style(place(p)), S)
    }

    #[test]
    fn cells_are_kept_in_order() {
        let mut b = book(&[("B300", "3"), ("A2", "1"), ("B1", "2"), ("A2", "x"), ("C9", "y"), ("C9", "")]);
        let all = |b: &Book, a: &str| b.sheets[0].cells(area(a)).map(|(p, _)| p.name()).collect::<Vec<_>>();
        assert_eq!((all(&b, "A:XFD"), all(&b, "A1:C299"), b.count()), (vec!["A2".into(), "B1".into(), "B300".into()], vec!["A2".into(), "B1".into()], 3));
        assert_eq!(b.sheets[0].used().name(), "A1:B300");
        let before = b.clone();
        b.sheet(0).set(place("A2"), Input::Empty);
        assert_eq!((b.count(), before.count(), text(&before, "A2").as_str()), (2, 3, "x"), "a copy stays as it was");
    }

    #[test]
    fn what_is_typed_comes_back() {
        for t in [
            "12",
            "-1.5",
            "abc",
            "24/12/2026",
            "12.5%",
            "'12",
            "'=A1",
            "''a",
            "=SUM(A1:B2)",
            "TRUE",
            "0812345678",
            "12345678901234567890",
            "24/12/2026 06:30:00",
            "0.1",
            "1E+30",
            "#N/A",
            "  x",
        ] {
            assert_eq!(text(&book(&[("C3", t)]), "C3"), t);
        }
        assert_eq!(text(&book(&[("C3", "฿1,200.50")]), "C3"), "1200.5");
        assert!(Book::new("a").write(0, place("A1"), "=1+", S).is_err());
        let mut b = book(&[]);
        b.sheet(0).restyle(area("A1"), &|s| s.format.kind = Kind::Text).expect("room");
        b.write(0, place("A1"), "=0812", S).expect("a text");
        assert_eq!((text(&b, "A1").as_str(), b.sheets[0].input(place("A1"))), ("=0812", &Input::Value("=0812".into())));
    }

    #[test]
    fn formulas_get_a_format() {
        let b = book(&[
            ("A1", "฿10"),
            ("A2", "24/12/2026"),
            ("A3", "1/12/2026"),
            ("B1", "=SUM(A1:A1)"),
            ("B2", "=A2+7"),
            ("B3", "=A2-A3"),
            ("B4", "=TODAY()"),
            ("B5", "=A1*2"),
            ("B6", "=1+A1+3"),
        ]);
        let kind = |p: &str| b.sheets[0].style(place(p)).format.kind;
        assert_eq!(["B1", "B2", "B3", "B4", "B5", "B6"].map(kind), [Kind::Baht, Kind::Date, Kind::General, Kind::Date, Kind::Baht, Kind::Baht]);
    }

    #[test]
    fn looks_of_rows_and_columns() {
        let mut b = book(&[("B2", "x")]);
        let s = b.sheet(0);
        s.restyle(area("2:2"), &|s| s.italic = true).expect("room");
        s.restyle(area("B:B"), &|s| s.bold = true).expect("room");
        let looks = |s: &Sheet, p: &str| (s.style(place(p)).bold, s.style(place(p)).italic);
        assert_eq!(["A1", "B9", "C2", "B2"].map(|p| looks(s, p)), [(false, false), (true, false), (false, true), (true, true)]);
        s.restyle(Area::all(), &|s| s.bold = false).expect("room");
        assert_eq!(["A1", "B9", "C2", "B2"].map(|p| looks(s, p)), [(false, false), (false, false), (false, true), (false, true)]);
        assert!(s.count() <= 2, "nothing is stored for each cell");
        assert_eq!(s.restyle(area("A1:ZZ9999"), &|s| s.bold = true), Err(TooMany));
        // Rows across a column that has a look.
        let mut b = book(&[]);
        let s = b.sheet(0);
        s.restyle(area("B:B"), &|s| s.bold = true).expect("room");
        s.restyle(area("2:2"), &|s| s.italic = true).expect("room");
        assert_eq!(["B2", "C2", "B3"].map(|p| looks(s, p)), [(true, true), (false, true), (true, false)]);
    }

    #[test]
    fn sizes_are_measured() {
        let mut s = Sheet::new(0, "a");
        s.widths.insert(1, 200.0);
        s.widths.insert(3, 20.0);
        assert_eq!((s.left(0), s.left(2), s.left(4)), (0.0, 296.0, 412.0));
        for col in [0, 1, 2, 3, 4, 100, COLUMNS - 1] {
            assert_eq!((s.column_at(s.left(col)), s.column_at(s.left(col) + f64::from(s.width(col)) - 0.5)), (col, col));
        }
        assert_eq!((s.column_at(-5.0), s.column_at(1e12), s.row_at(f64::from(ROWS) * f64::from(HEIGHT))), (0, COLUMNS - 1, ROWS - 1));
    }

    #[test]
    fn rows_are_inserted_and_removed() {
        let mut b = book(&[("A1", "1"), ("A3", "3"), ("A700", "7"), ("B1", "=SUM(A1:A3)"), ("B3", "=A3")]);
        b.sheet(0).heights.insert(2, 50.0);
        b.shift(Shift { sheet: 0, rows: true, at: 1, count: 2 }).expect("room");
        assert_eq!((text(&b, "A5").as_str(), text(&b, "A702").as_str(), text(&b, "B1").as_str(), text(&b, "B5").as_str()), ("3", "7", "=SUM(A1:A5)", "=A5"));
        assert_eq!((b.sheets[0].height(4), b.sheets[0].count()), (50.0, 5));
        b.shift(Shift { sheet: 0, rows: true, at: 1, count: -4 }).expect("room");
        assert_eq!((text(&b, "B1").as_str(), text(&b, "A698").as_str(), b.sheets[0].count()), ("=SUM(A1:A1)", "7", 3));
        b.shift(Shift { sheet: 0, rows: false, at: 0, count: 1 }).expect("room");
        assert_eq!(text(&b, "C1"), "=SUM(B1:B1)");
        b.write(0, at(ROWS - 1, 0), "end", S).expect("a cell");
        assert!(b.shift(Shift { sheet: 0, rows: true, at: 5, count: 1 }).is_err());
    }

    #[test]
    fn sheets_have_names() {
        let mut b = Book::new("Sheet 1");
        b.add("Sheet 1", 1);
        b.duplicate(0);
        assert_eq!(b.sheets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Sheet 1", "Sheet 3", "Sheet 2"]);
        b.write(0, at(0, 0), "='Sheet 2'!A1+1", S).expect("a formula");
        b.sheet(2).name = "ข้อมูล".into();
        assert_eq!(text(&b, "A1"), "=ข้อมูล!A1+1");
        b.sheets.remove(2);
        assert_eq!(text(&b, "A1"), "=#REF!+1");
        assert!(
            b.name_fault(0, "sheet 3").is_some() && b.name_fault(0, "a/b").is_some() && b.name_fault(0, " ").is_some() && b.name_fault(0, "SHEET 1").is_none()
        );
        assert_eq!(b.free_name("a:b[c]?"), "abc");
    }
}
