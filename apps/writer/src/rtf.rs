//! Reads and writes .rtf, which old programs and many others understand.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::sync::Arc;

use crate::doc::{COLUMNS, Cell, Doc, Kind, LETTERS, LEVELS, List, Look, PARAS, Page, Para, Picture, ROWS, Rgb, SIZES, Set, Side, Table, clean};
use crate::docx::Lost;

/// How deep groups may lie in each other.
const DEEPEST: usize = 200;

/// Where text goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum To {
    #[default]
    Text,
    Nowhere,
    Colors,
    Fonts,
    Styles,
    /// The sign before a paragraph of a list, as other programs wrote it.
    Sign,
    Picture,
}

#[derive(Clone, Copy, Debug, Default)]
struct State {
    to: To,
    look: Look,
    set: Set,
    font: u32,
    /// Letters that stand for one of the others, for programs that do not know those.
    skip: usize,
    in_table: bool,
}

struct Reader<'a> {
    file: &'a [u8],
    at: usize,
    now: State,
    around: Vec<State>,
    colors: Vec<Option<Rgb>>,
    color: ([u8; 3], bool),
    /// Fonts that are for Thai, so their bytes are Thai letters.
    thai: HashMap<u32, bool>,
    thai_file: bool,
    styles: HashMap<i32, (Kind, Look)>,
    style: i32,
    name: String,
    text: String,
    looks: Vec<(usize, Look)>,
    sign: String,
    /// Bytes that are a letter together.
    left: usize,
    high: Option<u16>,
    hex: Vec<u8>,
    half: Option<u8>,
    is_known: bool,
    /// A picture was read last. It is a paragraph, so the end that follows is its own.
    ended: bool,
    size: (f32, f32),
    paras: Vec<Para>,
    tables: BTreeMap<u32, Arc<Table>>,
    /// The cells of the row that is read, and where they end.
    row: Vec<Vec<Para>>,
    cell: Vec<Para>,
    edges: Vec<f32>,
    rows: Vec<Vec<Vec<Para>>>,
    widths: Vec<f32>,
    page: Page,
    letters: usize,
    lost: Lost,
}

/// Reads a file, or nothing if it is none.
pub fn open(file: &[u8]) -> Option<(Doc, Lost)> {
    let start = file.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(0);
    if !file[start..].starts_with(b"{\\rtf") {
        return None;
    }
    let mut r = Reader {
        file,
        at: start,
        now: State { skip: 1, ..State::default() },
        around: Vec::new(),
        colors: Vec::new(),
        color: ([0; 3], false),
        thai: HashMap::new(),
        thai_file: false,
        styles: HashMap::new(),
        style: 0,
        name: String::new(),
        text: String::new(),
        looks: Vec::new(),
        sign: String::new(),
        left: 0,
        high: None,
        hex: Vec::new(),
        half: None,
        is_known: false,
        ended: false,
        size: (0.0, 0.0),
        paras: Vec::new(),
        tables: BTreeMap::new(),
        row: Vec::new(),
        cell: Vec::new(),
        edges: Vec::new(),
        rows: Vec::new(),
        widths: Vec::new(),
        page: Page::A4,
        letters: 0,
        lost: Lost::new(),
    };
    r.run();
    r.end_table();
    if !r.text.is_empty() || r.paras.is_empty() {
        let p = r.take(None);
        r.push(p);
    }
    let mut doc = Doc { paras: r.paras.into_iter().map(Arc::new).collect(), tables: r.tables, page: r.page.sane() };
    doc.settle();
    Some((doc, r.lost))
}

/// A letter of an old set of 256.
fn letter(b: u8, thai: bool) -> char {
    const HIGH: [char; 32] = [
        '€', ' ', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', ' ', 'Ž', ' ', ' ', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', ' ',
        'ž', 'Ÿ',
    ];
    match b {
        0xa1..=0xda | 0xdf..=0xfb if thai => char::from_u32(0x0e01 + u32::from(b - 0xa1)).unwrap_or(' '),
        0x80..=0x9f => HIGH[usize::from(b - 0x80)],
        b => b.into(),
    }
}

