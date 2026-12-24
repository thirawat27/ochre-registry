//! Books in the format .xlsx.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;
use std::sync::Arc;

use ooxml::xml::{Element, Event, Reader, escape};
use ooxml::{Error, HEAD, Package, REL, relations_part, types_part};

use crate::book::{Align, Book, CELLS, Cell, Chart, ChartKind, Formula, HEIGHTS, Input, SHEETS, Sheet, Style, WIDTHS};
use crate::calc::Calc;
use crate::chart;
use crate::format::{self, Format, Kind, Speaks};
use crate::formula::{self, Expr};
use crate::place::{Area, COLUMNS, Place, ROWS, at};
use crate::value::{Fault, Value};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
/// Points on the screen for a digit of a column and for a point of a row.
const DIGIT: f32 = 8.4;
const POINT: f32 = 1.733;
/// How long all formulas of a file together may be, those included that share one text.
const FORMULAS: usize = 64 << 20;

/// What a file has that this program does not keep when it saves.
pub type Lost = BTreeSet<&'static str>;

#[derive(Default)]
struct Styles {
    all: Vec<Style>,
}

fn rgb(text: &str) -> Option<[u8; 3]> {
    let t = text.get(text.len().checked_sub(6)?..)?;
    let n = u32::from_str_radix(t, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// The first colors that files can name by a number.
const NAMED: [u32; 8] = [0x00_0000, 0xff_ffff, 0xff_0000, 0x00_ff00, 0x00_00ff, 0xff_ff00, 0xff_00ff, 0x00_ffff];

fn color(e: &Element, theme: &[[u8; 3]]) -> Option<[u8; 3]> {
    if let Some(t) = e.attr("rgb") {
        return rgb(&t);
    }
    if let Some(i) = e.number::<usize>("indexed") {
        return NAMED.get(if i < 16 { i % 8 } else { return None }).map(|n| [(n >> 16) as u8, (n >> 8) as u8, *n as u8]);
    }
    let base = *theme.get(e.number::<usize>("theme")?)?;
    let tint = e.number::<f32>("tint").filter(|t| t.is_finite()).unwrap_or(0.0).clamp(-1.0, 1.0);
    Some(base.map(|c| if tint < 0.0 { f32::from(c) * (1.0 + tint) } else { f32::from(c) + (255.0 - f32::from(c)) * tint } as u8))
}

/// The colors of the theme in the order in which they are named.
fn theme(text: &str) -> Result<Vec<[u8; 3]>, Error> {
    let mut r = Reader::new(text);
    let (mut all, mut inside) = (Vec::new(), false);
    while let Some(e) = r.next()? {
        match e {
            Event::Open(e) if e.name == "clrScheme" => inside = true,
            Event::Close("clrScheme") => break,
            Event::Open(e) if inside && matches!(e.name, "srgbClr" | "sysClr") => {
                all.push(e.attr("lastClr").or(e.attr("val")).and_then(|t| rgb(&t)).unwrap_or([0; 3]));
            }
            _ => {}
        }
    }
    // Light and dark change places in the names.
    if all.len() >= 4 {
        all.swap(0, 1);
        all.swap(2, 3);
    }
    Ok(all)
}

fn built_in(id: u32) -> Format {
    let f = Format::new;
    match id {
        1 => f(Kind::Fixed, 0),
        2 => f(Kind::Fixed, 2),
        3 | 5 | 6 | 37 | 38 | 41 | 42 => f(Kind::Number, 0),
        4 | 7 | 8 | 39 | 40 | 43 | 44 => f(Kind::Number, 2),
        9 => f(Kind::Percent, 0),
        10 => f(Kind::Percent, 2),
        14 | 16 | 17 | 27..=31 | 34..=36 | 50..=58 => f(Kind::Date, 0),
        15 => f(Kind::LongDate, 0),
        18..=21 | 32 | 33 | 45..=47 => f(Kind::Time, 0),
        22 => f(Kind::DateTime, 0),
        49 => f(Kind::Text, 0),
        _ => Format::default(),
    }
}

impl Styles {
    fn read(text: &str, theme: &[[u8; 3]]) -> Result<Self, Error> {
        let mut r = Reader::new(text);
        let mut codes: HashMap<u32, Format> = HashMap::new();
        let (mut fonts, mut fills): (Vec<Style>, Vec<Option<[u8; 3]>>) = (Vec::new(), Vec::new());
        let mut part = "";
        let mut out = Self::default();
        while let Some(e) = r.next()? {
            let e = match e {
                Event::Open(e) => e,
                Event::Close(name) => {
                    if name == part {
                        part = "";
                    }
                    continue;
                }
                Event::Text(_) => continue,
            };
            match (part, e.name) {
                (_, "numFmt") if part != "dxfs" => {
                    if let (Some(id), Some(code)) = (e.number("numFmtId"), e.attr("formatCode")) {
                        codes.insert(id, Format::of_code(&code));
                    }
                }
                ("", name @ ("fonts" | "fills" | "cellXfs" | "dxfs" | "cellStyleXfs" | "borders")) => part = name,
                ("fonts", "font") => fonts.push(Style::default()),
                ("fonts", name) => {
                    if let Some(f) = fonts.last_mut() {
                        match name {
                            "b" => f.bold = e.is_on(),
                            "i" => f.italic = e.is_on(),
                            "u" => f.underline = e.attr("val").is_none_or(|v| v != "none"),
                            // The usual black is no color of its own.
                            "color" => f.color = color(&e, theme).filter(|c| *c != [0; 3]),
                            _ => {}
                        }
                    }
                }
                ("fills", "fill") => fills.push(None),
                ("fills", "fgColor") => {
                    if let Some(f) = fills.last_mut() {
                        *f = color(&e, theme);
                    }
                }
                ("fills", "patternFill") if e.attr("patternType").is_some_and(|t| t == "none" || t == "gray125") => r.skip()?,
                ("cellXfs", "xf") => {
                    let font = e.number::<usize>("fontId").and_then(|i| fonts.get(i)).copied().unwrap_or_default();
                    let id = e.number("numFmtId").unwrap_or(0);
                    out.all.push(Style {
                        format: codes.get(&id).copied().unwrap_or_else(|| built_in(id)),
                        fill: e.number::<usize>("fillId").and_then(|i| fills.get(i)).copied().flatten(),
                        ..font
                    });
                }
                ("cellXfs", "alignment") => {
                    if let Some(s) = out.all.last_mut() {
                        s.align = match e.attr("horizontal").as_deref() {
                            Some("left") => Align::Left,
                            Some("center" | "centerContinuous") => Align::Center,
                            Some("right") => Align::Right,
                            _ => Align::Auto,
                        };
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }

    fn get(&self, i: Option<usize>) -> Style {
        i.and_then(|i| self.all.get(i)).copied().unwrap_or_default()
    }
}

fn shared_texts(text: &str) -> Result<Vec<Arc<str>>, Error> {
    let mut r = Reader::new(text);
    let mut all: Vec<Arc<str>> = Vec::new();
    while let Some(e) = r.next()? {
        if matches!(&e, Event::Open(e) if e.name == "si") {
            all.push(rich(&mut r)?.into());
        }
    }
    Ok(all)
}

/// The text of what was opened, without its looks and without hints for reading it aloud.
fn rich(r: &mut Reader) -> Result<String, Error> {
    let depth = r.depth();
    let mut out = String::new();
    while r.depth() >= depth {
        match r.next()? {
            Some(Event::Open(e)) if e.name == "t" => out.push_str(&r.text()?),
            Some(Event::Open(e)) if e.name == "rPh" => r.skip()?,
            None => break,
            _ => {}
        }
    }
    // A sign that XML does not allow is written as `_x000D_`.
    Ok(if out.contains("_x000") { out.replace("_x000D_", "").replace("_x000A_", "\n") } else { out })
}

struct Loader<'a> {
    book: Book,
    styles: Styles,
    texts: Vec<Arc<str>>,
    lost: Lost,
    from_1904: bool,
    left: usize,
    package: &'a Package<'a>,
    speaks: Speaks,
}

/// Opens a file. `untitled` is the name for a sheet that has none.
pub fn open(file: &[u8], untitled: &str, speaks: Speaks) -> Result<(Book, Lost), Error> {
    let package = Package::open(file)?;
    let main = package.main()?;
    let relations = package.relations(&main)?;
    let target = |kind: &str| relations.iter().find(|r| r.kind == kind).map(|r| r.target.as_str());
    let text = |kind: &str| target(kind).map_or(Ok(None), |t| package.text(t));
    let theme = text("theme")?.map(|t| theme(&t)).transpose()?.unwrap_or_default();
    let mut l = Loader {
        book: Book::empty(),
        styles: text("styles")?.map(|t| Styles::read(&t, &theme)).transpose()?.unwrap_or_default(),
        texts: text("sharedStrings")?.map(|t| shared_texts(&t)).transpose()?.unwrap_or_default(),
        lost: Lost::new(),
        from_1904: false,
        left: FORMULAS,
        package: &package,
        speaks,
    };
    let workbook = package.text(&main)?.ok_or(Error::Missing("workbook"))?;
    let mut r = Reader::new(&workbook);
    let mut parts = Vec::new();
    while let Some(e) = r.next()? {
        let Event::Open(e) = e else { continue };
        match e.name {
            "workbookPr" => l.from_1904 = e.attr("date1904").is_some_and(|v| v == "1" || v == "true"),
            "definedName" => _ = l.lost.insert("Names of cells"),
            "sheet" => {
                let Some(part) = e.attr("r:id").and_then(|id| relations.iter().find(|r| r.id == id)) else { continue };
                if part.kind != "worksheet" {
                    l.lost.insert("Sheets of another kind");
                    continue;
                }
                if parts.len() == SHEETS {
                    l.lost.insert("Sheets beyond the first 255");
                    break;
                }
                if e.attr("state").is_some_and(|s| s != "visible") {
                    l.lost.insert("Hidden sheets are shown");
                }
                let name = e.attr("name").filter(|n| !n.trim().is_empty()).map_or(untitled.to_owned(), |n| n.into_owned());
                let id = l.book.add(&name, usize::MAX);
                parts.push((id, part.target.clone()));
            }
            _ => {}
        }
    }
    for name in package.names() {
        let name = name.to_ascii_lowercase();
        for (part, what) in [("vbaproject", "Macros"), ("/pivottables/", "Pivot tables"), ("/comments", "Comments"), ("/media/", "Pictures")] {
            if name.contains(part) {
                l.lost.insert(what);
            }
        }
    }
    for (i, (id, part)) in parts.iter().enumerate() {
        // The sheet is worked on alone, so that nothing of it is copied.
        let mut sheet = Sheet::new(*id, &l.book.sheets[i].name);
        l.sheet(&mut sheet, part)?;
        *l.book.sheet(i) = sheet;
    }
    if l.book.sheets.is_empty() { Err(Error::Missing("sheet")) } else { Ok((l.book, l.lost)) }
}

impl Loader<'_> {
    fn sheet(&mut self, sheet: &mut Sheet, part: &str) -> Result<(), Error> {
        let text = self.package.text(part)?.ok_or(Error::Missing("sheet"))?;
        let others = self.book.count();
        let mut r = Reader::new(&text);
        let (mut row, mut col) = (0u32, 0u32);
        let mut shared: HashMap<u32, (Place, Expr, usize)> = HashMap::new();
        let mut columns_left = COLUMNS * 4;
        while let Some(e) = r.next()? {
            let Event::Open(e) = e else { continue };
            match e.name {
                "col" => {
                    let (from, to) = (e.number::<u32>("min").unwrap_or(1).max(1) - 1, e.number::<u32>("max").unwrap_or(1).min(COLUMNS));
                    let width = e.number::<f32>("width").filter(|w| w.is_finite()).map(|w| (w * DIGIT).clamp(WIDTHS.0, WIDTHS.1));
                    let style = e.number("style").map(|i| self.styles.get(Some(i))).filter(|s| *s != Style::default());
                    if (from, to) == (0, COLUMNS) && style.is_some() {
                        sheet.base = style.unwrap_or_default();
                    }
                    for c in from..to {
                        if columns_left == 0 {
                            break;
                        }
                        columns_left -= 1;
                        if let Some(w) = width.filter(|w| (w - crate::book::WIDTH).abs() > 0.5) {
                            sheet.widths.insert(c, w);
                        }
                        if let Some(s) = style.filter(|s| *s != sheet.base) {
                            sheet.columns.insert(c, s);
                        }
                    }
                }
                "row" => {
                    row = e.number::<u32>("r").map_or(row, |n| n.saturating_sub(1));
                    col = 0;
                    if row >= ROWS {
                        break;
                    }
                    if let Some(h) = e.number::<f32>("ht").filter(|h| h.is_finite() && e.attr("customHeight").is_some_and(|v| v == "1" || v == "true")) {
                        sheet.heights.insert(row, (h * POINT).clamp(HEIGHTS.0, HEIGHTS.1));
                    }
                    if e.attr("customFormat").is_some_and(|v| v == "1" || v == "true") {
                        sheet.rows.insert(row, self.styles.get(e.number("s")));
                    }
                    // The next row without a number is the one below.
                    row += 1;
                }
                "c" => {
                    let p = e.attr("r").and_then(|t| Place::parse(&t)).unwrap_or(at(row.saturating_sub(1), col));
                    col = p.col + 1;
                    let style = self.styles.get(e.number("s"));
                    let kind = e.attr("t").unwrap_or_default().into_owned();
                    let input = self.cell(&mut r, p, &kind, &style, &mut shared)?;
                    if p.col >= COLUMNS {
                        continue;
                    }
                    if others + sheet.count() >= CELLS {
                        self.lost.insert("Cells beyond the first million");
                        break;
                    }
                    sheet.put(p, Cell { input, style });
                }
                "mergeCell" => _ = self.lost.insert("Merged cells"),
                "conditionalFormatting" => _ = self.lost.insert("Looks with a condition"),
                "dataValidation" => _ = self.lost.insert("Rules for what can be typed"),
                "hyperlink" => _ = self.lost.insert("Links"),
                "autoFilter" => _ = self.lost.insert("Filters"),
                "pane" => _ = self.lost.insert("Rows and columns that stay in place"),
                "drawing" => {
                    if let Some(id) = e.attr("r:id") {
                        self.drawing(sheet, part, &id)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn cell(&mut self, r: &mut Reader, p: Place, kind: &str, style: &Style, shared: &mut HashMap<u32, (Place, Expr, usize)>) -> Result<Input, Error> {
        let depth = r.depth();
        let (mut value, mut formula) = (None, None);
        while r.depth() >= depth {
            match r.next()? {
                Some(Event::Open(e)) if e.name == "v" => value = Some(r.text()?),
                Some(Event::Open(e)) if e.name == "is" => value = Some(rich(r)?),
                Some(Event::Open(e)) if e.name == "f" => {
                    let id = e.number::<u32>("si").filter(|_| e.attr("t").is_some_and(|t| t == "shared"));
                    formula = Some((id, r.text()?));
                }
                None => break,
                _ => {}
            }
        }
        let value = value.map(|t| match kind {
            "s" => t.trim().parse::<usize>().ok().and_then(|i| self.texts.get(i)).map_or(Value::Empty, |t| Value::Text(t.clone())),
            "str" | "inlineStr" => t.into(),
            "b" => Value::Truth(t.trim() == "1" || t.trim() == "true"),
            "e" => Fault::parse(t.trim()).unwrap_or(Fault::Value).into(),
            "d" => format::read(&t, self.speaks).0,
            _ => match t.trim().parse::<f64>() {
                Ok(n) if self.from_1904 && style.format.kind.is_date() && style.format.kind != Kind::Time => (n + 1462.0).into(),
                Ok(n) => n.into(),
                Err(_) => t.into(),
            },
        });
        let Some((id, text)) = formula else {
            return Ok(match value {
                None | Some(Value::Empty) => Input::Empty,
                Some(v) => Input::Value(v),
            });
        };
        if text.is_empty() {
            // It shares the formula of another cell.
            let Some((from, e, size)) = id.and_then(|id| shared.get(&id)) else { return Ok(value.map_or(Input::Empty, Input::Value)) };
            if *size > self.left {
                self.lost.insert("Some formulas, of which only the values were kept");
                return Ok(value.map_or(Input::Empty, Input::Value));
            }
            self.left -= size;
            let e = e.copied(i64::from(p.row) - i64::from(from.row), i64::from(p.col) - i64::from(from.col));
            return Ok(Input::Formula(Arc::new(Formula { text: String::new(), expr: Some(e), cached: value })));
        }
        let expr = formula::parse(&text, &self.book).ok();
        if let (Some(id), Some(e)) = (id, &expr) {
            shared.insert(id, (p, e.clone(), text.len()));
        }
        Ok(Input::Formula(Arc::new(Formula { text, expr, cached: Some(value.unwrap_or(Fault::Name.into())) })))
    }

    /// The charts of a sheet. Other drawings are named as lost.
    fn drawing(&mut self, sheet: &mut Sheet, part: &str, id: &str) -> Result<(), Error> {
        let Some(part) = self.package.relations(part)?.into_iter().find(|r| r.id == id).map(|r| r.target) else { return Ok(()) };
        let Some(text) = self.package.text(&part)? else { return Ok(()) };
        let relations = self.package.relations(&part)?;
        let mut r = Reader::new(&text);
        let (mut from, mut to, mut size) = ([0.0f32; 2], None, None);
        while let Some(e) = r.next()? {
            let Event::Open(e) = e else { continue };
            match e.name {
                "twoCellAnchor" | "oneCellAnchor" | "absoluteAnchor" => (from, to, size) = ([0.0; 2], None, None),
                "from" => from = corner(&mut r, sheet)?,
                "to" => to = Some(corner(&mut r, sheet)?),
                "ext" if size.is_none() && to.is_none() => size = Some([e.number("cx").unwrap_or(0.0) / EMU, e.number("cy").unwrap_or(0.0) / EMU]),
                "pic" | "sp" | "cxnSp" => {
                    self.lost.insert("Pictures");
                }
                "chart" => {
                    let Some(chart) = e.attr("r:id").and_then(|id| relations.iter().find(|r| r.id == id)) else { continue };
                    let size = to.map(|t| [t[0] - from[0], t[1] - from[1]]).or(size).unwrap_or([0.0; 2]);
                    let rect = [from[0], from[1], size[0].clamp(160.0, 2000.0), size[1].clamp(120.0, 2000.0)];
                    match self.package.text(&chart.target)?.map(|t| self.chart(&t, sheet.id, rect)).transpose()?.flatten() {
                        Some(c) if sheet.charts.len() < 100 => sheet.charts.push(c),
                        _ => _ = self.lost.insert("Some charts"),
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn chart(&mut self, text: &str, sheet: u32, rect: [f32; 4]) -> Result<Option<Chart>, Error> {
        let mut r = Reader::new(text);
        let (mut kind, mut area, mut title, mut in_title, mut foreign) = (None, None::<Area>, String::new(), 0, false);
        while let Some(e) = r.next()? {
            match e {
                Event::Open(e) => match e.name {
                    "barChart" | "bar3DChart" => kind = kind.or(Some(ChartKind::Bar)),
                    "lineChart" | "line3DChart" => kind = kind.or(Some(ChartKind::Line)),
                    "pieChart" | "pie3DChart" | "doughnutChart" => kind = kind.or(Some(ChartKind::Pie)),
                    "title" => in_title += 1,
                    // Titles of the axes come later.
                    "plotArea" => in_title = 10,
                    "t" if in_title == 1 => title.push_str(&r.text()?),
                    "f" => {
                        let f = r.text()?;
                        for (_, s, a) in formula::references(&f, &self.book) {
                            foreign |= s.is_some_and(|s| s != sheet);
                            area = Some(area.map_or(a, |b| b.with(&a)));
                        }
                    }
                    _ => {}
                },
                Event::Close("title") if in_title == 1 => in_title = 2,
                _ => {}
            }
        }
        let title = title.chars().take(200).collect();
        Ok(kind.zip(area).filter(|_| !foreign).map(|(kind, area)| Chart { kind, area, title, rect }))
    }
}

/// Units of a drawing for a point on the screen.
const EMU: f32 = 9525.0;

/// The place of `<from>` or `<to>` on the sheet.
fn corner(r: &mut Reader, sheet: &Sheet) -> Result<[f32; 2], Error> {
    let depth = r.depth();
    let mut all = [0.0f64; 4];
    while r.depth() >= depth {
        match r.next()? {
            Some(Event::Open(e)) => {
                if let Some(i) = ["col", "colOff", "row", "rowOff"].iter().position(|n| *n == e.name) {
                    all[i] = r.text()?.trim().parse::<f64>().unwrap_or(0.0).max(0.0);
                }
            }
            None => break,
            _ => {}
        }
    }
    let (x, y) = (sheet.left(all[0].min(16_000.0) as u32), sheet.top(all[2].min(1e6) as u32));
    Ok([(x + all[1] / f64::from(EMU)) as f32, (y + all[3] / f64::from(EMU)) as f32])
}

// ---- Writing ----

/// The looks of a book, each once.
struct Looks {
    all: Vec<Style>,
    ids: HashMap<Style, usize>,
}

impl Looks {
    fn id(&mut self, s: Style) -> usize {
        *self.ids.entry(s).or_insert_with(|| {
            self.all.push(s);
            self.all.len() - 1
        })
    }

    fn part(&self) -> String {
        let (mut fonts, mut fills, mut codes) = (vec![(false, false, false, None)], vec![None], Vec::<String>::new());
        fn place<T: PartialEq>(all: &mut Vec<T>, v: T) -> usize {
            all.iter().position(|x| *x == v).unwrap_or_else(|| {
                all.push(v);
                all.len() - 1
            })
        }
        let mut cells = String::new();
        for s in &self.all {
            let font = place(&mut fonts, (s.bold, s.italic, s.underline, s.color));
            let fill = place(&mut fills, s.fill);
            // The second fill is always a pattern, so all others are one further.
            let fill = if fill == 0 { 0 } else { fill + 1 };
            let code = match s.format.kind {
                Kind::General => 0,
                Kind::Text => 49,
                _ => 164 + place(&mut codes, s.format.code()),
            };
            _ = write!(
                cells,
                "<xf numFmtId=\"{code}\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\" applyFont=\"1\" applyFill=\"1\""
            );
            let align = match s.align {
                Align::Auto => "",
                Align::Left => "left",
                Align::Center => "center",
                Align::Right => "right",
            };
            _ = if align.is_empty() { write!(cells, "/>") } else { write!(cells, " applyAlignment=\"1\"><alignment horizontal=\"{align}\"/></xf>") };
        }
        let hex = |c: [u8; 3]| format!("FF{:02X}{:02X}{:02X}", c[0], c[1], c[2]);
        let mut out = format!("{HEAD}<styleSheet xmlns=\"{MAIN}\">");
        if !codes.is_empty() {
            _ = write!(out, "<numFmts count=\"{}\">", codes.len());
            for (i, c) in codes.iter().enumerate() {
                _ = write!(out, "<numFmt numFmtId=\"{}\" formatCode=\"{}\"/>", 164 + i, escape(c));
            }
            out.push_str("</numFmts>");
        }
        _ = write!(out, "<fonts count=\"{}\">", fonts.len());
        for (b, i, u, c) in &fonts {
            out.push_str("<font>");
            for (on, tag) in [(b, "<b/>"), (i, "<i/>"), (u, "<u/>")] {
                out.push_str(if *on { tag } else { "" });
            }
            out.push_str("<sz val=\"11\"/>");
            if let Some(c) = c {
                _ = write!(out, "<color rgb=\"{}\"/>", hex(*c));
            }
            out.push_str("<name val=\"Calibri\"/><family val=\"2\"/></font>");
        }
        _ = write!(
            out,
            "</fonts><fills count=\"{}\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill>",
            fills.len() + 1
        );
        for c in fills.iter().flatten() {
            _ = write!(out, "<fill><patternFill patternType=\"solid\"><fgColor rgb=\"{}\"/><bgColor indexed=\"64\"/></patternFill></fill>", hex(*c));
        }
        _ = write!(
            out,
            "</fills><borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>\
             <cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>\
             <cellXfs count=\"{}\">{cells}</cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>",
            self.all.len()
        );
        out
    }
}

/// Writes a book with the values that were calculated for it.
pub fn write(book: &Book, calc: &Calc) -> Result<Vec<u8>, Error> {
    let mut looks = Looks { all: Vec::new(), ids: HashMap::new() };
    looks.id(Style::default());
    let (mut texts, mut text_ids, mut uses): (Vec<Arc<str>>, HashMap<Arc<str>, usize>, usize) = (Vec::new(), HashMap::new(), 0);
    let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
    let mut types: Vec<(String, &str)> = Vec::new();
    let (mut charts, mut drawings) = (0, 0);
    let mut sheets = String::new();
    let mut links = Vec::new();
    for (i, sheet) in book.sheets.iter().enumerate() {
        let n = i + 1;
        let mut out = format!("{HEAD}<worksheet xmlns=\"{MAIN}\" xmlns:r=\"{REL}\"><dimension ref=\"{}\"/>", sheet.used().name());
        out.push_str(if i == 0 { "<sheetViews><sheetView tabSelected=\"1\" workbookViewId=\"0\"/></sheetViews>" } else { "" });
        out.push_str("<sheetFormatPr defaultRowHeight=\"15\"/>");
        columns(&mut out, sheet, &mut looks);
        out.push_str("<sheetData>");
        let mut cells: Vec<(Place, &Cell)> = sheet.cells(Area::all()).collect();
        cells.sort_unstable_by_key(|(p, _)| *p);
        let rows: BTreeSet<u32> = cells.iter().map(|(p, _)| p.row).chain(sheet.heights.keys().copied()).chain(sheet.rows.keys().copied()).collect();
        let mut rest = cells.as_slice();
        for row in rows {
            _ = write!(out, "<row r=\"{}\"", row + 1);
            if let Some(s) = sheet.rows.get(&row) {
                _ = write!(out, " s=\"{}\" customFormat=\"1\"", looks.id(*s));
            }
            if let Some(h) = sheet.heights.get(&row) {
                _ = write!(out, " ht=\"{:.2}\" customHeight=\"1\"", h / POINT);
            }
            out.push('>');
            let here = rest.partition_point(|(p, _)| p.row == row);
            for (p, c) in &rest[..here] {
                _ = write!(out, "<c r=\"{}\"", p.name());
                let style = looks.id(c.style);
                if style > 0 {
                    _ = write!(out, " s=\"{style}\"");
                }
                if c.input.is_empty() {
                    out.push_str("/>");
                    continue;
                }
                let formula = match &c.input {
                    Input::Formula(f) => {
                        Some(f.expr.as_ref().filter(|_| f.is_calculated() || f.text.is_empty()).map_or_else(|| f.text.clone(), |e| e.text(book, true)))
                    }
                    _ => None,
                };
                let formula = formula.map(|f| format!("<f>{}</f>", escape(&f))).unwrap_or_default();
                _ = match calc.value(sheet, *p) {
                    Value::Empty => write!(out, ">{formula}</c>"),
                    Value::Number(n) => write!(out, ">{formula}<v>{n}</v></c>"),
                    Value::Truth(b) => write!(out, " t=\"b\">{formula}<v>{}</v></c>", u8::from(b)),
                    Value::Fault(f) => write!(out, " t=\"e\">{formula}<v>{}</v></c>", if f.is_common() { f } else { Fault::Reference }.name()),
                    Value::Text(t) if formula.is_empty() => {
                        uses += 1;
                        let id = *text_ids.entry(t).or_insert_with_key(|t| {
                            texts.push(t.clone());
                            texts.len() - 1
                        });
                        write!(out, " t=\"s\"><v>{id}</v></c>")
                    }
                    Value::Text(t) => write!(out, " t=\"str\">{formula}<v>{}</v></c>", escape(&t)),
                };
            }
            rest = &rest[here..];
            out.push_str("</row>");
        }
        out.push_str("</sheetData>");
        let name = format!("xl/worksheets/sheet{n}.xml");
        if !sheet.charts.is_empty() {
            drawings += 1;
            out.push_str("<drawing r:id=\"rId1\"/>");
            parts.push(relations_part(&name, &[("rId1".into(), "drawing", format!("../drawings/drawing{drawings}.xml"))]));
            draw(&mut parts, &mut types, sheet, calc, drawings, &mut charts);
        }
        out.push_str("</worksheet>");
        parts.push((name.clone(), out.into_bytes()));
        types.push((name, "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"));
        links.push((format!("rId{n}"), "worksheet", format!("worksheets/sheet{n}.xml")));
        _ = write!(sheets, "<sheet name=\"{}\" sheetId=\"{n}\" r:id=\"rId{n}\"/>", escape(&sheet.name));
    }
    let mut out = format!("{HEAD}<sst xmlns=\"{MAIN}\" count=\"{uses}\" uniqueCount=\"{}\">", texts.len());
    for t in &texts {
        _ = write!(out, "<si><t xml:space=\"preserve\">{}</t></si>", escape(t));
    }
    out.push_str("</sst>");
    parts.push(("xl/sharedStrings.xml".into(), out.into_bytes()));
    parts.push(("xl/styles.xml".into(), looks.part().into_bytes()));
    let n = links.len();
    links.push((format!("rId{}", n + 1), "styles", "styles.xml".into()));
    links.push((format!("rId{}", n + 2), "sharedStrings", "sharedStrings.xml".into()));
    parts.push(relations_part("xl/workbook.xml", &links));
    // Other programs calculate again what they do not trust.
    let workbook =
        format!("{HEAD}<workbook xmlns=\"{MAIN}\" xmlns:r=\"{REL}\"><sheets>{sheets}</sheets><calcPr calcId=\"0\" fullCalcOnLoad=\"1\"/></workbook>");
    parts.push(("xl/workbook.xml".into(), workbook.into_bytes()));
    types.push(("xl/workbook.xml".into(), "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"));
    types.push(("xl/styles.xml".into(), "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"));
    types.push(("xl/sharedStrings.xml".into(), "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"));
    let endings = [("rels", "application/vnd.openxmlformats-package.relationships+xml"), ("xml", "application/xml")];
    let mut all = vec![types_part(&endings, &types), relations_part("", &[("rId1".into(), "officeDocument", "xl/workbook.xml".into())])];
    all.append(&mut parts);
    ooxml::write(&all)
}

/// Widths and looks of the columns, those that are the same and side by side together.
fn columns(out: &mut String, sheet: &Sheet, looks: &mut Looks) {
    let mut marks: BTreeSet<u32> = sheet.widths.keys().chain(sheet.columns.keys()).flat_map(|c| [*c, c + 1]).collect();
    marks.insert(0);
    marks.insert(COLUMNS);
    let marks: Vec<u32> = marks.into_iter().filter(|c| *c <= COLUMNS).collect();
    let mut runs: Vec<(u32, u32, Option<f32>, Style)> = Vec::new();
    for w in marks.windows(2) {
        let (width, style) = (sheet.widths.get(&w[0]).copied(), sheet.columns.get(&w[0]).copied().unwrap_or(sheet.base));
        match runs.last_mut() {
            Some(last) if (last.2, last.3) == (width, style) => last.1 = w[1],
            _ => runs.push((w[0], w[1], width, style)),
        }
    }
    runs.retain(|(_, _, w, s)| w.is_some() || *s != Style::default());
    if runs.is_empty() {
        return;
    }
    out.push_str("<cols>");
    for (from, to, width, style) in runs {
        _ = write!(out, "<col min=\"{}\" max=\"{to}\" width=\"{:.3}\"", from + 1, width.unwrap_or(crate::book::WIDTH) / DIGIT);
        if width.is_some() {
            out.push_str(" customWidth=\"1\"");
        }
        if style != Style::default() {
            _ = write!(out, " style=\"{}\"", looks.id(style));
        }
        out.push_str("/>");
    }
    out.push_str("</cols>");
}

/// The parts for the charts of a sheet.
fn draw(parts: &mut Vec<(String, Vec<u8>)>, types: &mut Vec<(String, &str)>, sheet: &Sheet, calc: &Calc, n: usize, charts: &mut usize) {
    const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006";
    let mut out = format!("{HEAD}<xdr:wsDr xmlns:xdr=\"{DRAWING}/spreadsheetDrawing\" xmlns:a=\"{DRAWING}/main\">");
    let mut links = Vec::new();
    for (i, c) in sheet.charts.iter().enumerate() {
        *charts += 1;
        let (id, [x, y, w, h]) = (i + 1, c.rect);
        let (col, row) = (sheet.column_at(x.into()), sheet.row_at(y.into()));
        let unit = |v: f64| (v * f64::from(EMU)) as i64;
        _ = write!(
            out,
            "<xdr:oneCellAnchor><xdr:from><xdr:col>{col}</xdr:col><xdr:colOff>{}</xdr:colOff><xdr:row>{row}</xdr:row><xdr:rowOff>{}</xdr:rowOff></xdr:from>\
             <xdr:ext cx=\"{}\" cy=\"{}\"/><xdr:graphicFrame macro=\"\"><xdr:nvGraphicFramePr><xdr:cNvPr id=\"{}\" name=\"Chart {id}\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr>\
             <xdr:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></xdr:xfrm><a:graphic><a:graphicData uri=\"{DRAWING}/chart\">\
             <c:chart xmlns:c=\"{DRAWING}/chart\" xmlns:r=\"{REL}\" r:id=\"rId{id}\"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:oneCellAnchor>",
            unit((f64::from(x) - sheet.left(col)).max(0.0)),
            unit((f64::from(y) - sheet.top(row)).max(0.0)),
            unit(w.into()),
            unit(h.into()),
            id + 1,
        );
        links.push((format!("rId{id}"), "chart", format!("../charts/chart{charts}.xml")));
        let name = format!("xl/charts/chart{charts}.xml");
        parts.push((name.clone(), chart_part(sheet, calc, c, DRAWING).into_bytes()));
        types.push((name, "application/vnd.openxmlformats-officedocument.drawingml.chart+xml"));
    }
    out.push_str("</xdr:wsDr>");
    let name = format!("xl/drawings/drawing{n}.xml");
    parts.push(relations_part(&name, &links));
    parts.push((name.clone(), out.into_bytes()));
    types.push((name, "application/vnd.openxmlformats-officedocument.drawing+xml"));
}

fn chart_part(sheet: &Sheet, calc: &Calc, c: &Chart, drawing: &str) -> String {
    let l = chart::layout(sheet, calc, c.area);
    let name = format!("'{}'", sheet.name.replace('\'', "''"));
    let fixed = |p: Place| format!("${}${}", crate::place::column_name(p.col), p.row + 1);
    let range =
        |a: &Area| escape(&if a.is_one() { format!("{name}!{}", fixed(a.from)) } else { format!("{name}!{}:{}", fixed(a.from), fixed(a.to)) }).into_owned();
    let mut out = format!("{HEAD}<c:chartSpace xmlns:c=\"{drawing}/chart\" xmlns:a=\"{drawing}/main\" xmlns:r=\"{REL}\"><c:chart>");
    if c.title.is_empty() {
        out.push_str("<c:autoTitleDeleted val=\"1\"/>");
    } else {
        _ = write!(
            out,
            "<c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:rPr lang=\"en-US\"/><a:t>{}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title><c:autoTitleDeleted val=\"0\"/>",
            escape(&c.title)
        );
    }
    out.push_str("<c:plotArea><c:layout/>");
    out.push_str(match c.kind {
        ChartKind::Bar => "<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/>",
        ChartKind::Line => "<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>",
        ChartKind::Pie => "<c:pieChart><c:varyColors val=\"1\"/>",
    });
    for (i, (title, values)) in l.series.iter().enumerate().take(if c.kind == ChartKind::Pie { 1 } else { 100 }) {
        _ = write!(out, "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/>");
        if let Some(p) = title {
            _ = write!(out, "<c:tx><c:strRef><c:f>{}</c:f></c:strRef></c:tx>", range(&Area::one(*p)));
        }
        if let Some(a) = &l.labels {
            _ = write!(out, "<c:cat><c:strRef><c:f>{}</c:f></c:strRef></c:cat>", range(a));
        }
        _ = write!(out, "<c:val><c:numRef><c:f>{}</c:f></c:numRef></c:val></c:ser>", range(values));
    }
    const AXES: &str = "<c:axId val=\"1\"/><c:axId val=\"2\"/>";
    const LINES: &str = "<c:catAx><c:axId val=\"1\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"b\"/><c:crossAx val=\"2\"/></c:catAx>\
        <c:valAx><c:axId val=\"2\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"l\"/><c:majorGridlines/><c:crossAx val=\"1\"/></c:valAx>";
    _ = match c.kind {
        ChartKind::Bar => write!(out, "<c:gapWidth val=\"60\"/>{AXES}</c:barChart>{LINES}"),
        ChartKind::Line => write!(out, "<c:marker val=\"1\"/>{AXES}</c:lineChart>{LINES}"),
        ChartKind::Pie => write!(out, "<c:firstSliceAng val=\"0\"/></c:pieChart>"),
    };
    out.push_str("</c:plotArea>");
    if c.kind == ChartKind::Pie || l.series.iter().any(|(t, _)| t.is_some()) {
        out.push_str("<c:legend><c:legendPos val=\"b\"/><c:overlay val=\"0\"/></c:legend>");
    }
    out.push_str("<c:plotVisOnly val=\"1\"/></c:chart></c:chartSpace>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Speaks = Speaks { thai: false, era: false };

    fn calc(book: &Book) -> Calc {
        let mut c = Calc::default();
        c.update(book, 46_380.0, S);
        c
    }

    fn sample() -> Book {
        let mut b = Book::new("รายรับ & จ่าย");
        b.add("It's", 1);
        for (i, p, t) in [
            (0, "A1", "Name <1>"),
            (0, "B1", "฿1,200.50"),
            (0, "A2", " spaces "),
            (0, "B2", "24/12/2026"),
            (0, "C1", "=SUM(B1,2)*1"),
            (0, "C2", "='It''s'!A1&\"x\""),
            (0, "C3", "=1/0"),
            (0, "C4", "=TEXTJOIN(\",\",TRUE,A1:A2)"),
            (0, "C5", "TRUE"),
            (0, "C6", "=A1=A2"),
            (0, "XFD1048576", "50%"),
            (1, "A1", "ก"),
            (1, "A2", "=C9+1"),
        ] {
            b.write(i, Place::parse(p).expect("a place"), t, S).expect("a cell");
        }
        let s = b.sheet(0);
        let a = |t: &str| Area::parse(t).expect("an area");
        s.restyle(a("A1:B2"), &|s| (s.bold, s.fill, s.align) = (true, Some([255, 240, 200]), Align::Center)).expect("room");
        s.restyle(a("D:E"), &|s| (s.italic, s.color) = (true, Some([200, 0, 0]))).expect("room");
        s.restyle(a("7:7"), &|s| s.underline = true).expect("room");
        s.widths.insert(1, 200.0);
        s.heights.insert(3, 60.0);
        s.charts.push(Chart { kind: ChartKind::Pie, area: a("A1:B2"), title: "a & b".into(), rect: [250.0, 100.0, 400.0, 300.0] });
        s.charts.push(Chart { kind: ChartKind::Line, area: a("A1:B2"), title: String::new(), rect: [0.0, 0.0, 400.0, 300.0] });
        b
    }

    /// All that a book says, to compare it.
    fn told(b: &Book) -> Vec<String> {
        let c = calc(b);
        let mut all = Vec::new();
        for s in &b.sheets {
            all.push(format!("{} {:?} {:?} {:?} {:?} {:?}", s.name, s.base, s.columns, s.rows, s.widths.keys(), s.heights.keys()));
            all.extend(
                s.cells(Area::all()).map(|(p, cell)| format!("{} {} {:?} {:?}", p.name(), b.text(&cell.input, &cell.style, S), cell.style, c.value(s, p))),
            );
            all.extend(s.charts.iter().map(|c| format!("{:?} {} {} {:?}", c.kind, c.area.name(), c.title, c.rect.map(f32::round))));
        }
        all
    }

    #[test]
    fn a_book_comes_back() {
        let book = sample();
        let file = write(&book, &calc(&book)).expect("a file");
        let (again, lost) = open(&file, "Sheet", S).expect("it opens");
        assert_eq!(told(&again), told(&book));
        assert!(lost.is_empty(), "{lost:?}");
        assert!((again.sheets[0].width(1) - 200.0).abs() < 0.1 && (again.sheets[0].height(3) - 60.0).abs() < 0.1);
    }

    fn file(sheet: &str) -> Vec<u8> {
        let part = |n: &str, t: &str| (n.to_owned(), t.as_bytes().to_vec());
        ooxml::write(&[
            relations_part("", &[("r1".into(), "officeDocument", "xl/workbook.xml".into())]),
            part("xl/workbook.xml", "<workbook xmlns:r=\"r\"><workbookPr date1904=\"1\"/><sheets><sheet name=\"One\" r:id=\"a\"/></sheets></workbook>"),
            relations_part("xl/workbook.xml", &[("a".into(), "worksheet", "s.xml".into()), ("b".into(), "sharedStrings", "t.xml".into()), ("c".into(), "styles", "y.xml".into()), ("d".into(), "theme", "h.xml".into())]),
            part("xl/t.xml", "<sst><si><r><t>two </t></r><r><rPr><b/></rPr><t>parts</t></r><rPh><t>no</t></rPh></si></sst>"),
            part("xl/h.xml", "<a:theme xmlns:a=\"a\"><a:clrScheme><a:dk1><a:sysClr lastClr=\"000000\"/></a:dk1><a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1><a:dk2><a:srgbClr val=\"112233\"/></a:dk2><a:lt2><a:srgbClr val=\"EEEEEE\"/></a:lt2><a:accent1><a:srgbClr val=\"804020\"/></a:accent1></a:clrScheme></a:theme>"),
            part("xl/y.xml", "<styleSheet><fonts><font/><font><b val=\"0\"/><i/><color theme=\"4\" tint=\"-0.5\"/></font></fonts><fills><fill/><fill><patternFill patternType=\"solid\"><fgColor theme=\"0\"/></patternFill></fill></fills><cellXfs><xf/><xf numFmtId=\"14\" fontId=\"1\" fillId=\"1\"/></cellXfs></styleSheet>"),
            part("xl/s.xml", &format!("<worksheet>{sheet}</worksheet>")),
        ])
        .expect("a file")
    }

    #[test]
    fn files_of_other_programs() {
        let sheet = "<sheetData><row><c t=\"s\"><v>0</v></c><c s=\"1\"><v>1</v></c></row><row r=\"3\"><c r=\"C3\"><f t=\"shared\" si=\"0\" ref=\"C3:C4\">B1+$B$1</f><v>0</v></c></row>\
            <row><c r=\"C4\"><f t=\"shared\" si=\"0\"/><v>9</v></c><c><f>NEWTHING(1)</f><v>7</v></c><c t=\"inlineStr\"><is><t>in</t></is></c><c t=\"e\"><v>#N/A</v></c><c t=\"s\"><v>99</v></c><c><f>_xlfn.IFNA(1,2)</f></c></row></sheetData><mergeCells><mergeCell ref=\"A1:B1\"/></mergeCells>";
        let (b, lost) = open(&file(sheet), "Sheet", S).expect("it opens");
        let c = calc(&b);
        let get = |p: &str| c.value(&b.sheets[0], Place::parse(p).expect("a place")).plain();
        assert_eq!(["A1", "B1", "C3", "C4", "D4", "E4", "F4", "G4", "H4"].map(get), ["two parts", "1463", "2926", "1463", "7", "in", "#N/A", "", "1"]);
        let s = b.sheets[0].style(at(0, 1));
        assert_eq!((s.format.kind, s.bold, s.italic, s.color, s.fill), (Kind::Date, false, true, Some([64, 32, 16]), Some([255; 3])));
        assert_eq!(lost.into_iter().collect::<Vec<_>>(), ["Merged cells"]);
    }

    #[test]
    fn hostile_files_end() {
        for sheet in [
            "<cols>".to_owned() + &"<col min=\"1\" max=\"99999999\" width=\"1e30\" style=\"1\"/>".repeat(2000) + "</cols>",
            "<sheetData><row r=\"4294967295\"><c r=\"ZZZ1\"/></row></sheetData>".into(),
            "<sheetData><row r=\"x\" ht=\"nan\" customHeight=\"1\"><c r=\"A0\"><v>1e999</v></c><c r=\"\"/></row></sheetData>".into(),
            "<sheetData>".to_owned() + &"<row>".repeat(5000),
            "<drawing r:id=\"none\"/>".into(),
        ] {
            _ = open(&file(&sheet), "Sheet", S);
        }
        // A long formula that very many cells share.
        let long = "1+".repeat(490) + "A1";
        let many: String = (0..90_000).map(|_| "<c><f t=\"shared\" si=\"0\"/><v>5</v></c>").collect();
        let sheet = format!("<sheetData><row><c><f t=\"shared\" si=\"0\">{long}</f></c></row><row>{many}</row></sheetData>");
        let (b, lost) = open(&file(&sheet), "Sheet", S).expect("it opens");
        assert!(b.count() <= COLUMNS as usize + 1 && lost.len() <= 1);
    }

    #[test]
    fn damaged_files_are_no_harm() {
        let book = sample();
        let file = write(&book, &calc(&book)).expect("a file");
        for cut in (0..file.len()).step_by(97) {
            assert!(open(&file[..cut], "Sheet", S).is_err());
        }
        for at in (0..file.len()).step_by(3) {
            let mut bad = file.clone();
            bad[at] ^= 0xff;
            _ = open(&bad, "Sheet", S);
        }
        // Parts that are whole as a file, and wrong inside.
        let p = Package::open(&file).expect("it opens");
        let parts: Vec<(String, Vec<u8>)> = p.names().map(|n| (n.to_owned(), p.part(n).expect("a part").unwrap_or_default())).collect();
        for i in 0..parts.len() {
            for at in (0..parts[i].1.len()).step_by(41) {
                let mut bad = parts.clone();
                bad[i].1[at] = b'9';
                _ = open(&ooxml::write(&bad).expect("a file"), "Sheet", S).map(|(b, _)| calc(&b));
            }
        }
    }
}
