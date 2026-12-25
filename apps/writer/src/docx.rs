//! Reads and writes .docx: paragraphs, headings, lists, looks of letters, tables, pictures and the
//! size of the page. What else is in a file is named in [`Lost`], so nobody loses it unasked.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;
use std::sync::Arc;

use ooxml::xml::{Element, Event, Reader, escape};
use ooxml::{Error, HEAD, Package, REL, relations_part, types_part};

use crate::doc::{COLUMNS, Cell, Doc, Kind, LETTERS, LEVELS, List, Look, PARAS, Page, Para, Picture, ROWS, Rgb, SIZES, Set, Side, Table, clean};

/// What of a file is not in the document: English names, to be translated.
pub type Lost = BTreeSet<&'static str>;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// Points in a unit of a picture.
const EMU: f32 = 12_700.0;
/// How deep styles may be based on each other, and tables lie in each other.
const DEEPEST: usize = 20;

/// The colors of markers, which only have names.
const MARKERS: [(&str, Rgb); 15] = [
    ("yellow", [255, 255, 0]),
    ("green", [0, 255, 0]),
    ("cyan", [0, 255, 255]),
    ("magenta", [255, 0, 255]),
    ("blue", [0, 0, 255]),
    ("red", [255, 0, 0]),
    ("darkBlue", [0, 0, 139]),
    ("darkCyan", [0, 139, 139]),
    ("darkGreen", [0, 100, 0]),
    ("darkMagenta", [139, 0, 139]),
    ("darkRed", [139, 0, 0]),
    ("darkYellow", [128, 128, 0]),
    ("darkGray", [169, 169, 169]),
    ("lightGray", [211, 211, 211]),
    ("black", [0, 0, 0]),
];

/// Changes that a style or a run makes to letters.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Change {
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    color: Option<Option<Rgb>>,
    marker: Option<Option<Rgb>>,
    size: Option<f32>,
}

impl Change {
    fn then(self, next: Self) -> Self {
        Self {
            bold: next.bold.or(self.bold),
            italic: next.italic.or(self.italic),
            underline: next.underline.or(self.underline),
            strike: next.strike.or(self.strike),
            color: next.color.or(self.color),
            marker: next.marker.or(self.marker),
            size: next.size.or(self.size),
        }
    }

    fn read(&mut self, e: &Element<'_>, lost: &mut Lost) {
        match e.name {
            "b" => self.bold = Some(e.is_on()),
            "i" => self.italic = Some(e.is_on()),
            "u" => self.underline = Some(e.is_on()),
            "strike" | "dstrike" => self.strike = Some(e.is_on()),
            "color" => self.color = Some(e.attr("val").and_then(|v| rgb(&v)).filter(|c| *c != [0; 3])),
            "highlight" => self.marker = Some(e.attr("val").and_then(|v| Some(MARKERS.iter().find(|m| m.0 == v)?.1))),
            "shd" => self.marker = Some(e.attr("fill").and_then(|v| rgb(&v)).filter(|c| *c != [255; 3])),
            "sz" => self.size = e.number::<f32>("val").map(|v| (0.5 * v).clamp(SIZES.start, SIZES.end)),
            "vertAlign" => _ = lost.insert("Raised and lowered letters"),
            "caps" | "smallCaps" if e.is_on() => _ = lost.insert("Letters shown as capitals"),
            _ => {}
        }
    }

    fn look(&self, kind: Kind) -> Look {
        Look {
            // A heading is bold by itself.
            bold: self.bold.unwrap_or(false),
            italic: self.italic.unwrap_or(false),
            underline: self.underline.unwrap_or(false),
            strike: self.strike.unwrap_or(false),
            color: self.color.flatten(),
            marker: self.marker.flatten(),
            size: self.size.filter(|s| *s != kind.size()),
        }
    }
}

fn rgb(text: &str) -> Option<Rgb> {
    let n = u32::from_str_radix(text, 16).ok().filter(|_| text.len() == 6)?;
    let [_, r, g, b] = n.to_be_bytes();
    Some([r, g, b])
}

/// Changes to a paragraph.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Place {
    side: Option<Side>,
    /// The list it is in, and its level.
    list: Option<u32>,
    level: Option<u8>,
    /// From the left, in twentieths of a point.
    left: Option<f32>,
    breaks: Option<bool>,
}

impl Place {
    fn then(self, next: Self) -> Self {
        Self {
            side: next.side.or(self.side),
            list: next.list.or(self.list),
            level: next.level.or(self.level),
            left: next.left.or(self.left),
            breaks: next.breaks.or(self.breaks),
        }
    }

