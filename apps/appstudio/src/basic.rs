//! The only place that knows the language of the apps: BASIC as QBNex understands it, with the
//! modules that Ochre adds. It makes the program from the design, colors and explains words, and
//! reads what the system's `basic` says about mistakes.

use std::collections::BTreeSet;
use std::ops::Range;

use crate::formula::{self, Expr, Two, Wrong};
use crate::model::*;
use crate::steps::{Field, What};
pub use crate::words::{help, is_reserved};

/// Stands above what the user wrote.
pub const OWN_MARK: &str = "' ===== Your own code =====";
const NOT_A_NUMBER: &str = "A number is needed here, not a text. number(...) makes one of a text.";

/// Something of the design that cannot run.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub place: Place,
    /// The way to the step: its number, and before it whether it is in the second list of the one
    /// above.
    pub path: Vec<(bool, usize)>,
    pub field: usize,
    pub wrong: Wrong,
}

/// The program and where each line of it comes from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Made {
    pub text: String,
    /// For each line, the steps that it is made from.
    pub from: Vec<Option<Place>>,
    /// The line, from 0, where the user's own code begins.
    pub own: Option<usize>,
    pub problems: Vec<Problem>,
}

/// What a mistake in a line of the program is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// A line of the user's own code, from 0.
    Own(usize),
    Steps(Place),
    /// A line of the whole program, from 0.
    Program(usize),
}

impl Made {
    pub fn spot(&self, line: usize) -> Spot {
        match (self.own, self.from.get(line).copied().flatten()) {
            (Some(own), _) if line >= own => Spot::Own(line - own),
            (_, Some(p)) => Spot::Steps(p),
            _ => Spot::Program(line),
        }
    }
}

/// A text in BASIC. It has no sign for `"` and new lines in a text.
pub fn literal(t: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for piece in t.split_inclusive(|c: char| c == '"' || c.is_control()) {
        let last = piece.chars().next_back().filter(|c| *c == '"' || c.is_control());
        let plain = &piece[..piece.len() - last.map_or(0, char::len_utf8)];
        if !plain.is_empty() {
            parts.push(format!("\"{plain}\""));
        }
        parts.extend(last.map(|c| format!("CHR$({})", c as u32)));
    }
    if parts.is_empty() { "\"\"".into() } else { parts.join(" + ") }
}

/// A number in BASIC. Without the sign one with a point would have only 7 digits.
fn number(n: f64) -> String {
    let t = n.to_string();
    if t.contains('.') || n.abs() >= 1e9 { format!("{t}#") } else { t }
}

/// How closely BASIC holds the two sides together.
fn binds(two: Two) -> u8 {
    match two {
        Two::Mul | Two::Div => 7,
        Two::Mod => 6,
        Two::Add | Two::Sub | Two::Join => 5,
        Two::Same | Two::Differs | Two::Less | Two::More | Two::LessSame | Two::MoreSame => 4,
        Two::And => 2,
        Two::Or => 1,
    }
}

/// Whether it is -1 or 0 in BASIC, which go right with AND, OR and NOT.
fn is_yes_no(e: &Expr) -> bool {
    match e {
        Expr::Yes(_) | Expr::Not(_) => true,
        Expr::Of(_, p) => matches!(*p, "on" | "visible" | "enabled" | "running"),
        Expr::Two(t, ..) => matches!(binds(*t), 1 | 2 | 4),
        Expr::Call(f, _) => matches!(*f, "contains" | "exists"),
        _ => false,
    }
}

struct Maker<'a> {
    p: &'a Project,
    out: Vec<String>,
    from: Vec<Option<Place>>,
    problems: Vec<Problem>,
    /// Those of [`HELPERS`] that are used, by their number.
    uses: BTreeSet<usize>,
    depth: usize,
    place: Option<Place>,
    path: Vec<(bool, usize)>,
    /// The loops around a step, and whether each is a FOR.
    loops: Vec<bool>,
    /// What formulas ask for of `visible` and `enabled`. The window does not tell these, so the
    /// program keeps them in variables.
    asked: BTreeSet<(String, &'static str)>,
}

/// Makes the program of a project.
pub fn make(p: &Project) -> Made {
    if let Some(text) = &p.program {
        return Made { text: text.clone(), ..Made::default() };
    }
    let mut m =
        Maker { p, out: Vec::new(), from: Vec::new(), problems: Vec::new(), uses: BTreeSet::new(), depth: 0, place: None, path: Vec::new(), loops: Vec::new(), asked: asked(p) };
    m.body();
    m.finish()
}

