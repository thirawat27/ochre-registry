//! Formulas: from text to a tree and back, and what happens to their references when cells are
//! copied, moved, inserted or removed.

use std::ops::Range;

use crate::functions::{self, Function};
use crate::place::{Area, COLUMNS, Place, ROWS, Reference, at, column_of};
use crate::value::{Fault, Value};

/// Longest formula, as in files of the format .xlsx.
pub const LONGEST: usize = 8192;
/// How deep functions and brackets may lie in each other.
const DEEPEST: usize = 64;
/// Most signs in a row, such as `1+1+1`.
const MOST_IN_A_ROW: usize = 1000;

/// The sheets of a book by their names.
pub trait Names {
    fn id_of(&self, name: &str) -> Option<u32>;
    fn name_of(&self, id: u32) -> Option<&str>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Add,
    Subtract,
    Multiply,
    Divide,
    Power,
    Join,
    Equal,
    Unequal,
    Less,
    More,
    AtMost,
    AtLeast,
}

impl Sign {
    fn text(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Subtract => "-",
            Self::Multiply => "*",
            Self::Divide => "/",
            Self::Power => "^",
            Self::Join => "&",
            Self::Equal => "=",
            Self::Unequal => "<>",
            Self::Less => "<",
            Self::More => ">",
            Self::AtMost => "<=",
            Self::AtLeast => ">=",
        }
    }

    /// Higher ones are calculated first.
    fn rank(self) -> u8 {
        match self {
            Self::Power => 5,
            Self::Multiply | Self::Divide => 4,
            Self::Add | Self::Subtract => 3,
            Self::Join => 2,
            _ => 1,
        }
    }
}

/// A part of a formula. Without a sheet a reference is to the sheet of the formula.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Value(Value),
    Cell(Option<u32>, Reference),
    Area(Option<u32>, Reference, Reference),
    Minus(Box<Expr>),
    Plus(Box<Expr>),
    Percent(Box<Expr>),
    Brackets(Box<Expr>),
    Pair(Sign, Box<[Expr; 2]>),
    Call(&'static Function, Vec<Expr>),
    /// A name or a function that is not known, with its text.
    Unknown(String),
    /// An argument that was left out.
    Nothing,
}

/// Why something is no formula, and where that was seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wrong {
    /// It ends too early.
    Unfinished,
    At(usize),
    /// The function gets too many or too few values.
    Count(&'static str),
    TooLong,
}

#[derive(Clone, Debug, PartialEq)]
enum Token<'a> {
    Number(f64),
    Text(String),
    /// Letters, digits, `$`, `_` and `.`: a place, a function or true and false.
    Word(&'a str),
    /// The name of a sheet with its `!`.
    Sheet(String),
    Fault(Fault),
    Sign(Sign),
    Open,
    Close,
    Comma,
    Colon,
    Percent,
}

fn is_of_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '$' | '_' | '.') || notepad::words::is_mark(c)
}

