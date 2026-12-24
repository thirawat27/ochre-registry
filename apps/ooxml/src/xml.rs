//! Reads XML piece by piece. Names come without their prefix. What a document type declares is
//! passed over, so there are no entities but the five that XML has itself, and nothing grows.

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

use crate::Error;

/// How deep elements may lie in each other.
const DEEPEST: usize = 256;

/// The start of an element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Element<'a> {
    pub name: &'a str,
    attrs: &'a str,
}

impl<'a> Element<'a> {
    /// The value of an attribute. A name with a prefix, such as `r:id`, has to be the same as a
    /// whole; without one any prefix will do.
    pub fn attr(&self, name: &str) -> Option<Cow<'a, str>> {
        let whole = name.contains(':');
        self.attrs().find(|(n, _)| if whole { *n == name } else { local(n) == name }).map(|(_, v)| unescape(v))
    }

    /// Names with their prefix, and values as they are written.
    pub fn attrs(&self) -> impl Iterator<Item = (&'a str, &'a str)> + use<'a> {
        let mut rest = self.attrs;
        core::iter::from_fn(move || {
            let (name, more) = rest.split_once('=')?;
            let more = more.trim_start();
            let quote = more.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, after) = more[1..].split_once(quote)?;
            rest = after;
            Some((name.trim(), value))
        })
    }

    pub fn number<T: core::str::FromStr>(&self, name: &str) -> Option<T> {
        self.attr(name)?.trim().parse().ok()
    }

    /// Whether an element that switches something on does so: `<b/>`, but not `<b val="0"/>`.
    pub fn is_on(&self) -> bool {
        !matches!(self.attr("val").as_deref(), Some("0" | "false" | "off" | "none"))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event<'a> {
    Open(Element<'a>),
    /// Follows every [`Event::Open`], also for an element without content.
    Close(&'a str),
    Text(Cow<'a, str>),
}

pub struct Reader<'a> {
    text: &'a str,
    at: usize,
    /// Full names of the elements around.
    inside: Vec<&'a str>,
    /// The last one had no content and still has to be closed.
    closes: bool,
}

fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |n| n.1)
}

impl<'a> Reader<'a> {
    pub fn new(text: &'a str) -> Self {
        Self { text, at: 0, inside: Vec::new(), closes: false }
    }

    /// How many elements are open.
    pub fn depth(&self) -> usize {
        self.inside.len()
    }

    /// Goes to right behind the next `end`, and returns what comes before it.
    fn up_to(&mut self, end: &str) -> Result<&'a str, Error> {
        let rest = &self.text[self.at..];
        let i = rest.find(end).ok_or(Error::Xml)?;
        self.at += i + end.len();
        Ok(&rest[..i])
    }

    #[expect(clippy::should_implement_trait, reason = "it can fail")]
    pub fn next(&mut self) -> Result<Option<Event<'a>>, Error> {
        if core::mem::take(&mut self.closes) {
            return Ok(self.inside.pop().map(|n| Event::Close(local(n))));
        }
        loop {
            let rest = &self.text[self.at..];
            if rest.is_empty() {
                return if self.inside.is_empty() { Ok(None) } else { Err(Error::Xml) };
            }
            if !rest.starts_with('<') {
                let end = rest.find('<').unwrap_or(rest.len());
                self.at += end;
                if self.inside.is_empty() {
                    continue;
                }
                return Ok(Some(Event::Text(unescape(&rest[..end]))));
            }
            if rest.starts_with("<!--") {
                self.at += 4;
                self.up_to("-->")?;
            } else if rest.starts_with("<![CDATA[") {
                self.at += 9;
                let text = self.up_to("]]>")?;
                return Ok(Some(Event::Text(Cow::Borrowed(text))));
            } else if rest.starts_with("<?") {
                self.up_to("?>")?;
            } else if rest.starts_with("<!") {
                self.doctype()?;
            } else if rest.starts_with("</") {
                self.at += 2;
                let name = self.up_to(">")?.trim_end();
                if self.inside.pop() != Some(name) {
                    return Err(Error::Xml);
                }
                return Ok(Some(Event::Close(local(name))));
            } else {
                return self.open().map(Some);
            }
        }
    }

    /// Passes over a document type with what it declares.
    fn doctype(&mut self) -> Result<(), Error> {
        let rest = &self.text[self.at..];
        let mut depth = 0i32;
        for (i, b) in rest.bytes().enumerate() {
            match b {
                b'<' | b'[' => depth += 1,
                b']' => depth -= 1,
                b'>' => {
                    depth -= 1;
                    if depth <= 0 {
                        self.at += i + 1;
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
        Err(Error::Xml)
    }

    fn open(&mut self) -> Result<Event<'a>, Error> {
        self.at += 1;
        let rest = &self.text[self.at..];
        // A value may have a `>` in it.
        let mut quote = 0;
        let end = rest.bytes().position(|b| {
            match b {
                b'"' | b'\'' if quote == 0 => quote = b,
                _ if b == quote => quote = 0,
                b'>' if quote == 0 => return true,
                _ => {}
            }
            false
        });
        let inside = &rest[..end.ok_or(Error::Xml)?];
        self.at += inside.len() + 1;
        let body = inside.strip_suffix('/');
        self.closes = body.is_some();
        let body = body.unwrap_or(inside);
        let (name, attrs) = body.split_once(|c: char| c.is_ascii_whitespace()).unwrap_or((body, ""));
        if name.is_empty() || self.inside.len() == DEEPEST {
            return Err(Error::Xml);
        }
        self.inside.push(name);
        Ok(Event::Open(Element { name: local(name), attrs }))
    }

    /// Passes over the rest of the element that was opened last.
    pub fn skip(&mut self) -> Result<(), Error> {
        let outside = self.inside.len().saturating_sub(1);
        while self.inside.len() > outside {
            if self.next()?.is_none() {
                break;
            }
        }
        Ok(())
    }

    /// All text in the element that was opened last.
    pub fn text(&mut self) -> Result<String, Error> {
        let outside = self.inside.len().saturating_sub(1);
        let mut all = String::new();
        while self.inside.len() > outside {
            match self.next()? {
                Some(Event::Text(t)) => all.push_str(&t),
                Some(_) => {}
                None => break,
            }
        }
        Ok(all)
    }
}

/// Text with the five entities and the numbered characters in their places.
fn unescape(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let named = rest.bytes().take(12).position(|b| b == b';').and_then(|end| Some((entity(&rest[1..end])?, end)));
        match named {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code).filter(|c| is_allowed(*c))?
        }
    })
}

