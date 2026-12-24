//! The container of Office Open XML files: parts in a zip archive that refer to each other.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod xml;

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

use archive::{Limits, NewEntry, Opened};

/// Most bytes that all parts of a file may have together.
pub const MOST: u64 = 256 << 20;
/// Most parts in a file.
const PARTS: usize = 20_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Archive(archive::Error),
    /// The XML is not well-formed, or nested too deeply.
    Xml,
    /// A part that has to be there is missing.
    Missing(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Archive(e) => e.fmt(f),
            Self::Xml => f.write_str("the file is damaged"),
            Self::Missing(part) => write!(f, "the file has no {part}"),
        }
    }
}

impl From<archive::Error> for Error {
    fn from(e: archive::Error) -> Self {
        Self::Archive(e)
    }
}

/// How a part refers to another one.
#[derive(Clone, Debug, PartialEq)]
pub struct Relation {
    pub id: String,
    /// The last word of its type, such as `worksheet`.
    pub kind: String,
    /// Name of the part, or the address if it is outside of the file.
    pub target: String,
    pub external: bool,
}

/// A file that was opened.
pub struct Package<'a> {
    parts: Opened<'a>,
}

impl<'a> Package<'a> {
    pub fn open(file: &'a [u8]) -> Result<Self, Error> {
        if !file.starts_with(b"PK") {
            return Err(archive::Error::UnknownFormat.into());
        }
        Ok(Self { parts: archive::open(file, "", Limits { max_total: MOST, max_entries: PARTS })? })
    }

    /// The names of all parts.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.parts.entries().iter().map(|e| e.name.as_str())
    }

    /// A part by its name. Big and small letters are the same.
    pub fn part(&self, name: &str) -> Result<Option<Vec<u8>>, Error> {
        match self.names().position(|n| n.eq_ignore_ascii_case(name)) {
            Some(i) => Ok(Some(self.parts.read(i)?)),
            None => Ok(None),
        }
    }

    /// A part that is XML.
    pub fn text(&self, name: &str) -> Result<Option<String>, Error> {
        Ok(self.part(name)?.map(|b| xml::decode(&b)))
    }

    /// What a part refers to. The name of the file itself is empty.
    pub fn relations(&self, part: &str) -> Result<Vec<Relation>, Error> {
        let (folder, name) = part.rsplit_once('/').unwrap_or(("", part));
        let sep = if folder.is_empty() { "" } else { "/" };
        let Some(text) = self.text(&alloc::format!("{folder}{sep}_rels/{name}.rels"))? else { return Ok(Vec::new()) };
        let mut all = Vec::new();
        let mut r = xml::Reader::new(&text);
        while let Some(e) = r.next()? {
            let xml::Event::Open(e) = e else { continue };
            if e.name != "Relationship" {
                continue;
            }
            let get = |n| e.attr(n).unwrap_or_default().to_string();
            let external = get("TargetMode") == "External";
            let target = if external { get("Target") } else { resolve(folder, &get("Target")) };
            all.push(Relation { id: get("Id"), kind: get("Type").rsplit('/').next().unwrap_or("").into(), target, external });
        }
        Ok(all)
    }

    /// The main part, such as `xl/workbook.xml`.
    pub fn main(&self) -> Result<String, Error> {
        let all = self.relations("")?;
        all.into_iter().find(|r| r.kind == "officeDocument" && !r.external).map(|r| r.target).ok_or(Error::Missing("document"))
    }
}