/// The token at the start of a text that does not begin with a space, and its length.
fn token(text: &str) -> Option<(Token<'_>, usize)> {
    let c = text.chars().next()?;
    let one = |t| Some((t, 1));
    let sign = |s: Sign| Some((Token::Sign(s), s.text().len()));
    match c {
        '(' => one(Token::Open),
        ')' => one(Token::Close),
        ',' | ';' => one(Token::Comma),
        ':' => one(Token::Colon),
        '%' => one(Token::Percent),
        '+' => sign(Sign::Add),
        '-' => sign(Sign::Subtract),
        '*' => sign(Sign::Multiply),
        '/' => sign(Sign::Divide),
        '^' => sign(Sign::Power),
        '&' => sign(Sign::Join),
        '=' => sign(Sign::Equal),
        '<' if text.starts_with("<>") => sign(Sign::Unequal),
        '<' if text.starts_with("<=") => sign(Sign::AtMost),
        '>' if text.starts_with(">=") => sign(Sign::AtLeast),
        '<' => sign(Sign::Less),
        '>' => sign(Sign::More),
        '#' => {
            let f = Fault::ALL.into_iter().find(|f| text.get(..f.name().len()).is_some_and(|t| t.eq_ignore_ascii_case(f.name())))?;
            Some((Token::Fault(f), f.name().len()))
        }
        '"' | '\'' => {
            // Two quotes within stand for one.
            let (mut all, mut at) = (String::new(), 1);
            loop {
                let end = at + text[at..].find(c)?;
                all.push_str(&text[at..end]);
                at = end + 1;
                if !text[at..].starts_with(c) {
                    break;
                }
                all.push(c);
                at += 1;
            }
            match c {
                '"' => Some((Token::Text(all), at)),
                _ if text[at..].starts_with('!') => Some((Token::Sheet(all), at + 1)),
                _ => None,
            }
        }
        '0'..='9' | '.' => {
            let digits = |t: &str| t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
            let mut end = digits(text);
            if text[end..].starts_with('.') {
                end += 1 + digits(&text[end + 1..]);
            }
            if text[end..].starts_with(['e', 'E']) {
                let sign = usize::from(text[end + 1..].starts_with(['+', '-']));
                let power = digits(&text[end + 1 + sign..]);
                if power > 0 {
                    end += 1 + sign + power;
                }
            }
            // `2024 plan!A1` needs quotes, but `2024!A1` is common.
            if text[end..].starts_with('!') {
                return Some((Token::Sheet(text[..end].into()), end + 1));
            }
            Some((Token::Number(text[..end].parse().ok().filter(|n: &f64| n.is_finite())?), end))
        }
        c if is_of_word(c) => {
            let end = text.find(|c| !is_of_word(c)).unwrap_or(text.len());
            if text[end..].starts_with('!') { Some((Token::Sheet(text[..end].into()), end + 1)) } else { Some((Token::Word(&text[..end]), end)) }
        }
        _ => None,
    }
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    names: &'a dyn Names,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn peek(&mut self) -> Result<Option<(Token<'a>, usize)>, Wrong> {
        self.at += self.text[self.at..].len() - self.text[self.at..].trim_start().len();
        if self.at == self.text.len() {
            return Ok(None);
        }
        let unfinished = self.text[self.at..].starts_with('"');
        token(&self.text[self.at..]).map(Some).ok_or(if unfinished { Wrong::Unfinished } else { Wrong::At(self.at) })
    }

    fn take(&mut self) -> Result<Token<'a>, Wrong> {
        let (t, len) = self.peek()?.ok_or(Wrong::Unfinished)?;
        self.at += len;
        Ok(t)
    }

    fn take_if(&mut self, wanted: &Token) -> Result<bool, Wrong> {
        let next = self.peek()?;
        let is = next.as_ref().is_some_and(|(t, _)| t == wanted);
        if let Some((_, len)) = next.filter(|_| is) {
            self.at += len;
        }
        Ok(is)
    }

    /// Everything that binds at least this strongly.
    fn all(&mut self, rank: u8) -> Result<Expr, Wrong> {
        let mut left = self.one()?;
        let mut count = 0;
        while let Some((Token::Sign(s), len)) = self.peek()?
            && s.rank() >= rank
        {
            self.at += len;
            count += 1;
            if count > MOST_IN_A_ROW {
                return Err(Wrong::TooLong);
            }
            let right = self.all(s.rank() + 1)?;
            left = Expr::Pair(s, Box::new([left, right]));
        }
        Ok(left)
    }

    fn deeper<R>(&mut self, f: impl FnOnce(&mut Self) -> Result<R, Wrong>) -> Result<R, Wrong> {
        if self.depth == DEEPEST {
            return Err(Wrong::TooLong);
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    /// A value with the signs right before and behind it.
    fn one(&mut self) -> Result<Expr, Wrong> {
        if self.take_if(&Token::Sign(Sign::Subtract))? {
            return Ok(Expr::Minus(Box::new(self.deeper(Self::one)?)));
        }
        if self.take_if(&Token::Sign(Sign::Add))? {
            return Ok(Expr::Plus(Box::new(self.deeper(Self::one)?)));
        }
        let mut e = self.deeper(Self::simple)?;
        let mut count = 0;
        while self.take_if(&Token::Percent)? {
            count += 1;
            if count > DEEPEST {
                return Err(Wrong::TooLong);
            }
            e = Expr::Percent(Box::new(e));
        }
        Ok(e)
    }

    fn simple(&mut self) -> Result<Expr, Wrong> {
        self.peek()?;
        let start = self.at;
        match self.take()? {
            Token::Number(n) => {
                if self.take_if(&Token::Colon)? {
                    return self.rows(None, start);
                }
                Ok(Expr::Value(n.into()))
            }
            Token::Text(t) => Ok(Expr::Value(t.into())),
            Token::Fault(f) => Ok(Expr::Value(f.into())),
            Token::Open => {
                let e = self.all(0)?;
                self.close()?;
                Ok(Expr::Brackets(Box::new(e)))
            }
            Token::Sheet(name) => {
                let Some(id) = self.names.id_of(&name) else {
                    // The rest belongs to it all the same.
                    self.reference(None)?;
                    return Ok(Expr::Value(Fault::Reference.into()));
                };
                self.reference(Some(id))
            }
            Token::Word(w) => {
                if self.text[self.at..].starts_with('(') {
                    self.at += 1;
                    return self.call(w, start);
                }
                if w.eq_ignore_ascii_case("true") || w.eq_ignore_ascii_case("false") {
                    return Ok(Expr::Value(w.eq_ignore_ascii_case("true").into()));
                }
                self.at = start;
                self.reference(None)
            }
            _ => Err(Wrong::At(start)),
        }
    }

    /// A closing bracket. At the end of the formula it may be missing.
    fn close(&mut self) -> Result<(), Wrong> {
        match self.peek()? {
            None => Ok(()),
            Some((Token::Close, len)) => {
                self.at += len;
                Ok(())
            }
            Some(_) => Err(Wrong::At(self.at)),
        }
    }

    fn call(&mut self, name: &str, start: usize) -> Result<Expr, Wrong> {
        let mut args = Vec::new();
        if !self.take_if(&Token::Close)? {
            loop {
                args.push(match self.peek()? {
                    Some((Token::Comma | Token::Close, _)) => Expr::Nothing,
                    None if args.is_empty() => return Err(Wrong::Unfinished),
                    None => Expr::Nothing,
                    _ => self.all(0)?,
                });
                if args.len() > 255 {
                    return Err(Wrong::TooLong);
                }
                if !self.take_if(&Token::Comma)? {
                    break;
                }
            }
            self.close()?;
        }
        let Some(f) = functions::find(name) else { return Ok(Expr::Unknown(self.text[start..self.at].trim_end().into())) };
        if (f.least..=f.most).contains(&args.len()) { Ok(Expr::Call(f, args)) } else { Err(Wrong::Count(f.name)) }
    }

    /// A cell, an area, or the name of something else.
    fn reference(&mut self, sheet: Option<u32>) -> Result<Expr, Wrong> {
        self.peek()?;
        let start = self.at;
        let word = match self.take()? {
            Token::Word(w) => w,
            Token::Number(_) if self.take_if(&Token::Colon)? => return self.rows(sheet, start),
            Token::Fault(f) => return Ok(Expr::Value(f.into())),
            _ => return Err(Wrong::At(start)),
        };
        if word.strip_prefix('$').is_some_and(|w| w.starts_with(|c: char| c.is_ascii_digit())) && self.take_if(&Token::Colon)? {
            return self.rows(sheet, start);
        }
        let from = Reference::parse(word);
        let whole = column(word);
        if from.is_none() && whole.is_none() || !self.take_if(&Token::Colon)? {
            return Ok(match from {
                Some(r) => Expr::Cell(sheet, r),
                None if sheet.is_some() => return Err(Wrong::At(start)),
                None => Expr::Unknown(word.into()),
            });
        }
        self.peek()?;
        let second = self.at;
        let Token::Word(word) = self.take()? else { return Err(Wrong::At(second)) };
        let ends = match (from, Reference::parse(word), whole, column(word)) {
            (Some(a), Some(b), ..) => (a, b),
            (_, _, Some(a), Some(b)) => {
                (Reference { place: at(0, a.0), fixed_col: a.1, fixed_row: false }, Reference { place: at(ROWS - 1, b.0), fixed_col: b.1, fixed_row: false })
            }
            _ => return Err(Wrong::At(second)),
        };
        Ok(area(sheet, ends.0, ends.1))
    }

    /// `2:9`, of which the first number and the colon were read.
    fn rows(&mut self, sheet: Option<u32>, start: usize) -> Result<Expr, Wrong> {
        let row = |t: &str| {
            let (fixed, t) = t.strip_prefix('$').map_or((false, t), |t| (true, t));
            t.trim().trim_end_matches(':').trim().parse::<u32>().ok()?.checked_sub(1).filter(|r| *r < ROWS).map(|r| (r, fixed))
        };
        let first = row(&self.text[start..self.at]).ok_or(Wrong::At(start))?;
        self.peek()?;
        let second = self.at;
        self.take()?;
        let last = row(&self.text[second..self.at]).ok_or(Wrong::At(second))?;
        let end = |(r, fixed), c| Reference { place: at(r, c), fixed_row: fixed, fixed_col: false };
        Ok(area(sheet, end(first, 0), end(last, COLUMNS - 1)))
    }
}

/// `A` or `$A`
fn column(word: &str) -> Option<(u32, bool)> {
    let (fixed, name) = word.strip_prefix('$').map_or((false, word), |w| (true, w));
    column_of(name).map(|c| (c, fixed))
}

/// An area with its corners in order. What is fixed goes along with its row or column.
fn area(sheet: Option<u32>, mut a: Reference, mut b: Reference) -> Expr {
    if a.place.row > b.place.row {
        std::mem::swap(&mut a.place.row, &mut b.place.row);
        std::mem::swap(&mut a.fixed_row, &mut b.fixed_row);
    }
    if a.place.col > b.place.col {
        std::mem::swap(&mut a.place.col, &mut b.place.col);
        std::mem::swap(&mut a.fixed_col, &mut b.fixed_col);
    }
    Expr::Area(sheet, a, b)
}

/// Reads a formula without its `=`.
pub fn parse(text: &str, names: &dyn Names) -> Result<Expr, Wrong> {
    if text.len() > LONGEST {
        return Err(Wrong::TooLong);
    }
    let mut p = Parser { text, at: 0, names, depth: 0 };
    let e = p.all(0)?;
    match p.peek()? {
        None => Ok(e),
        Some(_) => Err(Wrong::At(p.at)),
    }
}

/// The references in a text that is still being written: where each stands, its sheet and its area.
pub fn references(text: &str, names: &dyn Names) -> Vec<(Range<usize>, Option<u32>, Area)> {
    let mut all = Vec::new();
    // The sheet and the first corner of what is being read, and where it begins.
    let mut sheet: Option<(usize, Option<u32>)> = None;
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let gap = rest.len() - rest.trim_start().len();
        if gap > 0 {
            (at, sheet) = (at + gap, None);
            continue;
        }
        let Some((t, len)) = token(rest) else {
            at += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        };
        match t {
            Token::Sheet(name) => {
                sheet = Some((at, names.id_of(&name)));
                at += len;
                continue;
            }
            Token::Word(_) | Token::Number(_) => {
                let (start, id) = sheet.map_or((at, Some(None)), |(s, id)| (s, id.map(Some)));
                // An area is longer than its first corner.
                let both =
                    rest[len..].strip_prefix(':').and_then(|r| Some(len + 1 + token(r)?.1)).filter(|end| Area::parse(&rest[..*end].replace('$', "")).is_some());
                let end = both.unwrap_or(len);
                let is_call = rest[end..].starts_with('(');
                let plain = matches!(t, Token::Word(_)) || both.is_some();
                if let (Some(id), Some(area)) = (id, Area::parse(&rest[..end].replace('$', "")).filter(|_| plain && !is_call)) {
                    all.push((start..at + end, id, area));
                }
                at += end;
            }
            _ => at += len,
        }
        sheet = None;
    }
    all
}

