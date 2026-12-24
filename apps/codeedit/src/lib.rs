//! Code Editor: the files of a folder in tabs, with colors, searching in all of them, and running
//! programs with their messages below.
//!
//! From a terminal: `codeedit [FILE|FOLDER]…`, `codeedit --find FOLDER TEXT`,
//! `codeedit --replace FOLDER TEXT NEW` and `codeedit --run FILE|FOLDER`.

mod project;
pub mod run;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, channel};

use abi::{ev, key, mods};
use alovira::context::Command;
use alovira::prelude::*;
use alovira::{FileDialog, icons, kit, waker};
use codeview::{Buffer, Language, Pos, View, Wanted, pos};
use files::trash::Trash;
use files::work::Control;
use notepad::format::{Encoding, LineEnd};
use notepad::parts::{Row, more, tool};
use notes::keep::{from_text, to_text};

use project::{Folders, Found, Stamp, Unwritten, short};
use run::{Finder, News, Output, Place, Running, Start};

/// Which folder and files were open.
const STATE: &str = "/home/.codeedit";
/// More places are not shown.
const MOST_FOUND: usize = 2000;
const MOST_TABS: usize = 50;

fn log(s: &str) {
    rt::log(&format!("codeedit: {s}"));
}

struct Tab {
    id: u64,
    /// None for a text that has no file yet.
    path: Option<PathBuf>,
    buffer: Buffer,
    view: View,
    encoding: Encoding,
    end: LineEnd,
    stamp: Option<Stamp>,
    /// The file was changed by others, and here too.
    stale: bool,
}

impl Tab {
    fn name(&self) -> String {
        self.path.as_ref().and_then(|p| p.file_name()).map_or_else(|| tr("Untitled").into(), |n| n.to_string_lossy().into_owned())
    }

    fn label(&self) -> String {
        format!("{}{}", if self.buffer.is_modified() { "• " } else { "" }, self.name())
    }

    fn set_path(&mut self, path: PathBuf) {
        self.view.set_language(Language::of(&path.to_string_lossy()));
        self.path = Some(path);
    }
}

#[derive(Default)]
struct Find {
    open: bool,
    replaces: bool,
    focus: bool,
    text: String,
    new: String,
    exact: bool,
    whole: bool,
    found: Vec<(Pos, Pos)>,
    /// What the places were found for.
    of: Option<(Wanted, u64, u64)>,
}

/// Searching in all files.
#[derive(Default)]
struct Everywhere {
    text: String,
    new: String,
    exact: bool,
    whole: bool,
    focus: bool,
    work: Option<(Receiver<Found>, Arc<AtomicBool>)>,
    found: Option<Found>,
}

enum Ask {
    /// A tab with changes is to be closed.
    Close(u64),
    /// The file was changed by others.
    Overwrite(u64),
    Letter(u64, char),
    Delete(PathBuf),
    ReplaceAll,
    /// The command of a folder runs for the first time.
    Run(Start),
    Trouble(String, String),
}

/// What gets a name.
enum Naming {
    File(PathBuf),
    Folder(PathBuf),
    Rename(PathBuf),
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    New,
    Open,
    OpenFolder,
    Save,
    SaveAs,
    SaveAll,
    CloseTab,
    Find,
    Replace,
    FindEverywhere,
    Go,
    Next(bool),
    Turn(bool),
    Indent(bool),
    Comment,
    Run,
    RunFile,
    Stop,
    Side,
    Wrap,
    Undo,
    Redo,
}

struct Code {
    root: Option<PathBuf>,
    folders: Folders,
    rows: Option<Vec<(usize, project::Entry)>>,
    tabs: Vec<Tab>,
    now: usize,
    ids: u64,
    /// The tab that was shown last.
    shown: Option<u64>,
    side: usize,
    side_open: bool,
    side_width: f32,
    find: Find,
    all: Everywhere,
    go: Option<(String, bool)>,
    naming: Option<(Naming, String, bool)>,
    asks: Option<Ask>,
    /// The tab that gets the path that is asked for.
    saving: Option<u64>,
    /// The window closes when nothing is unsaved.
    closing: bool,
    later: Option<Action>,
    /// The keyboard writes into the text.
    is_writing: bool,
    running: Option<Running>,
    output: Output,
    output_text: Buffer,
    output_view: View,
    output_open: bool,
    output_height: f32,
    output_at: Vec<Option<Place>>,
    finder: Finder,
    /// How the last program ended, once one has.
    ended: Option<Option<i32>>,
    input: String,
    /// Folders and their commands that the user has allowed.
    allowed: HashSet<(PathBuf, String)>,
}

impl Code {
    fn new() -> Self {
        let mut output_view = View::small();
        output_view.read_only = true;
        output_view.wrap = true;
        Self {
            root: None,
            folders: Folders::default(),
            rows: None,
            tabs: Vec::new(),
            now: 0,
            ids: 0,
            shown: None,
            side: 0,
            side_open: true,
            side_width: 230.0,
            find: Find::default(),
            all: Everywhere::default(),
            go: None,
            naming: None,
            asks: None,
            saving: None,
            closing: false,
            later: None,
            is_writing: false,
            running: None,
            output: Output::default(),
            output_text: Buffer::new(""),
            output_view,
            output_open: false,
            output_height: 180.0,
            output_at: Vec::new(),
            finder: Finder::new(Vec::new()),
            ended: None,
            input: String::new(),
            allowed: HashSet::new(),
        }
    }

    // ---- Folder and files ----

    fn trouble(&mut self, title: &str, text: impl Into<String>) {
        self.asks = Some(Ask::Trouble(tr(title).into(), text.into()));
        self.closing = false;
    }

    fn open_folder(&mut self, path: &Path) {
        if let Err(e) = project::list(path) {
            return self.trouble("The folder cannot be opened", format!("{}\n{e}", path.display()));
        }
        log(&format!("opened the folder {}", short(path, None)));
        self.root = Some(path.into());
        self.folders = Folders::default();
        self.rows = None;
        self.all.found = None;
        self.side = 0;
    }

    /// Looks at the disk again.
    fn refresh(&mut self) {
        self.folders.forget();
        self.rows = None;
    }

    fn open(&mut self, path: &Path) -> bool {
        if let Some(i) = self.tabs.iter().position(|t| t.path.as_deref() == Some(path)) {
            self.now = i;
            self.tabs[i].view.take_focus();
            return true;
        }
        if self.tabs.len() >= MOST_TABS {
            self.trouble("There are too many tabs", tr("Close one first."));
            return false;
        }
        match project::read(path) {
            Ok(t) => {
                let tab = self.add();
                (tab.buffer, tab.encoding, tab.end, tab.stamp) = (Buffer::new(&t.text), t.encoding, t.end, t.stamp);
                tab.set_path(path.into());
                true
            }
            Err(e) => {
                self.trouble("The file cannot be opened", format!("{}\n{}", short(path, self.root.as_deref()), tr(&e)));
                false
            }
        }
    }

    /// A new tab, which is then in front.
    fn add(&mut self) -> &mut Tab {
        self.ids += 1;
        let mut view = View::default();
        view.take_focus();
        self.now = (self.now + 1).min(self.tabs.len());
        let tab = Tab { id: self.ids, path: None, buffer: Buffer::new(""), view, encoding: Encoding::Utf8, end: LineEnd::Unix, stamp: None, stale: false };
        self.tabs.insert(self.now, tab);
        &mut self.tabs[self.now]
    }

    fn open_at(&mut self, p: &Place) {
        if self.open(&p.file) {
            let tab = &mut self.tabs[self.now];
            let line = p.line.min(tab.buffer.lines().len() - 1);
            let at = tab.buffer.line(line).char_indices().nth(p.column).map_or(0, |c| c.0);
            tab.buffer.go(pos(line, at), false);
            tab.view.show_caret();
            tab.view.take_focus();
        }
    }

