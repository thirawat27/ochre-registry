//! Runs programs in a terminal of their own, and finds the places in files that their messages name.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};

use abi::{PollFd, err, poll};
use alovira::waker;

/// The file of a folder that says how its program is started, in a line `run: COMMAND`.
pub const RUN_FILE: &str = "run.txt";
/// Older output is dropped.
const MOST: usize = 512 << 10;

#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub program: &'static str,
    pub args: Vec<String>,
    pub folder: PathBuf,
}

impl Start {
    /// How one would type it.
    pub fn line(&self) -> String {
        let quoted = |a: &String| if a.contains(' ') { format!("'{a}'") } else { a.clone() };
        let args: Vec<String> = if self.program == "sh" && self.args.len() == 2 { vec![self.args[1].clone()] } else { self.args.iter().map(quoted).collect() };
        let head = if self.program == "sh" && self.args.len() == 2 { "" } else { self.program };
        format!("$ {head} {}", args.join(" ")).replace("  ", " ")
    }
}

/// How a single file is started, if there is a program for it.
pub fn for_file(path: &Path) -> Option<Start> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let (program, args) = match path.extension()?.to_string_lossy().to_ascii_lowercase().as_str() {
        "bas" => ("basic", vec![name]),
        "sh" => ("sh", vec![name]),
        "wasm" => ("wasm", vec!["-d".into(), ".".into(), name]),
        _ => return None,
    };
    Some(Start { program, args, folder: path.parent()?.to_owned() })
}

/// The command in the text of a [`RUN_FILE`].
pub fn command_in(text: &str) -> Option<&str> {
    text.lines().find_map(|l| l.trim().strip_prefix("run:")).map(str::trim).filter(|c| !c.is_empty())
}

/// How a folder is started. `{file}` in the command is the file that is in front.
pub fn for_folder(root: &Path, command: &str, file: Option<&Path>) -> Result<Start, &'static str> {
    let mut line = command.to_owned();
    if line.contains("{file}") {
        let f = file.ok_or("The command needs a file. Open one first.")?;
        let f = crate::project::short(f, Some(root));
        // There is no safe way to write it in a command.
        if f.contains(['\'', '\n']) {
            return Err("The name of the file has a sign that a command cannot have.");
        }
        line = line.replace("{file}", &format!("'{f}'"));
    }
    Ok(Start { program: "sh", args: vec!["-c".into(), line], folder: root.to_owned() })
}

struct Fd(usize);

impl Drop for Fd {
    fn drop(&mut self) {
        rt::fs::close_fd(self.0);
    }
}

pub enum News {
    Wrote(Vec<u8>),
    /// It ended, with this code if the system tells.
    Ended(Option<i32>),
}

/// A program that runs. It is stopped when this is dropped.
pub struct Running {
    pid: u32,
    fd: Arc<Fd>,
    pub news: Receiver<News>,
    /// Another program may have its number by now.
    pub is_over: bool,
}

impl Running {
    pub fn start(s: &Start) -> Result<Self, String> {
        let why = |e: isize| rt::abi::err::name(e).to_owned();
        let (ours, theirs) = rt::pty::open(rt::pty::MASTER_NONBLOCK).map_err(why)?;
        let fd = Arc::new(Fd(ours));
        _ = rt::pty::set_size(ours, 30, 100);
        let vars = [("HOME", "/home"), ("PATH", "/sys/apps:/home/apps"), ("TERM", "dumb")];
        let args: Vec<&str> = s.args.iter().map(String::as_str).collect();
        let pid = rt::proc::spawn_env(s.program, &args, &s.folder.to_string_lossy(), [theirs as i32; 3], &vars);
        rt::fs::close_fd(theirs);
        let pid = pid.map_err(why)?;
        _ = rt::pty::set_foreground(ours, pid);
        // A program that writes without end has to wait for the window.
        let (tell, news) = sync_channel(64);
        let from = fd.clone();
        let listen = move || {
            let mut buf = vec![0; 8192];
            loop {
                _ = rt::fs::poll(&mut [PollFd { fd: from.0 as i32, events: poll::IN, revents: 0 }], Some(500));
                match rt::fs::read_fd(from.0, &mut buf) {
                    Ok(n @ 1..) => {
                        if tell.send(News::Wrote(buf[..n].to_vec())).is_err() {
                            return;
                        }
                        waker().wake();
                    }
                    Err(e) if e == -err::EAGAIN => {}
                    _ => break,
                }
            }
            _ = tell.send(News::Ended(rt::proc::wait_timeout(pid, 2000).ok()));
            waker().wake();
        };
        std::thread::Builder::new().name("output".into()).spawn(listen).map_err(|e| {
            stop(pid);
            e.to_string()
        })?;
        Ok(Self { pid, fd, news, is_over: false })
    }