    fn read(&mut self, e: &Element<'_>) {
        match e.name {
            "jc" => {
                self.side = Some(match e.attr("val").as_deref() {
                    Some("center") => Side::Center,
                    Some("right" | "end") => Side::Right,
                    Some("both" | "distribute" | "thaiDistribute") => Side::Both,
                    _ => Side::Left,
                })
            }
            "ilvl" => self.level = e.number::<u8>("val").map(|l| l.min(LEVELS)),
            "numId" => self.list = e.number("val"),
            "ind" => self.left = e.number("left").or_else(|| e.number("start")).or(self.left),
            "pageBreakBefore" => self.breaks = Some(e.is_on()),
            _ => {}
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Style {
    based: String,
    kind: Option<Kind>,
    change: Change,
    place: Place,
}

#[derive(Default)]
struct Styles {
    all: HashMap<String, Style>,
    usual: Change,
    place: Place,
    /// The style of paragraphs without one.
    normal: String,
}

impl Styles {
    fn read(text: &str) -> Result<Self, Error> {
        let mut s = Self::default();
        let mut r = Reader::new(text);
        let mut now: Option<(String, Style)> = None;
        let mut unused = Lost::new();
        let mut defaults = false;
        // The looks of parts of a table are not those of all of it.
        let mut part = 0usize;
        while let Some(event) = r.next()? {
            match event {
                Event::Open(e) if e.name == "docDefaults" => defaults = true,
                Event::Close("docDefaults") => defaults = false,
                Event::Open(e) if e.name == "tblStylePr" => part += 1,
                Event::Close("tblStylePr") => part = part.saturating_sub(1),
                Event::Open(e) if e.name == "style" => {
                    let id = e.attr("styleId").unwrap_or_default().into_owned();
                    if e.attr("type").as_deref() == Some("paragraph") && e.attr("default").is_some_and(|v| v == "1" || v == "true") {
                        s.normal = id.clone();
                    }
                    now = Some((id, Style::default()));
                }
                Event::Close("style") => {
                    if let Some((id, style)) = now.take() {
                        s.all.insert(id, style);
                    }
                }
                Event::Open(e) if part == 0 => match &mut now {
                    Some((_, style)) => match e.name {
                        "basedOn" => style.based = e.attr("val").unwrap_or_default().into_owned(),
                        "name" => style.kind = kind_of(&e.attr("val").unwrap_or_default()),
                        _ => {
                            style.change.read(&e, &mut unused);
                            style.place.read(&e);
                        }
                    },
                    None if defaults => {
                        s.usual.read(&e, &mut unused);
                        s.place.read(&e);
                    }
                    None => {}
                },
                _ => {}
            }
        }
        Ok(s)
    }

    /// What a style comes to with all it is based on.
    fn of(&self, id: &str) -> (Kind, Change, Place) {
        let mut line = Vec::new();
        let mut next = id;
        while let Some(s) = self.all.get(next).filter(|_| line.len() < DEEPEST) {
            line.push(s);
            next = &s.based;
        }
        let kind = line.iter().find_map(|s| s.kind).unwrap_or_default();
        let start = (Change::default(), Place::default());
        let (change, place) = line.iter().rev().fold(start, |a, s| (a.0.then(s.change), a.1.then(s.place)));
        (kind, change, place)
    }
}

fn kind_of(name: &str) -> Option<Kind> {
    Some(match name.to_ascii_lowercase().as_str() {
        "title" => Kind::Title,
        "heading 1" => Kind::One,
        "heading 2" => Kind::Two,
        "heading 3" | "heading 4" | "heading 5" | "heading 6" => Kind::Three,
        _ => return None,
    })
}

/// For each list whether its levels have numbers.
fn lists(text: &str) -> Result<HashMap<u32, Vec<bool>>, Error> {
    let mut kinds: HashMap<u32, Vec<bool>> = HashMap::new();
    let mut all = HashMap::new();
    let (mut kind, mut list) = (0, 0);
    let mut r = Reader::new(text);
    while let Some(event) = r.next()? {
        let Event::Open(e) = event else { continue };
        match e.name {
            "abstractNum" => kind = e.number("abstractNumId").unwrap_or(0),
            "num" => list = e.number("numId").unwrap_or(0),
            "numFmt" => {
                let levels = kinds.entry(kind).or_default();
                if levels.len() <= usize::from(LEVELS) {
                    levels.push(!matches!(e.attr("val").as_deref(), Some("bullet" | "none")));
                }
            }
            "abstractNumId" => {
                if let Some(levels) = kinds.get(&e.number("val").unwrap_or(0)) {
                    all.insert(list, levels.clone());
                }
            }
            _ => {}
        }
    }
    Ok(all)
}

struct Loader<'a> {
    package: &'a Package<'a>,
    /// Where pictures are, by their names in the document.
    pictures: HashMap<String, String>,
    kept: HashMap<String, Arc<[u8]>>,
    styles: Styles,
    lists: HashMap<u32, Vec<bool>>,
    paras: Vec<Para>,
    tables: BTreeMap<u32, Arc<Table>>,
    page: Page,
    lost: Lost,
    letters: usize,
    sections: usize,
    /// The list of the last number, to see whether another goes on with it.
    last: Option<u32>,
    broken: bool,
}

pub fn open(file: &[u8]) -> Result<(Doc, Lost), Error> {
    let package = Package::open(file)?;
    let main = package.main()?;
    let relations = package.relations(&main)?;
    let text = |kind: &str| relations.iter().find(|r| r.kind == kind).map_or(Ok(None), |r| package.text(&r.target));
    let mut l = Loader {
        pictures: relations.iter().filter(|r| r.kind == "image" && !r.external).map(|r| (r.id.clone(), r.target.clone())).collect(),
        kept: HashMap::new(),
        styles: text("styles")?.map(|t| Styles::read(&t)).transpose()?.unwrap_or_default(),
        lists: text("numbering")?.map(|t| lists(&t)).transpose()?.unwrap_or_default(),
        paras: Vec::new(),
        tables: BTreeMap::new(),
        page: Page::A4,
        lost: Lost::new(),
        letters: 0,
        sections: 0,
        last: None,
        broken: false,
        package: &package,
    };
    for (kind, name) in [("comments", "Comments"), ("footnotes", "Footnotes"), ("vbaProject", "Macros")] {
        // Other programs write empty notes into every file.
        let is_used = match kind {
            "footnotes" => text(kind)?.is_some_and(|t| t.matches("<w:footnote ").count() > 2),
            _ => relations.iter().any(|r| r.kind == kind),
        };
        if is_used {
            l.lost.insert(name);
        }
    }
    let body = package.text(&main)?.ok_or(Error::Missing("document"))?;
    let mut r = Reader::new(&body);
    let mut found = false;
    while let Some(event) = r.next()? {
        if let Event::Open(e) = event
            && e.name == "body"
        {
            found = true;
            l.blocks(&mut r, None, 0)?;
        }
    }
    if !found {
        return Err(Error::Missing("body"));
    }
    if l.sections > 1 {
        l.lost.insert("Parts with pages of their own");
    }
    let mut doc = Doc { paras: l.paras.into_iter().map(Arc::new).collect(), tables: l.tables, page: l.page.sane() };
    doc.settle();
    Ok((doc, l.lost))
}

impl Loader<'_> {
    /// Reads what is in a body or in a cell, up to its end.
    fn blocks(&mut self, r: &mut Reader<'_>, cell: Option<Cell>, deep: usize) -> Result<(), Error> {
        let end = r.depth();
        while let Some(event) = r.next()? {
            match event {
                Event::Open(e) => match e.name {
                    "p" => self.para(r, cell)?,
                    "tbl" if cell.is_none() => self.table(r)?,
                    "tbl" => {
                        // Its texts go into the cell around it.
                        self.lost.insert("Tables in cells");
                        if deep > DEEPEST {
                            r.skip()?;
                        }
                    }
                    "tr" | "tc" | "sdt" | "sdtContent" | "ins" | "customXml" | "smartTag" => {}
                    "del" | "moveFrom" => {
                        self.lost.insert("Changes that are not accepted yet");
                        r.skip()?;
                    }
                    "sectPr" => self.section(r)?,
                    "AlternateContent" => {
                        self.lost.insert("Drawings");
                        r.skip()?;
                    }
                    _ => r.skip()?,
                },
                Event::Close(_) if r.depth() < end => return Ok(()),
                _ => {}
            }
        }
        Ok(())
    }

    fn section(&mut self, r: &mut Reader<'_>) -> Result<(), Error> {
        let end = r.depth();
        self.sections += 1;
        while let Some(event) = r.next()? {
            match event {
                Event::Open(e) => {
                    let points = |name: &str| e.number::<f32>(name).map(|v| v / 20.0);
                    let page = &mut self.page;
                    match e.name {
                        "pgSz" => (page.width, page.height) = (points("w").unwrap_or(page.width), points("h").unwrap_or(page.height)),
                        "pgMar" => {
                            for (m, name) in page.margins.iter_mut().zip(["left", "top", "right", "bottom"]) {
                                *m = points(name).unwrap_or(*m).abs();
                            }
                        }
                        "headerReference" | "footerReference" => _ = self.lost.insert("Headers and footers"),
                        "cols" if e.number::<u32>("num").is_some_and(|n| n > 1) => _ = self.lost.insert("Columns of text"),
                        _ => {}
                    }
                }
                Event::Close(_) if r.depth() < end => break,
                _ => {}
            }
        }
        Ok(())
    }

    fn table(&mut self, r: &mut Reader<'_>) -> Result<(), Error> {
        let end = r.depth();
        let id = self.tables.len() as u32 + 1;
        let mut widths: Vec<f32> = Vec::new();
        // The paragraphs of each cell of each row.
        let mut rows: Vec<Vec<Vec<Para>>> = Vec::new();
        let outer = std::mem::take(&mut self.paras);
        let mut inner = Ok(());
        while let Some(event) = r.next()? {
            match event {
                Event::Open(e) => match e.name {
                    "gridCol" if widths.len() < usize::from(COLUMNS) => widths.push(e.number::<f32>("w").unwrap_or(0.0).clamp(0.0, 1e5)),
                    "tr" if rows.len() < usize::from(ROWS) => rows.push(Vec::new()),
                    "tr" => {
                        self.lost.insert("Rows of very long tables");
                        r.skip()?;
                    }
                    "tc" => {
                        let here = Cell { table: id, row: 0, col: 0 };
                        let mut span = 1;
                        inner = self.cell(r, here, &mut span);
                        if inner.is_err() {
                            break;
                        }
                        let own = std::mem::take(&mut self.paras);
                        if let Some(row) = rows.last_mut() {
                            row.push(own);
                            for _ in 1..span.min(usize::from(COLUMNS)) {
                                row.push(Vec::new());
                            }
                        }
                    }
                    "tblPr" | "trPr" | "tblPrEx" => r.skip()?,
                    _ => {}
                },
                Event::Close(_) if r.depth() < end => break,
                _ => {}
            }
        }
        self.paras = outer;
        inner?;
        let count = rows.iter().map(Vec::len).max().unwrap_or(0).max(widths.len()).min(usize::from(COLUMNS));
        if rows.is_empty() || count == 0 {
            return Ok(());
        }
        widths.resize(count, widths.iter().sum::<f32>() / widths.len().max(1) as f32);
        let sum: f32 = widths.iter().sum();
        // A column without a width is still one.
        let least = 0.02;
        let mut t = Table { rows: rows.len() as u16, cols: widths.iter().map(|w| if sum > 0.0 { (w / sum).max(least) } else { 1.0 }).collect() };
        t.settle();
        self.tables.insert(id, Arc::new(t));
        for (row, cells) in rows.into_iter().enumerate() {
            let mut cells = cells.into_iter();
            for col in 0..count {
                let own = cells.next().unwrap_or_default();
                let here = Some(Cell { table: id, row: row as u16, col: col as u16 });
                let own = if own.is_empty() { vec![Para::new("", Look::PLAIN, Set::default())] } else { own };
                self.paras.extend(own.into_iter().map(|p| Para { cell: here, ..p }));
            }
        }
        Ok(())
    }

    fn cell(&mut self, r: &mut Reader<'_>, here: Cell, span: &mut usize) -> Result<(), Error> {
        let end = r.depth();
        while let Some(event) = r.next()? {
            match event {
                Event::Open(e) => match e.name {
                    "gridSpan" => {
                        *span = e.number("val").unwrap_or(1).max(1);
                        if *span > 1 {
                            self.lost.insert("Merged cells");
                        }
                    }
                    "vMerge" | "hMerge" => _ = self.lost.insert("Merged cells"),
                    "shd" if e.attr("fill").and_then(|f| rgb(&f)).is_some_and(|c| c != [255; 3]) => _ = self.lost.insert("Colors of cells"),
                    "p" => self.para(r, Some(here))?,
                    "tbl" => _ = self.lost.insert("Tables in cells"),
                    "del" | "AlternateContent" => r.skip()?,
                    _ => {}
                },
                Event::Close(_) if r.depth() < end => return Ok(()),
                _ => {}
            }
        }
        Ok(())
    }

    fn push(&mut self, p: Para) {
        self.letters += p.len();
        if self.paras.len() >= PARAS || self.letters > LETTERS {
            self.lost.insert("The end of a very long document");
            return;
        }
        if p.set.list == List::Numbers {
            self.broken = false;
        } else if p.picture.is_none() && !p.text.is_empty() && p.set.list == List::None {
            self.broken = true;
        }
        self.paras.push(p);
    }

    fn para(&mut self, r: &mut Reader<'_>, cell: Option<Cell>) -> Result<(), Error> {
        let end = r.depth();
        let mut style = self.styles.normal.clone();
        let (mut kind, mut base, mut place) = self.styles.of(&style);
        let mut own = Place::default();
        let mut run = Change::default();
        let mut p: Option<Para> = None;
        let mut set = None;
        let mut size = (0.0, 0.0);
        let (mut in_run, mut in_text, mut looks, mut in_props) = (false, false, false, false);
        let mut breaks = false;
        let first = self.paras.len();
        // The place is known once something of the paragraph is there.
        macro_rules! now {
            () => {{
                let set = *set.get_or_insert_with(|| self.set(kind, self.styles.place.then(place).then(own)));
                p.get_or_insert_with(|| Para { cell, ..Para::new("", self.styles.usual.then(base).look(kind).of(kind), set) })
            }};
        }
        while let Some(event) = r.next()? {
            match event {
                Event::Open(e) => match e.name {
                    "pPr" => in_props = true,
                    "pStyle" if in_props => {
                        style = e.attr("val").unwrap_or_default().into_owned();
                        (kind, base, place) = self.styles.of(&style);
                    }
                    "sectPr" => self.section(r)?,
                    "pPrChange" | "rPrChange" | "instrText" | "delText" => r.skip()?,
                    "rPr" => looks = true,
                    "r" if !in_props => (in_run, run) = (true, Change::default()),
                    "rStyle" if in_run => run = run.then(self.styles.of(&e.attr("val").unwrap_or_default()).1),
                    "t" if in_run => in_text = true,
                    "tab" if in_run && !in_props => {
                        let look = self.styles.usual.then(base).then(run).look(kind).of(kind);
                        now!().push("\t", look);
                    }
                    "br" | "cr" if in_run => {
                        let done = now!().clone();
                        self.push(done.clone());
                        let next = Set { breaks: e.attr("type").as_deref() == Some("page"), list: List::None, ..done.set };
                        // What follows a sign in a list stays as far to the right.
                        let next = Set { level: done.set.level + u8::from(done.set.list != List::None), ..next };
                        breaks |= next.breaks;
                        (p, set) = (None, Some(Set { level: next.level.min(LEVELS), ..next }));
                    }
                    "extent" => size = (e.number::<f32>("cx").unwrap_or(0.0) / EMU, e.number::<f32>("cy").unwrap_or(0.0) / EMU),
                    "anchor" => _ = self.lost.insert("Pictures beside the text"),
                    "blip" => {
                        let Some(picture) = e.attr("r:embed").and_then(|id| self.picture(&id, size)) else {
                            self.lost.insert("Pictures of other kinds");
                            continue;
                        };
                        // A picture has a paragraph of its own.
                        let before = now!().clone();
                        if !before.text.is_empty() {
                            self.push(before.clone());
                        }
                        let own = Set { list: List::None, breaks: before.set.breaks && before.text.is_empty(), kind: Kind::Body, ..before.set };
                        self.push(Para { cell, ..Para::of_picture(picture, own) });
                        (p, set) = (None, Some(Set { breaks: false, ..before.set }));
                    }
                    "wsp" | "chart" | "pict" | "object" | "AlternateContent" | "relIds" => {
                        self.lost.insert("Drawings");
                        r.skip()?;
                    }
                    "oMath" | "oMathPara" => {
                        self.lost.insert("Equations");
                        r.skip()?;
                    }
                    "del" | "moveFrom" if !in_props && !looks => {
                        self.lost.insert("Changes that are not accepted yet");
                        r.skip()?;
                    }
                    "hyperlink" => _ = self.lost.insert("Links"),
                    "fldSimple" | "fldChar" => _ = self.lost.insert("Fields, such as numbers of pages"),
                    "footnoteReference" | "endnoteReference" => _ = self.lost.insert("Footnotes"),
                    "rFonts" if in_run => _ = self.lost.insert("Fonts"),
                    _ if looks && in_run => run.read(&e, &mut self.lost),
                    _ if in_props && !looks => own.read(&e),
                    _ => {}
                },
                Event::Text(t) if in_text => {
                    let look = self.styles.usual.then(base).then(run).look(kind).of(kind);
                    let t = clean(&t.replace(['\n', '\r'], " "));
                    now!().push(&t, look);
                }
                Event::Close(name) => {
                    match name {
                        "pPr" => in_props = false,
                        "rPr" => looks = false,
                        "r" => in_run = false,
                        "t" => in_text = false,
                        _ => {}
                    }
                    if r.depth() < end {
                        break;
                    }
                }
                Event::Text(_) => {}
            }
        }
        // Behind a picture or a break nothing may follow, and then there is no line either.
        if p.is_some() || self.paras.len() == first || breaks && self.paras.last().is_some_and(|l| l.picture.is_none()) {
            let last = now!().clone();
            self.push(last);
        }
        Ok(())
    }

    fn set(&mut self, kind: Kind, place: Place) -> Set {
        let level = place.level.unwrap_or(0);
        let numbers = place.list.filter(|n| *n > 0).and_then(|n| self.lists.get(&n)).map(|l| l.get(usize::from(level)).or(l.last()).copied().unwrap_or(false));
        let list = match numbers {
            Some(true) => List::Numbers,
            Some(false) => List::Bullets,
            None => List::None,
        };
        let goes_on = list == List::Numbers && self.broken && self.last == place.list;
        if list == List::Numbers {
            self.last = place.list;
        }
        let moved = (place.left.unwrap_or(0.0) / 720.0).round().clamp(0.0, f32::from(LEVELS)) as u8;
        Set {
            kind,
            side: place.side.unwrap_or_default(),
            list,
            level: if list == List::None { moved } else { level },
            breaks: place.breaks.unwrap_or(false),
            goes_on,
        }
    }

    fn picture(&mut self, id: &str, (width, height): (f32, f32)) -> Option<Picture> {
        let part = self.pictures.get(id)?.clone();
        let file = match self.kept.get(&part) {
            Some(f) => f.clone(),
            None => {
                let file: Arc<[u8]> = self.package.part(&part).ok()??.into();
                image::dimensions(&file)?;
                self.kept.insert(part, file.clone());
                file
            }
        };
        let (w, h) = image::dimensions(&file)?;
        let good = |v: f32| v.is_finite() && (1.0..5000.0).contains(&v);
        // Without a size it is as large as on a screen with 96 dots in an inch.
        let (width, height) = if good(width) && good(height) { (width, height) } else { (0.75 * w as f32, 0.75 * h as f32) };
        Some(Picture { file, width: width.clamp(1.0, 5000.0), height: height.clamp(1.0, 5000.0) })
    }
}

impl Look {
    /// Headings are bold by themselves, so that is nothing of their letters.
    fn of(self, kind: Kind) -> Self {
        Self { bold: self.bold && !kind.is_bold(), ..self }
    }
}

// ---- Writing ----

fn hex(c: Rgb) -> String {
    format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

fn style_id(kind: Kind) -> &'static str {
    match kind {
        Kind::Body => "Normal",
        Kind::Title => "Title",
        Kind::One => "Heading1",
        Kind::Two => "Heading2",
        Kind::Three => "Heading3",
    }
}

fn styles() -> String {
    let mut s = format!(
        "{HEAD}<w:styles xmlns:w=\"{W}\"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Noto Sans\" w:hAnsi=\"Noto Sans\" w:cs=\"Noto Sans Thai\"/>\
         <w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/><w:lang w:val=\"en-US\" w:bidi=\"th-TH\"/></w:rPr></w:rPrDefault><w:pPrDefault/></w:docDefaults>"
    );
    for kind in Kind::ALL {
        let (above, below) = kind.space();
        let name = match kind {
            Kind::Body => "Normal",
            Kind::Title => "Title",
            Kind::One => "heading 1",
            Kind::Two => "heading 2",
            Kind::Three => "heading 3",
        };
        let id = style_id(kind);
        let (usual, next) = if kind == Kind::Body { (" w:default=\"1\"", "") } else { ("", "<w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/>") };
        let level = [Kind::One, Kind::Two, Kind::Three].iter().position(|k| *k == kind).map_or(String::new(), |l| format!("<w:outlineLvl w:val=\"{l}\"/>"));
        let keep = if kind == Kind::Body { "" } else { "<w:keepNext/>" };
        let bold = if kind.is_bold() { "<w:b/><w:bCs/>" } else { "" };
        let size = (2.0 * kind.size()) as u32;
        _ = write!(
            s,
            "<w:style w:type=\"paragraph\"{usual} w:styleId=\"{id}\"><w:name w:val=\"{name}\"/>{next}<w:qFormat/><w:pPr>{keep}<w:spacing w:before=\"{}\" w:after=\"{}\"/>{level}</w:pPr>\
             <w:rPr>{bold}<w:sz w:val=\"{size}\"/><w:szCs w:val=\"{size}\"/></w:rPr></w:style>",
            20.0 * above,
            20.0 * below
        );
    }
    s + "</w:styles>"
}

/// The lists: the first has bullets, and each other one numbers that start anew.
fn numbering(lists: u32) -> String {
    let mut s = format!("{HEAD}<w:numbering xmlns:w=\"{W}\">");
    for (id, numbers) in [(0, false), (1, true)] {
        _ = write!(s, "<w:abstractNum w:abstractNumId=\"{id}\"><w:multiLevelType w:val=\"multilevel\"/>");
        for level in 0..=LEVELS {
            let (format, text) = match (numbers, level % 3) {
                (false, 0) => ("bullet", "•".to_owned()),
                (false, 1) => ("bullet", "◦".into()),
                (false, _) => ("bullet", "▪".into()),
                (true, 1) => ("lowerLetter", format!("%{}.", level + 1)),
                (true, 2) => ("lowerRoman", format!("%{}.", level + 1)),
                (true, _) => ("decimal", format!("%{}.", level + 1)),
            };
            _ = write!(
                s,
                "<w:lvl w:ilvl=\"{level}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{format}\"/><w:lvlText w:val=\"{text}\"/><w:lvlJc w:val=\"left\"/>\
                 <w:pPr><w:ind w:left=\"{}\" w:hanging=\"360\"/></w:pPr></w:lvl>",
                480 * (u32::from(level) + 1)
            );
        }
        s.push_str("</w:abstractNum>");
    }
    s.push_str("<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>");
    for id in 2..lists + 2 {
        _ = write!(s, "<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"1\"/>");
        for level in 0..=LEVELS {
            _ = write!(s, "<w:lvlOverride w:ilvl=\"{level}\"><w:startOverride w:val=\"1\"/></w:lvlOverride>");
        }
        s.push_str("</w:num>");
    }
    s + "</w:numbering>"
}

/// The ending of a picture for its kind.
fn ending(file: &[u8]) -> &'static str {
    match file {
        [0x89, b'P', ..] => "png",
        [0xff, 0xd8, ..] => "jpeg",
        [b'G', b'I', b'F', ..] => "gif",
        _ => "bmp",
    }
}