    fn place_of(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    /// Saves a tab. `sure`: also over what others have written.
    fn save(&mut self, ctx: &mut Context, i: usize, sure: bool) -> bool {
        let Some(tab) = self.tabs.get_mut(i) else { return false };
        let Some(path) = tab.path.clone() else {
            let folder = self.root.clone().unwrap_or_else(|| "/home/Documents".into());
            ctx.choose_files(FileDialog::save("save").title(tr("Save as…")).starts_in(folder).file_name("untitled.txt"));
            self.saving = Some(tab.id);
            return false;
        };
        let on_disk = project::stamp(&path);
        if !sure && on_disk.is_some() && tab.stamp.is_some() && on_disk != tab.stamp {
            self.asks = Some(Ask::Overwrite(tab.id));
            return false;
        }
        match project::write(&path, &tab.buffer.text("\n"), tab.encoding, tab.end) {
            Ok(stamp) => {
                if on_disk.is_none() {
                    self.refresh();
                }
                let tab = &mut self.tabs[i];
                (tab.stamp, tab.stale) = (stamp, false);
                tab.buffer.mark_saved();
                true
            }
            Err(Unwritten::Letter(c)) => {
                self.asks = Some(Ask::Letter(tab.id, c));
                false
            }
            Err(Unwritten::Disk(e)) => {
                self.trouble("The file was not saved", format!("{}\n{e}", path.display()));
                false
            }
        }
    }

    /// Saves all that have a file. Returns whether nothing is left.
    fn save_all(&mut self, ctx: &mut Context) -> bool {
        (0..self.tabs.len()).all(|i| self.tabs[i].path.is_none() || !self.tabs[i].buffer.is_modified() || self.save(ctx, i, false))
    }

    fn close(&mut self, i: usize) {
        self.tabs.remove(i);
        if self.now > i || self.now >= self.tabs.len() {
            self.now = self.now.saturating_sub(1);
        }
    }

    fn ask_to_close(&mut self, i: usize) {
        if self.tabs[i].buffer.is_modified() {
            self.now = i;
            self.asks = Some(Ask::Close(self.tabs[i].id));
        } else {
            self.close(i);
        }
    }

    /// Takes in what other programs have written.
    fn compare(&mut self) {
        self.refresh();
        for tab in &mut self.tabs {
            let Some(path) = &tab.path else { continue };
            let now = project::stamp(path);
            if now.is_none() || now == tab.stamp {
                continue;
            }
            if tab.buffer.is_modified() {
                tab.stale = true;
            } else if let Ok(t) = project::read(path) {
                Self::load(tab, t);
            }
        }
    }

    fn load(tab: &mut Tab, t: project::Text) {
        let at = tab.buffer.selection().1;
        (tab.buffer, tab.encoding, tab.end, tab.stamp, tab.stale) = (Buffer::new(&t.text), t.encoding, t.end, t.stamp, false);
        let at = tab.buffer.fit(at);
        tab.buffer.go(at, false);
    }

    fn state(&self) -> String {
        let mut rows = vec![vec!["now".into(), self.now.to_string()]];
        rows.extend(self.root.iter().map(|r| vec!["folder".into(), r.to_string_lossy().into_owned()]));
        for t in &self.tabs {
            if let Some(p) = &t.path {
                rows.push(vec!["file".into(), p.to_string_lossy().into_owned(), t.buffer.selection().1.line.to_string()]);
            }
        }
        to_text("codeedit", rows)
    }

    /// Opens what was open last. What is gone is left out.
    fn restore(&mut self, text: &str) {
        let read = from_text("codeedit", text, |f| Some(f.to_vec()));
        for f in read.items {
            match f.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                ["folder", p] if Path::new(p).is_dir() => self.open_folder(Path::new(p)),
                ["file", p, line] if Path::new(p).is_file() => {
                    self.now = self.tabs.len().saturating_sub(1);
                    self.open_at(&Place { file: p.into(), line: line.parse().unwrap_or(0), column: 0 });
                }
                _ => {}
            }
        }
        self.now = self.tabs.len().saturating_sub(1);
        self.asks = None;
    }

    // ---- Finding ----

    fn search(&mut self) {
        let Some(tab) = self.tabs.get(self.now) else { return };
        let of = Some((Wanted::new(&self.find.text, self.find.exact, self.find.whole), tab.id, tab.buffer.version()));
        if self.find.of != of {
            self.find.found = of.as_ref().filter(|o| !o.0.is_empty()).map(|o| tab.buffer.find_all(&o.0, MOST_FOUND)).unwrap_or_default();
            self.find.of = of;
        }
    }

    /// Goes to the next place. While one types, the one at the caret stays.
    fn next(&mut self, back: bool, typing: bool) {
        self.search();
        let Some(tab) = self.tabs.get_mut(self.now) else { return };
        let (from, to) = tab.buffer.selection();
        let found = &self.find.found;
        let next = match (back, typing) {
            (true, _) => found.iter().rev().find(|f| f.1 <= from).or(found.last()),
            (_, true) => found.iter().find(|f| f.0 >= from).or(found.first()),
            _ => found.iter().find(|f| f.0 >= to && *f != &(from, to)).or(found.first()),
        };
        if let Some((from, to)) = next.copied() {
            tab.buffer.select(from, to);
            tab.view.show_caret();
        }
    }

    fn find_everywhere(&mut self) {
        let Some(root) = self.root.clone().filter(|_| !self.all.text.is_empty()) else { return };
        if let Some((_, stop)) = self.all.work.take() {
            stop.store(true, Relaxed);
        }
        let wanted = Wanted::new(&self.all.text, self.all.exact, self.all.whole);
        let (stop, (tell, found)) = (Arc::new(AtomicBool::new(false)), channel());
        let stopped = stop.clone();
        let work = move || {
            _ = tell.send(project::search(&root, &wanted, MOST_FOUND, &stopped));
            waker().wake();
        };
        if std::thread::Builder::new().name("search".into()).spawn(work).is_ok() {
            self.all.work = Some((found, stop));
        }
    }

