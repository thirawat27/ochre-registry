//! A document: paragraphs with looks, tables and pictures, and what editing does to them.
//!
//! All paragraphs are in one list, those in the cells of tables too. A cell has at least one
//! paragraph, the cells of a table follow each other row by row, and the last paragraph of a
//! document is never in a table. Each paragraph is shared until it changes, so a copy of a whole
//! document for undo costs little.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use notepad::words::{self, Dictionary};

/// The letter that stands for a picture.
pub const PICTURE: &str = "\u{fffc}";
/// Most paragraphs and letters of a document. More is cut when a file is read.
pub const PARAS: usize = 200_000;
pub const LETTERS: usize = 32 << 20;
/// Most rows and columns of a table.
pub const ROWS: u16 = 2000;
pub const COLUMNS: u16 = 30;
/// Most steps to the right of a list or a paragraph.
pub const LEVELS: u8 = 8;
/// Sizes of letters, in points.
pub const SIZES: Range<f32> = 4.0..200.0;

pub type Rgb = [u8; 3];

/// The look of letters.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Option<Rgb>,
    /// The color of a marker behind the letters.
    pub marker: Option<Rgb>,
    /// In points. Without it the size comes from the kind of the paragraph.
    pub size: Option<f32>,
}

impl Look {
    pub const PLAIN: Self = Self { bold: false, italic: false, underline: false, strike: false, color: None, marker: None, size: None };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    #[default]
    Body,
    Title,
    One,
    Two,
    Three,
}

impl Kind {
    pub const ALL: [Self; 5] = [Self::Body, Self::Title, Self::One, Self::Two, Self::Three];

    /// The size of its letters in points.
    pub fn size(self) -> f32 {
        match self {
            Self::Body => 11.0,
            Self::Title => 26.0,
            Self::One => 18.0,
            Self::Two => 14.0,
            Self::Three => 12.0,
        }
    }

    pub fn is_bold(self) -> bool {
        self != Self::Body
    }

    /// The space above and below, in points.
    pub fn space(self) -> (f32, f32) {
        match self {
            Self::Body => (0.0, 6.0),
            Self::Title => (0.0, 12.0),
            Self::One => (14.0, 6.0),
            Self::Two => (10.0, 4.0),
            Self::Three => (8.0, 3.0),
        }
    }

    /// English, to be translated.
    pub fn name(self) -> &'static str {
        match self {
            Self::Body => "Body text",
            Self::Title => "Document title",
            Self::One => "Heading 1",
            Self::Two => "Heading 2",
            Self::Three => "Heading 3",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Side {
    #[default]
    Left,
    Center,
    Right,
    Both,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum List {
    #[default]
    None,
    Bullets,
    Numbers,
}

/// A cell: its table, row and column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cell {
    pub table: u32,
    pub row: u16,
    pub col: u16,
}

/// How a paragraph stands on the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Set {
    pub kind: Kind,
    pub side: Side,
    pub list: List,
    /// How often it is moved to the right.
    pub level: u8,
    /// It begins a page.
    pub breaks: bool,
    /// Its number goes on after the text that stands before it.
    pub goes_on: bool,
}

/// A picture, as it is in its file.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub file: Arc<[u8]>,
    /// In points.
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Para {
    pub text: String,
    /// The looks of the text, each with the byte where it ends. The last ends with the text. An
    /// empty text has one for what is typed.
    pub looks: Vec<(usize, Look)>,
    pub set: Set,
    pub cell: Option<Cell>,
    /// The text is then only [`PICTURE`].
    pub picture: Option<Picture>,
}

/// Runs of the same look, for parts of a paragraph.
fn joined(looks: impl IntoIterator<Item = (usize, Look)>) -> Vec<(usize, Look)> {
    let mut all: Vec<(usize, Look)> = Vec::new();
    for (end, look) in looks {
        match all.last_mut() {
            Some(l) if l.0 >= end => {}
            Some(l) if l.1 == look => l.0 = end,
            _ if end == 0 => {}
            _ => all.push((end, look)),
        }
    }
    all
}

impl Para {
    pub fn new(text: impl Into<String>, look: Look, set: Set) -> Self {
        let text = text.into();
        Self { looks: vec![(text.len(), look)], text, set, ..Self::default() }
    }

    pub fn of_picture(picture: Picture, set: Set) -> Self {
        Self { picture: Some(picture), ..Self::new(PICTURE, Look::PLAIN, set) }
    }

    /// Adds letters at the end.
    pub fn push(&mut self, text: &str, look: Look) {
        if !text.is_empty() {
            self.replace(self.text.len()..self.text.len(), text, look);
        }
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The text without the letter for a picture.
    pub fn words(&self) -> &str {
        if self.picture.is_some() { "" } else { &self.text }
    }

    /// The look of the letter before a place, which is the one for what is typed there.
    pub fn look_at(&self, at: usize) -> Look {
        self.looks.iter().find(|l| at <= l.0).or(self.looks.last()).map_or(Look::PLAIN, |l| l.1)
    }

    /// The parts of a range, each with its look.
    pub fn parts(&self, range: Range<usize>) -> impl Iterator<Item = (Range<usize>, Look)> + '_ {
        let mut start = 0;
        self.looks.iter().filter_map(move |(end, look)| {
            let part = start.max(range.start)..(*end).min(range.end);
            start = *end;
            (part.start < part.end).then_some((part, *look))
        })
    }