#[derive(Default)]
struct Out {
    text: String,
    /// The files of pictures, each once.
    pictures: Vec<Arc<[u8]>>,
    drawn: usize,
    lists: u32,
}

impl Out {
    fn run(&mut self, text: &str, look: &Look) {
        let s = &mut self.text;
        s.push_str("<w:r>");
        if *look != Look::PLAIN {
            s.push_str("<w:rPr>");
            for (on, names) in [(look.bold, "<w:b/><w:bCs/>"), (look.italic, "<w:i/><w:iCs/>"), (look.strike, "<w:strike/>")] {
                s.push_str(if on { names } else { "" });
            }
            if let Some(c) = look.color {
                _ = write!(s, "<w:color w:val=\"{}\"/>", hex(c));
            }
            if let Some(size) = look.size {
                let n = (2.0 * size).round();
                _ = write!(s, "<w:sz w:val=\"{n}\"/><w:szCs w:val=\"{n}\"/>");
            }
            if look.underline {
                s.push_str("<w:u w:val=\"single\"/>");
            }
            if let Some(c) = look.marker {
                _ = write!(s, "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", hex(c));
            }
            s.push_str("</w:rPr>");
        }
        for (i, part) in text.split('\t').enumerate() {
            s.push_str(if i > 0 { "<w:tab/>" } else { "" });
            if !part.is_empty() {
                _ = write!(s, "<w:t xml:space=\"preserve\">{}</w:t>", escape(part));
            }
        }
        s.push_str("</w:r>");
    }