    /// Replaces in all files where something was found. Those that are open are changed in their
    /// tabs, and not saved.
    fn replace_everywhere(&mut self, ui: &mut Ui) {
        let Some(found) = self.all.found.take() else { return };
        let wanted = Wanted::new(&self.all.text, self.all.exact, self.all.whole);
        let (mut count, mut wrong) = (0, Vec::new());
        for (path, _) in &found.files {
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.path.as_ref() == Some(path)) {
                count += tab.buffer.replace_all(&wanted, &self.all.new);
                continue;
            }
            match project::replace(path, &wanted, &self.all.new) {
                Ok(n) => count += n,
                Err(e) => wrong.push(format!("{}: {}", short(path, self.root.as_deref()), tr(&e))),
            }
        }
        ui.toast(format!("{}: {count}", tr("Replaced")));
        if !wrong.is_empty() {
            self.trouble("Some files were not changed", wrong[..wrong.len().min(8)].join("\n"));
        }
        self.find_everywhere();
    }

    // ---- Running ----

    fn run(&mut self, ctx: &mut Context, only_file: bool) {
        let file = self.tabs.get(self.now).and_then(|t| t.path.clone());
        let command = self.root.as_ref().filter(|_| !only_file).and_then(|r| {
            let text = project::read(&r.join(run::RUN_FILE)).ok()?.text;
            Some((r.clone(), run::command_in(&text)?.to_owned()))
        });
        match command {
            Some((root, command)) => {
                if !self.save_all(ctx) {
                    return;
                }
                match run::for_folder(&root, &command, file.as_deref()) {
                    Ok(s) if self.allowed.contains(&(root, command)) => self.start(&s),
                    Ok(s) => self.asks = Some(Ask::Run(s)),
                    Err(e) => self.trouble("The program was not started", tr(e)),
                }
            }
            None => {
                let i = self.now;
                if self.tabs.get(i).is_some_and(|t| t.path.is_none() || t.buffer.is_modified()) && !self.save(ctx, i, false) {
                    return;
                }
                match file.as_deref().and_then(run::for_file) {
                    Some(s) => self.start(&s),
                    None => self.trouble(
                        "There is no program for this file",
                        tr("Files that end with .bas, .sh and .wasm can run. For others, make the file run.txt in the folder with a line like: run: sh build.sh {file}"),
                    ),
                }
            }
        }
    }

    fn start(&mut self, s: &Start) {
        self.running = None;
        self.output = Output::default();
        self.output.say(&s.line());
        self.finder = Finder::new([Some(s.folder.clone()), self.root.clone()].into_iter().flatten().collect());
        self.ended = None;
        self.output_open = true;
        match Running::start(s) {
            Ok(r) => {
                log(&format!("runs {}", s.line()));
                self.running = Some(r);
            }
            Err(e) => {
                self.output.say(&format!("{} {e}", tr("The program was not started:")));
                self.ended = Some(None);
            }
        }
        self.show_output();
    }

    /// Takes in what the program wrote.
    fn hear(&mut self) {
        let mut new = false;
        if let Some(r) = &mut self.running {
            for news in r.news.try_iter().take(64) {
                new = true;
                match news {
                    News::Wrote(b) => self.output.feed(&b),
                    News::Ended(code) => {
                        r.is_over = true;
                        self.ended = Some(code);
                    }
                }
            }
            if r.is_over {
                self.running = None;
                log(&format!("the program ended with {}", self.ended.flatten().map_or("no code".into(), |c| c.to_string())));
                self.refresh();
            }
        }
        if new {
            self.show_output();
        }
    }

    fn show_output(&mut self) {
        let was_at_end = self.output_text.selection().1.line + 1 >= self.output_text.lines().len();
        let at = self.output_text.selection().1;
        self.output_text = Buffer::new(&self.output.text());
        self.output_at = self.output_text.lines().iter().map(|l| self.finder.place(l)).collect();
        self.output_view.marked = self.output_at.iter().enumerate().filter(|p| p.1.is_some()).map(|p| p.0).collect();
        let to = if was_at_end { self.output_text.end() } else { self.output_text.fit(at) };
        self.output_text.go(to, false);
        if was_at_end {
            self.output_view.show_caret();
        }
    }

    // ---- What the user wants ----

    fn act(&mut self, ui: &mut Ui, a: Action) {
        match a {
            Action::New => _ = self.add(),
            Action::Open => {
                let folder = self.root.clone().unwrap_or_else(|| "/home".into());
                ui.ctx.choose_files(FileDialog::open_many("open").title(tr("Open files")).starts_in(folder));
            }
            Action::OpenFolder => ui.ctx.choose_files(FileDialog::folder("folder").title(tr("Open a folder")).starts_in("/home")),
            Action::Save => _ = self.save(ui.ctx, self.now, false),
            Action::SaveAll => _ = self.save_all(ui.ctx),
            Action::SaveAs => {
                if let Some(t) = self.tabs.get(self.now) {
                    let folder = t.path.as_ref().and_then(|p| p.parent()).or(self.root.as_deref()).unwrap_or(Path::new("/home/Documents"));
                    ui.ctx.choose_files(FileDialog::save("save").title(tr("Save as…")).starts_in(folder).file_name(t.name()));
                    self.saving = Some(t.id);
                }
            }
            Action::CloseTab if self.tabs.is_empty() => ui.ctx.command(Command::Close),
            Action::CloseTab => self.ask_to_close(self.now),
            Action::Find | Action::Replace => {
                if let Some(t) = self.tabs.get(self.now) {
                    let chosen = t.buffer.selected();
                    if !chosen.is_empty() && !chosen.contains('\n') && chosen.len() <= 200 {
                        self.find.text = chosen;
                    }
                    (self.find.open, self.find.focus) = (true, true);
                    self.find.replaces |= a == Action::Replace;
                }
            }
            Action::FindEverywhere => {
                if let Some(t) = self.tabs.get(self.now).map(|t| t.buffer.selected()).filter(|t| !t.is_empty() && !t.contains('\n') && t.len() <= 200) {
                    self.all.text = t;
                }
                (self.side, self.side_open, self.all.focus) = (1, true, true);
            }
            Action::Go if !self.tabs.is_empty() => self.go = Some((String::new(), true)),
            Action::Next(back) => self.next(back, false),
            Action::Turn(back) => {
                let n = self.tabs.len().max(1);
                self.now = (self.now + if back { n - 1 } else { 1 }) % n;
                if let Some(t) = self.tabs.get_mut(self.now) {
                    t.view.take_focus();
                }
            }
            Action::Run | Action::RunFile => self.run(ui.ctx, a == Action::RunFile),
            Action::Stop => {
                if let Some(r) = &self.running {
                    r.stop();
                }
            }
            Action::Side => self.side_open = !self.side_open,
            _ => {
                let Some(t) = self.tabs.get_mut(self.now) else { return };
                match a {
                    Action::Indent(back) => t.view.tab(&mut t.buffer, back),
                    Action::Comment => t.view.comment(&mut t.buffer),
                    Action::Wrap => t.view.wrap = !t.view.wrap,
                    Action::Undo => _ = t.buffer.undo(),
                    Action::Redo => _ = t.buffer.redo(),
                    _ => return,
                }
                if matches!(a, Action::Undo | Action::Redo) {
                    t.view.show_caret();
                }
            }
        }
    }

    fn is_free(&self) -> bool {
        self.asks.is_none() && self.naming.is_none() && self.go.is_none()
    }

    fn shortcut(ctx: &mut Context) -> Option<Action> {
        let shift = ctx.input.modifiers.shift;
        let all = [
            ('n', Action::New),
            ('t', Action::New),
            ('o', if shift { Action::OpenFolder } else { Action::Open }),
            ('s', if shift { Action::SaveAs } else { Action::Save }),
            ('w', Action::CloseTab),
            ('f', if shift { Action::FindEverywhere } else { Action::Find }),
            ('h', Action::Replace),
            ('g', Action::Go),
            ('b', Action::Side),
            ('/', Action::Comment),
        ];
        all.into_iter().find(|(k, _)| ctx.input.take_shortcut(*k)).map(|a| a.1)
    }

    // ---- What is shown ----

    fn tab_strip(&mut self, ui: &mut Ui) {
        let (mut to, mut away, mut place) = (None, None, (0.0, 0.0));
        let (room, height) = (ui.available_width(), ui.ctx.theme.control_height);
        let strip = || Scroll::horizontal().id("tabs").width(room).height(height).fade_sides(12.0, 12.0);
        strip().show(ui, |ui| {
            ui.spacing = 4.0;
            let start = ui.cursor().x;
            for (i, t) in self.tabs.iter().enumerate() {
                ui.keyed(t.id, |ui| {
                    let r = ui.add(Chip::new(t.label()).selected(i == self.now).removable());
                    if r.changed {
                        away = Some(i);
                    } else if r.clicked {
                        to = Some(i);
                    }
                    if i == self.now {
                        place = (r.rect.min.x - start, r.rect.max.x - start);
                    }
                });
            }
        });
        // The tab that is new in front comes into view.
        let now = self.tabs.get(self.now).map(|t| t.id);
        if self.shown != now {
            self.shown = now;
            let at = strip().offset(ui).x;
            let x = at.min(place.0 - 16.0).max(place.1 + 16.0 - room);
            if x != at {
                strip().scroll_to(ui, vec2(x, 0.0));
            }
        }
        if let Some(i) = away {
            self.ask_to_close(i);
        } else if let Some(i) = to {
            self.now = i;
            self.tabs[i].view.take_focus();
        }
    }

    fn side(&mut self, ui: &mut Ui) {
        ui.padded(Insets { left: 10.0, top: 10.0, right: 10.0, bottom: 6.0 }, |ui| {
            ui.add(Segmented::new(&mut self.side, &[tr("Files"), tr("Search")]).width(ui.available_width()));
        });
        if self.root.is_none() {
            ui.padded(16.0, |ui| {
                ui.caption(tr("Open a folder to see its files here."));
                if ui.add(Button::new(tr("Open a folder…")).small()).clicked {
                    self.later = Some(Action::OpenFolder);
                }
            });
        } else if self.side == 0 {
            self.tree(ui);
        } else {
            self.everywhere(ui);
        }
    }

    fn tree(&mut self, ui: &mut Ui) {
        let Some(root) = self.root.clone() else { return };
        let rows = self.rows.take().unwrap_or_else(|| self.folders.rows(&root));
        let now = self.tabs.get(self.now).and_then(|t| t.path.clone());
        let (mut open, mut naming, mut delete, mut run) = (None, None, None, None);
        ui.padded(Insets { left: 14.0, top: 0.0, right: 10.0, bottom: 4.0 }, |ui| {
            ui.row(|ui| {
                ui.caption(root.file_name().map_or("/".into(), |n| n.to_string_lossy().into_owned()));
                ui.row_right(|ui| {
                    ui.spacing = 2.0;
                    for (icon, name, is_folder) in [(icons::PLUS, "New file", false), (icons::FOLDER_PLUS, "New folder", true)] {
                        if ui.add(Button::icon_only(icon).plain().small()).tooltip(ui, tr(name)).clicked {
                            naming = Some(if is_folder { Naming::Folder(root.clone()) } else { Naming::File(root.clone()) });
                        }
                    }
                });
            });
        });
        ui.padded(Insets { left: 8.0, top: 0.0, right: 8.0, bottom: 0.0 }, |ui| {
            ui.spacing = 0.0;
            Scroll::vertical().id("tree").height(ui.available_height()).show_rows(ui, 32.0, rows.len(), |ui, range| {
                for (depth, e) in &rows[range] {
                    let is_open = e.is_dir && self.folders.open.contains(&e.path);
                    let icon = match e.is_dir {
                        true if is_open => icons::FOLDER_OPEN,
                        true => icons::FOLDER,
                        false if Language::of(&e.name) == Language::Plain => icons::DOCUMENT,
                        false => icons::CODE,
                    };
                    let tint = e.is_dir.then_some(ui.ctx.theme.accent);
                    let r = Row { icon: Some(icon), tint, title: &e.name, depth: *depth, selected: Some(&e.path) == now.as_ref(), ..Row::default() }
                        .show(ui, &e.path);
                    if r.clicked {
                        open = Some(e.clone());
                    }
                    let inside = if e.is_dir { e.path.clone() } else { e.path.parent().unwrap_or(&root).to_owned() };
                    r.context_menu(ui, |ui| {
                        if run::for_file(&e.path).is_some() && !e.is_dir && ui.add(MenuItem::new(tr("Run")).icon(icons::PLAY)).clicked {
                            run = Some(e.path.clone());
                        }
                        if ui.add(MenuItem::new(tr("New file…")).icon(icons::PLUS)).clicked {
                            naming = Some(Naming::File(inside.clone()));
                        }
                        if ui.add(MenuItem::new(tr("New folder…")).icon(icons::FOLDER_PLUS)).clicked {
                            naming = Some(Naming::Folder(inside.clone()));
                        }
                        if ui.add(MenuItem::new(tr("Rename…")).icon(icons::PENCIL)).clicked {
                            naming = Some(Naming::Rename(e.path.clone()));
                        }
                        if ui.add(MenuItem::new(tr("Move to the trash")).icon(icons::TRASH).destructive()).clicked {
                            delete = Some(e.path.clone());
                        }
                    });
                }
            });
        });
        if rows.is_empty() && naming.is_none() {
            ui.padded(16.0, |ui| ui.caption(tr("The folder is empty.")));
        }
        self.rows = Some(rows);
        if let Some(e) = open {
            if e.is_dir {
                if !self.folders.open.remove(&e.path) {
                    self.folders.open.insert(e.path);
                }
                self.rows = None;
                ui.ctx.request_repaint();
            } else {
                self.open(&e.path);
            }
        }
        if let Some(n) = naming {
            let name = if let Naming::Rename(p) = &n { p.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()) } else { String::new() };
            self.naming = Some((n, name, true));
        }
        if let Some(p) = delete {
            self.asks = Some(Ask::Delete(p));
        }
        if let Some(s) = run.as_deref().and_then(run::for_file)
            && self.save_all(ui.ctx)
        {
            self.start(&s);
        }
    }

    fn everywhere(&mut self, ui: &mut Ui) {
        let (mut go, mut replace, mut to) = (false, false, None);
        ui.padded(Insets { left: 10.0, top: 2.0, right: 10.0, bottom: 6.0 }, |ui| {
            ui.spacing = 6.0;
            let width = ui.available_width();
            let r = ui.add(TextField::new(tr("Find in all files"), &mut self.all.text).search().width(width).max_length(200));
            if std::mem::take(&mut self.all.focus) {
                ui.ctx.set_focus(Some(r.id));
            }
            go = r.submitted(ui);
            ui.add(TextField::new(tr("Replace with"), &mut self.all.new).width(width).max_length(1000));
            ui.row(|ui| {
                ui.spacing = 4.0;
                for (label, name, on) in [("Aa", "Match case", &mut self.all.exact), ("“ ”", "Whole words", &mut self.all.whole)] {
                    if ui.add(Button::new(label).clear().small().selected(*on)).tooltip(ui, tr(name)).clicked {
                        *on = !*on;
                        go = true;
                    }
                }
                ui.row_right(|ui| {
                    let some = self.all.work.is_none() && self.all.found.as_ref().is_some_and(|f| f.count > 0);
                    replace = ui.enabled(some, |ui| ui.add(Button::new(tr("Replace all…")).small())).clicked;
                });
            });
            if self.all.work.is_some() {
                ui.add(Spinner::default().diameter(18.0));
            } else if let Some(f) = &self.all.found {
                let more = if f.cut { "+" } else { "" };
                ui.caption(if f.count == 0 {
                    tr("Nothing was found").to_owned()
                } else {
                    format!("{}{more} {} {} {}", f.count, tr("places in"), f.files.len(), tr("files"))
                });
            } else {
                ui.caption(tr("Press Enter to search."));
            }
        });
        if let Some(f) = &self.all.found {
            let root = self.root.as_deref();
            // A file and its places are one row each.
            let rows: Vec<(usize, Option<usize>)> =
                f.files.iter().enumerate().flat_map(|(i, x)| std::iter::once((i, None)).chain((0..x.1.len()).map(move |h| (i, Some(h))))).collect();
            ui.padded(Insets { left: 8.0, top: 0.0, right: 8.0, bottom: 0.0 }, |ui| {
                ui.spacing = 0.0;
                Scroll::vertical().id("found").height(ui.available_height()).show_rows(ui, 32.0, rows.len(), |ui, range| {
                    for &(i, h) in &rows[range] {
                        let (path, hits) = &f.files[i];
                        match h.map(|h| &hits[h]) {
                            None => {
                                Row { icon: Some(icons::DOCUMENT), title: &short(path, root), end: &hits.len().to_string(), ..Row::default() }
                                    .show(ui, ("file", i));
                            }
                            Some(hit) => {
                                let end = (hit.line + 1).to_string();
                                if (Row { title: &hit.text, end: &end, depth: 1, ..Row::default() }).show(ui, ("hit", i, h)).clicked {
                                    to = Some((path.clone(), hit.clone()));
                                }
                            }
                        }
                    }
                });
            });
        }
        if go {
            self.find_everywhere();
        }
        if replace {
            self.asks = Some(Ask::ReplaceAll);
        }
        if let Some((path, hit)) = to
            && self.open(&path)
        {
            let t = &mut self.tabs[self.now];
            // The text may have changed since.
            let (a, z) = (t.buffer.fit(pos(hit.line, hit.at.start)), t.buffer.fit(pos(hit.line, hit.at.end)));
            t.buffer.select(a, z);
            t.view.show_caret();
        }
    }

    fn find_bar(&mut self, ui: &mut Ui) {
        self.search();
        let chosen = self.tabs[self.now].buffer.selection();
        let at = self.find.found.iter().position(|f| *f == chosen);
        let n = self.find.found.len();
        let count = match at {
            _ if self.find.text.is_empty() => String::new(),
            _ if n == 0 => tr("None").into(),
            None => n.to_string(),
            Some(i) => format!("{}/{n}", i + 1),
        };
        let (mut step, mut close, mut one, mut all) = (None, false, false, false);
        ui.padded(Insets { left: 12.0, top: 0.0, right: 12.0, bottom: 8.0 }, |ui| {
            ui.spacing = 6.0;
            ui.row(|ui| {
                ui.spacing = 4.0;
                let width = (ui.available_width() - 200.0).clamp(100.0, 340.0);
                let r = ui.add(TextField::new(tr("Find"), &mut self.find.text).suffix(count.as_str()).width(width).max_length(200));
                if std::mem::take(&mut self.find.focus) {
                    ui.ctx.set_focus(Some(r.id));
                }
                if r.submitted(ui) {
                    step = Some((ui.ctx.input.modifiers.shift, false));
                } else if r.changed {
                    step = Some((false, true));
                }
                for (icon, name, back) in [(icons::ARROW_UP, "Find previous", true), (icons::ARROW_DOWN, "Find next", false)] {
                    if ui.add(Button::icon_only(icon).clear().small()).tooltip(ui, tr(name)).clicked {
                        step = Some((back, false));
                    }
                }
                for (label, name, on) in [("Aa", "Match case", &mut self.find.exact), ("“ ”", "Whole words", &mut self.find.whole)] {
                    if ui.add(Button::new(label).clear().small().selected(*on)).tooltip(ui, tr(name)).clicked {
                        *on = !*on;
                    }
                }
                close = ui.add(Button::icon_only(icons::CLOSE).clear().small()).tooltip(ui, tr("Close")).clicked;
            });
            if self.find.replaces {
                ui.row(|ui| {
                    ui.spacing = 6.0;
                    let width = (ui.available_width() - 200.0).clamp(100.0, 340.0);
                    one = ui.add(TextField::new(tr("Replace with"), &mut self.find.new).width(width).max_length(1000)).submitted(ui);
                    one |= ui.add(Button::new(tr("Replace")).small()).clicked;
                    all = ui.add(Button::new(tr("All")).small()).clicked;
                });
            }
        });
        if let Some((back, typing)) = step {
            self.next(back, typing);
        }
        let tab = &mut self.tabs[self.now];
        if one && self.find.found.contains(&tab.buffer.selection()) {
            tab.buffer.insert(&self.find.new);
            self.next(false, false);
        } else if one {
            self.next(false, false);
        } else if all {
            let n = tab.buffer.replace_all(&Wanted::new(&self.find.text, self.find.exact, self.find.whole), &self.find.new);
            ui.toast(format!("{}: {n}", tr("Replaced")));
        }
        if close || (self.is_free() && ui.ctx.take_escape()) {
            self.find.open = false;
            self.tabs[self.now].view.take_focus();
        }
    }

    fn editor(&mut self, ui: &mut Ui) {
        ui.spacing = 0.0;
        if self.tabs.is_empty() {
            let text = tr("Open a folder with your program, or start with a new file.");
            if kit::empty(ui, icons::CODE, tr("Nothing is open"), text, Some(tr("Open a folder…"))) {
                self.later = Some(Action::OpenFolder);
            }
            return;
        }
        ui.padded(Insets { left: 12.0, top: 8.0, right: 12.0, bottom: 8.0 }, |ui| self.tab_strip(ui));
        if self.tabs.is_empty() {
            return;
        }
        if self.tabs[self.now].stale {
            self.stale(ui);
        }
        if self.find.open {
            self.find_bar(ui);
        }
        let none = Vec::new();
        let found = if self.find.open { &self.find.found } else { &none };
        let tab = &mut self.tabs[self.now];
        let r = ui.keyed(tab.id, |ui| tab.view.show(ui, tr("Code"), &mut tab.buffer, found)).inner;
        self.is_writing = r.focused;
        let mut wants = None;
        r.context_menu(ui, |ui| {
            let has = tab.buffer.has_selection();
            if ui.enabled(has, |ui| ui.add(MenuItem::new(tr("Cut")).shortcut("Ctrl+X")).clicked) {
                tab.view.cut(ui, &mut tab.buffer);
            }
            if ui.enabled(has, |ui| ui.add(MenuItem::new(tr("Copy")).shortcut("Ctrl+C")).clicked) {
                tab.view.copy(ui, &tab.buffer);
            }
            if ui.add(MenuItem::new(tr("Paste")).shortcut("Ctrl+V")).clicked {
                tab.view.wants_paste = true;
                ui.ctx.command(Command::Paste);
            }
            ui.separator();
            for (name, keys, a) in [("Comment or not", "Ctrl+/", Action::Comment), ("Find in all files", "Ctrl+Shift+F", Action::FindEverywhere)] {
                if ui.add(MenuItem::new(tr(name)).shortcut(keys)).clicked {
                    wants = Some(a);
                }
            }
        });
        self.later = self.later.or(wants);
    }

    fn stale(&mut self, ui: &mut Ui) {
        let tab = &mut self.tabs[self.now];
        ui.padded(Insets { left: 12.0, top: 0.0, right: 12.0, bottom: 8.0 }, |ui| {
            let r = Banner::warning(tr("Another program has changed this file")).text(tr("You have changed it here too.")).action(tr("Load it again")).show(ui);
            if r && let Some(Ok(t)) = tab.path.as_deref().map(project::read) {
                Self::load(tab, t);
            }
        });
    }

    fn output(&mut self, ui: &mut Ui) {
        ui.spacing = 0.0;
        let mut close = false;
        ui.padded(Insets { left: 14.0, top: 8.0, right: 12.0, bottom: 4.0 }, |ui| {
            ui.row(|ui| {
                ui.spacing = 8.0;
                ui.strong(tr("Output"));
                match (&self.running, self.ended) {
                    (Some(_), _) => _ = ui.add(Badge::new(tr("Runs")).tint(ui.ctx.theme.accent)),
                    (None, Some(Some(0))) => _ = ui.add(Badge::new(tr("Ended")).tint(ui.ctx.theme.success)),
                    (None, Some(Some(c))) => _ = ui.add(Badge::new(format!("{} {c}", tr("Ended with"))).tint(ui.ctx.theme.danger)),
                    _ => {}
                }
                let n = self.output_view.marked.len();
                if n > 0 {
                    ui.caption(format!("{n} {}", tr("lines lead to files")));
                }
                ui.row_right(|ui| {
                    ui.spacing = 4.0;
                    if ui.add(Button::icon_only(icons::COPY).plain().small()).tooltip(ui, tr("Copy")).clicked {
                        ui.ctx.copy_text(self.output.text());
                        ui.toast(tr("Copied"));
                    }
                    close = ui.add(Button::icon_only(icons::CLOSE).plain().small()).tooltip(ui, tr("Close")).clicked;
                });
            });
        });
        let all = ui.available();
        let foot = if self.running.is_some() { 44.0 } else { 0.0 };
        let place = rect(all.min.x, all.min.y, all.width(), (all.height() - foot).max(20.0));
        let r = ui.at(ui.id().with("output"), place, |ui| ui.clipped(place, |ui| self.output_view.show(ui, tr("Output"), &mut self.output_text, &[]))).inner;
        if r.clicked
            && !self.output_text.has_selection()
            && let Some(Some(p)) = self.output_at.get(self.output_text.selection().1.line).cloned()
        {
            self.open_at(&p);
        }
        if foot > 0.0 {
            let below = rect(all.min.x, place.max.y, all.width(), foot).inset(Insets { left: 12.0, top: 4.0, right: 12.0, bottom: 6.0 });
            let mut send = false;
            ui.at(ui.id().with("input"), below, |ui| {
                send = ui.add(TextField::new(tr("Type a line for the program"), &mut self.input).width(ui.available_width()).max_length(2000)).submitted(ui);
            });
            if send && let Some(r) = &self.running {
                r.type_line(&std::mem::take(&mut self.input));
            }
        }
        self.output_open &= !close;
    }

    // ---- Questions ----

    fn dialogs(&mut self, ui: &mut Ui) {
        self.name_something(ui);
        self.go_to_line(ui);
        let Some(asks) = self.asks.take() else { return };
        let name = |id: u64| self.place_of(id).map_or(String::new(), |i| self.tabs[i].name());
        let (cancel, mut open) = (tr("Cancel"), true);
        let answer = match &asks {
            Ask::Close(id) => {
                let title = format!("{} {}?", tr("Do you want to save changes to"), name(*id));
                ui.alert(&mut open, &title, tr("What is not saved is lost."), &[cancel, tr("Don't save"), tr("Save")])
            }
            Ask::Overwrite(id) => {
                let title = format!("{}: {}", tr("Another program has changed the file"), name(*id));
                ui.alert(&mut open, &title, tr("Saving replaces what it wrote."), &[cancel, tr("Replace")])
            }
            Ask::Letter(_, c) => {
                let text = format!("“{c}” – {}", tr("The encoding of this file does not have this letter. UTF-8 has all of them."));
                ui.alert(&mut open, tr("Save as UTF-8?"), &text, &[cancel, tr("Save as UTF-8")])
            }
            Ask::Delete(p) => {
                let title = format!("{} {}?", tr("Move to the trash:"), short(p, self.root.as_deref()));
                ui.alert(&mut open, &title, tr("You can put it back from the trash in Files."), &[cancel, tr("Move")])
            }
            Ask::ReplaceAll => {
                let f = self.all.found.as_ref().map_or((0, 0), |f| (f.count, f.files.len()));
                let title = format!("{} ({}, {} {})", tr("Replace in all files?"), f.0, f.1, tr("files"));
                ui.alert(
                    &mut open,
                    &title,
                    tr("Files in tabs are changed there and not saved. The others are written at once, and there is no undo for them."),
                    &[cancel, tr("Replace")],
                )
            }
            Ask::Run(s) => {
                let text = format!(
                    "{}\n\n{}",
                    s.line(),
                    tr("This command stands in run.txt of the folder. It can do all that you can. Only run it if you trust the folder.")
                );
                ui.alert(&mut open, tr("Run this command?"), &text, &[cancel, tr("Run")])
            }
            Ask::Trouble(title, text) => ui.alert(&mut open, title, text, &[tr("OK")]),
        };
        let Some(answer) = answer else {
            if open {
                self.asks = Some(asks);
            } else {
                self.closing = false;
            }
            return;
        };
        self.answer(ui, asks, answer);
        ui.ctx.request_repaint();
    }

    fn answer(&mut self, ui: &mut Ui, asks: Ask, answer: usize) {
        match (asks, answer) {
            (Ask::Close(id), 1) => {
                if let Some(i) = self.place_of(id) {
                    self.close(i);
                }
            }
            (Ask::Close(id), 2) => {
                if let Some(i) = self.place_of(id)
                    && self.save(ui.ctx, i, false)
                {
                    self.close(i);
                }
            }
            (Ask::Overwrite(id), 1) => {
                if let Some(i) = self.place_of(id) {
                    self.save(ui.ctx, i, true);
                }
            }
            (Ask::Letter(id, _), 1) => {
                if let Some(i) = self.place_of(id) {
                    self.tabs[i].encoding = Encoding::Utf8;
                    self.save(ui.ctx, i, true);
                }
            }
            (Ask::Delete(p), 1) => {
                let gone = Trash::default().put(&p.to_string_lossy(), &mut Control::default());
                match gone {
                    Ok(_) => {
                        // What is not saved stays in its tab.
                        self.tabs.retain(|t| t.buffer.is_modified() || !t.path.as_ref().is_some_and(|q| q.starts_with(&p)));
                        self.now = self.now.min(self.tabs.len().saturating_sub(1));
                        self.refresh();
                    }
                    Err(e) => self.trouble("This was not moved to the trash", rt::abi::err::name(e)),
                }
            }
            (Ask::ReplaceAll, 1) => self.replace_everywhere(ui),
            (Ask::Run(s), 1) => {
                if let Some(root) = self.root.clone()
                    && let Ok(t) = project::read(&root.join(run::RUN_FILE))
                    && let Some(c) = run::command_in(&t.text)
                {
                    self.allowed.insert((root, c.to_owned()));
                }
                self.start(&s);
            }
            _ => self.closing = false,
        }
    }

    fn name_something(&mut self, ui: &mut Ui) {
        let Some((what, mut name, focus)) = self.naming.take() else { return };
        let title = tr(match what {
            Naming::File(_) => "New file",
            Naming::Folder(_) => "New folder",
            Naming::Rename(_) => "Rename",
        });
        let (folder, old) = match &what {
            Naming::File(p) | Naming::Folder(p) => (p.clone(), None),
            Naming::Rename(p) => (p.parent().unwrap_or(p).to_owned(), Some(p.clone())),
        };
        let to = folder.join(name.trim());
        let taken = !name.trim().is_empty() && Some(&to) != old.as_ref() && to.exists();
        let wrong = if taken { tr("There is something with this name") } else { "" };
        let good = !taken && project::is_name(name.trim()) && Some(&to) != old.as_ref();
        let (mut open, mut go, mut cancel) = (true, false, false);
        ui.modal("name", &mut open, 380.0, |ui| {
            ui.heading(title);
            ui.caption(short(&folder, self.root.as_deref()));
            let r = ui.add(TextField::new(tr("Name"), &mut name).width(ui.available_width()).max_length(200).name(tr("Name")));
            if focus {
                ui.ctx.set_focus(Some(r.id));
            }
            go = r.submitted(ui);
            if !wrong.is_empty() {
                ui.caption(wrong);
            }
            ui.row_right(|ui| {
                cancel = ui.add(Button::new(tr("Cancel"))).clicked;
                go |= ui.enabled(good, |ui| ui.add(Button::new(tr(if old.is_some() { "Rename" } else { "Make" })).prominent())).clicked;
            });
        });
        if go && good {
            self.name_it(&what, &to);
        } else if open && !cancel {
            self.naming = Some((what, name, false));
        }
    }

    fn name_it(&mut self, what: &Naming, to: &Path) {
        let done = match what {
            Naming::File(folder) => {
                self.folders.open.insert(folder.clone());
                std::fs::OpenOptions::new().write(true).create_new(true).open(to).map(|_| ())
            }
            Naming::Folder(folder) => {
                self.folders.open.insert(folder.clone());
                std::fs::create_dir(to)
            }
            Naming::Rename(old) => std::fs::rename(old, to).map(|()| {
                for t in &mut self.tabs {
                    if let Some(rest) = t.path.as_ref().and_then(|p| p.strip_prefix(old).ok()) {
                        let new = if rest.as_os_str().is_empty() { to.to_owned() } else { to.join(rest) };
                        t.set_path(new);
                    }
                }
            }),
        };
        self.refresh();
        match done {
            Ok(()) if matches!(what, Naming::File(_)) => _ = self.open(to),
            Ok(()) => {}
            Err(e) => self.trouble("This did not work", format!("{}\n{e}", to.display())),
        }
    }

    fn go_to_line(&mut self, ui: &mut Ui) {
        let Some((mut text, focus)) = self.go.take() else { return };
        let Some(tab) = self.tabs.get_mut(self.now) else { return };
        let lines = tab.buffer.lines().len();
        let line = text.trim().parse::<usize>().ok().filter(|n| (1..=lines).contains(n));
        let (mut open, mut go, mut cancel) = (true, false, false);
        ui.modal("go to line", &mut open, 320.0, |ui| {
            ui.heading(tr("Go to line"));
            let r = ui.add(TextField::new(format!("1 – {lines}"), &mut text).width(ui.available_width()).max_length(9).name(tr("Line")));
            if focus {
                ui.ctx.set_focus(Some(r.id));
            }
            go = r.submitted(ui);
            ui.row_right(|ui| {
                cancel = ui.add(Button::new(tr("Cancel"))).clicked;
                go |= ui.enabled(line.is_some(), |ui| ui.add(Button::new(tr("Go")).prominent())).clicked;
            });
        });
        match line {
            Some(n) if go => {
                tab.buffer.go(pos(n - 1, 0), false);
                tab.view.show_caret();
                tab.view.take_focus();
            }
            _ if open && !cancel => self.go = Some((text, false)),
            _ => tab.view.take_focus(),
        }
    }

    /// Files and folders that the user chose.
    fn chosen(&mut self, ctx: &mut Context) {
        for p in ctx.chosen_files("open").unwrap_or_default() {
            self.open(&p);
        }
        if let Some(p) = ctx.chosen_files("folder").and_then(|f| f.into_iter().next()) {
            self.open_folder(&p);
        }
        let Some(files) = ctx.chosen_files("save") else { return };
        let i = self.saving.take().and_then(|id| self.place_of(id));
        match (i, files.into_iter().next()) {
            (Some(i), Some(p)) => {
                self.tabs[i].set_path(p);
                self.tabs[i].stamp = None;
                self.save(ctx, i, true);
            }
            _ => self.closing = false,
        }
    }

    /// Goes on with closing the window, one question after the other.
    fn leave(&mut self, ctx: &mut Context) {
        if !self.closing || self.asks.is_some() || self.saving.is_some() {
            return;
        }
        match self.tabs.iter().position(|t| t.buffer.is_modified()) {
            Some(i) => self.ask_to_close(i),
            None => ctx.command(Command::Close),
        }
    }

    fn keep_state(&self) {
        if let Err(e) = std::fs::write(STATE, self.state()) {
            log(&format!("{STATE}: {e}"));
        }
    }

    fn menu(&mut self, ui: &mut Ui) {
        let has = !self.tabs.is_empty();
        let wraps = self.tabs.get(self.now).is_some_and(|t| t.view.wrap);
        let mut chosen = None;
        more(ui, tr("More"), 300.0, |ui| {
            let item = |ui: &mut Ui, on: bool, name: &str, keys: &str, a: Action, chosen: &mut Option<Action>| {
                if ui.enabled(on, |ui| ui.add(MenuItem::new(tr(name)).shortcut(keys)).clicked) {
                    *chosen = Some(a);
                }
            };
            item(ui, true, "Open a folder…", "Ctrl+Shift+O", Action::OpenFolder, &mut chosen);
            item(ui, true, "Open files…", "Ctrl+O", Action::Open, &mut chosen);
            item(ui, true, "New file", "Ctrl+N", Action::New, &mut chosen);
            ui.separator();
            item(ui, has, "Save as…", "Ctrl+Shift+S", Action::SaveAs, &mut chosen);
            item(ui, has, "Save all", "", Action::SaveAll, &mut chosen);
            ui.separator();
            item(ui, has, "Undo", "Ctrl+Z", Action::Undo, &mut chosen);
            item(ui, has, "Redo", "Ctrl+Y", Action::Redo, &mut chosen);
            item(ui, has, "Find", "Ctrl+F", Action::Find, &mut chosen);
            item(ui, has, "Replace", "Ctrl+H", Action::Replace, &mut chosen);
            item(ui, true, "Find in all files", "Ctrl+Shift+F", Action::FindEverywhere, &mut chosen);
            item(ui, has, "Go to line", "Ctrl+G", Action::Go, &mut chosen);
            item(ui, has, "Comment or not", "Ctrl+/", Action::Comment, &mut chosen);
            ui.separator();
            item(ui, has, "Run only this file", "Ctrl+F5", Action::RunFile, &mut chosen);
            if ui.add(MenuItem::new(tr("Show output")).checked(self.output_open)).clicked {
                self.output_open = !self.output_open;
            }
            if ui.add(MenuItem::new(tr("Show the side")).shortcut("Ctrl+B").checked(self.side_open)).clicked {
                chosen = Some(Action::Side);
            }
            if ui.enabled(has, |ui| ui.add(MenuItem::new(tr("Wrap long lines")).checked(wraps)).clicked) {
                chosen = Some(Action::Wrap);
            }
        });
        self.later = self.later.or(chosen);
    }
}

