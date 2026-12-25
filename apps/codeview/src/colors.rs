//! Finds the parts of source code that get a color. It goes through a text line by line and only
//! remembers for each one how it begins, so that a change needs little work.

use std::hash::{DefaultHasher, Hasher};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Plain,
    Basic,
    Rust,
    C,
    JavaScript,
    Python,
    Json,
    Toml,
    Markdown,
    Shell,
    Sql,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Comment,
    Text,
    Number,
    Keyword,
    /// A type, or a value that the language knows.
    Type,
    /// What is called.
    Function,
    /// The name before a value, and titles.
    Name,
}

pub type Part = (Range<usize>, Kind);

/// How a line begins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Normal,
    /// In this many comments that lie in each other.
    Comment(u8),
    /// In a text that ends with this letter, or with three of them.
    Text(u8, bool),
    /// In a raw text that ends with a quote and this many `#`.
    Raw(u8),
    /// Between two lines with this letter three times.
    Fence(u8),
}

/// Longer lines stay as they are.
const LONGEST: usize = 16 << 10;

const BASIC_WORDS: &str = "and as beep call case chdir circle close cls color const data declare def defdbl defint deflng defsng defstr dim do double draw \
    else elseif end erase error exit field files for function get gosub goto if imp input integer is kill let line locate long loop lprint lset \
    mkdir mod name next not off on open option or out paint palette play preset print pset put randomize read redim resume restore return rmdir rset \
    run screen seek select shared single sleep sound static step stop string sub swap system then timer to type until using view wait wend while \
    width window write xor";
const RUST_WORDS: &str = "as async await break const continue crate dyn else enum extern fn for if impl in let loop match mod move mut pub ref return self \
    static struct super trait type union unsafe use where while";
const RUST_TYPES: &str = "bool char f32 f64 i8 i16 i32 i64 i128 isize str u8 u16 u32 u64 u128 usize true false Self";
const C_WORDS: &str = "alignas alignof auto break case class const constexpr continue default delete do else enum extern for goto if inline namespace new \
    operator private protected public register restrict return sizeof static static_assert struct switch template this throw try catch typedef typeof \
    union using virtual volatile while";
const C_TYPES: &str = "bool char double float int long short signed size_t ssize_t unsigned void true false NULL nullptr int8_t int16_t int32_t int64_t \
    uint8_t uint16_t uint32_t uint64_t uintptr_t intptr_t FILE";
const JS_WORDS: &str = "abstract as async await break case catch class const continue debugger declare default delete do else enum export extends finally for \
    from function get if implements import in instanceof interface let new of private protected public readonly return set static super switch this \
    throw try type typeof var void while with yield";
const JS_TYPES: &str = "true false null undefined NaN Infinity any boolean never number object string unknown";
const PYTHON_WORDS: &str = "and as assert async await break case class continue def del elif else except finally for from global if import in is lambda match \
    nonlocal not or pass raise return try while with yield";
const PYTHON_TYPES: &str = "True False None bool bytes dict float int list object self set str tuple";
const SHELL_WORDS: &str = "alias break case continue do done elif else esac exit export fi for function if in local read return set shift source then trap \
    unset until while";
const SQL_WORDS: &str = "abort add after all alter analyze and as asc attach autoincrement before begin between by cascade case cast check collate column \
    commit conflict constraint create cross current_date current_time current_timestamp database default deferrable delete desc detach distinct do drop \
    each else end escape except exists explain fail filter following for foreign from full generated glob group having if ignore immediate in index \
    indexed inner insert instead intersect into is isnull join key left like limit match natural no not nothing notnull nulls of offset on or order \
    outer over partition plan pragma preceding primary query raise range recursive references regexp reindex release rename replace restrict returning \
    right rollback row rows savepoint select set strict table temp temporary then to transaction trigger unbounded union unique update using vacuum \
    values view virtual when where window with without";
const SQL_TYPES: &str = "integer int real text blob numeric null true false varchar char boolean date datetime float double";