impl Reader<'_> {
    fn run(&mut self) {
        while let Some(b) = self.file.get(self.at).copied() {
            self.at += 1;
            match b {
                b'{' => {
                    self.left = 0;
                    if self.around.len() >= DEEPEST {
                        // Nobody writes this, so what follows is not read.
                        self.lost.insert("The end of a very long document");
                        return;
                    }
                    self.around.push(self.now);
                }
                b'}' => {
                    self.left = 0;
                    self.close();
                    let Some(s) = self.around.pop() else { return };
                    self.now = s;
                    if self.around.is_empty() {
                        return;
                    }
                }
                b'\\' => self.control(),
                b'\r' | b'\n' | 0 => {}
                b => self.byte(b),
            }
        }
    }

    /// A group ends.
    fn close(&mut self) {
        let outer = self.around.last().map_or(To::Text, |s| s.to);
        if self.now.to == To::Picture && outer != To::Picture {
            self.picture();
        }
    }

    fn byte(&mut self, b: u8) {
        if self.left > 0 {
            self.left -= 1;
            return;
        }
        if self.now.to == To::Picture {
            if let Some(n) = char::from(b).to_digit(16) {
                match self.half.take() {
                    Some(h) => self.hex.push(h << 4 | n as u8),
                    None => self.half = Some(n as u8),
                }
            }
            return;
        }
        let thai = self.thai.get(&self.now.font).copied().unwrap_or(false) || self.thai_file;
        self.letter(letter(b, thai));
    }

    fn letter(&mut self, c: char) {
        match self.now.to {
            To::Text => {
                self.ended = false;
                if self.letters + self.text.len() < LETTERS {
                    self.text.push(c);
                    let look = self.now.look;
                    match self.looks.last_mut() {
                        Some(l) if l.1 == look => l.0 = self.text.len(),
                        _ => self.looks.push((self.text.len(), look)),
                    }
                }
            }
            To::Colors if c == ';' => {
                self.colors.push(self.color.1.then_some(self.color.0));
                self.color = ([0; 3], false);
            }
            To::Styles if c == ';' => {
                let kind = match self.name.trim().to_ascii_lowercase().as_str() {
                    "title" => Kind::Title,
                    "heading 1" => Kind::One,
                    "heading 2" => Kind::Two,
                    "heading 3" => Kind::Three,
                    _ => Kind::Body,
                };
                self.styles.insert(self.style, (kind, self.now.look));
                self.name.clear();
            }
            To::Styles if self.name.len() < 200 => self.name.push(c),
            To::Sign if self.sign.len() < 40 => self.sign.push(c),
            _ => {}
        }
    }

    fn control(&mut self) {
        let Some(first) = self.file.get(self.at).copied() else { return };
        if !first.is_ascii_alphabetic() {
            self.at += 1;
            match first {
                b'\'' => {
                    let code = self.file.get(self.at..self.at + 2).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                    if let Some(b) = code {
                        self.at += 2;
                        if self.now.to != To::Picture {
                            self.byte(b);
                        }
                    }
                }
                b'*' => {
                    // Only those that know it are to read this group.
                    let rest = &self.file[self.at..];
                    let known = [&b"\\pn"[..], b"\\shppict", b"\\listtable"];
                    if !known.iter().any(|k| rest.trim_ascii_start().starts_with(k)) || rest.trim_ascii_start().starts_with(b"\\listtable") {
                        self.now.to = To::Nowhere;
                    }
                }
                b'~' => self.letter('\u{a0}'),
                b'_' => self.letter('\u{2011}'),
                b'\n' | b'\r' => self.word("par", None),
                b'\\' | b'{' | b'}' => self.byte(first),
                _ => {}
            }
            return;
        }
        let rest = &self.file[self.at..];
        let len = rest.iter().take(40).take_while(|b| b.is_ascii_alphabetic()).count();
        let name = String::from_utf8_lossy(&rest[..len]).into_owned();
        let digits = rest[len..].iter().take(12).enumerate().take_while(|(i, b)| b.is_ascii_digit() || *i == 0 && **b == b'-').count();
        let number =
            std::str::from_utf8(&rest[len..len + digits]).ok().and_then(|n| n.parse::<i64>().ok()).map(|n| n.clamp(i32::MIN.into(), i32::MAX.into()) as i32);
        self.at += len + digits;
        if self.file.get(self.at) == Some(&b' ') {
            self.at += 1;
        }
        if name == "bin" {
            // The bytes of a picture as they are.
            let n = (number.unwrap_or(0).max(0) as usize).min(self.file.len() - self.at);
            if self.now.to == To::Picture {
                self.hex.extend_from_slice(&self.file[self.at..self.at + n]);
            }
            self.at += n;
            return;
        }
        if self.left > 0 {
            self.left -= 1;
            return;
        }
        self.word(&name, number);
    }

    fn color_at(&self, n: Option<i32>) -> Option<Rgb> {
        self.colors.get(usize::try_from(n?).ok()?).copied().flatten()
    }

    fn word(&mut self, name: &str, n: Option<i32>) {
        let on = n != Some(0);
        let points = n.unwrap_or(0) as f32 / 20.0;
        let s = &mut self.now;
        match name {
            "fonttbl" => s.to = To::Fonts,
            "colortbl" => s.to = To::Colors,
            "stylesheet" => s.to = To::Styles,
            "info" | "nonshppict" | "xe" | "tc" | "fldinst" | "datafield" | "object" | "objdata" | "listoverridetable" | "revtbl" | "themedata" => {
                if matches!(name, "object") {
                    self.lost.insert("Drawings");
                }
                self.now.to = To::Nowhere;
            }
            "field" => _ = self.lost.insert("Fields, such as numbers of pages"),
            "header" | "footer" | "headerl" | "headerr" | "headerf" | "footerl" | "footerr" | "footerf" => {
                self.lost.insert("Headers and footers");
                s.to = To::Nowhere;
            }
            "footnote" => {
                self.lost.insert("Footnotes");
                s.to = To::Nowhere;
            }
            "shp" | "do" => {
                self.lost.insert("Drawings");
                s.to = To::Nowhere;
            }
            "listtext" | "pntext" => {
                s.to = To::Sign;
                self.sign.clear();
            }
            "pn" => s.to = To::Nowhere,
            "pict" => {
                s.to = To::Picture;
                (self.is_known, self.size, self.half) = (false, (0.0, 0.0), None);
                self.hex.clear();
            }
            "pngblip" | "jpegblip" => self.is_known = true,
            "picwgoal" => self.size.0 = points,
            "pichgoal" => self.size.1 = points,
            "ansicpg" => self.thai_file = n == Some(874),
            "f" => s.font = n.unwrap_or(0).max(0) as u32,
            "fcharset" if s.to == To::Fonts => {
                if self.thai.len() < 10_000 {
                    self.thai.insert(s.font, n == Some(222));
                }
            }
            "red" | "green" | "blue" if s.to == To::Colors => {
                let i = ["red", "green", "blue"].iter().position(|c| *c == name).unwrap_or(0);
                (self.color.0[i], self.color.1) = (n.unwrap_or(0).clamp(0, 255) as u8, true);
            }
            "uc" => s.skip = n.unwrap_or(1).clamp(0, 100) as usize,
            "u" => {
                let unit = n.unwrap_or(0) as u16;
                self.left = self.now.skip;
                let c = match (self.high.take(), unit) {
                    (_, 0xd800..=0xdbff) => {
                        self.high = Some(unit);
                        return;
                    }
                    (Some(h), _) => char::decode_utf16([h, unit]).next().and_then(Result::ok),
                    _ => char::from_u32(unit.into()),
                };
                self.letter(c.unwrap_or('\u{fffd}'));
            }
            "b" => s.look.bold = on,
            "i" => s.look.italic = on,
            "ul" | "uld" | "uldb" | "ulw" | "ulth" | "uldash" | "ulwave" => s.look.underline = on,
            "ulnone" => s.look.underline = false,
            "strike" | "striked" => s.look.strike = on,
            "fs" => s.look.size = n.map(|n| (0.5 * n as f32).clamp(SIZES.start, SIZES.end)),
            "cf" => {
                let c = self.color_at(n).filter(|c| *c != [0; 3]);
                self.now.look.color = c;
            }
            "highlight" | "cb" | "chcbpat" => {
                let c = self.color_at(n).filter(|c| *c != [255; 3]);
                self.now.look.marker = c;
            }
            "super" | "sub" => _ = self.lost.insert("Raised and lowered letters"),
            "plain" => s.look = Look::PLAIN,
            "s" => {
                self.style = n.unwrap_or(0);
                if self.now.to == To::Text
                    && let Some((kind, _)) = self.styles.get(&self.style)
                {
                    self.now.set.kind = *kind;
                }
            }
            "outlinelevel" if s.to == To::Text && s.set.kind == Kind::Body => {
                s.set.kind = match n {
                    Some(0) => Kind::One,
                    Some(1) => Kind::Two,
                    Some(2) => Kind::Three,
                    _ => Kind::Body,
                }
            }
            "pard" => {
                (s.set, s.in_table) = (Set { breaks: s.set.breaks, ..Set::default() }, false);
                self.sign.clear();
            }
            "ql" => s.set.side = Side::Left,
            "qc" => s.set.side = Side::Center,
            "qr" => s.set.side = Side::Right,
            "qj" | "qd" | "qt" => s.set.side = Side::Both,
            "li" => s.set.level = (points / 36.0).round().clamp(0.0, f32::from(LEVELS)) as u8,
            "pagebb" => s.set.breaks = true,
            "tab" => self.letter('\t'),
            "emdash" => self.letter('—'),
            "endash" => self.letter('–'),
            "bullet" => self.letter('•'),
            "lquote" => self.letter('‘'),
            "rquote" => self.letter('’'),
            "ldblquote" => self.letter('“'),
            "rdblquote" => self.letter('”'),
            "par" | "line" | "sect" if s.to == To::Text && self.ended => self.ended = false,
            "par" | "line" | "sect" if s.to == To::Text => {
                let p = self.take(None);
                self.put(p);
            }
            "page" if s.to == To::Text => {
                if !self.text.is_empty() {
                    let p = self.take(None);
                    self.put(p);
                }
                self.now.set.breaks = true;
                self.around.iter_mut().for_each(|s| s.set.breaks = true);
            }
            "intbl" => s.in_table = true,
            "trowd" => self.edges.clear(),
            "cellx" => {
                if self.edges.len() < usize::from(COLUMNS) {
                    self.edges.push(points);
                }
            }
            "clmgf" | "clmrg" | "clvmgf" | "clvmrg" => _ = self.lost.insert("Merged cells"),
            "nesttableprops" | "nestrow" => _ = self.lost.insert("Tables in cells"),
            "cell" if s.to == To::Text => {
                if !std::mem::take(&mut self.ended) {
                    let p = self.take(None);
                    self.cell.push(p);
                }
                let cell = std::mem::take(&mut self.cell);
                if self.row.len() < usize::from(COLUMNS) {
                    self.row.push(cell);
                }
            }
            "row" if s.to == To::Text => {
                let row = std::mem::take(&mut self.row);
                if !row.is_empty() && self.rows.len() < usize::from(ROWS) {
                    if self.widths.is_empty() {
                        let mut from = 0.0;
                        self.widths = self.edges.iter().map(|e| (e - std::mem::replace(&mut from, *e)).max(1.0)).collect();
                    }
                    self.rows.push(row);
                }
            }
            "paperw" => self.page.width = points,
            "paperh" => self.page.height = points,
            "margl" => self.page.margins[0] = points,
            "margt" => self.page.margins[1] = points,
            "margr" => self.page.margins[2] = points,
            "margb" => self.page.margins[3] = points,
            _ => {}
        }
    }

    /// The paragraph that ends here.
    fn take(&mut self, cell: Option<Cell>) -> Para {
        let mut set = self.now.set;
        let text = std::mem::take(&mut self.text);
        let looks = std::mem::take(&mut self.looks);
        let sign = std::mem::take(&mut self.sign);
        if !sign.trim().is_empty() {
            set.list = if sign.contains(char::is_alphanumeric) { List::Numbers } else { List::Bullets };
            set.level = set.level.saturating_sub(1);
        }
        self.now.set.breaks = false;
        self.around.iter_mut().for_each(|s| s.set.breaks = false);
        let kind = set.kind;
        let own = |l: Look| Look { size: l.size.filter(|s| *s != kind.size()), bold: l.bold && !kind.is_bold(), ..l };
        let mut p = Para { cell, ..Para::new("", own(self.now.look), set) };
        let mut start = 0;
        for (end, look) in looks {
            p.push(&clean(&text[start..end]), own(look));
            start = end;
        }
        self.letters += p.len();
        p
    }

    /// A paragraph goes into the cell around it, or into the document.
    fn put(&mut self, p: Para) {
        if self.now.in_table {
            if self.cell.len() < PARAS / 100 {
                self.cell.push(p);
            }
            return;
        }
        self.end_table();
        self.push(p);
    }

    fn push(&mut self, p: Para) {
        if self.paras.len() < PARAS {
            self.paras.push(p);
        } else {
            self.lost.insert("The end of a very long document");
        }
    }

    fn end_table(&mut self) {
        self.cell.clear();
        self.row.clear();
        let rows = std::mem::take(&mut self.rows);
        let mut widths = std::mem::take(&mut self.widths);
        let count = rows.iter().map(Vec::len).max().unwrap_or(0);
        if count == 0 {
            return;
        }
        widths.resize(count, widths.iter().sum::<f32>().max(1.0) / widths.len().max(1) as f32);
        let id = self.tables.len() as u32 + 1;
        let mut t = Table { rows: rows.len() as u16, cols: widths };
        t.settle();
        self.tables.insert(id, Arc::new(t));
        for (row, cells) in rows.into_iter().enumerate() {
            let mut cells = cells.into_iter();
            for col in 0..count {
                let here = Some(Cell { table: id, row: row as u16, col: col as u16 });
                let own = cells.next().unwrap_or_else(|| vec![Para::new("", Look::PLAIN, Set::default())]);
                // A table is whole, so it does not count how many paragraphs there are.
                self.paras.extend(own.into_iter().map(|p| Para { cell: here, ..p }));
            }
        }
    }

    fn picture(&mut self) {
        let file = std::mem::take(&mut self.hex);
        let Some((w, h)) = image::dimensions(&file).filter(|_| self.is_known) else {
            self.lost.insert("Pictures of other kinds");
            return;
        };
        let or = |v: f32, dots: u32| if (1.0..5000.0).contains(&v) { v } else { (0.75 * dots as f32).clamp(1.0, 5000.0) };
        let picture = Picture { file: file.into(), width: or(self.size.0, w), height: or(self.size.1, h) };
        let set = self.now.set;
        if !self.text.is_empty() {
            let p = self.take(None);
            self.put(p);
        }
        self.put(Para::of_picture(picture, Set { kind: Kind::Body, list: List::None, ..set }));
        self.now.set.breaks = false;
        self.around.iter_mut().for_each(|s| s.set.breaks = false);
        self.ended = true;
    }
}