fn asked(p: &Project) -> BTreeSet<(String, &'static str)> {
    fn walk(p: &Project, steps: &[Step], all: &mut BTreeSet<(String, &'static str)>) {
        for s in steps {
            for (f, _) in s.fields.iter().zip(s.what.fields()).filter(|f| f.1.is_formula()) {
                if let Ok((e, _)) = formula::read(f, p) {
                    look(&e, all);
                }
            }
            walk(p, &s.inside, all);
            walk(p, &s.other, all);
        }
    }
    fn look(e: &Expr, all: &mut BTreeSet<(String, &'static str)>) {
        match e {
            Expr::Of(part, prop @ ("visible" | "enabled")) => _ = all.insert((part.clone(), *prop)),
            Expr::Not(a) | Expr::Minus(a) => look(a, all),
            Expr::Two(_, a, b) => {
                look(a, all);
                look(b, all);
            }
            Expr::Call(_, a) => a.iter().for_each(|a| look(a, all)),
            _ => {}
        }
    }
    let mut all = BTreeSet::new();
    p.places().into_iter().filter_map(|at| p.steps(at)).for_each(|s| walk(p, s, &mut all));
    all
}

/// The name of the SUB for something that happens.
pub fn event_sub(p: &Project, at: Place) -> String {
    match at {
        Place::Starts => "app_starts".into(),
        Place::Opens(i) => format!("{}_opens", p.pages.get(i).map_or("", |p| &p.name)),
        Place::Event(page, i, e) => {
            let Some(part) = p.pages.get(page).and_then(|p| p.parts.get(i)) else { return String::new() };
            let what = match (part.kind, e) {
                (Kind::Menu, _) => return format!("{}_item{}", part.name, e + 1),
                (Kind::Button | Kind::Picture, _) => "click",
                (Kind::Field, 1) => "enter",
                (Kind::List, _) => "choose",
                (Kind::Timer, _) => "tick",
                _ => "change",
            };
            format!("{}_{what}", part.name)
        }
    }
}

/// The SUBs in the user's own code that need nothing given, for a step.
pub fn own_subs(own: &str) -> Vec<String> {
    let subs = own.lines().filter_map(|l| {
        let l = l.trim_start();
        let rest = l.get(..4).filter(|w| w.eq_ignore_ascii_case("sub ")).map(|_| &l[4..])?;
        let name = rest.split('\'').next()?.trim().trim_end_matches("()").trim_end();
        (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then(|| name.to_owned())
    });
    subs.collect()
}

impl Maker<'_> {
    fn line(&mut self, t: impl AsRef<str>) {
        let t = t.as_ref();
        self.out.push(if t.is_empty() { String::new() } else { format!("{}{t}", "    ".repeat(self.depth)) });
        self.from.push(self.place);
    }

    fn helper(&mut self, name: &str) {
        if let Some(i) = HELPERS.iter().position(|h| h.0 == name)
            && self.uses.insert(i)
        {
            HELPERS[i].1.iter().for_each(|n| self.helper(n));
        }
    }

    /// A text of the app in the language of the system.
    fn both(&mut self, b: &Both) -> String {
        if b.th.is_empty() || b.th == b.en {
            literal(&b.en)
        } else if b.en.is_empty() {
            literal(&b.th)
        } else {
            self.helper("Say$");
            format!("Say$({}, {})", literal(&b.en), literal(&b.th))
        }
    }

    /// Items, which have `|` between them here and a new line in the window.
    fn rows(&mut self, b: &Both) -> String {
        let clean = |t: &str| t.split('|').map(str::trim).filter(|i| !i.is_empty()).collect::<Vec<_>>().join("|");
        let t = self.both(&Both { en: clean(&b.en), th: clean(&b.th) });
        if !t.contains('|') {
            return t;
        }
        self.helper("Several$");
        format!("Several$({t})")
    }

    fn title(&mut self) -> String {
        let p = self.p;
        self.both(&p.title)
    }

    // Formulas

    /// With parentheses if BASIC holds it together less than `least`.
    fn expr(&mut self, e: &Expr, least: u8) -> String {
        let (t, has) = match e {
            Expr::Number(n) => (number(*n), 9),
            Expr::Text(t) => {
                let l = literal(t);
                let has = if l.contains(" + ") { 5 } else { 9 };
                (l, has)
            }
            Expr::Yes(y) => (if *y { "-1" } else { "0" }.to_owned(), 9),
            Expr::Value(i) => (self.p.values.get(*i).map_or(String::new(), |v| v.name.clone()), 9),
            Expr::Of(part, prop) => match *prop {
                "text" | "file" | "chosen" => (format!("Window_Text$({part})"), 9),
                "on" => (format!("Window_Value#({part}) <> 0"), 4),
                "running" => (format!("Window_Value#({part}) > 0"), 4),
                "visible" | "enabled" => (format!("{part}_{prop}"), 9),
                "count" => {
                    self.helper("ListCount&");
                    (format!("ListCount&(Window_Items$({part}))"), 9)
                }
                _ => (format!("Window_Value#({part})"), 9),
            },
            Expr::List(l) => (self.list(l), 9),
            Expr::Not(e) => (format!("NOT {}", self.yes_no(e, 4)), 3),
            Expr::Minus(e) => (format!("-{}", self.number(e, 9)), 8),
            Expr::Two(two, a, b) => {
                let has = binds(*two);
                let (a, b) = match two {
                    Two::And | Two::Or => (self.yes_no(a, has), self.yes_no(b, has + 1)),
                    Two::Join => (self.text(a, has), self.text(b, has)),
                    _ if formula::type_of(a, self.p) == Type::Text => (self.expr(a, 5), self.expr(b, 5)),
                    _ => (self.number(a, has), self.number(b, has + 1)),
                };
                let sign = match two {
                    Two::Add | Two::Join => "+",
                    Two::Sub => "-",
                    Two::Mul => "*",
                    Two::Div => "/",
                    Two::Mod => "MOD",
                    Two::Same => "=",
                    Two::Differs => "<>",
                    Two::Less => "<",
                    Two::More => ">",
                    Two::LessSame => "<=",
                    Two::MoreSame => ">=",
                    Two::And => "AND",
                    Two::Or => "OR",
                };
                (format!("{a} {sign} {b}"), has)
            }
            Expr::Call(f, all) => self.call(f, all),
        };
        if has < least { format!("({t})") } else { t }
    }

    /// As a number: yes is 1, not the -1 of BASIC.
    fn number(&mut self, e: &Expr, least: u8) -> String {
        match e {
            Expr::Yes(y) => u8::from(*y).to_string(),
            e if is_yes_no(e) => format!("ABS({})", self.expr(e, 0)),
            e => self.expr(e, least),
        }
    }

    fn yes_no(&mut self, e: &Expr, least: u8) -> String {
        if is_yes_no(e) {
            return self.expr(e, least);
        }
        let t = format!("{} <> 0", self.expr(e, 5));
        if least > 4 { format!("({t})") } else { t }
    }

    fn text(&mut self, e: &Expr, least: u8) -> String {
        if formula::type_of(e, self.p) == Type::Text {
            return self.expr(e, least);
        }
        self.helper("Number$");
        format!("Number$({})", self.number(e, 0))
    }

    fn call(&mut self, f: &'static str, all: &[Expr]) -> (String, u8) {
        let types = formula::FUNCTIONS.iter().find(|x| x.0 == f).map_or("", |x| x.1).replace('[', "");
        let a: Vec<String> = all
            .iter()
            .zip(types.chars())
            .map(|(e, t)| match t {
                'n' => self.number(e, 0),
                't' => self.text(e, 0),
                _ => self.expr(e, 0),
            })
            .collect();
        let name = match f {
            "round" if a.len() < 2 => {
                self.helper("RoundTo#");
                return (format!("RoundTo#({}, 0)", a[0]), 9);
            }
            "random" => return (format!("INT(RND * {}) + 1", self.number(&all[0], 8)), 5),
            "contains" => return (format!("INSTR({}) > 0", a.join(", ")), 4),
            "exists" => return (format!("_FILEEXISTS({}) <> 0", a[0]), 4),
            "join" => return (format!("Str_Replace$({}, CHR$(10), {})", a[0], a[1]), 9),
            "time" => return ("TIME$".into(), 9),
            "seconds" => return ("TIMER(.001)".into(), 9),
            "round" => "RoundTo#",
            "int" => "INT",
            "abs" => "ABS",
            "sqrt" => "SQR",
            "min" => "Smaller#",
            "max" => "Larger#",
            "money" => "Money$",
            "fixed" => "Fixed$",
            "number" => "VAL",
            "length" => "Utf8_Len&",
            "upper" => "Utf8_Upper$",
            "lower" => "Utf8_Lower$",
            "trim" => "_TRIM$",
            "left" => "Utf8_Left$",
            "right" => "Utf8_Right$",
            "middle" => "Utf8_Mid$",
            "replace" => "Str_Replace$",
            "item" => "ListItem$",
            "count" => "ListCount&",
            "json" => "FromJson$",
            "say" => "Say$",
            _ => "Today$",
        };
        self.helper(name);
        (if a.is_empty() { name.into() } else { format!("{name}({})", a.join(", ")) }, 9)
    }

    /// The rows of a list as a text with new lines.
    fn list(&self, name: &str) -> String {
        if self.p.value(name).is_some() { name.into() } else { format!("Window_Items$({name})") }
    }

    fn set_list(&self, name: &str, rows: &str) -> String {
        if self.p.value(name).is_some() { format!("{name} = {rows}") } else { format!("Window_SetItems {name}, {rows}") }
    }

    /// The statement that gives something another value, which is of the right kind already.
    fn set(&self, to: &Expr, value: &str) -> String {
        match to {
            Expr::Of(part, prop @ ("visible" | "enabled")) => {
                let call = if *prop == "visible" { "Window_Show" } else { "Window_Enable" };
                if self.asked.contains(&(part.clone(), *prop)) { format!("{part}_{prop} = {value}: {call} {part}, {part}_{prop}") } else { format!("{call} {part}, {value}") }
            }
            Expr::Of(part, "text" | "file") => format!("Window_SetText {part}, {value}"),
            Expr::Of(part, _) => format!("Window_SetValue {part}, {value}"),
            Expr::Value(i) => format!("{} = {value}", self.p.values[*i].name),
            _ => String::new(),
        }
    }

    /// Puts a text from outside there, which may have to be a number.
    fn keep(&mut self, (to, ty): &(Expr, Type), text: &str) {
        let value = match ty {
            Type::Text => text.to_owned(),
            Type::Number if is_yes_no(to) => format!("VAL({text}) <> 0"),
            Type::Number => format!("VAL({text})"),
        };
        self.line(self.set(to, &value));
    }

    // Fields of steps

    fn wrong(&mut self, field: usize, text: &'static str, word: &str) {
        self.wrongs(field, Wrong { text, word: word.into(), at: 0 });
    }

    fn wrongs(&mut self, field: usize, wrong: Wrong) {
        if let Some(place) = self.place {
            self.problems.push(Problem { place, path: self.path.clone(), field, wrong });
        }
    }

    fn read(&mut self, s: &Step, i: usize) -> Option<(Expr, Type)> {
        let kind = s.what.fields()[i];
        match if kind == Field::Place { formula::place(&s.fields[i], self.p) } else { formula::read(&s.fields[i], self.p) } {
            Ok((_, Type::Text)) if kind == Field::Number => {
                self.wrong(i, NOT_A_NUMBER, "");
                None
            }
            Ok(e) => Some(e),
            Err(w) => {
                self.wrongs(i, w);
                None
            }
        }
    }

    fn number_field(&mut self, s: &Step, i: usize) -> Option<String> {
        let (e, _) = self.read(s, i)?;
        Some(self.number(&e, 0))
    }

    fn text_field(&mut self, s: &Step, i: usize) -> Option<String> {
        let (e, _) = self.read(s, i)?;
        Some(self.text(&e, 0))
    }

    /// Something that holds a number.
    fn number_place(&mut self, s: &Step) -> Option<Expr> {
        let (e, ty) = self.read(s, 0)?;
        if ty == Type::Text || is_yes_no(&e) {
            self.wrong(0, "Choose something that holds a number.", "");
            return None;
        }
        Some(e)
    }

    fn condition(&mut self, s: &Step) -> String {
        let e = self.read(s, 0).map_or(Expr::Yes(false), |e| e.0);
        self.yes_no(&e, 0)
    }

    fn list_field(&mut self, s: &Step) -> Option<String> {
        let l = formula::list(&s.fields[0], self.p);
        if l.is_none() {
            self.wrong(0, "Choose a list.", "");
        }
        l
    }

    // Steps

    fn block(&mut self, steps: &[Step], other: bool) {
        self.depth += 1;
        for (i, s) in steps.iter().enumerate() {
            self.path.push((other, i));
            let before = self.problems.len();
            if self.step(s).is_none() && self.problems.len() > before {
                self.line(format!("' ??? {}", s.what.word()));
            }
            self.path.pop();
        }
        self.depth -= 1;
    }

    fn branches(&mut self, condition: &str, s: &Step) {
        self.line(format!("IF {condition} THEN"));
        self.block(&s.inside, false);
        self.otherwise(s);
    }

    fn otherwise(&mut self, s: &Step) {
        if !s.other.is_empty() {
            self.line("ELSE");
            self.block(&s.other, true);
        }
        self.line("END IF");
    }

    fn turns(&mut self, begin: &str, is_for: bool, first: Option<String>, s: &Step) {
        self.line(begin);
        if let Some(first) = first {
            self.line(format!("    {first}"));
        }
        self.loops.push(is_for);
        self.block(&s.inside, false);
        self.loops.pop();
        self.line(if is_for { "NEXT" } else { "LOOP" });
    }

    /// `None` if something in it is wrong.
    fn step(&mut self, s: &Step) -> Option<()> {
        let turn = format!("turn{}", self.path.len());
        match s.what {
            What::Set => {
                let to = self.read(s, 0);
                let (e, ty) = self.read(s, 1)?;
                let to = to?;
                let value = match (to.1, ty) {
                    (Type::Text, _) => self.text(&e, 0),
                    (_, Type::Number) if is_yes_no(&to.0) => self.yes_no(&e, 0),
                    (_, Type::Number) => self.number(&e, 0),
                    _ => {
                        self.wrong(1, NOT_A_NUMBER, "");
                        return None;
                    }
                };
                self.line(self.set(&to.0, &value));
            }
            What::Change => {
                let to = self.number_place(s);
                let (e, _) = self.read(s, 1)?;
                let to = to?;
                let by = match &e {
                    Expr::Minus(e) => format!("- {}", self.number(e, 6)),
                    e => format!("+ {}", self.number(e, 5)),
                };
                let now = self.expr(&to, 5);
                self.line(self.set(&to, &format!("{now} {by}")));
            }
            What::If => {
                let c = self.condition(s);
                self.branches(&c, s);
            }
            What::Ask => {
                let t = self.text_field(s, 0).unwrap_or_else(|| "\"\"".into());
                let title = self.title();
                self.branches(&format!("Dialog_Ask&({t}, {title})"), s);
            }
            What::Repeat => {
                let often = self.number_field(s, 0).unwrap_or_else(|| "0".into());
                self.turns(&format!("FOR {turn} = 1 TO {often}"), true, None, s);
            }
            What::Count => {
                let to = self.number_place(s);
                let (a, b) = (self.number_field(s, 1), self.number_field(s, 2));
                let (to, a, b) = (to?, a?, b?);
                match &to {
                    Expr::Value(i) => self.turns(&format!("FOR {} = {a} TO {b}", self.p.values[*i].name), true, None, s),
                    to => {
                        let first = self.set(to, &turn);
                        self.turns(&format!("FOR {turn} = {a} TO {b}"), true, Some(first), s);
                    }
                }
            }
            What::While => {
                let c = self.condition(s);
                self.turns(&format!("DO WHILE {c}"), false, None, s);
            }
            What::Leave => match self.loops.last() {
                Some(is_for) => self.line(if *is_for { "EXIT FOR" } else { "EXIT DO" }),
                None => {
                    self.wrong(0, "This only works inside something that repeats.", "");
                    return None;
                }
            },
            What::Message => {
                let t = self.text_field(s, 0)?;
                let title = self.title();
                self.line(format!("Dialog_Message {t}, {title}"));
            }
            What::Notify => {
                let t = self.text_field(s, 0)?;
                let title = self.title();
                self.line(format!("System_Notify {title}, {t}"));
            }
            What::Toast => {
                let t = self.text_field(s, 0)?;
                self.line(format!("Window_Toast {t}"));
            }
            What::Question => {
                let t = self.text_field(s, 0);
                let to = self.read(s, 1);
                let (t, to, title) = (t?, to?, self.title());
                self.line(format!("answer$ = Dialog_Input$({t}, {title})"));
                self.line("IF NOT Dialog_Cancelled& THEN");
                self.depth += 1;
                self.keep(&to, "answer$");
                self.depth -= 1;
                self.line("END IF");
            }
            What::Pick | What::PickNew => {
                let to = self.read(s, 0)?;
                let title = self.title();
                let call = if s.what == What::Pick { "Dialog_OpenFile$" } else { "Dialog_SaveFile$" };
                self.line(format!("answer$ = {call}({title})"));
                self.line("IF NOT Dialog_Cancelled& THEN");
                self.depth += 1;
                self.keep(&to, "answer$");
                self.depth -= 1;
                self.block(&s.inside, false);
                self.otherwise(s);
            }
            What::OpenPage => match self.p.pages.iter().find(|p| p.name.eq_ignore_ascii_case(s.fields[0].trim())) {
                Some(page) => {
                    if self.p.pages.len() > 1 {
                        self.line(format!("Window_ShowPage {}", page.name));
                    }
                    if !page.opens.is_empty() {
                        self.line(format!("{}_opens", page.name));
                    }
                }
                None => {
                    self.wrong(0, "Choose a page.", "");
                    return None;
                }
            },
            What::Close => self.line("SYSTEM"),
            What::Put => {
                let l = self.list_field(s);
                let t = self.text_field(s, 1);
                let (l, t) = (l?, t?);
                if self.p.value(&l).is_some() {
                    self.helper("ListAdd$");
                    self.line(format!("{l} = ListAdd$({l}, {t})"));
                } else {
                    self.line(format!("Window_AddItem {l}, {t}"));
                }
            }
            What::Take => {
                let l = self.list_field(s);
                let n = self.number_field(s, 1);
                let (l, n) = (l?, n?);
                self.helper("ListWithout$");
                self.line(self.set_list(&l, &format!("ListWithout$({}, {n})", self.list(&l))));
            }
            What::Replace => {
                let l = self.list_field(s);
                let (n, t) = (self.number_field(s, 1), self.text_field(s, 2));
                let (l, n, t) = (l?, n?, t?);
                self.helper("ListWith$");
                self.line(self.set_list(&l, &format!("ListWith$({}, {n}, {t})", self.list(&l))));
            }
            What::Clear => {
                let l = self.list_field(s)?;
                self.line(self.set_list(&l, "\"\""));
            }
            What::Split => {
                let l = self.list_field(s);
                let (t, by) = (self.text_field(s, 1), self.text_field(s, 2));
                let (l, t, by) = (l?, t?, by?);
                self.line(self.set_list(&l, &format!("Str_Replace$({t}, {by}, CHR$(10))")));
            }
            What::Read | What::Fetch | What::Recall => {
                let to = self.read(s, 0);
                let from = self.text_field(s, 1);
                let (to, from) = (to?, from?);
                let name = match s.what {
                    What::Read => "ReadFile&",
                    What::Fetch => "Fetch&",
                    _ => "Recall&",
                };
                self.helper(name);
                self.line(format!("IF {name}({from}, found$) THEN"));
                self.depth += 1;
                self.keep(&to, "found$");
                self.depth -= 1;
                self.block(&s.inside, false);
                self.otherwise(s);
            }
            What::Write => {
                let (file, t) = (self.text_field(s, 0), self.text_field(s, 1));
                self.line("TRY");
                self.line(format!("    System_WriteFile {}, {}", file?, t?));
                self.block(&s.inside, false);
                self.line("CATCH problem");
                self.block(&s.other, true);
                self.line("END TRY");
            }
            What::Remember => {
                let (name, t) = (self.text_field(s, 0), self.text_field(s, 1));
                self.helper("Remember");
                self.line(format!("Remember {}, {}", name?, t?));
            }
            What::Sound => {
                let tune = match s.fields[0].as_str() {
                    "click" => "MB T200 O5 L64 C",
                    "bad" => "MB T160 O3 L8 E L4 C",
                    "bell" => "MB T120 O6 L4 E L2 C",
                    "tune" => "MB T180 O4 L8 C E G > C < G > C",
                    _ => "MB T200 O5 L16 C E G",
                };
                self.line(format!("PLAY \"{tune}\""));
            }
            What::Start => {
                let (program, given) = (self.text_field(s, 0), self.text_field(s, 1));
                self.line(format!("done& = System_Start&({}, {})", program?, given?));
            }
            What::Open => {
                let t = self.text_field(s, 0)?;
                self.line(format!("done& = System_Open&({t})"));
            }
            What::TimerOn | What::TimerOff => {
                let Some(t) = self.p.part(s.fields[0].trim()).filter(|p| p.kind == Kind::Timer) else {
                    self.wrong(0, "Choose a timer.", "");
                    return None;
                };
                let every = if s.what == What::TimerOn { number(t.every) } else { "0".into() };
                self.line(format!("Window_SetValue {}, {every}", t.name));
            }
            What::Own => {
                let name = s.fields[0].trim();
                match own_subs(&self.p.own).into_iter().find(|n| n.eq_ignore_ascii_case(name)) {
                    Some(n) => self.line(n),
                    None => {
                        self.wrong(0, "Your own code has no SUB with this name:", name);
                        return None;
                    }
                }
            }
            What::Note => self.line(format!("' {}", s.fields[0].replace(char::is_control, " "))),
        }
        Some(())
    }

    // The program

    fn has_steps(&self, at: Place) -> bool {
        let is_event = match at {
            // Steps of menu items that are gone stay in the project for a while.
            Place::Event(p, i, e) => self.p.pages[p].parts[i].events().len() > e,
            _ => true,
        };
        is_event && self.p.steps(at).is_some_and(|s| !s.is_empty())
    }

    /// All after the variables.
    fn body(&mut self) {
        let p = self.p;
        self.line("");
        for v in &p.values {
            let start = match v.kind {
                ValueKind::Number => number(v.start.trim().parse::<f64>().ok().filter(|n| n.is_finite()).unwrap_or(0.0)),
                ValueKind::Text => literal(&v.start),
                ValueKind::List => self.rows(&Both::new(&v.start, "")),
            };
            if start != "0" && start != "\"\"" {
                self.line(format!("{} = {start}", v.name));
            }
        }
        self.line("RANDOMIZE TIMER");
        let title = self.title();
        self.line(format!("Window_Open {title}, {}, {}, 0", p.width, p.height));
        // These belong to no page.
        for part in p.parts() {
            match part.kind {
                Kind::Menu => {
                    let (t, items) = (self.both(&part.text), self.rows(&part.items));
                    self.line(format!("{} = Window_Menu&({t}, {items})", part.name));
                }
                Kind::Timer => self.line(format!("{} = Window_Timer&({})", part.name, if part.on { number(part.every) } else { "0".into() })),
                _ => {}
            }
        }
        for page in &p.pages {
            self.line(format!("{}_page", page.name));
        }
        if p.pages.len() > 1 {
            if !p.tabs {
                self.line("Window_ShowTabs 0");
            }
            self.line(format!("Window_ShowPage {}", p.pages[0].name));
        }
        if self.has_steps(Place::Starts) {
            self.line("app_starts");
        }
        if self.has_steps(Place::Opens(0)) {
            self.line(event_sub(p, Place::Opens(0)));
        }
        self.line("");
        self.line("DO");
        self.line("    SELECT CASE Window_Wait&");
        self.depth = 2;
        self.happenings();
        self.line("CASE WINDOW_CLOSED: EXIT DO");
        self.depth = 0;
        self.line("    END SELECT");
        self.line("LOOP");
        self.line("SYSTEM");

        for page in &p.pages {
            self.page(page);
        }
        for at in p.places() {
            if !self.has_steps(at) {
                continue;
            }
            self.line("");
            self.place = Some(at);
            self.line(format!("SUB {}", event_sub(p, at)));
            self.block(p.steps(at).map_or(&[][..], |s| s), false);
            self.line("END SUB");
            self.place = None;
        }
    }

    /// What to do for each control.
    fn happenings(&mut self) {
        let p = self.p;
        for (n, page) in p.pages.iter().enumerate() {
            if p.tabs && p.pages.len() > 1 && self.has_steps(Place::Opens(n)) {
                self.line(format!("CASE {0}: {0}_opens", page.name));
            }
            for (i, part) in page.parts.iter().enumerate() {
                let at = |e| Place::Event(n, i, e);
                let subs: Vec<Option<String>> = (0..part.events().len()).map(|e| self.has_steps(at(e)).then(|| event_sub(p, at(e)))).collect();
                match (part.kind, &subs[..]) {
                    (Kind::Menu, subs) if subs.iter().any(Option::is_some) => {
                        self.line(format!("CASE {}", part.name));
                        self.line(format!("    SELECT CASE Window_Text$({})", part.name));
                        let thai = menu_items(&part.items.th);
                        for ((e, item), sub) in menu_items(&part.items.en).into_iter().enumerate().zip(subs) {
                            let Some(sub) = sub else { continue };
                            let mut names = literal(item);
                            if let Some(t) = thai.get(e).filter(|t| **t != item) {
                                names = format!("{names}, {}", literal(t));
                            }
                            self.line(format!("        CASE {names}: {sub}"));
                        }
                        self.line("    END SELECT");
                    }
                    (Kind::Field, [change, enter]) if change.is_some() || enter.is_some() => {
                        self.line(format!("CASE {}", part.name));
                        self.depth += 1;
                        for (word, sub) in [("change", change), ("enter", enter)] {
                            if let Some(sub) = sub {
                                self.line(format!("IF Window_Event$ = \"{word}\" THEN {sub}"));
                            }
                        }
                        self.depth -= 1;
                    }
                    (Kind::Menu | Kind::Field, _) => {}
                    (_, [Some(sub)]) => self.line(format!("CASE {}: {sub}", part.name)),
                    _ => {}
                }
            }
        }
    }

    /// The SUB that makes the controls of a page.
    fn page(&mut self, page: &Page) {
        self.line("");
        self.line(format!("SUB {}_page", page.name));
        self.depth += 1;
        if self.p.pages.len() > 1 {
            let title = if page.title == Both::default() { literal(&page.name) } else { self.both(&page.title) };
            self.line(format!("{} = Window_Page&({title})", page.name));
        }
        for part in page.parts.iter().filter(|p| !p.kind.is_hidden()) {
            self.part(part);
        }
        self.depth -= 1;
        self.line("END SUB");
    }

    fn part(&mut self, part: &Part) {
        let n = &part.name;
        let text = self.both(&part.text);
        let on = if part.on { ", -1" } else { "" };
        let range = format!("{}, {}, {}", number(part.low), number(part.high.max(part.low)), number(part.step));
        let start = number(part.start);
        let call = match part.kind {
            Kind::Label => format!("Window_Label&({text})"),
            Kind::Button => format!("Window_Button&({text}{})", if part.look > 0 { ", -1" } else { "" }),
            Kind::Field => format!("Window_TextField&({text})"),
            Kind::Area => format!("Window_TextField&({text}, \"\", \"lines\")"),
            Kind::Number => format!("Window_Number&({text}, {start}, {range})"),
            Kind::Slider => format!("Window_Slider&({text}, {start}, {range})"),
            Kind::Check => format!("Window_CheckBox&({text}{on})"),
            Kind::Switch => format!("Window_Switch&({text}{on})"),
            Kind::Choice => format!("Window_Choice&({text}, {}, {start})", self.rows(&part.items)),
            Kind::List => format!("Window_List&(\"\", {}, {start}, {})", self.rows(&part.items), part.h),
            Kind::Picture => format!("Window_Picture&({}, {}, {})", literal(&picture(&part.file)), part.w, part.h),
            Kind::Progress => format!("Window_Progress&(\"\", {start})"),
            Kind::Timer | Kind::Menu => return,
        };
        self.line(format!("{n} = {call}"));
        self.line(format!("Window_Place {n}, {}, {}, {}, {}", part.x, part.y, part.w, part.h));
        if part.kind == Kind::Label && (part.look > 0 || part.ink.is_some()) {
            let size = [0, 0, SMALL, TITLE][part.look.min(3)];
            let bold = if matches!(part.look, 1 | 3) { -1 } else { 0 };
            let ink = part.ink.map_or(String::new(), |c| format!(", _RGB32({}, {}, {})", c >> 16 & 255, c >> 8 & 255, c & 255));
            self.line(format!("Window_SetStyle {n}, {size}, {bold}{ink}"));
        }
        for (prop, yes, call) in [("visible", part.visible, "Window_Show"), ("enabled", part.enabled, "Window_Enable")] {
            if self.asked.contains(&(n.clone(), prop)) {
                self.line(format!("{n}_{prop} = {}", if yes { -1 } else { 0 }));
            }
            if !yes {
                self.line(format!("{call} {n}, 0"));
            }
        }
    }

    /// Puts the beginning and the helpers around the body.
    fn finish(mut self) -> Made {
        let p = self.p;
        for (name, ..) in HELPERS {
            // The user's own code may use them, too.
            if p.own.contains(name) {
                self.helper(name);
            }
        }
        for i in self.uses.clone() {
            self.line("");
            HELPERS[i].2.lines().for_each(|l| self.line(l));
        }
        let (body, from) = (std::mem::take(&mut self.out), std::mem::take(&mut self.from));
        self.line(format!("' {} - made with App Studio from its design.", p.title.en.replace(char::is_control, " ")));
        self.line("'$IMPORT:'ochre.window'");
        for (word, module) in [("Dialog_", "ochre.dialog"), ("System_", "ochre.system"), ("Utf8_", "utf8"), ("Str_", "strings"), ("Http_", "http"), ("Json_", "json")] {
            let own = p.own.contains(word) && !p.own.to_ascii_lowercase().contains(&format!("$import:'{module}'"));
            if own || body.iter().any(|l| l.contains(word)) {
                self.line(format!("'$IMPORT:'{module}'"));
            }
        }
        if !p.values.is_empty() {
            self.line("");
            self.line("' What the app keeps in mind. A list has its rows in one text, with new lines between them.");
        }
        for v in &p.values {
            self.line(format!("DIM SHARED {} AS {}", v.name, if v.kind == ValueKind::Number { "DOUBLE" } else { "STRING" }));
        }
        let mut names: Vec<String> = if p.pages.len() > 1 { p.pages.iter().map(|p| p.name.clone()).collect() } else { Vec::new() };
        names.extend(p.parts().map(|p| p.name.clone()));
        names.extend(self.asked.iter().map(|(n, p)| format!("{n}_{p}")));
        if !names.is_empty() {
            self.line("");
            self.line("' The numbers of what is in the window");
        }
        for some in names.chunks(6) {
            self.line(format!("DIM SHARED {}", some.iter().map(|n| format!("{n} AS LONG")).collect::<Vec<_>>().join(", ")));
        }
        self.out.extend(body);
        self.from.extend(from);
        let own = (!p.own.trim().is_empty()).then(|| {
            self.line("");
            self.line(OWN_MARK);
            let at = self.out.len();
            for l in p.own.lines() {
                self.line(l);
            }
            at
        });
        let mut text = self.out.join("\n");
        text.push('\n');
        Made { text, from: self.from, own, problems: self.problems }
    }
}

/// Points of small letters and of titles.
pub const SMALL: i32 = 12;
pub const TITLE: i32 = 22;

/// How a program names a picture: one without a folder comes with the app.
pub fn picture(file: &str) -> String {
    if file.is_empty() || file.starts_with('/') || file.starts_with("app:") { file.into() } else { format!("app:{file}") }
}

/// What programs from here bring along: the name, others that it needs, and the text.
const HELPERS: &[(&str, &[&str], &str)] = &[
    (
        "Say$",
        &[],
        r#"FUNCTION Say$ (english AS STRING, thai AS STRING)
    ' The text in the language of the system.
    IF System_Language$ = "th" THEN Say$ = thai ELSE Say$ = english
END FUNCTION"#,
    ),
    (
        "Several$",
        &[],
        r#"FUNCTION Several$ (text AS STRING)
    ' Rows are written with | between them here, and the window wants new lines.
    Several$ = Str_Replace$(text, "|", CHR$(10))
END FUNCTION"#,
    ),
    (
        "Number$",
        &["Fixed$"],
        r#"FUNCTION Number$ (x AS DOUBLE)
    ' A number as people write it.
    DIM t AS STRING, digits AS LONG
    digits = 10
    IF ABS(x) >= 1000000 THEN digits = 4
    t = Fixed$(x, digits)
    IF INSTR(t, ".") > 0 AND INSTR(t, "D") = 0 AND INSTR(t, "E") = 0 THEN
        DO WHILE RIGHT$(t, 1) = "0": t = LEFT$(t, LEN(t) - 1): LOOP
        IF RIGHT$(t, 1) = "." THEN t = LEFT$(t, LEN(t) - 1)
    END IF
    Number$ = t
END FUNCTION"#,
    ),
    (
        "Fixed$",
        &[],
        r#"FUNCTION Fixed$ (x AS DOUBLE, digits AS LONG)
    ' A number with so many digits after the point.
    DIM t AS STRING, d AS LONG, whole AS _INTEGER64
    d = digits
    IF d < 0 THEN d = 0
    IF d > 10 THEN d = 10
    IF ABS(x) * 10 ^ d > 9D+17 THEN Fixed$ = _TOSTR$(x): EXIT FUNCTION
    whole = INT(ABS(x) * 10 ^ d + .5000001)
    t = _TOSTR$(whole)
    IF LEN(t) <= d THEN t = STRING$(d + 1 - LEN(t), "0") + t
    IF d > 0 THEN t = LEFT$(t, LEN(t) - d) + "." + RIGHT$(t, d)
    IF x < 0 AND whole > 0 THEN t = "-" + t
    Fixed$ = t
END FUNCTION"#,
    ),
    (
        "Money$",
        &["Fixed$"],
        r#"FUNCTION Money$ (x AS DOUBLE)
    ' A number like 1,234.50.
    DIM t AS STRING, p AS LONG
    t = Fixed$(ABS(x), 2)
    p = LEN(t) - 5
    DO WHILE p > 1
        t = LEFT$(t, p - 1) + "," + MID$(t, p)
        p = p - 3
    LOOP
    IF x < 0 THEN t = "-" + t
    Money$ = t
END FUNCTION"#,
    ),
    (
        "RoundTo#",
        &[],
        r#"FUNCTION RoundTo# (x AS DOUBLE, digits AS LONG)
    RoundTo# = SGN(x) * INT(ABS(x) * 10 ^ digits + .5000001) / 10 ^ digits
END FUNCTION"#,
    ),
    (
        "Smaller#",
        &[],
        r#"FUNCTION Smaller# (a AS DOUBLE, b AS DOUBLE)
    IF a < b THEN Smaller# = a ELSE Smaller# = b
END FUNCTION"#,
    ),
    (
        "Larger#",
        &[],
        r#"FUNCTION Larger# (a AS DOUBLE, b AS DOUBLE)
    IF a > b THEN Larger# = a ELSE Larger# = b
END FUNCTION"#,
    ),
    (
        "Today$",
        &[],
        r#"FUNCTION Today$
    ' The date as year-month-day.
    Today$ = RIGHT$(DATE$, 4) + "-" + LEFT$(DATE$, 5)
END FUNCTION"#,
    ),
    (
        "ListCount&",
        &[],
        r#"FUNCTION ListCount& (rows AS STRING)
    ' How many rows a list has.
    DIM n AS LONG, p AS LONG
    IF rows = "" THEN EXIT FUNCTION
    DO
        n = n + 1
        p = INSTR(p + 1, rows, CHR$(10))
    LOOP WHILE p > 0
    ListCount& = n
END FUNCTION"#,
    ),
    (
        "ListItem$",
        &[],
        r#"FUNCTION ListItem$ (rows AS STRING, which AS LONG)
    ' One row of a list, the first is 1.
    DIM n AS LONG, p AS LONG, after AS LONG
    p = 1
    IF which < 1 THEN EXIT FUNCTION
    FOR n = 2 TO which
        after = INSTR(p, rows, CHR$(10))
        IF after = 0 THEN EXIT FUNCTION
        p = after + 1
    NEXT
    after = INSTR(p, rows + CHR$(10), CHR$(10))
    ListItem$ = MID$(rows, p, after - p)
END FUNCTION"#,
    ),
    (
        "ListAdd$",
        &["OneRow$"],
        r#"FUNCTION ListAdd$ (rows AS STRING, text AS STRING)
    ' The list with one more row.
    IF rows = "" THEN ListAdd$ = OneRow$(text) ELSE ListAdd$ = rows + CHR$(10) + OneRow$(text)
END FUNCTION"#,
    ),
    (
        "ListWith$",
        &["ListCount&", "ListItem$", "ListAdd$"],
        r#"FUNCTION ListWith$ (rows AS STRING, which AS LONG, text AS STRING)
    ' The list with another text in one row.
    DIM i AS LONG, all AS STRING
    FOR i = 1 TO ListCount&(rows)
        IF i = which THEN all = ListAdd$(all, text) ELSE all = ListAdd$(all, ListItem$(rows, i))
    NEXT
    ListWith$ = all
END FUNCTION"#,
    ),
    (
        "ListWithout$",
        &["ListCount&", "ListItem$", "ListAdd$"],
        r#"FUNCTION ListWithout$ (rows AS STRING, which AS LONG)
    ' The list without one of its rows.
    DIM i AS LONG, all AS STRING
    FOR i = 1 TO ListCount&(rows)
        IF i <> which THEN all = ListAdd$(all, ListItem$(rows, i))
    NEXT
    ListWithout$ = all
END FUNCTION"#,
    ),
    (
        "OneRow$",
        &[],
        r#"FUNCTION OneRow$ (text AS STRING)
    ' A row has no new lines in it, and an empty one is a space.
    IF text = "" THEN OneRow$ = " " ELSE OneRow$ = Str_Replace$(text, CHR$(10), " ")
END FUNCTION"#,
    ),
    (
        "ReadFile&",
        &[],
        r#"FUNCTION ReadFile& (file AS STRING, text AS STRING)
    ' Reads a file into text. It is 0 if that fails.
    TRY
        text = System_ReadFile$(file)
        ReadFile& = -1
    CATCH problem
        ReadFile& = 0
    END TRY
END FUNCTION"#,
    ),
    (
        "StoreName$",
        &[],
        r#"FUNCTION StoreName$ (word AS STRING)
    ' The file in which the app remembers something.
    DIM i AS LONG, t AS STRING
    FOR i = 1 TO LEN(word): t = t + HEX$(ASC(word, i)): NEXT
    StoreName$ = System_DataFolder$ + LEFT$(t, 100) + ".txt"
END FUNCTION"#,
    ),
    (
        "Remember",
        &["StoreName$"],
        r#"SUB Remember (word AS STRING, text AS STRING)
    TRY
        System_WriteFile StoreName$(word), text
    CATCH problem
        Window_Toast _ERRORMESSAGE$
    END TRY
END SUB"#,
    ),
    (
        "Recall&",
        &["StoreName$", "ReadFile&"],
        r#"FUNCTION Recall& (word AS STRING, text AS STRING)
    Recall& = ReadFile&(StoreName$(word), text)
END FUNCTION"#,
    ),
    (
        "Fetch&",
        &[],
        r#"FUNCTION Fetch& (address AS STRING, text AS STRING)
    ' Gets something from the internet. It is 0 if that fails.
    TRY
        text = Http_Get$(address, 15000)
        IF Http_Status& >= 200 AND Http_Status& < 300 THEN Fetch& = -1
    CATCH problem
        Fetch& = 0
    END TRY
END FUNCTION"#,
    ),
    (
        "FromJson$",
        &[],
        r#"FUNCTION FromJson$ (text AS STRING, path AS STRING)
    ' One thing out of an answer, such as main.temp.
    DIM root AS INTEGER
    TRY
        root = Json_Parse%(text)
        FromJson$ = Json_Str$(root, path)
        Json_Free root
    CATCH problem
        FromJson$ = ""
    END TRY
END FUNCTION"#,
    ),
];

// Colors

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    /// A word of BASIC.
    Word,
    /// Something of windows and the modules.
    Window,
    Text,
    Number,
    Note,
}

/// What is colored in a line.
pub fn colors(line: &str) -> Vec<(Range<usize>, Sort)> {
    let mut all = Vec::new();
    let mut at = 0;
    while let Some(c) = line[at..].chars().next() {
        let rest = &line[at..];
        let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let (n, sort) = if c == '\'' {
            (rest.len(), Some(Sort::Note))
        } else if c == '"' {
            (rest[1..].find('"').map_or(rest.len(), |n| n + 2), Some(Sort::Text))
        } else if c.is_ascii_digit() || (c == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit())) || (c == '&' && rest[1..].starts_with(['H', 'h'])) {
            (rest[1..].find(|c: char| !c.is_ascii_alphanumeric() && c != '.').map_or(rest.len(), |n| n + 1), Some(Sort::Number))
        } else if c.is_ascii_alphabetic() || c == '_' || (c == '$' && line[..at].trim().is_empty()) {
            let n = rest[1..].find(|c: char| !is_word(c)).map_or(rest.len(), |n| n + 1);
            let word = &rest[..n];
            // The signs for the kind belong to a word.
            let sign = usize::from(rest[n..].starts_with(['$', '&', '#', '%', '!']));
            if word.eq_ignore_ascii_case("rem") { (rest.len(), Some(Sort::Note)) } else { (n + sign, crate::words::sort(word)) }
        } else {
            (c.len_utf8(), None)
        };
        all.extend(sort.map(|s| (at..at + n, s)));
        at += n;
    }
    all
}