/// Whether XML may have a character at all.
fn is_allowed(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{fffd}' | '\u{10000}'..)
}

/// Text for an element or a value. What XML cannot hold is left out.
pub fn escape(text: &str) -> Cow<'_, str> {
    let special = |c: char| matches!(c, '&' | '<' | '>' | '"' | '\r') || !is_allowed(c);
    if !text.contains(special) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 16);
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\r' => out.push_str("&#13;"),
            c if is_allowed(c) => out.push(c),
            _ => {}
        }
    }
    Cow::Owned(out)
}

/// The text of a file in UTF-8 or UTF-16.
pub fn decode(bytes: &[u8]) -> String {
    let wide = |b: &[u8], of: fn([u8; 2]) -> u16| {
        let units = b.as_chunks::<2>().0.iter().map(|p| of(*p));
        char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
    };
    match bytes {
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> Result<Vec<String>, Error> {
        let (mut r, mut out) = (Reader::new(text), Vec::new());
        while let Some(e) = r.next()? {
            out.push(match e {
                Event::Open(e) => {
                    let attrs: Vec<String> = e.attrs().map(|(n, v)| format!(" {n}={v}")).collect();
                    format!("<{}{}", e.name, attrs.concat())
                }
                Event::Close(n) => format!("/{n}"),
                Event::Text(t) => t.into_owned(),
            });
        }
        Ok(out)
    }

    #[test]
    fn reads_what_files_have() {
        let text = "<?xml version='1.0'?>\n<!-- a > b --><w:a x=\"1>2\" r:id = 'q'><b/>t &lt;&#3585;&#x41; &unknown;<![CDATA[<raw>]]></w:a >\n";
        assert_eq!(all(text).expect("well-formed"), ["<a x=1>2 r:id=q", "<b", "/b", "t <กA &unknown;", "<raw>", "/a"]);
    }

    #[test]
    fn finds_attributes() {
        let mut r = Reader::new("<a w:val=\"0\" r:id=\"r7\" id=\"3\" n=\" 12 \"/>");
        let Ok(Some(Event::Open(e))) = r.next() else { panic!("an element") };
        assert_eq!((e.attr("r:id").as_deref(), e.attr("n").as_deref(), e.number::<u32>("n")), (Some("r7"), Some(" 12 "), Some(12)));
        assert!(!e.is_on() && e.attr("nothing").is_none());
    }

    #[test]
    fn skips_and_collects() {
        let mut r = Reader::new("<a><b><c>x</c>y</b><d>z<e>!</e></d></a>");
        assert!(matches!((r.next(), r.next()), (Ok(Some(_)), Ok(Some(_)))));
        r.skip().expect("the end of b");
        assert!(matches!(r.next(), Ok(Some(Event::Open(e))) if e.name == "d"));
        assert_eq!(r.text().as_deref(), Ok("z!"));
        assert_eq!(r.next(), Ok(Some(Event::Close("a"))));
        assert_eq!(r.next(), Ok(None));
    }

    #[test]
    fn a_hostile_text_does_no_harm() {
        for bad in ["<", "<a", "<a>", "</a>", "<a></b>", "<a><b></a></b>", "<a x=\"", "<!DOCTYPE", "<a><![CDATA[", "<!--", "<>", "< a/>"] {
            assert_eq!(all(bad), Err(Error::Xml), "{bad}");
        }
        assert_eq!(all(&"<a>".repeat(100_000)), Err(Error::Xml));
        let bomb = "<!DOCTYPE l [<!ENTITY a \"ha\"><!ENTITY b \"&a;&a;\">]><l>&b;</l>";
        assert_eq!(all(bomb).expect("passed over"), ["<l", "&b;", "/l"]);
        assert_eq!(all("<a>&#0;&#xD800;&&amp</a>").expect("kept"), ["<a", "&#0;&#xD800;&&amp", "/a"]);
        // Letters of several bytes at the places where the reader looks ahead.
        assert_eq!(all("<a>&กกกกกกก;</a>").expect("kept"), ["<a", "&กกกกกกก;", "/a"]);
    }

    #[test]
    fn writes_what_it_reads() {
        let text = "a & b < \"c\" > d\r\nก\u{1}";
        let made = format!("<a>{}</a>", escape(text));
        assert_eq!(all(&made).expect("well-formed")[1], "a & b < \"c\" > d\r\nก");
        assert_eq!(decode(&[0xff, 0xfe, 0x01, 0x0e, 0x41, 0]), "กA");
        assert_eq!(decode(b"\xef\xbb\xbf<a/>"), "<a/>");
    }
}