    fn picture(&mut self, p: &Picture) {
        let i = self.pictures.iter().position(|f| Arc::ptr_eq(f, &p.file) || *f == p.file).unwrap_or_else(|| {
            self.pictures.push(p.file.clone());
            self.pictures.len() - 1
        });
        self.drawn += 1;
        let (n, cx, cy) = (self.drawn, (p.width * EMU) as u64, (p.height * EMU) as u64);
        _ = write!(
            self.text,
            "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{n}\" name=\"Picture {n}\"/>\
             <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"{n}\" name=\"Picture {n}\"/><pic:cNvPicPr/>\
             </pic:nvPicPr><pic:blipFill><a:blip r:embed=\"rIdP{i}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/>\
             <a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"
        );
    }

    fn para(&mut self, p: &Para, number: u32) {
        self.text.push_str("<w:p>");
        let set = p.set;
        if set != Set::default() {
            self.text.push_str("<w:pPr>");
            if set.kind != Kind::Body {
                _ = write!(self.text, "<w:pStyle w:val=\"{}\"/>", style_id(set.kind));
            }
            self.text.push_str(if set.breaks { "<w:pageBreakBefore/>" } else { "" });
            if set.list != List::None {
                // The first number of all begins a list.
                if set.list == List::Numbers && (self.lists == 0 || number == 1 && set.level == 0) {
                    self.lists += 1;
                }
                let id = if set.list == List::Bullets { 1 } else { self.lists + 1 };
                _ = write!(self.text, "<w:numPr><w:ilvl w:val=\"{}\"/><w:numId w:val=\"{id}\"/></w:numPr>", set.level.min(LEVELS));
            } else if set.level > 0 {
                _ = write!(self.text, "<w:ind w:left=\"{}\"/>", 720 * u32::from(set.level));
            }
            let side = match set.side {
                Side::Left => "",
                Side::Center => "<w:jc w:val=\"center\"/>",
                Side::Right => "<w:jc w:val=\"right\"/>",
                Side::Both => "<w:jc w:val=\"both\"/>",
            };
            self.text.push_str(side);
            self.text.push_str("</w:pPr>");
        }
        match &p.picture {
            Some(picture) => self.picture(picture),
            None => p.parts(0..p.len()).for_each(|(r, look)| self.run(&p.text[r], &look)),
        }
        self.text.push_str("</w:p>");
    }

