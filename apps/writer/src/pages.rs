//! A document laid out on pages, all in points from the corner of each page.
//!
//! This knows nothing of the window: [`Pages`] says which letters, lines and pictures are where on
//! which page. The view draws them, and what writes pages elsewhere, such as into a PDF file, takes
//! the same list.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use alovira::prelude::*;
use alovira::text::TextLayout;
use notepad::parts::{color, readable};
use notepad::words::{self, Dictionary};

use crate::doc::{Cell, Doc, Kind, List, Look, Page, Para, Side};

/// Stands where a line of Thai may end.
const GAP: char = '\u{200b}';
/// How far a level of a list is moved to the right.
const STEP: f32 = 24.0;
/// Between the border of a cell and its text.
const PAD: (f32, f32) = (5.0, 3.0);
/// Height of a line as a multiple of the size of its letters. Thai has marks above marks.
const LINE: f32 = 1.38;

/// Makes layouts of texts. The window has one, and a test may have its own.
pub trait Shaper {
    fn shape(&mut self, text: &str, spans: &[Span], style: &TextStyle, width: f32) -> Arc<TextLayout>;
}

impl Shaper for Ui<'_> {
    fn shape(&mut self, text: &str, spans: &[Span], style: &TextStyle, width: f32) -> Arc<TextLayout> {
        self.layout_marked(text, spans, style, Some(width))
    }
}

impl Shaper for alovira::text::TextEngine {
    fn shape(&mut self, text: &str, spans: &[Span], style: &TextStyle, width: f32) -> Arc<TextLayout> {
        self.layout_marked(text, spans, style, Some(width))
    }
}

/// A line of a paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Bytes in the paragraph.
    pub range: Range<usize>,
    pub top: f32,
    pub height: f32,
    /// Where the letters stand, below the top of the paragraph.
    pub base: f32,
    /// How far the line is moved to the right.
    shift: f32,
    /// Spaces that are made wider: the byte behind each, and how far all is moved from there on.
    wide: Vec<(usize, f32)>,
}

/// A paragraph laid out in a width.
#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    /// The letters where they stand, and the parts of the text between which a line may end.
    text: Arc<TextLayout>,
    /// The layout before its lines were moved.
    plain: Arc<TextLayout>,
    /// Bytes of the paragraph that have a [`GAP`] before them.
    gaps: Vec<usize>,
    pub rows: Vec<Row>,
    /// Size of the picture.
    pub picture: Option<Vec2>,
    pub height: f32,
    /// How much of the width is taken from the left.
    pub indent: f32,
}

fn shown(gaps: &[usize], at: usize) -> usize {
    at + GAP.len_utf8() * gaps.partition_point(|g| *g <= at)
}

fn real(gaps: &[usize], shown: usize) -> usize {
    let before = gaps.iter().enumerate().take_while(|(i, g)| **g + i * GAP.len_utf8() < shown).count();
    (shown - (GAP.len_utf8() * before).min(shown)).max(before.checked_sub(1).map_or(0, |i| gaps[i]))
}

fn mark(look: &Look, size: f32, kind: Kind, dark: bool) -> Mark {
    let ground = look.marker.map_or(if dark { DARK } else { Color::WHITE }, color);
    let own = look.color.map(color).or(look.marker.map(|_| ground.contrasting()));
    Mark {
        weight: look.bold.then_some(Weight::Bold),
        italic: look.italic,
        scale: Some(look.size.unwrap_or(kind.size()) / size),
        color: own.map(|c| readable(c, ground)),
        ..Mark::PLAIN
    }
}

/// The paper when colors are dark.
pub const DARK: Color = Color::hex(0x232326);