impl Program for Code {
    fn header(&mut self, ui: &mut Ui) {
        if kit::is_narrow(ui) {
            MenuButton::new(tr("Files")).icon(icons::FOLDER).chevron().menu_width(300.0).show(ui, |ui| {
                let r = ui.allocate(vec2(ui.available_width(), 340.0));
                ui.at(ui.id().with("side"), r, |ui| ui.clipped(r, |ui| self.side(ui)));
            });
        } else if let Some(t) = self.tabs.get(self.now) {
            let c = t.buffer.selection().1;
            let column = t.buffer.line(c.line)[..c.at].chars().count() + 1;
            ui.caption(format!("{}, {}:{column}", t.view.language().name(), c.line + 1));
        }
        let changed = self.tabs.get(self.now).is_some_and(|t| t.buffer.is_modified());
        let has = !self.tabs.is_empty();
        ui.row_right(|ui| {
            if ui.enabled(changed, |ui| tool(ui, icons::SAVE, tr("Save (Ctrl+S)"))) {
                self.later = Some(Action::Save);
            }
            if self.running.is_some() {
                if tool(ui, icons::STOP, tr("Stop (Shift+F5)")) {
                    self.later = Some(Action::Stop);
                }
            } else if ui.enabled(has || self.root.is_some(), |ui| tool(ui, icons::PLAY, tr("Save and run (F5)"))) {
                self.later = Some(Action::Run);
            }
            self.menu(ui);
        });
    }