    pub fn replace(&mut self, range: Range<usize>, new: &str, look: Look) {
        let own = self.look_at(range.start.max(1));
        let mut looks: Vec<(usize, Look)> = self.parts(0..range.start).map(|(r, l)| (r.end, l)).collect();
        looks.push((range.start + new.len(), look));
        let moved = |i: usize| i - range.end + range.start + new.len();
        looks.extend(self.parts(range.end..self.text.len()).map(|(r, l)| (moved(r.end), l)));
        self.text.replace_range(range, new);
        self.looks = joined(looks);
        if self.looks.is_empty() {
            self.looks = vec![(0, if new.is_empty() { own } else { look })];
        }
        if self.picture.is_some() && self.text != PICTURE {
            self.picture = None;
            self.text = self.text.replace(PICTURE, "");
            self.looks = vec![(self.text.len(), Look::PLAIN)];
        }
    }

    pub fn restyle(&mut self, range: Range<usize>, f: &dyn Fn(&mut Look)) {
        if self.text.is_empty() {
            self.looks.iter_mut().for_each(|l| f(&mut l.1));
            return;
        }
        let new = |look: &Look| {
            let mut l = *look;
            f(&mut l);
            l
        };
        let before = self.parts(0..range.start).map(|(r, l)| (r.end, l));
        let inside = self.parts(range.clone()).map(|(r, l)| (r.end, new(&l)));
        let after = self.parts(range.end..self.text.len()).map(|(r, l)| (r.end, l));
        self.looks = joined(before.chain(inside).chain(after));
    }

    /// A part of it as a paragraph of its own.
    pub fn slice(&self, range: Range<usize>) -> Self {
        let looks: Vec<(usize, Look)> = self.parts(range.clone()).map(|(r, l)| (r.end - range.start, l)).collect();
        let text = self.text[range.clone()].to_owned();
        let looks = if looks.is_empty() { vec![(0, self.look_at(range.start))] } else { looks };
        let picture = self.picture.clone().filter(|_| text == PICTURE);
        Self { text, looks, picture, set: self.set, cell: self.cell }
    }

    fn with(self, set: Set, cell: Option<Cell>) -> Self {
        Self { set, cell, ..self }
    }

    fn append(&mut self, other: &Self) {
        for (r, l) in other.parts(0..other.len()) {
            self.push(&other.text[r], l);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub rows: u16,
    /// Widths of the columns as parts of the page, which together are 1.
    pub cols: Vec<f32>,
}

impl Table {
    pub fn new(rows: u16, cols: u16) -> Self {
        Self { rows: rows.clamp(1, ROWS), cols: vec![1.0 / f32::from(cols.clamp(1, COLUMNS)); usize::from(cols.clamp(1, COLUMNS))] }
    }

    pub fn settle(&mut self) {
        let sum: f32 = self.cols.iter().sum();
        let equal = 1.0 / self.cols.len() as f32;
        self.cols.iter_mut().for_each(|c| *c = if sum > 0.0 { *c / sum } else { equal });
    }
}

/// A sheet of paper, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Page {
    pub width: f32,
    pub height: f32,
    /// Left, top, right, bottom.
    pub margins: [f32; 4],
}

impl Page {
    pub const A4: Self = Self { width: 595.3, height: 841.9, margins: [72.0; 4] };

    /// Between the margins.
    pub fn room(&self) -> (f32, f32) {
        ((self.width - self.margins[0] - self.margins[2]).max(72.0), (self.height - self.margins[1] - self.margins[3]).max(72.0))
    }

    /// Makes sure that something fits on it, whatever a file says.
    pub fn sane(self) -> Self {
        let side = |v: f32, or: f32| if v.is_finite() && v >= 144.0 { v.min(3000.0) } else { or };
        let (width, height) = (side(self.width, Self::A4.width), side(self.height, Self::A4.height));
        let edge = |v: f32, all: f32| if v.is_finite() { v.clamp(0.0, 0.4 * all) } else { 72.0 };
        let [l, t, r, b] = self.margins;
        Self { width, height, margins: [edge(l, width), edge(t, height), edge(r, width), edge(b, height)] }
    }
}

/// A place between two letters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub para: usize,
    pub at: usize,
}

pub fn pos(para: usize, at: usize) -> Pos {
    Pos { para, at }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub paras: Vec<Arc<Para>>,
    pub tables: BTreeMap<u32, Arc<Table>>,
    pub page: Page,
}

impl Default for Doc {
    fn default() -> Self {
        Self { paras: vec![Arc::new(Para::new("", Look::PLAIN, Set::default()))], tables: BTreeMap::new(), page: Page::A4 }
    }
}

impl Doc {
    pub fn of(paras: Vec<Para>) -> Self {
        let mut d = Self { paras: paras.into_iter().map(Arc::new).collect(), ..Self::default() };
        d.settle();
        d
    }

    pub fn of_text(text: &str) -> Self {
        Self::of(text.lines().take(PARAS).map(|l| Para::new(clean(l), Look::PLAIN, Set::default())).collect())
    }

