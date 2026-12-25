//! The functions of formulas, and how a formula gets its value.

use std::cell::Cell as Counter;
use std::cmp::Ordering;

use crate::format::{self, Speaks};
use crate::formula::{Expr, Sign};
use crate::place::{Area, Place};
use crate::value::{Fault, Value};

type Answer = Result<Value, Fault>;

pub struct Function {
    pub name: &'static str,
    /// Fewest and most values that it takes.
    pub least: usize,
    pub most: usize,
    /// What the values are.
    pub takes: &'static str,
    /// What it is good for, to be translated.
    pub about: &'static str,
    /// Whether files name it with a mark in front.
    pub is_new: bool,
    /// Whether it has another value each time.
    pub changes: bool,
    run: fn(&Work, &[Expr]) -> Answer,
}

impl std::fmt::Debug for Function {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name)
    }
}

impl PartialEq for Function {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl Function {
    /// How it is written: its name and what stands in the brackets.
    pub fn call(&self) -> String {
        let takes: Vec<&str> = self.takes.split(", ").map(alovira::tr).collect();
        format!("{}({})", self.name, takes.join(", "))
    }
}

pub fn find(name: &str) -> Option<&'static Function> {
    let name = name.to_ascii_uppercase();
    let name = name.strip_prefix("_XLFN.").unwrap_or(&name);
    let name = match name {
        "STDEV.S" => "STDEV",
        "STDEV.P" => "STDEVP",
        "VAR.S" => "VAR",
        "VAR.P" => "VARP",
        "MODE.SNGL" => "MODE",
        "RANK.EQ" => "RANK",
        "CEILING.MATH" => "CEILING",
        "FLOOR.MATH" => "FLOOR",
        n => n,
    };
    ALL.iter().find(|f| f.name == name)
}

/// Where the values of other cells come from.
pub trait Source {
    fn value(&self, sheet: u32, at: Place) -> Value;
    /// Runs `f` for the cells of the area that hold something, column by column, until it says no.
    fn each(&self, sheet: u32, area: Area, f: &mut dyn FnMut(Place, &Value) -> bool);
    /// The area with everything of the sheet in it.
    fn used(&self, sheet: u32) -> Area;
}

/// All that a formula needs to get its value.
pub struct Work<'a> {
    pub source: &'a dyn Source,
    /// Where the formula is.
    pub sheet: u32,
    pub at: Place,
    pub now: f64,
    pub speaks: Speaks,
    /// How many cells may still be read.
    pub left: &'a Counter<u64>,
    pub seed: &'a Counter<u64>,
}

/// A value for a function, which may be an area.
enum Arg {
    One(Value),
    Many(u32, Area),
}