// ---- Writing ----

const COLORS_USUAL: [Rgb; 1] = [[0, 0, 0]];

fn escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '\\' | '{' | '}' => out.extend(['\\', c]),
            '\t' => out.push_str("\\tab "),
            ' '..='~' => out.push(c),
            _ => c.encode_utf16(&mut [0; 2]).iter().for_each(|u| _ = write!(out, "\\u{}?", *u as i16)),
        }
    }
}

struct Out<'a> {
    text: String,
    colors: Vec<Rgb>,
    numbers: &'a [u32],
    room: f32,
}

impl Out<'_> {
    fn color(&mut self, c: Rgb) -> usize {
        self.colors.iter().position(|x| *x == c).unwrap_or_else(|| {
            self.colors.push(c);
            self.colors.len() - 1
        }) + 1
    }

    fn para(&mut self, i: usize, p: &Para, end: &str) {
        let set = p.set;
        self.text.push_str("\\pard\\plain");
        if p.cell.is_some() {
            self.text.push_str("\\intbl");
        }
        let kind = Kind::ALL.iter().position(|k| *k == set.kind).unwrap_or(0);
        _ = write!(self.text, "\\s{kind}");
        let (above, below) = set.kind.space();
        _ = write!(self.text, "\\sb{}\\sa{}", 20.0 * above, 20.0 * below);
        if set.breaks {
            self.text.push_str("\\pagebb");
        }
        self.text.push_str(match set.side {
            Side::Left => "\\ql",
            Side::Center => "\\qc",
            Side::Right => "\\qr",
            Side::Both => "\\qj",
        });
        let level = u32::from(set.level) + u32::from(set.list != List::None);
        if level > 0 {
            _ = write!(self.text, "\\li{}", 720 * level);
        }
        if set.list != List::None {
            self.text.push_str("\\fi-360{\\pntext ");
            escape(&mut self.text, &crate::pages::sign(set.list, set.level, self.numbers[i]));
            self.text.push_str("\\tab}");
        } else {
            self.text.push(' ');
        }
        if let Some(picture) = &p.picture {
            self.picture(picture);
        } else {
            for (r, look) in p.parts(0..p.len()) {
                self.run(&p.text[r], &look, set.kind);
            }
        }
        self.text.push_str(end);
        self.text.push('\n');
    }

    fn run(&mut self, text: &str, look: &Look, kind: Kind) {
        self.text.push('{');
        for (on, word) in [(look.bold || kind.is_bold(), "\\b"), (look.italic, "\\i"), (look.underline, "\\ul"), (look.strike, "\\strike")] {
            self.text.push_str(if on { word } else { "" });
        }
        _ = write!(self.text, "\\fs{}", (2.0 * look.size.unwrap_or(kind.size())).round());
        if let Some(c) = look.color {
            let n = self.color(c);
            _ = write!(self.text, "\\cf{n}");
        }
        if let Some(c) = look.marker {
            let n = self.color(c);
            _ = write!(self.text, "\\highlight{n}\\chcbpat{n}");
        }
        self.text.push(' ');
        escape(&mut self.text, text);
        self.text.push('}');
    }

    fn picture(&mut self, p: &Picture) {
        // Only two kinds are known here, so others are made into one of them.
        let own;
        let (kind, file) = match &p.file[..] {
            f @ [0x89, b'P', ..] => ("png", f),
            f @ [0xff, 0xd8, ..] => ("jpeg", f),
            f => {
                let Ok(i) = image::decode(f) else { return };
                own = image::encode_png(i.width, i.height, &i.pixels);
                ("png", &own[..])
            }
        };
        let (w, h) = image::dimensions(file).unwrap_or((1, 1));
        _ = writeln!(self.text, "{{\\pict\\{kind}blip\\picw{w}\\pich{h}\\picwgoal{}\\pichgoal{}", (20.0 * p.width).round(), (20.0 * p.height).round());
        for line in file.chunks(64) {
            for b in line {
                _ = write!(self.text, "{b:02x}");
            }
            self.text.push('\n');
        }
        self.text.push('}');
    }

    fn row(&mut self, t: &Table) {
        self.text.push_str("\\trowd\\trgaph100");
        let mut x = 0.0;
        for w in &t.cols {
            x += w * self.room;
            for side in ["t", "l", "b", "r"] {
                _ = write!(self.text, "\\clbrdr{side}\\brdrs\\brdrw10");
            }
            _ = write!(self.text, "\\cellx{}", (20.0 * x).round());
        }
        self.text.push('\n');
    }
}