    /// Makes true what this module promises: no document without a paragraph after its last table,
    /// and no table that has nothing in it.
    pub fn settle(&mut self) {
        if self.paras.last().is_none_or(|p| p.cell.is_some()) {
            self.paras.push(Arc::new(Para::new("", Look::PLAIN, Set::default())));
        }
        if !self.tables.is_empty() {
            let used: std::collections::BTreeSet<u32> = self.paras.iter().filter_map(|p| Some(p.cell?.table)).collect();
            self.tables.retain(|t, _| used.contains(t));
        }
    }

    /// Whether each table has all its cells in their order. Files are checked with it.
    pub fn is_whole(&self) -> bool {
        let mut seen = std::collections::BTreeSet::new();
        let mut i = 0;
        while i < self.paras.len() {
            let Some(cell) = self.paras[i].cell else {
                i += 1;
                continue;
            };
            let Some(t) = self.tables.get(&cell.table).filter(|_| seen.insert(cell.table)) else { return false };
            for row in 0..t.rows {
                for col in 0..t.cols.len() as u16 {
                    let here = Some(Cell { row, col, ..cell });
                    let from = i;
                    while self.paras.get(i).is_some_and(|p| p.cell == here) {
                        i += 1;
                    }
                    if from == i {
                        return false;
                    }
                }
            }
        }
        seen.len() == self.tables.len() && self.paras.last().is_some_and(|p| p.cell.is_none())
    }

    pub fn para(&self, i: usize) -> &Para {
        &self.paras[i]
    }

    pub fn edit(&mut self, i: usize) -> &mut Para {
        Arc::make_mut(&mut self.paras[i])
    }

    pub fn end(&self) -> Pos {
        pos(self.paras.len() - 1, self.paras[self.paras.len() - 1].len())
    }

    /// The nearest place that is there and lies between two letters.
    pub fn valid(&self, p: Pos) -> Pos {
        if p.para >= self.paras.len() {
            return self.end();
        }
        let text = &self.paras[p.para].text;
        let mut at = p.at.min(text.len());
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        pos(p.para, at)
    }

    pub fn look_at(&self, p: Pos) -> Look {
        self.para(p.para).look_at(p.at)
    }

    /// The part of each paragraph that lies between two places.
    pub fn parts(&self, from: Pos, to: Pos) -> impl Iterator<Item = (usize, Range<usize>)> + '_ {
        (from.para..=to.para.min(self.paras.len() - 1)).map(move |i| {
            let len = self.paras[i].len();
            (i, if i == from.para { from.at.min(len) } else { 0 }..if i == to.para { to.at.min(len) } else { len })
        })
    }

    pub fn text(&self, from: Pos, to: Pos) -> String {
        let mut out = String::new();
        for (i, r) in self.parts(from, to) {
            let p = self.para(i);
            if i > from.para {
                // The cells of a row are divided by tabs, as other programs do it.
                let before = self.para(i - 1).cell;
                let beside = p.cell.zip(before).is_some_and(|(a, b)| a.table == b.table && a.row == b.row && a.col != b.col);
                out.push(if beside { '\t' } else { '\n' });
            }
            if p.picture.is_none() {
                out.push_str(&p.text[r]);
            }
        }
        out
    }

    /// The paragraphs of a table.
    pub fn table_range(&self, near: usize) -> Range<usize> {
        let Some(c) = self.paras[near].cell else { return near..near };
        let same = |p: &Arc<Para>| p.cell.is_some_and(|x| x.table == c.table);
        let from = self.paras[..near].iter().rposition(|p| !same(p)).map_or(0, |i| i + 1);
        let to = self.paras[near..].iter().position(|p| !same(p)).map_or(self.paras.len(), |i| near + i);
        from..to
    }

    /// The first paragraph of a cell.
    pub fn cell_start(&self, near: usize, row: u16, col: u16) -> Option<usize> {
        self.table_range(near).find(|i| self.paras[*i].cell.is_some_and(|c| c.row == row && c.col == col))
    }

    // ---- Letters ----

    /// Removes everything between two places, and returns where the caret is then. A table goes
    /// when all of it is between them. Of one that is only cut, the cells stay and are emptied.
    pub fn delete(&mut self, from: Pos, to: Pos) -> Pos {
        if from >= to {
            return from;
        }
        if from.para == to.para {
            let look = self.look_at(from);
            self.edit(from.para).replace(from.at..to.at, "", look);
            return self.valid(from);
        }
        let own = |i: usize| self.paras[i].cell.map(|c| c.table);
        let within = own(from.para).is_some() && own(from.para) == own(to.para);
        let is_whole = |i: usize| {
            let Some(_) = own(i).filter(|_| !within) else { return false };
            let r = self.table_range(i);
            (r.start > from.para || r.start == from.para && from.at == 0) && (r.end - 1 < to.para || r.end - 1 == to.para && to.at == self.paras[to.para].len())
        };
        let mut gone = BTreeMap::new();
        let mut new: Vec<Arc<Para>> = Vec::new();
        let mut caret = from;
        // The paragraph that is being put together: its cell, and whether more may join it.
        for (i, p) in self.paras.iter().enumerate().take(to.para + 1).skip(from.para) {
            if let Some(t) = own(i)
                && *gone.entry(t).or_insert_with(|| is_whole(i))
            {
                if i == from.para {
                    caret = pos(i, 0);
                }
                continue;
            }
            let head = if i == from.para { p.slice(0..from.at) } else { p.slice(0..0) };
            let tail = if i == to.para { p.slice(to.at..p.len()) } else { p.slice(p.len()..p.len()) };
            let joins = new.last().is_some_and(|l| l.cell == p.cell);
            // A body that lies completely in what is removed, next to a table.
            if !joins && p.cell.is_none() && i != from.para && i != to.para {
                continue;
            }
            if let Some(last) = new.last_mut().filter(|_| joins) {
                if tail.is_empty() {
                    continue;
                }
                let last_para = Arc::make_mut(last);
                if last_para.text.is_empty() {
                    // Nothing is left of the first, so the second keeps its look.
                    let set = Set { breaks: last_para.set.breaks, ..tail.set };
                    *last_para = Para { set, ..tail };
                } else if last_para.picture.is_some() || tail.picture.is_some() {
                    new.push(Arc::new(tail));
                } else {
                    last_para.append(&tail);
                }
                continue;
            }
            let mut one = head;
            if !tail.is_empty() {
                one = if one.text.is_empty() { tail } else { one };
            }
            new.push(Arc::new(one));
        }
        self.paras.splice(from.para..=to.para, new);
        self.settle();
        self.valid(caret)
    }

