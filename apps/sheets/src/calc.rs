//! The values of all formulas. Only what depends on a change is calculated again.

use std::cell::Cell as Counter;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use crate::book::{Book, Cell, Formula, Input, Sheet, constant};
use crate::format::Speaks;
use crate::formula::Visited;
use crate::functions::{Source, Work};
use crate::place::{Area, Place, at};
use crate::value::{Fault, Value};

/// How many cells may be read for one change. It is a second or two of work.
const READS: u64 = 50_000_000;
/// How many links between formulas are followed to find their order.
const LINKS: u64 = 30_000_000;

type Key = (u32, Place);

struct Node {
    key: Key,
    formula: Arc<Formula>,
    needs: Vec<(u32, Area)>,
    /// Whether it has another value each time.
    changes: bool,
}

/// How a formula is reached in the order.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Fine,
    Circle,
    TooMuch,
}

#[derive(Default)]
pub struct Calc {
    /// The book as it was at the last calculation.
    book: Option<Book>,
    nodes: Vec<Node>,
    values: Vec<Value>,
    ids: HashMap<Key, u32>,
    /// All formulas so that each comes after those that it needs.
    order: Vec<(u32, State)>,
    seed: Counter<u64>,
}

struct Reader<'a> {
    book: &'a Book,
    calc: &'a Calc,
}

impl Reader<'_> {
    fn of(&self, sheet: u32, p: Place, c: &Cell) -> Value {
        constant(&c.input).unwrap_or_else(|| self.calc.ids.get(&(sheet, p)).map_or(Value::Empty, |i| self.calc.values[*i as usize].clone()))
    }
}

impl Source for Reader<'_> {
    fn value(&self, sheet: u32, at: Place) -> Value {
        let Some(s) = self.book.by_id(sheet) else { return Fault::Reference.into() };
        s.cell(at).map_or(Value::Empty, |c| self.of(sheet, at, c))
    }

    fn each(&self, sheet: u32, area: Area, f: &mut dyn FnMut(Place, &Value) -> bool) {
        let Some(s) = self.book.by_id(sheet) else {
            f(area.from, &Fault::Reference.into());
            return;
        };
        for (p, c) in s.cells(area).filter(|(_, c)| !c.input.is_empty()) {
            let more = match &c.input {
                Input::Value(v) => f(p, v),
                _ => f(p, &self.of(sheet, p, c)),
            };
            if !more {
                return;
            }
        }
    }

    fn used(&self, sheet: u32) -> Area {
        self.book.by_id(sheet).map(|s| s.used()).unwrap_or_default()
    }
}

/// Which cells have another value than before.
#[derive(Default)]
struct Changes {
    rows: BTreeMap<(u32, u32), BTreeSet<u32>>,
    /// Sheets that came or went.
    sheets: BTreeSet<u32>,
}

impl Changes {
    fn add(&mut self, (sheet, p): Key) {
        self.rows.entry((sheet, p.col)).or_default().insert(p.row);
    }

    fn touch(&self, needs: &[(u32, Area)]) -> bool {
        needs.iter().any(|(s, a)| {
            self.sheets.contains(s) || self.rows.range((*s, a.from.col)..=(*s, a.to.col)).any(|(_, rows)| rows.range(a.from.row..=a.to.row).next().is_some())
        })
    }
}

/// What takes a cell, with what it held and what it holds.
type Change<'a> = dyn FnMut(Place, Option<&Input>, Option<&Input>) + 'a;

/// The cells of two states of a sheet that hold something else.
fn different(old: &Sheet, new: &Sheet, f: &mut Change) {
    let keys: BTreeSet<_> = old.tiles().keys().chain(new.tiles().keys()).collect();
    let none = Arc::new(Vec::new());
    for key in keys {
        let (a, b) = (old.tiles().get(key).unwrap_or(&none), new.tiles().get(key).unwrap_or(&none));
        if Arc::ptr_eq(a, b) {
            continue;
        }
        let place = |r: u8| at((key.1 << 8) | u32::from(r), key.0);
        let (mut i, mut k) = (0, 0);
        while i < a.len() || k < b.len() {
            let r = a.get(i).map(|x| x.0).into_iter().chain(b.get(k).map(|x| x.0)).min().unwrap_or_default();
            let x = a.get(i).filter(|x| x.0 == r).map(|x| &x.1.input);
            let y = b.get(k).filter(|y| y.0 == r).map(|y| &y.1.input);
            i += usize::from(x.is_some());
            k += usize::from(y.is_some());
            if x.unwrap_or(&Input::Empty) != y.unwrap_or(&Input::Empty) {
                f(place(r), x, y);
            }
        }
    }
}

fn calculated(i: Option<&Input>) -> Option<&Arc<Formula>> {
    match i {
        Some(Input::Formula(f)) if f.is_calculated() => Some(f),
        _ => None,
    }
}