impl Language {
    /// By the ending or the name of a file.
    pub fn of(path: &str) -> Self {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase();
        if name.starts_with("dockerfile") || name == "makefile" || name == ".profile" {
            return Self::Shell;
        }
        match name.rsplit_once('.').map_or("", |(_, end)| end) {
            "bas" | "bi" | "bm" => Self::Basic,
            "rs" => Self::Rust,
            "c" | "h" | "cc" | "cpp" | "hpp" | "cxx" | "hh" => Self::C,
            "js" | "mjs" | "cjs" | "ts" | "jsx" | "tsx" => Self::JavaScript,
            "py" | "pyw" => Self::Python,
            "json" | "webmanifest" => Self::Json,
            "toml" | "ini" | "conf" | "lock" => Self::Toml,
            "md" | "markdown" => Self::Markdown,
            "sh" | "bash" | "yml" | "yaml" => Self::Shell,
            "sql" => Self::Sql,
            _ => Self::Plain,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Plain => "Text",
            Self::Basic => "BASIC",
            Self::Rust => "Rust",
            Self::C => "C",
            Self::JavaScript => "JavaScript",
            Self::Python => "Python",
            Self::Json => "JSON",
            Self::Toml => "TOML",
            Self::Markdown => "Markdown",
            Self::Shell => "Shell",
            Self::Sql => "SQL",
        }
    }

    /// What begins a comment up to the end of the line.
    pub fn comment(self) -> Option<&'static str> {
        match self {
            Self::Basic => Some("'"),
            Self::Rust | Self::C | Self::JavaScript => Some("//"),
            Self::Python | Self::Toml | Self::Shell => Some("#"),
            Self::Sql => Some("--"),
            Self::Plain | Self::Json | Self::Markdown => None,
        }
    }

    fn has_blocks(self) -> bool {
        matches!(self, Self::Rust | Self::C | Self::JavaScript | Self::Sql)
    }

    fn quotes(self) -> &'static [u8] {
        match self {
            Self::Basic | Self::Json | Self::Rust => b"\"",
            Self::C | Self::Toml | Self::Shell | Self::Sql | Self::Python => b"\"'",
            Self::JavaScript => b"\"'`",
            Self::Plain | Self::Markdown => b"",
        }
    }

    /// Whether a word means something in this language.
    fn word(self, w: &str) -> Option<Kind> {
        let has = |list: &str, w: &str| list.split_ascii_whitespace().any(|k| k == w);
        let of = |words: &str, types: &str, w: &str| {
            if has(words, w) { Some(Kind::Keyword) } else { has(types, w).then_some(Kind::Type) }
        };
        match self {
            Self::Basic => of(BASIC_WORDS, "", &w.trim_end_matches(['$', '%', '&', '!', '#']).to_ascii_lowercase()),
            Self::Rust => of(RUST_WORDS, RUST_TYPES, w).or_else(|| w.starts_with(|c: char| c.is_ascii_uppercase()).then_some(Kind::Type)),
            Self::C => of(C_WORDS, C_TYPES, w),
            Self::JavaScript => of(JS_WORDS, JS_TYPES, w),
            Self::Python => of(PYTHON_WORDS, PYTHON_TYPES, w),
            Self::Json => of("", "true false null", w),
            Self::Toml => of("", "true false", w),
            Self::Shell => of(SHELL_WORDS, "true false", w),
            Self::Sql => of(SQL_WORDS, SQL_TYPES, &w.to_ascii_lowercase()),
            Self::Plain | Self::Markdown => None,
        }
    }

    /// The parts of a line that have a color, in order, and how the next line begins.
    pub fn parts(self, line: &str, state: State) -> (Vec<Part>, State) {
        if self == Self::Plain || line.len() > LONGEST {
            return (Vec::new(), state);
        }
        if self == Self::Markdown {
            return markdown(line, state);
        }
        let mut s = Scan { lang: self, line, b: line.as_bytes(), at: 0, state, parts: Vec::new() };
        s.run();
        (s.parts, s.state)
    }
}

struct Scan<'a> {
    lang: Language,
    line: &'a str,
    b: &'a [u8],
    at: usize,
    state: State,
    parts: Vec<Part>,
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