/// The name of a sheet as it stands in a formula.
pub fn quoted(name: &str) -> String {
    let plain = !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_alphanumeric() || c == '_' || notepad::words::is_mark(c))
        && Reference::parse(name).is_none();
    if plain { name.into() } else { format!("'{}'", name.replace('\'', "''")) }
}

/// Rows or columns that are inserted into a sheet or taken out of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shift {
    pub sheet: u32,
    pub rows: bool,
    pub at: u32,
    /// Below zero they are removed.
    pub count: i64,
}

impl Shift {
    /// Where a row or column is afterwards. Nothing when it was removed or does not fit any more.
    pub fn moved(&self, i: u32) -> Option<u32> {
        let i = i64::from(i);
        let (from, most) = (i64::from(self.at), i64::from(if self.rows { ROWS } else { COLUMNS }));
        if i < from {
            return Some(i as u32);
        }
        if i < from - self.count {
            return None;
        }
        Some(i + self.count).filter(|i| *i < most).map(|i| i as u32)
    }

    /// The first and the last row or column of an area afterwards.
    pub fn span(&self, from: u32, to: u32) -> Option<(u32, u32)> {
        let most = if self.rows { ROWS } else { COLUMNS } - 1;
        if self.count >= 0 {
            let a = self.moved(from)?;
            return Some((a, self.moved(to).unwrap_or(most)));
        }
        let end = self.at + (-self.count) as u32;
        let a = if from >= self.at && from < end { self.at } else { self.moved(from)? };
        let b = if to >= self.at && to < end { self.at.checked_sub(1)? } else { self.moved(to)? };
        (a <= b).then_some((a, b))
    }
}

