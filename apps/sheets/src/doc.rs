//! A book that is open: its values, what is selected in it, and the way back.

use std::collections::HashMap;

use crate::book::{Book, Style};
use crate::calc::Calc;
use crate::edit;
use crate::format::{self, Speaks};
use crate::formula::Wrong;
use crate::place::{Area, Place};

/// Most steps that can be undone.
const STEPS: usize = 200;

/// What is seen and selected of a sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sight {
    /// The cell that is written in.
    pub at: Place,
    pub area: Area,
    /// Where the selection grows to with Shift.
    pub end: Place,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone)]
struct Step {
    book: Book,
    sheet: usize,
    at: Place,
    area: Area,
    version: u64,
}

pub struct Doc {
    pub book: Book,
    pub calc: Calc,
    pub now: usize,
    sights: HashMap<u32, Sight>,
    past: Vec<Step>,
    future: Vec<Step>,
    version: u64,
    versions: u64,
    saved: u64,
}

impl Doc {
    pub fn new(book: Book) -> Self {
        let mut d =
            Self { book, calc: Calc::default(), now: 0, sights: HashMap::new(), past: Vec::new(), future: Vec::new(), version: 0, versions: 0, saved: 0 };
        d.calculate();
        d
    }

    pub fn calculate(&mut self) {
        self.calc.update(&self.book, format::now(), Speaks::now());
    }

    pub fn sheet(&self) -> &crate::book::Sheet {
        &self.book.sheets[self.now]
    }

    pub fn sight(&self) -> Sight {
        self.sights.get(&self.sheet().id).copied().unwrap_or_default()
    }

    pub fn sight_mut(&mut self) -> &mut Sight {
        let id = self.sheet().id;
        self.sights.entry(id).or_default()
    }

    /// Goes to a cell, and selects only it.
    pub fn go(&mut self, p: Place) {
        let s = self.sight_mut();
        (s.at, s.end, s.area) = (p, p, Area::one(p));
    }

    /// Selects from the cell that is written in to another.
    pub fn extend(&mut self, p: Place) {
        let s = self.sight_mut();
        (s.end, s.area) = (p, Area::new(s.at, p));
    }

    pub fn select(&mut self, a: Area) {
        let s = self.sight_mut();
        s.area = a;
        s.end = a.to;
        if !a.has(s.at) {
            s.at = a.from;
        }
    }

    pub fn style(&self) -> Style {
        self.sheet().style(self.sight().at)
    }

