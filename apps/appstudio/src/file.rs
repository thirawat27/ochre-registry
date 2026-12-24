//! Projects as files: plain text, one thing in a line, and what belongs to it two spaces further in.
//!
//! ```text
//! appstudio 1
//! name counter
//! value count number "0"
//! page main
//!   button plus 20 80 120 36
//!     text "Add"
//!     on 1
//!       change "count" "1"
//! ```
//!
//! Files come from anywhere. What cannot be understood is left out and told, sizes are bounded,
//! and nothing in one is run by opening it.

use std::fs;
use std::io::Write;

use crate::formula::{quote, quoted};
use crate::icon;
use crate::model::*;
use crate::steps::What;

pub const ENDING: &str = "appstudio";
pub const FOLDER: &str = "/home/Documents/Apps";
const MAX_FILE: usize = 4 << 20;
const MAX_TEXT: usize = 1 << 20;

/// A line of a file and what is below it.
#[derive(Debug, Default)]
struct Node {
    line: usize,
    words: Vec<String>,
    inside: Vec<Node>,
}

/// The words of a line; those in `"` may have spaces.
fn words(line: &str) -> Option<Vec<String>> {
    let mut all = Vec::new();
    let mut rest = line.trim();
    while !rest.is_empty() {
        let (word, n) = if rest.starts_with('"') {
            quoted(rest)?
        } else {
            let n = rest.find(' ').unwrap_or(rest.len());
            (rest[..n].to_owned(), n)
        };
        all.push(word);
        rest = rest[n..].trim_start();
    }
    Some(all)
}

/// How deep lines may lie: pages, parts, events and the blocks of steps in them.
const DEEPEST: usize = 6 + 2 * MAX_DEPTH;

fn tree(text: &str, notes: &mut Vec<String>) -> Vec<Node> {
    let mut open: Vec<Node> = vec![Node::default()];
    let close = |open: &mut Vec<Node>, depth: usize| {
        while open.len() > depth + 1 {
            let n = open.pop().unwrap_or_default();
            if let Some(up) = open.last_mut() {
                up.inside.push(n);
            }
        }
    };
    for (i, line) in text.lines().enumerate().skip(1) {
        if line.trim().is_empty() {
            continue;
        }
        let depth = (line.len() - line.trim_start_matches(' ').len()) / 2;
        let Some(words) = words(line).filter(|w| !w.is_empty() && depth <= DEEPEST) else {
            notes.push(format!("{}: {}", i + 1, line.trim().chars().take(60).collect::<String>()));
            continue;
        };
        close(&mut open, depth);
        open.push(Node { line: i + 1, words, inside: Vec::new() });
    }
    close(&mut open, 0);
    open.pop().unwrap_or_default().inside
}

fn color(text: &str) -> Option<u32> {
    (text.len() == 6).then(|| u32::from_str_radix(text, 16).ok())?
}

struct Reader {
    notes: Vec<String>,
    steps: usize,
}

impl Reader {
    fn skip(&mut self, n: &Node) {
        if self.notes.len() < 100 {
            self.notes.push(format!("{}: {}", n.line, n.words.join(" ").chars().take(60).collect::<String>()));
        }
    }

    fn steps(&mut self, all: &[Node], depth: usize) -> Vec<Step> {
        let mut steps = Vec::new();
        for n in all {
            let Some(what) = What::find(&n.words[0]).filter(|_| self.steps < MAX_STEPS && depth < MAX_DEPTH) else {
                self.skip(n);
                continue;
            };
            self.steps += 1;
            let mut s = Step::new(what, &[]);
            for (f, w) in s.fields.iter_mut().zip(&n.words[1..]) {
                f.clone_from(w);
            }
            for b in &n.inside {
                match b.words[0].as_str() {
                    "do" if !what.inside().is_empty() => s.inside = self.steps(&b.inside, depth + 1),
                    "else" if !what.other().is_empty() => s.other = self.steps(&b.inside, depth + 1),
                    _ => self.skip(b),
                }
            }
            steps.push(s);
        }
        steps
    }