impl Expr {
    /// The formula without its `=`. For a file, new functions get the mark that they have there.
    pub fn text(&self, names: &dyn Names, file: bool) -> String {
        let mut out = String::new();
        self.write(&mut out, names, file);
        out
    }

    fn write(&self, out: &mut String, names: &dyn Names, file: bool) {
        let sheet = |out: &mut String, id: &Option<u32>| match id.map(|id| names.name_of(id)) {
            None => true,
            Some(Some(name)) => {
                // Other programs want quotes where they are not needed here.
                out.push_str(&if file { format!("'{}'", name.replace('\'', "''")) } else { quoted(name) });
                out.push('!');
                true
            }
            Some(None) => {
                out.push_str(Fault::Reference.name());
                false
            }
        };
        match self {
            Self::Value(Value::Text(t)) => {
                out.push('"');
                out.push_str(&t.replace('"', "\"\""));
                out.push('"');
            }
            Self::Value(v) => out.push_str(&v.plain()),
            Self::Cell(id, r) => {
                if sheet(out, id) {
                    out.push_str(&r.name());
                }
            }
            Self::Area(id, a, b) => {
                if sheet(out, id) {
                    let whole = Area { from: a.place, to: b.place };
                    let parts = match () {
                        () if whole.is_columns() => [a.column(), b.column()],
                        () if whole.is_rows() => [a.row(), b.row()],
                        () => [a.name(), b.name()],
                    };
                    out.push_str(&parts.join(":"));
                }
            }
            Self::Minus(e) => {
                out.push('-');
                e.write(out, names, file);
            }
            Self::Plus(e) => {
                out.push('+');
                e.write(out, names, file);
            }
            Self::Percent(e) => {
                e.write(out, names, file);
                out.push('%');
            }
            Self::Brackets(e) => {
                out.push('(');
                e.write(out, names, file);
                out.push(')');
            }
            Self::Pair(s, two) => {
                two[0].write(out, names, file);
                out.push_str(s.text());
                two[1].write(out, names, file);
            }
            Self::Call(f, args) => {
                if file && f.is_new {
                    out.push_str("_xlfn.");
                }
                out.push_str(match f.name {
                    // With one value they have another name in files.
                    "CEILING" if file && args.len() == 1 => "_xlfn.CEILING.MATH",
                    "FLOOR" if file && args.len() == 1 => "_xlfn.FLOOR.MATH",
                    name => name,
                });
                out.push('(');
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    a.write(out, names, file);
                }
                out.push(')');
            }
            Self::Unknown(t) => out.push_str(t),
            Self::Nothing => {}
        }
    }

    /// The same with other references.
    fn map(&self, f: &dyn Fn(&Expr) -> Expr) -> Expr {
        let one = |e: &Expr| Box::new(e.map(f));
        match self {
            Self::Cell(..) | Self::Area(..) => f(self),
            Self::Minus(e) => Self::Minus(one(e)),
            Self::Plus(e) => Self::Plus(one(e)),
            Self::Percent(e) => Self::Percent(one(e)),
            Self::Brackets(e) => Self::Brackets(one(e)),
            Self::Pair(s, two) => Self::Pair(*s, Box::new([two[0].map(f), two[1].map(f)])),
            Self::Call(c, args) => Self::Call(c, args.iter().map(|a| a.map(f)).collect()),
            Self::Value(_) | Self::Unknown(_) | Self::Nothing => self.clone(),
        }
    }

    /// As it is in a cell that far away.
    pub fn copied(&self, rows: i64, cols: i64) -> Expr {
        let lost = || Self::Value(Fault::Reference.into());
        self.map(&|e| match e {
            Self::Cell(s, r) => r.copied(rows, cols).map_or_else(lost, |r| Self::Cell(*s, r)),
            Self::Area(s, a, b) => {
                let whole = Area { from: a.place, to: b.place };
                let (rows, cols) = (if whole.is_columns() { 0 } else { rows }, if whole.is_rows() { 0 } else { cols });
                match (a.copied(rows, cols), b.copied(rows, cols)) {
                    (Some(a), Some(b)) => area(*s, a, b),
                    _ => lost(),
                }
            }
            e => e.clone(),
        })
    }

    /// After rows or columns were inserted or removed. `own` is the sheet of the formula.
    pub fn shifted(&self, own: u32, by: &Shift) -> Expr {
        let lost = || Self::Value(Fault::Reference.into());
        self.map(&|e| match e {
            Self::Cell(s, r) if s.unwrap_or(own) == by.sheet => {
                let mut new = *r;
                let i = if by.rows { &mut new.place.row } else { &mut new.place.col };
                match by.moved(*i) {
                    Some(to) => {
                        *i = to;
                        Self::Cell(*s, new)
                    }
                    None => lost(),
                }
            }
            Self::Area(s, a, b) if s.unwrap_or(own) == by.sheet => {
                let whole = Area { from: a.place, to: b.place };
                if whole.is_columns() && by.rows || whole.is_rows() && !by.rows {
                    return e.clone();
                }
                let (mut a, mut b) = (*a, *b);
                let (i, k) = if by.rows { (&mut a.place.row, &mut b.place.row) } else { (&mut a.place.col, &mut b.place.col) };
                match by.span(*i, *k) {
                    Some(new) => {
                        (*i, *k) = new;
                        Self::Area(*s, a, b)
                    }
                    None => lost(),
                }
            }
            e => e.clone(),
        })
    }

    /// After cells were moved to another place: references to all of them go along. `own` is the
    /// sheet where the formula was, and `now` the one where it is.
    pub fn followed(&self, (own, now): (u32, u32), (sheet, from): (u32, &Area), (to_sheet, rows, cols): (u32, i64, i64)) -> Expr {
        let moves = |s: u32, a: &Area| s == sheet && from.has(a.from) && from.has(a.to);
        let place = |s: u32| Some(s).filter(|s| *s != now);
        self.map(&|e| match e {
            Self::Cell(s, r) => {
                let was = s.unwrap_or(own);
                if moves(was, &Area::one(r.place)) {
                    return r
                        .place
                        .moved(rows, cols)
                        .map_or(Self::Value(Fault::Reference.into()), |p| Self::Cell(place(to_sheet), Reference { place: p, ..*r }));
                }
                Self::Cell(if own == now { *s } else { place(was) }, *r)
            }
            Self::Area(s, a, b) => {
                let was = s.unwrap_or(own);
                if moves(was, &Area { from: a.place, to: b.place }) {
                    return match (a.place.moved(rows, cols), b.place.moved(rows, cols)) {
                        (Some(p), Some(q)) => Self::Area(place(to_sheet), Reference { place: p, ..*a }, Reference { place: q, ..*b }),
                        _ => Self::Value(Fault::Reference.into()),
                    };
                }
                Self::Area(if own == now { *s } else { place(was) }, *a, *b)
            }
            e => e.clone(),
        })
    }

    /// Runs `f` for the areas that the value depends on, and for every function.
    pub fn visit(&self, f: &mut dyn FnMut(Visited)) {
        match self {
            Self::Cell(s, r) => f(Visited::Area(*s, Area::one(r.place))),
            Self::Area(s, a, b) => f(Visited::Area(*s, Area { from: a.place, to: b.place })),
            Self::Minus(e) | Self::Plus(e) | Self::Percent(e) | Self::Brackets(e) => e.visit(f),
            Self::Pair(_, two) => two.iter().for_each(|e| e.visit(f)),
            Self::Call(c, args) => {
                f(Visited::Call(c));
                args.iter().for_each(|e| e.visit(f));
            }
            Self::Unknown(_) => f(Visited::Unknown),
            Self::Value(_) | Self::Nothing => {}
        }
    }

    /// Whether all functions and names in it are known.
    pub fn is_known(&self) -> bool {
        let mut known = true;
        self.visit(&mut |v| known &= !matches!(v, Visited::Unknown));
        known
    }
}