    /// Another number after each change.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn is_modified(&self) -> bool {
        self.version != self.saved
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.version;
    }

    pub fn mark_unsaved(&mut self) {
        self.saved = u64::MAX;
    }

    fn step(&self) -> Step {
        let s = self.sight();
        Step { book: self.book.clone(), sheet: self.now, at: s.at, area: s.area, version: self.version }
    }

    /// Runs a change as one step that can be undone. If it fails, nothing has changed.
    pub fn change<R, E>(&mut self, f: impl FnOnce(&mut Self) -> Result<R, E>) -> Result<R, E> {
        let before = self.step();
        match f(self) {
            Ok(r) => {
                self.past.push(before);
                if self.past.len() > STEPS {
                    self.past.remove(0);
                }
                self.future.clear();
                self.versions += 1;
                self.version = self.versions;
                self.now = self.now.min(self.book.sheets.len() - 1);
                self.calculate();
                Ok(r)
            }
            Err(e) => {
                (self.book, self.now) = (before.book, before.sheet);
                Err(e)
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    /// Goes a step back, or forward again.
    pub fn undo(&mut self, forward: bool) -> bool {
        let Some(to) = (if forward { &mut self.future } else { &mut self.past }).pop() else { return false };
        let now = Step { sheet: to.sheet, at: to.at, area: to.area, ..self.step() };
        if forward { &mut self.past } else { &mut self.future }.push(now);
        (self.book, self.version) = (to.book, to.version);
        self.now = to.sheet.min(self.book.sheets.len() - 1);
        let s = self.sight_mut();
        (s.at, s.area, s.end) = (to.at, to.area, to.area.to);
        self.calculate();
        true
    }

    /// Writes a text into the active cell, or into all that are selected.
    pub fn write(&mut self, p: Place, text: &str, all: bool) -> Result<(), Wrong> {
        let (now, area) = (self.now, self.sight().area);
        // What stays the same is no change.
        if !all && self.book.text(self.sheet().input(p), &self.sheet().style(p), Speaks::now()) == text {
            return Ok(());
        }
        self.change(|d| {
            d.book.write(now, p, text, Speaks::now())?;
            if all && !area.is_one() {
                let clip = edit::Clip::new(&d.book, &d.calc, now, Area::one(p), false, Speaks::now());
                clip.paste(&mut d.book, now, area).map_err(|_| Wrong::TooLong)?;
            }
            Ok(())
        })
    }

    /// Changes the look of what is selected.
    pub fn restyle(&mut self, f: &dyn Fn(&mut Style)) -> Result<(), &'static str> {
        let (now, area) = (self.now, self.sight().area);
        self.change(|d| d.book.sheet(now).restyle(area, f).map_err(|_| edit::NO_ROOM))
    }

    /// The next cell with something in this direction, or the last one before a gap.
    pub fn jump(&self, from: Place, rows: i64, cols: i64) -> Place {
        let sheet = self.sheet();
        let used = sheet.used().to;
        let filled = |p: Place| !sheet.input(p).is_empty();
        let end = from.pushed(rows * i64::from(crate::place::ROWS), cols * i64::from(crate::place::COLUMNS));
        let inside = |p: Place| (p.row <= used.row || rows < 0) && (p.col <= used.col || cols < 0);
        let Some(mut p) = from.moved(rows, cols) else { return from };
        // Along a row of cells to its end, or over a gap to the next cell.
        let along = filled(from) && filled(p);
        // From far below, go to where something begins.
        if rows < 0 && p.row > used.row {
            p.row = used.row;
        }
        if cols < 0 && p.col > used.col {
            p.col = used.col;
        }
        loop {
            let Some(next) = p.moved(rows, cols).filter(|n| inside(*n)) else {
                return if along || filled(p) || p.row == end.row && p.col == end.col { p } else { end };
            };
            if along && !filled(next) || !along && filled(p) {
                return p;
            }
            p = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::at;

    fn doc(cells: &[(&str, &str)]) -> Doc {
        let mut d = Doc::new(Book::new("One"));
        for (p, t) in cells {
            d.write(Place::parse(p).expect("a place"), t, false).expect("a cell");
        }
        d
    }

    fn shown(d: &Doc, p: &str) -> String {
        d.calc.value(d.sheet(), Place::parse(p).expect("a place")).plain()
    }

    #[test]
    fn steps_can_be_undone() {
        let mut d = doc(&[("A1", "1"), ("B1", "=A1+1")]);
        d.mark_saved();
        d.write(at(0, 0), "5", false).expect("a cell");
        assert_eq!((shown(&d, "B1").as_str(), d.is_modified()), ("6", true));
        assert!(d.undo(false));
        assert_eq!((shown(&d, "B1").as_str(), d.is_modified()), ("2", false));
        assert!(d.undo(false) && d.undo(false) && !d.undo(false));
        assert_eq!((shown(&d, "B1").as_str(), d.is_modified()), ("", true));
        assert!(d.undo(true) && d.undo(true) && d.undo(true) && !d.undo(true));
        assert_eq!(shown(&d, "B1"), "6");
        d.write(at(0, 0), "5", false).expect("a cell");
        assert!(d.can_undo() && d.is_modified());
        assert!(d.write(at(0, 0), "=1+", false).is_err());
        assert_eq!(shown(&d, "A1"), "5", "what fails changes nothing");
    }

    #[test]
    fn all_selected_cells_get_the_same() {
        let mut d = doc(&[("A1", "1"), ("A2", "2")]);
        d.select(Area::parse("B1:B2").expect("an area"));
        d.write(at(0, 1), "=A1*10", true).expect("a formula");
        assert_eq!((shown(&d, "B1"), shown(&d, "B2")), ("10".into(), "20".into()));
    }

    #[test]
    fn a_removed_sheet_comes_back() {
        let mut d = doc(&[]);
        d.change(|d| {
            d.book.add("Two", 1);
            Ok::<_, ()>(())
        })
        .expect("a sheet");
        d.now = 1;
        d.change(|d| {
            d.book.sheets.remove(1);
            Ok::<_, ()>(())
        })
        .expect("no sheet");
        assert_eq!(d.now, 0);
        assert!(d.undo(false));
        assert_eq!((d.now, d.sheet().name.as_str()), (1, "Two"));
    }

    #[test]
    fn jumps_stop_at_gaps() {
        let d = doc(&[("A1", "1"), ("A2", "2"), ("A3", "3"), ("A6", "6"), ("D1", "x")]);
        let of = |p: &str, r, c| d.jump(Place::parse(p).expect("a place"), r, c).name();
        assert_eq!(
            [of("A1", 1, 0), of("A3", 1, 0), of("A6", 1, 0), of("A1", 0, 1), of("D1", 0, 1), of("A1000", -1, 0), of("A1", -1, 0), of("B5", 0, -1)],
            ["A3", "A6", "A1048576", "D1", "XFD1", "A6", "A1", "A5"]
        );
    }
}
