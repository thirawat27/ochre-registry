//! Sends a request and tells what came of it.

use std::time::Instant;

use abi::err;
use rt::http::{CacheMode, Client, Error, Request, Response, charset};
use rt::net::TlsErrorKind;

use crate::call::{Call, METHODS, whole_url};

pub struct Answer {
    /// Where the answer came from, after redirects.
    pub url: String,
    pub status: u32,
    /// `Not Found`
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// How the connection is encrypted, if it is.
    pub secure: Option<String>,
    pub ms: f64,
}

/// Why there is no answer: what happened, and what could help. Texts are English, for `tr`.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub title: &'static str,
    pub help: &'static str,
    /// What the system said, for those who know more.
    pub detail: String,
}

/// Sends requests, each with a new look at the server: nothing is taken from a cache, and no
/// cookies are kept.
pub fn client() -> Client {
    #[cfg(target_os = "ochre")]
    return Client::new();
    #[cfg(not(target_os = "ochre"))]
    return Client::with_system(Box::new(crate::host::Host::default()));
}

pub fn request(c: &Call, follow: bool) -> Request {
    let mut r = Request { method: METHODS[c.method], body: c.body.clone().into_bytes(), cache: CacheMode::Off, follow, ..Request::get(&whole_url(&c.url)) };
    r.headers = c.headers.iter().filter(|h| h.on && !h.name.trim().is_empty()).map(|h| (h.name.trim().into(), h.value.trim().into())).collect();
    if !c.body.is_empty() && !c.has_header("content-type") {
        r = r.header("Content-Type", c.body_kind());
    }
    r
}

pub fn send(client: &Client, r: &Request) -> Result<Answer, Failure> {
    let start = Instant::now();
    let answer = client.send(r).map_err(|e| failure(&e))?;
    Ok(read(answer, start.elapsed().as_secs_f64() * 1000.0))
}

fn read(r: Response, ms: f64) -> Answer {
    let mut lines = r.head.lines();
    // `HTTP/1.1 404 Not Found`
    let reason = lines.next().and_then(|l| l.splitn(3, ' ').nth(2)).unwrap_or("").trim().to_owned();
    let headers = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned())).collect();
    Answer { url: r.url, status: r.status, reason, headers, body: r.body, secure: r.secure.map(|s| format!("{}, {}", s.version, s.suite)), ms }
}

impl Answer {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.0.eq_ignore_ascii_case(name)).map(|h| h.1.as_str())
    }

    /// `application/json`, in small letters.
    pub fn kind(&self) -> String {
        self.header("content-type").unwrap_or("").split(';').next().unwrap_or("").trim().to_lowercase()
    }

    /// The body as a text, or nothing if it is none.
    pub fn text(&self) -> Option<String> {
        let kind = self.kind();
        let said = kind.starts_with("text/") || ["json", "xml", "javascript", "x-www-form-urlencoded", "yaml", "graphql"].iter().any(|k| kind.contains(k));
        // A nought is in no text besides UTF-16, which says so.
        let looks = !self.body.iter().take(4096).any(|b| *b == 0) && std::str::from_utf8(&self.body).is_ok();
        (said || looks).then(|| charset::text(&self.body, self.header("content-type")))
    }

    /// The end of a name for a file with the body.
    pub fn ending(&self) -> &'static str {
        match self.kind().as_str() {
            k if k.contains("json") => "json",
            "text/html" => "html",
            "text/csv" => "csv",
            k if k.contains("xml") => "xml",
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "application/pdf" => "pdf",
            "application/zip" => "zip",
            k if k.starts_with("text/") => "txt",
            _ => "bin",
        }
    }
}

pub fn failure(e: &Error) -> Failure {
    let (title, help) = match e {
        Error::BadUrl => ("The address is not right", "It begins with http:// or https://, and then the name of a server."),
        Error::BadRequest(_) => ("The request cannot be sent", "Look at the names and values of the headers."),
        Error::Net(c) => net(-c),
        Error::Tls(t) => tls(t.kind()),
        Error::BadResponse(why) if why.contains("redirect") => {
            ("The server leads to an address without encryption", "That is not followed, so that nothing secret is read on the way.")
        }
        Error::BadResponse(_) => ("The server answered with something that is no HTTP", "Maybe another service listens at this port, or it wants https."),
        Error::TooLarge => ("The answer is too large", "Up to 16 MB are read."),
        Error::TooManyRedirects => ("The server leads from one address to the next", "Turn off following redirects to see where to."),
    };
    Failure { title, help, detail: e.to_string() }
}

fn net(code: isize) -> (&'static str, &'static str) {
    match code {
        err::ENOENT => ("There is no server with this name", "Look for a typing mistake, and whether the network is connected."),
        err::ECONNREFUSED => ("The server refuses the connection", "It runs, but nothing listens at this port."),
        err::ETIMEDOUT => ("The server does not answer", "It took too long. Try again, or ask whether the server works."),
        err::EHOSTUNREACH => ("No way leads to the server", "Look whether the network is connected."),
        _ => ("The connection broke", "Try again. If it happens each time, the server ends it."),
    }
}