pub enum Visited {
    Area(Option<u32>, Area),
    Call(&'static Function),
    Unknown,
}

/// The place that a click writes into a formula.
pub fn mention(sheet: Option<&str>, area: Area) -> String {
    let sheet = sheet.map(|s| quoted(s) + "!").unwrap_or_default();
    sheet + &area.name()
}

/// Whether a place can be written behind this start of a formula.
pub fn takes_place(before: &str) -> bool {
    before.starts_with('=') && before.trim_end().ends_with(['=', '(', ',', ';', '+', '-', '*', '/', '^', '&', '<', '>', ':'])
}

/// The function whose brackets are open at the end of this start of a formula.
pub fn open_call(before: &str) -> Option<&'static Function> {
    let (mut open, mut at, mut last) = (Vec::new(), 0, None);
    while at < before.len() {
        let Some((t, len)) = token(&before[at..]) else {
            if before[at..].starts_with(['"', '\'']) {
                break;
            }
            at += before[at..].chars().next().map_or(1, char::len_utf8);
            last = None;
            continue;
        };
        at += len;
        match t {
            Token::Open => open.push(last.take()),
            Token::Close => _ = open.pop(),
            Token::Word(w) => {
                last = functions::find(w);
                continue;
            }
            _ => {}
        }
        last = None;
    }
    open.into_iter().rev().flatten().next()
}

