//! Flashcards: decks of cards that come back when it is time, kept in `/home/.flashcards`.
//!
//! `flashcards FILE.csv` brings a deck in. From a terminal: `flashcards --decks`,
//! `flashcards --import FILE`, `flashcards --export NUMBER FILE`, and
//! `flashcards --study NUMBER GRADES` with the grades 1 to 4.

mod csv;
mod deck;
mod study;

use abi::ev;
use alovira::prelude::*;
use alovira::{FileDialog, Key, icons, kit};
use notepad::parts::{Row, more, tool};
use notes::keep::{Kept, day_text, today};

use deck::{Card, Deck, FILE, GRADES, MAX_CARDS, MAX_TEXT};
use study::{Said, Study};

/// Width of the list of decks.
const LIST: f32 = 240.0;
const ROW: f32 = 40.0;
/// Files to import are at most this large.
const LARGEST: u64 = 8 << 20;

fn log(s: &str) {
    rt::log(&format!("flashcards: {s}"));
}

fn keep() -> Kept<Vec<Deck>> {
    let first = !std::path::Path::new(FILE).exists();
    let mut k = Kept::new("flashcards", FILE, deck::read, |all| deck::write(all));
    if first && !k.is_broken() {
        // Not a change that can be undone.
        k.now = vec![deck::first()];
    }
    k
}

fn count(all: &[Deck]) -> usize {
    all.iter().map(|d| d.cards.len()).sum()
}