impl Laid {
    pub fn new(shaper: &mut impl Shaper, p: &Para, width: f32, room: f32, dark: bool) -> Self {
        let indent = STEP * f32::from(p.set.level + u8::from(p.set.list != List::None));
        // Something always fits, however far a list goes.
        let indent = indent.min(0.6 * width);
        let width = width - indent;
        let size = p.looks.iter().map(|l| l.1.size.unwrap_or(p.set.kind.size())).fold(4.0, f32::max);
        let style = TextStyle { line_height: LINE, ..TextStyle::new(size) }.weight(if p.set.kind.is_bold() { Weight::Semibold } else { Weight::Regular });
        if let Some(own) = &p.picture {
            let k = (width / own.width.max(1.0)).min(room / own.height.max(1.0)).min(1.0);
            let size = vec2(own.width, own.height) * k;
            let empty = shaper.shape("", &[], &style, width);
            let shift = side(p.set.side, width - size.x);
            let row = Row { range: 0..p.len(), top: 0.0, height: size.y, base: size.y, shift, wide: Vec::new() };
            return Self { text: empty.clone(), plain: empty, gaps: Vec::new(), rows: vec![row], picture: Some(size), height: size.y, indent };
        }
        let gaps = words::breaks(&p.text, Dictionary::system());
        let mut text = String::with_capacity(p.len() + gaps.len() * GAP.len_utf8());
        let mut start = 0;
        for g in &gaps {
            text.push_str(&p.text[start..*g]);
            text.push(GAP);
            start = *g;
        }
        text.push_str(&p.text[start..]);
        let spans: Vec<Span> =
            p.parts(0..p.len()).map(|(r, l)| Span::new(shown_start(&gaps, r.start)..shown_start(&gaps, r.end), mark(&l, size, p.set.kind, dark))).collect();
        let plain = shaper.shape(&text, &spans, &style, width);
        let mut whole = None;
        let mut rows = Vec::with_capacity(plain.lines.len());
        let count = plain.lines.len();
        let mut top = 0.0;
        for (i, l) in plain.lines.iter().enumerate() {
            let from = if i == 0 { 0 } else { real(&gaps, l.start) };
            let to = plain.lines.get(i + 1).map_or(p.len(), |n| real(&gaps, n.start));
            let height = l.rect.height().max(1.0);
            let base = plain.glyphs.get(l.glyphs.clone()).and_then(<[_]>::first).map_or(top + 0.72 * height, |g| g.position.y - l.rect.min.y + top);
            let seen = p.text[from..to].trim_end();
            let end = plain.caret(shown(&gaps, from + seen.len()).min(l.end)).min.x;
            let free = (width - end).max(0.0);
            let mut row = Row { range: from..to, top, height, base, shift: side(p.set.side, free), wide: Vec::new() };
            if p.set.side == Side::Both && i + 1 < count && free > 0.0 {
                let begin = seen.len() - seen.trim_start().len();
                let spaces: Vec<usize> = seen.match_indices(' ').map(|(i, _)| i).filter(|i| *i >= begin).collect();
                // A line with few words would be torn apart.
                if !spaces.is_empty() && free / (spaces.len() as f32) < 2.5 * size {
                    let each = free / spaces.len() as f32;
                    row.wide = spaces.iter().enumerate().map(|(n, i)| (from + i + 1, each * (n + 1) as f32)).collect();
                }
            }
            if row.shift > 0.0 || !row.wide.is_empty() || top != l.rect.min.y {
                let whole = whole.get_or_insert_with(|| (*plain).clone());
                let stops: Vec<(f32, f32)> = row.wide.iter().map(|(b, d)| (plain.caret(shown_start(&gaps, *b)).min.x, *d)).collect();
                for g in &mut whole.glyphs[l.glyphs.clone()] {
                    let more = stops.iter().rev().find(|s| g.position.x >= s.0 - 0.01).map_or(0.0, |s| s.1);
                    g.position = vec2(g.position.x + row.shift + more, g.position.y - l.rect.min.y + top);
                }
            }
            top += height;
            rows.push(row);
        }
        // What is outside of its size is not drawn.
        if let Some(whole) = &mut whole {
            whole.size = whole.size.max(vec2(width, top));
        }
        Self { text: whole.map_or_else(|| plain.clone(), Arc::new), plain, gaps, rows, picture: None, height: top, indent }
    }

    /// The letters of some lines.
    fn letters(&self, rows: &Range<usize>) -> Arc<TextLayout> {
        if *rows == (0..self.rows.len()) || self.picture.is_some() {
            return self.text.clone();
        }
        let of = |i: usize| self.plain.lines[i].glyphs.clone();
        let glyphs = self.text.glyphs[of(rows.start).start..of(rows.end - 1).end].to_vec();
        let mut part = (*self.text).clone();
        part.glyphs = glyphs;
        Arc::new(part)
    }

