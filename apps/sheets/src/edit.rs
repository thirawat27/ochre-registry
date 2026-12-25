//! What can be done with many cells at once: copy, move, fill, sort, find.

use crate::book::{Book, CELLS, Cell, Formula, Input, Sheet};
use crate::calc::Calc;
use crate::csv;
use crate::format::{Kind, Speaks};
use crate::place::{Area, Place, at};
use crate::value::Value;

pub const NO_ROOM: &str = "There is no room for more cells.";

type Done<T> = Result<T, &'static str>;

/// Cells that were copied or cut, with the book as it was then.
pub struct Clip {
    book: Book,
    pub sheet: u32,
    pub area: Area,
    pub cut: bool,
    /// What other programs get. When the clipboard has another text, somebody else copied.
    pub text: String,
}

impl Clip {
    pub fn new(book: &Book, calc: &Calc, i: usize, area: Area, cut: bool, s: Speaks) -> Self {
        let sheet = &book.sheets[i];
        let used = area.common(&sheet.used()).unwrap_or(Area::one(area.from));
        let text = csv::write(sheet, calc, Area { from: area.from, to: used.to }, '\t', s);
        Self { book: book.clone(), sheet: sheet.id, area, cut, text }
    }

    /// The same with values in place of formulas.
    pub fn values(&self) -> Self {
        let (mut book, mut calc) = (self.book.clone(), Calc::default());
        calc.update(&self.book, crate::format::now(), Speaks::now());
        if let Some(i) = book.sheets.iter().position(|s| s.id == self.sheet) {
            let all: Vec<Place> = book.sheets[i].cells(self.area).filter(|(_, c)| matches!(c.input, Input::Formula(_))).map(|(p, _)| p).collect();
            for p in all {
                let v = calc.value(&book.sheets[i], p);
                book.sheet(i).set(p, if v.is_empty() { Input::Empty } else { Input::Value(v) });
            }
        }
        Self { book, cut: false, text: self.text.clone(), ..*self }
    }

    /// Puts the cells into an area, as often as they fit into it. Answers what they fill.
    pub fn paste(&self, book: &mut Book, i: usize, to: Area) -> Done<Area> {
        let Some(source) = self.book.by_id(self.sheet) else { return Err("The copied cells are gone.") };
        let (rows, cols) = (self.area.rows(), self.area.columns());
        let to = if self.area.is_columns() { Area { from: at(0, to.from.col), ..to } } else { to };
        let to = if self.area.is_rows() { Area { from: at(to.from.row, 0), ..to } } else { to };
        if self.cut {
            return self.move_to(book, i, to.from);
        }
        let times = |have: u32, one: u32| if have.is_multiple_of(one) { have / one } else { 1 };
        let (down, right) = (times(to.rows(), rows), times(to.columns(), cols));
        let cells: Vec<(Place, &Cell)> = source.cells(self.area).collect();
        let all = Area { from: to.from, to: to.from.pushed(i64::from(rows * down) - 1, i64::from(cols * right) - 1) };
        let repeats = u64::from(down) * u64::from(right);
        if cells.len() as u64 * repeats > (CELLS - book.count().min(CELLS)) as u64 {
            return Err(NO_ROOM);
        }
        clear(book, i, all, true);
        let sheet = book.sheet(i);
        if self.area.is_columns() {
            for c in 0..cols {
                let (from, to) = (self.area.from.col + c, to.from.col + c);
                copy_entry(&source.widths, &mut sheet.widths, from, to);
                copy_entry(&source.columns, &mut sheet.columns, from, to);
            }
        }
        for d in 0..down {
            for r in 0..right {
                let (dr, dc) =
                    (i64::from(to.from.row + d * rows) - i64::from(self.area.from.row), i64::from(to.from.col + r * cols) - i64::from(self.area.from.col));
                for (p, c) in &cells {
                    if let Some(p) = p.moved(dr, dc) {
                        sheet.put(p, Cell { input: c.input.with(|e| e.copied(dr, dc)), style: c.style });
                    }
                }
            }
        }
        Ok(all)
    }

