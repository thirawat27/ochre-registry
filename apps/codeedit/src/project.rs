//! The folder that is open: its files, and searching in all of them.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::SystemTime;

use notepad::buffer::{Buffer, Wanted};
use notepad::format::{self, Encoding, LineEnd};

/// Larger files are for other programs.
pub const MOST: u64 = 8 << 20;
/// Larger files are not searched.
const MOST_SEARCHED: u64 = 1 << 20;
/// More files of one folder are not shown.
const MOST_FILES: usize = 5000;
const DEEPEST: usize = 40;
/// What tools make, and no one writes. It is not searched.
const SKIPPED: [&str; 6] = [".git", "target", "node_modules", "__pycache__", ".venv", ".cache"];

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
}

/// What is in a folder: folders first, and then by name.
pub fn list(folder: &Path) -> std::io::Result<Vec<Entry>> {
    let one = |e: std::fs::DirEntry| {
        let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
        Entry { path: e.path(), name: e.file_name().to_string_lossy().into_owned(), is_dir }
    };
    let mut all: Vec<Entry> = std::fs::read_dir(folder)?.flatten().map(one).filter(|e| e.name != ".git").take(MOST_FILES).collect();
    all.sort_by_cached_key(|e| (Reverse(e.is_dir), e.name.to_lowercase(), e.name.clone()));
    Ok(all)
}

/// Which folders are open in the list, and what is in them.
#[derive(Default)]
pub struct Folders {
    pub open: HashSet<PathBuf>,
    known: HashMap<PathBuf, Vec<Entry>>,
}

impl Folders {
    /// Looks at the disk again when it is next shown.
    pub fn forget(&mut self) {
        self.known.clear();
    }

    /// What to show, each with how deep it is.
    pub fn rows(&mut self, root: &Path) -> Vec<(usize, Entry)> {
        let mut out = Vec::new();
        self.add(root, 0, &mut out);
        out
    }

    fn add(&mut self, folder: &Path, depth: usize, out: &mut Vec<(usize, Entry)>) {
        let all = self.known.entry(folder.into()).or_insert_with(|| list(folder).unwrap_or_default()).clone();
        for e in all {
            let inside = (e.is_dir && depth < DEEPEST && self.open.contains(&e.path)).then(|| e.path.clone());
            out.push((depth, e));
            if let Some(p) = inside {
                self.add(&p, depth + 1, out);
            }
        }
    }
}

/// What tells whether a file was written again.
pub type Stamp = (u64, Option<SystemTime>);

pub fn stamp(path: &Path) -> Option<Stamp> {
    std::fs::metadata(path).ok().map(|m| (m.len(), m.modified().ok()))
}

pub struct Text {
    pub text: String,
    pub encoding: Encoding,
    pub end: LineEnd,
    pub stamp: Option<Stamp>,
}

/// Why a file is not opened. For `tr`, besides what the system says.
pub const TOO_LARGE: &str = "The file is larger than 8 MB";
pub const NO_TEXT: &str = "This file is no text";
pub const A_FOLDER: &str = "This is a folder";

pub fn read(path: &Path) -> Result<Text, String> {
    let m = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if m.is_dir() {
        return Err(A_FOLDER.into());
    }
    if m.len() > MOST {
        return Err(TOO_LARGE.into());
    }
    let stamp = stamp(path);
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (text, encoding, end) = format::read(&bytes);
    let has_mark = !matches!(encoding, Encoding::Utf8 | Encoding::Latin | Encoding::Thai);
    if !has_mark && bytes.iter().take(8000).any(|b| *b == 0) {
        return Err(NO_TEXT.into());
    }
    Ok(Text { text, encoding, end, stamp })
}

/// Why a file was not written.
#[derive(Debug, PartialEq)]
pub enum Unwritten {
    /// The encoding of the file does not have this letter.
    Letter(char),
    Disk(String),
}