impl Calc {
    /// The value of a cell of the book that was calculated last.
    pub fn value(&self, sheet: &Sheet, p: Place) -> Value {
        let Some(c) = sheet.cell(p) else { return Value::Empty };
        constant(&c.input).unwrap_or_else(|| self.ids.get(&(sheet.id, p)).map_or(Value::Empty, |i| self.values[*i as usize].clone()))
    }

    /// Runs `f` for the values of an area that are not empty.
    pub fn each(&self, sheet: u32, area: Area, f: &mut dyn FnMut(Place, &Value) -> bool) {
        if let Some(book) = &self.book {
            Reader { book, calc: self }.each(sheet, area, f);
        }
    }

    /// Brings all values up to the book.
    pub fn update(&mut self, book: &Book, now: f64, speaks: Speaks) {
        let mut changes = Changes::default();
        let mut own = BTreeSet::new();
        let (mut gone, mut new) = (Vec::new(), Vec::new());
        let old = self.book.take();
        let blank = Sheet::new(0, "");
        let was = |id: u32| old.as_ref().and_then(|b| b.by_id(id));
        for sheet in &book.sheets {
            let before = was(sheet.id);
            if before.is_some_and(|b| Arc::ptr_eq(b, sheet)) {
                continue;
            }
            if before.is_none() {
                changes.sheets.insert(sheet.id);
            }
            different(before.map_or(&blank, |b| b), sheet, &mut |p, x, y| {
                let key = (sheet.id, p);
                changes.add(key);
                if calculated(x).is_some() {
                    gone.push(key);
                }
                if let Some(f) = calculated(y) {
                    new.push((key, f.clone()));
                    own.insert(key);
                }
            });
        }
        for sheet in old.iter().flat_map(|b| &b.sheets).filter(|s| book.by_id(s.id).is_none()) {
            changes.sheets.insert(sheet.id);
            gone.extend(sheet.cells(Area::all()).filter(|(_, c)| calculated(Some(&c.input)).is_some()).map(|(p, _)| (sheet.id, p)));
        }
        self.book = Some(book.clone());
        if !gone.is_empty() || !new.is_empty() {
            self.replace(&gone, new);
        }
        let (left, seed) = (Counter::new(READS), Counter::new(self.seed.get().wrapping_add(now.to_bits())));
        let order = std::mem::take(&mut self.order);
        for (i, state) in &order {
            let node = &self.nodes[*i as usize];
            if !(*state != State::Fine || node.changes || own.contains(&node.key) || changes.touch(&node.needs)) {
                continue;
            }
            let value = match state {
                State::Fine => {
                    let source = Reader { book, calc: self };
                    let w = Work { source: &source, sheet: node.key.0, at: node.key.1, now, speaks, left: &left, seed: &seed };
                    match node.formula.expr.as_ref().map(|e| w.value(e)) {
                        // A reference to an empty cell shows as zero.
                        Some(Value::Empty) | None => 0.0.into(),
                        Some(v) => v,
                    }
                }
                State::Circle => Fault::Circle.into(),
                State::TooMuch => Fault::TooMuch.into(),
            };
            let key = node.key;
            if self.values[*i as usize] != value {
                self.values[*i as usize] = value;
                changes.add(key);
            }
        }
        (self.order, self.seed) = (order, seed);
    }

    /// Takes formulas out and puts new ones in, and finds the order again.
    fn replace(&mut self, gone: &[Key], new: Vec<(Key, Arc<Formula>)>) {
        for key in gone {
            if let Some(i) = self.ids.remove(key) {
                self.nodes.swap_remove(i as usize);
                self.values.swap_remove(i as usize);
                if let Some(moved) = self.nodes.get(i as usize) {
                    self.ids.insert(moved.key, i);
                }
            }
        }
        for (key, formula) in new {
            let (mut needs, mut changes) = (Vec::new(), false);
            if let Some(e) = &formula.expr {
                e.visit(&mut |v| match v {
                    Visited::Area(s, a) => needs.push((s.unwrap_or(key.0), a)),
                    Visited::Call(f) => changes |= f.changes,
                    Visited::Unknown => {}
                });
            }
            self.ids.insert(key, self.nodes.len() as u32);
            self.nodes.push(Node { key, formula, needs, changes });
            self.values.push(Value::Empty);
        }
        self.sort();
    }