    /// The line of a place. At the end of a line it is the next one.
    pub fn row_of(&self, at: usize) -> usize {
        self.rows.iter().rposition(|r| r.range.start <= at).unwrap_or(0)
    }

    fn x_in(&self, row: usize, at: usize) -> f32 {
        let r = &self.rows[row];
        if let Some(size) = self.picture {
            return self.indent + r.shift + if at > 0 { size.x } else { 0.0 };
        }
        let line = &self.plain.lines[row];
        // The end of a line is on it, though the next one begins there too.
        let own = shown(&self.gaps, at.min(r.range.end));
        let x = if own >= line.end {
            let from = self.plain.selection(line.start, line.end);
            from.iter().filter(|s| s.min.y == line.rect.min.y).map(|s| s.max.x).fold(0.0, f32::max)
        } else {
            self.plain.caret(own).min.x
        };
        let more = r.wide.iter().rev().find(|w| at >= w.0).map_or(0.0, |w| w.1);
        self.indent + r.shift + x + more
    }

    /// Where the caret stands, from the corner of the paragraph.
    pub fn caret(&self, at: usize) -> Rect {
        let row = self.row_of(at);
        rect(self.x_in(row, at), self.rows[row].top, 0.0, self.rows[row].height)
    }

    /// From where to where a part of a line goes.
    pub fn span(&self, row: usize, part: &Range<usize>) -> (f32, f32) {
        (self.x_in(row, part.start), self.x_in(row, part.end))
    }

    /// The place in a line that is the nearest to a point.
    pub fn at(&self, row: usize, x: f32) -> usize {
        let r = &self.rows[row];
        let x = x - self.indent - r.shift;
        if let Some(size) = self.picture {
            return if x > 0.5 * size.x { r.range.end } else { 0 };
        }
        let stops = r.wide.iter().map(|(b, d)| (self.plain.caret(shown_start(&self.gaps, *b)).min.x, *d));
        let more = stops.filter(|(s, d)| x >= s + d - 0.5).map(|s| s.1).next_back().unwrap_or(0.0);
        let line = &self.plain.lines[row];
        let at = real(&self.gaps, self.plain.index_at(vec2(x - more, line.rect.center().y)));
        let last = if row + 1 < self.rows.len() { self.rows[row + 1].range.start.saturating_sub(1) } else { r.range.end };
        at.clamp(r.range.start, last.max(r.range.start))
    }
}

/// The byte in a layout right behind the gap before a letter.
fn shown_start(gaps: &[usize], at: usize) -> usize {
    shown(gaps, at)
}

fn side(side: Side, free: f32) -> f32 {
    match side {
        Side::Left | Side::Both => 0.0,
        Side::Center => 0.5 * free.max(0.0),
        Side::Right => free.max(0.0),
    }
}

/// The paragraphs of a cell, with the space before each.
type Stack = Vec<(usize, Rc<Laid>, f32)>;

/// Lines of a paragraph on a page.
#[derive(Clone, Debug)]
pub struct Piece {
    pub para: usize,
    pub rows: Range<usize>,
    /// Where the paragraph begins on the page. When its first lines are on the page before, that
    /// is above this one.
    pub at: Vec2,
    pub laid: Rc<Laid>,
    /// The letters of these lines, as far from `at` as they are in the paragraph.
    pub text: Arc<TextLayout>,
    /// The number or bullet before the first line.
    pub sign: Option<String>,
}

impl Piece {
    pub fn top(&self) -> f32 {
        self.at.y + self.laid.rows[self.rows.start].top
    }

    pub fn bottom(&self) -> f32 {
        let last = &self.laid.rows[self.rows.end - 1];
        self.at.y + last.top + last.height
    }
}

/// One page.
#[derive(Clone, Debug, Default)]
pub struct Leaf {
    pub pieces: Vec<Piece>,
    /// The lines around cells: from where to where.
    pub rules: Vec<(Vec2, Vec2)>,
    /// The cells on it, and where they are.
    pub cells: Vec<(Cell, Rect)>,
}