fn tls(kind: TlsErrorKind) -> (&'static str, &'static str) {
    use TlsErrorKind as K;
    match kind {
        K::CertExpired => ("The certificate of the server has expired", "Its owner has to renew it. Also look at the clock of this computer."),
        K::CertNotYetValid | K::NoClock => ("The clock of this computer may be wrong", "By it, the certificate of the server is not valid yet."),
        K::CertNameMismatch => ("The certificate belongs to another server", "Nothing was sent. Look at the address."),
        K::CertUntrusted => ("Nobody vouches for this server", "It may have made its certificate itself. Nothing was sent."),
        K::CertRevoked => ("The certificate of the server was taken back", "Nothing was sent."),
        K::Incompatible => ("The server has no encryption that this system knows", "It may be too old, or not speak https."),
        K::Identity | K::IdentityWanted => ("The server wants a certificate from you", "This program cannot show one."),
        k if k.is_certificate() => ("The certificate of the server is not right", "Nothing was sent."),
        _ => ("There is no encrypted connection", "Maybe the server speaks http and not https at this port."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::Header;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{Receiver, channel};

    /// Answers one connection after the other, and tells what was asked.
    fn serve(answers: Vec<&'static str>) -> (String, Receiver<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", l.local_addr().unwrap());
        let (send, asked) = channel();
        std::thread::spawn(move || {
            for a in answers {
                let (mut s, _) = l.accept().unwrap();
                let (mut got, mut part) = (Vec::new(), [0; 4096]);
                loop {
                    let n = s.read(&mut part).unwrap();
                    got.extend_from_slice(&part[..n]);
                    let text = String::from_utf8_lossy(&got);
                    let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                    let length = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ")?.parse().ok()).unwrap_or(0);
                    if body.len() >= length || n == 0 {
                        break;
                    }
                }
                _ = send.send(String::from_utf8_lossy(&got).into_owned());
                s.write_all(a.as_bytes()).unwrap();
            }
        });
        (address, asked)
    }

    fn call(method: usize, url: String, body: &str) -> Call {
        let h = |on, name: &str, value: &str| Header { on, name: name.into(), value: value.into() };
        Call { method, url, body: body.into(), headers: vec![h(true, "X-One ", " 1"), h(false, "X-Off", "2"), h(true, "", "3")] }
    }

    #[test]
    fn a_request_goes_out_and_its_answer_comes_back() {
        let (address, asked) =
            serve(vec!["HTTP/1.1 201 Made It\r\nContent-Type: Application/JSON; charset=utf-8\r\nX-A: b:c\r\nContent-Length: 7\r\n\r\n{\"a\":1}"]);
        let a = send(&client(), &request(&call(1, address.clone() + "/new", "{\"n\": 2}"), true)).ok().unwrap();
        assert_eq!((a.status, a.reason.as_str(), a.kind().as_str(), a.header("x-a")), (201, "Made It", "application/json", Some("b:c")));
        assert_eq!((a.text().as_deref(), a.ending(), a.secure.is_none()), (Some("{\"a\":1}"), "json", true));
        let q = asked.recv().unwrap();
        assert!(q.starts_with("POST /new HTTP/1.1\r\n") && q.ends_with("\r\n\r\n{\"n\": 2}"), "{q}");
        let low = q.to_lowercase();
        assert!(low.contains("x-one: 1\r\n") && low.contains("content-type: application/json\r\n") && !low.contains("x-off"), "{q}");
    }

    #[test]
    fn redirects_are_followed_when_wanted() {
        const MOVED: &str = "HTTP/1.1 302 Found\r\nLocation: /b\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        const HERE: &str = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi";
        let (address, _asked) = serve(vec![MOVED, HERE, MOVED]);
        let c = client();
        let a = send(&c, &request(&call(0, address.clone() + "/a", ""), true)).ok().unwrap();
        assert_eq!((a.status, a.url), (200, address.clone() + "/b"));
        let a = send(&c, &request(&call(0, address + "/a", ""), false)).ok().unwrap();
        assert_eq!((a.status, a.header("location")), (302, Some("/b")));
    }

    #[test]
    fn each_failure_has_its_words() {
        let fails = |url: &str| send(&client(), &request(&call(0, url.into(), ""), true)).err().unwrap().title;
        assert_eq!(fails("http://"), "The address is not right");
        assert_eq!(fails("ftp://x"), "The address is not right");
        let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert_eq!(fails(&format!("http://{free}/")), "The server refuses the connection");
        let (address, _asked) = serve(vec!["SSH-2.0-x\r\n\r\n"]);
        assert_eq!(fails(&address), "The server answered with something that is no HTTP");
        let mut bad = call(0, "http://127.0.0.1/".into(), "");
        bad.headers[0].name = "a b".into();
        assert_eq!(send(&client(), &request(&bad, true)).err().unwrap().title, "The request cannot be sent");
        assert_eq!(failure(&Error::Net(-err::ENOENT)).title, "There is no server with this name");
        assert_eq!(failure(&Error::Net(-err::ETIMEDOUT)).title, "The server does not answer");
    }

    #[test]
    fn a_body_that_is_no_text_is_not_shown_as_one() {
        let a = |kind: &str, body: &[u8]| Answer {
            url: String::new(),
            status: 200,
            reason: String::new(),
            headers: vec![("content-type".into(), kind.into())],
            body: body.into(),
            secure: None,
            ms: 0.0,
        };
        assert_eq!(a("image/png", b"\x89PNG\0").text(), None);
        assert_eq!(a("", b"plain").text().as_deref(), Some("plain"));
        assert_eq!(a("text/plain; charset=tis-620", b"\xa1").text().as_deref(), Some("ก"));
        assert!(a("application/json", b"\xff\xfe").text().is_some());
    }
}
