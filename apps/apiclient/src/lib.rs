//! API Client: sends requests to web services, shows what they answer, and keeps requests.
//!
//! From a terminal: `apiclient --send METHOD ADDRESS [-H "Name: value"]… [-d BODY]`.

mod call;
#[cfg(not(target_os = "ochre"))]
mod host;
mod json;
mod net;

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use alovira::prelude::*;
use alovira::{FileDialog, icons, kit, waker};
use codeview::{Buffer, Language, View};
use notepad::parts::{Row, more, tool};
use notes::keep;
use rt::http::Client;

use call::{Call, Header, Kept, METHODS, MOST_BODY, MOST_PAST, MOST_SAVED, Past, Saved, base64, is_secret};
use net::{Answer, Failure};

/// More of an answer is not shown, only saved.
const MOST_SHOWN: usize = 2 << 20;

fn log(s: &str) {
    rt::log(&format!("apiclient: {s}"));
}

fn size_text(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..0x10_0000 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / (1 << 20) as f64),
    }
}

fn time_text(ms: f64) -> String {
    if ms < 1000.0 { format!("{ms:.0} ms") } else { format!("{:.2} s", ms / 1000.0) }
}

/// An answer that is shown.
struct Shown {
    answer: Answer,
    text: Buffer,
    view: View,
    /// Other than the address that was asked, after redirects.
    from: Option<String>,
    /// It says that it is JSON, and in this line it is not.
    broken: Option<usize>,
    /// It is no text, or only a part of it is shown.
    is_text: bool,
    cut: bool,
}

impl Shown {
    fn new(answer: Answer) -> Self {
        let mut view = View::small();
        view.read_only = true;
        let text = answer.text();
        let (mut formatted, mut broken, mut cut) = (false, None, false);
        let is_text = text.is_some();
        let mut text = text.unwrap_or_default();
        let kind = answer.kind();
        if text.len() <= 4 * MOST_SHOWN && (kind.contains("json") || text.trim_start().starts_with(['{', '['])) {
            match json::pretty(&text) {
                Ok(t) => (text, formatted) = (t, true),
                Err(w) if kind.contains("json") => broken = Some(text.as_bytes()[..w.at.min(text.len())].iter().filter(|b| **b == b'\n').count() + 1),
                Err(_) => {}
            }
        }
        if formatted || kind.contains("json") {
            view.set_language(Language::Json);
        } else if kind.contains("javascript") {
            view.set_language(Language::JavaScript);
        }
        if text.len() > MOST_SHOWN {
            let mut end = MOST_SHOWN;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            cut = true;
        }
        Self { answer, text: Buffer::new(&text), view, from: None, broken, is_text, cut }
    }
}

/// A request that is on its way.
struct Sending {
    answer: Receiver<Result<Answer, Failure>>,
    /// To be written into the history.
    past: Past,
}

#[derive(Default)]
struct Keeping {
    open: bool,
    name: String,
    collection: String,
    secrets: bool,
}

#[derive(Default)]
struct Signing {
    open: bool,
    kind: usize,
    user: String,
    secret: String,
}

struct Api {
    client: Arc<Client>,
    kept: keep::Kept<Kept>,
    call: Call,
    body: Buffer,
    body_view: View,
    /// The one that is shown came from here.
    from: Option<(String, String)>,
    side: usize,
    part: usize,
    answer_part: usize,
    height: f32,
    follow: bool,
    sending: Option<Sending>,
    asked: Option<String>,
    shown: Option<Result<Shown, Failure>>,
    keeping: Keeping,
    signing: Signing,
    header: Option<GridCell>,
    error: Option<String>,
}

fn method_ink(ui: &Ui, method: usize) -> Color {
    let t = &ui.ctx.theme;
    match METHODS[method].as_str() {
        "GET" | "HEAD" | "OPTIONS" => t.success,
        "DELETE" => t.danger,
        _ => t.warning,
    }
}

/// The part of an address that tells requests apart.
fn short(url: &str) -> &str {
    let t = url.split_once("://").map_or(url, |(_, r)| r);
    t.trim_end_matches('/')
}

