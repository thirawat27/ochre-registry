//! Formulas in steps: `price * 0.07`, `"Hello " & name.text`, `tasks.count > 3 and not done.on`.
//!
//! They are read here and become a tree, which [`crate::basic`] writes in the language of the app.
//! Everything that is wrong with one is found before the app runs.

use crate::model::{Kind, Project, Type, ValueKind};

/// Parentheses inside each other, and signs in one formula.
const MAX_DEPTH: usize = 40;
const MAX_SIGNS: usize = 2000;

/// What functions take: `n` a number, `t` a text, `l` a list; those after `[` can be left out.
/// The third is what comes out.
pub const FUNCTIONS: &[(&str, &str, Type, &str, &str)] = &[
    ("round", "n[n", Type::Number, "round(x, 2)", "rounded, here to two digits after the point"),
    ("int", "n", Type::Number, "int(x)", "the whole number below"),
    ("abs", "n", Type::Number, "abs(x)", "without its sign"),
    ("sqrt", "n", Type::Number, "sqrt(x)", "the square root"),
    ("min", "nn", Type::Number, "min(a, b)", "the smaller one"),
    ("max", "nn", Type::Number, "max(a, b)", "the larger one"),
    ("random", "n", Type::Number, "random(6)", "a whole number from 1 to 6"),
    ("money", "n", Type::Text, "money(x)", "a number like 1,234.50"),
    ("fixed", "nn", Type::Text, "fixed(x, 1)", "a number with so many digits after the point"),
    ("number", "t", Type::Number, "number(field1.text)", "the number that a text begins with, or 0"),
    ("length", "t", Type::Number, "length(text)", "how many characters a text has"),
    ("upper", "t", Type::Text, "upper(text)", "in capital letters"),
    ("lower", "t", Type::Text, "lower(text)", "in small letters"),
    ("trim", "t", Type::Text, "trim(text)", "without spaces at both ends"),
    ("left", "tn", Type::Text, "left(text, 3)", "the first characters"),
    ("right", "tn", Type::Text, "right(text, 3)", "the last characters"),
    ("middle", "tnn", Type::Text, "middle(text, 2, 3)", "three characters, beginning with the second"),
    ("contains", "tt", Type::Number, "contains(text, \"a\")", "whether a text is in another one"),
    ("replace", "ttt", Type::Text, "replace(text, \"a\", \"b\")", "every a becomes b"),
    ("item", "ln", Type::Text, "item(list1, 2)", "a row of a list"),
    ("count", "l", Type::Number, "count(list1)", "how many rows a list has"),
    ("join", "lt", Type::Text, "join(list1, \", \")", "all rows in one text"),
    ("json", "tt", Type::Text, "json(text, \"main.temp\")", "one thing out of an answer from the internet"),
    ("exists", "t", Type::Number, "exists(\"/home/a.txt\")", "whether a file is there"),
    ("say", "tt", Type::Text, "say(\"Hello\", \"สวัสดี\")", "the first text in English, the second in Thai"),
    ("date", "", Type::Text, "date()", "today, as 2026-12-24"),
    ("time", "", Type::Text, "time()", "the time, as 18:30:00"),
    ("seconds", "", Type::Number, "seconds()", "seconds since midnight, with fractions"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Two {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Join,
    Same,
    Differs,
    Less,
    More,
    LessSame,
    MoreSame,
    And,
    Or,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Number(f64),
    Text(String),
    Yes(bool),
    /// A value, by its number in the project.
    Value(usize),
    /// Something of a part, both with their real names.
    Of(String, &'static str),
    /// A list, which only stands in functions.
    List(String),
    Not(Box<Expr>),
    Minus(Box<Expr>),
    Two(Two, Box<Expr>, Box<Expr>),
    /// The name in [`FUNCTIONS`].
    Call(&'static str, Vec<Expr>),
}

/// What is wrong: a sentence for `tr`, a word that it is about, and the byte in the formula.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrong {
    pub text: &'static str,
    pub word: String,
    pub at: usize,
}

type Res<T> = Result<T, Wrong>;

fn wrong<T>(text: &'static str, word: impl Into<String>, at: usize) -> Res<T> {
    Err(Wrong { text, word: word.into(), at })
}

#[derive(Clone, Debug, PartialEq)]
enum Sign {
    Number(f64),
    Text(String),
    /// With a dot in it if it is something of a part.
    Name(String),
    Other(&'static str),
}

const SIGNS: [&str; 17] = ["<=", ">=", "<>", "!=", "==", "+", "-", "*", "/", "&", "=", "<", ">", "(", ")", ",", "%"];

fn signs(text: &str) -> Res<Vec<(Sign, usize)>> {
    let mut all = Vec::new();
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        if all.len() > MAX_SIGNS {
            return wrong("The formula is too long.", "", at);
        }
        if c.is_whitespace() {
            at += c.len_utf8();
        } else if c == '"' {
            let (t, n) = quoted(rest).ok_or(Wrong { text: "A \" is missing at the end of the text.", word: String::new(), at })?;
            all.push((Sign::Text(t), at));
            at += n;
        } else if c.is_ascii_digit() || (c == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit())) {
            let n = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
            match rest[..n].parse::<f64>() {
                Ok(v) if v.is_finite() => all.push((Sign::Number(v), at)),
                _ => return wrong("This is not a number:", &rest[..n], at),
            }
            at += n;
        } else if c.is_ascii_alphabetic() {
            let n = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '_').unwrap_or(rest.len());
            all.push((Sign::Name(rest[..n].to_owned()), at));
            at += n;
        } else if let Some(s) = SIGNS.iter().find(|s| rest.starts_with(**s)) {
            all.push((Sign::Other(s), at));
            at += s.len();
        } else if let Some(s) = [('×', "*"), ('÷', "/"), ('≤', "<="), ('≥', ">="), ('≠', "<>"), ('−', "-")].iter().find(|s| s.0 == c) {
            all.push((Sign::Other(s.1), at));
            at += c.len_utf8();
        } else {
            return wrong("Texts stand between \" and \". What is this?", rest.chars().take(12).collect::<String>(), at);
        }
    }
    Ok(all)
}

/// A text between `"` with `\"`, `\\` and `\n` in it, and how many bytes it has here.
pub fn quoted(text: &str) -> Option<(String, usize)> {
    let mut out = String::new();
    let mut all = text.char_indices().skip(1);
    while let Some((i, c)) = all.next() {
        match c {
            '"' => return Some((out, i + 1)),
            '\\' => match all.next()?.1 {
                'n' => out.push('\n'),
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    None
}

/// The same the other way round.
pub fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A formula with another name for something. One that is not finished keeps what cannot be read.
pub fn rename(text: &str, old: &str, new: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let n = if c == '"' {
            quoted(rest).map_or(rest.len(), |q| q.1)
        } else if c.is_ascii_alphanumeric() {
            rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '_').unwrap_or(rest.len())
        } else {
            c.len_utf8()
        };
        let word = &rest[..n];
        let (name, of) = word.split_at(word.find('.').unwrap_or(word.len()));
        if name.eq_ignore_ascii_case(old) && !rest[n..].trim_start().starts_with('(') {
            out.extend([new, of])
        } else {
            out.push_str(word)
        }
        at += n;
    }
    out
}

struct Reader<'a> {
    project: &'a Project,
    signs: Vec<(Sign, usize)>,
    at: usize,
    depth: usize,
    end: usize,
}

/// Reads a formula and tells what comes out of it.
pub fn read(text: &str, project: &Project) -> Res<(Expr, Type)> {
    let mut r = Reader { project, signs: signs(text)?, at: 0, depth: 0, end: text.len() };
    if r.signs.is_empty() {
        return wrong("Something has to be written here.", "", 0);
    }
    let e = r.level(0)?;
    match r.signs.get(r.at) {
        None => Ok(e),
        Some((s, at)) => wrong("This does not belong here:", shown(s), *at),
    }
}

fn shown(s: &Sign) -> String {
    match s {
        Sign::Number(n) => n.to_string(),
        Sign::Text(t) => quote(t),
        Sign::Name(n) => n.clone(),
        Sign::Other(o) => (*o).to_owned(),
    }
}

/// The name of a list: a value, or a list on a page.
pub fn list(name: &str, p: &Project) -> Option<String> {
    let name = name.trim();
    if let Some(v) = p.value(name) {
        return (v.kind == ValueKind::List).then(|| v.name.clone());
    }
    p.part(name).filter(|p| p.kind == Kind::List).map(|p| p.name.clone())
}

/// Something that a step can change.
pub fn place(text: &str, p: &Project) -> Res<(Expr, Type)> {
    let (e, ty) = read(text, p)?;
    match &e {
        Expr::Value(_) => Ok((e, ty)),
        Expr::Of(part, prop) => {
            let can = p.part(part).is_some_and(|p| p.kind.properties().iter().any(|q| q.0 == *prop && q.2));
            if can { Ok((e, ty)) } else { wrong("This can only be read:", text.trim(), 0) }
        }
        _ => wrong("Choose a value or something of a part, such as label1.text.", "", 0),
    }
}

impl Reader<'_> {
    fn sign(&self) -> Option<&Sign> {
        self.signs.get(self.at).map(|s| &s.0)
    }

    fn place(&self) -> usize {
        self.signs.get(self.at).map_or(self.end, |s| s.1)
    }

    fn take(&mut self, s: &str) -> bool {
        let found = matches!(self.sign(), Some(Sign::Other(o)) if *o == s);
        self.at += usize::from(found);
        found
    }

    fn word(&mut self, w: &str) -> bool {
        let found = matches!(self.sign(), Some(Sign::Name(n)) if n.eq_ignore_ascii_case(w));
        self.at += usize::from(found);
        found
    }

    /// One of the signs between two things, on this level: the later ones bind closer.
    fn two(&mut self, level: usize) -> Option<Two> {
        let all: &[(&str, Two)] = match level {
            0 => return self.word("or").then_some(Two::Or),
            1 => return self.word("and").then_some(Two::And),
            2 => &[
                ("=", Two::Same),
                ("==", Two::Same),
                ("<>", Two::Differs),
                ("!=", Two::Differs),
                ("<=", Two::LessSame),
                (">=", Two::MoreSame),
                ("<", Two::Less),
                (">", Two::More),
            ],
            3 => &[("&", Two::Join)],
            4 => &[("+", Two::Add), ("-", Two::Sub)],
            _ => &[("*", Two::Mul), ("/", Two::Div), ("%", Two::Mod)],
        };
        if level == 5 && self.word("mod") {
            return Some(Two::Mod);
        }
        all.iter().find(|s| self.take(s.0)).map(|s| s.1)
    }

    fn level(&mut self, level: usize) -> Res<(Expr, Type)> {
        if level == 6 {
            return self.one();
        }
        if level == 2 && self.word("not") {
            self.deeper()?;
            let at = self.place();
            let (e, ty) = self.level(2)?;
            self.depth -= 1;
            number(ty, at)?;
            return Ok((Expr::Not(Box::new(e)), Type::Number));
        }
        let first = self.place();
        let (mut e, mut ty) = self.level(level + 1)?;
        while let Some(two) = self.two(level) {
            let at = self.place();
            let (b, tb) = self.level(level + 1)?;
            // A text on one side makes a text out of a sum.
            let two = if two == Two::Add && (ty == Type::Text || tb == Type::Text) { Two::Join } else { two };
            ty = match two {
                Two::Join => Type::Text,
                Two::Same | Two::Differs | Two::Less | Two::More | Two::LessSame | Two::MoreSame => {
                    if ty != tb {
                        return wrong("A number and a text cannot be compared. number(...) makes a number of a text.", "", at);
                    }
                    Type::Number
                }
                _ => {
                    number(ty, first)?;
                    number(tb, at)?;
                    Type::Number
                }
            };
            e = Expr::Two(two, Box::new(e), Box::new(b));
        }
        Ok((e, ty))
    }

    fn deeper(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH { wrong("The formula is too long.", "", self.place()) } else { Ok(()) }
    }

    fn one(&mut self) -> Res<(Expr, Type)> {
        let at = self.place();
        let Some(sign) = self.sign().cloned() else { return wrong("Something is missing at the end.", "", at) };
        self.at += 1;
        match sign {
            Sign::Number(n) => Ok((Expr::Number(n), Type::Number)),
            Sign::Text(t) => Ok((Expr::Text(t), Type::Text)),
            Sign::Other("-") => {
                self.deeper()?;
                let (e, ty) = self.one()?;
                self.depth -= 1;
                number(ty, at)?;
                Ok((Expr::Minus(Box::new(e)), Type::Number))
            }
            Sign::Other("(") => {
                self.deeper()?;
                let e = self.level(0)?;
                self.depth -= 1;
                if self.take(")") { Ok(e) } else { wrong("A ) is missing.", "", self.place()) }
            }
            Sign::Other(o) => wrong("This does not belong here:", o, at),
            Sign::Name(n) if self.take("(") => self.call(&n, at),
            Sign::Name(n) => self.name(&n, at),
        }
    }

    fn name(&self, n: &str, at: usize) -> Res<(Expr, Type)> {
        let is = |w: &[&str]| w.iter().any(|w| n.eq_ignore_ascii_case(w));
        if is(&["yes", "true"]) || is(&["no", "false"]) {
            return Ok((Expr::Yes(is(&["yes", "true"])), Type::Number));
        }
        let p = self.project;
        if let Some((part, prop)) = n.split_once('.') {
            let Some(part) = p.part(part) else { return wrong("There is no part with this name:", part, at) };
            let all = part.kind.properties();
            let Some(q) = all.iter().find(|q| q.0.eq_ignore_ascii_case(prop)) else { return wrong("The part does not have this:", n, at) };
            return Ok((Expr::Of(part.name.clone(), q.0), q.1));
        }
        if let Some(i) = p.values.iter().position(|v| v.name.eq_ignore_ascii_case(n)) {
            return match p.values[i].kind {
                ValueKind::Number => Ok((Expr::Value(i), Type::Number)),
                ValueKind::Text => Ok((Expr::Value(i), Type::Text)),
                ValueKind::List => wrong("This is a list. item(...), count(...) and join(...) read one:", n, at),
            };
        }
        if p.part(n).is_some() {
            return wrong("Say what of the part you mean, such as button1.text:", n, at);
        }
        if FUNCTIONS.iter().any(|f| f.0.eq_ignore_ascii_case(n)) {
            return wrong("A ( is missing after:", n, at);
        }
        wrong("Nothing is called this:", n, at)
    }

    fn call(&mut self, n: &str, at: usize) -> Res<(Expr, Type)> {
        let Some(f) = FUNCTIONS.iter().find(|f| f.0.eq_ignore_ascii_case(n)) else { return wrong("There is no function with this name:", n, at) };
        self.deeper()?;
        let (must, may) = f.1.split_once('[').unwrap_or((f.1, ""));
        let mut all = Vec::new();
        for (i, kind) in must.chars().chain(may.chars()).enumerate() {
            if i >= must.len() && matches!(self.sign(), Some(Sign::Other(")"))) {
                break;
            }
            if i > 0 && !self.take(",") {
                return wrong("This is written like", f.3, self.place());
            }
            let here = self.place();
            if kind == 'l' {
                let Some(Sign::Name(l)) = self.sign().cloned() else { return wrong("The name of a list is needed here.", "", here) };
                let Some(l) = list(&l, self.project) else { return wrong("There is no list with this name:", l, here) };
                self.at += 1;
                all.push(Expr::List(l));
                continue;
            }
            let (e, ty) = self.level(0)?;
            if kind == 'n' {
                number(ty, here)?;
            }
            all.push(e);
        }
        if !self.take(")") {
            return wrong("This is written like", f.3, self.place());
        }
        self.depth -= 1;
        Ok((Expr::Call(f.0, all), f.2))
    }
}