pub fn write(doc: &Doc) -> Vec<u8> {
    let numbers = doc.numbers();
    let mut o = Out { text: String::new(), colors: COLORS_USUAL.to_vec(), numbers: &numbers, room: doc.page.room().0 };
    for i in 0..doc.paras.len() {
        let p = doc.para(i);
        let Some(c) = p.cell else {
            // The last paragraph ends with the file, so another would be there when it is read.
            o.para(i, p, if i + 1 == doc.paras.len() && !p.text.is_empty() && p.picture.is_none() { "" } else { "\\par" });
            continue;
        };
        let (before, after) = (i.checked_sub(1).and_then(|i| doc.para(i).cell), doc.paras.get(i + 1).and_then(|p| p.cell));
        if before.is_none_or(|b| (b.table, b.row) != (c.table, c.row))
            && let Some(t) = doc.tables.get(&c.table)
        {
            o.row(t);
        }
        o.para(i, p, if after == Some(c) { "\\par" } else { "\\cell" });
        if after.is_none_or(|a| (a.table, a.row) != (c.table, c.row)) {
            o.text.push_str("\\row\n");
        }
        // Without something between them two tables would be one.
        if after.is_some_and(|a| a.table != c.table) {
            o.text.push_str("\\pard\\plain\\par\n");
        }
    }
    let p = doc.page;
    let mut s = String::from("{\\rtf1\\ansi\\ansicpg1252\\deff0{\\fonttbl{\\f0\\fswiss\\fcharset0 Noto Sans;}}\n{\\colortbl;");
    for [r, g, b] in &o.colors {
        _ = write!(s, "\\red{r}\\green{g}\\blue{b};");
    }
    s.push_str("}\n{\\stylesheet");
    for (i, kind) in Kind::ALL.iter().enumerate() {
        let name = ["Normal", "Title", "heading 1", "heading 2", "heading 3"][i];
        _ = write!(s, "{{\\s{i}{}\\fs{} {name};}}", if kind.is_bold() { "\\b" } else { "" }, 2.0 * kind.size());
    }
    s.push_str("}\n");
    let twips = |v: f32| (20.0 * v).round();
    let [l, t, r, b] = p.margins.map(twips);
    let turned = if p.width > p.height { "\\landscape" } else { "" };
    _ = writeln!(s, "\\paperw{}\\paperh{}\\margl{l}\\margt{t}\\margr{r}\\margb{b}{turned}\\uc1", twips(p.width), twips(p.height));
    s.push_str(&o.text);
    s.push('}');
    s.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::pos;

    #[test]
    fn a_document_comes_back() {
        let d = crate::docx::tests::sample();
        let (back, lost) = open(&write(&d)).expect("it opens");
        assert_eq!(lost, Lost::new());
        for (a, b) in back.paras.iter().zip(&d.paras) {
            assert_eq!((&a.text, a.set, a.cell), (&b.text, b.set, b.cell));
            assert_eq!(a.looks, b.looks, "{}", a.text);
            assert_eq!(a.picture, b.picture);
        }
        assert_eq!((back.paras.len(), back.page), (d.paras.len(), d.page));
    }

    #[test]
    fn files_of_other_programs_are_read() {
        let file = br"{\rtf1\ansi\ansicpg1252{\fonttbl{\f0 Arial;}{\f1\fcharset222 Tahoma;}}{\colortbl ;\red255\green0\blue0;}{\*\generator x;}
\pard Hello {\b bold} and \cf1 red\cf0 , \f1\'a1\'d2\f0\par \u3585 ?\u-10179 ?\u-8704 ?\line {\pntext\f0\'b7\tab}\li720 dot\par\pard
{\pict\wmetafile8 0102}{\header no}\'93x\'94 a\~b \{\}\par}";
        let (d, lost) = open(file).expect("it opens");
        assert_eq!(d.text(pos(0, 0), d.end()), "Hello bold and red, กา\nก😀\ndot\n“x” a\u{a0}b {}");
        assert_eq!((d.para(0).look_at(8).bold, d.para(0).look_at(17).color), (true, Some([255, 0, 0])));
        assert_eq!((d.para(2).set.list, d.para(2).set.level), (List::Bullets, 0));
        assert!(lost.contains("Headers and footers") && lost.contains("Pictures of other kinds"));
        assert!(open(b"hello").is_none());
    }

    #[test]
    fn damaged_files_do_no_harm() {
        let file = write(&crate::docx::tests::sample());
        let mut seed = 5u32;
        for i in (0..file.len()).step_by(7) {
            let mut bad = file.clone();
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            bad[i] = b"{}\\9 a"[(seed >> 16) as usize % 6];
            for f in [&bad[..], &file[..i]] {
                if let Some((d, _)) = open(f) {
                    assert!(d.is_whole());
                }
            }
        }
        for f in ["{\\rtf1".to_owned() + &"{".repeat(100_000), "{\\rtf1\\bin99999999 x".into(), "{\\rtf1\\trowd\\cell\\row\\cell\\u99999999999\\uc-5\\u".into()]
        {
            assert!(open(f.as_bytes()).is_some_and(|(d, _)| d.is_whole()));
        }
    }
}