type Key = (usize, u32);

/// All pages, as far as they are ready.
#[derive(Default)]
pub struct Pages {
    pub leaves: Vec<Leaf>,
    pub page: Option<Page>,
    /// Where each paragraph begins: its page and its piece.
    pub place: Vec<(u32, u32)>,
    pub ready: bool,
    kept: HashMap<Key, (Arc<Para>, Rc<Laid>, u64)>,
    turn: u64,
    dark: bool,
}

/// What is being put on pages.
struct Flow<'a, S> {
    shaper: &'a mut S,
    doc: &'a Doc,
    page: Page,
    numbers: Vec<u32>,
    leaves: Vec<Leaf>,
    place: Vec<(u32, u32)>,
    y: f32,
    made: usize,
}

/// The bullet or number of a paragraph in a list.
pub fn sign(list: List, level: u8, number: u32) -> String {
    match (list, level % 3) {
        (List::None, _) => String::new(),
        (List::Bullets, 0) => "•".into(),
        (List::Bullets, 1) => "◦".into(),
        (List::Bullets, _) => "▪".into(),
        (List::Numbers, 1) => {
            let (mut n, mut s) = (number.max(1), String::new());
            while n > 0 {
                s.insert(0, char::from(b'a' + ((n - 1) % 26) as u8));
                n = (n - 1) / 26;
            }
            s + "."
        }
        (List::Numbers, 2) => {
            const PARTS: [(u32, &str); 13] = [
                (1000, "m"),
                (900, "cm"),
                (500, "d"),
                (400, "cd"),
                (100, "c"),
                (90, "xc"),
                (50, "l"),
                (40, "xl"),
                (10, "x"),
                (9, "ix"),
                (5, "v"),
                (4, "iv"),
                (1, "i"),
            ];
            let (mut n, mut s) = (number % 4000, String::new());
            for (value, letters) in PARTS {
                while n >= value {
                    s.push_str(letters);
                    n -= value;
                }
            }
            s + "."
        }
        (List::Numbers, _) => format!("{number}."),
    }
}

impl Pages {
    /// Puts a document on pages. What stayed the same since the last time is not laid out again.
    /// After `budget` it stops, and the next call goes on; until then [`Pages::ready`] is false.
    pub fn update(&mut self, shaper: &mut impl Shaper, doc: &Doc, dark: bool, budget: Duration) {
        const FEW: usize = 40;
        if self.dark != dark {
            self.kept.clear();
        }
        (self.dark, self.turn) = (dark, self.turn + 1);
        let start = Instant::now();
        let mut f = Flow {
            shaper,
            doc,
            page: doc.page,
            numbers: doc.numbers(),
            leaves: vec![Leaf::default()],
            place: Vec::with_capacity(doc.paras.len()),
            y: doc.page.margins[1],
            made: 0,
        };
        let mut i = 0;
        let mut whole = true;
        while i < doc.paras.len() {
            if f.made > FEW && start.elapsed() > budget {
                whole = false;
                break;
            }
            i = if doc.paras[i].cell.is_some() { self.table(&mut f, i) } else { self.body(&mut f, i) };
        }
        let Flow { leaves, place, .. } = f;
        (self.leaves, self.place, self.ready, self.page) = (leaves, place, whole, Some(doc.page));
        // Layouts that were not needed for a while go.
        if whole && self.kept.len() > 2 * doc.paras.len() + 100 {
            let turn = self.turn;
            self.kept.retain(|_, k| k.2 + 3 > turn);
        }
    }

    fn laid(&mut self, f: &mut Flow<'_, impl Shaper>, i: usize, width: f32) -> Rc<Laid> {
        let p = &f.doc.paras[i];
        let key = (Arc::as_ptr(p) as usize, width.to_bits());
        if let Some(k) = self.kept.get_mut(&key) {
            k.2 = self.turn;
            return k.1.clone();
        }
        f.made += 1;
        let laid = Rc::new(Laid::new(f.shaper, p, width, f.page.room().1, self.dark));
        // The paragraph is kept too, so nothing else gets its address.
        self.kept.insert(key, (p.clone(), laid.clone(), self.turn));
        laid
    }