    fn ui(&mut self, ui: &mut Ui) {
        self.hear();
        if let Some(f) = self.all.work.as_ref().and_then(|w| w.0.try_recv().ok()) {
            (self.all.work, self.all.found) = (None, Some(f));
        }
        self.chosen(ui.ctx);
        if self.is_free() {
            let a = self.later.take().or_else(|| Self::shortcut(ui.ctx));
            if let Some(a) = a {
                self.act(ui, a);
                ui.ctx.request_repaint();
            }
        }
        self.later = None;
        ui.spacing = 0.0;
        let mut side_open = self.side_open && !kit::is_narrow(ui);
        let (mut width, mut height, mut shows) = (self.side_width, self.output_height, self.output_open);
        // The first pane of the outer one is the side.
        Split::new("side", &mut width).range(170.0..=420.0).open(&mut side_open).show(ui, |ui, pane| match pane {
            Pane::First => self.side(ui),
            Pane::Second => {
                Split::new("output", &mut height).stacked().size_of_second().range(90.0..=500.0).open(&mut shows).show(ui, |ui, pane| match pane {
                    Pane::First => self.editor(ui),
                    Pane::Second => self.output(ui),
                });
            }
        });
        (self.side_width, self.output_height) = (width, height);
        self.output_open &= shows;
        self.dialogs(ui);
        self.leave(ui.ctx);
    }