    /// Moves the cells, and all formulas follow them.
    fn move_to(&self, book: &mut Book, i: usize, to: Place) -> Done<Area> {
        let Some(from) = book.sheets.iter().position(|s| s.id == self.sheet) else { return Err("The copied cells are gone.") };
        let (dr, dc) = (i64::from(to.row) - i64::from(self.area.from.row), i64::from(to.col) - i64::from(self.area.from.col));
        let Some(end) = self.area.to.moved(dr, dc) else { return Err(NO_ROOM) };
        let new = Area { from: to, to: end };
        let cells: Vec<(Place, Cell)> = book.sheets[from].cells(self.area).map(|(p, c)| (p, c.clone())).collect();
        clear(book, from, self.area, true);
        clear(book, i, new, true);
        let (now, moved, there) = (book.sheets[i].id, (self.sheet, &self.area), (book.sheets[i].id, dr, dc));
        book.each_formula(&|own, e| e.followed((own, own), moved, there));
        let sheet = book.sheet(i);
        for (p, c) in cells {
            if let Some(p) = p.moved(dr, dc) {
                sheet.put(p, Cell { input: c.input.with(|e| e.followed((self.sheet, now), moved, there)), style: c.style });
            }
        }
        Ok(new)
    }
}

fn copy_entry<T: Copy>(from: &std::collections::BTreeMap<u32, T>, to: &mut std::collections::BTreeMap<u32, T>, a: u32, b: u32) {
    match from.get(&a) {
        Some(v) => _ = to.insert(b, *v),
        None => _ = to.remove(&b),
    }
}

/// Empties cells. Their look stays unless `looks` is set.
pub fn clear(book: &mut Book, i: usize, area: Area, looks: bool) {
    let places: Vec<Place> = book.sheets[i].cells(area).filter(|(_, c)| looks || !c.input.is_empty()).map(|(p, _)| p).collect();
    if places.is_empty() {
        return;
    }
    let sheet = book.sheet(i);
    for p in places {
        let mut style = sheet.style(p);
        if looks {
            style = sheet.rows.get(&p.row).or(sheet.columns.get(&p.col)).copied().unwrap_or(sheet.base);
        }
        sheet.put(p, Cell { input: Input::Empty, style });
    }
}

/// How a row of values goes on: `1, 2` with 3, `Monday` with Tuesday, `Week 1` with Week 2.
fn next(values: &[&Cell], step: usize) -> Option<Input> {
    let n = values.len();
    let number = |c: &Cell| if let Input::Value(Value::Number(n)) = c.input { Some(n) } else { None };
    if let Some(all) = values.iter().map(|c| number(c)).collect::<Option<Vec<f64>>>() {
        let by = match n {
            0 => return None,
            1 if matches!(values[0].style.format.kind, Kind::Date | Kind::LongDate) => 1.0,
            1 => return None,
            _ => all[1] - all[0],
        };
        let even = all.windows(2).all(|w| (w[1] - w[0] - by).abs() <= by.abs().max(1e-12) * 1e-9);
        let value = all[0] + by * step as f64;
        return even.then(|| Input::Value(crate::format::general(value, 15).parse().unwrap_or(value).into()));
    }
    let Input::Value(Value::Text(last)) = &values[n - 1].input else { return None };
    if n == 1 {
        for list in LISTS {
            if let Some(i) = list.iter().position(|d| d.eq_ignore_ascii_case(last)) {
                return Some(Input::Value(list[(i + step) % list.len()].into()));
            }
        }
        let head = last.trim_end_matches(|c: char| c.is_ascii_digit());
        let digits = &last[head.len()..];
        // Only a short number behind some words, and not that of a telephone.
        if !head.is_empty() && !digits.is_empty() && digits.len() < 6 {
            let width = digits.len();
            return Some(Input::Value(format!("{head}{:0width$}", digits.parse::<usize>().ok()? + step).into()));
        }
    }
    None
}