    fn body(&mut self, f: &mut Flow<'_, impl Shaper>, i: usize) -> usize {
        let (p, page) = (&f.doc.paras[i], f.page);
        let (width, _) = page.room();
        let (top, bottom) = (page.margins[1], page.height - page.margins[3]);
        let laid = self.laid(f, i, width);
        let (above, below) = p.set.kind.space();
        if p.set.breaks && f.has_some() {
            f.next();
        } else if f.y > top {
            f.y += above;
        }
        // A heading stays with what follows it.
        let mut needs = laid.rows.iter().take(2).map(|r| r.height).sum::<f32>();
        if p.set.kind != Kind::Body {
            needs = laid.height + below;
            if let Some(next) = f.doc.paras.get(i + 1).filter(|n| n.cell.is_none() && n.set.kind == Kind::Body) {
                needs += if next.picture.is_some() { self.laid(f, i + 1, width).height } else { 1.4 * Kind::Body.size() };
            }
        }
        if f.y > top && f.y + needs.min(bottom - top) > bottom + 0.1 {
            f.next();
        }
        let mut from = 0;
        while from < laid.rows.len() {
            let start = laid.rows[from].top;
            let fits = laid.rows[from..].iter().take_while(|r| f.y + r.top + r.height - start <= bottom + 0.1).count();
            if fits == 0 && f.y > top {
                f.next();
                continue;
            }
            let to = from + fits.max(1);
            f.put(i, &laid, from..to, vec2(page.margins[0], f.y - start));
            f.y += laid.rows[to - 1].top + laid.rows[to - 1].height - start;
            from = to;
            if from < laid.rows.len() {
                f.next();
            }
        }
        f.y += below;
        i + 1
    }

    fn table(&mut self, f: &mut Flow<'_, impl Shaper>, first: usize) -> usize {
        let doc = f.doc;
        let Some((id, table)) = doc.paras[first].cell.and_then(|c| Some((c.table, doc.tables.get(&c.table)?))) else { return first + 1 };
        let page = f.page;
        let (width, room) = page.room();
        let (top, bottom) = (page.margins[1], page.height - page.margins[3]);
        let mut edges = vec![page.margins[0]];
        for c in &table.cols {
            edges.push(edges[edges.len() - 1] + c * width);
        }
        let mut i = first;
        while let Some(row) = doc.paras.get(i).and_then(|p| p.cell).filter(|c| c.table == id).map(|c| c.row) {
            let mut cells: Vec<(Cell, Stack)> = Vec::new();
            while let Some(c) = doc.paras.get(i).and_then(|p| p.cell).filter(|c| c.table == id && c.row == row) {
                let wide = table.cols.get(usize::from(c.col)).map_or(40.0, |w| w * width);
                let laid = self.laid(f, i, (wide - 2.0 * PAD.0).max(8.0));
                match cells.last_mut() {
                    Some((last, all)) if *last == c => all.push((i, laid, 2.0)),
                    _ => cells.push((c, vec![(i, laid, 0.0)])),
                }
                i += 1;
            }
            // Which paragraph and line of each cell comes next.
            let mut next = vec![(0, 0); cells.len()];
            loop {
                let rest = |(n, (_, all)): (&(usize, usize), &(Cell, Stack))| {
                    all.iter()
                        .enumerate()
                        .skip(n.0)
                        .map(|(k, (_, l, s))| if k == n.0 { l.height - l.rows.get(n.1).map_or(l.height, |r| r.top) } else { l.height + s })
                        .sum::<f32>()
                };
                let high = next.iter().zip(&cells).map(rest).fold(0.0, f32::max) + 2.0 * PAD.1;
                let begun = next.iter().any(|n| *n != (0, 0));
                if f.y + high > bottom + 0.1 && f.y > top && (high <= room && !begun || f.y + 40.0 > bottom) {
                    f.next();
                    continue;
                }
                let start = f.y;
                let mut end = start + 2.0 * PAD.1;
                let mut done = true;
                for (n, (cell, all)) in next.iter_mut().zip(&cells) {
                    let mut y = start + PAD.1;
                    let x = edges.get(usize::from(cell.col)).copied().unwrap_or(page.margins[0]) + PAD.0;
                    let mut any = false;
                    while let Some((para, laid, space)) = all.get(n.0) {
                        y += if n.1 == 0 && any { *space } else { 0.0 };
                        let above = laid.rows[n.1].top;
                        let mut fits = laid.rows[n.1..].iter().take_while(|r| y + r.top + r.height - above + PAD.1 <= bottom + 0.1).count();
                        if fits == 0 && !any && start <= top {
                            fits = 1;
                        }
                        if fits == 0 {
                            break;
                        }
                        any = true;
                        let to = n.1 + fits;
                        f.put(*para, laid, n.1..to, vec2(x, y - above));
                        let last = &laid.rows[to - 1];
                        y += last.top + last.height - above;
                        *n = if to < laid.rows.len() { (n.0, to) } else { (n.0 + 1, 0) };
                        if to < laid.rows.len() {
                            break;
                        }
                    }
                    done &= n.0 >= all.len();
                    end = end.max(y + PAD.1);
                }
                let (left, right) = (edges[0], edges[edges.len() - 1]);
                let leaf = f.leaves.last_mut().expect("there is always a page");
                leaf.rules.extend([(vec2(left, start), vec2(right, start)), (vec2(left, end), vec2(right, end))]);
                leaf.rules.extend(edges.iter().map(|x| (vec2(*x, start), vec2(*x, end))));
                leaf.cells.extend(cells.iter().filter_map(|(c, _)| {
                    let k = usize::from(c.col);
                    Some((*c, Rect::from_min_max(vec2(*edges.get(k)?, start), vec2(*edges.get(k + 1)?, end))))
                }));
                f.y = end;
                if done {
                    break;
                }
                f.next();
            }
        }
        f.y += Kind::Body.space().1;
        i.max(first + 1)
    }

