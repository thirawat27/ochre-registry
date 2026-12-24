//! How numbers and dates are written, and how what is typed is read.

use crate::value::{Fault, Value};

/// Most digits behind the point.
pub const DECIMALS: u8 = 10;
/// The last day that has a number: 31 December 9999.
const LAST_DAY: f64 = 2_958_465.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    #[default]
    General,
    /// `1,234.50`
    Number,
    /// `1234.50`
    Fixed,
    Percent,
    Baht,
    Date,
    LongDate,
    DateTime,
    Time,
    /// What is typed stays as it is.
    Text,
}

impl Kind {
    pub fn is_date(self) -> bool {
        matches!(self, Self::Date | Self::LongDate | Self::DateTime | Self::Time)
    }

    pub fn has_decimals(self) -> bool {
        matches!(self, Self::Number | Self::Fixed | Self::Percent | Self::Baht)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Format {
    pub kind: Kind,
    pub decimals: u8,
}

/// How dates are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Speaks {
    pub thai: bool,
    /// Years are counted in the Buddhist era.
    pub era: bool,
}

impl Speaks {
    pub fn now() -> Self {
        let thai = alovira::is_thai();
        Self { thai, era: thai && rt::config_get(abi::config::ERA_CE) != 1 }
    }

    fn year(self, y: i64) -> i64 {
        if self.era { y + 543 } else { y }
    }
}

const MONTHS: [(&str, &str, &str); 12] = [
    ("January", "มกราคม", "ม.ค."),
    ("February", "กุมภาพันธ์", "ก.พ."),
    ("March", "มีนาคม", "มี.ค."),
    ("April", "เมษายน", "เม.ย."),
    ("May", "พฤษภาคม", "พ.ค."),
    ("June", "มิถุนายน", "มิ.ย."),
    ("July", "กรกฎาคม", "ก.ค."),
    ("August", "สิงหาคม", "ส.ค."),
    ("September", "กันยายน", "ก.ย."),
    ("October", "ตุลาคม", "ต.ค."),
    ("November", "พฤศจิกายน", "พ.ย."),
    ("December", "ธันวาคม", "ธ.ค."),
];
const DAYS: [(&str, &str, &str); 7] = [
    ("Sunday", "อาทิตย์", "อา."),
    ("Monday", "จันทร์", "จ."),
    ("Tuesday", "อังคาร", "อ."),
    ("Wednesday", "พุธ", "พ."),
    ("Thursday", "พฤหัสบดี", "พฤ."),
    ("Friday", "ศุกร์", "ศ."),
    ("Saturday", "เสาร์", "ส."),
];

fn long(of: &(&'static str, &'static str, &'static str), s: Speaks) -> &'static str {
    if s.thai { of.1 } else { of.0 }
}

fn short(of: &(&'static str, &'static str, &'static str), s: Speaks) -> &'static str {
    if s.thai { of.2 } else { &of.0[..3] }
}

// ---- Dates ----

/// Days from 1 January 1970.
fn days_of(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let of_year = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z.rem_euclid(146_097);
    let y = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * y + y / 4 - y / 100);
    let month = (5 * of_year + 2) / 153;
    let m = if month < 10 { month + 3 } else { month - 9 };
    (y + era * 400 + i64::from(m <= 2), m, of_year - (153 * month + 2) / 5 + 1)
}

/// 30 December 1899 is day 0. All spreadsheets believe that there was a 29 February 1900, which
/// is day 60, so before that they are a day off.
const START: i64 = -25_569;

/// The number of a day. Months and days may be too large or too small and are counted on.
pub fn day(y: i64, m: i64, d: i64) -> Result<f64, Fault> {
    if !(0..10_000).contains(&y) || m.abs() > 200_000 || d.abs() > 4_000_000 {
        return Err(Fault::Number);
    }
    // Years below 1900 count from there, as elsewhere.
    let y = if y < 1900 { y + 1900 } else { y };
    let (y, m) = (y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1);
    let n = days_of(y, m, 1) + d - 1 - START;
    let n = if n <= 60 { n - 1 } else { n } as f64;
    if (0.0..=LAST_DAY).contains(&n) { Ok(n) } else { Err(Fault::Number) }
}

/// Year, month and day of a number.
pub fn date(n: f64) -> Result<(i64, i64, i64), Fault> {
    if !(0.0..LAST_DAY + 1.0).contains(&n) {
        return Err(Fault::Number);
    }
    Ok(match n.floor() as i64 {
        0 => (1900, 1, 0),
        60 => (1900, 2, 29),
        n if n < 60 => civil(n + 1 + START),
        n => civil(n + START),
    })
}

/// Hours, minutes and seconds of a number, and the days before them, which rounding may add to.
pub fn time(n: f64) -> (f64, i64, i64, i64) {
    let seconds = ((n - n.floor()) * 86_400.0).round() as i64;
    let (days, s) = (n.floor() + (seconds / 86_400) as f64, seconds % 86_400);
    (days, s / 3600, s / 60 % 60, s % 60)
}

/// 0 is Sunday.
pub fn weekday(n: f64) -> usize {
    (n.floor() as i64 + 6).rem_euclid(7) as usize
}

/// The number of this moment.
pub fn now() -> f64 {
    let s = rt::time::local_secs();
    (s / 86_400) as f64 - START as f64 + (s % 86_400) as f64 / 86_400.0
}

// ---- Writing ----

/// A number without a format, with at most so many digits that count.
pub fn general(n: f64, digits: usize) -> String {
    if n == 0.0 {
        return "0".into();
    }
    let rounded: f64 = format!("{:.*e}", digits.clamp(1, 17) - 1, n).parse().unwrap_or(n);
    let size = rounded.abs();
    if (1e-9..1e15).contains(&size) && size < 10f64.powi(digits.max(11) as i32) {
        return format!("{rounded}");
    }
    let text = format!("{rounded:e}");
    let (mantissa, power) = text.split_once('e').unwrap_or((&text, "0"));
    let power: i32 = power.parse().unwrap_or(0);
    format!("{mantissa}E{}{:02}", if power < 0 { '-' } else { '+' }, power.abs())
}

/// Digits with a comma between each three before the point.
fn grouped(plain: &str) -> String {
    let (whole, rest) = plain.split_once('.').map_or((plain, None), |(w, r)| (w, Some(r)));
    let (sign, whole) = whole.strip_prefix('-').map_or(("", whole), |w| ("-", w));
    let mut out = String::from(sign);
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if let Some(r) = rest {
        out.push('.');
        out.push_str(r);
    }
    out
}

/// Rounds halves away from zero, as people do, and not as the number is stored: 1.005 is 1.01.
pub fn round(n: f64, decimals: i32) -> f64 {
    if !(-300..=300).contains(&decimals) {
        return if decimals > 0 { n } else { 0.0 };
    }
    let k = 10f64.powi(decimals.abs());
    let scaled = if decimals >= 0 { n * k } else { n / k };
    if !scaled.is_finite() || scaled.abs() >= 1e15 {
        return n;
    }
    let whole = scaled.abs().trunc();
    let up = scaled.abs() - whole >= 0.5 - scaled.abs().max(1.0) * 4e-16;
    let r = (whole + f64::from(u8::from(up))).copysign(n);
    (if decimals >= 0 { r / k } else { r * k }) + 0.0
}

fn decimals(n: f64, decimals: u8) -> String {
    let text = format!("{:.*}", usize::from(decimals), round(n, i32::from(decimals)));
    // Nothing is written as less than nothing.
    if text.bytes().all(|b| matches!(b, b'-' | b'0' | b'.')) { text.replace('-', "") } else { text }
}

impl Format {
    pub fn new(kind: Kind, decimals: u8) -> Self {
        Self { kind, decimals }
    }

    /// A value as the cell shows it. `digits` limits a number without a format.
    pub fn show(self, v: &Value, digits: usize, s: Speaks) -> String {
        let Value::Number(n) = v else { return v.plain() };
        let n = *n;
        let sign = if n < 0.0 { "-" } else { "" };
        let huge = n.abs() >= 1e21;
        match self.kind {
            Kind::General | Kind::Text => general(n, digits),
            _ if huge => general(n, digits),
            Kind::Number => grouped(&decimals(n, self.decimals)),
            Kind::Fixed => decimals(n, self.decimals),
            Kind::Percent => decimals(n * 100.0, self.decimals) + "%",
            Kind::Baht => {
                let text = grouped(&decimals(n.abs(), self.decimals));
                let sign = if text.bytes().any(|b| (b'1'..=b'9').contains(&b)) { sign } else { "" };
                format!("{sign}฿{text}")
            }
            Kind::Time => {
                let (_, h, m, sec) = time(n);
                if sec == 0 { format!("{h:02}:{m:02}") } else { format!("{h:02}:{m:02}:{sec:02}") }
            }
            Kind::Date | Kind::LongDate | Kind::DateTime => {
                let (days, h, min, _) = if self.kind == Kind::DateTime { time(n) } else { (n, 0, 0, 0) };
                let Ok((y, m, d)) = date(days) else { return general(n, digits) };
                let year = s.year(y);
                match self.kind {
                    Kind::Date => format!("{d}/{m}/{year}"),
                    Kind::DateTime => format!("{d}/{m}/{year} {h:02}:{min:02}"),
                    _ => format!("{d} {} {year}", long(&MONTHS[(m - 1) as usize], s)),
                }
            }
        }
    }

    /// The code for a file in the format .xlsx.
    pub fn code(self) -> String {
        let digits = if self.decimals == 0 { String::new() } else { format!(".{}", "0".repeat(self.decimals.into())) };
        match self.kind {
            Kind::General => "General".into(),
            Kind::Number => format!("#,##0{digits}"),
            Kind::Fixed => format!("0{digits}"),
            Kind::Percent => format!("0{digits}%"),
            Kind::Baht => format!("\"฿\"#,##0{digits}"),
            Kind::Date => "d/m/yyyy".into(),
            Kind::LongDate => "d mmmm yyyy".into(),
            Kind::DateTime => "d/m/yyyy hh:mm".into(),
            Kind::Time => "hh:mm:ss".into(),
            Kind::Text => "@".into(),
        }
    }

    /// The nearest format for a code of another program.
    pub fn of_code(code: &str) -> Self {
        let first = section(code, 0);
        let (mut plain, mut quoted, mut rest) = (String::new(), false, first.chars());
        while let Some(c) = rest.next() {
            match c {
                '"' => quoted = !quoted,
                _ if quoted => {
                    if c == '฿' {
                        plain.push(c);
                    }
                }
                '\\' | '_' | '*' => _ = rest.next(),
                '[' => {
                    // A color, a language or a currency such as `[$฿-41E]`.
                    let inside: String = rest.by_ref().take_while(|c| *c != ']').collect();
                    if inside.contains('฿') {
                        plain.push('฿');
                    } else if matches!(inside.to_ascii_lowercase().as_str(), "h" | "hh" | "m" | "mm" | "s" | "ss") {
                        plain.push_str(&inside);
                    }
                }
                _ => plain.push(c.to_ascii_lowercase()),
            }
        }
        if plain.contains("general") || plain.is_empty() {
            return Self::default();
        }
        if plain.contains('@') {
            return Self::new(Kind::Text, 0);
        }
        let has = |c: char| plain.contains(c);
        if has('y') || has('d') || (has('m') && !has('0') && !has('#')) || has('h') || has('s') && !has('0') {
            let (day, clock) = (has('y') || has('d') || !(has('h') || has('s')), has('h') || has('s'));
            let kind = match (day, clock) {
                (true, true) => Kind::DateTime,
                (true, false) if plain.contains("mmm") => Kind::LongDate,
                (true, false) => Kind::Date,
                _ => Kind::Time,
            };
            return Self::new(kind, 0);
        }
        let digits = plain.split_once('.').map_or(0, |(_, r)| r.chars().take_while(|c| matches!(c, '0' | '#' | '?')).count());
        let digits = digits.min(DECIMALS.into()) as u8;
        let kind = match () {
            () if has('%') => Kind::Percent,
            () if has('฿') => Kind::Baht,
            () if has('e') && has('+') => Kind::General,
            () if plain.contains(",#") || plain.contains(",0") => Kind::Number,
            () if has('0') || has('#') => Kind::Fixed,
            () => Kind::General,
        };
        Self::new(kind, if kind.has_decimals() { digits } else { 0 })
    }
}

/// One of the parts of a code that `;` divides: for numbers above, below and at zero.
fn section(code: &str, wanted: usize) -> &str {
    let (mut start, mut n, mut quoted, mut skips) = (0, 0, false, false);
    for (i, c) in code.char_indices() {
        match c {
            _ if std::mem::take(&mut skips) => {}
            '\\' => skips = true,
            '"' => quoted = !quoted,
            ';' if !quoted => {
                if n == wanted {
                    return &code[start..i];
                }
                (n, start) = (n + 1, i + 1);
            }
            _ => {}
        }
    }
    if n == wanted { &code[start..] } else { "" }
}

/// What the function TEXT writes.
pub fn by_code(v: &Value, code: &str, s: Speaks) -> String {
    let Value::Number(n) = v else { return v.plain() };
    let n = *n;
    if code.eq_ignore_ascii_case("general") {
        return general(n, 15);
    }
    let (below, zero) = (section(code, 1), section(code, 2));
    let (code, n) = match () {
        () if n < 0.0 && !below.is_empty() => (below, -n),
        () if n == 0.0 && !zero.is_empty() => (zero, n),
        () => (section(code, 0), n),
    };
    let tokens = tokens(code);
    let dated = tokens.iter().any(|t| matches!(t, Token::Date(..)));
    if dated { write_date(n, &tokens, s) } else { write_number(n, &tokens) }
}

#[derive(Debug, PartialEq)]
enum Token {
    Say(String),
    /// A letter such as `y` or `m`, and how often it stands there.
    Date(char, usize),
    HalfDay,
    Digit(char),
    Point,
    Comma,
    Percent,
}

fn tokens(code: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut rest = code;
    while let Some(c) = rest.chars().next() {
        let mut used = c.len_utf8();
        out.push(match c {
            '"' => {
                let end = rest[1..].find('"').map_or(rest.len(), |i| i + 1);
                used = (end + 1).min(rest.len());
                Token::Say(rest[1..end].into())
            }
            '\\' | '_' | '*' => {
                let next = rest[1..].chars().next();
                used += next.map_or(0, char::len_utf8);
                Token::Say(next.filter(|_| c == '\\').map_or(String::new(), Into::into))
            }
            _ if rest.get(..5).is_some_and(|t| t.eq_ignore_ascii_case("am/pm")) => {
                used = 5;
                Token::HalfDay
            }
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => {
                used = rest.find(|o: char| !o.eq_ignore_ascii_case(&c)).unwrap_or(rest.len());
                Token::Date(c.to_ascii_lowercase(), used)
            }
            '0' | '#' | '?' => Token::Digit(c),
            '.' => Token::Point,
            ',' => Token::Comma,
            '%' => Token::Percent,
            '[' => {
                used = rest.find(']').map_or(rest.len(), |i| i + 1);
                Token::Say(rest[1..used].trim_start_matches('$').split(['-', ']']).next().filter(|_| rest.starts_with("[$")).unwrap_or("").into())
            }
            _ => Token::Say(c.into()),
        });
        rest = &rest[used..];
    }
    out
}

fn write_date(n: f64, tokens: &[Token], s: Speaks) -> String {
    let (days, hour, min, sec) = time(n);
    let Ok((y, m, d)) = date(days) else { return Fault::Value.name().into() };
    let half = tokens.contains(&Token::HalfDay);
    let mut out = String::new();
    let mut after_hour = false;
    for (i, t) in tokens.iter().enumerate() {
        let padded = |v: i64, n: usize| if n > 1 { format!("{v:02}") } else { v.to_string() };
        match t {
            Token::Date('y', n) => out.push_str(&if *n > 2 { s.year(y).to_string() } else { format!("{:02}", s.year(y) % 100) }),
            Token::Date('m', n) => {
                // Next to hours or seconds it means minutes.
                let before_seconds = tokens[i + 1..].iter().find(|t| matches!(t, Token::Date(..))).is_some_and(|t| matches!(t, Token::Date('s', _)));
                match n {
                    1 | 2 if after_hour || before_seconds => out.push_str(&padded(min, *n)),
                    1 | 2 => out.push_str(&padded(m, *n)),
                    3 => out.push_str(short(&MONTHS[(m - 1) as usize], s)),
                    _ => out.push_str(long(&MONTHS[(m - 1) as usize], s)),
                }
            }
            Token::Date('d', n) => match n {
                1 | 2 => out.push_str(&padded(d, *n)),
                3 => out.push_str(short(&DAYS[weekday(days)], s)),
                _ => out.push_str(long(&DAYS[weekday(days)], s)),
            },
            Token::Date('h', n) => out.push_str(&padded(if half { (hour + 11) % 12 + 1 } else { hour }, *n)),
            Token::Date(_, n) => out.push_str(&padded(sec, *n)),
            Token::HalfDay => out.push_str(if hour < 12 { "AM" } else { "PM" }),
            Token::Say(t) => out.push_str(t),
            Token::Digit(c) => out.push(*c),
            Token::Point => out.push('.'),
            Token::Comma => out.push(','),
            Token::Percent => out.push('%'),
        }
        if let Token::Date(c, _) = t {
            after_hour = *c == 'h';
        }
    }
    out
}

fn write_number(n: f64, tokens: &[Token]) -> String {
    let point = tokens.iter().position(|t| *t == Token::Point).unwrap_or(tokens.len());
    let is_digit = |t: &&Token| matches!(t, Token::Digit(_));
    let after = tokens[point..].iter().filter(is_digit).count().min(30);
    let needed = tokens[point..].iter().filter(|t| **t == Token::Digit('0')).count().min(after);
    let least = tokens[..point].iter().filter(|t| **t == Token::Digit('0')).count();
    let groups = tokens[..point].contains(&Token::Comma);
    let percents = tokens.iter().filter(|t| **t == Token::Percent).count();
    let n = n * 100f64.powi(percents as i32);
    if !n.is_finite() || n.abs() >= 1e21 {
        return general(n, 15);
    }
    let text = format!("{:.after$}", round(n, after as i32).abs());
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    let mut part = part.to_owned();
    while part.len() > needed && part.ends_with('0') {
        part.pop();
    }
    let whole = if whole == "0" && least == 0 { String::new() } else { format!("{whole:0>least$}") };
    let whole = if groups { grouped(&whole) } else { whole };
    let below = n < 0.0 && text.bytes().any(|b| (b'1'..=b'9').contains(&b));
    let mut out = String::from(if below { "-" } else { "" });
    let mut wrote = [false; 2];
    for (i, t) in tokens.iter().enumerate() {
        match t {
            Token::Say(t) => out.push_str(t),
            Token::Percent => out.push('%'),
            Token::Digit(_) if i < point => {
                if !std::mem::replace(&mut wrote[0], true) {
                    out.push_str(&whole);
                }
            }
            Token::Digit(_) => {
                if !std::mem::replace(&mut wrote[1], true) {
                    out.push_str(&part);
                }
            }
            Token::Point if after == 0 || !part.is_empty() => out.push('.'),
            _ => {}
        }
    }
    out
}

// ---- Reading ----

/// What somebody means who types this: a value, and the format that goes with it.
pub fn read(text: &str, s: Speaks) -> (Value, Option<Format>) {
    let t = text.trim();
    let number = |n: f64, kind: Kind, decimals: u8| (Value::Number(n), Some(Format::new(kind, decimals)));
    if t.is_empty() {
        return (if text.is_empty() { Value::Empty } else { text.into() }, None);
    }
    if t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("false") {
        return (Value::Truth(t.eq_ignore_ascii_case("true")), None);
    }
    if let Some(f) = Fault::parse(t) {
        return (Value::Fault(f), None);
    }
    // Digits of Thai mean the same.
    let latin: String = t.chars().map(|c| if ('๐'..='๙').contains(&c) { char::from(b'0' + (c as u32 - '๐' as u32) as u8) } else { c }).collect();
    let t = latin.as_str();
    if t.len() <= 60 && t.bytes().any(|b| b.is_ascii_digit()) {
        let (sign, rest) = t.strip_prefix('-').map_or((1.0, t), |r| (-1.0, r.trim_start()));
        if let Some(rest) = rest.strip_prefix('฿')
            && let Some((n, d, _)) = digits(rest.trim_start())
        {
            return number(sign * n, Kind::Baht, d.min(DECIMALS));
        }
        if let Some(rest) = t.strip_suffix('%')
            && let Some((n, d, _)) = signed(rest.trim_end())
        {
            return number(n / 100.0, Kind::Percent, d.min(DECIMALS));
        }
        if let Some((n, d, groups)) = signed(t) {
            return if groups { number(n, Kind::Number, d.min(DECIMALS)) } else { (Value::Number(n), None) };
        }
        if let Some((n, kind)) = moment(t, s) {
            return number(n, kind, 0);
        }
    }
    (text.into(), None)
}

fn signed(t: &str) -> Option<(f64, u8, bool)> {
    let (sign, rest) = match t.as_bytes().first()? {
        b'-' => (-1.0, &t[1..]),
        b'+' => (1.0, &t[1..]),
        _ => (1.0, t),
    };
    digits(rest).map(|(n, d, g)| (sign * n, d, g))
}

/// A number without a sign, its digits behind the point, and whether it has commas. Commas have to
/// be where they belong, or `1,2` would be 12.
fn digits(t: &str) -> Option<(f64, u8, bool)> {
    if !t.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let (base, power) = t.split_once(['e', 'E']).map_or((t, None), |(b, p)| (b, Some(p)));
    let (whole, part) = base.split_once('.').unwrap_or((base, ""));
    let all_digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    let groups = whole.contains(',');
    if groups {
        let mut parts = whole.split(',');
        let first = parts.next()?;
        if first.is_empty() || first.len() > 3 || !all_digits(first) || !parts.all(|p| p.len() == 3 && all_digits(p)) {
            return None;
        }
    }
    let power_is_fine = power.is_none_or(|p| {
        let p = p.strip_prefix(['+', '-']).unwrap_or(p);
        !p.is_empty() && p.len() <= 3 && all_digits(p)
    });
    if !(groups || all_digits(whole)) || !all_digits(part) || (whole.is_empty() && part.is_empty()) || !power_is_fine {
        return None;
    }
    let n: f64 = t.replace(',', "").parse().ok()?;
    n.is_finite().then_some((n, part.len().min(255) as u8, groups))
}

/// `24/12/2026`, `2026-12-24`, `24 December 2026`, `9:30`, or a day with a time behind it.
fn moment(t: &str, s: Speaks) -> Option<(f64, Kind)> {
    if let Some(n) = clock(t) {
        return Some((n, Kind::Time));
    }
    if let Some((n, kind)) = calendar(t, s) {
        return Some((n, kind));
    }
    let (day, hour) = t.rsplit_once([' ', 'T'])?;
    let (d, _) = calendar(day.trim_end(), s)?;
    Some((d + clock(hour)?, Kind::DateTime))
}

fn clock(t: &str) -> Option<f64> {
    let mut parts = t.split(':');
    let two = |p: &str| (1..=2).contains(&p.len()).then(|| p.parse::<u32>().ok()).flatten();
    let (h, m) = (two(parts.next()?)?, two(parts.next()?)?);
    let s = match parts.next() {
        Some(p) => two(p)?,
        None => 0,
    };
    (h < 24 && m < 60 && s < 60 && parts.next().is_none()).then(|| f64::from(h * 3600 + m * 60 + s) / 86_400.0)
}

fn calendar(t: &str, s: Speaks) -> Option<(f64, Kind)> {
    let number = |p: &str| (p.len() <= 4 && p.bytes().all(|b| b.is_ascii_digit())).then(|| p.parse::<i64>().ok()).flatten();
    // Years of the Buddhist era are far ahead, so they are known without asking.
    let year = |p: &str| {
        let y = number(p)?;
        match p.len() {
            2 if s.era => Some(y + 2500 - 543),
            2 => Some(if y < 50 { y + 2000 } else { y + 1900 }),
            4 => Some(if y >= 2400 { y - 543 } else { y }),
            _ => None,
        }
    };
    let whole = |y: i64, m: i64, d: i64, kind: Kind| {
        let n = day(y, m, d).ok()?;
        // 31 February is no day.
        (y >= 1900 && date(n) == Ok((y, m, d))).then_some((n, kind))
    };
    for sep in ['/', '-', '.'] {
        let parts: Vec<&str> = t.split(sep).map(str::trim).collect();
        if let [a, b, c] = parts[..]
            && parts.iter().all(|p| number(p).is_some())
        {
            return if a.len() == 4 { whole(year(a)?, number(b)?, number(c)?, Kind::Date) } else { whole(year(c)?, number(b)?, number(a)?, Kind::Date) };
        }
    }
    let parts: Vec<&str> = t.split_whitespace().collect();
    let [d, m, y] = parts[..] else { return None };
    let is = |n: &(&str, &str, &str)| n.0.eq_ignore_ascii_case(m) || n.0[..3].eq_ignore_ascii_case(m) || n.1 == m || n.2 == m;
    let month = MONTHS.iter().position(is)? as i64 + 1;
    whole(year(y)?, month, number(d)?, Kind::LongDate)
}

#[cfg(test)]
mod tests {
    use super::*;

    const THAI: Speaks = Speaks { thai: true, era: true };
    const ENGLISH: Speaks = Speaks { thai: false, era: false };

    fn shown(kind: Kind, decimals: u8, n: f64) -> String {
        Format::new(kind, decimals).show(&n.into(), 11, ENGLISH)
    }

    #[test]
    fn numbers_are_written() {
        assert_eq!([0.1 + 0.2, 1e20, 1.0 / 3.0, -5.0, 1e-12].map(|n| general(n, 11)), ["0.3", "1E+20", "0.33333333333", "-5", "1E-12"]);
        assert_eq!(general(123_456_789_012.0, 15), "123456789012");
        assert_eq!(shown(Kind::Number, 2, -1_234_567.891), "-1,234,567.89");
        assert_eq!(shown(Kind::Number, 0, 999.5), "1,000");
        assert_eq!((shown(Kind::Percent, 1, 0.1234), shown(Kind::Baht, 2, -1200.5)), ("12.3%".into(), "-฿1,200.50".into()));
        assert_eq!((shown(Kind::Fixed, 1, -0.04), shown(Kind::Baht, 0, -0.1)), ("0.0".into(), "฿0".into()));
        assert_eq!(Format::new(Kind::Baht, 2).show(&"abc".into(), 9, ENGLISH), "abc");
        assert_eq!(shown(Kind::Number, 2, 1e300), "1E+300");
    }

    #[test]
    fn halves_go_up() {
        assert_eq!([(1.005, 2), (2.5, 0), (-2.5, 0), (1234.0, -2), (0.285, 2), (1.0049, 2)].map(|(n, d)| round(n, d)), [1.01, 3.0, -3.0, 1200.0, 0.29, 1.0]);
        assert_eq!((round(1e300, 5), round(5.0, -400), round(5.5, 400)), (1e300, 0.0, 5.5));
    }

    #[test]
    fn days_have_numbers() {
        assert_eq!((day(1900, 1, 1), day(1900, 2, 28), day(1900, 3, 1), day(2024, 2, 29)), (Ok(1.0), Ok(59.0), Ok(61.0), Ok(45_351.0)));
        assert_eq!((day(2024, 14, 1), day(2024, 3, 0)), (day(2025, 2, 1), day(2024, 2, 29)));
        assert_eq!((day(9999, 12, 31), day(9999, 12, 32), day(10_000, 1, 1)), (Ok(LAST_DAY), Err(Fault::Number), Err(Fault::Number)));
        for n in (1..2_958_000).step_by(997) {
            let (y, m, d) = date(f64::from(n)).expect("a day");
            assert_eq!(day(y, m, d), Ok(f64::from(n)));
        }
        assert_eq!((date(60.0), date(-1.0), date(f64::NAN)), (Ok((1900, 2, 29)), Err(Fault::Number), Err(Fault::Number)));
        assert_eq!(weekday(45_351.0), 4, "a Thursday");
        assert_eq!(time(1.999_999_9), (2.0, 0, 0, 0));
    }

    #[test]
    fn dates_are_written() {
        let n: Value = 46_380.5.into();
        let of = |kind, s| Format::new(kind, 0).show(&n, 11, s);
        assert_eq!((of(Kind::Date, ENGLISH), of(Kind::Date, THAI)), ("24/12/2026".into(), "24/12/2569".into()));
        assert_eq!((of(Kind::LongDate, THAI), of(Kind::DateTime, ENGLISH)), ("24 ธันวาคม 2569".into(), "24/12/2026 12:00".into()));
        assert_eq!(of(Kind::Time, ENGLISH), "12:00");
        assert_eq!(Format::new(Kind::Date, 0).show(&(-3.0).into(), 11, ENGLISH), "-3");
    }

    #[test]
    fn typed_things_are_understood() {
        let of = |t: &str| read(t, ENGLISH);
        assert_eq!(of("12"), (12.0.into(), None));
        assert_eq!(of(" -1.5e3 "), ((-1500.0).into(), None));
        assert_eq!(of("1,234.50"), (1234.5.into(), Some(Format::new(Kind::Number, 2))));
        assert_eq!(of("12.5%"), (0.125.into(), Some(Format::new(Kind::Percent, 1))));
        assert_eq!(of("-฿1,200"), ((-1200.0).into(), Some(Format::new(Kind::Baht, 0))));
        assert_eq!(of("๑๒.๕").0, 12.5.into());
        assert_eq!((of("true").0, of("#N/A").0), (true.into(), Fault::Missing.into()));
        for text in ["1,2", "1.2.3", "inf", "nan", "1e999", "12 apples", "--1", "e5", ".", "31/2/2026", "25:00", "0812-345-678", "1/2", "%", "฿"] {
            assert_eq!(of(text), (text.into(), None), "{text}");
        }
    }

    #[test]
    fn dates_are_understood() {
        let day = Value::Number(46_380.0);
        for (text, s) in [
            ("24/12/2026", ENGLISH),
            ("24/12/2569", ENGLISH),
            ("2026-12-24", THAI),
            ("24/12/69", THAI),
            ("24/12/26", ENGLISH),
            ("24 Dec 2026", ENGLISH),
            ("24 ธันวาคม 2569", THAI),
            ("24 ธ.ค. 2569", THAI),
        ] {
            assert_eq!(read(text, s).0, day, "{text}");
        }
        assert_eq!(read("24/12/2026 06:00", ENGLISH), (46_380.25.into(), Some(Format::new(Kind::DateTime, 0))));
        assert_eq!(read("18:00", ENGLISH), (0.75.into(), Some(Format::new(Kind::Time, 0))));
    }

    #[test]
    fn codes_of_other_programs() {
        for kind in [Kind::General, Kind::Number, Kind::Fixed, Kind::Percent, Kind::Baht, Kind::Date, Kind::LongDate, Kind::DateTime, Kind::Time, Kind::Text] {
            let f = Format::new(kind, if kind.has_decimals() { 3 } else { 0 });
            assert_eq!(Format::of_code(&f.code()), f);
        }
        assert_eq!(Format::of_code("[$฿-41E]#,##0.00;[Red]-[$฿-41E]#,##0.00"), Format::new(Kind::Baht, 2));
        assert_eq!(Format::of_code("_(* #,##0.00_);_(* \\(#,##0.00\\)"), Format::new(Kind::Number, 2));
        assert_eq!(Format::of_code("yyyy\\-mm\\-dd").kind, Kind::Date);
        assert_eq!(Format::of_code("mm:ss").kind, Kind::Time);
        assert_eq!(Format::of_code("\"day\" 0").kind, Kind::Fixed);
        assert_eq!((Format::of_code(""), Format::of_code("0.00E+00")), (Format::default(), Format::default()));
    }

    #[test]
    fn text_by_a_code() {
        let of = |n: f64, code: &str| by_code(&n.into(), code, ENGLISH);
        assert_eq!((of(1234.567, "#,##0.00"), of(0.256, "0.0%"), of(7.0, "000")), ("1,234.57".into(), "25.6%".into(), "007".into()));
        assert_eq!((of(-5.0, "0;(0)"), of(0.0, "0;-0;\"none\""), of(1.5, "0.0#")), ("(5)".into(), "none".into(), "1.5".into()));
        assert_eq!(of(46_380.521, "yyyy-mm-dd hh:mm:ss"), "2026-12-24 12:30:14");
        assert_eq!((of(46_380.75, "ddd d mmm yy h:mm AM/PM"), of(46_380.0, "dddd")), ("Thu 24 Dec 26 6:00 PM".into(), "Thursday".into()));
        assert_eq!(by_code(&46_380.0.into(), "d mmm yyyy", THAI), "24 ธ.ค. 2569");
        assert_eq!((of(5.0, "\"a"), of(5.0, "\\"), of(5.0, ""), of(5.0, "[")), ("a".into(), "".into(), "".into(), "".into()));
    }
}