pub fn write(path: &Path, text: &str, encoding: Encoding, end: LineEnd) -> Result<Option<Stamp>, Unwritten> {
    let bytes = format::write(text, encoding, end).map_err(Unwritten::Letter)?;
    std::fs::write(path, bytes).map_err(|e| Unwritten::Disk(e.to_string()))?;
    Ok(stamp(path))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub line: usize,
    pub at: Range<usize>,
    /// The line, or the part of a long one around the place.
    pub text: String,
}

#[derive(Debug, Default)]
pub struct Found {
    pub files: Vec<(PathBuf, Vec<Hit>)>,
    pub count: usize,
    /// There are more than were asked for.
    pub cut: bool,
}

/// The part of a line that is shown for a place in it.
fn shown(line: &str, at: &Range<usize>) -> String {
    let near = |mut i: usize| {
        while !line.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    let from = near(at.start.saturating_sub(40));
    let from = if at.start < 60 { 0 } else { from };
    let part = &line[from..near((from + 200).min(line.len()))];
    format!("{}{}", if from > 0 { "…" } else { "" }, part.trim())
}

/// Finds a text in all files of a folder. Links are not followed.
pub fn search(root: &Path, wanted: &Wanted, most: usize, stop: &AtomicBool) -> Found {
    let mut found = Found::default();
    let mut folders = vec![(root.to_owned(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        let all = list(&folder).unwrap_or_default();
        folders.extend(all.iter().rev().filter(|e| e.is_dir && depth < DEEPEST && !SKIPPED.contains(&e.name.as_str())).map(|e| (e.path.clone(), depth + 1)));
        for e in all.iter().filter(|e| !e.is_dir) {
            if stop.load(Relaxed) || found.cut {
                return found;
            }
            if !std::fs::symlink_metadata(&e.path).is_ok_and(|m| m.is_file() && m.len() <= MOST_SEARCHED) {
                continue;
            }
            let Ok(t) = read(&e.path) else { continue };
            let hits = in_text(&t.text, wanted, most - found.count);
            found.count += hits.len();
            found.cut = found.count >= most;
            if !hits.is_empty() {
                found.files.push((e.path.clone(), hits));
            }
        }
    }
    found
}

fn in_text(text: &str, wanted: &Wanted, most: usize) -> Vec<Hit> {
    let mut out = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        let mut from = 0;
        while let Some(at) = wanted.find(line, from).filter(|_| out.len() < most) {
            // An empty one would never end.
            from = at.end.max(at.start + 1);
            out.push(Hit { line: i, text: shown(line, &at), at });
            if from >= line.len() {
                break;
            }
        }
    }
    out
}

/// Replaces a text in a file that is not open. Returns how often.
pub fn replace(path: &Path, wanted: &Wanted, new: &str) -> Result<usize, String> {
    let t = read(path)?;
    let mut b = Buffer::new(&t.text);
    let count = b.replace_all(wanted, new);
    if count > 0 {
        write(path, &b.text("\n"), t.encoding, t.end).map_err(|e| match e {
            Unwritten::Letter(c) => format!("“{c}”"),
            Unwritten::Disk(e) => e,
        })?;
    }
    Ok(count)
}

/// Whether a file can have this name.
pub fn is_name(s: &str) -> bool {
    !s.trim().is_empty() && s != "." && s != ".." && s.len() <= 200 && !s.contains(['/', '\\', '\0']) && !s.chars().any(char::is_control)
}

/// A path as it is shown: from the folder that is open, if it is in it.
pub fn short(path: &Path, root: Option<&Path>) -> String {
    let p = root.and_then(|r| path.strip_prefix(r).ok()).unwrap_or(path);
    p.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// An empty folder for a test, which is deleted with it.
    pub struct Place(pub PathBuf);

    impl Place {
        pub fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!("codeedit-{}-{name}", std::process::id()));
            _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }

        pub fn file(&self, name: &str, data: impl AsRef<[u8]>) -> PathBuf {
            let p = self.0.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, data).unwrap();
            p
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn names(rows: &[(usize, Entry)]) -> Vec<String> {
        rows.iter().map(|(d, e)| format!("{d}{}", e.name)).collect()
    }

    #[test]
    fn folders_come_first_and_open_when_asked() {
        let p = Place::new("list");
        for f in ["b.txt", "A.txt", "z/one.rs", "c/d/two.rs", ".git/x"] {
            p.file(f, "");
        }
        let mut f = Folders::default();
        assert_eq!(names(&f.rows(&p.0)), ["0c", "0z", "0A.txt", "0b.txt"]);
        f.open.extend([p.0.join("c"), p.0.join("c/d")]);
        assert_eq!(names(&f.rows(&p.0)), ["0c", "1d", "2two.rs", "0z", "0A.txt", "0b.txt"]);
        p.file("c/new", "");
        assert_eq!(f.rows(&p.0).len(), 6, "the disk is not asked each time");
        f.forget();
        assert_eq!(f.rows(&p.0).len(), 7);
        assert!(f.rows(&p.0.join("none")).is_empty());
    }

    #[test]
    fn a_text_is_found_in_all_files() {
        let p = Place::new("search");
        p.file("a.rs", "let Tea = 1;\nlet x = tea + tea;\n");
        p.file("in/b.txt", "ชา tea ชา");
        p.file("target/c.rs", "tea");
        p.file("d.bin", b"tea\0tea");
        let go = |w: &Wanted, most| search(&p.0, w, most, &AtomicBool::new(false));
        let f = go(&Wanted::new("tea", false, false), 100);
        assert_eq!((f.count, f.files.len(), f.cut), (4, 2, false));
        let (path, hits) = &f.files[0];
        assert_eq!(short(path, Some(&p.0)), "a.rs");
        assert_eq!(hits[1], Hit { line: 1, at: 8..11, text: "let x = tea + tea;".into() });
        assert_eq!(go(&Wanted::new("tea", true, false), 100).count, 3);
        let f = go(&Wanted::new("tea", false, false), 2);
        assert_eq!((f.count, f.cut), (2, true));
        assert_eq!(search(&p.0, &Wanted::new("tea", false, false), 9, &AtomicBool::new(true)).count, 0);
    }

    #[test]
    fn long_lines_are_cut_around_the_place() {
        let line = "ก".repeat(300) + "here" + &"ข".repeat(300);
        let hits = in_text(&line, &Wanted::new("here", true, false), 9);
        assert!(hits[0].text.starts_with('…') && hits[0].text.contains("here") && hits[0].text.len() < 210);
    }

    #[test]
    fn replacing_keeps_how_the_file_is_written() {
        let p = Place::new("replace");
        let f = p.file("a.txt", "\u{feff}one\r\ntwo one\r\n");
        assert_eq!(replace(&f, &Wanted::new("one", true, false), "1"), Ok(2));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "\u{feff}1\r\ntwo 1\r\n");
        assert_eq!(replace(&f, &Wanted::new("none", true, false), "1"), Ok(0));
        assert!(replace(&p.0, &Wanted::new("a", true, false), "1").is_err());
        let latin = p.file("b.txt", b"caf\xe9 one");
        assert!(replace(&latin, &Wanted::new("one", true, false), "ก").is_err());
        assert_eq!(std::fs::read(&latin).unwrap(), b"caf\xe9 one", "nothing is written when a letter does not exist");
    }

    #[test]
    fn what_is_no_text_is_not_opened() {
        let p = Place::new("read");
        assert_eq!(read(&p.file("a", b"\x7fELF\0\0")).err().as_deref(), Some(NO_TEXT));
        assert_eq!(read(&p.0).err().as_deref(), Some(A_FOLDER));
        assert_eq!(read(&p.file("b", vec![b'a'; MOST as usize + 1])).err().as_deref(), Some(TOO_LARGE));
        assert_eq!(read(&p.file("c", b"\xff\xfea\0")).ok().map(|t| t.text).as_deref(), Some("a"));
        assert_eq!(read(&p.file("d", "")).ok().map(|t| t.text).as_deref(), Some(""));
        assert!(read(&p.0.join("none")).is_err());
    }

    #[test]
    fn names_of_files_are_checked() {
        assert!(["a.rs", "ก ข", ".x"].into_iter().all(is_name));
        assert!(!["", " ", ".", "..", "a/b", "a\\b", "a\nb"].into_iter().any(is_name));
    }
}
