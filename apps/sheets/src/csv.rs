//! Tables as text: lines of values with a comma or another sign between them.

use crate::book::{Book, CELLS, Cell, Input, Sheet, Style, TooMany};
use crate::calc::Calc;
use crate::format::{Kind, Speaks};
use crate::place::{Area, COLUMNS, ROWS, at};
use crate::value::Value;

/// The text of a file. Old programs in Thailand write one byte for a letter.
pub fn decode(bytes: &[u8]) -> String {
    let wide = |all: &[u8], f: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = all.as_chunks::<2>().0.iter().map(|b| f(*b)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        _ => String::from_utf8(bytes.to_vec()).unwrap_or_else(|_| {
            let letter = |b: u8| match b {
                0xa1..=0xda | 0xdf..=0xfb => char::from_u32(0x0e01 + u32::from(b - 0xa1)).unwrap_or('\u{fffd}'),
                0x80 => '€',
                0x85 => '…',
                0x91 | 0x92 => '\'',
                0x93 | 0x94 => '"',
                0x96 | 0x97 => '–',
                0xa0 => ' ',
                0x81..=0xff => '\u{fffd}',
                b => b.into(),
            };
            bytes.iter().map(|b| letter(*b)).collect()
        }),
    }
}

/// The sign between the values: the one that the first lines have most of.
pub fn separator(text: &str) -> char {
    let mut quoted = false;
    let mut counts = [0usize; 3];
    let mut lines = 0;
    for c in text.chars().take(20_000) {
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '\n' => {
                lines += 1;
                if lines == 20 {
                    break;
                }
            }
            c => {
                if let Some(i) = [',', ';', '\t'].iter().position(|s| *s == c) {
                    counts[i] += 1;
                }
            }
        }
    }
    let most = (0..3).max_by_key(|i| (counts[*i], 3 - *i)).unwrap_or(0);
    [',', ';', '\t'][most]
}

/// Runs `f` for each value with its row and column. A value in quotes may hold anything, also the
/// end of a line. It stops when `f` says no.
pub fn read(text: &str, separator: char, f: &mut dyn FnMut(u32, u32, &str) -> bool) {
    let (mut row, mut col) = (0u32, 0u32);
    let mut rest = text;
    while !rest.is_empty() {
        let mut owned = String::new();
        let mut quoted = false;
        let mut at = 0;
        if rest.starts_with('"') {
            quoted = true;
            at = 1;
            loop {
                let Some(i) = rest[at..].find('"') else {
                    owned.push_str(&rest[at..]);
                    at = rest.len();
                    break;
                };
                owned.push_str(&rest[at..at + i]);
                at += i + 1;
                if !rest[at..].starts_with('"') {
                    break;
                }
                owned.push('"');
                at += 1;
            }
        }
        // What stands behind a closing quote belongs to the value too.
        let end = at + rest[at..].find([separator, '\n', '\r']).unwrap_or(rest.len() - at);
        let value = if quoted {
            owned.push_str(&rest[at..end]);
            owned.as_str()
        } else {
            &rest[..end]
        };
        if !f(row, col, value) {
            return;
        }
        rest = &rest[end..];
        if let Some(more) = rest.strip_prefix(separator) {
            rest = more;
            col = col.saturating_add(1);
            if rest.is_empty() {
                f(row, col, "");
            }
        } else {
            rest = rest.strip_prefix("\r\n").or(rest.strip_prefix(['\n', '\r'])).unwrap_or(rest);
            (row, col) = (row.saturating_add(1), 0);
        }
    }
}

/// A book with one sheet from a text. Also says whether something did not fit.
pub fn open(text: &str, name: &str, s: Speaks) -> (Book, bool) {
    let mut book = Book::new(name);
    let mut lost = false;
    let mut sheet = Sheet::clone(&book.sheets[0]);
    let mut widest: Vec<usize> = Vec::new();
    read(text, separator(text), &mut |row, col, t| {
        if row >= ROWS || sheet.count() >= CELLS {
            lost = true;
            return false;
        }
        if col >= COLUMNS {
            lost = true;
        } else if !t.is_empty() {
            let (input, format) = book.typed(t, &Style::default(), s).unwrap_or_else(|_| (Input::Value(t.into()), None));
            sheet.put(at(row, col), Cell { input, style: Style { format: format.unwrap_or_default(), ..Style::default() } });
            if widest.len() <= col as usize {
                widest.resize(col as usize + 1, 0);
            }
            let letters = t.chars().filter(|c| !notepad::words::is_mark(*c)).take(60).count();
            widest[col as usize] = widest[col as usize].max(letters);
        }
        true
    });
    // Columns as wide as their texts, so that a table can be read at once.
    for (col, n) in widest.iter().enumerate() {
        let width = (*n as f32 * 8.0 + 20.0).min(320.0);
        if width > crate::book::WIDTH {
            sheet.widths.insert(col as u32, width);
        }
    }
    *book.sheet(0) = sheet;
    (book, lost)
}