    /// Gives it a line, as if it was typed.
    pub fn type_line(&self, line: &str) {
        let line = format!("{line}\n");
        let mut b = line.as_bytes();
        while let Ok(n @ 1..) = rt::fs::write_fd(self.fd.0, b) {
            b = &b[n..];
            if b.is_empty() {
                break;
            }
        }
    }

    pub fn stop(&self) {
        stop(self.pid);
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.is_over {
            self.stop();
        }
    }
}

/// Stops a program and those that it has started.
fn stop(pid: u32) {
    let all: Vec<(u32, u32)> = rt::proc::ps().iter().map(|p| (p.pid, p.ppid)).collect();
    for p in family(&all, pid) {
        _ = rt::proc::kill(p);
    }
}

/// A program and all that come from it. `all` are pairs of a program and who started it.
fn family(all: &[(u32, u32)], pid: u32) -> Vec<u32> {
    let mut out = vec![pid];
    let mut i = 0;
    while let Some(&p) = out.get(i) {
        let new: Vec<u32> = all.iter().filter(|a| a.1 == p && !out.contains(&a.0)).map(|a| a.0).collect();
        out.extend(new);
        i += 1;
    }
    out
}

#[derive(Clone, Copy, Default, PartialEq)]
enum State {
    #[default]
    Text,
    /// After a carriage return: the line begins anew, unless it ends.
    Return,
    Escape,
    /// `ESC [`, with the numbers so far.
    Control,
    /// `ESC ]`, a text for the window that ends with a bell or `ESC \`.
    Title,
    TitleEnd,
    /// One more sign belongs to it.
    Skip,
}

/// What a program wrote, as plain text.
#[derive(Default)]
pub struct Output {
    text: Vec<u8>,
    state: State,
    numbers: Vec<u8>,
    line: usize,
}

impl Output {
    pub fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if self.state == State::Return {
                self.state = State::Text;
                if b != b'\n' && b != b'\r' {
                    self.text.truncate(self.line);
                }
            }
            self.state = match (self.state, b) {
                (State::Text, 0x1b) => State::Escape,
                (State::Text, b'\r') => State::Return,
                (State::Text, 8) => {
                    self.back();
                    State::Text
                }
                (State::Text, _) => {
                    if b >= 0x20 || b == b'\n' || b == b'\t' {
                        self.text.push(b);
                    }
                    if b == b'\n' {
                        self.line = self.text.len();
                    }
                    State::Text
                }
                (State::Escape, b'[') => {
                    self.numbers.clear();
                    State::Control
                }
                (State::Escape, b']') => State::Title,
                (State::Escape, b'(' | b')' | b'#') => State::Skip,
                (State::Control, 0x40..=0x7e) => {
                    if b == b'J' && matches!(self.numbers.as_slice(), b"2" | b"3") {
                        self.text.clear();
                        self.line = 0;
                    }
                    State::Text
                }
                (State::Control, _) => {
                    if self.numbers.len() < 32 {
                        self.numbers.push(b);
                    }
                    State::Control
                }
                (State::Title, 7) => State::Text,
                (State::Title, 0x1b) => State::TitleEnd,
                (State::Title, _) => State::Title,
                _ => State::Text,
            };
        }
        if self.text.len() > MOST {
            let from = self.text.len() - MOST / 2;
            let cut = self.text[from..].iter().position(|b| *b == b'\n').map_or(from, |i| from + i + 1);
            self.text.drain(..cut);
            self.line = self.line.saturating_sub(cut);
        }
    }

    /// Takes the last sign of the line away.
    fn back(&mut self) {
        while self.text.len() > self.line {
            if self.text.pop().is_some_and(|b| b & 0xc0 != 0x80) {
                break;
            }
        }
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.text).into_owned()
    }

    /// Writes a line that no program wrote.
    pub fn say(&mut self, line: &str) {
        self.text.extend_from_slice(line.as_bytes());
        self.text.push(b'\n');
        self.line = self.text.len();
    }
}