    fn part(&mut self, n: &Node, kind: Kind, name: String) -> Part {
        let mut p =
            Part { events: Vec::new(), text: Both::default(), items: Both::default(), file: String::new(), on: false, start: 0.0, ..Part::new(kind, name) };
        let at: Vec<i32> = n.words.iter().skip(2).filter_map(|w| w.parse().ok()).collect();
        if let [x, y, w, h] = at[..] {
            (p.x, p.y) = (x.clamp(-4000, 4000), y.clamp(-4000, 4000));
            (p.w, p.h) = (w.clamp(4, 4000), h.clamp(4, 4000));
        }
        let mut events: Vec<(usize, Vec<Step>)> = Vec::new();
        for n in &n.inside {
            let one = n.words.get(1).cloned().unwrap_or_default();
            let both = Both { en: one.clone(), th: n.words.get(2).cloned().unwrap_or_default() };
            let real = one.parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() < 1e15);
            let place = |all: &[&str]| all.iter().position(|a| *a == one);
            match (n.words[0].as_str(), real) {
                ("text", _) => p.text = both,
                ("items", _) => p.items = both,
                ("low", Some(v)) => p.low = v,
                ("high", Some(v)) => p.high = v,
                ("step", Some(v)) if v > 0.0 => p.step = v,
                ("start", Some(v)) => p.start = v,
                ("every", Some(v)) => p.every = v.clamp(0.01, 86_400.0),
                ("switched-on", _) => p.on = true,
                ("look", _) if place(&LOOKS).is_some() => p.look = place(&LOOKS).unwrap_or(0),
                ("ink", _) if color(&one).is_some() => p.ink = color(&one),
                ("file", _) => p.file = one,
                ("hidden", _) => p.visible = false,
                ("disabled", _) => p.enabled = false,
                ("on", Some(v)) if (1.0..=200.0).contains(&v) => events.push((v as usize - 1, self.steps(&n.inside, 0))),
                _ => self.skip(n),
            }
        }
        p.fit_events();
        for (i, steps) in events {
            match p.events.get_mut(i) {
                Some(e) => *e = steps,
                None => self.skip(n),
            }
        }
        p
    }

    fn page(&mut self, n: &Node, p: &mut Project) {
        let name = n.words.get(1).cloned().unwrap_or_default();
        let name = self.named(p, n, name, "page");
        p.pages.push(Page { name, ..Page::default() });
        let at = p.pages.len() - 1;
        for c in &n.inside {
            if c.words[0] == "title" {
                let word = |i: usize| c.words.get(i).cloned().unwrap_or_default();
                p.pages[at].title = Both { en: word(1), th: word(2) };
            } else if c.words[0] == "opens" {
                p.pages[at].opens = self.steps(&c.inside, 0);
            } else if let Some(kind) = Kind::find(&c.words[0]).filter(|_| p.pages[at].parts.len() < MAX_PARTS) {
                let name = self.named(p, c, c.words.get(1).cloned().unwrap_or_default(), kind.word());
                let part = self.part(c, kind, name);
                p.pages[at].parts.push(part);
            } else {
                self.skip(c);
            }
        }
    }

    /// The name in the file, or a free one if that cannot be.
    fn named(&mut self, p: &Project, n: &Node, name: String, start: &str) -> String {
        if p.wrong_name(&name, "").is_none() {
            return name;
        }
        self.skip(n);
        p.free_name(start)
    }
}