fn number(ty: Type, at: usize) -> Res<()> {
    if ty == Type::Number { Ok(()) } else { wrong("A number is needed here, not a text. number(...) makes one of a text.", "", at) }
}

/// What comes out of a tree that was read.
pub fn type_of(e: &Expr, p: &Project) -> Type {
    match e {
        Expr::Text(_) => Type::Text,
        Expr::Value(i) if p.values.get(*i).is_some_and(|v| v.kind != ValueKind::Number) => Type::Text,
        Expr::Of(part, prop) => p.part(part).and_then(|p| p.kind.properties().into_iter().find(|q| q.0 == *prop)).map_or(Type::Number, |q| q.1),
        Expr::Two(Two::Join, ..) => Type::Text,
        Expr::Call(f, _) => FUNCTIONS.iter().find(|x| x.0 == *f).map_or(Type::Number, |x| x.2),
        _ => Type::Number,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Part, Value};

    fn project() -> Project {
        let mut p = Project::default();
        for (name, kind) in [("price", ValueKind::Number), ("who", ValueKind::Text), ("words", ValueKind::List)] {
            p.values.push(Value { name: name.into(), kind, start: String::new() });
        }
        p.pages[0].parts = vec![Part::new(Kind::Label, "total".into()), Part::new(Kind::List, "tasks".into())];
        p
    }

    fn ok(t: &str) -> (Expr, Type) {
        read(t, &project()).unwrap_or_else(|w| panic!("{t}: {w:?}"))
    }

    #[test]
    fn signs_bind_as_in_school() {
        let n = |n| Box::new(Expr::Number(n));
        assert_eq!(ok("1 + 2 * 3").0, Expr::Two(Two::Add, n(1.0), Box::new(Expr::Two(Two::Mul, n(2.0), n(3.0)))));
        assert_eq!(ok("(1 + 2) × 3").0, Expr::Two(Two::Mul, Box::new(Expr::Two(Two::Add, n(1.0), n(2.0))), n(3.0)));
        assert!(matches!(ok("not price > 3 and yes").0, Expr::Two(Two::And, a, _) if matches!(*a, Expr::Not(_))));
        assert!(matches!(ok("10 - 3 - 2").0, Expr::Two(Two::Sub, _, b) if *b == Expr::Number(2.0)));
    }

    #[test]
    fn kinds_come_out_right() {
        assert_eq!(ok("price * 1.07").1, Type::Number);
        assert_eq!(ok("\"a\" + price").1, Type::Text);
        assert_eq!(ok("Total.TEXT & 5").1, Type::Text);
        assert_eq!(ok("tasks.count = 0 or who = \"x\"").1, Type::Number);
        assert_eq!(ok("item(tasks, tasks.choice) & join(words, \", \")").1, Type::Text);
        assert_eq!(ok("round(price)").1, ok("round(price, 2)").1);
        let (e, ty) = ok("json(who, \"a\") & date()");
        assert_eq!(type_of(&e, &project()), ty);
    }

    #[test]
    fn mistakes_are_told_with_their_place() {
        let bad = |t: &str| read(t, &project()).unwrap_err();
        for t in [
            "",
            "1 +",
            "(1",
            "1 2",
            "\"a",
            "who * 2",
            "price = who",
            "nothing",
            "total",
            "total.color",
            "words",
            "round()",
            "round(1,2,3)",
            "abs(who)",
            "foo(1)",
            "item(price, 1)",
            "1..2",
            "ก",
            "round",
        ] {
            bad(t);
        }
        assert_eq!((bad("price + who * 2").at, bad("1 + nix").at, bad("1 + nix").word.as_str()), (8, 4, "nix"));
        bad(&"(".repeat(5000));
        bad(&"-".repeat(5000));
        bad(&"not ".repeat(3000));
    }

    #[test]
    fn only_some_things_can_be_changed() {
        let p = project();
        assert!(place("price", &p).is_ok() && place("total.text", &p).is_ok() && place("tasks.choice", &p).is_ok());
        assert!(place("tasks.count", &p).is_err() && place("5", &p).is_err() && place("words", &p).is_err());
    }

    #[test]
    fn texts_survive_their_quotes() {
        for t in ["", "a\"b", "back\\slash", "two\nlines", "ก่อน"] {
            let q = quote(t);
            assert_eq!(quoted(&q), Some((t.to_owned(), q.len())));
        }
        assert_eq!(quoted("\"abc"), None);
        assert_eq!(rename("a.a + \"a\" & A", "a", "b"), "b.a + \"a\" & b");
        assert_eq!(rename("count(count) \"open", "count", "n"), "count(n) \"open");
    }
}