/// The name of a part, as seen from a folder. It never leaves the file.
fn resolve(folder: &str, target: &str) -> String {
    let mut parts: Vec<&str> = if target.starts_with('/') { Vec::new() } else { folder.split('/').filter(|p| !p.is_empty()).collect() };
    for p in target.split('/') {
        match p {
            "" | "." => {}
            ".." => _ = parts.pop(),
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// Makes a file of its parts.
pub fn write(parts: &[(String, Vec<u8>)]) -> Result<Vec<u8>, Error> {
    let items: Vec<NewEntry> = parts.iter().map(|(name, data)| NewEntry { name, data, is_dir: false, mtime: 0, mode: 0o644 }).collect();
    Ok(archive::write_zip(&items)?)
}

/// The first line of every part.
pub const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
/// Namespace of references in a part.
pub const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The part that says what `part` refers to: its name and its text. Each is an id, the last word
/// of the type, and the target.
pub fn relations_part(part: &str, all: &[(String, &str, String)]) -> (String, Vec<u8>) {
    let (folder, name) = part.rsplit_once('/').unwrap_or(("", part));
    let sep = if folder.is_empty() { "" } else { "/" };
    let mut out = String::from(HEAD);
    out.push_str("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
    for (id, kind, target) in all {
        out.push_str(&alloc::format!("<Relationship Id=\"{id}\" Type=\"{REL}/{kind}\" Target=\"{}\"/>", xml::escape(target)));
    }
    out.push_str("</Relationships>");
    (alloc::format!("{folder}{sep}_rels/{name}.rels"), out.into_bytes())
}

/// The part that says what kind each part is: endings with their type, then parts with theirs.
pub fn types_part(endings: &[(&str, &str)], parts: &[(String, &str)]) -> (String, Vec<u8>) {
    let mut out = String::from(HEAD);
    out.push_str("<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">");
    for (ending, kind) in endings {
        out.push_str(&alloc::format!("<Default Extension=\"{ending}\" ContentType=\"{kind}\"/>"));
    }
    for (part, kind) in parts {
        out.push_str(&alloc::format!("<Override PartName=\"/{part}\" ContentType=\"{kind}\"/>"));
    }
    out.push_str("</Types>");
    ("[Content_Types].xml".into(), out.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> Vec<u8> {
        write(&[
            types_part(&[("xml", "application/xml")], &[("a/b.xml".into(), "x/y")]),
            relations_part("", &[("r1".into(), "officeDocument", "a/b.xml".into())]),
            relations_part("a/b.xml", &[("r1".into(), "image", "../media/p.png".into()), ("r2".into(), "image", "/q&.png".into())]),
            ("a/b.xml".into(), b"<b/>".to_vec()),
        ])
        .expect("a file")
    }

    #[test]
    fn parts_refer_to_each_other() {
        let file = file();
        let p = Package::open(&file).expect("it opens");
        let main = p.main().expect("a main part");
        assert_eq!(main, "a/b.xml");
        assert_eq!(p.text("A/B.xml").expect("it is whole").as_deref(), Some("<b/>"));
        let all = p.relations(&main).expect("relations");
        assert_eq!([all[0].target.as_str(), all[1].target.as_str()], ["media/p.png", "q&.png"]);
        assert_eq!(all[0].kind, "image");
        assert_eq!(p.part("nothing"), Ok(None));
    }

    #[test]
    fn a_damaged_file_is_an_error() {
        let file = file();
        assert!(Package::open(b"").is_err() && Package::open(b"PK").is_err() && Package::open(b"no zip at all").is_err());
        for cut in (0..file.len()).step_by(7) {
            let end = Package::open(&file[..cut]).and_then(|p| p.main());
            assert!(end.is_err(), "cut at {cut}");
        }
        for at in 0..file.len() {
            let mut bad = file.clone();
            bad[at] ^= 0x55;
            if let Ok(p) = Package::open(&bad) {
                _ = p.main().and_then(|m| p.relations(&m));
            }
        }
    }

    #[test]
    fn names_stay_in_the_file() {
        assert_eq!(resolve("word", "../../../etc/x"), "etc/x");
        assert_eq!((resolve("xl/a", "./b.xml"), resolve("xl", "/c.xml")), ("xl/a/b.xml".into(), "c.xml".into()));
    }
}