/// A place in a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub file: PathBuf,
    pub line: usize,
    /// In signs from the start of the line.
    pub column: usize,
}

fn number(s: &str) -> Option<(usize, &str)> {
    let end = s.bytes().take_while(u8::is_ascii_digit).count();
    s[..end].parse().ok().filter(|n| *n > 0).map(|n| (n, &s[end..]))
}

/// Finds the files that messages name.
pub struct Finder {
    folders: Vec<PathBuf>,
    known: HashMap<String, Option<PathBuf>>,
}

impl Finder {
    pub fn new(folders: Vec<PathBuf>) -> Self {
        Self { folders, known: HashMap::new() }
    }

    fn file(&mut self, name: &str) -> Option<PathBuf> {
        if name.is_empty() || name.len() > 500 {
            return None;
        }
        if let Some(f) = self.known.get(name) {
            return f.clone();
        }
        let f = self.folders.iter().map(|f| f.join(name)).find(|p| p.is_file());
        self.known.insert(name.into(), f.clone());
        f
    }

    /// A name can begin at the start of what stands before the number, or after some signs.
    fn before(&mut self, text: &str) -> Option<PathBuf> {
        let text = text.trim().trim_end_matches(['"', '\'', '`']);
        let starts =
            [Some(0), text.rfind(": ").map(|i| i + 2), text.rfind(['(', '"', '\'', '`', '>']).map(|i| i + 1), text.rfind(char::is_whitespace).map(|i| i + 1)];
        starts.into_iter().flatten().find_map(|i| self.file(text.get(i..)?.trim()))
    }