    fn table(&mut self, doc: &Doc, first: usize, numbers: &[u32]) -> usize {
        const EDGES: [&str; 6] = ["top", "left", "bottom", "right", "insideH", "insideV"];
        let range = doc.table_range(first);
        let Some(t) = doc.para(first).cell.and_then(|c| doc.tables.get(&c.table)) else { return range.end };
        let room = 20.0 * doc.page.room().0;
        self.text.push_str("<w:tbl><w:tblPr><w:tblW w:w=\"5000\" w:type=\"pct\"/><w:tblBorders>");
        for e in EDGES {
            _ = write!(self.text, "<w:{e} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>");
        }
        self.text.push_str("</w:tblBorders><w:tblLayout w:type=\"fixed\"/></w:tblPr><w:tblGrid>");
        for w in &t.cols {
            _ = write!(self.text, "<w:gridCol w:w=\"{}\"/>", (w * room).round());
        }
        self.text.push_str("</w:tblGrid>");
        let mut last: Option<Cell> = None;
        for i in range.clone() {
            let Some(c) = doc.para(i).cell else { continue };
            if last.is_none_or(|l| l != c) {
                if let Some(l) = last {
                    self.text.push_str(if l.row == c.row { "</w:tc>" } else { "</w:tc></w:tr>" });
                }
                self.text.push_str(if last.is_none_or(|l| l.row != c.row) { "<w:tr>" } else { "" });
                let wide = t.cols.get(usize::from(c.col)).map_or(0.0, |w| (w * room).round());
                _ = write!(self.text, "<w:tc><w:tcPr><w:tcW w:w=\"{wide}\" w:type=\"dxa\"/></w:tcPr>");
                last = Some(c);
            }
            self.para(doc.para(i), numbers[i]);
        }
        self.text.push_str("</w:tc></w:tr></w:tbl>");
        range.end
    }
}

