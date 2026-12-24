//! Files with tables: .xlsx, and the texts .csv and .tsv.

use std::time::SystemTime;

use alovira::files;
use alovira::prelude::*;

use crate::book::Book;
use crate::calc::Calc;
use crate::csv;
use crate::doc::Doc;
use crate::format::Speaks;
use crate::formula::Names;
use crate::place::Area;
use crate::xlsx::{self, Lost};

/// Largest file that is read.
pub const MOST: u64 = 64 << 20;

/// When a file was written and how large it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp(Option<SystemTime>, u64);

impl Stamp {
    pub fn of(path: &str) -> Option<Self> {
        std::fs::metadata(path).ok().map(|m| Self(m.modified().ok(), m.len()))
    }
}

fn ending(path: &str) -> String {
    path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

pub fn is_text(path: &str) -> bool {
    ending(path) != "xlsx"
}

/// A book from a file, and what of it is not kept when it is saved.
pub fn read(path: &str) -> Result<(Doc, Lost), String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MOST {
        return Err(format!("{} {}", tr("The file is larger than"), files::size(MOST)));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    parse(path, &bytes)
}

pub fn parse(path: &str, bytes: &[u8]) -> Result<(Doc, Lost), String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let name = name.rsplit_once('.').map_or(name, |n| n.0);
    // What it is counts, not how it is called.
    let (book, lost) = if bytes.starts_with(b"PK") {
        xlsx::open(bytes, &format!("{} 1", tr("Sheet")), Speaks::now()).map_err(|_| tr("The file is damaged or of another kind.").to_owned())?
    } else if bytes.contains(&0) && !bytes.starts_with(&[0xff, 0xfe]) && !bytes.starts_with(&[0xfe, 0xff]) || ending(path) == "xlsx" {
        return Err(tr("The file is damaged or of another kind.").into());
    } else {
        let (book, cut) = csv::open(&csv::decode(bytes), name, Speaks::now());
        (book, if cut { Lost::from(["Cells beyond the first million"]) } else { Lost::new() })
    };
    Ok((Doc::new(book), lost))
}

/// The bytes for a file. A text only has the values of one sheet.
pub fn bytes(book: &Book, calc: &Calc, sheet: usize, path: &str) -> Result<Vec<u8>, String> {
    match ending(path).as_str() {
        "xlsx" => xlsx::write(book, calc).map_err(|e| format!("{e:?}")),
        end => {
            let s = &book.sheets[sheet];
            let sep = if end == "tsv" { '\t' } else { ',' };
            // Other programs only know letters of all languages when the file says so.
            Ok([b"\xef\xbb\xbf".as_slice(), csv::write(s, calc, Area { from: crate::place::at(0, 0), to: s.used().to }, sep, Speaks::now()).as_bytes()]
                .concat())
        }
    }
}

/// Whether a text file would lose something of a book.
pub fn loses(book: &Book) -> bool {
    let is_plain =
        |s: &crate::book::Sheet| s.charts.is_empty() && s.cells(Area::all()).all(|(_, c)| c.input.expr().is_none() && !c.style.bold && c.style.fill.is_none());
    book.sheets.len() > 1 || !book.sheets.iter().all(|s| is_plain(s))
}

/// The value of a cell for the command line: `B3`, or `Sheet!B3`.
pub fn value(doc: &Doc, cell: &str) -> Option<String> {
    let (sheet, place) = match cell.rsplit_once('!') {
        Some((name, place)) => (doc.book.by_id(doc.book.id_of(name.trim_matches('\''))?)?, place),
        None => (&doc.book.sheets[0], cell),
    };
    let p = crate::place::Place::parse(place)?;
    Some(sheet.style(p).format.show(&doc.calc.value(sheet, p), 11, Speaks::now()))
}