    /// The page and the area of the caret at a place, if it is laid out already.
    pub fn caret(&self, para: usize, at: usize) -> Option<(usize, Rect)> {
        let (leaf, piece) = self.piece_of(para, at)?;
        let p = &self.leaves[leaf].pieces[piece];
        Some((leaf, p.laid.caret(at).translate(p.at)))
    }

    /// The page and the piece with a place of a paragraph.
    pub fn piece_of(&self, para: usize, at: usize) -> Option<(usize, usize)> {
        let (leaf, piece) = *self.place.get(para)?;
        let (mut leaf, first) = (leaf as usize, piece as usize);
        let row = self.leaves.get(leaf)?.pieces.get(first)?.laid.row_of(at);
        let mut from = first;
        loop {
            let all = &self.leaves.get(leaf)?.pieces;
            if let Some(i) = all[from..].iter().position(|p| p.para == para && p.rows.contains(&row)) {
                return Some((leaf, from + i));
            }
            (leaf, from) = (leaf + 1, 0);
        }
    }

    /// The place that is the nearest to a point of a page.
    pub fn at(&self, leaf: usize, p: Vec2) -> Option<(usize, usize)> {
        let own = self.leaves.get(leaf)?;
        let cell = own.cells.iter().find(|c| c.1.contains(p)).map(|c| c.1);
        let near = |x: &&Piece| {
            let inside = cell.is_none_or(|c| c.contains(x.at + vec2(1.0, x.top() - x.at.y + 1.0)));
            let gap = (x.top() - p.y).max(p.y - x.bottom()).max(0.0);
            // Next to a table, the cell in that row is meant.
            let side = if cell.is_none() { (x.at.x - p.x).max(0.0) * 0.01 } else { 0.0 };
            ((!inside) as u8, gap + side)
        };
        let piece = own.pieces.iter().min_by(|a, b| {
            let (a, b) = (near(a), near(b));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        })?;
        let y = p.y - piece.at.y;
        let row = piece.rows.clone().find(|r| y < piece.laid.rows[*r].top + piece.laid.rows[*r].height).unwrap_or(piece.rows.end - 1);
        Some((piece.para, piece.laid.at(row, p.x - piece.at.x)))
    }
}