impl Api {
    fn new() -> Self {
        let mut body_view = View::small();
        body_view.set_language(Language::Json);
        Self {
            client: Arc::new(net::client()),
            kept: keep::Kept::new("apiclient", call::FILE, call::read, call::write),
            call: Call { headers: vec![Header { on: true, ..Header::default() }], ..Call::default() },
            body: Buffer::new(""),
            body_view,
            from: None,
            side: 0,
            part: 0,
            answer_part: 0,
            height: 190.0,
            follow: true,
            sending: None,
            asked: None,
            shown: None,
            keeping: Keeping::default(),
            signing: Signing::default(),
            header: None,
            error: None,
        }
    }

    /// The request as it is written now.
    fn now(&self) -> Call {
        let headers = self.call.headers.iter().filter(|h| !h.name.trim().is_empty() || !h.value.is_empty()).cloned().collect();
        Call { headers, body: self.body.text("\n"), ..self.call.clone() }
    }

    fn show(&mut self, call: Call, from: Option<(String, String)>) {
        self.body = Buffer::new(&call.body);
        self.part = usize::from(!call.body.is_empty());
        self.call = Call { body: String::new(), ..call };
        self.call.headers.push(Header { on: true, ..Header::default() });
        self.from = from;
        (self.shown, self.sending) = (None, None);
    }