    fn system_event(&mut self, ctx: &mut Context, e: &abi::Event) -> bool {
        if e.kind == ev::FOCUS {
            self.compare();
            ctx.request_repaint();
        }
        if e.kind != ev::KEY_DOWN || !ctx.has_keyboard() || !self.is_free() {
            return false;
        }
        let (ctrl, shift) = (e.mods & mods::CTRL != 0, e.mods & mods::SHIFT != 0);
        let writes = self.is_writing && !self.tabs.is_empty() && ctx.wants_keyboard();
        self.later = Some(match e.code {
            key::TAB if ctrl => Action::Turn(shift),
            key::TAB if writes && e.mods & mods::ALT == 0 => Action::Indent(shift),
            c if c == key::f(3) => Action::Next(shift),
            c if c == key::f(5) && shift => Action::Stop,
            c if c == key::f(5) => {
                if ctrl {
                    Action::RunFile
                } else {
                    Action::Run
                }
            }
            _ => return false,
        });
        ctx.request_repaint();
        true
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        self.closing = self.tabs.iter().any(|t| t.buffer.is_modified());
        if self.closing {
            ctx.request_repaint();
        } else {
            self.keep_state();
        }
        !self.closing
    }
}

/// Runs a file or the command of a folder, and prints what it writes.
fn run_here(path: &Path) -> Result<i32, String> {
    let start = if path.is_dir() {
        let text = project::read(&path.join(run::RUN_FILE)).map_err(|e| format!("{}: {e}", run::RUN_FILE))?.text;
        run::for_folder(path, run::command_in(&text).ok_or("run.txt has no line that begins with run:")?, None)?
    } else {
        run::for_file(path).filter(|_| path.is_file()).ok_or("there is no program for this file")?
    };
    let mut r = Running::start(&start)?;
    let mut out = Output::default();
    let code = loop {
        match r.news.recv().map_err(|e| e.to_string())? {
            News::Wrote(b) => out.feed(&b),
            News::Ended(c) => break c,
        }
    };
    r.is_over = true;
    let text = out.text();
    print!("{text}");
    let mut finder = Finder::new(vec![start.folder.clone()]);
    let places: Vec<String> = text.lines().filter_map(|l| finder.place(l)).map(|p| format!("{}:{}", short(&p.file, Some(&start.folder)), p.line + 1)).collect();
    tell(&format!("{} places: {}", places.len(), places.join(" ")));
    code.ok_or_else(|| "nobody knows how the program ended".into())
}