const LISTS: [&[&str]; 8] = [
    &["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"],
    &["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
    &["จันทร์", "อังคาร", "พุธ", "พฤหัสบดี", "ศุกร์", "เสาร์", "อาทิตย์"],
    &["วันจันทร์", "วันอังคาร", "วันพุธ", "วันพฤหัสบดี", "วันศุกร์", "วันเสาร์", "วันอาทิตย์"],
    &["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
    &["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
    &["มกราคม", "กุมภาพันธ์", "มีนาคม", "เมษายน", "พฤษภาคม", "มิถุนายน", "กรกฎาคม", "สิงหาคม", "กันยายน", "ตุลาคม", "พฤศจิกายน", "ธันวาคม"],
    &["ม.ค.", "ก.พ.", "มี.ค.", "เม.ย.", "พ.ค.", "มิ.ย.", "ก.ค.", "ส.ค.", "ก.ย.", "ต.ค.", "พ.ย.", "ธ.ค."],
];

/// Continues the cells of `from` down or to the right, until `to` is full.
pub fn fill(book: &mut Book, i: usize, from: Area, to: Area) -> Done<()> {
    let down = to.to.row > from.to.row;
    let end = if down { at(to.to.row, from.to.col) } else { at(from.to.row, to.to.col) };
    let old = book.sheets[i].clone();
    let lines = if down { from.from.col..=from.to.col } else { from.from.row..=from.to.row };
    let more = if down { end.row - from.to.row } else { end.col - from.to.col };
    if u64::from(more) * (u64::from(*lines.end() - *lines.start()) + 1) > (CELLS - book.count().min(CELLS)) as u64 {
        return Err(NO_ROOM);
    }
    let len = if down { from.rows() } else { from.columns() };
    let sheet = book.sheet(i);
    for line in lines {
        let place = |k: u32| if down { at(from.from.row + k, line) } else { at(line, from.from.col + k) };
        let cells: Vec<Cell> =
            (0..len.min(10_000)).map(|k| old.cell(place(k)).cloned().unwrap_or_else(|| Cell { input: Input::Empty, style: old.style(place(k)) })).collect();
        let all: Vec<&Cell> = cells.iter().collect();
        for k in len..len + more {
            let (p, same) = (place(k), k as usize % cells.len());
            let source = place(same as u32);
            let input = next(&all, k as usize)
                .unwrap_or_else(|| cells[same].input.with(|e| e.copied(i64::from(p.row) - i64::from(source.row), i64::from(p.col) - i64::from(source.col))));
            sheet.put(p, Cell { input, style: cells[same].style });
        }
    }
    Ok(())
}

/// The cells around a place that belong together: up to rows and columns that are empty.
pub fn table(sheet: &Sheet, p: Place) -> Area {
    let used = sheet.used();
    let mut a = Area::one(p);
    let filled = |a: Area| sheet.cells(a).any(|(_, c)| !c.input.is_empty());
    loop {
        let wide = Area { from: a.from.pushed(-1, -1), to: at((a.to.row + 1).min(used.to.row.max(p.row)), (a.to.col + 1).min(used.to.col.max(p.col))) };
        let mut new = a;
        if wide.from.row < a.from.row && filled(Area { from: wide.from, to: at(wide.from.row, wide.to.col) }) {
            new.from.row = wide.from.row;
        }
        if wide.to.row > a.to.row && filled(Area { from: at(wide.to.row, wide.from.col), to: wide.to }) {
            new.to.row = wide.to.row;
        }
        if wide.from.col < a.from.col && filled(Area { from: wide.from, to: at(wide.to.row, wide.from.col) }) {
            new.from.col = wide.from.col;
        }
        if wide.to.col > a.to.col && filled(Area { from: at(wide.from.row, wide.to.col), to: wide.to }) {
            new.to.col = wide.to.col;
        }
        if new == a {
            return a;
        }
        a = new;
    }
}

/// Whether the first row of a table says what stands below it.
pub fn has_header(sheet: &Sheet, calc: &Calc, a: Area) -> bool {
    let kinds = |row: u32| (a.from.col..=a.to.col).map(move |c| calc.value(sheet, at(row, c)));
    a.rows() > 1
        && kinds(a.from.row).all(|v| matches!(v, Value::Text(_)))
        && (sheet.style(a.from).bold != sheet.style(at(a.from.row + 1, a.from.col)).bold
            || kinds(a.from.row + 1).any(|v| !matches!(v, Value::Text(_) | Value::Empty)))
}

/// Sorts the rows of an area by the values in a column. What is empty comes last.
pub fn sort(book: &mut Book, calc: &Calc, i: usize, area: Area, col: u32, falling: bool, header: bool) {
    let sheet = book.sheets[i].clone();
    let Some(mut a) = area.common(&Area { to: at(sheet.used().to.row.max(area.from.row), area.to.col), ..area }) else { return };
    if header {
        if a.rows() < 2 {
            return;
        }
        a.from.row += 1;
    }
    let mut rows: Vec<(u32, Value)> = (a.from.row..=a.to.row).map(|r| (r, calc.value(&sheet, at(r, col)))).collect();
    rows.sort_by(|(_, x), (_, y)| match (x.is_empty(), y.is_empty()) {
        (false, false) if falling => y.order(x),
        _ => x.order(y),
    });
    let mut places = std::collections::HashMap::new();
    for (k, (old, _)) in rows.iter().enumerate() {
        places.insert(*old, a.from.row + k as u32);
    }
    let cells: Vec<(Place, Cell)> = sheet.cells(a).map(|(p, c)| (p, c.clone())).collect();
    clear(book, i, a, true);
    let target = book.sheet(i);
    for (p, c) in cells {
        let row = places[&p.row];
        let by = i64::from(row) - i64::from(p.row);
        target.put(at(row, p.col), Cell { input: if by == 0 { c.input } else { c.input.with(|e| e.copied(by, 0)) }, style: c.style });
    }
}

/// All cells in which a text can be seen or stands in the formula, row by row.
pub fn find(book: &Book, calc: &Calc, i: usize, wanted: &str, s: Speaks) -> Vec<Place> {
    let wanted = wanted.to_lowercase();
    if wanted.is_empty() {
        return Vec::new();
    }
    let sheet = &book.sheets[i];
    let has = |p: Place, c: &Cell| {
        c.style.format.show(&calc.value(sheet, p), 15, s).to_lowercase().contains(&wanted)
            || !c.input.is_empty() && book.text(&c.input, &c.style, s).to_lowercase().contains(&wanted)
    };
    let mut all: Vec<Place> = sheet.cells(Area::all()).filter(|(p, c)| has(*p, c)).map(|(p, _)| p).take(100_000).collect();
    all.sort_unstable();
    all
}

/// What can be said about chosen cells at a glance.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sums {
    pub filled: usize,
    pub numbers: usize,
    pub sum: f64,
    pub least: f64,
    pub most: f64,
}

pub fn sums(sheet: &Sheet, calc: &Calc, area: Area) -> Sums {
    let mut s = Sums { least: f64::MAX, most: f64::MIN, ..Sums::default() };
    calc.each(sheet.id, area, &mut |_, v| {
        s.filled += 1;
        if let Value::Number(n) = v {
            (s.numbers, s.sum, s.least, s.most) = (s.numbers + 1, s.sum + n, s.least.min(*n), s.most.max(*n));
        }
        true
    });
    s
}

/// The numbers above or left of a cell that a sum there is most likely meant for.
pub fn before(sheet: &Sheet, calc: &Calc, p: Place) -> Option<Area> {
    let is_number = |p: Place| matches!(calc.value(sheet, p), Value::Number(_));
    let run = |rows: i64, cols: i64| {
        let mut from = p;
        while let Some(q) = from.moved(rows, cols).filter(|q| is_number(*q)) {
            from = q;
        }
        (from != p).then(|| Area::new(from, p.pushed(rows, cols)))
    };
    run(-1, 0).or_else(|| run(0, -1))
}

/// A sum of an area as an input.
pub fn sum_of(book: &Book, a: Area) -> Option<Input> {
    crate::formula::parse(&format!("SUM({})", a.name()), book).ok().map(Formula::of)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Speaks = Speaks { thai: false, era: false };

    fn a(t: &str) -> Area {
        Area::parse(t).expect("an area")
    }

    fn book(rows: &[&str]) -> Book {
        let mut b = Book::new("One");
        csv::paste(&mut b, 0, Place::default(), &rows.join("\n").replace('|', "\t"), S).expect("room");
        b
    }

    fn calc(b: &Book) -> Calc {
        let mut c = Calc::default();
        c.update(b, 0.0, S);
        c
    }

    /// The inputs of an area.
    fn told(b: &Book, i: usize, area: &str) -> String {
        let area = a(area);
        let s = &b.sheets[i];
        let row = |r| (area.from.col..=area.to.col).map(|c| b.text(s.input(at(r, c)), &s.style(at(r, c)), S)).collect::<Vec<_>>().join("|");
        (area.from.row..=area.to.row).map(row).collect::<Vec<_>>().join("\n")
    }

    fn clip(b: &Book, area: &str, cut: bool) -> Clip {
        Clip::new(b, &calc(b), 0, a(area), cut, S)
    }

    #[test]
    fn copies_repeat_and_move_references() {
        let mut b = book(&["1|=A1*$A$1", "2"]);
        let c = clip(&b, "B1", false);
        assert_eq!((c.paste(&mut b, 0, a("B2:B4")).map(|a| a.name()), told(&b, 0, "B2:B4")), (Ok("B2:B4".into()), "=A2*$A$1\n=A3*$A$1\n=A4*$A$1".into()));
        let c = clip(&b, "A1:B2", false);
        assert_eq!(c.text, "1\t1\n2\t2\n");
        assert_eq!(c.paste(&mut b, 0, a("D1:D3")).map(|a| a.name()), Ok("D1:E2".into()), "it does not fit in threes");
        assert_eq!(told(&b, 0, "D1:E2"), "1|=D1*$A$1\n2|=D2*$A$1");
        let whole = clip(&b, "A:A", false);
        assert_eq!(whole.paste(&mut b, 0, a("H5")).map(|a| a.name()), Ok("H:H".into()));
        assert_eq!(told(&b, 0, "H1:H2"), "1\n2");
    }

    #[test]
    fn cut_cells_take_formulas_along() {
        let mut b = book(&["1|=A1+1|=SUM(A1:B1)", "|x"]);
        b.add("Two", 1);
        clip(&b, "A1:B1", true).paste(&mut b, 0, a("A3")).expect("room");
        assert_eq!(told(&b, 0, "A1:C3"), "||=SUM(A3:B3)\n|x|\n1|=A3+1|");
        clip(&b, "A3:B3", true).paste(&mut b, 1, a("A1")).expect("room");
        assert_eq!((told(&b, 0, "C1"), told(&b, 1, "A1:B1")), ("=SUM(Two!A1:B1)".into(), "1|=A1+1".into()));
        // Over itself.
        let mut b = book(&["1", "2", "3"]);
        clip(&b, "A1:A2", true).paste(&mut b, 0, a("A2")).expect("room");
        assert_eq!(told(&b, 0, "A1:A3"), "\n1\n2");
    }

    #[test]
    fn rows_go_on() {
        let mut b = book(&["1|1|Mon|Week 09|=A1*2|24/12/2026|x|0812345678", "3|1"]);
        fill(&mut b, 0, a("A1:B2"), a("A1:B4")).expect("room");
        assert_eq!(told(&b, 0, "A3:B4"), "5|1\n7|1");
        fill(&mut b, 0, a("C1:H1"), a("C1:H3")).expect("room");
        assert_eq!(told(&b, 0, "C2:H3"), "Tue|Week 10|=A2*2|25/12/2026|x|0812345678\nWed|Week 11|=A3*2|26/12/2026|x|0812345678");
        let mut b = book(&["0.1|0.2"]);
        fill(&mut b, 0, a("A1:B1"), a("A1:D1")).expect("room");
        assert_eq!(told(&b, 0, "A1:D1"), "0.1|0.2|0.3|0.4");
        assert_eq!(fill(&mut b, 0, a("A1:B1"), a("A1:B1048576")), Err(NO_ROOM));
    }

    #[test]
    fn tables_are_sorted() {
        let mut b = book(&["Name|Count|Twice", "pear|3|=B2*2", "Apple|10|=B3*2", "|1|=B4*2", "fig|2|=B5*2", "", "far"]);
        let t = table(&b.sheets[0], at(2, 1));
        assert_eq!(t.name(), "A1:C5");
        assert!(has_header(&b.sheets[0], &calc(&b), t) && !has_header(&b.sheets[0], &calc(&b), a("A2:C5")));
        let c = calc(&b);
        sort(&mut b, &c, 0, t, 1, true, true);
        assert_eq!(told(&b, 0, "A1:C7"), "Name|Count|Twice\nApple|10|=B2*2\npear|3|=B3*2\nfig|2|=B4*2\n|1|=B5*2\n||\nfar||");
        let c = calc(&b);
        sort(&mut b, &c, 0, a("A2:C5"), 0, true, false);
        assert_eq!(told(&b, 0, "A2:A5"), "pear\nfig\nApple\n", "what is empty stays at the end");
        let c = calc(&b);
        sort(&mut b, &c, 0, a("B:B"), 1, false, true);
        assert_eq!(told(&b, 0, "B1:B6"), "Count\n1\n2\n3\n10\n");
    }

    #[test]
    fn texts_are_found() {
        let b = book(&["Mango|=1+1", "|mango juice", "24/12/2026"]);
        let of = |t: &str| find(&b, &calc(&b), 0, t, S).iter().map(|p| p.name()).collect::<Vec<_>>();
        assert_eq!((of("MANGO"), of("1+1"), of("2"), of("")), (vec!["A1".into(), "B2".into()], vec!["B1".into()], vec!["B1".into(), "A3".into()], vec![]));
    }

    #[test]
    fn sums_at_a_glance() {
        let b = book(&["1|x", "2.5|", "=A1+A2"]);
        let c = calc(&b);
        let s = sums(&b.sheets[0], &c, a("A:B"));
        assert_eq!((s.filled, s.numbers, s.sum, s.least, s.most), (4, 3, 7.0, 1.0, 3.5));
        assert_eq!(before(&b.sheets[0], &c, at(3, 0)).map(|a| a.name()).as_deref(), Some("A1:A3"));
        assert_eq!((before(&b.sheets[0], &c, at(1, 1)).map(|a| a.name()).as_deref(), before(&b.sheets[0], &c, at(8, 8))), (Some("A2"), None));
    }

    #[test]
    fn clearing_keeps_the_look() {
        let mut b = book(&["1|2"]);
        b.sheet(0).restyle(a("A1:B1"), &|s| s.bold = true).expect("room");
        clear(&mut b, 0, a("A1"), false);
        clear(&mut b, 0, a("B1"), true);
        assert_eq!((b.sheets[0].style(at(0, 0)).bold, b.sheets[0].style(at(0, 1)).bold, b.count()), (true, false, 1));
    }
}