    /// Finds an order in which each formula comes after those that it needs, and the circles among
    /// them. (This is the algorithm of Tarjan, without recursion.)
    fn sort(&mut self) {
        let mut columns: BTreeMap<(u32, u32), Vec<(u32, u32)>> = BTreeMap::new();
        for (i, n) in self.nodes.iter().enumerate() {
            columns.entry((n.key.0, n.key.1.col)).or_default().push((n.key.1.row, i as u32));
        }
        columns.values_mut().for_each(|c| c.sort_unstable());
        // The formulas that one needs, as parts of columns.
        let needed = |i: u32| -> Vec<&[(u32, u32)]> {
            let mut all = Vec::new();
            for (s, a) in &self.nodes[i as usize].needs {
                for (_, c) in columns.range((*s, a.from.col)..=(*s, a.to.col)) {
                    let part = &c[c.partition_point(|x| x.0 < a.from.row)..c.partition_point(|x| x.0 <= a.to.row)];
                    if !part.is_empty() {
                        all.push(part);
                    }
                }
            }
            all
        };
        const NEW: u32 = u32::MAX;
        let n = self.nodes.len();
        let (mut index, mut low, mut waiting) = (vec![NEW; n], vec![0u32; n], vec![false; n]);
        let (mut next, mut links) = (0u32, 0u64);
        let (mut open, mut order): (Vec<u32>, Vec<(u32, State)>) = (Vec::new(), Vec::with_capacity(n));
        for start in 0..n as u32 {
            if index[start as usize] != NEW {
                continue;
            }
            let mut path = vec![(start, needed(start), 0usize, 0usize)];
            (index[start as usize], low[start as usize], waiting[start as usize]) = (next, next, true);
            next += 1;
            open.push(start);
            while let Some((i, parts, part, k)) = path.last_mut() {
                let i = *i;
                let Some(list) = parts.get(*part) else {
                    path.pop();
                    if let Some((above, ..)) = path.last() {
                        low[*above as usize] = low[*above as usize].min(low[i as usize]);
                    }
                    if low[i as usize] == index[i as usize] {
                        let first = open.iter().rposition(|x| *x == i).unwrap_or(0);
                        let circle = open.len() - first > 1;
                        for x in open.drain(first..) {
                            waiting[x as usize] = false;
                            let node = &self.nodes[x as usize];
                            let own = || node.needs.iter().any(|(s, a)| *s == node.key.0 && a.has(node.key.1));
                            let state = if links > LINKS {
                                State::TooMuch
                            } else if circle || own() {
                                State::Circle
                            } else {
                                State::Fine
                            };
                            order.push((x, state));
                        }
                    }
                    continue;
                };
                let Some((_, to)) = list.get(*k) else {
                    (*part, *k) = (*part + 1, 0);
                    continue;
                };
                *k += 1;
                links += 1;
                if links > LINKS {
                    // Nothing more is followed, and what is left gets no value.
                    *part = parts.len();
                    continue;
                }
                let to = *to;
                if index[to as usize] == NEW {
                    (index[to as usize], low[to as usize], waiting[to as usize]) = (next, next, true);
                    next += 1;
                    open.push(to);
                    path.push((to, needed(to), 0, 0));
                } else if waiting[to as usize] {
                    low[i as usize] = low[i as usize].min(index[to as usize]);
                }
            }
        }
        self.order = order;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formula::Shift;

    const S: Speaks = Speaks { thai: false, era: false };

    struct Both {
        book: Book,
        calc: Calc,
    }

    impl Both {
        fn new(cells: &[(&str, &str)]) -> Self {
            let mut b = Self { book: Book::new("Sheet 1"), calc: Calc::default() };
            b.write(cells);
            b
        }

        fn write(&mut self, cells: &[(&str, &str)]) {
            for (p, t) in cells {
                self.book.write(0, Place::parse(p).expect("a place"), t, S).expect("a cell");
            }
            self.update();
        }

        fn update(&mut self) {
            self.calc.update(&self.book, 46_380.0, S);
        }

        fn get(&self, p: &str) -> String {
            self.calc.value(&self.book.sheets[0], Place::parse(p).expect("a place")).plain()
        }
    }

    #[test]
    fn formulas_follow_their_cells() {
        let mut b = Both::new(&[("C1", "=B1+1"), ("B1", "=A1*2"), ("A1", "5"), ("D1", "=SUM(A1:C1)"), ("E1", "=Z9")]);
        assert_eq!(["B1", "C1", "D1", "E1"].map(|p| b.get(p)), ["10", "11", "26", "0"]);
        b.write(&[("A1", "1")]);
        assert_eq!(["B1", "C1", "D1"].map(|p| b.get(p)), ["2", "3", "6"]);
        b.write(&[("B1", "7")]);
        assert_eq!(["B1", "C1", "D1"].map(|p| b.get(p)), ["7", "8", "16"]);
        let before = b.book.clone();
        b.write(&[("A1", ""), ("B1", "")]);
        assert_eq!(["C1", "D1"].map(|p| b.get(p)), ["1", "1"]);
        b.book = before;
        b.update();
        assert_eq!(["C1", "D1"].map(|p| b.get(p)), ["8", "16"], "as it was, after undo");
    }

    #[test]
    fn only_what_changed_is_calculated() {
        let mut b = Both::new(&[("A1", "1"), ("B1", "=RAND()"), ("B2", "=RAND()*0+A1"), ("C1", "=A1+1")]);
        let (first, i) = (b.get("B1"), b.calc.ids[&(0, at(0, 2))] as usize);
        b.calc.values[i] = 99.0.into();
        b.write(&[("A5", "x")]);
        assert_eq!(b.get("C1"), "99", "nobody asked for it");
        assert_ne!(b.get("B1"), first);
        b.write(&[("A1", "2")]);
        assert_eq!((b.get("C1"), b.get("B2")), ("3".into(), "2".into()));
    }

    #[test]
    fn circles_are_named() {
        let mut b = Both::new(&[("A1", "=B1"), ("B1", "=C1+1"), ("C1", "=A1"), ("D1", "=A1+1"), ("E1", "=E1"), ("F1", "=SUM(F:F)"), ("G1", "=1")]);
        assert_eq!(["A1", "B1", "C1", "D1", "E1", "F1", "G1"].map(|p| b.get(p)), ["#CIRCLE!", "#CIRCLE!", "#CIRCLE!", "#CIRCLE!", "#CIRCLE!", "#CIRCLE!", "1"]);
        b.write(&[("C1", "5")]);
        assert_eq!(["A1", "B1", "C1", "D1"].map(|p| b.get(p)), ["6", "6", "5", "7"]);
        b.write(&[("C1", "=A1")]);
        assert_eq!(b.get("D1"), "#CIRCLE!");
    }

    #[test]
    fn long_chains_need_no_stack() {
        let mut b = Both::new(&[("A1", "1")]);
        for row in 1..50_000 {
            b.book.write(0, at(row, 0), &format!("=A{row}+1"), S).expect("a formula");
        }
        b.update();
        assert_eq!(b.get("A50000"), "50000");
        b.write(&[("A1", "2")]);
        assert_eq!(b.get("A50000"), "50001");
    }

    #[test]
    fn hostile_books_end() {
        // Each needs all others: 9 million links in a circle.
        let mut b = Both::new(&[]);
        for row in 0..3000 {
            b.book.write(0, at(row, 0), "=SUM(A:A)", S).expect("a formula");
        }
        b.update();
        assert_eq!(b.get("A3000"), "#CIRCLE!");
        // Sums of sums, more than there is time for.
        let mut b = Both::new(&[]);
        for row in 0..9000 {
            b.book.write(0, at(row, 0), "1", S).expect("a number");
            b.book.write(0, at(row, 1), "=SUM(A:A)", S).expect("a formula");
        }
        b.update();
        assert_eq!((b.get("B1"), b.get("B9000")), ("9000".into(), "#LIMIT!".into()));
    }

    #[test]
    fn sheets_come_and_go() {
        let mut b = Both::new(&[]);
        b.book.add("Two", 1);
        b.book.write(1, at(0, 0), "5", S).expect("a cell");
        b.write(&[("A1", "=Two!A1+1"), ("A2", "=SUM(Two!A1:A9)"), ("A3", "=Two!Z1")]);
        assert_eq!(["A1", "A2", "A3"].map(|p| b.get(p)), ["6", "5", "0"]);
        let whole = b.book.clone();
        b.book.sheets.remove(1);
        b.update();
        assert_eq!(["A1", "A2", "A3"].map(|p| b.get(p)), ["#REF!", "#REF!", "#REF!"]);
        b.book = whole;
        b.update();
        assert_eq!(["A1", "A2", "A3"].map(|p| b.get(p)), ["6", "5", "0"]);
    }

    #[test]
    fn values_move_with_rows() {
        let mut b = Both::new(&[("A1", "1"), ("A2", "2"), ("B2", "=A2*10"), ("C1", "=SUM(A1:A2)")]);
        b.book.shift(Shift { sheet: 0, rows: true, at: 1, count: 1 }).expect("room");
        b.update();
        assert_eq!((b.get("B3"), b.get("B2"), b.get("C1")), ("20".into(), String::new(), "3".into()));
    }

    #[test]
    fn values_of_a_file_stay_when_nothing_else_is_known() {
        let mut b = Both::new(&[("B1", "=A1+1")]);
        let f = Formula { text: "CUBE(1)".into(), expr: crate::formula::parse("CUBE(1)", &()).ok(), cached: Some(41.0.into()) };
        b.book.sheet(0).set(at(0, 0), Input::Formula(Arc::new(f)));
        b.update();
        assert_eq!((b.get("A1"), b.get("B1")), ("41".into(), "42".into()));
    }
}