/// The word at a place in a text.
pub fn word_at(text: &str, at: usize) -> &str {
    let is = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let at = text.floor_char_boundary(at.min(text.len()));
    let from = at - text[..at].chars().rev().take_while(|c| is(*c)).count();
    let to = at + text[at..].chars().take_while(|c| is(*c)).count();
    &text[from..to]
}

// Mistakes

/// Something that `basic` said about a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mistake {
    pub text: String,
    /// From 0.
    pub line: usize,
}

/// Finds the mistakes in what was printed: `app.bas, line 12: File not found (error 53)`.
pub fn mistakes(output: &str, file: &str) -> Vec<Mistake> {
    let one = |l: &str| {
        let (start, rest) = l.split_once(", line ")?;
        let (line, text) = rest.split_once(": ")?;
        (start.trim().rsplit('/').next()? == file).then_some(())?;
        Some(Mistake { text: text.trim().to_owned(), line: line.parse::<usize>().ok()?.checked_sub(1)? })
    };
    output.lines().filter_map(one).take(100).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::CALLS;

    fn project(steps: Vec<Step>) -> Project {
        let mut p = Project::default();
        for (name, kind) in [("price", ValueKind::Number), ("who", ValueKind::Text), ("words", ValueKind::List)] {
            p.values.push(Value { name: name.into(), kind, start: "1|2".into() });
        }
        p.pages[0].parts = Kind::ALL.iter().map(|k| Part::new(*k, format!("{}1", k.word()))).collect();
        p.pages[0].parts[1].events[0] = steps;
        p
    }

    /// The steps of a click.
    fn click(steps: Vec<Step>) -> Vec<String> {
        let made = make(&project(steps));
        assert_eq!(made.problems, []);
        assert_eq!(made.text.lines().count(), made.from.len());
        made.text.lines().skip_while(|l| *l != "SUB button1_click").skip(1).take_while(|l| *l != "END SUB").map(|l| l[4..].to_owned()).collect()
    }

    fn set(to: &str, what: &str) -> String {
        click(vec![Step::new(What::Set, &[to, what])]).remove(0)
    }

    #[test]
    fn formulas_keep_their_meaning() {
        for (to, what, want) in [
            ("price", "(1 + 2) * price - (3 - 4)", "price = (1 + 2) * price - (3 - 4)"),
            ("price", "0.07 * 10000000000", "price = 0.07# * 10000000000#"),
            ("price", "10 mod 3 * 2", "price = (10 MOD 3) * 2"),
            ("price", "--price", "price = -(-price)"),
            ("price", "check1.on * 5", "price = ABS(Window_Value#(check1) <> 0) * 5"),
            ("price", "price > 3", "price = ABS(price > 3)"),
            ("check1.on", "price", "Window_SetValue check1, price <> 0"),
            ("check1.on", "not check1.on", "Window_SetValue check1, NOT Window_Value#(check1) <> 0"),
            ("check1.on", "not (price > 1 or price) and yes", "Window_SetValue check1, NOT (price > 1 OR price <> 0) AND -1"),
            ("who", "\"a\" & price + 1", "who = \"a\" + Number$(price + 1)"),
            ("who", "\"say \\\"x\\\"\"", "who = \"say \" + CHR$(34) + \"x\" + CHR$(34)"),
            ("label1.text", "price", "Window_SetText label1, Number$(price)"),
            ("price", "count(words) + list1.count", "price = ListCount&(words) + ListCount&(Window_Items$(list1))"),
            ("who", "item(words, 2) & list1.chosen", "who = ListItem$(words, 2) + Window_Text$(list1)"),
            ("price", "random(6) * 2", "price = (INT(RND * 6) + 1) * 2"),
            ("label1.visible", "contains(who, \"a\") and exists(who)", "Window_Show label1, INSTR(who, \"a\") > 0 AND _FILEEXISTS(who) <> 0"),
            ("label1.visible", "not label1.visible", "label1_visible = NOT label1_visible: Window_Show label1, label1_visible"),
        ] {
            assert_eq!(set(to, what), want);
        }
    }

    #[test]
    fn blocks_become_blocks() {
        let mut each = Step::new(What::Repeat, &["3"]);
        let mut when = Step::new(What::If, &["price = 2"]);
        when.inside = vec![Step::new(What::Leave, &[])];
        when.other = vec![Step::new(What::Change, &["price", "-1"])];
        each.inside = vec![when];
        assert_eq!(click(vec![each]), ["FOR turn1 = 1 TO 3", "    IF price = 2 THEN", "        EXIT FOR", "    ELSE", "        price = price - 1", "    END IF", "NEXT"]);
        let count = Step::new(What::Count, &["progress1.value", "1", "9"]);
        assert_eq!(click(vec![count]), ["FOR turn1 = 1 TO 9", "    Window_SetValue progress1, turn1", "NEXT"]);
    }

    /// A project with every step and every kind of part.
    pub fn everything() -> Project {
        let mut p = project(Vec::new());
        p.own = "SUB hello\n    BEEP\nEND SUB\n".into();
        p.pages.push(Page { name: "second".into(), opens: vec![Step::new(What::Close, &[])], ..Page::default() });
        let mut all = Vec::new();
        for w in What::ALL {
            let mut s = Step::new(*w, &[]);
            for (f, k) in s.fields.iter_mut().zip(w.fields()) {
                *f = match k {
                    Field::Place => "slider1.value",
                    Field::Number => "price + 1",
                    Field::Text => "who & 1",
                    Field::Any => "2",
                    Field::Page => "second",
                    Field::List => "words",
                    Field::Timer => "timer1",
                    Field::Sound => "good",
                    Field::Own => "hello",
                    Field::Line => "a note",
                }
                .into();
            }
            if !w.inside().is_empty() {
                s.inside = vec![Step::new(What::Toast, &["who"])];
            }
            if !w.other().is_empty() {
                s.other = vec![Step::new(What::Toast, &["\"no\""])];
            }
            if *w == What::Leave {
                s = Step { inside: vec![s], ..Step::new(What::While, &["yes"]) };
            }
            if w.fields().first() == Some(&Field::List) {
                all.push(Step { fields: [&["list1".to_owned()], &s.fields[1..]].concat(), ..s.clone() });
            }
            all.push(s);
        }
        for (name, given, out, ..) in formula::FUNCTIONS {
            let args: Vec<&str> = given.replace('[', "").chars().map(|c| if c == 'n' { "2" } else if c == 't' { "who" } else { "list1" }).collect();
            all.push(Step::new(What::Set, &[if *out == Type::Text { "who" } else { "price" }, &format!("{name}({})", args.join(", "))]));
        }
        for (to, what) in [("label1.text", "who"), ("label1.visible", "not label1.visible"), ("button1.enabled", "no")] {
            all.push(Step::new(What::Set, &[to, what]));
        }
        (p.pages[0].parts[0].look, p.pages[0].parts[0].ink) = (3, Some(0xff_8000));
        for part in &mut p.pages[0].parts {
            for e in &mut part.events {
                e.push(Step::new(What::Toast, &["who"]));
            }
        }
        p.starts = all;
        p.tabs = true;
        p
    }

    /// The arguments of the call whose name ends at `at`.
    fn arguments(line: &str, at: usize) -> usize {
        let rest = &line[at..];
        let is_function = rest.starts_with('(');
        let rest = if is_function { &rest[1..] } else { rest };
        let (mut depth, mut n, mut any, mut quoted) = (0, 1, false, false);
        for c in rest.chars() {
            match c {
                '"' => quoted = !quoted,
                _ if quoted => {}
                '(' => depth += 1,
                ')' if depth == 0 => break,
                ')' => depth -= 1,
                ':' | '\'' if depth == 0 && !is_function => break,
                ',' if depth == 0 => n += 1,
                _ => {}
            }
            any |= !c.is_whitespace();
        }
        if any { n } else { 0 }
    }

    #[test]
    fn programs_only_use_calls_that_there_are() {
        let made = make(&everything());
        assert_eq!(made.problems, []);
        let mut seen = BTreeSet::new();
        for l in made.text.lines() {
            for start in ["Window_", "Dialog_", "System_"] {
                for (at, _) in l.match_indices(start) {
                    let n = l[at..].find(|c: char| !c.is_ascii_alphanumeric() && c != '_').map_or(l.len(), |n| at + n);
                    let n = n + usize::from(l[n..].starts_with(['$', '&', '#']));
                    let name = &l[at..n];
                    let call = CALLS.iter().find(|c| c.0 == name).unwrap_or_else(|| panic!("{name} in {l}"));
                    let is_alone = call.2 == 0 || l[n..].starts_with(['(', ' ']);
                    let given = if call.2 == 0 { 0 } else { arguments(l, n) };
                    assert!(is_alone && (call.1..=call.2).contains(&given), "{given} for {name} in {l}");
                    seen.insert(call.0);
                }
            }
        }
        let missing: Vec<_> = CALLS.iter().filter(|c| !seen.contains(c.0)).map(|c| c.0).collect();
        assert_eq!(missing, ["Window_ShowTabs"]);
        assert!(make(&Project { tabs: false, ..everything() }).text.contains("\nWindow_ShowTabs 0\n"));
    }

    #[test]
    fn problems_know_their_step() {
        let mut when = Step::new(What::If, &["price = 2"]);
        when.other = vec![Step::new(What::Close, &[]), Step::new(What::Set, &["price", "who"])];
        let made = make(&project(vec![Step::new(What::Leave, &[]), when]));
        let all: Vec<_> = made.problems.iter().map(|p| (p.place, p.path.clone(), p.field)).collect();
        assert_eq!(all, [(Place::Event(0, 1, 0), vec![(false, 0)], 0), (Place::Event(0, 1, 0), vec![(false, 1), (true, 1)], 1)]);
    }

    #[test]
    fn lines_know_where_they_come_from() {
        let mut p = project(vec![Step::new(What::Toast, &["who"]), Step::new(What::Own, &["hello"])]);
        p.own = "SUB hello\n    BEEP\nEND SUB\n".into();
        let made = make(&p);
        let at = |t: &str| made.text.lines().position(|l| l.trim() == t).unwrap();
        assert_eq!(made.spot(at("Window_Toast who")), Spot::Steps(Place::Event(0, 1, 0)));
        assert_eq!((made.spot(at("BEEP")), made.spot(0)), (Spot::Own(1), Spot::Program(0)));
        assert_eq!(own_subs("sub a\nSUB b (x)\nEND SUB\n  Sub c_1 ' note\nsub d ()"), ["a", "c_1", "d"]);
    }

    #[test]
    fn own_code_and_taken_over_programs_stay_as_they_are() {
        let mut p = Project { own: "SUB x\n  a = 1   ' mine\nEND SUB\n".into(), ..Project::default() };
        assert!(make(&p).text.ends_with(&format!("{OWN_MARK}\n{}", p.own)));
        p.program = Some("PRINT 1".into());
        assert_eq!(make(&p).text, "PRINT 1");
    }

    #[test]
    fn words_get_their_colors() {
        let l = "IF Window_Text$(\"a 'b\") THEN x = 3.5 ' note";
        let all: Vec<_> = colors(l).into_iter().map(|(r, s)| (&l[r], s)).collect();
        assert_eq!(all, [("IF", Sort::Word), ("Window_Text$", Sort::Window), ("\"a 'b\"", Sort::Text), ("THEN", Sort::Word), ("3.5", Sort::Number), ("' note", Sort::Note)]);
        for l in ["\"ก", "ก ข", "&HFF", "$", "_", "rem ก", "ก$"] {
            colors(l);
        }
        assert_eq!((word_at("a = LEFT$(1)", 6), word_at("ก x", 4), word_at("", 3)), ("LEFT", "x", ""));
    }

    #[test]
    fn mistakes_are_read_from_the_output() {
        let text = "7\n/home/a, b/app.bas, line 12: File not found (error 53)\nother.bas, line 3: no\napp.bas, line x: no\napp.bas, line 0: no\n";
        assert_eq!(mistakes(text, "app.bas"), [Mistake { text: "File not found (error 53)".into(), line: 11 }]);
    }
}