/// Reads a file into a deck with its name, with as many cards as there is room for.
fn load(path: &str, room: usize) -> Result<Deck, String> {
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > LARGEST {
        return Err(tr("The file is too large.").into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let cards: Vec<Card> = csv::cards(&String::from_utf8_lossy(&bytes)).iter().take(room).map(|(a, b)| Card::new(a, b)).collect();
    if cards.is_empty() {
        return Err(tr("There are no cards in this file. Each line needs a front and a back.").into());
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    Ok(Deck { name: name.rsplit_once('.').map_or(name, |n| n.0).chars().take(60).collect(), cards })
}

/// A window for the two sides of a card, or for the name of a deck.
#[derive(Default)]
struct Form {
    /// The card that is changed, if it is not a new one.
    card: Option<usize>,
    front: String,
    back: String,
    /// The field that gets the keyboard next.
    focus: Option<usize>,
}

struct Naming {
    /// The deck to rename, if it is not a new one.
    deck: Option<usize>,
    name: String,
    fresh: bool,
}

struct Flashcards {
    kept: Kept<Vec<Deck>>,
    picked: Option<usize>,
    study: Option<Study>,
    form: Option<Form>,
    naming: Option<Naming>,
    search: String,
    searching: bool,
    removing: bool,
    error: Option<(String, String)>,
}

impl Flashcards {
    fn new(file: Option<&String>) -> Self {
        let kept = keep();
        log(&format!("ready with {} decks and {} cards", kept.now.len(), count(&kept.now)));
        let picked = (!kept.now.is_empty()).then_some(0);
        let mut f = Self { kept, picked, study: None, form: None, naming: None, search: String::new(), searching: false, removing: false, error: None };
        if let Some(path) = file {
            f.import(path);
        }
        f
    }

    fn deck(&self) -> Option<&Deck> {
        self.kept.now.get(self.picked?)
    }

    fn pick(&mut self, i: Option<usize>) {
        (self.picked, self.search, self.searching) = (i, String::new(), false);
    }

    /// Changes the chosen deck and writes it.
    fn change(&mut self, how: impl FnOnce(&mut Deck)) {
        let mut all = self.kept.now.clone();
        if let Some(d) = self.picked.and_then(|i| all.get_mut(i)) {
            how(d);
            self.kept.change(all);
        }
    }

    fn after(&mut self) {
        self.picked = self.picked.filter(|i| *i < self.kept.now.len()).or((!self.kept.now.is_empty()).then_some(0));
        (self.study, self.form) = (None, None);
    }

    fn import(&mut self, path: &str) {
        match load(path, MAX_CARDS.saturating_sub(count(&self.kept.now))) {
            Ok(d) => {
                log(&format!("imported {} cards", d.cards.len()));
                let mut all = self.kept.now.clone();
                all.push(d);
                self.pick(Some(all.len() - 1));
                self.kept.change(all);
            }
            Err(e) => self.error = Some((tr("Cannot import").into(), format!("{path}\n{e}"))),
        }
    }

    fn export(&mut self, ui: &mut Ui, path: &str) {
        let Some(d) = self.deck() else { return };
        match std::fs::write(path, csv::write(d.cards.iter().map(|c| (&*c.front, &*c.back)))) {
            Ok(()) => {
                log(&format!("exported {} cards", d.cards.len()));
                ui.toast(format!("{} {path}", tr("Saved as")));
            }
            Err(e) => self.error = Some((tr("Cannot save").into(), format!("{path}\n{e}"))),
        }
    }

    fn files(&mut self, ui: &mut Ui) {
        let dropped = ui.ctx.input.files.first().cloned();
        if let Some(p) = ui.ctx.chosen_files("import").and_then(|f| f.into_iter().next()).or(dropped) {
            self.import(&p.to_string_lossy());
        }
        if let Some(p) = ui.ctx.chosen_files("export").and_then(|f| f.into_iter().next()) {
            self.export(ui, &p.to_string_lossy());
        }
    }

    fn begin(&mut self, all: bool) {
        let Some(d) = self.deck() else { return };
        let day = today().days();
        let cards = if all { (0..d.cards.len()).collect() } else { d.today(day) };
        if !cards.is_empty() {
            log(&format!("study {} cards", cards.len()));
            self.study = Some(Study::new(cards, all));
        }
    }

    fn add(&mut self) {
        if count(&self.kept.now) < MAX_CARDS && self.deck().is_some() {
            self.form = Some(Form { focus: Some(0), ..Form::default() });
        }
    }

    fn edit(&mut self, i: usize) {
        if let Some(c) = self.deck().and_then(|d| d.cards.get(i)) {
            self.form = Some(Form { card: Some(i), front: c.front.clone(), back: c.back.clone(), focus: Some(0) });
        }
    }

    fn remove(&mut self, ui: &mut Ui, i: usize) {
        self.change(|d| _ = d.cards.remove(i));
        ui.toast(tr("Removed. Ctrl+Z brings it back."));
    }

    fn keys(&mut self, ui: &mut Ui) {
        if !ui.ctx.has_keyboard() || self.form.is_some() || self.naming.is_some() || self.study.is_some() {
            return;
        }
        if ui.ctx.input.take_shortcut('n') {
            self.add();
        }
        let typing = ui.ctx.focus().is_some();
        if ui.ctx.input.take_shortcut('z') && self.kept.undo() {
            self.after();
        }
        if ui.ctx.input.take_shortcut('f') && self.deck().is_some() {
            self.searching = true;
        }
        if !typing && ui.ctx.input.take_key(Key::Enter) {
            self.begin(false);
        }
        if !self.search.is_empty() && ui.ctx.take_escape() {
            self.search.clear();
        } else if kit::is_narrow(ui) && self.picked.is_some() && ui.ctx.take_escape() {
            self.pick(None);
        }
    }

    fn list(&mut self, ui: &mut Ui) {
        let day = today().days();
        let mut to = None;
        Scroll::vertical().id("decks").show(ui, |ui| {
            ui.spacing = 2.0;
            for (i, d) in self.kept.now.iter().enumerate() {
                let due = d.today(day).len();
                let end = if due > 0 { due.to_string() } else { String::new() };
                let detail = format!("{} {}", d.cards.len(), tr("cards"));
                let row = Row { icon: Some(icons::LAYERS), title: &d.name, detail: &detail, end: &end, selected: self.picked == Some(i), ..Row::default() };
                if row.show(ui, i).clicked {
                    to = Some(i);
                }
            }
            ui.space(6.0);
            if ui.add(Button::new(tr("New deck")).icon(icons::PLUS).plain()).clicked {
                self.naming = Some(Naming { deck: None, name: String::new(), fresh: true });
            }
        });
        if to.is_some() {
            self.pick(to);
            ui.ctx.request_repaint();
        }
    }

    fn page(&mut self, ui: &mut Ui, narrow: bool) {
        let Some(d) = self.deck() else { return };
        let day = today().days();
        let due = d.today(day);
        let new = due.iter().filter(|&&i| d.cards[i].is_new()).count();
        let known = d.cards.iter().filter(|c| c.is_known()).count();
        let (name, total) = (d.name.clone(), d.cards.len());
        let mut act = None;
        ui.padded(if narrow { 12.0 } else { 18.0 }, |ui| {
            ui.row(|ui| {
                if narrow && tool(ui, icons::CHEVRON_LEFT, tr("Back")) {
                    act = Some(Act::Back);
                }
                let style = ui.ctx.theme.title().max_lines(1);
                let l = ui.layout_text(&name, &style, Some((ui.available_width() - 48.0).max(60.0)));
                let r = ui.allocate(l.size);
                let ink = ui.surface.text();
                ui.painter().text(r.min, &l, ink);
                ui.row_right(|ui| {
                    more(ui, tr("More"), 210.0, |ui| {
                        let items = [
                            (icons::PENCIL, "Rename…", Act::Rename, true),
                            (icons::REFRESH, "Practise all cards", Act::All, total > 0),
                            (icons::UPLOAD, "Export as CSV…", Act::Export, total > 0),
                        ];
                        for (icon, name, what, on) in items {
                            if ui.enabled(on, |ui| ui.add(MenuItem::new(tr(name)).icon(icon)).clicked) {
                                act = Some(what);
                            }
                        }
                        if ui.add(MenuItem::new(tr("Remove deck")).icon(icons::TRASH).destructive()).clicked {
                            act = Some(Act::RemoveDeck);
                        }
                    });
                });
            });
            if total == 0 {
                if kit::empty(
                    ui,
                    icons::LAYERS,
                    tr("No cards yet"),
                    tr("Add the first card, or import a CSV file with a front and a back in each line."),
                    Some(tr("New card")),
                ) {
                    act = Some(Act::Add);
                }
                return;
            }
            ui.space(2.0);
            let names = [(tr("For today"), due.len()), (tr("New ones"), new), (tr("Cards"), total), (tr("Well known"), known)];
            figures(ui, &names);
            ui.space(6.0);
            ui.row(|ui| {
                if due.is_empty() {
                    let next = self.deck().and_then(|d| d.next_day(day)).map(|n| day_text(&ui.ctx.theme.words.calendar, Date::from_days(n)));
                    ui.secondary(format!("{} {}", tr("Done for today. The next cards come on"), next.unwrap_or_default()));
                } else if ui.add(Button::new(tr("Study")).icon(Icon::Play).prominent()).tooltip(ui, "Enter").clicked {
                    act = Some(Act::Study);
                }
                ui.row_right(|ui| {
                    if ui.add(Button::new(tr("New card")).icon(icons::PLUS)).tooltip(ui, "Ctrl+N").clicked {
                        act = Some(Act::Add);
                    }
                });
            });
            ui.space(4.0);
            let width = ui.available_width();
            let r = ui.add(TextField::new(tr("Search cards"), &mut self.search).search().width(width).max_length(100));
            if std::mem::take(&mut self.searching) {
                ui.ctx.set_focus(Some(r.id));
            }
            if let Some(a) = self.cards(ui) {
                act = Some(a);
            }
        });
        if let Some(a) = act {
            self.act(ui, a);
        }
    }

    fn cards(&self, ui: &mut Ui) -> Option<Act> {
        let d = self.deck()?;
        let find = self.search.trim().to_lowercase();
        let shown: Vec<usize> =
            (0..d.cards.len()).filter(|&i| find.is_empty() || [&d.cards[i].front, &d.cards[i].back].iter().any(|t| t.to_lowercase().contains(&find))).collect();
        if shown.is_empty() {
            kit::empty(ui, icons::SEARCH, tr("Nothing found."), "", None);
            return None;
        }
        let mut act = None;
        ui.spacing = 0.0;
        Scroll::vertical().id(("cards", self.picked)).insets(0.0, 12.0).show_rows(ui, ROW, shown.len(), |ui, rows| {
            for i in rows.map(|k| shown[k]) {
                let c = &d.cards[i];
                let r = ui.allocate_response(ui.id().with(("card", i)), vec2(ui.available_width(), ROW), Sense::Press);
                ui.focusable(&r);
                let s = ui.surface;
                if r.hovered || ui.ctx.shows_focus(r.id) {
                    ui.painter().fill(r.rect, Corners::Round(8.0), s.fill());
                }
                let (body, half) = (ui.ctx.theme.body().max_lines(1), 0.5 * r.rect.width());
                let flat = |t: &str| t.replace('\n', " ");
                for (x, wide, text, ink) in [(8.0, half - 16.0, flat(&c.front), s.text()), (half + 8.0, half - 48.0, flat(&c.back), s.secondary())] {
                    let l = ui.layout_text(&text, &body, Some(wide.max(20.0)));
                    ui.painter().text(vec2(r.rect.min.x + x, r.rect.center().y - 0.5 * l.size.y), &l, ink);
                }
                // How well it is known, as a small pie.
                let c = vec2(r.rect.max.x - 18.0, r.rect.center().y);
                let accent = ui.ctx.theme.accent;
                let part = if d.cards[i].is_new() { 0.0 } else { (0.2 + 0.8 * (d.cards[i].wait as f32 / 21.0).min(1.0)).min(1.0) };
                ui.painter().arc(c, 6.0, 3.0, 0.0, std::f32::consts::TAU, [s.fill(); 2]);
                if part > 0.0 {
                    ui.painter().arc(c, 6.0, 3.0, 0.0, std::f32::consts::TAU * part, [accent; 2]);
                }
                ui.describe(|| alovira::access::AccessNode::new(r.id, alovira::access::Role::ListItem, r.rect, flat(&d.cards[i].front)));
                if r.clicked {
                    act = Some(Act::Edit(i));
                }
                r.context_menu(ui, |ui| {
                    if ui.add(MenuItem::new(tr("Edit…")).icon(icons::PENCIL)).clicked {
                        act = Some(Act::Edit(i));
                    }
                    if ui.add(MenuItem::new(tr("Remove")).icon(icons::TRASH).destructive()).clicked {
                        act = Some(Act::Remove(i));
                    }
                });
            }
        });
        act
    }

    fn act(&mut self, ui: &mut Ui, a: Act) {
        match a {
            Act::Back => self.pick(None),
            Act::Study => self.begin(false),
            Act::All => self.begin(true),
            Act::Add => self.add(),
            Act::Edit(i) => self.edit(i),
            Act::Remove(i) => self.remove(ui, i),
            Act::Rename => {
                let name = self.deck().map_or(String::new(), |d| d.name.clone());
                self.naming = Some(Naming { deck: self.picked, name, fresh: true });
            }
            Act::Export => {
                let name: String = self.deck().map_or("", |d| &d.name).chars().map(|c| if "/\\:*?\"<>|".contains(c) { '-' } else { c }).collect();
                let ask = FileDialog::save("export").title(tr("Export as CSV…")).kind("CSV", &["csv"]);
                ui.ctx.choose_files(ask.starts_in("/home/Documents").file_name(format!("{name}.csv")));
            }
            Act::RemoveDeck => self.removing = true,
        }
        ui.ctx.request_repaint();
    }

    fn windows(&mut self, ui: &mut Ui) {
        self.card_form(ui);
        self.deck_name(ui);
        let name = self.deck().map_or(String::new(), |d| d.name.clone());
        let title = tr("Remove this deck with all of its cards?");
        if ui.alert(&mut self.removing, title, &name, &[tr("Cancel"), tr("Remove")]) == Some(1) {
            let mut all = self.kept.now.clone();
            if let Some(i) = self.picked.filter(|i| *i < all.len()) {
                all.remove(i);
                self.kept.change(all);
                self.pick(None);
                if !kit::is_narrow(ui) {
                    self.after();
                }
                ui.toast(tr("Removed. Ctrl+Z brings it back."));
            }
        }
        if let Some((title, text)) = &self.error {
            let mut open = true;
            if ui.alert(&mut open, title, text, &[tr("OK")]).is_some() || !open {
                self.error = None;
            }
        }
    }

    fn card_form(&mut self, ui: &mut Ui) {
        let Some(mut form) = self.form.take() else { return };
        let (mut open, mut save) = (true, None);
        ui.modal("card", &mut open, 420.0, |ui| {
            ui.heading(if form.card.is_some() { tr("Card") } else { tr("New card") });
            let width = ui.available_width();
            let focus = form.focus.take();
            for (i, (name, text)) in [(tr("Front"), &mut form.front), (tr("Back"), &mut form.back)].into_iter().enumerate() {
                ui.caption(name);
                let r = ui.add(TextField::new("", text).name(name).width(width).max_length(MAX_TEXT));
                if focus == Some(i) {
                    ui.ctx.set_focus(Some(r.id));
                }
                if r.submitted(ui) {
                    if i == 0 {
                        form.focus = Some(1);
                        ui.ctx.request_repaint();
                    } else {
                        save = Some(form.card.is_none());
                    }
                }
            }
            ui.space(6.0);
            let ready = |f: &Form| !f.front.trim().is_empty() && !f.back.trim().is_empty();
            ui.row_right(|ui| {
                if ui.add(Button::new(tr("Cancel"))).clicked {
                    form.front.clear();
                    save = Some(false);
                }
                ui.enabled(ready(&form), |ui| {
                    if form.card.is_none() && ui.add(Button::new(tr("Save and next"))).tooltip(ui, "Enter").clicked {
                        save = Some(true);
                    }
                    if ui.add(Button::new(tr("Save")).prominent()).clicked {
                        save = Some(false);
                    }
                });
            });
            if save.is_some() && !ready(&form) && !form.front.is_empty() {
                save = None;
            }
        });
        let Some(next) = save else {
            self.form = open.then_some(form);
            return;
        };
        ui.ctx.request_repaint();
        if form.front.trim().is_empty() {
            return;
        }
        let card = Card::new(&form.front, &form.back);
        self.change(|d| match form.card.and_then(|i| d.cards.get_mut(i)) {
            Some(old) => (old.front, old.back) = (card.front, card.back),
            None => d.cards.push(card),
        });
        if next {
            self.add();
        }
    }

    fn deck_name(&mut self, ui: &mut Ui) {
        let Some(mut n) = self.naming.take() else { return };
        let (mut open, mut done, mut cancel) = (true, false, false);
        ui.modal("deck", &mut open, 360.0, |ui| {
            ui.heading(if n.deck.is_some() { tr("Rename deck") } else { tr("New deck") });
            let width = ui.available_width();
            let r = ui.add(TextField::new(tr("Name"), &mut n.name).width(width).max_length(60));
            if std::mem::take(&mut n.fresh) {
                ui.ctx.set_focus(Some(r.id));
            }
            done = r.submitted(ui);
            ui.space(6.0);
            ui.row_right(|ui| {
                cancel = ui.add(Button::new(tr("Cancel"))).clicked;
                done |= ui.enabled(!n.name.trim().is_empty(), |ui| ui.add(Button::new(tr("OK")).prominent()).clicked);
            });
        });
        if cancel || !open {
            return ui.ctx.request_repaint();
        }
        if !done || n.name.trim().is_empty() {
            self.naming = Some(n);
            return;
        }
        let name = n.name.trim().to_owned();
        let mut all = self.kept.now.clone();
        match n.deck.and_then(|i| all.get_mut(i)) {
            Some(d) => d.name = name,
            None => {
                all.push(Deck { name, cards: Vec::new() });
                self.pick(Some(all.len() - 1));
            }
        }
        self.kept.change(all);
        ui.ctx.request_repaint();
    }

    /// The card that is asked for, over the whole window.
    fn study(&mut self, ui: &mut Ui) {
        let Some(mut s) = self.study.take() else { return };
        let Some(d) = self.deck() else { return };
        match s.show(ui, d) {
            Said::Nothing => self.study = Some(s),
            Said::Grade(i, g) => {
                let day = today().days();
                // Practice does not change when a card comes back.
                if !s.free {
                    self.change(|d| d.cards[i].grade(g, day));
                }
                s.next(g);
                if s.is_over() {
                    log(&format!("studied {} cards", s.seen));
                    alovira::sound::play("done");
                }
                self.study = Some(s);
                ui.ctx.request_repaint();
            }
            Said::Undo => {
                if s.back() && !s.free {
                    self.kept.undo();
                }
                self.study = Some(s);
                ui.ctx.request_repaint();
            }
            Said::Leave => ui.ctx.request_repaint(),
        }
    }
}

#[derive(Clone, Copy)]
enum Act {
    Back,
    Study,
    All,
    Add,
    Edit(usize),
    Remove(usize),
    Rename,
    Export,
    RemoveDeck,
}

/// Numbers with their names, side by side. They share the width.
fn figures(ui: &mut Ui, all: &[(&str, usize)]) {
    let width = ui.available_width();
    let columns = if width < 440.0 { 2 } else { all.len() };
    let (wide, high) = ((width - 8.0 * (columns - 1) as f32) / columns as f32, 58.0);
    let r = ui.allocate(vec2(width, high * all.len().div_ceil(columns) as f32 + 8.0 * (all.len().div_ceil(columns) - 1) as f32));
    let s = ui.surface;
    for (i, (name, n)) in all.iter().enumerate() {
        let at = rect(r.min.x + (wide + 8.0) * (i % columns) as f32, r.min.y + (high + 8.0) * (i / columns) as f32, wide, high);
        ui.painter().fill(at, Corners::Round(12.0), s.fill());
        let big = TextStyle::new(ui.ctx.theme.body_size + 6.0).weight(Weight::Bold);
        let (value, name) = (ui.layout_text(&n.to_string(), &big, None), ui.layout_text(name, &ui.ctx.theme.caption().max_lines(1), Some(wide - 20.0)));
        let top = at.center().y - 0.5 * (value.size.y + name.size.y);
        ui.painter().text(vec2(at.min.x + 12.0, top), &value, s.text());
        ui.painter().text(vec2(at.min.x + 12.0, top + value.size.y), &name, s.secondary());
    }
}

impl Program for Flashcards {
    fn header(&mut self, ui: &mut Ui) {
        if self.kept.is_broken() {
            return;
        }
        if let Some(s) = &self.study {
            return s.header(ui);
        }
        self.keys(ui);
        ui.row_right(|ui| {
            if tool(ui, icons::DOWNLOAD, tr("Import CSV…")) {
                ui.ctx.choose_files(FileDialog::open("import").title(tr("Import CSV…")).kind("CSV", &["csv", "tsv", "txt"]).starts_in("/home"));
            }
        });
    }

    fn ui(&mut self, ui: &mut Ui) {
        if self.kept.show_broken(ui) {
            self.after();
            return;
        }
        self.files(ui);
        if self.study.is_some() {
            return self.study(ui);
        }
        let mut all = ui.available();
        if self.kept.trouble().is_some() {
            let head = ui.at(ui.id().with("trouble"), all.shrink(12.0), |ui| self.kept.show_trouble(ui));
            all.min.y = head.rect.max.y;
            if head.inner {
                self.after();
            }
        }
        let (narrow, id) = (kit::is_narrow(ui), ui.id());
        if self.kept.now.is_empty() {
            if ui
                .at(id.with("none"), all, |ui| {
                    kit::empty(ui, icons::LAYERS, tr("No decks yet"), tr("Make a deck for what you want to learn."), Some(tr("New deck")))
                })
                .inner
            {
                self.naming = Some(Naming { deck: None, name: String::new(), fresh: true });
            }
        } else if narrow && self.picked.is_some() {
            ui.at(id.with("page"), all, |ui| self.page(ui, true));
        } else {
            let width = if narrow { all.width() } else { LIST };
            ui.at(id.with("list"), rect(all.min.x + 8.0, all.min.y + 8.0, width - 16.0, all.height() - 8.0), |ui| self.list(ui));
            if !narrow {
                if self.picked.is_none() {
                    self.pick(Some(0));
                }
                let r = rect(all.min.x + width, all.min.y, all.width() - width, all.height());
                ui.at(id.with("page"), r, |ui| self.page(ui, false));
            }
        }
        self.windows(ui);
    }

    fn system_event(&mut self, _: &mut Context, e: &abi::Event) -> bool {
        if e.kind == ev::FOCUS && self.form.is_none() && self.kept.look_again() {
            self.after();
        }
        false
    }

    fn close_requested(&mut self, _: &mut Context) -> bool {
        self.kept.may_close()
    }
}

/// Answers a command in the terminal, and writes the same to the log.
fn command(args: &[String]) -> i32 {
    match answer(args) {
        Some(Ok(s)) => {
            println!("flashcards: {s}");
            log(&s);
            0
        }
        Some(Err(s)) => {
            println!("flashcards: refused: {s}");
            log(&format!("refused: {s}"));
            1
        }
        None => {
            println!("usage: flashcards [FILE.csv | --decks | --import FILE | --export NUMBER FILE | --study NUMBER GRADES]");
            2
        }
    }
}

fn answer(args: &[String]) -> Option<Result<String, String>> {
    let arg = |i: usize| args.get(i).map(String::as_str);
    let kind = arg(0)?;
    if !["--decks", "--import", "--export", "--study"].contains(&kind)
        || matches!(kind, "--import") && arg(1).is_none()
        || matches!(kind, "--export" | "--study") && arg(2).is_none()
    {
        return None;
    }
    let mut kept = keep();
    if kept.is_broken() {
        return Some(Err(format!("{FILE} is damaged")));
    }
    let day = today().days();
    let number = arg(1).and_then(|s| s.parse::<usize>().ok()).and_then(|n| n.checked_sub(1)).filter(|n| *n < kept.now.len());
    let which = number.ok_or_else(|| format!("there are {} decks", kept.now.len()));
    let save = |mut kept: Kept<Vec<Deck>>, all: Vec<Deck>, said: String| {
        kept.change(all);
        kept.trouble().map_or(Ok(said), |e| Err(e.to_owned()))
    };
    Some(match kind {
        "--decks" => {
            for (i, d) in kept.now.iter().enumerate() {
                println!("{}  {}  {} cards, {} for today", i + 1, d.name, d.cards.len(), d.today(day).len());
            }
            Ok(format!("{} decks with {} cards", kept.now.len(), count(&kept.now)))
        }
        "--import" => load(arg(1)?, MAX_CARDS.saturating_sub(count(&kept.now))).and_then(|d| {
            let said = format!("imported {} cards as deck {}", d.cards.len(), kept.now.len() + 1);
            let all = std::mem::take(&mut kept.now).into_iter().chain([d]).collect();
            save(kept, all, said)
        }),
        "--export" => which.and_then(|n| {
            let d = &kept.now[n];
            std::fs::write(arg(2).unwrap_or_default(), csv::write(d.cards.iter().map(|c| (&*c.front, &*c.back)))).map_err(|e| e.to_string())?;
            Ok(format!("exported {} cards", d.cards.len()))
        }),
        _ => which.and_then(|n| {
            let mut all = kept.now.clone();
            let cards = all[n].today(day);
            for (g, i) in arg(2).unwrap_or_default().chars().zip(cards) {
                let g = g.to_digit(10).and_then(|g| GRADES.get((g as usize).wrapping_sub(1))).ok_or("the grades are 1 to 4")?;
                all[n].cards[i].grade(*g, day);
            }
            let left = all[n].today(day).len();
            save(kept, all, format!("{left} cards are left for today"))
        }),
    })
}

pub fn main() {
    alovira::add_words(include_str!("th.txt"));
    let args = rt::args();
    if args.first().is_some_and(|a| a.starts_with("--")) {
        std::process::exit(command(&args));
    }
    App::new(tr("Flashcards")).size(840.0, 580.0).run_program(Flashcards::new(args.first()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_that_make_no_sense_say_how() {
        for line in ["--import", "--export 1", "--study 1", "--what", ""] {
            let args: Vec<String> = line.split_whitespace().map(String::from).collect();
            assert_eq!(answer(&args), None, "{line}");
        }
    }

    #[test]
    fn a_file_becomes_a_deck_with_its_name() {
        let path = std::env::temp_dir().join(format!("flashcards-test-{}.csv", std::process::id()));
        std::fs::write(&path, "front,back\na,b\nc,d\n").expect("a file");
        let name = path.to_string_lossy().replace('\\', "/");
        let d = load(&name, 100).expect("a deck");
        assert_eq!((d.cards.len(), d.name.starts_with("flashcards-test-"), d.name.ends_with(".csv")), (2, true, false));
        assert_eq!(load(&name, 1).map(|d| d.cards.len()), Ok(1), "no room for more");
        std::fs::write(&path, "nothing").expect("a file");
        assert!(load(&name, 100).is_err());
        std::fs::remove_file(&path).expect("removed");
        assert!(load(&name, 100).is_err());
    }
}