/// Answers in the terminal, and in the log.
fn tell(s: &str) {
    println!("codeedit: {s}");
    log(s);
}

fn command(args: &[String]) -> i32 {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let find = |folder: &str, text: &str| {
        if !Path::new(folder).is_dir() || text.is_empty() {
            return Err("this needs a folder and a text".to_owned());
        }
        Ok(project::search(Path::new(folder), &Wanted::new(text, true, false), MOST_FOUND, &AtomicBool::new(false)))
    };
    let done = match args[..] {
        ["--find", folder, text] => find(folder, text).map(|f| {
            for (path, hits) in &f.files {
                hits.iter().for_each(|h| println!("{}:{}: {}", short(path, Some(Path::new(folder))), h.line + 1, h.text));
            }
            tell(&format!("{} places in {} files", f.count, f.files.len()));
            0
        }),
        ["--replace", folder, text, new] => find(folder, text).and_then(|f| {
            let mut n = 0;
            for (path, _) in &f.files {
                n += project::replace(path, &Wanted::new(text, true, false), new).map_err(|e| format!("{}: {e}", path.display()))?;
            }
            tell(&format!("{n} replaced"));
            Ok(0)
        }),
        ["--run", path] => run_here(Path::new(path)).inspect(|code| tell(&format!("ended with {code}"))),
        _ => {
            println!("usage: codeedit [FILE|FOLDER]... | --find FOLDER TEXT | --replace FOLDER TEXT NEW | --run FILE|FOLDER");
            return 2;
        }
    };
    done.unwrap_or_else(|e| {
        tell(&format!("refused: {e}"));
        1
    })
}