/// Reads a project. The second is what could not be understood, by its line.
pub fn read(text: &str) -> Result<(Project, Vec<String>), &'static str> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.len() > MAX_FILE {
        return Err("The file is too large for a project.");
    }
    match text.lines().next().and_then(|l| l.trim().strip_prefix("appstudio ")).map(str::parse::<u32>) {
        Some(Ok(1)) => {}
        Some(Ok(_)) => return Err("A newer App Studio made this project."),
        _ => return Err("This is not a project of App Studio."),
    }
    let mut r = Reader { notes: Vec::new(), steps: 0 };
    let mut p = Project { pages: Vec::new(), ..Project::default() };
    let all = tree(text, &mut r.notes);
    for n in &all {
        let one = n.words.get(1).cloned().unwrap_or_default();
        let two = n.words.get(2).cloned().unwrap_or_default();
        let short = |t: &String| t.chars().filter(|c| !c.is_control()).take(200).collect::<String>();
        match n.words[0].as_str() {
            "name" if pkg::check_name(&one).is_ok() => p.name = one,
            "title" => p.title = Both { en: short(&one), th: short(&two) },
            "summary" => p.summary = Both { en: short(&one), th: short(&two) },
            "version" if pkg::Version::parse(&one).is_ok() => p.version = one,
            "category" if pkg::CATEGORIES.contains(&one.as_str()) => p.category = one,
            "size" => match (one.parse::<i32>(), two.parse::<i32>()) {
                (Ok(w), Ok(h)) => (p.width, p.height) = (w.clamp(SMALLEST.0, LARGEST.0), h.clamp(SMALLEST.1, LARGEST.1)),
                _ => r.skip(n),
            },
            "tabs" => p.tabs = true,
            "icon" => match (icon::find(&one), color(&two), n.words.get(3).and_then(|c| color(c))) {
                (Some(sign), Some(ground), Some(ink)) => (p.icon.sign, p.icon.ground, p.icon.ink) = (sign, ground, ink),
                _ => r.skip(n),
            },
            "squares" => {
                let all: Vec<Option<u32>> = n.words[1..].iter().map(|w| color(w)).collect();
                if all.len() == SQUARES * SQUARES { p.icon.squares = Some(all) } else { r.skip(n) }
            }
            "value" if p.values.len() < MAX_VALUES => match ValueKind::find(&two) {
                Some(kind) => {
                    let name = r.named(&p, n, one, "value");
                    p.values.push(Value { name, kind, start: n.words.get(3).cloned().unwrap_or_default() });
                }
                None => r.skip(n),
            },
            "file" if p.files.len() < MAX_FILES && crate::make::is_plain(&one) => p.files.push(one),
            "starts" => p.starts = r.steps(&n.inside, 0),
            "page" if p.pages.len() < MAX_PAGES => r.page(n, &mut p),
            "own" if one.len() <= MAX_TEXT => p.own = one,
            "program" if one.len() <= MAX_TEXT => p.program = Some(one),
            _ => r.skip(n),
        }
    }
    if p.pages.is_empty() {
        p.pages.push(Page { name: p.free_name("page"), ..Page::default() });
    }
    Ok((p, r.notes))
}

struct Writer(String);

impl Writer {
    fn line(&mut self, depth: usize, words: &[&str]) {
        self.0.extend(std::iter::repeat_n("  ", depth));
        self.0.push_str(&words.join(" "));
        self.0.push('\n');
    }

    fn both(&mut self, depth: usize, word: &str, b: &Both) {
        if !b.en.is_empty() || !b.th.is_empty() {
            self.line(depth, &[word, &quote(&b.en), &quote(&b.th)]);
        }
    }

    fn steps(&mut self, depth: usize, steps: &[Step]) {
        for s in steps {
            let mut words = vec![s.what.word().to_owned()];
            words.extend(s.fields.iter().map(|f| quote(f)));
            self.line(depth, &words.iter().map(String::as_str).collect::<Vec<_>>());
            for (word, steps) in [("do", &s.inside), ("else", &s.other)] {
                if !steps.is_empty() {
                    self.line(depth + 1, &[word]);
                    self.steps(depth + 2, steps);
                }
            }
        }
    }