/// Whether a value needs quotes.
fn quoted(t: &str, separator: char) -> bool {
    t.contains([separator, '"', '\n', '\r']) || t.starts_with(' ') || t.ends_with(' ')
}

/// The cells of an area as text. Numbers are written in full, and dates as they are shown.
pub fn write(sheet: &Sheet, calc: &Calc, area: Area, separator: char, s: Speaks) -> String {
    let mut all: Vec<_> = sheet.cells(area).filter(|(_, c)| !c.input.is_empty()).map(|(p, c)| (p, c.style)).collect();
    all.sort_unstable_by_key(|(p, _)| *p);
    let mut out = String::new();
    let (mut row, mut col) = (area.from.row, area.from.col);
    for (p, style) in all {
        while row < p.row {
            out.push('\n');
            (row, col) = (row + 1, area.from.col);
        }
        while col < p.col {
            out.push(separator);
            col += 1;
        }
        let v = calc.value(sheet, p);
        let t = match v {
            Value::Number(n) if !style.format.kind.is_date() && style.format.kind != Kind::Percent => crate::format::general(n, 17),
            v => style.format.show(&v, 15, s),
        };
        if quoted(&t, separator) {
            out.push('"');
            out.push_str(&t.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(&t);
        }
    }
    out.push('\n');
    out
}

/// Puts values into a book, from this place on. Answers the area that they fill.
pub fn paste(book: &mut Book, i: usize, from: crate::place::Place, text: &str, s: Speaks) -> Result<Area, TooMany> {
    let mut area = Area::one(from);
    let mut full = false;
    // Programs copy tables with tabs. Any other text goes line by line.
    read(text, '\t', &mut |row, col, t| {
        let Some(p) = from.moved(row.into(), col.into()) else { return true };
        if book.count() >= CELLS {
            full = true;
            return false;
        }
        area = area.with(&Area::one(p));
        if book.write(i, p, t, s).is_err() {
            book.sheet(i).set(p, Input::Value(t.into()));
        }
        true
    });
    if full { Err(TooMany) } else { Ok(area) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::Place;

    const S: Speaks = Speaks { thai: false, era: false };

    fn rows(t: &str, separator: char) -> Vec<(u32, u32, String)> {
        let mut all = Vec::new();
        read(t, separator, &mut |r, c, t| {
            all.push((r, c, t.into()));
            true
        });
        all
    }

    fn again(t: &str) -> String {
        let (book, _) = open(t, "a", S);
        let mut calc = Calc::default();
        calc.update(&book, 0.0, S);
        write(&book.sheets[0], &calc, book.sheets[0].used(), ',', S)
    }

    #[test]
    fn values_are_read() {
        let of = |t: &str| rows(t, ',').into_iter().map(|(r, c, t)| format!("{r}{c}{t}")).collect::<Vec<_>>();
        assert_eq!(of("a,b\r\nc,\n\nd"), ["00a", "01b", "10c", "11", "20", "30d"]);
        assert_eq!(of("\"a,\"\"b\"\"\nc\",d"), ["00a,\"b\"\nc", "01d"]);
        assert_eq!(of("\"a\"x,\"open"), ["00ax", "01open"]);
        assert_eq!(of("a,"), ["00a", "01"]);
        assert_eq!((separator("a;b;c\n1,5;2"), separator("a\tb"), separator("abc"), separator("\";;;\",1")), (';', '\t', ',', ','));
    }

    #[test]
    fn a_table_comes_back() {
        let t = "Name,Amount,Date\nMango,12.5,24/12/2026\n\"Rice, white\",1200,\n,,x\n0812345678,\"a \"\"b\"\"\"\n";
        assert_eq!(again(t), t.replace("1200,\n", "1200\n"));
        assert_eq!(again("1,2,=A1+B1\n"), "1,2,3\n");
        assert_eq!(again("=1+,=\n"), "=1+,=\n", "no formulas");
        assert_eq!(again(""), "\n");
    }

    #[test]
    fn old_thai_files_are_read() {
        assert_eq!(decode(&[0xca, 0xc7, 0xd1, 0xca, 0xb4, 0xd5, b',', b'1']), "สวัสดี,1");
        assert_eq!((decode(b"\xef\xbb\xbfa").as_str(), decode(b"\xff\xfea\0").as_str(), decode("ก".as_bytes()).as_str()), ("a", "a", "ก"));
        for b in 0..=255u8 {
            _ = decode(&[b, 0xff, b]);
        }
    }

    #[test]
    fn too_wide_tables_are_cut() {
        let (book, lost) = open(&",".repeat(COLUMNS as usize + 5), "a", S);
        assert_eq!((book.count(), lost), (0, true));
    }

    #[test]
    fn tables_are_pasted() {
        let mut b = Book::new("a");
        let a = paste(&mut b, 0, Place::parse("B2").expect("a place"), "1\t=B2*2\nx, y\n", S).expect("room");
        assert_eq!((a.name().as_str(), b.count()), ("B2:C3", 3));
    }
}
