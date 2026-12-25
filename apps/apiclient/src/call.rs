//! Requests, how they are kept, and what of them is a secret.

use notes::keep::{from_text, to_text};
use rt::http::Method;

use crate::json::{self, Kind};

pub const FILE: &str = "/home/.apiclient";
pub const METHODS: [Method; 7] = [Method::Get, Method::Post, Method::Put, Method::Patch, Method::Delete, Method::Head, Method::Options];
pub const MOST_PAST: usize = 200;
pub const MOST_SAVED: usize = 500;
/// Longer bodies are sent, but not kept.
pub const MOST_BODY: usize = 256 << 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Header {
    pub on: bool,
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Call {
    /// In [`METHODS`].
    pub method: usize,
    pub url: String,
    pub headers: Vec<Header>,
    pub body: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    pub collection: String,
    pub name: String,
    pub call: Call,
    /// The user wants the secrets in the file.
    pub secrets: bool,
}

/// A request that was sent. Neither headers nor the body are kept.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Past {
    /// Seconds since 1970, in local time.
    pub at: u64,
    pub method: usize,
    pub url: String,
    /// 0 if there was no answer.
    pub status: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub saved: Vec<Saved>,
    pub past: Vec<Past>,
}

/// Whether something with this name is most likely a secret.
pub fn is_secret(name: &str) -> bool {
    let n: String = name.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    const PARTS: [&str; 12] =
        ["authorization", "cookie", "token", "secret", "password", "passwd", "apikey", "accesskey", "credential", "signature", "privatekey", "session"];
    PARTS.iter().any(|p| n.contains(p)) || ["key", "auth", "pwd", "pass", "sig", "pin"].contains(&n.as_str())
}

/// Takes the values of secrets out of `a=1&token=2`.
fn clean_pairs(s: &str) -> String {
    let one = |p: &str| match p.split_once('=') {
        Some((k, v)) if !v.is_empty() && is_secret(k) => format!("{k}="),
        _ => p.to_owned(),
    };
    s.split('&').map(one).collect::<Vec<_>>().join("&")
}

/// An address without the secrets in it.
pub fn clean_url(url: &str) -> String {
    let (whole, part) = url.split_once('#').map_or((url, None), |(a, b)| (a, Some(b)));
    let (address, query) = whole.split_once('?').map_or((whole, None), |(a, b)| (a, Some(b)));
    // `https://name:password@server/`
    let start = address.find("://").map_or(0, |i| i + 3);
    let end = address[start..].find('/').map_or(address.len(), |i| start + i);
    let address = match address[start..end].rfind('@') {
        Some(at) => format!("{}{}", &address[..start], &address[start + at + 1..]),
        None => address.to_owned(),
    };
    let query = query.map_or(String::new(), |q| format!("?{}", clean_pairs(q)));
    let part = part.map_or(String::new(), |p| format!("#{}", clean_pairs(p)));
    address + &query + &part
}

/// A body without the values of fields that are secrets.
pub fn clean_body(body: &str) -> String {
    if let Ok(all) = json::tokens(body) {
        let mut out = String::new();
        let mut from = 0;
        for w in all.windows(3) {
            let key = w[0].kind == Kind::Text && w[1].kind == Kind::Colon;
            if key && matches!(w[2].kind, Kind::Text | Kind::Word) && is_secret(&body[w[0].at.clone()]) {
                out += &body[from..w[2].at.start];
                out += "\"\"";
                from = w[2].at.end;
            }
        }
        return out + &body[from..];
    }
    let is_form = !body.trim().is_empty() && !body.contains(['\n', ' ', '{', '<']) && body.contains('=');
    if is_form { clean_pairs(body) } else { body.to_owned() }
}

impl Call {
    /// How it is kept when the user did not ask for its secrets.
    pub fn clean(&self) -> Self {
        let headers = self.headers.iter().map(|h| if is_secret(&h.name) { Header { value: String::new(), ..h.clone() } } else { h.clone() }).collect();
        Self { method: self.method, url: clean_url(&self.url), headers, body: clean_body(&self.body) }
    }

    /// The names of the headers that are sent and are secrets.
    pub fn has_secrets(&self) -> bool {
        *self != self.clean()
    }