impl Scan<'_> {
    fn has(&self, what: &str) -> bool {
        self.b[self.at..].starts_with(what.as_bytes())
    }

    fn put(&mut self, from: usize, kind: Kind) {
        if self.at > from {
            self.parts.push((from..self.at, kind));
        }
    }

    fn run(&mut self) {
        let from = 0;
        match self.state {
            State::Comment(_) => {
                self.block();
                self.put(from, Kind::Comment);
            }
            State::Text(quote, triple) => {
                self.text(quote, triple);
                self.put(from, Kind::Text);
            }
            State::Raw(n) => {
                self.raw(n);
                self.put(from, Kind::Text);
            }
            State::Normal | State::Fence(_) => {}
        }
        while self.at < self.b.len() {
            self.one();
        }
    }

    /// To the end of a comment that may go on in the next line.
    fn block(&mut self) {
        let State::Comment(mut depth) = self.state else { return };
        while self.at < self.b.len() {
            if self.has("*/") {
                self.at += 2;
                depth -= 1;
                if depth == 0 {
                    self.state = State::Normal;
                    return;
                }
            } else if self.has("/*") && self.lang == Language::Rust {
                self.at += 2;
                depth = depth.saturating_add(1);
            } else {
                self.at += 1;
            }
        }
        self.state = State::Comment(depth);
    }

    /// To the end of a text. `at` is behind its first quote.
    fn text(&mut self, quote: u8, triple: bool) {
        // In these a quote is written by writing it twice, and `\` is a letter.
        let doubled = matches!(self.lang, Language::Basic | Language::Sql);
        let plain = doubled || (quote == b'\'' && matches!(self.lang, Language::Toml | Language::Shell));
        while self.at < self.b.len() {
            let c = self.b[self.at];
            if c == b'\\' && !plain {
                self.at = (self.at + 2).min(self.b.len());
                while !self.line.is_char_boundary(self.at) {
                    self.at += 1;
                }
                if self.at == self.b.len() && self.b.ends_with(b"\\") && !triple {
                    // The line goes on.
                    self.state = State::Text(quote, false);
                    return;
                }
                continue;
            }
            self.at += 1;
            if c != quote {
                continue;
            }
            if triple {
                if self.b[self.at..].starts_with(&[quote, quote]) {
                    self.at += 2;
                    self.state = State::Normal;
                    return;
                }
            } else if doubled && self.b.get(self.at) == Some(&quote) {
                self.at += 1;
            } else {
                self.state = State::Normal;
                return;
            }
        }
        let goes_on = triple || quote == b'`' || matches!(self.lang, Language::Rust | Language::Shell | Language::Sql);
        self.state = if goes_on { State::Text(quote, triple) } else { State::Normal };
    }

    fn raw(&mut self, n: u8) {
        let end = format!("\"{}", "#".repeat(usize::from(n)));
        let found = self.line.get(self.at..).and_then(|l| l.find(&end));
        self.at = found.map_or(self.b.len(), |i| self.at + i + end.len());
        self.state = if found.is_some() { State::Normal } else { State::Raw(n) };
    }

    fn one(&mut self) {
        let (from, c, lang) = (self.at, self.b[self.at], self.lang);
        let alone = from == 0 || !is_word(self.b[from - 1]);
        let comment = lang.comment().is_some_and(|m| self.has(m)) && (lang != Language::Shell || from == 0 || self.b[from - 1].is_ascii_whitespace());
        let remark = lang == Language::Basic && alone && self.b[from..].get(..3).is_some_and(|w| w.eq_ignore_ascii_case(b"rem"));
        if comment || (remark && self.b.get(from + 3).is_none_or(|b| !is_word(*b))) {
            self.at = self.b.len();
            return self.put(from, Kind::Comment);
        }
        if lang.has_blocks() && self.has("/*") {
            self.at += 2;
            self.state = State::Comment(1);
            self.block();
            return self.put(from, Kind::Comment);
        }
        if lang == Language::C && c == b'#' && self.line[..from].trim().is_empty() {
            self.at += 1;
            while self.at < self.b.len() && (self.b[self.at] == b' ' || is_word(self.b[self.at])) && !(self.b[self.at] == b' ' && self.at > from + 2) {
                self.at += 1;
            }
            return self.put(from, Kind::Keyword);
        }
        if lang == Language::Rust && self.rust_only(alone) {
            return;
        }
        if lang == Language::Shell && c == b'$' {
            self.at += 1;
            if self.b.get(self.at) == Some(&b'{') {
                self.at += self.line[self.at..].find('}').map_or(1, |i| i + 1);
            } else {
                self.skip_word();
            }
            return self.put(from, Kind::Type);
        }
        if lang.quotes().contains(&c) {
            let triple = matches!(lang, Language::Python | Language::Toml) && self.b[from..].starts_with(&[c; 3]);
            self.at += if triple { 3 } else { 1 };
            self.text(c, triple);
            let is_key = lang == Language::Json && self.line[self.at..].trim_start().starts_with(':');
            return self.put(from, if is_key { Kind::Name } else { Kind::Text });
        }
        if c.is_ascii_digit() && alone {
            while self.at < self.b.len() && (is_word(self.b[self.at]) || (self.b[self.at] == b'.' && self.b.get(self.at + 1).is_some_and(u8::is_ascii_digit))) {
                self.at += 1;
            }
            return self.put(from, Kind::Number);
        }
        if is_word(c) {
            self.skip_word();
            if lang == Language::Basic && self.b.get(self.at).is_some_and(|b| b"$%&!#".contains(b)) {
                self.at += 1;
            }
            let word = &self.line[from..self.at];
            let after = self.line[self.at..].trim_start();
            let kind = lang.word(word).or_else(|| {
                let called = after.starts_with('(') || (lang == Language::Rust && after.starts_with("!") && !after.starts_with("!="));
                let calls = called && !matches!(lang, Language::Toml | Language::Json);
                calls.then_some(Kind::Function)
            });
            let named = lang == Language::Toml
                && self.line[..from].trim_matches(|c: char| c.is_ascii_whitespace() || c == '.' || c == '-').chars().all(is_name)
                && !self.line[..from].contains('=')
                && (after.starts_with(['=', '.', '-']) || self.line.trim_start().starts_with('['));
            if let Some(kind) = if named { Some(Kind::Name) } else { kind } {
                self.put(from, kind);
            }
            return;
        }
        self.at += 1;
    }

    fn skip_word(&mut self) {
        while self.b.get(self.at).is_some_and(|b| is_word(*b)) {
            self.at += 1;
        }
    }

    /// Lifetimes, letters in quotes, raw texts and attributes.
    fn rust_only(&mut self, alone: bool) -> bool {
        let (from, rest) = (self.at, &self.b[self.at..]);
        if rest[0] == b'\'' {
            let mut letters = self.line[from + 1..].char_indices();
            let first = letters.next().map(|(_, c)| c);
            let end = if first == Some('\\') {
                self.line[from + 2..].char_indices().skip(1).find(|(_, c)| *c == '\'').map(|(i, _)| from + 3 + i)
            } else {
                letters.next().filter(|(_, c)| *c == '\'').map(|(i, _)| from + 2 + i)
            };
            if let Some(end) = end {
                self.at = end;
                self.put(from, Kind::Text);
            } else {
                self.at += 1;
                self.skip_word();
                self.put(from, Kind::Type);
            }
            return true;
        }
        let skip = usize::from(rest[0] == b'b');
        if alone && rest.get(skip) == Some(&b'r') {
            let hashes = rest[skip + 1..].iter().take_while(|b| **b == b'#').count();
            if hashes < 200 && rest.get(skip + 1 + hashes) == Some(&b'"') {
                self.at += skip + hashes + 2;
                self.raw(hashes as u8);
                self.put(from, Kind::Text);
                return true;
            }
        }
        if rest.starts_with(b"#[") || rest.starts_with(b"#![") {
            self.at += self.line[from..].find(']').map_or(rest.len(), |i| i + 1);
            self.put(from, Kind::Name);
            return true;
        }
        false
    }
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '[' | '"')
}