pub fn main() {
    alovira::add_words(include_str!("th.txt"));
    let args = rt::args();
    if args.first().is_some_and(|a| a.starts_with("--")) {
        std::process::exit(command(&args));
    }
    let mut code = Code::new();
    if args.is_empty() {
        code.restore(&std::fs::read_to_string(STATE).unwrap_or_default());
    }
    for a in &args {
        let p = std::path::absolute(a).unwrap_or_else(|_| a.into());
        if p.is_dir() {
            code.open_folder(&p);
        } else {
            code.open(&p);
        }
    }
    log("ready");
    App::new(tr("Code Editor")).size(1040.0, 700.0).run_program(code);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::tests::Place as Folder;

    #[test]
    fn what_was_open_comes_back() {
        let p = Folder::new("state");
        let (a, b) = (p.file("a.rs", "one\ntwo\nthree"), p.file("b.bas", "x"));
        let mut c = Code::new();
        c.open_folder(&p.0);
        c.open_at(&Place { file: a.clone(), line: 2, column: 3 });
        c.open(&b);
        c.add();
        let text = c.state();
        std::fs::remove_file(&b).unwrap();
        let mut d = Code::new();
        d.restore(&text);
        assert_eq!((d.root.as_ref(), d.tabs.len()), (Some(&p.0), 1));
        assert_eq!((d.tabs[0].path.as_ref(), d.tabs[0].buffer.selection().1), (Some(&a), pos(2, 0)));
        for end in (0..text.len()).filter(|i| text.is_char_boundary(*i)) {
            Code::new().restore(&text[..end]);
        }
    }

    #[test]
    fn a_file_is_open_only_once_and_closing_goes_to_its_neighbor() {
        let p = Folder::new("tabs");
        let all: Vec<PathBuf> = ["a", "b", "c"].map(|n| p.file(n, n)).into();
        let mut c = Code::new();
        for f in &all {
            assert!(c.open(f));
        }
        assert!(c.open(&all[0]) && c.now == 0 && c.tabs.len() == 3);
        c.now = 2;
        c.close(0);
        assert_eq!((c.now, c.tabs[c.now].name().as_str()), (1, "c"));
        c.close(1);
        c.close(0);
        assert_eq!((c.now, c.tabs.len()), (0, 0));
        assert!(!c.open(&p.0.join("none")) && matches!(c.asks, Some(Ask::Trouble(..))));
    }

    #[test]
    fn changes_of_others_are_taken_in_or_shown() {
        let p = Folder::new("stale");
        let (a, b) = (p.file("a", "1"), p.file("b", "1"));
        let mut c = Code::new();
        c.open(&a);
        c.open(&b);
        c.tabs[1].buffer.insert("mine");
        p.file("a", "new text");
        p.file("b", "new text");
        c.compare();
        assert_eq!((c.tabs[0].buffer.text("\n").as_str(), c.tabs[0].stale), ("new text", false));
        assert_eq!((c.tabs[1].buffer.text("\n").as_str(), c.tabs[1].stale), ("mine1", true));
    }

    #[test]
    fn a_new_name_goes_to_the_tabs() {
        let p = Folder::new("rename");
        let f = p.file("in/a.txt", "1");
        let mut c = Code::new();
        c.open_folder(&p.0);
        c.open(&f);
        c.name_it(&Naming::Rename(p.0.join("in")), &p.0.join("out"));
        assert_eq!(c.tabs[0].path, Some(p.0.join("out").join("a.txt")));
        c.name_it(&Naming::Rename(p.0.join("out/a.txt")), &p.0.join("out/a.rs"));
        assert_eq!((c.tabs[0].name().as_str(), c.tabs[0].view.language()), ("a.rs", Language::Rust));
        c.name_it(&Naming::File(p.0.clone()), &p.0.join("new.bas"));
        assert_eq!(c.tabs[c.now].name(), "new.bas");
        c.name_it(&Naming::File(p.0.clone()), &p.0.join("new.bas"));
        assert!(matches!(c.asks, Some(Ask::Trouble(..))), "a file that is there is not emptied");
    }

    #[test]
    fn output_leads_to_places() {
        let p = Folder::new("output");
        p.file("a.bas", "1\n2\n3");
        let mut c = Code::new();
        c.finder = Finder::new(vec![p.0.clone()]);
        c.output.feed(b"hello\r\na.bas, line 2: Syntax error\r\n");
        c.show_output();
        assert_eq!(c.output_view.marked, [1]);
        let at = c.output_at[1].clone().unwrap();
        c.open_at(&at);
        assert_eq!(c.tabs[0].buffer.selection().1, pos(1, 0));
        c.open_at(&Place { file: at.file, line: 99, column: 99 });
        assert_eq!(c.tabs[0].buffer.selection().1, pos(2, 0));
    }
}