    /// Puts a text in, with a paragraph for each of its lines.
    pub fn insert(&mut self, at: Pos, text: &str, look: Look) -> Pos {
        let mut p = at;
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                p = self.split(p);
            }
            let line = clean(line);
            if line.is_empty() {
                continue;
            }
            p = self.beside_picture(p);
            self.edit(p.para).replace(p.at..p.at, &line, look);
            p.at += line.len();
        }
        p
    }

    /// Letters cannot stand next to a picture, so they get a paragraph before or after it.
    fn beside_picture(&mut self, p: Pos) -> Pos {
        let own = self.para(p.para);
        if own.picture.is_none() {
            return p;
        }
        let set = Set { breaks: false, list: List::None, ..own.set };
        let new = Arc::new(Para::new("", Look::PLAIN, set).with(set, own.cell));
        let i = p.para + usize::from(p.at > 0);
        self.paras.insert(i, new);
        pos(i, 0)
    }

    /// Ends a paragraph and begins the next.
    pub fn split(&mut self, p: Pos) -> Pos {
        let own = self.para(p.para);
        if own.picture.is_some() {
            let q = self.beside_picture(p);
            return if p.at > 0 { q } else { pos(q.para + 1, 0) };
        }
        let (head, mut tail) = (own.slice(0..p.at), own.slice(p.at..own.len()));
        (tail.set.breaks, tail.set.goes_on) = (false, false);
        // What follows a heading is text.
        if tail.text.is_empty() && own.set.kind != Kind::Body {
            tail.set.kind = Kind::Body;
            tail.looks = vec![(0, Look::PLAIN)];
        }
        self.paras.splice(p.para..=p.para, [Arc::new(head), Arc::new(tail)]);
        pos(p.para + 1, 0)
    }

    /// Paragraphs that were copied, to be put in elsewhere.
    pub fn copy(&self, from: Pos, to: Pos) -> Self {
        let paras: Vec<Arc<Para>> = self.parts(from, to).map(|(i, r)| Arc::new(self.para(i).slice(r))).collect();
        let mut d = Self { paras, tables: self.tables.clone(), page: self.page };
        // Of a table that is only cut, the texts stay.
        let mut whole = BTreeMap::new();
        for i in 0..d.paras.len() {
            let Some(c) = d.paras[i].cell else { continue };
            let is = *whole.entry(c.table).or_insert_with(|| d.table_range(i).len() == self.table_range(from.para + i).len());
            if !is {
                d.edit(i).cell = None;
            }
        }
        let used: Vec<u32> = d.paras.iter().filter_map(|p| Some(p.cell?.table)).collect();
        d.tables.retain(|t, _| used.contains(t));
        d
    }

    /// Puts copied paragraphs in.
    pub fn paste(&mut self, at: Pos, from: &Self) -> Pos {
        let inside = self.para(at.para).cell;
        let plain = |p: &Arc<Para>| p.cell.is_none() && p.picture.is_none();
        if let [one] = &from.paras[..]
            && plain(one)
        {
            let at = self.beside_picture(at);
            let mut p = self.para(at.para).clone();
            let tail = p.slice(at.at..p.len());
            let was_empty = p.text.is_empty();
            p = p.slice(0..at.at);
            p.append(one);
            let end = p.len();
            p.append(&tail);
            if was_empty {
                p.set = Set { breaks: p.set.breaks, ..one.set };
            }
            self.paras[at.para] = Arc::new(p);
            return pos(at.para, end);
        }
        // Tables get numbers that are free. There are none in the cells of others.
        let mut next = self.tables.keys().last().map_or(1, |t| t + 1);
        let mut names = BTreeMap::new();
        if inside.is_none() {
            for (old, t) in &from.tables {
                names.insert(*old, next);
                self.tables.insert(next, t.clone());
                next += 1;
            }
        }
        let new: Vec<Arc<Para>> = from
            .paras
            .iter()
            .map(|p| {
                let mut p = p.clone();
                let cell = if inside.is_some() { inside } else { p.cell.and_then(|c| Some(Cell { table: *names.get(&c.table)?, ..c })) };
                if cell != p.cell {
                    Arc::make_mut(&mut p).cell = cell;
                }
                p
            })
            .collect();
        let count = new.len();
        // The first joins what stands before it, and the last what stands behind.
        let mut p = at;
        if !self.para(p.para).is_empty() {
            p = self.split(p);
        } else {
            // An empty paragraph makes room for the first.
            let breaks = self.para(p.para).set.breaks;
            self.paras.insert(p.para, Arc::new(Para::new("", Look::PLAIN, Set { breaks, ..Set::default() }).with(Set { breaks, ..Set::default() }, inside)));
            p.para += 1;
        }
        let first = p.para;
        self.paras.splice(first..first, new);
        let mut last = first + count - 1;
        let mut end = self.para(last).len();
        let joins = |p: &Arc<Para>| p.cell == inside && p.picture.is_none();
        if joins(&self.paras[first]) {
            let before = pos(first - 1, self.para(first - 1).len());
            if self.para(first - 1).picture.is_none() {
                self.delete(before, pos(first, 0));
                last -= 1;
                if last == first - 1 {
                    end += before.at;
                }
            }
        } else if self.para(first - 1).text.is_empty() && self.para(first - 1).cell == inside {
            self.paras.remove(first - 1);
            last -= 1;
        }
        if last + 1 < self.paras.len() && joins(&self.paras[last]) && joins(&self.paras[last + 1]) {
            self.delete(pos(last, end), pos(last + 1, 0));
        }
        self.settle();
        self.valid(pos(last, end))
    }

    pub fn put_picture(&mut self, at: Pos, picture: Picture) -> Pos {
        let one = Self::of(vec![Para::of_picture(picture, Set { side: self.para(at.para).set.side, ..Set::default() })]);
        let one = Self { paras: one.paras[..1].to_vec(), ..one };
        self.paste(at, &one)
    }

    // ---- Looks ----

    pub fn restyle(&mut self, from: Pos, to: Pos, f: &dyn Fn(&mut Look)) {
        let all: Vec<_> = self.parts(from, to).collect();
        for (i, r) in all {
            if !r.is_empty() || self.paras[i].text.is_empty() {
                self.edit(i).restyle(r, f);
            }
        }
    }

    pub fn arrange(&mut self, from: usize, to: usize, f: &dyn Fn(&mut Set)) {
        for i in from..=to.min(self.paras.len() - 1) {
            let mut new = self.paras[i].set;
            f(&mut new);
            if new != self.paras[i].set {
                self.edit(i).set = new;
            }
        }
    }

    // ---- Tables ----

    /// Puts an empty table in, and returns where its first cell is. A cell has no table in it.
    pub fn put_table(&mut self, at: Pos, rows: u16, cols: u16) -> Option<Pos> {
        if self.para(at.para).cell.is_some() {
            return None;
        }
        let t = Table::new(rows, cols);
        let id = self.tables.keys().last().map_or(1, |t| t + 1);
        let i = match self.para(at.para) {
            p if p.is_empty() => at.para,
            p if p.picture.is_some() => at.para + usize::from(at.at > 0),
            _ => self.split(at).para,
        };
        let cells = (0..t.rows).flat_map(|row| (0..t.cols.len() as u16).map(move |col| Cell { table: id, row, col }));
        let new: Vec<_> = cells.map(|c| Arc::new(Para { cell: Some(c), ..Para::new("", Look::PLAIN, Set::default()) })).collect();
        self.paras.splice(i..i, new);
        self.tables.insert(id, Arc::new(t));
        self.settle();
        Some(pos(i, 0))
    }

    /// Adds a row or a column next to a cell. Returns whether there was room.
    pub fn grow_table(&mut self, near: usize, rows: bool, after: bool) -> bool {
        let Some(c) = self.paras[near].cell else { return false };
        let Some(t) = self.tables.get_mut(&c.table).map(Arc::make_mut) else { return false };
        if rows && t.rows >= ROWS || !rows && t.cols.len() >= usize::from(COLUMNS) {
            return false;
        }
        let new = if rows { c.row } else { c.col } + u16::from(after);
        if rows {
            t.rows += 1;
        } else {
            let own = t.cols[usize::from(c.col)];
            t.cols.insert(usize::from(new), own);
            t.settle();
        }
        let (count, width) = (t.rows, t.cols.len() as u16);
        let r = self.table_range(near);
        let mut old = self.paras[r.clone()].iter().cloned().peekable();
        let mut all = Vec::with_capacity(r.len() + usize::from(if rows { width } else { count }));
        for row in 0..count {
            for col in 0..width {
                let at = if rows { row } else { col };
                let here = Cell { table: c.table, row, col };
                if at == new {
                    let set = Set::default();
                    all.push(Arc::new(Para { cell: Some(here), ..Para::new("", Look::PLAIN, set) }));
                    continue;
                }
                let was = Cell { row: row - u16::from(rows && row > new), col: col - u16::from(!rows && col > new), ..here };
                while let Some(mut p) = old.next_if(|p| p.cell == Some(was)) {
                    if was != here {
                        Arc::make_mut(&mut p).cell = Some(here);
                    }
                    all.push(p);
                }
            }
        }
        self.paras.splice(r, all);
        true
    }

    /// Removes the row or the column of a cell, and the table with its last one.
    pub fn shrink_table(&mut self, near: usize, rows: bool) -> Pos {
        let Some(c) = self.paras[near].cell else { return pos(near, 0) };
        let r = self.table_range(near);
        let Some(t) = self.tables.get_mut(&c.table).map(Arc::make_mut) else { return pos(near, 0) };
        if if rows { t.rows == 1 } else { t.cols.len() == 1 } {
            return self.remove_table(near);
        }
        if rows {
            t.rows -= 1;
        } else {
            t.cols.remove(usize::from(c.col));
            t.settle();
        }
        let gone = |x: Cell| if rows { x.row == c.row } else { x.col == c.col };
        let mut all = Vec::with_capacity(r.len());
        for p in &self.paras[r.clone()] {
            let Some(x) = p.cell.filter(|x| !gone(*x)) else { continue };
            let new = Cell { row: x.row - u16::from(rows && x.row > c.row), col: x.col - u16::from(!rows && x.col > c.col), ..x };
            let mut p = p.clone();
            if new != x {
                Arc::make_mut(&mut p).cell = Some(new);
            }
            all.push(p);
        }
        self.paras.splice(r.clone(), all);
        let t = &self.tables[&c.table];
        let (row, col) = (c.row.min(t.rows - 1), c.col.min(t.cols.len() as u16 - 1));
        pos(self.cell_start(r.start, row, col).unwrap_or(r.start), 0)
    }

    pub fn remove_table(&mut self, near: usize) -> Pos {
        let r = self.table_range(near);
        let start = r.start;
        self.paras.splice(r, []);
        self.settle();
        self.valid(pos(start, 0))
    }

    // ---- Reading ----

    /// The number of each paragraph in a list, as it is shown. Others have none.
    pub fn numbers(&self) -> Vec<u32> {
        let mut now = [0u32; LEVELS as usize + 1];
        let mut before = now;
        let mut cell = None;
        let count = |p: &Arc<Para>| {
            if p.cell != cell {
                (cell, now, before) = (p.cell, [0; LEVELS as usize + 1], [0; LEVELS as usize + 1]);
            }
            let level = usize::from(p.set.level.min(LEVELS));
            match p.set.list {
                List::Numbers => {
                    if p.set.goes_on && now.iter().all(|n| *n == 0) {
                        now = before;
                    }
                    now[level] += 1;
                    now[level + 1..].fill(0);
                    now[level]
                }
                // Bullets and pictures between the numbers do not start them again.
                List::Bullets => 0,
                List::None => {
                    if p.picture.is_none() && !p.text.is_empty() && now.iter().any(|n| *n > 0) {
                        (before, now) = (now, [0; LEVELS as usize + 1]);
                    }
                    0
                }
            }
        };
        self.paras.iter().map(count).collect()
    }

    /// How many words and letters there are between two places.
    pub fn count(&self, from: Pos, to: Pos) -> (usize, usize) {
        let mut n = (0, 0);
        for (i, r) in self.parts(from, to) {
            let p = self.para(i);
            if p.picture.is_some() {
                continue;
            }
            let text = &p.text[r];
            // Spaces are no letters.
            n.1 += text.chars().filter(|c| !c.is_whitespace()).count();
            let mut start = 0;
            let ends = words::breaks(text, Dictionary::system());
            for end in ends.into_iter().chain([text.len()]) {
                // Between two breaks there may be several words with spaces.
                n.0 += text[start..end].split(|c: char| c.is_whitespace() || c == '—').filter(|w| w.chars().any(char::is_alphanumeric)).count();
                start = end;
            }
        }
        n
    }

    /// Every place where a text stands. Capital letters do not matter.
    pub fn find(&self, wanted: &str) -> Vec<(usize, Range<usize>)> {
        const MOST: usize = 10_000;
        let mut all = Vec::new();
        for (i, p) in self.paras.iter().enumerate().filter(|(_, p)| p.picture.is_none()) {
            find_in(&p.text, wanted, &mut |r| all.push((i, r)));
            if all.len() >= MOST {
                break;
            }
        }
        all
    }
}

