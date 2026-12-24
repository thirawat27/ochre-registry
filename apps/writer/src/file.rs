//! Files with texts: .docx, .rtf and .txt.

use std::time::SystemTime;

use alovira::files;
use alovira::prelude::*;
use notepad::format::{self, Encoding, LineEnd};

use crate::doc::{Doc, Kind, List, Look, Pos, Set, Side};
use crate::docx::{self, Lost};
use crate::rtf;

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

pub fn ending(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// Whether only letters fit into the file.
pub fn is_text(path: &str) -> bool {
    !matches!(ending(path).as_str(), "docx" | "rtf")
}

/// A document from a file, and what of it is not kept when it is saved.
pub fn read(path: &str) -> Result<(Doc, Lost), String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MOST {
        return Err(format!("{} {}", tr("The file is larger than"), files::size(MOST)));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    parse(path, &bytes)
}

pub fn parse(path: &str, bytes: &[u8]) -> Result<(Doc, Lost), String> {
    let wrong = || tr("The file is damaged or of another kind.").to_owned();
    // What it is counts, not how it is called.
    if bytes.starts_with(b"PK") {
        return docx::open(bytes).map_err(|_| wrong());
    }
    if let Some(found) = rtf::open(bytes) {
        return Ok(found);
    }
    // An old .doc is no text, whatever its name says.
    let is_wide = bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]);
    if !bytes.is_empty() && (!is_text(path) || bytes.contains(&0) && !is_wide) {
        return Err(wrong());
    }
    Ok((Doc::of_text(&format::read(bytes).0), Lost::new()))
}

pub fn bytes(doc: &Doc, path: &str) -> Result<Vec<u8>, String> {
    match ending(path).as_str() {
        "docx" => docx::write(doc).map_err(|e| format!("{e:?}")),
        "rtf" => Ok(rtf::write(doc)),
        _ => format::write(&(text(doc) + "\n"), Encoding::Utf8, LineEnd::Unix).map_err(|c| c.to_string()),
    }
}

/// The document as a text, with the signs of its lists.
pub fn text(doc: &Doc) -> String {
    let mut out = String::new();
    let numbers = doc.numbers();
    for (i, p) in doc.paras.iter().enumerate() {
        if i > 0 {
            let before = doc.para(i - 1).cell;
            let beside = p.cell.zip(before).is_some_and(|(a, b)| a.table == b.table && a.row == b.row && a.col != b.col);
            out.push(if beside { '\t' } else { '\n' });
        }
        if p.set.list != List::None {
            out.push_str(&"  ".repeat(p.set.level.into()));
            out.push_str(&crate::pages::sign(p.set.list, p.set.level, numbers[i]));
            out.push(' ');
        }
        out.push_str(p.words());
    }
    out
}

/// Whether a text file would lose something of a document.
pub fn loses(doc: &Doc) -> bool {
    let plain = Set { kind: Kind::Body, side: Side::Left, ..Set::default() };
    !doc.tables.is_empty() || doc.paras.iter().any(|p| p.set != plain || p.picture.is_some() || p.looks.iter().any(|l| l.0 > 0 && l.1 != Look::PLAIN))
}

/// How many words and letters all of it has.
pub fn count(doc: &Doc) -> (usize, usize) {
    doc.count(Pos::default(), doc.end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_what_is_in_it() {
        let d = docx::tests::sample();
        for (name, others) in [("a.docx", "a.txt"), ("a.rtf", "a.docx")] {
            let file = bytes(&d, name).expect("a file");
            assert_eq!(parse(others, &file).expect("it opens").0.paras.len(), d.paras.len());
        }
        assert!(parse("a.docx", b"plain").is_err() && parse("a.doc", &[0xd0, 0xcf, 0, 0]).is_err() && parse("a.txt", b"PK\x03\x04").is_err());
        assert!(loses(&d) && !loses(&Doc::of_text("a\nb")));
        assert_eq!(parse("a.docx", b"").expect("a new one").0.paras.len(), 1);
    }

    #[test]
    fn a_text_has_the_signs_of_lists() {
        let mut d = Doc::of_text("a\nb\nc\n");
        d.arrange(1, 2, &|s| s.list = List::Numbers);
        d.arrange(2, 2, &|s| s.level = 1);
        assert_eq!(text(&d), "a\n1. b\n  a. c");
        assert_eq!(bytes(&Doc::of_text("x\ny"), "a.txt").expect("a file"), b"x\ny\n");
    }
}