fn markdown(line: &str, state: State) -> (Vec<Part>, State) {
    let trimmed = line.trim_start();
    let fence = b"`~".iter().copied().find(|f| trimmed.as_bytes().starts_with(&[*f; 3]));
    match (state, fence) {
        (State::Fence(f), Some(g)) if f == g => return (vec![(0..line.len(), Kind::Comment)], State::Normal),
        (State::Fence(_), _) => return (if line.is_empty() { Vec::new() } else { vec![(0..line.len(), Kind::Text)] }, state),
        (_, Some(f)) => return (vec![(0..line.len(), Kind::Comment)], State::Fence(f)),
        _ => {}
    }
    let level = trimmed.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&level) && trimmed[level..].starts_with([' ', '\t']) {
        return (vec![(0..line.len(), Kind::Name)], State::Normal);
    }
    let mut parts = Vec::new();
    let lead = line.len() - trimmed.len();
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    let mark = if trimmed.starts_with(['-', '*', '+', '>']) && trimmed[1..].starts_with(' ') {
        1
    } else if digits > 0 && trimmed[digits..].starts_with(". ") {
        digits + 1
    } else {
        0
    };
    if mark > 0 {
        parts.push((lead..lead + mark, Kind::Keyword));
    }
    let mut at = lead + mark;
    while let Some(i) = line[at..].find(['`', '[']) {
        let from = at + i;
        let rest = &line[from + 1..];
        let end = if line[from..].starts_with('`') {
            rest.find('`').map(|e| (from + e + 2, Kind::Text))
        } else {
            rest.find("](").and_then(|m| Some((from + 1 + m + rest[m..].find(')')? + 1, Kind::Function)))
        };
        at = match end {
            Some((end, kind)) => {
                parts.push((from..end, kind));
                end
            }
            None => from + 1,
        };
    }
    (parts, State::Normal)
}