    /// The place that a line names: `a.bas, line 3: …`, `File "a.py", line 3`, `a.rs:3:7: …`.
    pub fn place(&mut self, line: &str) -> Option<Place> {
        // Nobody writes a message like this.
        if line.len() > 2000 {
            return None;
        }
        for (i, _) in line.match_indices(", line ") {
            if let Some((n, _)) = number(&line[i + 7..])
                && let Some(file) = self.before(&line[..i])
            {
                return Some(Place { file, line: n - 1, column: 0 });
            }
        }
        for (i, _) in line.match_indices(':').take(50) {
            if let Some((n, rest)) = number(&line[i + 1..])
                && let Some(file) = self.before(&line[..i])
            {
                let column = rest.strip_prefix(':').and_then(number).map_or(0, |c| c.0 - 1);
                return Some(Place { file, line: n - 1, column });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::Place as Folder;

    #[test]
    fn files_have_their_programs() {
        let s = for_file(Path::new("/home/a b/Game.BAS")).unwrap();
        assert_eq!((s.program, s.args.as_slice(), s.folder.as_path()), ("basic", &["Game.BAS".to_owned()][..], Path::new("/home/a b")));
        assert_eq!(for_file(Path::new("/x/a b.wasm")).unwrap().line(), "$ wasm -d . 'a b.wasm'");
        assert_eq!([for_file(Path::new("/a.txt")), for_file(Path::new("/a"))], [None, None]);
    }

    #[test]
    fn the_command_of_a_folder() {
        assert_eq!(command_in("# how\n  run:  sh all.sh {file} \n"), Some("sh all.sh {file}"));
        assert_eq!([command_in(""), command_in("run:"), command_in("running: x")], [None; 3]);
        let root = Path::new("/home/p");
        let s = for_folder(root, "basic {file}", Some(Path::new("/home/p/in/a b.bas"))).unwrap();
        assert_eq!(s.args, ["-c", "basic 'in/a b.bas'"]);
        assert_eq!(s.line(), "$ basic 'in/a b.bas'");
        assert!(for_folder(root, "basic {file}", None).is_err());
        assert!(for_folder(root, "basic {file}", Some(Path::new("/home/p/a'; rm x.bas"))).is_err());
        assert!(for_folder(root, "ls", None).is_ok());
    }

    fn plain(parts: &[&[u8]]) -> String {
        let mut o = Output::default();
        parts.iter().for_each(|p| o.feed(p));
        o.text()
    }

    #[test]
    fn colors_and_titles_are_left_out() {
        assert_eq!(plain(&[b"\x1b[1;31mred\x1b[0m\r\n\x1b]0;title\x07a\x1b]2;x\x1b\\b\x1b(Bc"]), "red\nabc");
        assert_eq!(plain(&[b"\x1b[3", b"1mr\xe0", b"\xb8\x81\r", b"\nx"]), "rก\nx", "parts can end anywhere");
        assert_eq!(plain(&[b"10%\r20%\r100%\r\ndone"]), "100%\ndone");
        assert_eq!(plain(&["aกข".as_bytes(), b"\x08\x08\x08\x08z"]), "z");
        assert_eq!(plain(&[b"old\n\x1b[2J\x1b[Hnew"]), "new");
        assert_eq!(plain(&[b"\x1b[", &[b'1'; 5000], b"mok\x00\x01"]), "ok");
    }

    #[test]
    fn old_output_is_dropped_at_a_line() {
        let mut o = Output::default();
        for i in 0..100_000 {
            o.feed(format!("line {i}\n").as_bytes());
        }
        let t = o.text();
        assert!(t.len() <= MOST && t.starts_with("line ") && t.ends_with("line 99999\n"));
        o.feed(b"x\ry");
        assert!(o.text().ends_with("line 99999\ny"));
    }

    #[test]
    fn messages_name_places() {
        let p = Folder::new("places");
        for f in ["a.bas", "src/main.rs", "my file.py", "x.sh"] {
            p.file(f, "");
        }
        let mut f = Finder::new(vec![p.0.clone()]);
        let mut at = |s: &str| f.place(s).map(|q| (crate::project::short(&q.file, Some(&p.0)), q.line + 1, q.column + 1));
        assert_eq!(at("a.bas, line 3: Syntax error"), Some(("a.bas".into(), 3, 1)));
        assert_eq!(at("basic: a.bas, line 12: x"), Some(("a.bas".into(), 12, 1)));
        assert_eq!(at("  File \"my file.py\", line 7, in f"), Some(("my file.py".into(), 7, 1)));
        assert_eq!(at("  --> src/main.rs:2:5"), Some(("src/main.rs".into(), 2, 5)));
        assert_eq!(at("src/main.rs:2:5: error: no"), Some(("src/main.rs".into(), 2, 5)));
        assert_eq!(at("at f (x.sh:4)"), Some(("x.sh".into(), 4, 1)));
        assert_eq!(at("error: my file.py:9"), Some(("my file.py".into(), 9, 1)));
        for no in ["", "none.bas, line 3: x", "a.bas, line 0", "a.bas, line x", "12:30:15", "a.bas:", "a.bas:99999999999999999999999", ":1", ", line 1"] {
            assert_eq!(at(no), None, "{no}");
        }
    }

    #[test]
    fn a_family_has_all_children_once() {
        assert_eq!(family(&[(2, 1), (3, 2), (4, 9), (5, 3), (1, 5)], 2), [2, 3, 5, 1]);
        assert_eq!(family(&[], 7), [7]);
    }
}