/// Whether a typed text is meant as a formula.
pub fn is_formula(text: &str) -> bool {
    text.len() > 1 && text.starts_with('=')
}

/// For tests and for places without a book.
impl Names for () {
    fn id_of(&self, _: &str) -> Option<u32> {
        None
    }

    fn name_of(&self, _: u32) -> Option<&str> {
        None
    }
}

impl From<Place> for Expr {
    fn from(place: Place) -> Self {
        Self::Cell(None, Reference { place, ..Reference::default() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Two;

    impl Names for Two {
        fn id_of(&self, name: &str) -> Option<u32> {
            ["Main", "ปี 2569"].iter().position(|n| n.eq_ignore_ascii_case(name)).map(|i| i as u32)
        }

        fn name_of(&self, id: u32) -> Option<&str> {
            ["Main", "ปี 2569"].get(id as usize).copied()
        }
    }

    fn again(t: &str) -> String {
        parse(t, &Two).map_or_else(|w| format!("{w:?}"), |e| e.text(&Two, false))
    }

    #[test]
    fn formulas_come_back_as_they_were() {
        for t in [
            "1+2*3",
            "-A1^2",
            "(1+2)%",
            "SUM(A1:B2,$C$3)",
            "\"a\"\"b\"&\"ก\"",
            "A1<>B2",
            "IF(A1>=1,,2)",
            "SUM(A:B)",
            "SUM($2:9)",
            "'ปี 2569'!A1",
            "Main!A1:B2",
            "PI()",
            "#N/A",
            "TRUE",
        ] {
            assert_eq!(again(t), t);
        }
        assert_eq!(again(" sum( b2 : a1 ; 3 ) "), "SUM(A1:B2,3)");
        assert_eq!(again("SUM(1,(2"), "SUM(1,(2))", "brackets at the end may be missing");
        assert_eq!(again("SUM($B$2:A1)"), "SUM(A1:$B$2)");
        assert_eq!((again("Gone!A1"), again("Gone!A1:B2+1")), ("#REF!".into(), "#REF!+1".into()));
        assert_eq!(again("LOG10(100)+NOSUCH(1, 2)"), "LOG10(100)+NOSUCH(1, 2)");
    }

    #[test]
    fn mistakes_are_named() {
        assert_eq!(parse("", &()), Err(Wrong::Unfinished));
        assert_eq!(parse("1+", &()), Err(Wrong::Unfinished));
        assert_eq!(parse("\"abc", &()), Err(Wrong::Unfinished));
        assert_eq!(parse("1 2", &()), Err(Wrong::At(2)));
        assert_eq!(parse("1+*2", &()), Err(Wrong::At(2)));
        assert_eq!(parse("A1:", &()), Err(Wrong::Unfinished));
        assert_eq!(parse("A1:3", &()), Err(Wrong::At(3)));
        assert_eq!(parse("ABS(1,2)", &()), Err(Wrong::Count("ABS")));
        assert_eq!(parse("1)", &()), Err(Wrong::At(1)));
        assert_eq!(parse("{1,2}", &()), Err(Wrong::At(0)));
    }

    #[test]
    fn hostile_formulas_end() {
        for t in [
            "(".repeat(5000),
            "-".repeat(5000) + "1",
            "1".to_owned() + &"%".repeat(5000),
            "1".to_owned() + &"+1".repeat(4000),
            "SUM(".repeat(1500),
            "9".repeat(8000),
            "1:".repeat(100),
        ] {
            assert!(parse(&t, &()).is_err(), "{}", &t[..5]);
        }
        assert!(parse(&"x".repeat(LONGEST + 1), &()).is_err());
        assert!(parse(&("1".to_owned() + &"+1".repeat(MOST_IN_A_ROW)), &()).is_ok());
        // Letters of several bytes everywhere.
        for t in ["ก", "กำ(1)", "#ก", "'ก", "\"ก", "$ก:ก", "1ก", "๑+1", "€"] {
            _ = parse(t, &());
            _ = references(t, &());
            _ = open_call(t);
        }
    }

    #[test]
    fn copies_move_their_references() {
        let of = |t: &str, r, c| parse(t, &Two).expect("a formula").copied(r, c).text(&Two, false);
        assert_eq!(of("A1+$A1+A$1+$A$1", 1, 1), "B2+$A2+B$1+$A$1");
        assert_eq!(of("SUM(A1:B$2)+Main!C3", 1, 2), "SUM(C2:D$2)+Main!E4");
        assert_eq!(of("SUM(A$5:A6)", -3, 0), "SUM(A3:A$5)", "the corners change places");
        assert_eq!(of("A1*2", -1, 0), "#REF!*2");
        assert_eq!(of("SUM(A:A)", 5, 1), "SUM(B:B)");
    }

    #[test]
    fn inserted_and_removed_rows() {
        let of = |t: &str, at, count| parse(t, &Two).expect("a formula").shifted(0, &Shift { sheet: 0, rows: true, at, count }).text(&Two, false);
        assert_eq!(of("A1+A5+$A$5", 2, 2), "A1+A7+$A$7");
        assert_eq!(of("SUM(A1:A5)", 2, 2), "SUM(A1:A7)");
        assert_eq!(of("A3+A5", 2, -1), "#REF!+A4");
        assert_eq!(
            (of("SUM(A1:A5)", 3, -2), of("SUM(A4:A5)", 3, -2), of("SUM(A4:A9)", 2, -3)),
            ("SUM(A1:A3)".into(), "SUM(#REF!)".into(), "SUM(A3:A6)".into())
        );
        assert_eq!((of("SUM(A:A)", 0, -5), of("'ปี 2569'!A5", 0, 1)), ("SUM(A:A)".into(), "'ปี 2569'!A5".into()));
        assert_eq!(of("SUM(A1:A3)", 0, -3), "SUM(#REF!)");
        assert_eq!(of("A1048576", 0, 1), "#REF!");
    }

    #[test]
    fn references_follow_moved_cells() {
        let from = Area::parse("A1:A3").expect("an area");
        let e = parse("A1+B1+SUM(A1:A3)+SUM(A1:A4)", &Two).expect("a formula");
        assert_eq!(e.followed((0, 0), (0, &from), (0, 1, 2)).text(&Two, false), "C2+B1+SUM(C2:C4)+SUM(A1:A4)");
        assert_eq!(e.followed((0, 0), (0, &from), (1, 0, 0)).text(&Two, false), "'ปี 2569'!A1+B1+SUM('ปี 2569'!A1:A3)+SUM(A1:A4)");
        // The formula itself goes to another sheet, and still means the old one.
        assert_eq!(e.followed((0, 1), (0, &from), (1, 0, 0)).text(&Two, false), "A1+Main!B1+SUM(A1:A3)+SUM(Main!A1:A4)");
    }

    #[test]
    fn references_are_found_while_writing() {
        let text = "=SUM(A1:$B$2, Main!C3)+\"D4\"+LOG10(E5)+B:";
        let found: Vec<_> = references(text, &Two).into_iter().map(|(r, s, a)| (&text[r], s, a.name())).collect();
        assert_eq!(found, [("A1:$B$2", None, "A1:B2".into()), ("Main!C3", Some(0), "C3".into()), ("E5", None, "E5".into())]);
        assert!(takes_place("=1+") && takes_place("=SUM( ") && !takes_place("=A1") && !takes_place("(") && takes_place("="));
        assert_eq!(open_call("=IF(A1,SUM(1").map(|f| f.name), Some("SUM"));
        assert_eq!(open_call("=IF(SUM(1),(2").map(|f| f.name), Some("IF"));
        assert!(open_call("=SUM(1)").is_none());
    }
}