/// Remembers how the lines of a text begin.
#[derive(Default)]
pub struct Colors {
    language: Language,
    version: Option<u64>,
    /// How each line begins, as far as it was asked for.
    begins: Vec<State>,
    /// What those lines were that another one begins below.
    known: Vec<u64>,
}

fn mark_of(line: &str) -> u64 {
    let mut h = DefaultHasher::new();
    h.write(line.as_bytes());
    h.finish()
}

impl Colors {
    pub fn new(language: Language) -> Self {
        Self { language, ..Self::default() }
    }

    pub fn language(&self) -> Language {
        self.language
    }

    pub fn set_language(&mut self, language: Language) {
        if self.language != language {
            *self = Self::new(language);
        }
    }

    /// Looks which line is the first that has changed. What was found above it stays.
    pub fn changed(&mut self, version: u64, lines: &[String]) {
        if self.version == Some(version) {
            return;
        }
        self.version = Some(version);
        let same = self.known.iter().zip(lines).take_while(|(k, l)| **k == mark_of(l)).count();
        self.known.truncate(same);
        self.begins.truncate(same + 1);
    }

    /// The parts of one of the lines.
    pub fn of(&mut self, lines: &[String], line: usize) -> Vec<Part> {
        if self.language == Language::Plain {
            return Vec::new();
        }
        if self.begins.is_empty() {
            self.begins.push(State::Normal);
        }
        while self.begins.len() <= line {
            let i = self.begins.len() - 1;
            let next = self.language.parts(&lines[i], self.begins[i]).1;
            self.begins.push(next);
            self.known.push(mark_of(&lines[i]));
        }
        self.language.parts(&lines[line], self.begins[line]).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Language::*;

    /// The colored parts of some lines, as text.
    fn parts(lang: Language, text: &str) -> Vec<(String, Kind)> {
        let (mut state, mut all) = (State::Normal, Vec::new());
        for l in text.split('\n') {
            let (parts, next) = lang.parts(l, state);
            assert!(parts.windows(2).all(|w| w[0].0.end <= w[1].0.start), "{l}: {parts:?}");
            all.extend(parts.into_iter().map(|(r, k)| (l[r].to_owned(), k)));
            state = next;
        }
        all
    }

    fn of(lang: Language, text: &str, kind: Kind) -> Vec<String> {
        parts(lang, text).into_iter().filter(|p| p.1 == kind).map(|p| p.0).collect()
    }

    #[test]
    fn the_ending_tells_the_language() {
        assert_eq!([Language::of("/a/B.BAS"), Language::of("x.tar.json"), Language::of("Makefile"), Language::of("a.b/c")], [Basic, Json, Shell, Plain]);
    }

    #[test]
    fn basic_does_not_look_at_capital_letters() {
        let t = "PRINT \"a \"\"b\"\"\"; n% ' it's\nRem all\nremark = 1";
        assert_eq!(of(Basic, t, Kind::Keyword), ["PRINT"]);
        assert_eq!(of(Basic, t, Kind::Text), ["\"a \"\"b\"\"\""]);
        assert_eq!(of(Basic, t, Kind::Comment), ["' it's", "Rem all"]);
        // A text ends with its line.
        assert_eq!(of(Basic, "a$ = \"open\nprint", Kind::Keyword), ["print"]);
    }

    #[test]
    fn rust_has_comments_in_comments_and_raw_texts() {
        let t = "/* a /* b */\n c */ let x: &'a str = r#\"q\"u\n\"#; 'x' '\\'' b\"z\" 0x1f 1..2";
        assert_eq!(of(Rust, t, Kind::Comment), ["/* a /* b */", " c */"]);
        assert_eq!(of(Rust, t, Kind::Text), ["r#\"q\"u", "\"#", "'x'", "'\\''", "\"z\""]);
        assert_eq!(of(Rust, t, Kind::Type), ["'a", "str"]);
        assert_eq!(of(Rust, t, Kind::Number), ["0x1f", "1", "2"]);
        assert_eq!(of(Rust, "#[test]\nprintln!(\"\") a != b", Kind::Function), ["println"]);
    }

    #[test]
    fn long_texts_go_on() {
        assert_eq!(of(Python, "a = '''x\ny''' + 1", Kind::Text), ["'''x", "y'''"]);
        assert_eq!(of(JavaScript, "`a\nb` + c", Kind::Text), ["`a", "b`"]);
        assert_eq!(of(C, "\"a\\\nb\" + 1", Kind::Text), ["\"a\\", "b\""]);
        assert_eq!(of(C, "\"open\nint x", Kind::Type), ["int"]);
    }

    #[test]
    fn names_before_values() {
        assert_eq!(of(Json, "{\"a\" : \"b\", \"c\":[1.5e3, true]}", Kind::Name), ["\"a\"", "\"c\""]);
        assert_eq!(of(Json, "{\"a\" : \"b\"}", Kind::Text), ["\"b\""]);
        assert_eq!(of(Toml, "[a.b]\nkey = \"v\" # c", Kind::Name), ["a", "b", "key"]);
        assert_eq!(of(Toml, "key = word", Kind::Name), ["key"]);
    }

    #[test]
    fn shell_and_sql() {
        assert_eq!(of(Shell, "if a#b; then echo ${x} $y # z", Kind::Type), ["${x}", "$y"]);
        assert_eq!(of(Shell, "if a#b; then echo ${x} $y # z", Kind::Comment), ["# z"]);
        assert_eq!(of(Sql, "SELECT 'it''s' -- c\nFrom t", Kind::Keyword), ["SELECT", "From"]);
        assert_eq!(of(Sql, "SELECT 'it''s'", Kind::Text), ["'it''s'"]);
    }

    #[test]
    fn markdown_has_blocks_of_code() {
        let t = "# Title\n```sh\nif # no\n```\n- a `b` [c](d) [e";
        assert_eq!(of(Markdown, t, Kind::Name), ["# Title"]);
        assert_eq!(of(Markdown, t, Kind::Text), ["if # no", "`b`"]);
        assert_eq!(of(Markdown, t, Kind::Function), ["[c](d)"]);
        assert_eq!(of(Markdown, t, Kind::Keyword), ["-"]);
    }

    #[test]
    fn anything_can_be_colored() {
        let odd = [
            "",
            "\\",
            "'",
            "\"\\",
            "'\\",
            "'ก",
            "'ก'",
            "'\\ก'",
            "r#",
            "br##\"",
            "#[",
            "${",
            "$",
            "/*",
            "*/",
            "`",
            "[",
            "](",
            "\"\"\"",
            "1.",
            "ก\\ก\"",
            "b",
            "b'",
            "#",
            "\"ก\\",
        ];
        let all = [Plain, Basic, Rust, C, JavaScript, Python, Json, Toml, Markdown, Shell, Sql];
        for lang in all {
            for a in odd {
                for b in odd {
                    parts(lang, &format!("{a}{b}\n{b} {a}"));
                }
            }
        }
        assert!(Rust.parts(&"1 ".repeat(LONGEST), State::Normal).0.is_empty());
    }

    #[test]
    fn a_change_is_seen_below() {
        let mut lines: Vec<String> = ["a", "b */ let", "let"].map(String::from).to_vec();
        let mut c = Colors::new(Rust);
        c.changed(1, &lines);
        assert_eq!(c.of(&lines, 2), [(0..3, Kind::Keyword)]);
        lines[0] = "/* a".into();
        c.changed(2, &lines);
        assert_eq!(c.of(&lines, 1)[0], (0..4, Kind::Comment));
        assert_eq!(c.of(&lines, 2), [(0..3, Kind::Keyword)]);
    }
}
