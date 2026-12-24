//! Puts JSON into a form that is easy to read. Numbers and texts stay as they were written, and so
//! does the order of the fields. Nothing here calls itself, so no depth is too deep for the stack.

use std::ops::Range;

/// Deeper ones are not read: nobody writes them, besides to break something.
const DEEPEST: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Open(u8),
    Close(u8),
    Comma,
    Colon,
    Text,
    /// A number, `true`, `false` or `null`.
    Word,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: Kind,
    pub at: Range<usize>,
}

/// Where a text stops being JSON.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wrong {
    pub at: usize,
}

fn text_end(b: &[u8], start: usize) -> Result<usize, Wrong> {
    let mut i = start + 1;
    loop {
        match b.get(i) {
            Some(b'"') => return Ok(i + 1),
            Some(b'\\') => match b.get(i + 1) {
                Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => i += 2,
                Some(b'u') if b.get(i + 2..i + 6).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)) => i += 6,
                _ => return Err(Wrong { at: i }),
            },
            Some(c) if *c >= 0x20 => i += 1,
            _ => return Err(Wrong { at: i.min(b.len()) }),
        }
    }
}

fn is_number(w: &str) -> bool {
    let w = w.strip_prefix('-').unwrap_or(w);
    let (rest, power) = w.split_once(['e', 'E']).map_or((w, None), |(a, b)| (a, Some(b)));
    let (whole, part) = rest.split_once('.').map_or((rest, None), |(a, b)| (a, Some(b)));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let power_fits = power.is_none_or(|p| digits(p.strip_prefix(['+', '-']).unwrap_or(p)));
    digits(whole) && (whole.len() == 1 || !whole.starts_with('0')) && part.is_none_or(digits) && power_fits
}

/// The parts of a text that is JSON as a whole.
pub fn tokens(s: &str) -> Result<Vec<Token>, Wrong> {
    let b = s.as_bytes();
    let mut out: Vec<Token> = Vec::new();
    let mut open: Vec<u8> = Vec::new();
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        if matches!(c, b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
            continue;
        }
        let before = out.last().map(|t| t.kind);
        // A key stands after the opening or a comma of an object, and a value everywhere else
        // where there is none before it.
        let in_object = open.last() == Some(&b'{');
        let wants_key = in_object && matches!(before, Some(Kind::Open(_) | Kind::Comma));
        let wants_value = !wants_key && (before.is_none() || matches!(before, Some(Kind::Open(_) | Kind::Comma | Kind::Colon)));
        let has_key = in_object && out.len() >= 2 && !matches!(out[out.len() - 2].kind, Kind::Colon) && before == Some(Kind::Text);
        let (kind, end) = match c {
            b'{' | b'[' if wants_value && open.len() < DEEPEST => {
                open.push(c);
                (Kind::Open(c), i + 1)
            }
            b'}' | b']' if !matches!(before, Some(Kind::Comma | Kind::Colon)) && !has_key && open.last() == Some(&(c - 2)) => {
                open.pop();
                (Kind::Close(c), i + 1)
            }
            b',' if !open.is_empty() && !wants_key && !wants_value && !has_key => (Kind::Comma, i + 1),
            b':' if has_key => (Kind::Colon, i + 1),
            b'"' if wants_key || wants_value => (Kind::Text, text_end(b, i)?),
            b'-' | b'0'..=b'9' | b'a'..=b'z' if wants_value => {
                let end = i + b[i..].iter().take_while(|c| c.is_ascii_alphanumeric() || b"+-.".contains(c)).count();
                if !matches!(&s[i..end], "true" | "false" | "null") && !is_number(&s[i..end]) {
                    return Err(Wrong { at: i });
                }
                (Kind::Word, end)
            }
            _ => return Err(Wrong { at: i }),
        };
        out.push(Token { kind, at: i..end });
        i = end;
    }
    if out.is_empty() || !open.is_empty() { Err(Wrong { at: b.len() }) } else { Ok(out) }
}

/// The same JSON with a line for each thing.
pub fn pretty(s: &str) -> Result<String, Wrong> {
    let all = tokens(s)?;
    let mut out = String::with_capacity(s.len() * 2);
    let mut depth = 0;
    let line = |out: &mut String, depth: usize| {
        out.push('\n');
        // Very deep ones would become much larger than they are.
        (0..depth.min(64)).for_each(|_| out.push_str("  "));
    };
    for (i, t) in all.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| all[i].kind);
        match t.kind {
            Kind::Close(_) => {
                depth -= 1;
                if !matches!(before, Some(Kind::Open(_))) {
                    line(&mut out, depth);
                }
            }
            Kind::Comma | Kind::Colon => {}
            _ if matches!(before, Some(Kind::Open(_) | Kind::Comma)) => line(&mut out, depth),
            _ => {}
        }
        out.push_str(&s[t.at.clone()]);
        match t.kind {
            Kind::Open(_) => depth += 1,
            Kind::Colon => out.push(' '),
            _ => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_gets_lines() {
        let s = r#"{"a":[1,-2.50e+3,true,null],"b":{},"c":[],"d":{"e":"x, {y}: \"z\" \u0e01 ก"}}"#;
        let want = "{\n  \"a\": [\n    1,\n    -2.50e+3,\n    true,\n    null\n  ],\n  \"b\": {},\n  \"c\": [],\n  \"d\": {\n    \"e\": \"x, {y}: \\\"z\\\" \\u0e01 ก\"\n  }\n}";
        assert_eq!(pretty(s).unwrap(), want);
        assert_eq!(pretty(want).unwrap(), want);
        assert_eq!([pretty(" 5 "), pretty("\"a\"")], [Ok("5".into()), Ok("\"a\"".into())]);
    }

    #[test]
    fn what_is_no_json_says_where() {
        let bad = [
            ("", 0),
            ("  ", 2),
            ("{", 1),
            ("[1,]", 3),
            ("[1 2]", 3),
            ("{\"a\"}", 4),
            ("{\"a\":}", 5),
            ("{\"a\" 1}", 5),
            ("{1:2}", 1),
            ("{\"a\":1,}", 7),
            ("[1]]", 3),
            ("[1}", 2),
            ("01", 0),
            ("1.", 0),
            ("nul", 0),
            ("\"a", 2),
            ("\"\\x\"", 1),
            ("\"\\u12\"", 1),
            ("\"a\nb\"", 2),
            ("1 2", 2),
            (",", 0),
            ("{\"a\":1 \"b\":2}", 7),
            ("{\"a\":\"b\":1}", 8),
            ("[\"a\":1]", 4),
            ("{\"a\",1}", 4),
            ("-", 0),
        ];
        for (s, at) in bad {
            assert_eq!(pretty(s), Err(Wrong { at }), "{s}");
        }
    }

    #[test]
    fn depth_and_damage_do_no_harm() {
        let deep = |n: usize| "[".repeat(n) + &"]".repeat(n);
        assert!(pretty(&deep(DEEPEST)).is_ok());
        assert_eq!(pretty(&deep(100_000)), Err(Wrong { at: DEEPEST }));
        let s = r#"{"ก":[1,{"b":"ข\n"}],"c":-1.5e3}"#;
        for (i, _) in s.char_indices().skip(1) {
            assert!(tokens(&s[..i]).is_err());
        }
    }
}