impl Work<'_> {
    fn spend(&self, n: u64) -> Result<(), Fault> {
        let left = self.left.get();
        self.left.set(left.saturating_sub(n));
        if left < n { Err(Fault::TooMuch) } else { Ok(()) }
    }

    fn read(&self, sheet: u32, at: Place) -> Value {
        if self.spend(1).is_err() { Fault::TooMuch.into() } else { self.source.value(sheet, at) }
    }

    /// The one value of a part of a formula.
    pub fn value(&self, e: &Expr) -> Value {
        match e {
            Expr::Value(v) => v.clone(),
            Expr::Cell(s, r) => self.read(s.unwrap_or(self.sheet), r.place),
            Expr::Area(s, a, b) => self.nearest(s.unwrap_or(self.sheet), Area { from: a.place, to: b.place }),
            Expr::Minus(e) => self.value(e).number().map(|n| -n).into(),
            Expr::Plus(e) | Expr::Brackets(e) => self.value(e),
            Expr::Percent(e) => self.value(e).number().map(|n| n / 100.0).into(),
            Expr::Pair(..) => self.pairs(e),
            Expr::Call(f, args) => (f.run)(self, args).into(),
            Expr::Unknown(_) => Fault::Name.into(),
            Expr::Nothing => Value::Empty,
        }
    }

    /// An area where one value is needed means its cell in the row or column of the formula.
    fn nearest(&self, sheet: u32, a: Area) -> Value {
        let at = match () {
            () if a.is_one() => a.from,
            () if a.columns() == 1 && (a.from.row..=a.to.row).contains(&self.at.row) => Place { row: self.at.row, col: a.from.col },
            () if a.rows() == 1 && (a.from.col..=a.to.col).contains(&self.at.col) => Place { row: a.from.row, col: self.at.col },
            () => return Fault::Value.into(),
        };
        self.read(sheet, at)
    }

    /// `1+2+3+…` can be long, so this goes along it and not into it.
    fn pairs(&self, mut e: &Expr) -> Value {
        let mut rest = Vec::new();
        while let Expr::Pair(s, two) = e {
            rest.push((*s, &two[1]));
            e = &two[0];
        }
        let mut left = self.value(e);
        for (s, right) in rest.into_iter().rev() {
            left = pair(s, &left, &self.value(right)).into();
        }
        left
    }

    fn arg(&self, e: &Expr) -> Arg {
        match e {
            Expr::Cell(s, r) => Arg::Many(s.unwrap_or(self.sheet), Area::one(r.place)),
            Expr::Area(s, a, b) => Arg::Many(s.unwrap_or(self.sheet), Area { from: a.place, to: b.place }),
            Expr::Brackets(e) => self.arg(e),
            e => Arg::One(self.value(e)),
        }
    }

    fn area(&self, e: &Expr) -> Result<(u32, Area), Fault> {
        match self.arg(e) {
            Arg::Many(s, a) => Ok((s, a)),
            Arg::One(Value::Fault(f)) => Err(f),
            Arg::One(_) => Err(Fault::Value),
        }
    }

    fn number(&self, args: &[Expr], i: usize) -> Result<f64, Fault> {
        self.value(&args[i]).number()
    }

    /// The number at a place, or another when it was left out.
    fn number_or(&self, args: &[Expr], i: usize, or: f64) -> Result<f64, Fault> {
        match args.get(i) {
            None | Some(Expr::Nothing) => Ok(or),
            Some(e) => self.value(e).number(),
        }
    }

    fn whole(&self, args: &[Expr], i: usize) -> Result<i64, Fault> {
        whole(self.number(args, i)?)
    }

    fn whole_or(&self, args: &[Expr], i: usize, or: i64) -> Result<i64, Fault> {
        whole(self.number_or(args, i, or as f64)?)
    }

    fn text(&self, args: &[Expr], i: usize) -> Result<std::sync::Arc<str>, Fault> {
        self.value(&args[i]).text()
    }

    /// Runs `f` for the cells of an area that hold something.
    fn cells(&self, sheet: u32, area: Area, f: &mut dyn FnMut(Place, &Value) -> Result<bool, Fault>) -> Result<(), Fault> {
        let mut result = Ok(());
        self.source.each(sheet, area, &mut |p, v| {
            match self.spend(1).and_then(|()| f(p, v)) {
                Ok(more) => return more,
                Err(e) => result = Err(e),
            }
            false
        });
        result
    }

    /// Every number. In areas only true numbers count, and what is written into the formula counts
    /// when it can be read as one.
    fn numbers(&self, args: &[Expr], f: &mut dyn FnMut(f64)) -> Result<(), Fault> {
        for e in args {
            match self.arg(e) {
                Arg::One(v) => f(v.number()?),
                Arg::Many(s, a) => self.cells(s, a, &mut |_, v| {
                    match v {
                        Value::Number(n) => f(*n),
                        Value::Fault(e) => return Err(*e),
                        _ => {}
                    }
                    Ok(true)
                })?,
            }
        }
        Ok(())
    }

    fn list(&self, args: &[Expr]) -> Result<Vec<f64>, Fault> {
        let mut all = Vec::new();
        self.numbers(args, &mut |n| all.push(n))?;
        Ok(all)
    }

    /// Every value that is not empty, row by row.
    fn values(&self, args: &[Expr], f: &mut dyn FnMut(&Value) -> Result<(), Fault>) -> Result<(), Fault> {
        for e in args {
            match self.arg(e) {
                Arg::One(v) => f(&v)?,
                Arg::Many(s, a) => {
                    let mut all = Vec::new();
                    self.cells(s, a, &mut |p, v| {
                        all.push((p, v.clone()));
                        Ok(true)
                    })?;
                    all.sort_by_key(|(p, _)| *p);
                    all.iter().try_for_each(|(_, v)| f(v))?;
                }
            }
        }
        Ok(())
    }

    /// What AND, OR and XOR look at.
    fn truths(&self, args: &[Expr], f: &mut dyn FnMut(bool)) -> Result<(), Fault> {
        let mut any = false;
        for e in args {
            match self.arg(e) {
                Arg::One(v) => {
                    f(v.truth()?);
                    any = true;
                }
                Arg::Many(s, a) => self.cells(s, a, &mut |_, v| {
                    if !matches!(v, Value::Text(_) | Value::Empty) {
                        f(v.truth()?);
                        any = true;
                    }
                    Ok(true)
                })?,
            }
        }
        if any { Ok(()) } else { Err(Fault::Value) }
    }

    /// The values in `sums` (or in the first area) at the places where all conditions are met. The
    /// answer is how many more places there are that fit because they are empty.
    fn matching(&self, sums: Option<&Expr>, pairs: &[Expr], f: &mut dyn FnMut(&Value)) -> Result<u64, Fault> {
        if !pairs.len().is_multiple_of(2) {
            return Err(Fault::Value);
        }
        let mut conditions = Vec::new();
        for two in pairs.chunks(2) {
            let (sheet, area) = self.area(&two[0])?;
            conditions.push((sheet, area, Condition::new(&self.value(&two[1]))));
        }
        let first = conditions.first().ok_or(Fault::Value)?;
        let (rows, cols) = (first.1.rows(), first.1.columns());
        if conditions.iter().any(|(_, a, _)| (a.rows(), a.columns()) != (rows, cols)) {
            return Err(Fault::Value);
        }
        let (sheet, target) = match sums {
            Some(e) => self.area(e)?,
            None => (first.0, first.1),
        };
        let look = |row: u32, col: u32, f: &mut dyn FnMut(&Value)| {
            let there = |from: Place| from.moved(i64::from(row), i64::from(col));
            for (s, a, c) in &conditions {
                if !c.fits(&there(a.from).map_or(Value::Empty, |p| self.read(*s, p))) {
                    return Ok(());
                }
            }
            if let Some(p) = there(target.from) {
                f(&self.read(sheet, p));
            }
            self.spend(0)
        };
        // Most cells of a sheet are empty. When a condition fits none of them, only the others
        // have to be looked at.
        if let Some((s, a, _)) = conditions.iter().find(|(_, _, c)| !c.fits(&Value::Empty)) {
            return self.cells(*s, *a, &mut |p, _| look(p.row - a.from.row, p.col - a.from.col, f).map(|()| true)).map(|()| 0);
        }
        let mut last = Place::default();
        for (s, a) in conditions.iter().map(|(s, a, _)| (*s, *a)).chain([(sheet, target)]) {
            let used = self.source.used(s);
            last = Place { row: last.row.max((used.to.row + 1).saturating_sub(a.from.row)), col: last.col.max((used.to.col + 1).saturating_sub(a.from.col)) };
        }
        for col in 0..cols.min(last.col) {
            for row in 0..rows.min(last.row) {
                look(row, col, f)?;
            }
        }
        Ok(u64::from(rows) * u64::from(cols) - u64::from(rows.min(last.row)) * u64::from(cols.min(last.col)))
    }

    fn random(&self) -> f64 {
        // Good enough for a game of dice: the numbers of a small generator that starts with the time.
        let mut x = self.seed.get().wrapping_add(0x9e37_79b9_7f4a_7c15);
        self.seed.set(x);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn whole(n: f64) -> Result<i64, Fault> {
    if n.abs() < 1e15 { Ok(n.floor() as i64) } else { Err(Fault::Number) }
}

fn pair(s: Sign, a: &Value, b: &Value) -> Answer {
    if let Value::Fault(f) = a {
        return Err(*f);
    }
    if let Value::Fault(f) = b {
        return Err(*f);
    }
    let n = |f: fn(f64, f64) -> f64| Ok(f(a.number()?, b.number()?).into());
    let is = |f: fn(Ordering) -> bool| Ok(f(a.compare(b)).into());
    match s {
        Sign::Add => n(|a, b| settled(a, b, a + b)),
        Sign::Subtract => n(|a, b| settled(a, b, a - b)),
        Sign::Multiply => n(|a, b| a * b),
        Sign::Divide if b.number()? == 0.0 => a.number().and(Err(Fault::Divided)),
        Sign::Divide => n(|a, b| a / b),
        Sign::Power => power(a.number()?, b.number()?),
        Sign::Join => joined([a.text()?, b.text()?].concat()),
        Sign::Equal => is(Ordering::is_eq),
        Sign::Unequal => is(Ordering::is_ne),
        Sign::Less => is(Ordering::is_lt),
        Sign::More => is(Ordering::is_gt),
        Sign::AtMost => is(Ordering::is_le),
        Sign::AtLeast => is(Ordering::is_ge),
    }
}

/// What is left of a sum that should be nothing: 0.3-0.1-0.2 is 0.
fn settled(a: f64, b: f64, sum: f64) -> f64 {
    if sum.abs() < a.abs().max(b.abs()) * 3e-16 { 0.0 } else { sum }
}

fn power(a: f64, b: f64) -> Answer {
    if a == 0.0 && b < 0.0 {
        return Err(Fault::Divided);
    }
    Ok(if a == 0.0 && b == 0.0 { Fault::Number.into() } else { a.powf(b).into() })
}

/// A cell holds a text of at most this many characters.
pub const LONGEST_TEXT: usize = 32_767;

fn joined(t: String) -> Answer {
    if t.len() > LONGEST_TEXT && t.chars().count() > LONGEST_TEXT { Err(Fault::Value) } else { Ok(t.into()) }
}

/// What COUNTIF looks for: `5`, `">=5"`, `"<>x"` or `"a*"`.
struct Condition {
    sign: Sign,
    wanted: Value,
}

impl Condition {
    fn new(v: &Value) -> Self {
        let Value::Text(t) = v else { return Self { sign: Sign::Equal, wanted: v.clone() } };
        let signs = [("<>", Sign::Unequal), ("<=", Sign::AtMost), (">=", Sign::AtLeast), ("=", Sign::Equal), ("<", Sign::Less), (">", Sign::More)];
        let (sign, rest) = signs.into_iter().find_map(|(s, sign)| Some((sign, t.strip_prefix(s)?))).unwrap_or((Sign::Equal, t));
        Self { sign, wanted: format::read(rest, Speaks::default()).0 }
    }

    fn fits(&self, v: &Value) -> bool {
        let equal = || match (&self.wanted, v) {
            (Value::Empty, Value::Text(t)) => t.is_empty(),
            (Value::Empty, v) => v.is_empty(),
            (Value::Text(w), Value::Text(t)) => like(t, w),
            (w, Value::Text(t)) => format::read(t, Speaks::default()).0 == *w,
            (_, Value::Empty) => false,
            (w, v) => w.compare(v).is_eq(),
        };
        let same_kind = std::mem::discriminant(&self.wanted) == std::mem::discriminant(v);
        match self.sign {
            Sign::Equal => equal(),
            Sign::Unequal => !equal(),
            _ if !same_kind => false,
            Sign::Less => v.compare(&self.wanted).is_lt(),
            Sign::More => v.compare(&self.wanted).is_gt(),
            Sign::AtMost => v.compare(&self.wanted).is_le(),
            _ => v.compare(&self.wanted).is_ge(),
        }
    }
}

/// Whether a text fits a pattern with `*` for anything, `?` for one letter and `~` before a sign
/// that stands for itself. Capital letters do not matter.
fn like(text: &str, pattern: &str) -> bool {
    if !pattern.contains(['*', '?', '~']) {
        return text.eq_ignore_ascii_case(pattern) || text.to_lowercase() == pattern.to_lowercase();
    }
    let text: Vec<char> = text.to_lowercase().chars().collect();
    found_at(&text, &parts(pattern), true).is_some()
}

#[derive(PartialEq)]
enum Part {
    One(char),
    Any,
    All,
}

fn parts(pattern: &str) -> Vec<Part> {
    let lower = pattern.to_lowercase();
    let (mut all, mut rest) = (Vec::new(), lower.chars());
    while let Some(c) = rest.next() {
        all.push(match c {
            '~' => Part::One(rest.next().unwrap_or('~')),
            '?' => Part::Any,
            '*' if all.last() == Some(&Part::All) => continue,
            '*' => Part::All,
            c => Part::One(c),
        });
    }
    all
}

/// Whether the pattern fits the start of the text, or all of it. It never goes back further than to
/// the last `*`, so it is quick with any pattern.
fn found_at(text: &[char], parts: &[Part], whole: bool) -> Option<usize> {
    let (mut t, mut p, mut again) = (0, 0, None);
    loop {
        match parts.get(p) {
            Some(Part::All) => {
                p += 1;
                again = Some((t, p));
                continue;
            }
            None if !whole || t == text.len() => return Some(t),
            Some(part) if t < text.len() && (*part == Part::Any || *part == Part::One(text[t])) => {
                (t, p) = (t + 1, p + 1);
                continue;
            }
            _ => {}
        }
        let (from, back) = again?;
        if from >= text.len() {
            return None;
        }
        again = Some((from + 1, back));
        (t, p) = (from + 1, back);
    }
}

/// The index of a value in a list with an order (1 up, -1 down) or without one.
fn find_in(w: &Work, wanted: &Value, (sheet, area): (u32, Area), order: i64) -> Result<u32, Fault> {
    if let Value::Fault(f) = wanted {
        return Err(*f);
    }
    if area.rows() > 1 && area.columns() > 1 {
        return Err(Fault::Missing);
    }
    let zero = Value::from(0.0);
    let wanted = if wanted.is_empty() { &zero } else { wanted };
    let mut found = None;
    w.cells(sheet, area, &mut |p, v| {
        let i = (p.row - area.from.row) + (p.col - area.from.col);
        if std::mem::discriminant(v) != std::mem::discriminant(wanted) {
            return Ok(true);
        }
        let same = match (order, v, wanted) {
            (0, Value::Text(t), Value::Text(w)) => like(t, w),
            _ => v.compare(wanted).is_eq(),
        };
        let before = match order {
            0 => {
                if same {
                    found = Some(i);
                }
                return Ok(!same);
            }
            1.. => v.compare(wanted).is_lt(),
            _ => v.compare(wanted).is_gt(),
        };
        if same || before {
            found = Some(i);
        }
        Ok(same || before)
    })?;
    found.ok_or(Fault::Missing)
}

fn inside(w: &Work, (sheet, a): (u32, Area), row: i64, col: i64) -> Answer {
    if row < 0 || col < 0 || row >= i64::from(a.rows()) || col >= i64::from(a.columns()) {
        return Err(Fault::Reference);
    }
    a.from.moved(row, col).map(|p| w.read(sheet, p)).ok_or(Fault::Reference)
}

fn lookup(w: &Work, a: &[Expr], down: bool) -> Answer {
    let wanted = w.value(&a[0]);
    let (sheet, table) = w.area(&a[1])?;
    let index = w.whole(a, 2)? - 1;
    if index < 0 {
        return Err(Fault::Value);
    }
    let near = match a.get(3) {
        None => true,
        Some(e) => w.value(e).truth()?,
    };
    let to = if down { Place { col: table.from.col, ..table.to } } else { Place { row: table.from.row, ..table.to } };
    let i = i64::from(find_in(w, &wanted, (sheet, Area { from: table.from, to }), i64::from(near))?);
    if down { inside(w, (sheet, table), i, index) } else { inside(w, (sheet, table), index, i) }
}

fn deviation(all: &[f64], sample: bool) -> Result<f64, Fault> {
    let n = all.len() as f64 - f64::from(u8::from(sample));
    if n <= 0.0 {
        return Err(Fault::Divided);
    }
    let mean = all.iter().sum::<f64>() / all.len() as f64;
    Ok(all.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / n)
}

fn least_common(a: f64, b: f64, multiple: bool) -> Result<f64, Fault> {
    let (a, b) = (a.trunc(), b.trunc());
    if a < 0.0 || b < 0.0 || a > 9e15 || b > 9e15 {
        return Err(Fault::Number);
    }
    let (mut x, mut y) = (a, b);
    while y > 0.0 {
        (x, y) = (y, x % y);
    }
    Ok(if !multiple {
        x
    } else if x == 0.0 {
        0.0
    } else {
        a / x * b
    })
}

/// The letter at which the `n`th begins.
fn letter(t: &str, n: usize) -> usize {
    t.char_indices().nth(n).map_or(t.len(), |(i, _)| i)
}

fn count(n: i64) -> Result<usize, Fault> {
    usize::try_from(n).map_err(|_| Fault::Value)
}

fn search(w: &Work, a: &[Expr], exact: bool) -> Answer {
    let (wanted, text) = (w.text(a, 0)?, w.text(a, 1)?);
    let from = count(w.whole_or(a, 2, 1)? - 1)?;
    let text: Vec<char> = if exact { text.chars().collect() } else { text.to_lowercase().chars().collect() };
    let parts = if exact { wanted.chars().map(Part::One).collect() } else { parts(&wanted) };
    w.spend((text.len() * parts.len() / 64) as u64)?;
    if from > text.len() {
        return Err(Fault::Value);
    }
    (from..=text.len()).find(|i| found_at(&text[*i..], &parts, false).is_some()).map(|i| (i as f64 + 1.0).into()).ok_or(Fault::Value)
}

/// A number of money in Thai words, as it stands on cheques and bills.
pub fn baht_text(n: f64) -> Result<String, Fault> {
    const DIGITS: [&str; 10] = ["", "หนึ่ง", "สอง", "สาม", "สี่", "ห้า", "หก", "เจ็ด", "แปด", "เก้า"];
    const PLACES: [&str; 6] = ["", "สิบ", "ร้อย", "พัน", "หมื่น", "แสน"];
    fn say(n: u64, out: &mut String) {
        let above = n / 1_000_000;
        if above > 0 {
            say(above, out);
            out.push_str("ล้าน");
        }
        let six = n % 1_000_000;
        for place in (0..6).rev() {
            match (six / 10u64.pow(place) % 10, place) {
                (0, _) => {}
                (1, 0) if n > 1 && (six > 1 || above > 0) => out.push_str("เอ็ด"),
                (1, 1) => out.push_str("สิบ"),
                (2, 1) => out.push_str("ยี่สิบ"),
                (d, _) => {
                    out.push_str(DIGITS[d as usize]);
                    out.push_str(PLACES[place as usize]);
                }
            }
        }
    }
    let cents = format::round(n.abs(), 2) * 100.0;
    if cents >= 9e15 {
        return Err(Fault::Number);
    }
    let cents = cents.round() as u64;
    let (baht, satang) = (cents / 100, cents % 100);
    let mut out = String::from(if n < 0.0 && cents > 0 { "ลบ" } else { "" });
    if baht > 0 || satang == 0 {
        if baht == 0 {
            out.push_str("ศูนย์");
        }
        say(baht, &mut out);
        out.push_str("บาท");
    }
    if satang == 0 {
        out.push_str("ถ้วน");
    } else {
        say(satang, &mut out);
        out.push_str("สตางค์");
    }
    Ok(out)
}

fn day_parts(w: &Work, a: &[Expr]) -> Result<(i64, i64, i64), Fault> {
    format::date(w.number(a, 0)?)
}

/// The same day of another month, or its last day.
fn month_away(n: f64, months: i64) -> Result<(i64, i64, i64), Fault> {
    let (y, m, d) = format::date(n)?;
    if months.abs() > 120_000 {
        return Err(Fault::Number);
    }
    let m = y * 12 + m - 1 + months;
    Ok((m.div_euclid(12), m.rem_euclid(12) + 1, d))
}

fn month_end(y: i64, m: i64) -> Result<f64, Fault> {
    format::day(y, m + 1, 0)
}

fn is_free(n: f64, free: &[f64]) -> bool {
    matches!(format::weekday(n), 0 | 6) || free.contains(&n.floor())
}

/// Payments: what is left after `n` times with this interest, a payment each time and a start.
fn future(rate: f64, n: f64, pay: f64, now: f64, early: f64) -> f64 {
    if rate == 0.0 {
        return -(now + pay * n);
    }
    let k = (1.0 + rate).powf(n);
    -(now * k + pay * (1.0 + rate * early) * (k - 1.0) / rate)
}

fn first_true(w: &Work, a: &[Expr]) -> Answer {
    for two in a.chunks(2) {
        if w.value(&two[0]).truth()? {
            return two.get(1).map(|e| w.value(e)).ok_or(Fault::Missing);
        }
    }
    Err(Fault::Missing)
}

fn rounded(w: &Work, a: &[Expr], how: fn(f64) -> f64) -> Answer {
    let (n, d) = (w.number(a, 0)?, w.whole_or(a, 1, 0)?.clamp(-300, 300) as i32);
    let k = 10f64.powi(d.abs());
    // 4.35 * 100 is a little less than 435.
    let by = |n: f64| {
        let near = n.round();
        if (n - near).abs() < n.abs() * 1e-15 { near } else { how(n.abs()).copysign(n) }
    };
    let r = if d >= 0 { by(n * k) / k } else { by(n / k) * k };
    Ok(if r.is_finite() { r } else { n }.into())
}

fn step(w: &Work, a: &[Expr], how: fn(f64) -> f64) -> Answer {
    let (n, s) = (w.number(a, 0)?, w.number_or(a, 1, 1.0)?.abs());
    if s == 0.0 {
        return Ok(0.0.into());
    }
    let q = n / s;
    let near = q.round();
    Ok((if (q - near).abs() < q.abs() * 1e-15 { near } else { how(q) } * s).into())
}

fn angle(w: &Work, a: &[Expr], f: fn(f64) -> f64) -> Answer {
    Ok(f(w.number(a, 0)?).into())
}

fn is(w: &Work, a: &[Expr], f: fn(&Value) -> bool) -> Answer {
    Ok(f(&w.value(&a[0])).into())
}

fn changed(w: &Work, a: &[Expr], f: fn(&str) -> String) -> Answer {
    joined(f(&w.text(a, 0)?))
}

fn extreme(w: &Work, sums: Option<&Expr>, a: &[Expr], pick: fn(f64, f64) -> f64) -> Answer {
    let mut best: Option<f64> = None;
    let mut f = |n: f64| best = Some(best.map_or(n, |b| pick(b, n)));
    match sums {
        None => w.numbers(a, &mut f)?,
        Some(_) => {
            w.matching(sums, a, &mut |v| {
                if let Value::Number(n) = v {
                    f(*n);
                }
            })?;
        }
    }
    Ok(best.unwrap_or(0.0).into())
}

/// The sum and the count of the numbers where conditions are met.
fn sum_where(w: &Work, sums: Option<&Expr>, pairs: &[Expr]) -> Result<(f64, f64), Fault> {
    let (mut sum, mut n, mut fault) = (0.0, 0.0, None);
    w.matching(sums, pairs, &mut |v| match v {
        Value::Number(x) => (sum, n) = (sum + x, n + 1.0),
        Value::Fault(f) => fault = fault.or(Some(*f)),
        _ => {}
    })?;
    fault.map_or(Ok((sum, n)), Err)
}

fn count_where(w: &Work, pairs: &[Expr]) -> Answer {
    let mut n = 0u64;
    let more = w.matching(None, pairs, &mut |_| n += 1)?;
    Ok(((n + more) as f64).into())
}

fn average((sum, n): (f64, f64)) -> Answer {
    if n == 0.0 { Err(Fault::Divided) } else { Ok((sum / n).into()) }
}

const MANY: usize = 255;

/// Names, how many values, what they are, what it does, and the work itself.
type Row = (&'static str, usize, usize, &'static str, &'static str, fn(&Work, &[Expr]) -> Answer);

const fn listed<const N: usize>(rows: [Row; N]) -> [Function; N] {
    const fn same(a: &str, b: &str) -> bool {
        let (a, b) = (a.as_bytes(), b.as_bytes());
        let mut i = 0;
        while i < a.len() && i < b.len() && a[i] == b[i] {
            i += 1;
        }
        i == a.len() && i == b.len()
    }
    const fn one_of(name: &str, all: &[&str]) -> bool {
        let mut i = 0;
        while i < all.len() {
            if same(name, all[i]) {
                return true;
            }
            i += 1;
        }
        false
    }
    const NEW: [&str; 10] = ["CONCAT", "TEXTJOIN", "IFS", "SWITCH", "MAXIFS", "MINIFS", "XLOOKUP", "DAYS", "IFNA", "XOR"];
    const CHANGES: [&str; 4] = ["NOW", "TODAY", "RAND", "RANDBETWEEN"];
    const NONE: Function = Function { name: "", least: 0, most: 0, takes: "", about: "", is_new: false, changes: false, run: |_, _| Err(Fault::Name) };
    let mut all = [NONE; N];
    let mut i = 0;
    while i < N {
        let (name, least, most, takes, about, run) = rows[i];
        all[i] = Function { name, least, most, takes, about, is_new: one_of(name, &NEW), changes: one_of(name, &CHANGES), run };
        i += 1;
    }
    all
}

/// All functions, in the order of their names.
pub static ALL: [Function; 132] = listed([
    ("ABS", 1, 1, "number", "A number without its sign", |w, a| angle(w, a, f64::abs)),
    ("ACOS", 1, 1, "number", "The angle with this cosine", |w, a| angle(w, a, f64::acos)),
    ("AND", 1, MANY, "test, …", "Whether all tests are true", |w, a| {
        let mut all = true;
        w.truths(a, &mut |b| all &= b)?;
        Ok(all.into())
    }),
    ("ASIN", 1, 1, "number", "The angle with this sine", |w, a| angle(w, a, f64::asin)),
    ("ATAN", 1, 1, "number", "The angle with this tangent", |w, a| angle(w, a, f64::atan)),
    ("ATAN2", 2, 2, "x, y", "The angle of a point", |w, a| {
        let (x, y) = (w.number(a, 0)?, w.number(a, 1)?);
        if x == 0.0 && y == 0.0 { Err(Fault::Divided) } else { Ok(y.atan2(x).into()) }
    }),
    ("AVERAGE", 1, MANY, "number, …", "The average of numbers", |w, a| {
        let (mut sum, mut n) = (0.0, 0.0);
        w.numbers(a, &mut |x| (sum, n) = (sum + x, n + 1.0))?;
        average((sum, n))
    }),
    ("AVERAGEIF", 2, 3, "cells, condition, numbers", "The average where a condition is met", |w, a| average(sum_where(w, a.get(2), &a[..2])?)),
    ("AVERAGEIFS", 3, MANY, "numbers, cells, condition, …", "The average where all conditions are met", |w, a| average(sum_where(w, Some(&a[0]), &a[1..])?)),
    ("BAHTTEXT", 1, 1, "number", "An amount of baht in Thai words", |w, a| Ok(baht_text(w.number(a, 0)?)?.into())),
    ("CEILING", 1, 2, "number, step", "Rounds up to a multiple", |w, a| step(w, a, f64::ceil)),
    ("CHAR", 1, 1, "number", "The character with this number", |w, a| {
        let c = u32::try_from(w.whole(a, 0)?).ok().filter(|n| *n > 0).and_then(char::from_u32).ok_or(Fault::Value)?;
        Ok(c.to_string().into())
    }),
    ("CHOOSE", 2, MANY, "number, value, …", "One of the values, by its number", |w, a| {
        let i = count(w.whole(a, 0)?)?;
        if i == 0 { Err(Fault::Value) } else { a.get(i).map(|e| w.value(e)).ok_or(Fault::Value) }
    }),
    ("CODE", 1, 1, "text", "The number of the first character", |w, a| w.text(a, 0)?.chars().next().map(|c| f64::from(c as u32).into()).ok_or(Fault::Value)),
    (
        "COLUMN",
        0,
        1,
        "cell",
        "The number of a column",
        |w, a| Ok(f64::from(a.first().map_or(Ok(w.at.col), |e| w.area(e).map(|(_, a)| a.from.col))? + 1).into()),
    ),
    ("COLUMNS", 1, 1, "cells", "How many columns there are", |w, a| Ok(f64::from(w.area(&a[0])?.1.columns()).into())),
    ("CONCAT", 1, MANY, "text, …", "Joins texts", |w, a| {
        let mut out = String::new();
        w.values(a, &mut |v| {
            out.push_str(&v.text()?);
            if out.len() > LONGEST_TEXT * 4 { Err(Fault::Value) } else { Ok(()) }
        })?;
        joined(out)
    }),
    ("CONCATENATE", 1, MANY, "text, …", "Joins texts", |w, a| joined(a.iter().map(|e| w.value(e).text()).collect::<Result<Vec<_>, _>>()?.concat())),
    ("COS", 1, 1, "angle", "The cosine of an angle", |w, a| angle(w, a, f64::cos)),
    ("COUNT", 1, MANY, "value, …", "How many numbers there are", |w, a| {
        let mut n = 0.0;
        for e in a {
            match w.arg(e) {
                Arg::One(v) => n += f64::from(u8::from(v.number().is_ok())),
                Arg::Many(s, a) => w.cells(s, a, &mut |_, v| {
                    n += f64::from(u8::from(matches!(v, Value::Number(_))));
                    Ok(true)
                })?,
            }
        }
        Ok(n.into())
    }),
    ("COUNTA", 1, MANY, "value, …", "How many cells hold something", |w, a| {
        let mut n = 0.0;
        for e in a {
            match w.arg(e) {
                Arg::One(_) => n += 1.0,
                Arg::Many(s, a) => w.cells(s, a, &mut |_, v| {
                    n += f64::from(u8::from(!v.is_empty()));
                    Ok(true)
                })?,
            }
        }
        Ok(n.into())
    }),
    ("COUNTBLANK", 1, 1, "cells", "How many cells are empty", |w, a| {
        let (s, area) = w.area(&a[0])?;
        let mut n = 0u64;
        w.cells(s, area, &mut |_, v| {
            n += u64::from(!v.is_empty() && *v != Value::from(""));
            Ok(true)
        })?;
        Ok(((area.count() - n) as f64).into())
    }),
    ("COUNTIF", 2, 2, "cells, condition", "How many cells meet a condition", |w, a| count_where(w, a)),
    ("COUNTIFS", 2, MANY, "cells, condition, …", "How often all conditions are met", |w, a| count_where(w, a)),
    ("DATE", 3, 3, "year, month, day", "The date of a day", |w, a| Ok(format::day(w.whole(a, 0)?, w.whole(a, 1)?, w.whole(a, 2)?)?.into())),
    ("DATEDIF", 3, 3, "start, end, unit", "The time between two days in years, months or days", |w, a| {
        let (from, to) = (w.number(a, 0)?.floor(), w.number(a, 1)?.floor());
        let ((y, m, d), (y2, m2, d2)) = (format::date(from)?, format::date(to)?);
        if from > to {
            return Err(Fault::Number);
        }
        let months = (y2 - y) * 12 + m2 - m - i64::from(d2 < d);
        let n = match w.text(a, 2)?.to_ascii_lowercase().as_str() {
            "y" => months / 12,
            "m" => months,
            "ym" => months % 12,
            "d" => (to - from) as i64,
            "md" if d2 >= d => d2 - d,
            "md" => (to - (month_end(y2, m2 - 1)? - (format::date(month_end(y2, m2 - 1)?)?.2 - d).max(0) as f64)) as i64,
            "yd" => {
                let start = format::day(y2 - i64::from((m2, d2) < (m, d)), m, d)?;
                (to - start) as i64
            }
            _ => return Err(Fault::Number),
        };
        Ok((n as f64).into())
    }),
    ("DAY", 1, 1, "date", "The day of the month", |w, a| Ok((day_parts(w, a)?.2 as f64).into())),
    ("DAYS", 2, 2, "end, start", "The days between two dates", |w, a| Ok((w.number(a, 0)?.floor() - w.number(a, 1)?.floor()).into())),
    ("DEGREES", 1, 1, "angle", "An angle in degrees", |w, a| angle(w, a, f64::to_degrees)),
    ("EDATE", 2, 2, "date, months", "The same day some months later", |w, a| {
        let (y, m, d) = month_away(w.number(a, 0)?, w.whole(a, 1)?)?;
        Ok(format::day(y, m, d)?.min(month_end(y, m)?).into())
    }),
    ("EOMONTH", 2, 2, "date, months", "The last day of a month", |w, a| {
        let (y, m, _) = month_away(w.number(a, 0)?, w.whole(a, 1)?)?;
        Ok(month_end(y, m)?.into())
    }),
    ("EVEN", 1, 1, "number", "Rounds up to an even number", |w, a| angle(w, a, |n| ((n.abs() / 2.0).ceil() * 2.0).copysign(n))),
    ("EXACT", 2, 2, "text, text", "Whether two texts are the same in every letter", |w, a| Ok((w.text(a, 0)? == w.text(a, 1)?).into())),
    ("EXP", 1, 1, "number", "The number e to a power", |w, a| angle(w, a, f64::exp)),
    ("FACT", 1, 1, "number", "The product of all numbers up to this one", |w, a| match w.whole(a, 0)? {
        n @ 0..=170 => Ok((1..=n).map(|n| n as f64).product::<f64>().into()),
        _ => Err(Fault::Number),
    }),
    ("FALSE", 0, 0, "", "False", |_, _| Ok(false.into())),
    ("FIND", 2, 3, "wanted, text, start", "Where a text stands in another, with capital letters", |w, a| search(w, a, true)),
    ("FLOOR", 1, 2, "number, step", "Rounds down to a multiple", |w, a| step(w, a, f64::floor)),
    ("FV", 3, 5, "rate, periods, payment, value, type", "What savings with payments grow to", |w, a| {
        Ok(future(w.number(a, 0)?, w.number(a, 1)?, w.number(a, 2)?, w.number_or(a, 3, 0.0)?, w.number_or(a, 4, 0.0)?).into())
    }),
    ("GCD", 1, MANY, "number, …", "The greatest number that divides all", |w, a| {
        Ok(w.list(a)?.into_iter().try_fold(0.0, |a, b| least_common(a, b, false))?.into())
    }),
    ("HLOOKUP", 3, 4, "wanted, table, row, near", "Looks for a value in the first row of a table", |w, a| lookup(w, a, false)),
    ("HOUR", 1, 1, "time", "The hour of a time", |w, a| Ok((format::time(w.number(a, 0)?).1 as f64).into())),
    ("IF", 2, 3, "test, then, otherwise", "One value when a test is true, and another when not", |w, a| {
        Ok(if w.value(&a[0]).truth()? { w.value(&a[1]) } else { a.get(2).map_or(Value::Truth(false), |e| w.value(e)) })
    }),
    ("IFERROR", 2, 2, "value, otherwise", "Another value in place of an error", |w, a| {
        let v = w.value(&a[0]);
        Ok(if matches!(v, Value::Fault(_)) { w.value(&a[1]) } else { v })
    }),
    ("IFNA", 2, 2, "value, otherwise", "Another value when something was not found", |w, a| {
        let v = w.value(&a[0]);
        Ok(if v == Value::Fault(Fault::Missing) { w.value(&a[1]) } else { v })
    }),
    ("IFS", 2, MANY, "test, value, …", "The value of the first test that is true", first_true),
    ("INDEX", 2, 3, "table, row, column", "The value at a place in a table", |w, a| {
        let (s, area) = w.area(&a[0])?;
        let (mut row, mut col) = (w.whole(a, 1)?, w.whole_or(a, 2, 0)?);
        if area.rows() == 1 && a.len() == 2 {
            (row, col) = (1, row);
        }
        // A whole row or column is one value only when it has one cell.
        let one = |i: i64, n: u32| if i == 0 && n > 1 { Err(Fault::Value) } else { Ok(i.max(1) - 1) };
        if row < 0 || col < 0 {
            return Err(Fault::Value);
        }
        inside(w, (s, area), one(row, area.rows())?, one(col, area.columns())?)
    }),
    ("INT", 1, 1, "number", "Rounds down to a whole number", |w, a| angle(w, a, f64::floor)),
    ("ISBLANK", 1, 1, "value", "Whether a cell is empty", |w, a| is(w, a, Value::is_empty)),
    ("ISERROR", 1, 1, "value", "Whether a value is an error", |w, a| is(w, a, |v| matches!(v, Value::Fault(_)))),
    ("ISLOGICAL", 1, 1, "value", "Whether a value is true or false", |w, a| is(w, a, |v| matches!(v, Value::Truth(_)))),
    ("ISNA", 1, 1, "value", "Whether something was not found", |w, a| is(w, a, |v| *v == Value::Fault(Fault::Missing))),
    ("ISNUMBER", 1, 1, "value", "Whether a value is a number", |w, a| is(w, a, |v| matches!(v, Value::Number(_)))),
    ("ISTEXT", 1, 1, "value", "Whether a value is a text", |w, a| is(w, a, |v| matches!(v, Value::Text(_)))),
    ("LARGE", 2, 2, "numbers, place", "The largest number, the second largest and so on", |w, a| {
        let (mut all, k) = (w.list(&a[..1])?, count(w.whole(a, 1)?)?);
        all.sort_by(|a, b| b.total_cmp(a));
        k.checked_sub(1).and_then(|k| all.get(k)).map(|n| (*n).into()).ok_or(Fault::Number)
    }),
    ("LCM", 1, MANY, "number, …", "The least number that all divide", |w, a| {
        Ok(w.list(a)?.into_iter().try_fold(1.0, |a, b| least_common(a, b, true))?.into())
    }),
    ("LEFT", 1, 2, "text, count", "The first characters of a text", |w, a| {
        let (t, n) = (w.text(a, 0)?, count(w.whole_or(a, 1, 1)?)?);
        Ok(t[..letter(&t, n)].into())
    }),
    ("LEN", 1, 1, "text", "How many characters a text has", |w, a| Ok((w.text(a, 0)?.chars().count() as f64).into())),
    ("LN", 1, 1, "number", "The natural logarithm", |w, a| if w.number(a, 0)? <= 0.0 { Err(Fault::Number) } else { angle(w, a, f64::ln) }),
    ("LOG", 1, 2, "number, base", "A logarithm", |w, a| {
        let (n, base) = (w.number(a, 0)?, w.number_or(a, 1, 10.0)?);
        match () {
            () if n <= 0.0 || base <= 0.0 => Err(Fault::Number),
            () if base == 1.0 => Err(Fault::Divided),
            () if base == 10.0 => Ok(n.log10().into()),
            () if base == 2.0 => Ok(n.log2().into()),
            () => Ok(n.log(base).into()),
        }
    }),
    ("LOG10", 1, 1, "number", "The logarithm to the base 10", |w, a| if w.number(a, 0)? <= 0.0 { Err(Fault::Number) } else { angle(w, a, f64::log10) }),
    ("LOWER", 1, 1, "text", "A text in small letters", |w, a| changed(w, a, str::to_lowercase)),
    ("MATCH", 2, 3, "wanted, cells, order", "The place of a value in a list", |w, a| {
        let order = w.number_or(a, 2, 1.0)?;
        let order = if order == 0.0 { 0 } else { order.signum() as i64 };
        Ok(f64::from(find_in(w, &w.value(&a[0]), w.area(&a[1])?, order)? + 1).into())
    }),
    ("MAX", 1, MANY, "number, …", "The largest number", |w, a| extreme(w, None, a, f64::max)),
    ("MAXIFS", 3, MANY, "numbers, cells, condition, …", "The largest number where all conditions are met", |w, a| extreme(w, Some(&a[0]), &a[1..], f64::max)),
    ("MEDIAN", 1, MANY, "number, …", "The number in the middle", |w, a| {
        let mut all = w.list(a)?;
        all.sort_by(f64::total_cmp);
        let n = all.len();
        if n == 0 { Err(Fault::Number) } else { Ok(((all[(n - 1) / 2] + all[n / 2]) / 2.0).into()) }
    }),
    ("MID", 3, 3, "text, start, count", "Characters from the middle of a text", |w, a| {
        let (t, from, n) = (w.text(a, 0)?, count(w.whole(a, 1)? - 1)?, count(w.whole(a, 2)?)?);
        let rest = &t[letter(&t, from)..];
        Ok(rest[..letter(rest, n)].into())
    }),
    ("MIN", 1, MANY, "number, …", "The smallest number", |w, a| extreme(w, None, a, f64::min)),
    ("MINIFS", 3, MANY, "numbers, cells, condition, …", "The smallest number where all conditions are met", |w, a| {
        extreme(w, Some(&a[0]), &a[1..], f64::min)
    }),
    ("MINUTE", 1, 1, "time", "The minute of a time", |w, a| Ok((format::time(w.number(a, 0)?).2 as f64).into())),
    ("MOD", 2, 2, "number, divisor", "What is left after dividing", |w, a| {
        let (n, d) = (w.number(a, 0)?, w.number(a, 1)?);
        if d == 0.0 { Err(Fault::Divided) } else { Ok((n - d * (n / d).floor()).into()) }
    }),
    ("MODE", 1, MANY, "number, …", "The number that is there most often", |w, a| {
        let all = w.list(a)?;
        let mut sorted = all.clone();
        sorted.sort_by(f64::total_cmp);
        let often = |n: f64| sorted.partition_point(|x| x.total_cmp(&n).is_le()) - sorted.partition_point(|x| x.total_cmp(&n).is_lt());
        let mut best = (1, None);
        for n in all {
            if often(n) > best.0 {
                best = (often(n), Some(n));
            }
        }
        best.1.map(Into::into).ok_or(Fault::Missing)
    }),
    ("MONTH", 1, 1, "date", "The month of a date", |w, a| Ok((day_parts(w, a)?.1 as f64).into())),
    ("MROUND", 2, 2, "number, step", "Rounds to a multiple", |w, a| step(w, a, f64::round)),
    ("NA", 0, 0, "", "The error for what was not found", |_, _| Err(Fault::Missing)),
    ("NETWORKDAYS", 2, 3, "start, end, holidays", "The working days between two dates", |w, a| {
        let (from, to) = (w.number(a, 0)?.floor(), w.number(a, 1)?.floor());
        let free = w.list(a.get(2..).unwrap_or_default())?;
        let (first, last) = (from.min(to), from.max(to));
        format::date(first).and(format::date(last))?;
        w.spend((last - first) as u64 * (1 + free.len() as u64 / 8))?;
        let n = (first as i64..=last as i64).filter(|n| !is_free(*n as f64, &free)).count() as f64;
        Ok(if from > to { -n } else { n }.into())
    }),
    ("NOT", 1, 1, "test", "True when a test is false", |w, a| Ok((!w.value(&a[0]).truth()?).into())),
    ("NOW", 0, 0, "", "The date and time of now", |w, _| Ok(w.now.into())),
    ("NPER", 3, 5, "rate, payment, value, future, type", "How many payments a loan takes", |w, a| {
        let (rate, pay, now, end, early) = (w.number(a, 0)?, w.number(a, 1)?, w.number(a, 2)?, w.number_or(a, 3, 0.0)?, w.number_or(a, 4, 0.0)?);
        if rate == 0.0 {
            return if pay == 0.0 { Err(Fault::Divided) } else { Ok((-(now + end) / pay).into()) };
        }
        let p = pay * (1.0 + rate * early) / rate;
        Ok((((p - end) / (p + now)).ln() / (1.0 + rate).ln()).into())
    }),
    ("ODD", 1, 1, "number", "Rounds up to an odd number", |w, a| angle(w, a, |n| (((n.abs() + 1.0) / 2.0).ceil().max(1.0) * 2.0 - 1.0).copysign(n))),
    ("OR", 1, MANY, "test, …", "Whether one of the tests is true", |w, a| {
        let mut any = false;
        w.truths(a, &mut |b| any |= b)?;
        Ok(any.into())
    }),
    ("PI", 0, 0, "", "The number π", |_, _| Ok(std::f64::consts::PI.into())),
    ("PMT", 3, 5, "rate, periods, loan, future, type", "The payment for a loan", |w, a| {
        let (rate, n, now, end, early) = (w.number(a, 0)?, w.number(a, 1)?, w.number(a, 2)?, w.number_or(a, 3, 0.0)?, w.number_or(a, 4, 0.0)?);
        if n == 0.0 {
            return Err(Fault::Number);
        }
        if rate == 0.0 {
            return Ok((-(now + end) / n).into());
        }
        let k = (1.0 + rate).powf(n);
        Ok((-(now * k + end) * rate / ((1.0 + rate * early) * (k - 1.0))).into())
    }),
    ("POWER", 2, 2, "number, power", "A number to a power", |w, a| power(w.number(a, 0)?, w.number(a, 1)?)),
    ("PRODUCT", 1, MANY, "number, …", "Multiplies numbers", |w, a| {
        let (mut all, mut any) = (1.0, false);
        w.numbers(a, &mut |n| (all, any) = (all * n, true))?;
        Ok(if any { all } else { 0.0 }.into())
    }),
    ("PROPER", 1, 1, "text", "Every word with a capital letter", |w, a| {
        changed(w, a, |t| {
            let mut after = false;
            t.chars()
                .flat_map(|c| if std::mem::replace(&mut after, c.is_alphabetic()) { c.to_lowercase().collect::<Vec<_>>() } else { c.to_uppercase().collect() })
                .collect()
        })
    }),
    ("PV", 3, 5, "rate, periods, payment, future, type", "What payments are worth today", |w, a| {
        let (rate, n, pay, end, early) = (w.number(a, 0)?, w.number(a, 1)?, w.number(a, 2)?, w.number_or(a, 3, 0.0)?, w.number_or(a, 4, 0.0)?);
        if rate == 0.0 {
            return Ok((-(end + pay * n)).into());
        }
        let k = (1.0 + rate).powf(n);
        Ok((-(end + pay * (1.0 + rate * early) * (k - 1.0) / rate) / k).into())
    }),
    ("QUOTIENT", 2, 2, "number, divisor", "How often a number goes into another", |w, a| {
        let (n, d) = (w.number(a, 0)?, w.number(a, 1)?);
        if d == 0.0 { Err(Fault::Divided) } else { Ok((n / d).trunc().into()) }
    }),
    ("RADIANS", 1, 1, "angle", "An angle in radians", |w, a| angle(w, a, f64::to_radians)),
    ("RAND", 0, 0, "", "A random number from 0 to 1", |w, _| Ok(w.random().into())),
    ("RANDBETWEEN", 2, 2, "least, most", "A random whole number", |w, a| {
        let (from, to) = (w.number(a, 0)?.ceil(), w.number(a, 1)?.floor());
        if from > to { Err(Fault::Number) } else { Ok((from + (w.random() * (to - from + 1.0)).floor()).into()) }
    }),
    ("RANK", 2, 3, "number, numbers, order", "The place of a number among others", |w, a| {
        let (n, up) = (w.number(a, 0)?, w.number_or(a, 2, 0.0)? != 0.0);
        let all = w.list(&a[1..2])?;
        if !all.contains(&n) {
            return Err(Fault::Missing);
        }
        Ok((all.iter().filter(|x| if up { **x < n } else { **x > n }).count() as f64 + 1.0).into())
    }),
    ("REPLACE", 4, 4, "text, start, count, new", "Puts another text at a place", |w, a| {
        let (t, from, n, new) = (w.text(a, 0)?, count(w.whole(a, 1)? - 1)?, count(w.whole(a, 2)?)?, w.text(a, 3)?);
        let start = letter(&t, from);
        let end = start + letter(&t[start..], n);
        joined([&t[..start], &new, &t[end..]].concat())
    }),
    ("REPT", 2, 2, "text, count", "Repeats a text", |w, a| {
        let (t, n) = (w.text(a, 0)?, count(w.whole(a, 1)?)?);
        if t.len().saturating_mul(n) > LONGEST_TEXT * 4 { Err(Fault::Value) } else { joined(t.repeat(n)) }
    }),
    ("RIGHT", 1, 2, "text, count", "The last characters of a text", |w, a| {
        let (t, n) = (w.text(a, 0)?, count(w.whole_or(a, 1, 1)?)?);
        Ok(t[letter(&t, t.chars().count().saturating_sub(n))..].into())
    }),
    ("ROUND", 2, 2, "number, decimals", "Rounds a number", |w, a| Ok(format::round(w.number(a, 0)?, w.whole_or(a, 1, 0)?.clamp(-400, 400) as i32).into())),
    ("ROUNDDOWN", 2, 2, "number, decimals", "Rounds towards zero", |w, a| rounded(w, a, f64::floor)),
    ("ROUNDUP", 2, 2, "number, decimals", "Rounds away from zero", |w, a| rounded(w, a, f64::ceil)),
    ("ROW", 0, 1, "cell", "The number of a row", |w, a| Ok(f64::from(a.first().map_or(Ok(w.at.row), |e| w.area(e).map(|(_, a)| a.from.row))? + 1).into())),
    ("ROWS", 1, 1, "cells", "How many rows there are", |w, a| Ok(f64::from(w.area(&a[0])?.1.rows()).into())),
    ("SEARCH", 2, 3, "wanted, text, start", "Where a text stands in another", |w, a| search(w, a, false)),
    ("SECOND", 1, 1, "time", "The second of a time", |w, a| Ok((format::time(w.number(a, 0)?).3 as f64).into())),
    ("SIGN", 1, 1, "number", "1, 0 or -1, as the number is above, at or below zero", |w, a| angle(w, a, |n| if n == 0.0 { 0.0 } else { n.signum() })),
    ("SIN", 1, 1, "angle", "The sine of an angle", |w, a| angle(w, a, f64::sin)),
    ("SMALL", 2, 2, "numbers, place", "The smallest number, the second smallest and so on", |w, a| {
        let (mut all, k) = (w.list(&a[..1])?, count(w.whole(a, 1)?)?);
        all.sort_by(f64::total_cmp);
        k.checked_sub(1).and_then(|k| all.get(k)).map(|n| (*n).into()).ok_or(Fault::Number)
    }),
    ("SQRT", 1, 1, "number", "The square root", |w, a| angle(w, a, f64::sqrt)),
    ("STDEV", 1, MANY, "number, …", "How far numbers lie from their average, for a sample", |w, a| Ok(deviation(&w.list(a)?, true)?.sqrt().into())),
    ("STDEVP", 1, MANY, "number, …", "How far numbers lie from their average", |w, a| Ok(deviation(&w.list(a)?, false)?.sqrt().into())),
    ("SUBSTITUTE", 3, 4, "text, old, new, which", "Replaces a text in another", |w, a| {
        let (t, old, new) = (w.text(a, 0)?, w.text(a, 1)?, w.text(a, 2)?);
        if old.is_empty() {
            return Ok(Value::Text(t));
        }
        let Some(_) = a.get(3) else {
            let longer = t.matches(&*old).count().saturating_mul(new.len());
            return if longer > LONGEST_TEXT * 4 { Err(Fault::Value) } else { joined(t.replace(&*old, &new)) };
        };
        let which = count(w.whole(a, 3)?)?.checked_sub(1).ok_or(Fault::Value)?;
        match t.match_indices(&*old).nth(which) {
            Some((i, _)) => joined([&t[..i], &new, &t[i + old.len()..]].concat()),
            None => Ok(Value::Text(t)),
        }
    }),
    ("SUM", 1, MANY, "number, …", "Adds numbers", |w, a| {
        // Keeps what a sum loses in its last digits.
        let (mut sum, mut lost, mut size) = (0.0f64, 0.0, 0.0f64);
        w.numbers(a, &mut |n| {
            let next = sum + n;
            lost += if sum.abs() >= n.abs() { (sum - next) + n } else { (n - next) + sum };
            (sum, size) = (next, size.max(n.abs()));
        })?;
        let sum = sum + lost;
        // 0.1+0.2+0.3-0.6 is nothing, and not what the last digit of each says.
        Ok(if sum.abs() < size * 3e-16 { 0.0 } else { sum }.into())
    }),
    ("SUMIF", 2, 3, "cells, condition, numbers", "Adds numbers where a condition is met", |w, a| Ok(sum_where(w, a.get(2), &a[..2])?.0.into())),
    ("SUMIFS", 3, MANY, "numbers, cells, condition, …", "Adds numbers where all conditions are met", |w, a| Ok(sum_where(w, Some(&a[0]), &a[1..])?.0.into())),
    ("SUMPRODUCT", 1, MANY, "cells, …", "Multiplies the cells of areas and adds the products", |w, a| {
        let areas = a.iter().map(|e| w.area(e)).collect::<Result<Vec<_>, _>>()?;
        let first = areas[0].1;
        if areas.iter().any(|(_, a)| (a.rows(), a.columns()) != (first.rows(), first.columns())) {
            return Err(Fault::Value);
        }
        let mut sum = 0.0;
        w.cells(areas[0].0, first, &mut |p, v| {
            let mut all = if let Value::Number(n) = v { *n } else { 0.0 };
            if let Value::Fault(f) = v {
                return Err(*f);
            }
            for (s, a) in &areas[1..] {
                all *= match a.from.moved(i64::from(p.row - first.from.row), i64::from(p.col - first.from.col)).map(|p| w.read(*s, p)) {
                    Some(Value::Number(n)) => n,
                    Some(Value::Fault(f)) => return Err(f),
                    _ => 0.0,
                };
            }
            sum += all;
            Ok(true)
        })?;
        Ok(sum.into())
    }),
    ("SWITCH", 3, MANY, "value, case, result, …", "The result for the case that is the same as a value", |w, a| {
        let v = w.value(&a[0]);
        if let Value::Fault(f) = v {
            return Err(f);
        }
        for two in a[1..].chunks(2) {
            match two {
                [case, result] if w.value(case).compare(&v).is_eq() => return Ok(w.value(result)),
                [other] => return Ok(w.value(other)),
                _ => {}
            }
        }
        Err(Fault::Missing)
    }),
    ("TAN", 1, 1, "angle", "The tangent of an angle", |w, a| angle(w, a, f64::tan)),
    ("TEXT", 2, 2, "value, format", "A number written in a format", |w, a| joined(format::by_code(&w.value(&a[0]), &w.text(a, 1)?, w.speaks))),
    ("TEXTJOIN", 3, MANY, "between, skip empty, text, …", "Joins texts with something between them", |w, a| {
        let (between, skip) = (w.text(a, 0)?, w.value(&a[1]).truth()?);
        let mut out: Option<String> = None;
        w.values(&a[2..], &mut |v| {
            let t = v.text()?;
            if t.is_empty() && skip {
                return Ok(());
            }
            let all = match &mut out {
                Some(all) => {
                    all.push_str(&between);
                    all
                }
                none => none.insert(String::new()),
            };
            all.push_str(&t);
            if all.len() > LONGEST_TEXT * 4 { Err(Fault::Value) } else { Ok(()) }
        })?;
        joined(out.unwrap_or_default())
    }),
    ("TIME", 3, 3, "hour, minute, second", "The time of a day", |w, a| {
        let s = w.whole(a, 0)?.saturating_mul(3600).saturating_add(w.whole(a, 1)?.saturating_mul(60)).saturating_add(w.whole(a, 2)?);
        if s < 0 { Err(Fault::Number) } else { Ok(((s % 86_400) as f64 / 86_400.0).into()) }
    }),
    ("TODAY", 0, 0, "", "The date of today", |w, _| Ok(w.now.floor().into())),
    ("TRIM", 1, 1, "text", "A text without spaces that are not needed", |w, a| {
        changed(w, a, |t| t.split(' ').filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" "))
    }),
    ("TRUE", 0, 0, "", "True", |_, _| Ok(true.into())),
    ("TRUNC", 1, 2, "number, decimals", "Cuts decimals off", |w, a| rounded(w, a, f64::floor)),
    ("UPPER", 1, 1, "text", "A text in capital letters", |w, a| changed(w, a, str::to_uppercase)),
    ("VALUE", 1, 1, "text", "The number in a text", |w, a| Ok(w.number(a, 0)?.into())),
    ("VAR", 1, MANY, "number, …", "The variance of a sample", |w, a| Ok(deviation(&w.list(a)?, true)?.into())),
    ("VARP", 1, MANY, "number, …", "The variance", |w, a| Ok(deviation(&w.list(a)?, false)?.into())),
    ("VLOOKUP", 3, 4, "wanted, table, column, near", "Looks for a value in the first column of a table", |w, a| lookup(w, a, true)),
    ("WEEKDAY", 1, 2, "date, type", "The day of the week as a number", |w, a| {
        let n = w.number(a, 0)?;
        format::date(n)?;
        let day = format::weekday(n) as i64;
        Ok((match w.whole_or(a, 1, 1)? {
            1 | 17 => day + 1,
            2 | 11 => (day + 6) % 7 + 1,
            3 => (day + 6) % 7,
            t @ 12..=16 => (day - (t - 10)).rem_euclid(7) + 1,
            _ => return Err(Fault::Number),
        } as f64)
            .into())
    }),
    ("WORKDAY", 2, 3, "start, days, holidays", "The date some working days later", |w, a| {
        let (mut n, mut days) = (w.number(a, 0)?.floor(), w.whole(a, 1)?);
        let free = w.list(a.get(2..).unwrap_or_default())?;
        while days != 0 {
            w.spend(1 + free.len() as u64 / 8)?;
            n += days.signum() as f64;
            format::date(n)?;
            if !is_free(n, &free) {
                days -= days.signum();
            }
        }
        Ok(n.into())
    }),
    ("XLOOKUP", 3, 4, "wanted, cells, results, otherwise", "Looks for a value and gives the one next to it", |w, a| {
        let results = w.area(&a[2])?;
        match find_in(w, &w.value(&a[0]), w.area(&a[1])?, 0) {
            Ok(i) if results.1.columns() == 1 => inside(w, results, i.into(), 0),
            Ok(i) if results.1.rows() == 1 => inside(w, results, 0, i.into()),
            Ok(_) => Err(Fault::Value),
            Err(Fault::Missing) if a.len() == 4 => Ok(w.value(&a[3])),
            Err(f) => Err(f),
        }
    }),
    ("XOR", 1, MANY, "test, …", "Whether an odd number of tests is true", |w, a| {
        let mut odd = false;
        w.truths(a, &mut |b| odd ^= b)?;
        Ok(odd.into())
    }),
    ("YEAR", 1, 1, "date", "The year of a date", |w, a| Ok((day_parts(w, a)?.0 as f64).into())),
]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formula::parse;
    use crate::place::at;

    /// A sheet of texts, typed row by row.
    struct Grid(Vec<Vec<Value>>);

    impl Source for Grid {
        fn value(&self, _: u32, p: Place) -> Value {
            self.0.get(p.row as usize).and_then(|r| r.get(p.col as usize)).cloned().unwrap_or_default()
        }

        fn each(&self, _: u32, area: Area, f: &mut dyn FnMut(Place, &Value) -> bool) {
            for col in area.from.col..=area.to.col.min(20) {
                for row in area.from.row..=area.to.row.min(20) {
                    let v = self.value(0, at(row, col));
                    if !v.is_empty() && !f(at(row, col), &v) {
                        return;
                    }
                }
            }
        }

        fn used(&self, _: u32) -> Area {
            Area::new(at(0, 0), at(20, 20))
        }
    }

    fn grid() -> Grid {
        let rows = ["apple|3|10|24/12/2026", "Banana|5|20|", "cherry|8|30|", "apple pie|2.5|40|", "|x|50|"];
        Grid(rows.iter().map(|r| r.split('|').map(|t| format::read(t, Speaks::default()).0).collect()).collect())
    }

    fn within(t: &str, left: u64) -> Value {
        let grid = grid();
        let (left, seed) = (Counter::new(left), Counter::new(1));
        let w = Work { source: &grid, sheet: 0, at: at(1, 6), now: 46_380.75, speaks: Speaks::default(), left: &left, seed: &seed };
        w.value(&parse(t, &()).unwrap_or_else(|e| panic!("{t}: {e:?}")))
    }

    fn of(t: &str) -> String {
        within(t, 100_000).plain()
    }

    fn check(all: &[(&str, &str)]) {
        for (t, wanted) in all {
            assert_eq!(of(t), *wanted, "{t}");
        }
    }

    #[test]
    fn the_list_is_in_order_and_whole() {
        assert!(ALL.windows(2).all(|w| w[0].name < w[1].name));
        assert!(ALL.iter().all(|f| !f.name.is_empty() && !f.about.is_empty() && f.least <= f.most && (f.most == 0) == f.takes.is_empty()));
        assert_eq!((find("sum").map(|f| f.name), find("_xlfn.STDEV.S").map(|f| f.name), find("SUMM")), (Some("SUM"), Some("STDEV"), None));
    }

    #[test]
    fn signs() {
        check(&[
            ("1+2*3^2", "19"),
            ("-2^2", "4"),
            ("2^3^2", "64"),
            ("10-3-2", "5"),
            ("50%*4", "2"),
            ("1/0", "#DIV/0!"),
            ("\"a\"/0", "#VALUE!"),
            ("\"3\"+1", "4"),
            ("\"a\"&1&TRUE", "a1TRUE"),
            ("\"A\"=\"a\"", "TRUE"),
            ("1<\"a\"", "TRUE"),
            ("0.1+0.2=0.3", "TRUE"),
            ("0.3-0.1-0.2", "0"),
            ("Z9=0", "TRUE"),
            ("Z9=\"\"", "TRUE"),
            ("1=1=TRUE", "TRUE"),
            ("NOPE(1)", "#NAME?"),
            ("nope", "#NAME?"),
            ("#N/A+1", "#N/A"),
            ("B1:B5", "5"),
            ("B1:C5", "#VALUE!"),
            ("0^0", "#NUM!"),
            ("0^-1", "#DIV/0!"),
            ("(-8)^(1/3)", "#NUM!"),
        ]);
        assert_eq!(of(&("1".to_owned() + &"+1".repeat(1000))), "1001");
    }

    #[test]
    fn sums_and_statistics() {
        check(&[
            ("SUM(B1:B5)", "18.5"),
            ("SUM(B:B,1,\"2\")", "21.5"),
            ("SUM(\"x\")", "#VALUE!"),
            ("SUM(0.1,0.2,0.3,-0.6)", "0"),
            ("AVERAGE(C1:C5)", "30"),
            ("AVERAGE(A1:A3)", "#DIV/0!"),
            ("MIN(B1:B5)&MAX(B1:B5)&MAX(A1:A3)", "2.580"),
            ("COUNT(B1:B5,1,\"a\")", "5"),
            ("COUNTA(A1:B5)", "9"),
            ("COUNTBLANK(A1:B5)", "1"),
            ("COUNTBLANK(A:A)", "1048572"),
            ("MEDIAN(B1:B4)", "4"),
            ("MODE(1,2,2,3)", "2"),
            ("MODE(1,2)", "#N/A"),
            ("ROUND(STDEV(1,2,3,4),4)", "1.291"),
            ("VARP(1,2,3,4)", "1.25"),
            ("STDEV(1)", "#DIV/0!"),
            ("LARGE(C1:C5,2)&SMALL(C1:C5,2)", "4020"),
            ("LARGE(C1:C5,6)", "#NUM!"),
            ("RANK(20,C1:C5)&RANK(20,C1:C5,1)", "42"),
            ("PRODUCT(2,3,4)", "24"),
            ("SUMPRODUCT(B1:B3,C1:C3)", "370"),
            ("SUMPRODUCT(B1:B3,C1:C2)", "#VALUE!"),
        ]);
    }

    #[test]
    fn conditions() {
        check(&[
            ("SUMIF(A1:A5,\"apple\",C1:C5)", "10"),
            ("SUMIF(A1:A5,\"APPLE*\",C1)", "50"),
            ("SUMIF(C1:C5,\">=30\")", "120"),
            ("SUMIFS(C1:C5,A1:A5,\"*an*\",B1:B5,\">4\")", "20"),
            ("COUNTIF(B1:B5,\"<>3\")", "4"),
            ("COUNTIF(A1:A5,\"\")", "1"),
            ("COUNTIF(A:A,\"\")", "1048572"),
            ("COUNTIF(A1:A5,\"?????\")", "1"),
            ("COUNTIF(B1:B5,3)", "1"),
            ("COUNTIF(B1:B5,\"x\")", "1"),
            ("COUNTIFS(A1:A5,\"a*\",C1:C5,\"<20\")", "1"),
            ("COUNTIFS(A1:A5,\"a*\",C1:C4,\"<20\")", "#VALUE!"),
            ("AVERAGEIF(A1:A5,\"a*\",C1:C5)", "25"),
            ("AVERAGEIF(A1:A5,\"z\",C1:C5)", "#DIV/0!"),
            ("MAXIFS(C1:C5,A1:A5,\"a*\")&MINIFS(C1:C5,B1:B5,\">4\")", "4020"),
        ]);
        assert!(like("what?", "what~?") && !like("whats", "what~?") && like("abc", "*") && !like("abc", "ab"));
        assert!(!like(&"a".repeat(3000), &("*a".repeat(1000) + "b")), "and it is quick");
    }

    #[test]
    fn logic() {
        check(&[
            ("IF(B1>2,\"yes\",1/0)", "yes"),
            ("IF(FALSE,1)", "FALSE"),
            ("IF(1/0,1,2)", "#DIV/0!"),
            ("IF(TRUE,,2)&\"\"", ""),
            ("AND(1,TRUE)&OR(0,FALSE)&XOR(1,1,1)&NOT(0)", "TRUEFALSETRUETRUE"),
            ("AND(A1:A3)", "#VALUE!"),
            ("IFERROR(1/0,\"none\")&IFNA(NA(),2)", "none2"),
            ("IFNA(1/0,2)", "#DIV/0!"),
            ("IFS(FALSE,1,TRUE,2)&SWITCH(3,1,\"a\",3,\"b\")&SWITCH(9,1,\"a\",\"other\")", "2bother"),
            ("IFS(FALSE,1)", "#N/A"),
            ("ISBLANK(Z1)&ISNUMBER(B1)&ISTEXT(A1)&ISERROR(1/0)&ISNA(1/0)", "TRUETRUETRUETRUEFALSE"),
        ]);
    }

    #[test]
    fn numbers() {
        check(&[
            ("ROUND(2.345,2)&\" \"&ROUND(-1.5,0)&\" \"&ROUND(1234,-2)", "2.35 -2 1200"),
            ("ROUNDUP(4.35,2)&\" \"&ROUNDUP(1.01,0)&\" \"&ROUNDDOWN(-1.99,1)", "4.35 2 -1.9"),
            ("TRUNC(-1.9)&INT(-1.9)", "-1-2"),
            ("MOD(-3,2)&MOD(5,-3)", "1-1"),
            ("MOD(1,0)", "#DIV/0!"),
            ("CEILING(4.2,0.5)&\" \"&FLOOR(4.7,0.5)&\" \"&MROUND(7,5)", "4.5 4.5 5"),
            ("SQRT(16)&ABS(-2)&SIGN(-5)", "42-1"),
            ("SQRT(-1)", "#NUM!"),
            ("LOG(8,2)&LOG10(1000)&LN(1)", "330"),
            ("LN(0)", "#NUM!"),
            ("GCD(12,18)&LCM(4,6)&FACT(5)", "612120"),
            ("FACT(171)", "#NUM!"),
            ("EVEN(3)&ODD(2)&EVEN(-1)", "43-2"),
            ("QUOTIENT(7,2)", "3"),
            ("ROUND(DEGREES(PI()),5)&ROUND(SIN(RADIANS(30)),5)", "1800.5"),
            ("AND(RAND()<1,RANDBETWEEN(1,6)<=6)", "TRUE"),
            ("1E300*1E300", "#NUM!"),
        ]);
    }

    #[test]
    fn texts() {
        check(&[
            ("LEN(\"กำลัง\")", "5"),
            ("LEFT(\"สวัสดี\",2)&RIGHT(\"abc\",9)&MID(\"abcdef\",2,3)", "สวabcbcd"),
            ("LEFT(\"a\",-1)", "#VALUE!"),
            ("UPPER(\"aé\")&LOWER(\"AB\")&PROPER(\"john o'neil\")", "AÉabJohn O'Neil"),
            ("TRIM(\"  a   b \")", "a b"),
            ("CONCAT(A1:B2)&CONCATENATE(1,\"x\")", "apple3Banana51x"),
            ("TEXTJOIN(\", \",TRUE,A1:A5)", "apple, Banana, cherry, apple pie"),
            ("FIND(\"n\",A2)&SEARCH(\"B?N\",A2)", "31"),
            ("FIND(\"b\",A2)", "#VALUE!"),
            ("SUBSTITUTE(\"a-b-c\",\"-\",\"+\")&SUBSTITUTE(\"a-b-c\",\"-\",\"+\",2)", "a+b+ca-b+c"),
            ("REPLACE(\"abcdef\",2,3,\"X\")&REPT(\"ab\",2)", "aXefabab"),
            ("REPT(\"abc\",1000000)", "#VALUE!"),
            ("EXACT(\"a\",\"A\")&CODE(\"A\")&CHAR(66)", "FALSE65B"),
            ("VALUE(\"1,200\")+1", "1201"),
            ("TEXT(1234.5,\"#,##0.00\")&TEXT(D1,\"yyyy-mm-dd\")", "1,234.502026-12-24"),
        ]);
    }

    #[test]
    fn money_in_words() {
        for (n, words) in [
            (0.0, "ศูนย์บาทถ้วน"),
            (1.0, "หนึ่งบาทถ้วน"),
            (11.0, "สิบเอ็ดบาทถ้วน"),
            (21.25, "ยี่สิบเอ็ดบาทยี่สิบห้าสตางค์"),
            (101.0, "หนึ่งร้อยเอ็ดบาทถ้วน"),
            (0.5, "ห้าสิบสตางค์"),
            (1_000_001.0, "หนึ่งล้านเอ็ดบาทถ้วน"),
            (12_000_000.01, "สิบสองล้านบาทหนึ่งสตางค์"),
            (-5.0, "ลบห้าบาทถ้วน"),
        ] {
            assert_eq!(baht_text(n).as_deref(), Ok(words));
        }
        assert_eq!(baht_text(1e20), Err(Fault::Number));
    }

    #[test]
    fn dates() {
        check(&[
            ("TODAY()&\" \"&NOW()", "46380 46380.75"),
            ("YEAR(D1)&\"-\"&MONTH(D1)&\"-\"&DAY(D1)", "2026-12-24"),
            ("DATE(2024,2,30)=DATE(2024,3,1)", "TRUE"),
            ("WEEKDAY(D1)&WEEKDAY(D1,2)&WEEKDAY(D1,3)", "543"),
            ("HOUR(0.75)&MINUTE(TIME(1,30,0))&SECOND(TIME(0,0,5))", "18305"),
            ("DAY(EDATE(DATE(2024,1,31),1))&DAY(EOMONTH(DATE(2023,1,5),1))", "2928"),
            ("DAYS(D1,DATE(2026,12,1))", "23"),
            ("DATEDIF(DATE(2000,12,25),D1,\"y\")&\" \"&DATEDIF(DATE(2000,12,25),D1,\"ym\")&\" \"&DATEDIF(DATE(2026,1,31),DATE(2026,3,1),\"md\")", "25 11 1"),
            ("NETWORKDAYS(DATE(2026,12,21),DATE(2026,12,27))", "5"),
            ("NETWORKDAYS(DATE(2026,12,21),DATE(2026,12,27),D1)", "4"),
            ("WORKDAY(D1,2)=DATE(2026,12,28)", "TRUE"),
            ("YEAR(-1)", "#NUM!"),
        ]);
        assert_eq!(within("WORKDAY(1,1000000000)", 100_000), Fault::TooMuch.into());
    }

    #[test]
    fn looking_up() {
        check(&[
            ("VLOOKUP(\"BANANA\",A1:C5,3,FALSE)", "20"),
            ("VLOOKUP(\"kiwi\",A1:C5,3,FALSE)", "#N/A"),
            ("VLOOKUP(\"apple\",A1:C5,4,FALSE)", "#REF!"),
            ("VLOOKUP(35,C1:C5,1)", "30"),
            ("VLOOKUP(5,C1:C5,1)", "#N/A"),
            ("HLOOKUP(3,A1:C5,2,FALSE)", "5"),
            ("MATCH(\"ch*\",A1:A5,0)&MATCH(25,C1:C5)", "32"),
            ("MATCH(1,A1:C5,0)", "#N/A"),
            ("INDEX(A1:C5,2,3)&INDEX(C1:C5,4)&INDEX(A1:C1,3)", "204010"),
            ("INDEX(A1:C5,9,1)", "#REF!"),
            ("INDEX(A1:C5,0,1)", "#VALUE!"),
            ("XLOOKUP(\"cherry\",A1:A5,C1:C5)&XLOOKUP(\"kiwi\",A1:A5,C1:C5,\"no\")", "30no"),
            ("CHOOSE(2,\"a\",\"b\")&ROW()&COLUMN()&ROW(B5)&ROWS(A1:B3)&COLUMNS(A1:B3)", "b27532"),
        ]);
    }

    #[test]
    fn money() {
        check(&[
            ("ROUND(PMT(0.05/12,360,3000000),2)", "-16104.65"),
            ("PMT(0,10,1000)", "-100"),
            ("ROUND(FV(0.06/12,10,-200,-500,1),2)", "2581.4"),
            ("ROUND(PV(0.08/12,240,500),2)", "-59777.15"),
            ("ROUND(NPER(0.01,-100,1000),2)", "10.59"),
        ]);
    }

    #[test]
    fn there_is_an_end_to_reading() {
        assert_eq!(within("SUM(C1:C5)", 3), Fault::TooMuch.into());
        assert_eq!(within("C1+C2", 1), Fault::TooMuch.into());
    }
}