    fn part(&mut self, p: &Part) {
        self.line(1, &[p.kind.word(), &p.name, &p.x.to_string(), &p.y.to_string(), &p.w.to_string(), &p.h.to_string()]);
        self.both(2, "text", &p.text);
        self.both(2, "items", &p.items);
        for (word, value, usual) in [("low", p.low, 0.0), ("high", p.high, 100.0), ("step", p.step, 1.0), ("start", p.start, 0.0), ("every", p.every, 1.0)] {
            if value != usual {
                self.line(2, &[word, &value.to_string()]);
            }
        }
        if p.look > 0 {
            self.line(2, &["look", LOOKS[p.look.min(LOOKS.len() - 1)]]);
        }
        for (word, on) in [("switched-on", p.on), ("hidden", !p.visible), ("disabled", !p.enabled)] {
            if on {
                self.line(2, &[word]);
            }
        }
        if let Some(c) = p.ink {
            self.line(2, &["ink", &format!("{c:06x}")]);
        }
        if !p.file.is_empty() {
            self.line(2, &["file", &quote(&p.file)]);
        }
        let n = p.events().len();
        for (i, steps) in p.events.iter().take(n).enumerate().filter(|e| !e.1.is_empty()) {
            self.line(2, &["on", &(i + 1).to_string()]);
            self.steps(3, steps);
        }
    }
}

pub fn write(p: &Project) -> String {
    let mut w = Writer("appstudio 1\n".into());
    w.line(0, &["name", &p.name]);
    w.both(0, "title", &p.title);
    w.both(0, "summary", &p.summary);
    w.line(0, &["version", &p.version]);
    w.line(0, &["category", &p.category]);
    w.line(0, &["size", &p.width.to_string(), &p.height.to_string()]);
    if p.tabs {
        w.line(0, &["tabs"]);
    }
    w.line(0, &["icon", icon::SIGNS[p.icon.sign].0, &format!("{:06x}", p.icon.ground), &format!("{:06x}", p.icon.ink)]);
    if let Some(s) = &p.icon.squares {
        let all: Vec<String> = s.iter().map(|c| c.map_or("-".into(), |c| format!("{c:06x}"))).collect();
        w.line(0, &["squares", &all.join(" ")]);
    }
    for v in &p.values {
        w.line(0, &["value", &v.name, v.kind.word(), &quote(&v.start)]);
    }
    for f in &p.files {
        w.line(0, &["file", &quote(f)]);
    }
    if !p.starts.is_empty() {
        w.line(0, &["starts"]);
        w.steps(1, &p.starts);
    }
    for page in &p.pages {
        w.line(0, &["page", &page.name]);
        w.both(1, "title", &page.title);
        if !page.opens.is_empty() {
            w.line(1, &["opens"]);
            w.steps(2, &page.opens);
        }
        page.parts.iter().for_each(|p| w.part(p));
    }
    if !p.own.is_empty() {
        w.line(0, &["own", &quote(&p.own)]);
    }
    if let Some(t) = &p.program {
        w.line(0, &["program", &quote(t)]);
    }
    w.0
}

pub fn load(path: &str) -> Result<(Project, Vec<String>), String> {
    let size = fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_FILE as u64 {
        return Err(alovira::tr("The file is too large for a project.").into());
    }
    let text = fs::read(path).map_err(|e| e.to_string())?;
    read(&String::from_utf8_lossy(&text)).map_err(|e| alovira::tr(e).to_owned())
}