pub fn write(doc: &Doc) -> Result<Vec<u8>, Error> {
    let mut o = Out::default();
    let numbers = doc.numbers();
    let mut i = 0;
    while i < doc.paras.len() {
        if doc.para(i).cell.is_some() {
            i = o.table(doc, i, &numbers).max(i + 1);
            continue;
        }
        o.para(doc.para(i), numbers[i]);
        i += 1;
    }
    let p = doc.page;
    let twips = |v: f32| (20.0 * v).round();
    let [l, t, r, b] = p.margins.map(twips);
    let turned = if p.width > p.height { " w:orient=\"landscape\"" } else { "" };
    let document = format!(
        "{HEAD}<w:document xmlns:w=\"{W}\" xmlns:r=\"{REL}\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><w:body>{}\
         <w:sectPr><w:pgSz w:w=\"{}\" w:h=\"{}\"{turned}/><w:pgMar w:top=\"{t}\" w:right=\"{r}\" w:bottom=\"{b}\" w:left=\"{l}\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/>\
         </w:sectPr></w:body></w:document>",
        o.text,
        twips(p.width),
        twips(p.height)
    );
    let media: Vec<String> = o.pictures.iter().enumerate().map(|(i, f)| format!("media/image{}.{}", i + 1, ending(f))).collect();
    let mut links = vec![("rId1".to_owned(), "styles", "styles.xml".to_owned()), ("rId2".into(), "numbering", "numbering.xml".into())];
    links.extend(media.iter().enumerate().map(|(i, m)| (format!("rIdP{i}"), "image", m.clone())));
    let kinds = [
        ("rels", "application/vnd.openxmlformats-package.relationships+xml"),
        ("xml", "application/xml"),
        ("png", "image/png"),
        ("jpeg", "image/jpeg"),
        ("gif", "image/gif"),
        ("bmp", "image/bmp"),
    ];
    const TYPE: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.";
    let types = [("document", "document"), ("styles", "styles"), ("numbering", "numbering")]
        .map(|(part, kind)| (format!("/word/{part}.xml"), format!("{TYPE}{kind}{}+xml", if part == "document" { ".main" } else { "" })));
    let types: Vec<(String, &str)> = types.iter().map(|(p, t)| (p.clone(), t.as_str())).collect();
    let mut parts = vec![
        types_part(&kinds, &types),
        relations_part("", &[("rId1".into(), "officeDocument", "word/document.xml".into())]),
        ("word/document.xml".to_owned(), document.into_bytes()),
        relations_part("word/document.xml", &links),
        ("word/styles.xml".to_owned(), styles().into_bytes()),
        ("word/numbering.xml".to_owned(), numbering(o.lists).into_bytes()),
    ];
    parts.extend(media.iter().zip(&o.pictures).map(|(name, f)| (format!("word/{name}"), f.to_vec())));
    ooxml::write(&parts)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::doc::pos;

    /// A document with some of everything.
    pub fn sample() -> Doc {
        let mut d = Doc::of_text("Report\nเรื่อง สำคัญ & <new>\nfirst\nsecond\ninner\ndot\nright\n\npage two");
        d.arrange(0, 0, &|s| (s.kind, s.side) = (Kind::Title, Side::Center));
        d.arrange(1, 1, &|s| s.kind = Kind::One);
        d.arrange(2, 4, &|s| s.list = List::Numbers);
        d.arrange(4, 4, &|s| s.level = 1);
        d.arrange(5, 5, &|s| s.list = List::Bullets);
        d.arrange(6, 6, &|s| (s.side, s.level) = (Side::Right, 2));
        d.arrange(8, 8, &|s| (s.breaks, s.side) = (true, Side::Both));
        d.restyle(pos(1, 0), pos(1, 6), &|l| (l.italic, l.underline, l.color) = (true, true, Some([200, 30, 10])));
        d.restyle(pos(2, 1), pos(3, 2), &|l| (l.bold, l.strike, l.size, l.marker) = (true, true, Some(17.5), Some([255, 240, 160])));
        let t = d.put_table(pos(7, 0), 2, 3).expect("a table");
        d.insert(t, "a\ttab\nb", Look { bold: true, ..Look::PLAIN });
        let picture = Picture { file: image::encode_png(4, 2, &[0xff8800; 8]).into(), width: 60.0, height: 30.0 };
        let end = d.end();
        d.put_picture(end, picture.clone());
        d.put_picture(pos(0, 6), picture);
        d.page = Page { width: 841.9, height: 595.3, margins: [50.0, 60.0, 70.0, 80.0] };
        assert!(d.is_whole());
        d
    }

    #[test]
    fn a_document_comes_back() {
        let d = sample();
        let (back, lost) = open(&write(&d).expect("a file")).expect("it opens");
        assert_eq!(lost, Lost::new());
        for (a, b) in back.paras.iter().zip(&d.paras) {
            assert_eq!(a, b);
        }
        assert_eq!((back.paras.len(), back.page), (d.paras.len(), d.page));
        let (a, b) = (back.tables.values().next().expect("a table"), d.tables.values().next().expect("a table"));
        assert!(a.rows == b.rows && a.cols.iter().zip(&b.cols).all(|(a, b)| (a - b).abs() < 0.001));
    }

    fn file(body: &str, styles: &str) -> Vec<u8> {
        let main = format!("<w:document xmlns:w=\"{W}\"><w:body>{body}</w:body></w:document>");
        let styles = format!("<w:styles xmlns:w=\"{W}\">{styles}</w:styles>");
        ooxml::write(&[
            relations_part("", &[("a".into(), "officeDocument", "d.xml".into())]),
            relations_part("d.xml", &[("s".into(), "styles", "s.xml".into())]),
            ("d.xml".into(), main.into_bytes()),
            ("s.xml".into(), styles.into_bytes()),
        ])
        .expect("a file")
    }

    #[test]
    fn styles_build_on_each_other() {
        let styles = "<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val=\"24\"/></w:rPr></w:rPrDefault></w:docDefaults>\
            <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"N\"><w:name w:val=\"Normal\"/></w:style>\
            <w:style w:type=\"paragraph\" w:styleId=\"H\"><w:name w:val=\"heading 2\"/><w:basedOn w:val=\"N\"/><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:rPr><w:b/><w:color w:val=\"112233\"/></w:rPr></w:style>\
            <w:style w:type=\"paragraph\" w:styleId=\"X\"><w:name w:val=\"mine\"/><w:basedOn w:val=\"H\"/><w:rPr><w:i/></w:rPr></w:style>\
            <w:style w:type=\"paragraph\" w:styleId=\"L\"><w:basedOn w:val=\"L\"/></w:style>";
        let body = "<w:p><w:r><w:t>plain</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val=\"X\"/></w:pPr><w:r><w:rPr><w:b w:val=\"0\"/><w:sz w:val=\"28\"/></w:rPr><w:t>head</w:t></w:r></w:p>\
            <w:p><w:pPr><w:pStyle w:val=\"L\"/></w:pPr><w:hyperlink><w:r><w:t>li</w:t></w:r><w:r><w:t>nk</w:t></w:r></w:hyperlink><w:del><w:r><w:delText>gone</w:delText></w:r></w:del></w:p>";
        let (d, lost) = open(&file(body, styles)).expect("it opens");
        assert_eq!(d.text(pos(0, 0), d.end()), "plain\nhead\nlink");
        assert_eq!((d.para(0).set.kind, d.para(0).look_at(1).size), (Kind::Body, Some(12.0)));
        let head = d.para(1);
        assert_eq!((head.set.kind, head.set.side), (Kind::Two, Side::Center));
        assert_eq!(head.look_at(1), Look { italic: true, color: Some([0x11, 0x22, 0x33]), ..Look::PLAIN }, "14 points are the size of the heading");
        assert!(lost.contains("Links") && lost.contains("Changes that are not accepted yet") && lost.len() == 2);
    }

    #[test]
    fn breaks_and_uneven_tables_are_read() {
        let cell = |t: &str| format!("<w:tc><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:tc>");
        let body = format!(
            "<w:p><w:r><w:t>a</w:t><w:br/><w:t>b</w:t><w:br w:type=\"page\"/><w:t>c</w:t></w:r></w:p><w:tbl><w:tr>{}<w:tc><w:tcPr><w:gridSpan w:val=\"2\"/></w:tcPr><w:p/>\
             <w:tbl><w:tr>{}</w:tr></w:tbl></w:tc></w:tr><w:tr>{}</w:tr></w:tbl>",
            cell("1"),
            cell("in"),
            cell("2")
        );
        let (d, lost) = open(&file(&body, "")).expect("it opens");
        assert!(d.is_whole(), "{d:?}");
        assert_eq!(d.text(pos(0, 0), d.end()), "a\nb\nc\n1\t\nin\t\n2\t\t\n");
        assert!(d.para(2).set.breaks && lost.contains("Merged cells") && lost.contains("Tables in cells"));
        let t = d.tables.values().next().expect("a table");
        assert_eq!((t.rows, t.cols.len()), (2, 3));
    }

    #[test]
    fn numbers_go_on_or_start_anew() {
        let mut d = Doc::of_text("a\nb\ntext\nc\ntext\nd");
        for i in [0, 1, 3, 5] {
            d.arrange(i, i, &|s| (s.list, s.goes_on) = (List::Numbers, i == 3));
        }
        assert_eq!(d.numbers(), [1, 2, 0, 3, 0, 1]);
        let (back, _) = open(&write(&d).expect("a file")).expect("it opens");
        assert_eq!(back.numbers(), d.numbers());
    }

    #[test]
    fn damaged_files_are_refused_or_read() {
        let file = write(&sample()).expect("a file");
        for i in (0..file.len()).step_by(23) {
            let mut bad = file.clone();
            bad[i] ^= 0x55;
            _ = open(&bad);
            _ = open(&file[..i]);
        }
        let p = Package::open(&file).expect("it opens");
        let parts: Vec<(String, Vec<u8>)> = p.names().map(|n| (n.to_owned(), p.part(n).expect("a part").unwrap_or_default())).collect();
        for i in 0..parts.len() {
            for at in (0..parts[i].1.len()).step_by(31) {
                let mut bad = parts.clone();
                bad[i].1[at] = b'9';
                if let Ok((d, _)) = open(&ooxml::write(&bad).expect("a file")) {
                    assert!(d.is_whole(), "{} at {at}", parts[i].0);
                }
            }
        }
    }
}