    /// What is sent as the kind of the body, if no header says it.
    pub fn body_kind(&self) -> &'static str {
        if self.body.trim_start().starts_with(['{', '[']) || json::tokens(&self.body).is_ok() {
            "application/json"
        } else if self.body.contains('=') && !self.body.contains(['\n', ' ', '<']) {
            "application/x-www-form-urlencoded"
        } else if self.body.trim_start().starts_with("<?xml") {
            "application/xml"
        } else {
            "text/plain; charset=utf-8"
        }
    }

    pub fn has_header(&self, name: &str) -> bool {
        self.headers.iter().any(|h| h.on && h.name.trim().eq_ignore_ascii_case(name))
    }

    /// Sets a header, in place of one with the same name.
    pub fn set_header(&mut self, name: &str, value: String) {
        let new = Header { on: true, name: name.into(), value };
        match self.headers.iter_mut().find(|h| h.name.trim().eq_ignore_ascii_case(name)) {
            Some(h) => *h = new,
            None => self.headers.push(new),
        }
    }
}

/// An address as it is sent. Without a scheme it is `https`, besides for this computer and
/// addresses that are numbers.
pub fn whole_url(text: &str) -> String {
    let t = text.trim();
    if t.is_empty() || t.contains("://") {
        return t.into();
    }
    let host = t.split(['/', '?', '#']).next().unwrap_or(t);
    let host = if host.starts_with('[') { host } else { host.split(':').next().unwrap_or(host) };
    let near = host == "localhost" || host.starts_with('[') || (host.contains('.') && host.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
    format!("{}://{t}", if near { "http" } else { "https" })
}

pub fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = c.iter().fold(0u32, |n, b| (n << 8) | u32::from(*b)) << (8 * (3 - c.len()));
        for i in 0..4 {
            out.push(if i <= c.len() { SIGNS[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

fn headers_text(all: &[Header]) -> String {
    all.iter().map(|h| format!("{}{}: {}", if h.on { "" } else { "#" }, h.name, h.value)).collect::<Vec<_>>().join("\n")
}

fn headers(text: &str) -> Option<Vec<Header>> {
    let one = |l: &str| {
        let (on, l) = l.strip_prefix('#').map_or((true, l), |l| (false, l));
        let (name, value) = l.split_once(": ")?;
        Some(Header { on, name: name.into(), value: value.into() })
    };
    text.split('\n').filter(|l| !l.is_empty()).map(one).collect()
}

pub fn write(k: &Kept) -> String {
    let saved = k.saved.iter().map(|s| {
        let c = if s.secrets { s.call.clone() } else { s.call.clean() };
        let method = METHODS[c.method].as_str().to_owned();
        vec!["call".into(), s.collection.clone(), s.name.clone(), u8::from(s.secrets).to_string(), method, c.url, headers_text(&c.headers), c.body]
    });
    let past = k.past.iter().map(|p| vec!["past".into(), p.at.to_string(), METHODS[p.method].as_str().into(), clean_url(&p.url), p.status.to_string()]);
    to_text("apiclient", saved.chain(past))
}

pub fn read(text: &str) -> (Kept, Option<usize>, usize) {
    let mut kept = Kept::default();
    let method = |m: &String| METHODS.iter().position(|n| n.as_str() == m);
    let read = from_text("apiclient", text, |f| {
        match f {
            [kind, collection, name, secrets, m, url, lines, body] if kind == "call" => {
                let call = Call { method: method(m)?, url: url.clone(), headers: headers(lines)?, body: body.clone() };
                let secrets = ["0", "1"].iter().position(|s| s == secrets)? == 1;
                kept.saved.push(Saved { collection: collection.clone(), name: name.clone(), call, secrets });
            }
            [kind, at, m, url, status] if kind == "past" => {
                kept.past.push(Past { at: at.parse().ok()?, method: method(m)?, url: url.clone(), status: status.parse().ok()? });
            }
            _ => return None,
        }
        Some(())
    });
    (kept, read.bad, read.items.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(name: &str, value: &str) -> Header {
        Header { on: true, name: name.into(), value: value.into() }
    }

    fn call() -> Call {
        let headers = vec![header("Accept", "a: b"), header("Authorization", "Bearer abc"), Header { on: false, ..header("X-Api-Key", "k1") }];
        Call { method: 1, url: "https://me:pw@x.org/a?q=1&token=t2&x=".into(), headers, body: "{\"user\": \"me\",\n \"password\" : \"p3\"}".into() }
    }

    #[test]
    fn secrets_are_known_by_their_names() {
        for s in ["Authorization", "Proxy-Authorization", "Cookie", "X-API-Key", "x-auth-token", "api_key", "client_secret", "Password", "key", "Set-Cookie"] {
            assert!(is_secret(s), "{s}");
        }
        for s in ["Accept", "Content-Type", "keyboard", "User-Agent", "page", "author", "X-Request-Id", ""] {
            assert!(!is_secret(s), "{s}");
        }
    }

    #[test]
    fn the_file_has_no_secret_unless_the_user_wants_it() {
        let kept = |secrets| Kept {
            saved: vec![Saved { collection: "c".into(), name: "n".into(), call: call(), secrets }],
            past: vec![Past { at: 5, method: 4, url: "https://x.org/?access_token=t9".into(), status: 204 }],
        };
        let text = write(&kept(false));
        for s in ["abc", "k1", "pw", "t2", "p3", "t9"] {
            assert!(!text.contains(s), "{s} in {text}");
        }
        let (back, bad, count) = read(&text);
        assert_eq!((bad, count), (None, 2));
        assert_eq!(back.saved[0].call, call().clean());
        assert_eq!(back.saved[0].call.url, "https://x.org/a?q=1&token=&x=");
        assert_eq!(back.saved[0].call.body, "{\"user\": \"me\",\n \"password\" : \"\"}");
        let (back, bad, _) = read(&write(&kept(true)));
        assert_eq!((back.saved[0].call.clone(), bad), (call(), None));
        assert!(!write(&kept(true)).contains("t9"), "the history never has any");
        assert!(call().has_secrets() && !call().clean().has_secrets());
    }

    #[test]
    fn other_bodies_are_cleaned_too() {
        assert_eq!(clean_body("user=me&password=x&n=2"), "user=me&password=&n=2");
        assert_eq!(clean_body("[{\"token\":12},{\"a\":{\"pin\":null}}]"), "[{\"token\":\"\"},{\"a\":{\"pin\":\"\"}}]");
        assert_eq!(clean_body("the token = 5"), "the token = 5");
        assert_eq!(clean_url("x.org/a@b#access_token=1"), "x.org/a@b#access_token=");
    }

    #[test]
    fn damage_is_noticed() {
        let whole = write(&Kept { saved: vec![Saved { call: call(), ..Saved::default() }], past: vec![Past::default()] });
        for end in 0..whole.len() - 1 {
            assert!(read(&whole[..end]).1.is_some(), "cut off at {end}");
        }
        for (from, to) in [("POST", "PST"), ("X-Api-Key: ", "X-Api-Key"), ("\tGET", "\t"), ("past", "pest")] {
            assert!(read(&whole.replace(from, to)).1.is_some(), "{from}");
        }
    }

    #[test]
    fn addresses_get_a_scheme() {
        let all = ["example.org/a", " localhost:80 ", "10.0.2.2:8000/x", "[::1]/", "http://a", "", "api.v2.io"].map(whole_url);
        assert_eq!(all, ["https://example.org/a", "http://localhost:80", "http://10.0.2.2:8000/x", "http://[::1]/", "http://a", "", "https://api.v2.io"]);
    }

    #[test]
    fn bodies_have_a_kind() {
        let kind = |b: &str| Call { body: b.into(), ..Call::default() }.body_kind();
        assert_eq!(
            [kind("{\"a\":"), kind("a=1&b=2"), kind("hi there"), kind("<?xml?>")].map(|k| k.split(';').next().unwrap()),
            ["application/json", "application/x-www-form-urlencoded", "text/plain", "application/xml"]
        );
    }

    #[test]
    fn base64_is_as_others_write_it() {
        assert_eq!(["", "M", "Ma", "Man", "user:ก"].map(|s| base64(s.as_bytes())), ["", "TQ==", "TWE=", "TWFu", "dXNlcjrguIE="]);
    }
}