/// Writes a file beside its place first, so that the old one stays whole when the disk is full.
pub fn save(path: &str, data: &[u8]) -> Result<(), String> {
    if let Some((folder, _)) = path.rsplit_once('/').filter(|f| !f.0.is_empty()) {
        fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    let new = format!("{path}.new");
    let done = fs::File::create(&new).and_then(|mut f| f.write_all(data).and_then(|()| f.sync_all())).and_then(|()| fs::rename(&new, path));
    done.map_err(|e| {
        _ = fs::remove_file(&new);
        e.to_string()
    })
}

/// A file in the folder of projects that is not there yet.
pub fn free_path(name: &str) -> String {
    let first = format!("{FOLDER}/{name}.{ENDING}");
    let next = (2..1000).map(|n| format!("{FOLDER}/{name}-{n}.{ENDING}"));
    std::iter::once(first.clone()).chain(next).find(|p| !fs::exists(p).unwrap_or(true)).unwrap_or(first)
}

/// The projects in the folder, the last one that changed first.
pub fn all() -> Vec<String> {
    let mut all: Vec<(std::time::SystemTime, String)> = fs::read_dir(FOLDER)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == ENDING))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, format!("{FOLDER}/{}", e.file_name().to_string_lossy()))))
        .collect();
    all.sort_by(|a, b| b.cmp(a));
    all.into_iter().map(|a| a.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> Project {
        let mut p = Project { name: "all-of-it".into(), tabs: true, own: "SUB a\n    PRINT \"x\\\"\nEND SUB\n".into(), ..Project::default() };
        p.icon.squares = Some((0..256).map(|i| (i % 3 > 0).then_some(i)).collect());
        p.values.push(Value { name: "words".into(), kind: ValueKind::List, start: "a|b c".into() });
        p.files = vec!["a b.txt".into()];
        let mut s = Step::new(What::If, &["1 = 1"]);
        s.inside = vec![Step::new(What::Message, &["\"one\\ntwo\""]), Step::new(What::Note, &["say \"hi\""])];
        s.other = vec![Step::new(What::Close, &[])];
        p.starts = vec![s.clone()];
        p.pages[0].opens = vec![s.clone()];
        p.pages[0].title = Both::new("First", "แรก");
        for (i, k) in Kind::ALL.iter().enumerate() {
            let mut part = Part { x: i as i32 * 4, ink: Some(i as u32), look: i % 4, visible: i % 2 == 0, ..Part::new(*k, format!("p{i}")) };
            if let Some(e) = part.events.last_mut() {
                *e = vec![s.clone()];
            }
            p.pages[0].parts.push(part);
        }
        p
    }

    #[test]
    fn a_project_comes_back_as_it_was() {
        let p = full();
        let (q, notes) = read(&write(&p)).unwrap();
        assert_eq!(notes, Vec::<String>::new());
        assert_eq!(q, p);
        let taken = Project { program: Some("PRINT 1\n".into()), ..p };
        assert_eq!(read(&write(&taken)).unwrap().0, taken);
    }

    #[test]
    fn damaged_files_do_no_harm() {
        let text = write(&full());
        for at in (0..text.len()).step_by(7) {
            if !text.is_char_boundary(at) {
                continue;
            }
            _ = read(&text[..at]);
            let mut bytes = text.clone().into_bytes();
            bytes[at] ^= 0x15;
            if let Ok((p, _)) = read(&String::from_utf8_lossy(&bytes)) {
                assert!(!p.pages.is_empty() && p.icon.sign < icon::SIGNS.len());
                for part in p.parts() {
                    assert!(part.events.len() >= part.events().len() && part.w > 0);
                }
                // What was read can be written and read again.
                let again = write(&p);
                assert!(again.len() < 2 * text.len());
                assert_eq!(read(&again).unwrap().0, p);
            }
        }
        assert!(read("").is_err() && read("hello").is_err() && read("appstudio 2\n").is_err());
        let deep: String = (0..1000).map(|i| format!("{}if \"1\"\n", "  ".repeat(i))).collect();
        assert!(!read(&format!("appstudio 1\n{deep}")).unwrap().1.is_empty());
    }

    #[test]
    fn names_that_cannot_be_are_replaced() {
        let (p, notes) = read("appstudio 1\nname Bad Name\npage main\n  button print 0 0 9 9\n  button ok 1 1 9 9\n  label OK 1 1 9 9\nnonsense\n").unwrap();
        assert_eq!(p.pages[0].parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["button1", "ok", "label1"]);
        assert_eq!((p.name.as_str(), notes.len()), ("my-app", 4));
    }
}