impl<S> Flow<'_, S> {
    fn has_some(&self) -> bool {
        self.leaves.last().is_some_and(|l| !l.pieces.is_empty())
    }

    fn next(&mut self) {
        self.leaves.push(Leaf::default());
        self.y = self.page.margins[1];
    }

    fn put(&mut self, para: usize, laid: &Rc<Laid>, rows: Range<usize>, at: Vec2) {
        let set = self.doc.paras[para].set;
        let sign = (rows.start == 0 && set.list != List::None).then(|| sign(set.list, set.level, self.numbers[para]));
        let leaf = self.leaves.len() - 1;
        let own = &mut self.leaves[leaf].pieces;
        if rows.start == 0 {
            // Paragraphs come in their order, so this is the place of this one.
            self.place.push((leaf as u32, own.len() as u32));
        }
        own.push(Piece { para, text: laid.letters(&rows), rows, at, laid: laid.clone(), sign });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{Set, pos};

    fn fonts() -> alovira::text::TextEngine {
        let font = |name| std::fs::read(format!("{}/../../../ochre-os/assets/fonts/{name}.ttf", env!("CARGO_MANIFEST_DIR"))).expect("the font");
        alovira::text::TextEngine::from_fonts([font("NotoSans-Regular"), font("NotoSansThai-Regular")])
    }

    fn laid(p: &Para, width: f32) -> Laid {
        Laid::new(&mut fonts(), p, width, 600.0, false)
    }

    fn pages(doc: &Doc) -> Pages {
        let mut p = Pages::default();
        p.update(&mut fonts(), doc, false, Duration::from_secs(600));
        assert!(p.ready);
        assert_eq!(p.place.len(), doc.paras.len());
        // Every line is there once, and in its order.
        let mut next = vec![0; doc.paras.len()];
        for l in &p.leaves {
            for x in &l.pieces {
                assert_eq!(x.rows.start, next[x.para]);
                next[x.para] = x.rows.end;
                assert!(x.bottom() <= doc.page.height - doc.page.margins[3] + 0.5 || x.rows.len() == 1, "{} {}", x.bottom(), x.para);
            }
        }
        for (i, n) in next.iter().enumerate() {
            let (leaf, piece) = p.place[i];
            assert_eq!(*n, p.leaves[leaf as usize].pieces[piece as usize].laid.rows.len(), "paragraph {i}");
        }
        p
    }

    fn text(n: usize) -> String {
        "The quick brown fox jumps over the lazy dog. ".repeat(n)
    }

    #[test]
    fn lines_stand_on_their_side() {
        let set = |side| Set { side, ..Set::default() };
        let of = |side| laid(&Para::new("some words", Look::PLAIN, set(side)), 300.0);
        let (l, c, r) = (of(Side::Left), of(Side::Center), of(Side::Right));
        let wide = l.caret(10).min.x;
        assert!(wide > 20.0 && (r.caret(10).min.x - 300.0).abs() < 0.5 && (c.caret(0).min.x - 0.5 * (300.0 - wide)).abs() < 0.5);
        assert_eq!((c.at(0, 0.0), c.at(0, 299.0), r.at(0, 299.0)), (0, 10, 10));
        // With both sides straight, all lines but the last end at the right.
        let p = Para::new(text(6), Look::PLAIN, set(Side::Both));
        let b = laid(&p, 300.0);
        assert!(b.rows.len() > 3);
        for (i, r) in b.rows.iter().enumerate().take(b.rows.len() - 1) {
            let end = r.range.start + p.text[r.range.clone()].trim_end().len();
            assert!((b.span(i, &(r.range.start..end)).1 - 300.0).abs() < 1.0, "line {i}");
        }
        for at in (0..p.len()).step_by(7) {
            let c = b.caret(at);
            assert_eq!(b.at(b.row_of(at), c.min.x + 0.1), at);
        }
    }

    #[test]
    fn thai_lines_end_between_words() {
        let p = Para::new("ภาษาไทยเขียนติดกันโดยไม่มีช่องว่างระหว่างคำ ".repeat(5), Look::PLAIN, Set::default());
        let l = laid(&p, 200.0);
        assert!(l.rows.len() > 3);
        for r in &l.rows[1..] {
            let first = p.text[r.range.start..].chars().next().expect("a letter");
            assert!(!words::is_mark(first), "{:?}", &p.text[r.range.clone()]);
        }
        // The pointer takes a letter and the sara am behind it as one; only the keys go between them.
        let stop = |i: usize| words::after(&p.text, words::before(&p.text, i)) == i && !p.text[i..].starts_with('ำ');
        for (at, _) in p.text.char_indices().filter(|(i, _)| stop(*i)) {
            let c = l.caret(at);
            assert_eq!(l.at(l.row_of(at), c.min.x + 0.05), at);
        }
    }

    #[test]
    fn letters_that_are_moved_are_inside_of_the_size() {
        for side in [Side::Center, Side::Right, Side::Both] {
            let p = Para::new(text(4), Look::PLAIN, Set { side, ..Set::default() });
            let l = laid(&p, 150.0);
            for (i, r) in l.rows.iter().enumerate() {
                let seen = r.range.start + p.text[r.range.clone()].trim_end().len();
                assert!(l.span(i, &(r.range.start..seen)).1 <= l.text.size.x + 0.01 && r.top + r.height <= l.text.size.y + 0.01, "{side:?} {i}");
            }
        }
    }

    #[test]
    fn long_documents_get_more_pages() {
        let mut d = Doc::of((0..80).map(|i| Para::new(text(i % 9), Look::PLAIN, Set::default())).collect());
        let p = pages(&d);
        assert!(p.leaves.len() >= 4, "{}", p.leaves.len());
        d.arrange(1, 1, &|s| s.breaks = true);
        let q = pages(&d);
        assert_eq!((q.place[0].0, q.place[1].0), (0, 1));
        let (leaf, c) = q.caret(40, 3).expect("a place");
        assert_eq!(q.at(leaf, c.center() + vec2(0.1, 0.0)), Some((40, 3)));
    }

    #[test]
    fn a_heading_stays_with_its_text() {
        for n in 30..60 {
            let mut d = Doc::of((0..n + 3).map(|_| Para::new("line", Look::PLAIN, Set::default())).collect());
            d.arrange(n, n, &|s| s.kind = Kind::One);
            let p = pages(&d);
            assert_eq!(p.place[n].0, p.place[n + 1].0, "after {n} lines");
        }
    }

    #[test]
    fn tables_go_over_pages() {
        let mut d = Doc::default();
        d.put_table(pos(0, 0), 60, 3).expect("a table");
        let p = pages(&d);
        assert!(p.leaves.len() == 2 && p.leaves.iter().map(|l| l.cells.len()).sum::<usize>() == 180);
        // A cell that is higher than a page.
        let mut d = Doc::default();
        d.put_table(pos(0, 0), 2, 2).expect("a table");
        d.insert(pos(1, 0), &text(100), Look::PLAIN);
        let p = pages(&d);
        assert!(p.leaves.len() >= 2);
        let (leaf, c) = p.caret(1, 4000).expect("a place");
        assert!(leaf > 0);
        assert_eq!(p.at(leaf, c.center() + vec2(0.1, 0.0)), Some((1, 4000)));
    }

    #[test]
    fn narrow_pages_and_large_things_come_to_an_end() {
        let picture = crate::doc::Picture { file: [0u8].as_slice().into(), width: 9000.0, height: 90000.0 };
        let big = Look { size: Some(190.0), ..Look::PLAIN };
        let set = Set { list: List::Numbers, level: 8, ..Set::default() };
        let mut d = Doc::of(vec![Para::new("Wide", big, set), Para::of_picture(picture, Set::default())]);
        d.page = Page { width: 1.0, height: f32::NAN, margins: [900.0, -4.0, 1.0, 0.0] }.sane();
        d.put_table(pos(0, 2), 2, 30).expect("a table");
        d.insert(pos(2, 0), "กี่ WWWW", big);
        assert!(!pages(&d).leaves.is_empty());
    }

    #[test]
    fn signs_of_lists() {
        assert_eq!([1, 26, 27, 703].map(|n| sign(List::Numbers, 1, n)), ["a.", "z.", "aa.", "aaa."]);
        assert_eq!((sign(List::Numbers, 2, 1994), sign(List::Numbers, 3, 12)), ("mcmxciv.".into(), "12.".into()));
    }
}