fn find_in(text: &str, wanted: &str, each: &mut dyn FnMut(Range<usize>)) {
    let wanted: Vec<char> = wanted.chars().flat_map(char::to_lowercase).collect();
    if wanted.is_empty() {
        return;
    }
    let mut from = 0;
    while from < text.len() {
        let mut want = wanted.iter().peekable();
        let mut end = None;
        for (i, c) in text[from..].char_indices() {
            if !c.to_lowercase().all(|c| want.next() == Some(&c)) {
                break;
            }
            if want.peek().is_none() {
                end = Some(from + i + c.len_utf8());
                break;
            }
        }
        match end {
            Some(end) => {
                each(from..end);
                from = end;
            }
            None => from += text[from..].chars().next().map_or(1, char::len_utf8),
        }
    }
}

/// A line without signs that cannot be shown. A tab stays.
pub fn clean(line: &str) -> String {
    line.chars().filter(|c| (!c.is_control() || *c == '\t') && !matches!(c, '\u{fffc}' | '\u{2028}' | '\u{2029}' | '\u{200b}' | '\u{feff}')).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOLD: Look = Look { bold: true, ..Look::PLAIN };

    fn doc(lines: &[&str]) -> Doc {
        Doc::of(lines.iter().map(|l| Para::new(*l, Look::PLAIN, Set::default())).collect())
    }

    fn texts(d: &Doc) -> Vec<&str> {
        assert!(d.is_whole(), "{d:?}");
        for p in &d.paras {
            assert_eq!(p.looks.last().map(|l| l.0), Some(p.len()));
            assert!(p.looks.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 != w[1].1), "{:?}", p.looks);
        }
        d.paras.iter().map(|p| p.text.as_str()).collect()
    }

    /// Two lines, a table of 2 × 2, and a line.
    fn with_table() -> Doc {
        let mut d = doc(&["one", "two", "end"]);
        let p = d.put_table(pos(2, 0), 2, 2).expect("a table");
        assert_eq!(p, pos(3, 0));
        // It went between, as the line was split at its start.
        assert_eq!(texts(&d), ["one", "two", "", "", "", "", "", "end"]);
        d.paras.remove(2);
        for (i, t) in ["a", "b", "c", "d"].iter().enumerate() {
            d.insert(pos(2 + i, 0), t, Look::PLAIN);
        }
        assert_eq!(texts(&d), ["one", "two", "a", "b", "c", "d", "end"]);
        d
    }

    #[test]
    fn letters_keep_their_looks() {
        let mut p = Para::new("hello world", Look::PLAIN, Set::default());
        p.restyle(6..11, &|l| l.bold = true);
        assert_eq!(p.looks, [(6, Look::PLAIN), (11, BOLD)]);
        assert_eq!((p.look_at(6), p.look_at(7), p.look_at(0)), (Look::PLAIN, BOLD, Look::PLAIN));
        p.replace(5..7, "", Look::PLAIN);
        assert_eq!((p.text.as_str(), &p.looks[..]), ("helloorld", &[(5, Look::PLAIN), (9, BOLD)][..]));
        p.replace(0..9, "", BOLD);
        assert_eq!(p.looks.len(), 1);
        let mut q = p.slice(0..0);
        q.push("x", BOLD);
        q.push("y", BOLD);
        assert_eq!(q.looks, [(2, BOLD)]);
    }

    #[test]
    fn lines_split_and_join() {
        let mut d = doc(&["one two"]);
        let p = d.insert(pos(0, 3), "\nnew\n", BOLD);
        assert_eq!((texts(&d), p), (vec!["one", "new", " two"], pos(2, 0)));
        assert_eq!(d.delete(pos(0, 1), pos(2, 2)), pos(0, 1));
        assert_eq!(texts(&d), ["owo"]);
        d.arrange(0, 0, &|s| s.kind = Kind::One);
        let p = d.split(pos(0, 3));
        assert_eq!((d.para(0).set.kind, d.para(p.para).set.kind), (Kind::One, Kind::Body));
        // An empty line goes, and what follows keeps being a heading.
        let mut d = doc(&["", "head"]);
        d.arrange(1, 1, &|s| s.kind = Kind::Two);
        d.delete(pos(0, 0), pos(1, 0));
        assert_eq!((texts(&d), d.para(0).set.kind), (vec!["head"], Kind::Two));
    }

    #[test]
    fn a_table_goes_whole_or_keeps_its_cells() {
        let mut d = with_table();
        assert_eq!(d.delete(pos(1, 1), pos(6, 1)), pos(1, 1));
        assert_eq!((texts(&d), d.tables.len()), (vec!["one", "tnd"], 0));
        let mut d = with_table();
        d.delete(pos(0, 1), pos(3, 1));
        assert_eq!(texts(&d), ["o", "", "", "c", "d", "end"]);
        let mut d = with_table();
        d.delete(pos(3, 0), pos(6, 1));
        assert_eq!(texts(&d), ["one", "two", "a", "", "", "", "nd"]);
        let mut d = with_table();
        d.delete(pos(2, 0), pos(5, 1));
        assert_eq!(texts(&d), ["one", "two", "", "", "", "", "end"], "all cells, but from inside");
        let mut d = with_table();
        let end = d.end();
        assert_eq!(d.delete(pos(0, 0), end), pos(0, 0));
        assert_eq!(texts(&d), [""]);
        // A table at the start of the document.
        let mut d = doc(&[""]);
        d.put_table(pos(0, 0), 1, 1).expect("a table");
        let end = d.end();
        d.delete(pos(0, 0), end);
        assert_eq!(texts(&d), [""]);
    }

    #[test]
    fn tables_grow_and_shrink() {
        let mut d = with_table();
        assert!(d.grow_table(3, false, true) && d.grow_table(2, true, false));
        assert_eq!(texts(&d), ["one", "two", "", "", "", "a", "b", "", "c", "d", "", "end"]);
        assert!((d.tables.values().next().expect("the table").cols.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        assert_eq!(d.shrink_table(6, false), pos(5, 0));
        assert_eq!(texts(&d), ["one", "two", "", "", "a", "", "c", "", "end"]);
        d.shrink_table(2, true);
        d.shrink_table(2, true);
        assert_eq!(texts(&d), ["one", "two", "c", "", "end"]);
        d.shrink_table(2, true);
        assert_eq!(texts(&d), ["one", "two", "end"]);
        assert!(!d.grow_table(0, true, true) && d.put_table(pos(0, 1), 2, 1).is_some() && d.put_table(pos(1, 0), 1, 1).is_none());
    }

    #[test]
    fn copies_can_be_pasted() {
        let mut d = with_table();
        let some = d.copy(pos(0, 1), pos(1, 2));
        assert_eq!(d.paste(pos(6, 1), &some), pos(7, 2));
        assert_eq!(texts(&d)[6..], ["ene", "twnd"]);
        let word = d.copy(pos(0, 0), pos(0, 2));
        assert_eq!(d.paste(pos(2, 1), &word), pos(2, 3));
        assert_eq!(texts(&d)[2], "aon");
        // A whole table comes as a table, but not into a cell.
        let mut d = with_table();
        let table = d.copy(pos(1, 0), pos(6, 0));
        d.paste(pos(0, 3), &table);
        assert_eq!((texts(&d), d.tables.len()), (vec!["onetwo", "a", "b", "c", "d", "", "two", "a", "b", "c", "d", "end"], 2));
        d.paste(pos(1, 1), &table);
        assert_eq!((texts(&d)[1..7].to_vec(), d.tables.len()), (vec!["atwo", "a", "b", "c", "d", ""], 2));
        // Of a part of one, only the texts.
        let mut d = with_table();
        let part = d.copy(pos(2, 0), pos(3, 1));
        assert_eq!((d.paste(pos(0, 3), &part), part.tables.len()), (pos(1, 1), 0));
        assert_eq!(texts(&d)[..3], ["onea", "b", "two"]);
    }

    #[test]
    fn pictures_stand_alone() {
        let picture = Picture { file: [1u8, 2].as_slice().into(), width: 10.0, height: 10.0 };
        let mut d = doc(&["ab"]);
        let p = d.put_picture(pos(0, 1), picture.clone());
        assert_eq!((texts(&d), p), (vec!["a", PICTURE, "b"], pos(1, 3)));
        assert_eq!(d.insert(p, "x", Look::PLAIN), pos(2, 1));
        d.insert(pos(1, 0), "y", Look::PLAIN);
        assert_eq!(texts(&d), ["a", "y", PICTURE, "x", "b"]);
        // Joining a line to a picture leaves both.
        d.delete(pos(2, 3), pos(3, 0));
        assert_eq!(texts(&d), ["a", "y", PICTURE, "x", "b"]);
        d.delete(pos(2, 0), pos(2, 3));
        assert_eq!((texts(&d), d.para(2).picture.is_none()), (vec!["a", "y", "", "x", "b"], true));
        let mut d = doc(&[""]);
        d.put_picture(pos(0, 0), picture);
        assert_eq!(texts(&d), [PICTURE, ""]);
        assert_eq!(d.text(pos(0, 0), d.end()), "\n");
    }

    #[test]
    fn lists_count() {
        let mut d = doc(&["a", "b", "c", "d", "", "e", "text", "f"]);
        d.arrange(0, 7, &|s| s.list = List::Numbers);
        d.arrange(2, 2, &|s| s.level = 1);
        d.arrange(4, 4, &|s| s.list = List::None);
        d.arrange(6, 6, &|s| s.list = List::None);
        assert_eq!(d.numbers(), [1, 2, 1, 3, 0, 4, 0, 1]);
        d.arrange(7, 7, &|s| s.goes_on = true);
        assert_eq!(d.numbers()[7], 5);
    }

    #[test]
    fn words_are_counted_and_found() {
        let d = doc(&["One, two — three.", "ONE"]);
        assert_eq!(d.count(pos(0, 0), d.end()), (4, 17));
        assert_eq!(d.find("one"), [(0, 0..3), (1, 0..3)]);
        assert_eq!(doc(&["İx aaa"]).find("aa"), [(0, 4..6)]);
        assert!(d.find("").is_empty());
    }

    #[test]
    fn chance_does_not_break_a_document() {
        let mut d = with_table();
        let mut seed = 7u32;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % n.max(1)
        };
        let picture = Picture { file: [1u8].as_slice().into(), width: 5.0, height: 5.0 };
        for _ in 0..6000 {
            let mut two = [0, 0].map(|_| {
                let i = next(d.paras.len());
                pos(i, next(d.para(i).len() + 1))
            });
            two = two.map(|p| d.valid(p));
            two.sort();
            let [a, b] = two;
            let at = match next(12) {
                0 | 1 => d.insert(a, "กี่ x\ny", BOLD),
                2 | 3 => d.delete(a, b),
                4 => {
                    let some = d.copy(a, b);
                    if d.paras.len() < 200 { d.paste(d.valid(pos(next(d.paras.len()), 1)), &some) } else { a }
                }
                5 if d.tables.len() < 5 => d.put_table(a, 2, 3).unwrap_or(a),
                6 if d.paras.len() < 200 => {
                    d.grow_table(a.para, next(2) == 0, next(2) == 0);
                    d.valid(a)
                }
                7 => d.shrink_table(a.para, next(2) == 0),
                8 => d.split(a),
                9 => d.put_picture(a, picture.clone()),
                _ => {
                    d.restyle(a, b, &|l| l.bold = !l.bold);
                    a
                }
            };
            texts(&d);
            assert_eq!(d.valid(at), at);
        }
    }
}