    fn send(&mut self) {
        let call = self.now();
        if call.url.trim().is_empty() || self.sending.is_some() {
            return;
        }
        let request = net::request(&call, self.follow);
        let past = Past { at: rt::time::local_secs(), method: call.method, url: call::clean_url(&request.url), status: 0 };
        self.asked = Some(request.url.clone());
        let (send, answer) = channel();
        let client = self.client.clone();
        // The kernel tells a program nothing about a connection that it does not read, so a
        // request that is cancelled ends by itself, and nobody hears its answer.
        let work = move || {
            _ = send.send(net::send(&client, &request));
            waker().wake();
        };
        match std::thread::Builder::new().name("request".into()).stack_size(1 << 20).spawn(work) {
            Ok(_) => (self.sending, self.shown) = (Some(Sending { answer, past }), None),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn hear(&mut self) {
        let Some(done) = self.sending.as_ref().and_then(|s| s.answer.try_recv().ok()) else { return };
        let Some(Sending { mut past, .. }) = self.sending.take() else { return };
        match &done {
            Ok(a) => {
                log(&format!("{} {} answered {} in {}", METHODS[past.method].as_str(), past.url, a.status, time_text(a.ms)));
                past.status = a.status;
            }
            Err(f) => log(&format!("{} {}: {}", METHODS[past.method].as_str(), past.url, f.detail)),
        }
        let asked = self.asked.take();
        self.shown = Some(done.map(|a| {
            let from = asked.filter(|u| u.trim_end_matches('/') != a.url.trim_end_matches('/')).map(|_| a.url.clone());
            Shown { from, ..Shown::new(a) }
        }));
        let mut new = self.kept.now.clone();
        new.past.retain(|p| (p.method, &p.url) != (past.method, &past.url));
        new.past.insert(0, past);
        new.past.truncate(MOST_PAST);
        self.kept.change(new);
    }

    fn keep(&mut self) {
        let call = self.now();
        let name = self.keeping.name.trim().to_owned();
        let collection = self.keeping.collection.trim().to_owned();
        if call.body.len() > MOST_BODY {
            self.error = Some(tr("The body is too long to be kept. Up to 256 KB are.").into());
            return;
        }
        let mut new = self.kept.now.clone();
        new.saved.retain(|s| (&s.collection, &s.name) != (&collection, &name));
        if new.saved.len() >= MOST_SAVED {
            self.error = Some(tr("There are too many requests. Delete one first.").into());
            return;
        }
        new.saved.push(Saved { collection: collection.clone(), name: name.clone(), call, secrets: self.keeping.secrets });
        new.saved.sort_by(|a, b| (&a.collection, &a.name).cmp(&(&b.collection, &b.name)));
        self.kept.change(new);
        self.from = Some((collection, name));
        self.side = 0;
    }

    fn list(&mut self, ui: &mut Ui) {
        ui.spacing = 2.0;
        ui.add(Segmented::new(&mut self.side, &[tr("Saved"), tr("History")]).width(ui.available_width()));
        ui.space(6.0);
        let (mut open, mut delete) = (None, None);
        if self.side == 0 {
            let mut before = None;
            for (i, s) in self.kept.now.saved.iter().enumerate() {
                if before != Some(&s.collection) && !s.collection.is_empty() {
                    ui.padded(6.0, |ui| ui.caption(s.collection.as_str()));
                }
                before = Some(&s.collection);
                let selected = self.from.as_ref().is_some_and(|f| (&f.0, &f.1) == (&s.collection, &s.name));
                let r = Row { tint: Some(method_ink(ui, s.call.method)), title: &s.name, detail: short(&s.call.url), selected, ..Row::default() }
                    .show(ui, ("saved", i));
                if r.clicked {
                    open = Some((s.call.clone(), Some((s.collection.clone(), s.name.clone()))));
                }
                r.context_menu(ui, |ui| {
                    if ui.add(MenuItem::new(tr("Delete")).icon(icons::TRASH).destructive()).clicked {
                        delete = Some(i);
                    }
                });
            }
            if self.kept.now.saved.is_empty() {
                ui.padded(6.0, |ui| ui.caption(tr("Requests that you keep are here.")));
            }
        } else {
            for (i, p) in self.kept.now.past.iter().enumerate() {
                let end = if p.status == 0 { "–".to_owned() } else { p.status.to_string() };
                let (host, path) = short(&p.url).split_once('/').unwrap_or((short(&p.url), ""));
                let title = format!("/{path}");
                if (Row { tint: Some(method_ink(ui, p.method)), title: &title, detail: host, end: &end, ..Row::default() }).show(ui, ("past", i)).clicked {
                    let call = Call { method: p.method, url: p.url.clone(), ..Call::default() };
                    open = Some((call, None));
                }
            }
            if self.kept.now.past.is_empty() {
                ui.padded(6.0, |ui| ui.caption(tr("Requests that you sent are here, without headers and bodies.")));
            }
        }
        if let Some((call, from)) = open {
            self.show(call, from);
        }
        if let Some(i) = delete {
            let mut new = self.kept.now.clone();
            new.saved.remove(i);
            self.kept.change(new);
            ui.toast(tr("Deleted. Ctrl+Z brings it back."));
        }
    }

    fn address(&mut self, ui: &mut Ui) {
        let mut go = false;
        ui.padded(Insets { left: 16.0, top: 10.0, right: 16.0, bottom: 8.0 }, |ui| {
            ui.row(|ui| {
                ui.spacing = 8.0;
                let names = METHODS.map(|m| m.as_str());
                ComboBox::new("method", &mut self.call.method, &names).width(112.0).show(ui);
                let busy = self.sending.is_some();
                let width = ui.available_width() - 104.0;
                go = ui.add(TextField::new("https://", &mut self.call.url).width(width).max_length(8000).name(tr("Address"))).submitted(ui);
                if busy {
                    if ui.add(Button::new(tr("Cancel")).width(96.0).id("send")).clicked {
                        self.sending = None;
                        log("cancelled");
                    }
                } else {
                    let on = !self.call.url.trim().is_empty();
                    go |= ui.enabled(on, |ui| ui.add(Button::new(tr("Send")).prominent().width(96.0).id("send")).tooltip(ui, "Ctrl+Enter").clicked);
                }
            });
        });
        let free = !self.keeping.open && !self.signing.open;
        if free && ui.ctx.input.modifiers.command && ui.ctx.input.take_key(alovira::Key::Enter) || go {
            self.send();
        }
    }

    fn request(&mut self, ui: &mut Ui) {
        ui.padded(Insets { left: 16.0, top: 2.0, right: 16.0, bottom: 6.0 }, |ui| {
            ui.row(|ui| {
                let count = self.call.headers.iter().filter(|h| h.on && !h.name.trim().is_empty()).count();
                let title = if count == 0 { tr("Headers").to_owned() } else { format!("{} ({count})", tr("Headers")) };
                ui.add(Segmented::new(&mut self.part, &[title.as_str(), tr("Body")]).width(230.0));
                ui.row_right(|ui| {
                    if self.part == 0 {
                        if ui.add(Button::new(tr("Sign in…")).icon(icons::KEY).plain().small()).clicked {
                            self.signing.open = true;
                        }
                    } else {
                        let text = self.body.text("\n");
                        if !text.is_empty() {
                            let call = Call { body: text.clone(), ..self.call.clone() };
                            if !call.has_header("content-type") {
                                ui.caption(call.body_kind());
                            }
                            if ui.add(Button::new(tr("Format")).plain().small()).tooltip(ui, tr("Put JSON into lines")).clicked {
                                self.format(ui, &text);
                            }
                        }
                    }
                });
            });
        });
        if self.part == 0 { self.headers(ui) } else { self.body(ui) }
    }

    fn format(&mut self, ui: &mut Ui, text: &str) {
        self.body_view.marked.clear();
        match json::pretty(text) {
            Ok(t) => {
                self.body.select_all();
                self.body.insert(&t);
            }
            Err(w) => {
                let line = text.as_bytes()[..w.at.min(text.len())].iter().filter(|b| **b == b'\n').count();
                self.body_view.marked = vec![line];
                ui.toast(format!("{} {}", tr("This is no JSON, from line"), line + 1));
            }
        }
    }

    fn headers(&mut self, ui: &mut Ui) {
        let mut remove = None;
        Scroll::vertical().id("headers").show(ui, |ui| {
            ui.padded(Insets { left: 16.0, top: 2.0, right: 16.0, bottom: 8.0 }, |ui| {
                ui.spacing = 6.0;
                let count = self.call.headers.len();
                for (i, h) in self.call.headers.iter_mut().enumerate() {
                    ui.keyed(("header", i), |ui| {
                        ui.row(|ui| {
                            ui.spacing = 8.0;
                            ui.add(Toggle::new("", &mut h.on)).tooltip(ui, tr("Is sent"));
                            let room = ui.available_width() - 44.0;
                            ui.add(TextField::new(tr("Name"), &mut h.name).width(room * 0.38).max_length(200));
                            let secret = is_secret(&h.name);
                            let mut f = TextField::new(tr("Value"), &mut h.value).width(room * 0.62 - 8.0).max_length(16_000);
                            if secret {
                                f = f.password();
                            }
                            ui.add(f);
                            if i + 1 < count && ui.add(Button::icon_only(icons::CLOSE).plain().small()).tooltip(ui, tr("Remove")).clicked {
                                remove = Some(i);
                            }
                        })
                    });
                }
            });
        });
        if let Some(i) = remove {
            self.call.headers.remove(i);
        }
        // There is always an empty line for the next one.
        if self.call.headers.last().is_none_or(|h| !h.name.is_empty() || !h.value.is_empty()) {
            self.call.headers.push(Header { on: true, ..Header::default() });
            ui.ctx.request_repaint();
        }
    }

    fn body(&mut self, ui: &mut Ui) {
        let r = ui.available();
        let place = r.inset(Insets { left: 16.0, top: 2.0, right: 16.0, bottom: 10.0 });
        field_ground(ui, place);
        ui.at(ui.id().with("body"), place, |ui| {
            ui.clipped(place, |ui| {
                if self.body_view.show(ui, tr("Body"), &mut self.body, &[]).changed {
                    self.body_view.marked.clear();
                }
            });
        });
    }

    fn answer(&mut self, ui: &mut Ui) {
        if self.sending.is_some() {
            let all = ui.available();
            ui.at(ui.id().with("wait"), Rect::from_center_size(all.center(), vec2(260.0, 70.0)), |ui| {
                ui.row_centered(|ui| ui.add(Spinner::default().diameter(26.0)));
                ui.row_centered(|ui| ui.secondary(tr("Waiting for the server")));
            });
            return;
        }
        let shown = match &mut self.shown {
            None => {
                kit::empty(ui, icons::GLOBE, tr("No answer yet"), tr("Fill in the address and send the request with Ctrl+Enter."), None);
                return;
            }
            Some(Err(f)) => {
                ui.padded(16.0, |ui| {
                    ui.spacing = 8.0;
                    Banner::error(tr(f.title)).text(tr(f.help)).show(ui);
                    ui.caption(f.detail.as_str());
                });
                return;
            }
            Some(Ok(s)) => s,
        };
        let mut save = false;
        ui.padded(Insets { left: 16.0, top: 10.0, right: 16.0, bottom: 8.0 }, |ui| {
            ui.row(|ui| {
                ui.spacing = 10.0;
                let a = &shown.answer;
                let tint = match a.status {
                    200..=299 => ui.ctx.theme.success,
                    300..=399 => ui.ctx.theme.warning,
                    _ => ui.ctx.theme.danger,
                };
                ui.add(Badge::new(format!("{} {}", a.status, a.reason)).tint(tint));
                ui.secondary(format!("{}  ·  {}", time_text(a.ms), size_text(a.body.len())));
                if let Some(s) = &a.secure {
                    let (r, ink) = (ui.allocate(vec2(16.0, 16.0)), ui.ctx.theme.success);
                    ui.painter().icon(r.center(), 15.0, icons::LOCK, ink);
                    let id = ui.id().with("secure");
                    ui.interact(id, r, Sense::Hover).tooltip(ui, s);
                }
                ui.row_right(|ui| {
                    ui.spacing = 6.0;
                    let title = format!("{} ({})", tr("Headers"), a.headers.len());
                    ui.add(Segmented::new(&mut self.answer_part, &[tr("Body"), title.as_str()]).width(210.0));
                    if ui.add(Button::icon_only(icons::COPY).plain()).tooltip(ui, tr("Copy")).clicked {
                        let text = if self.answer_part == 1 { a.headers.iter().map(|(k, v)| format!("{k}: {v}\n")).collect() } else { shown.text.text("\n") };
                        ui.ctx.copy_text(text);
                        ui.toast(tr("Copied"));
                    }
                    save = ui.add(Button::icon_only(icons::DOWNLOAD).plain()).tooltip(ui, tr("Save the answer…")).clicked;
                });
            });
        });
        if save {
            let name = format!("answer.{}", shown.answer.ending());
            ui.ctx.choose_files(FileDialog::save("answer").title(tr("Save the answer")).starts_in("/home").file_name(name));
        }
        if self.answer_part == 1 {
            let columns = [Column::new(tr("Name")).width(210.0), Column::new(tr("Value")).fill()];
            let all = &shown.answer.headers;
            DataGrid::new("answer headers", &columns)
                .selected(&mut self.header)
                .row_height(28.0)
                .show(ui, all.len(), |c| (if c.column == 0 { &all[c.row].0 } else { &all[c.row].1 }).as_str().into());
            return;
        }
        ui.padded(Insets { left: 16.0, top: 0.0, right: 16.0, bottom: 0.0 }, |ui| {
            if let Some(url) = &shown.from {
                ui.caption(format!("{} {url}", tr("Answered by")));
                ui.space(8.0);
            }
            if let Some(line) = shown.broken {
                Banner::warning(tr("The server says that this is JSON, but it is not")).text(format!("{} {line}", tr("Wrong from line"))).show(ui);
                ui.space(8.0);
            }
            if shown.cut {
                Banner::info(tr("Only the first 2 MB are shown")).text(tr("Save the answer to have all of it.")).show(ui);
                ui.space(8.0);
            }
        });
        if shown.answer.body.is_empty() {
            kit::empty(ui, icons::DOCUMENT, tr("The answer has no body"), "", None);
        } else if !shown.is_text {
            let text = format!("{}, {}", shown.answer.kind(), size_text(shown.answer.body.len()));
            kit::empty(ui, icons::DOCUMENT, tr("The body is no text"), &text, None);
        } else {
            let r = ui.available();
            let place = r.inset(Insets { left: 16.0, top: 0.0, right: 16.0, bottom: 14.0 });
            field_ground(ui, place);
            ui.at(ui.id().with("answer"), place, |ui| ui.clipped(place, |ui| shown.view.show(ui, tr("Answer"), &mut shown.text, &[])));
        }
    }

    fn files(&mut self, ui: &mut Ui) {
        if let Some(path) = ui.ctx.chosen_files("answer").and_then(|f| f.into_iter().next())
            && let Some(Ok(s)) = &self.shown
        {
            match std::fs::write(path, &s.answer.body) {
                Ok(()) => ui.toast(tr("Saved")),
                Err(e) => self.error = Some(format!("{} {e}", tr("The answer was not saved:"))),
            }
        }
    }

    fn dialogs(&mut self, ui: &mut Ui) {
        if self.keeping.open {
            let has_secrets = self.now().has_secrets();
            let known: Vec<String> = {
                let mut k: Vec<String> = self.kept.now.saved.iter().map(|s| s.collection.clone()).filter(|c| !c.is_empty()).collect();
                k.dedup();
                k
            };
            let (mut go, mut cancel) = (false, false);
            let Keeping { open, name, collection, secrets } = &mut self.keeping;
            ui.modal("keep", open, 420.0, |ui| {
                ui.heading(tr("Keep this request"));
                let width = ui.available_width();
                ui.caption(tr("Name"));
                go = ui.add(TextField::new(tr("What it does"), name).width(width).max_length(100).name(tr("Name"))).submitted(ui);
                ui.caption(tr("Collection"));
                go |= ui.add(TextField::new(tr("None"), collection).width(width).max_length(60).name(tr("Collection"))).submitted(ui);
                if !known.is_empty() {
                    ui.row(|ui| {
                        for k in known.iter().take(3) {
                            if ui.add(Button::new(k.as_str()).small().id(("collection", k))).clicked {
                                *collection = k.clone();
                            }
                        }
                    });
                }
                if has_secrets {
                    ui.checkbox(tr("Also keep passwords, keys and tokens"), secrets);
                    ui.caption(tr(if *secrets {
                        "They are written into a file in your home folder as they are. Programs that may read your files can read them."
                    } else {
                        "Their fields stay, but are empty when you open the request again."
                    }));
                }
                ui.row_right(|ui| {
                    cancel = ui.add(Button::new(tr("Cancel"))).clicked;
                    go |= ui.enabled(!name.trim().is_empty(), |ui| ui.add(Button::new(tr("Keep")).prominent()).clicked);
                });
            });
            let go = go && !self.keeping.name.trim().is_empty();
            if go {
                self.keep();
            }
            self.keeping.open &= !(go || cancel);
        }
        if self.signing.open {
            let (mut go, mut cancel) = (false, false);
            let Signing { open, kind, user, secret } = &mut self.signing;
            ui.modal("sign in", open, 420.0, |ui| {
                ui.heading(tr("Sign in"));
                let width = ui.available_width();
                ui.add(Segmented::new(kind, &[tr("Token"), tr("Name and password")]).width(width));
                if *kind == 1 {
                    ui.caption(tr("Name"));
                    ui.add(TextField::new("", user).width(width).max_length(500).name(tr("Name")));
                }
                let title = tr(if *kind == 1 { "Password" } else { "Token" });
                ui.caption(title);
                go = ui.add(TextField::new("", secret).password().width(width).max_length(15_000).name(title)).submitted(ui);
                ui.caption(tr("It goes into the header Authorization."));
                ui.row_right(|ui| {
                    cancel = ui.add(Button::new(tr("Cancel"))).clicked;
                    go |= ui.enabled(!secret.is_empty(), |ui| ui.add(Button::new(tr("Use")).prominent()).clicked);
                });
            });
            if go && !secret.is_empty() {
                let value = if *kind == 1 { format!("Basic {}", base64(format!("{user}:{secret}").as_bytes())) } else { format!("Bearer {}", secret.trim()) };
                self.call.headers.retain(|h| !h.name.is_empty() || !h.value.is_empty());
                self.call.set_header("Authorization", value);
            }
            if go || cancel || !*open {
                self.signing = Signing { kind: self.signing.kind, ..Signing::default() };
            }
        }
    }
}

fn field_ground(ui: &mut Ui, r: Rect) {
    let (fill, edge) = (ui.surface.fill().fade(0.5), ui.surface.separator());
    ui.painter().fill(r, Corners::Round(9.0), fill);
    ui.painter().stroke(r, Corners::Round(9.0), 1.0, edge);
}

impl Program for Api {
    fn header(&mut self, ui: &mut Ui) {
        if self.kept.is_broken() {
            return;
        }
        if kit::is_narrow(ui) {
            MenuButton::new(tr("Requests")).icon(icons::LIST).chevron().menu_width(280.0).show(ui, |ui| self.list(ui));
        }
        ui.row_right(|ui| {
            if tool(ui, icons::PLUS, tr("New request (Ctrl+N)")) {
                self.show(Call::default(), None);
            }
            if tool(ui, icons::BOOKMARK, tr("Keep this request (Ctrl+S)")) {
                self.begin_keeping();
            }
            more(ui, tr("More"), 240.0, |ui| {
                if ui.add(MenuItem::new(tr("Follow redirects")).checked(self.follow)).clicked {
                    self.follow = !self.follow;
                }
                if ui.enabled(!self.kept.now.past.is_empty(), |ui| ui.add(MenuItem::new(tr("Clear history")).icon(icons::TRASH)).clicked) {
                    let new = Kept { past: Vec::new(), ..self.kept.now.clone() };
                    self.kept.change(new);
                }
            });
        });
    }

    fn ui(&mut self, ui: &mut Ui) {
        self.hear();
        if self.kept.show_broken(ui) {
            return;
        }
        self.files(ui);
        if !self.keeping.open && !self.signing.open {
            if ui.ctx.input.take_shortcut('n') {
                self.show(Call::default(), None);
            }
            if ui.ctx.input.take_shortcut('s') {
                self.begin_keeping();
            }
            if ui.ctx.focus().is_none() && ui.ctx.input.take_shortcut('z') && self.kept.undo() {
                ui.toast(tr("Taken back"));
            }
        }
        if self.sending.is_some() {
            ui.ctx.request_repaint_after(Duration::from_millis(100));
        }
        let this = std::cell::RefCell::new(self);
        kit::beside(
            ui,
            |ui| this.borrow_mut().list(ui),
            0.0,
            |_| {},
            |ui| {
                let this = &mut **this.borrow_mut();
                ui.spacing = 0.0;
                this.kept.show_trouble(ui);
                let mut shown = true;
                if let Some(e) = &this.error {
                    ui.padded(10.0, |ui| Banner::error(e.as_str()).dismissible(&mut shown).show(ui));
                }
                if !shown {
                    this.error = None;
                }
                this.address(ui);
                let mut height = this.height;
                Split::new("answer", &mut height).stacked().range(110.0..=600.0).show(ui, |ui, pane| match pane {
                    Pane::First => this.request(ui),
                    Pane::Second => this.answer(ui),
                });
                this.height = height;
            },
        );
        this.into_inner().dialogs(ui);
    }

    fn system_event(&mut self, ctx: &mut Context, e: &abi::Event) -> bool {
        if e.kind == abi::ev::FOCUS && self.kept.look_again() {
            ctx.request_repaint();
        }
        false
    }

    fn close_requested(&mut self, _: &mut Context) -> bool {
        self.kept.may_close()
    }
}

impl Api {
    fn begin_keeping(&mut self) {
        if self.call.url.trim().is_empty() {
            self.error = Some(tr("Fill in the address first").into());
            return;
        }
        let (collection, name) = self.from.clone().unwrap_or_else(|| (String::new(), short(self.call.url.trim()).chars().take(60).collect()));
        let secrets = self.from.as_ref().is_some_and(|f| self.kept.now.saved.iter().any(|s| (&s.collection, &s.name) == (&f.0, &f.1) && s.secrets));
        self.keeping = Keeping { open: true, name, collection, secrets };
    }
}

/// The request of a command line.
fn wanted(args: &[String]) -> Option<Call> {
    let [send, method, url, rest @ ..] = args else { return None };
    if send != "--send" {
        return None;
    }
    let method = METHODS.iter().position(|m| m.as_str().eq_ignore_ascii_case(method))?;
    let mut call = Call { method, url: url.clone(), ..Call::default() };
    for pair in rest.chunks(2) {
        match pair {
            [h, v] if h == "-H" => {
                let (name, value) = v.split_once(':')?;
                call.headers.push(Header { on: true, name: name.trim().into(), value: value.trim().into() });
            }
            [d, v] if d == "-d" => call.body = v.clone(),
            _ => return None,
        }
    }
    Some(call)
}

/// Answers a command in the terminal, and writes the same to the log.
fn command(args: &[String]) -> i32 {
    let Some(call) = wanted(args) else {
        println!("usage: apiclient [--send METHOD ADDRESS [-H 'Name: value']... [-d BODY]]");
        return 2;
    };
    match net::send(&net::client(), &net::request(&call, true)) {
        Ok(a) => {
            match a.text() {
                Some(t) => println!("{}", json::pretty(&t).unwrap_or(t)),
                None => println!("({} of {})", size_text(a.body.len()), a.kind()),
            }
            let said = format!("answered {} {}, {}", a.status, a.reason, size_text(a.body.len()));
            println!("apiclient: {said}, {}", time_text(a.ms));
            log(&said);
            i32::from(a.status >= 400)
        }
        Err(f) => {
            println!("apiclient: refused: {} ({})", f.title, f.detail);
            log(&format!("refused: {} ({})", f.title, f.detail));
            1
        }
    }
}

pub fn main() {
    alovira::add_words(include_str!("th.txt"));
    let args = rt::args();
    if !args.is_empty() {
        std::process::exit(command(&args));
    }
    log("ready");
    App::new(tr("API Client")).size(940.0, 680.0).run_program(Api::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(s: &[&str]) -> Option<Call> {
        wanted(&s.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn a_command_becomes_a_request() {
        let c = line(&["--send", "post", "a.org", "-H", "X: a:b", "-d", "{}"]).unwrap();
        assert_eq!((c.method, c.url.as_str(), c.body.as_str()), (1, "a.org", "{}"));
        assert_eq!((c.headers[0].name.as_str(), c.headers[0].value.as_str()), ("X", "a:b"));
        for bad in [
            &["--send"][..],
            &["--send", "GET"],
            &["--send", "FLY", "a"],
            &["--send", "GET", "a", "-H"],
            &["--send", "GET", "a", "-H", "x"],
            &["--what", "GET", "a"],
        ] {
            assert_eq!(line(bad), None);
        }
    }

    fn answer(kind: &str, body: Vec<u8>) -> Shown {
        Shown::new(Answer {
            url: String::new(),
            status: 200,
            reason: String::new(),
            headers: vec![("Content-Type".into(), kind.into())],
            body,
            secure: None,
            ms: 1.0,
        })
    }

    #[test]
    fn json_is_put_into_lines_and_broken_json_stays() {
        let s = answer("application/json", b"{\"a\":[1]}".to_vec());
        assert_eq!((s.text.lines().len(), s.broken), (5, None));
        let s = answer("application/json", b"{\n\"a\":[1}".to_vec());
        assert_eq!((s.broken, s.text.text("\n").as_str()), (Some(2), "{\n\"a\":[1}"));
        assert!(answer("text/html", b"<p>".to_vec()).broken.is_none());
        assert!(!answer("image/png", vec![0; 10]).is_text);
    }

    #[test]
    fn a_very_long_text_is_cut_between_signs() {
        let s = answer("text/plain", "ก".repeat(MOST_SHOWN / 2).into_bytes());
        assert!(s.cut && s.text.text("").len() <= MOST_SHOWN);
    }
}
