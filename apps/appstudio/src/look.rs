//! What is around the canvas: the palette on the left, and on the right how something looks and
//! what happens when it is used.

use alovira::prelude::*;
use alovira::{FileDialog, icons};
use notepad::parts::Row;

use crate::canvas::{self, Align, align};
use crate::editor;
use crate::model::{Both, Kind, LARGEST, LOOKS, MAX_PAGES, MAX_VALUES, Page, Part, Place, Project, SMALLEST, Trait, Value, ValueKind};
use crate::{Studio, make};

pub fn sign(k: Kind) -> Icon {
    match k {
        Kind::Label => icons::TEXT,
        Kind::Button => icons::POINTING_HAND,
        Kind::Field => icons::TEXT_CURSOR,
        Kind::Area => icons::ALIGN_LEFT,
        Kind::Number => icons::HASH,
        Kind::Check => icons::SQUARE_CHECK,
        Kind::Switch => icons::TOGGLE,
        Kind::Slider => icons::SLIDERS,
        Kind::Choice => icons::LIST_CHECK,
        Kind::List => icons::LIST,
        Kind::Picture => icons::PHOTO,
        Kind::Progress => icons::GAUGE,
        Kind::Timer => icons::TIMER,
        Kind::Menu => icons::MENU,
    }
}

/// A name that is being typed. Only a good one gets into the project.
#[derive(Default)]
pub struct Naming {
    /// Whose name it is now.
    of: String,
    text: String,
}

impl Naming {
    /// Returns the new name, once it is good.
    fn show(&mut self, ui: &mut Ui, project: &Project, now: &str, width: f32) -> Option<String> {
        if self.of != now {
            (self.of, self.text) = (now.to_owned(), now.to_owned());
        }
        let wrong = project.wrong_name(&self.text, now);
        let r = ui.add(TextField::new(tr("Name"), &mut self.text).width(width).max_length(40).error(wrong.map_or("", tr)));
        if !r.changed || project.wrong_name(&self.text, now).is_some() || self.text == now {
            return None;
        }
        self.of.clone_from(&self.text);
        Some(self.text.clone())
    }
}

/// A field with its name above.
fn titled<R>(ui: &mut Ui, name: &str, f: impl FnOnce(&mut Ui, f32) -> R) -> R {
    ui.keyed(("titled", name), |ui| {
        ui.spacing = 3.0;
        ui.caption(tr(name));
        let width = ui.available_width();
        f(ui, width)
    })
    .inner
}

/// A text in both languages.
pub fn both(ui: &mut Ui, name: &str, text: &mut Both, most: usize) {
    titled(ui, name, |ui, width| {
        ui.add(TextField::new(tr("English"), &mut text.en).name(tr("English")).width(width).max_length(most));
        ui.add(TextField::new(tr("Thai"), &mut text.th).name(tr("Thai")).width(width).max_length(most));
    });
}

/// Rows with `|` between them, one below the other.
fn rows(ui: &mut Ui, name: &str, items: &mut String) {
    titled(ui, name, |ui, width| {
        let mut lines = items.replace('|', "\n");
        if ui.add(TextField::new(tr("One in each line"), &mut lines).name(tr(name)).rows(4).width(width).max_length(4000)).changed {
            *items = lines.replace('\n', "|");
        }
    });
}

fn number(ui: &mut Ui, name: &str, value: &mut f64, range: std::ops::RangeInclusive<f64>, step: f64) {
    titled(ui, name, |ui, width| ui.add(NumberField::new(tr(name), value).range(range).step(step).width(width)));
}

fn whole(ui: &mut Ui, name: &str, value: &mut i32, range: std::ops::RangeInclusive<i32>) {
    titled(ui, name, |ui, width| ui.add(NumberField::new(tr(name), value).range(range).step(crate::model::GRID).width(width)));
}

fn two(ui: &mut Ui, mut f: impl FnMut(&mut Ui, usize)) {
    ui.grid(2, 10.0, |ui, i| f(ui, i));
}

impl Studio {
    /// Everything that a page can have. In a small window only the pictures.
    pub fn palette(&mut self, ui: &mut Ui, small: bool) {
        ui.spacing = 6.0;
        if !small {
            ui.strong(tr("Parts"));
        }
        let mut new = None;
        let columns = if small { 1 } else { 2 };
        for row in Kind::ALL.chunks(columns) {
            ui.grid(columns, 6.0, |ui, i| {
                let Some(k) = row.get(i) else { return };
                let (width, height) = (ui.available_width(), if small { 32.0 } else { 48.0 });
                let id = ui.name(k);
                let r = ui.allocate_response(id, vec2(width, height), Sense::Drag);
                ui.focusable(&r);
                let (s, corners) = (ui.surface, Corners::Round(10.0));
                ui.painter().fill(r.rect, corners, if r.hovered || r.held { s.strong_fill() } else { s.fill() });
                let c = r.rect.center();
                if small {
                    ui.painter().icon(c, 18.0, sign(*k), s.text());
                } else {
                    ui.painter().icon(vec2(c.x, r.rect.min.y + 16.0), 19.0, sign(*k), s.text());
                    let style = TextStyle::new(11.5).max_lines(1);
                    let l = ui.layout_text(tr(short(*k)), &style, Some(width - 6.0));
                    ui.painter().text(vec2(c.x - 0.5 * l.size.x, r.rect.max.y - 5.0 - l.size.y), &l, s.secondary());
                }
                ui.focus_ring(id, r.rect, corners);
                let far = r.pointer.is_some_and(|p| p.distance(ui.ctx.input.press_origin) > 6.0);
                if r.held && far && self.canvas.carried.is_none() {
                    self.canvas.carried = Some(*k);
                }
                if r.clicked && self.canvas.carried.is_none() {
                    new = Some(*k);
                }
                r.tooltip(ui, tr(k.title()));
            });
        }
        if let Some(k) = new {
            self.chosen.clear();
            let page = self.page;
            self.chosen.extend(canvas::add(&mut self.work.project, page, k, None));
        }
        if small {
            return;
        }
        ui.space(8.0);
        ui.strong(tr("On this page"));
        ui.spacing = 0.0;
        let Some(page) = self.work.project.pages.get(self.page) else { return };
        if page.parts.is_empty() {
            ui.caption(tr("Nothing yet"));
        }
        let shift = ui.ctx.input.modifiers.shift || ui.ctx.input.modifiers.command;
        for (i, p) in page.parts.iter().enumerate() {
            if (Row { icon: Some(sign(p.kind)), title: &p.name, selected: self.chosen.contains(&i), ..Row::default() }).show(ui, i).clicked {
                match self.chosen.iter().position(|c| *c == i) {
                    Some(n) if shift => _ = self.chosen.remove(n),
                    None if shift => self.chosen.push(i),
                    _ => self.chosen = vec![i],
                }
            }
        }
    }

    /// The panel on the right.
    pub fn side(&mut self, ui: &mut Ui) {
        ui.spacing = 10.0;
        let width = ui.available_width();
        self.picker(ui, width);
        ui.add(Segmented::new(&mut self.side, &[tr("Look"), tr("What happens")]).width(width));
        if self.side == 1 {
            return self.happens(ui);
        }
        match self.chosen[..] {
            [] => self.app(ui),
            [i] => self.part(ui, i),
            _ => self.several(ui),
        }
    }

    /// What is worked on, to be chosen without the pointer, too.
    fn picker(&mut self, ui: &mut Ui, width: f32) {
        let Some(page) = self.work.project.pages.get(self.page) else { return };
        let mut names = vec![tr("The app and this page")];
        names.extend(page.parts.iter().map(|p| &*p.name));
        let mut now = match self.chosen[..] {
            [] => 0,
            [i] => i + 1,
            _ => usize::MAX,
        };
        let many = format!("{} {}", self.chosen.len(), tr("parts chosen"));
        if now == usize::MAX {
            names.push(&many);
            now = names.len() - 1;
        }
        if ComboBox::new(tr("What is changed here"), &mut now, &names).hint(tr("Search")).empty(tr("Nothing found")).width(width).show(ui) {
            self.chosen = if now == 0 || now > page.parts.len() { Vec::new() } else { vec![now - 1] };
        }
    }

    fn part(&mut self, ui: &mut Ui, i: usize) {
        let at = self.page;
        let Some(p) = self.work.project.pages.get(at).and_then(|p| p.parts.get(i)) else { return };
        let old = p.name.clone();
        let new = titled(ui, "Name", |ui, width| self.naming.show(ui, &self.work.project, &old, width));
        if let Some(new) = new {
            self.work.project.rename(&old, &new);
        }
        let window = (self.work.project.width, self.work.project.height);
        let p = &mut self.work.project.pages[at].parts[i];
        if p.kind.has(Trait::Text) {
            let name = match p.kind {
                Kind::Field | Kind::Area => "What it says while it is empty",
                Kind::Number | Kind::Slider | Kind::Choice => "Text above it",
                _ => "Text",
            };
            both(ui, name, &mut p.text, 1000);
        }
        if p.kind.has(Trait::Items) {
            rows(ui, if p.kind == Kind::Menu { "Items in English" } else { "Rows in English" }, &mut p.items.en);
            rows(ui, if p.kind == Kind::Menu { "Items in Thai" } else { "Rows in Thai" }, &mut p.items.th);
            if p.kind == Kind::Menu {
                ui.caption(tr("A line with only - separates items. Each item has steps of its own."));
            }
            p.fit_events();
        }
        if p.kind.has(Trait::Look) {
            titled(ui, "Look", |ui, width| {
                if p.kind == Kind::Button {
                    ui.toggle(tr("The most important one"), &mut { p.look > 0 }).changed.then(|| p.look = usize::from(p.look == 0));
                } else {
                    ui.add(Segmented::new(&mut p.look, &LOOKS.map(tr)).width(width));
                }
            });
        }
        if p.kind.has(Trait::Ink) {
            ui.setting(tr("Colour"), |ui| {
                let mut c = p.ink.map_or(ui.surface.text(), Color::hex);
                if p.ink.is_some() && ui.add(Button::icon_only(icons::CLOSE).plain()).tooltip(ui, tr("The usual colour")).clicked {
                    p.ink = None;
                } else if ui.add(ColorPicker::new(tr("Colour"), &mut c).palette(&crate::icon::COLORS.map(Color::hex)).hex_field()).changed {
                    p.ink = Some(number_of(c));
                }
            });
        }
        if p.kind.has(Trait::File) {
            titled(ui, "Picture", |ui, width| {
                ui.add(TextField::new(tr("No picture yet"), &mut p.file).width(width).max_length(300));
                if ui.add(Button::new(tr("Choose a picture…")).icon(icons::FOLDER_OPEN)).clicked {
                    let ask = FileDialog::open("picture").title(tr("Choose a picture…"));
                    ui.ctx.choose_files(ask.kind(tr("Pictures"), &["png", "jpg", "jpeg", "gif", "bmp"]).starts_in("/home/Pictures"));
                }
            });
        }
        if p.kind.has(Trait::Range) {
            two(ui, |ui, n| match n {
                0 => number(ui, "Least", &mut p.low, -1e9..=1e9, 1.0),
                _ => number(ui, "Most", &mut p.high, -1e9..=1e9, 1.0),
            });
            p.high = p.high.max(p.low);
        }
        let has = (p.kind.has(Trait::Start), p.kind.has(Trait::Range));
        two(ui, |ui, n| match n {
            0 if has.0 => {
                let (name, range) = match p.kind {
                    Kind::Choice | Kind::List => ("Chosen at the start", 0.0..=999.0),
                    Kind::Progress => ("Percent", -1.0..=100.0),
                    _ => ("At the start", p.low..=p.high),
                };
                number(ui, name, &mut p.start, range, 1.0);
            }
            1 if has.1 => number(ui, "Step", &mut p.step, 0.0..=1e9, 1.0),
            _ => {}
        });
        if p.kind.has(Trait::Every) {
            number(ui, "Every so many seconds", &mut p.every, 0.05..=86400.0, 0.5);
        }
        if p.kind.has(Trait::On) {
            ui.toggle(tr(if p.kind == Kind::Timer { "Runs from the start" } else { "On at the start" }), &mut p.on);
        }
        if p.kind.has(Trait::Enabled) {
            ui.toggle(tr("Can be used at the start"), &mut p.enabled);
        }
        if p.kind.has(Trait::Visible) {
            ui.toggle(tr("Can be seen at the start"), &mut p.visible);
        }
        if !p.kind.is_hidden() {
            two(ui, |ui, n| match n {
                0 => whole(ui, "From the left", &mut p.x, 0..=(window.0 - p.w).max(0)),
                _ => whole(ui, "From the top", &mut p.y, 0..=(window.1 - p.h).max(0)),
            });
            two(ui, |ui, n| match n {
                0 => whole(ui, "Width", &mut p.w, canvas::LEAST..=(window.0 - p.x).max(canvas::LEAST)),
                _ => whole(ui, "Height", &mut p.h, canvas::LEAST..=(window.1 - p.y).max(canvas::LEAST)),
            });
        }
        self.twice_or_away(ui);
    }

    fn twice_or_away(&mut self, ui: &mut Ui) {
        ui.row(|ui| {
            if ui.add(Button::new(tr("Once more")).icon(icons::COPY)).tooltip(ui, "Ctrl+D").clicked {
                self.twice();
            }
            if ui.add(Button::new(tr("Delete")).icon(icons::TRASH)).tooltip(ui, tr("Delete key")).clicked {
                self.delete();
            }
        });
    }

    fn several(&mut self, ui: &mut Ui) {
        const ALL: [(&str, &[(&str, Align)]); 4] = [
            ("Line up", &[("Left", Align::Left), ("Centre", Align::Center), ("Right", Align::Right)]),
            ("", &[("Top", Align::Top), ("Middle", Align::Middle), ("Bottom", Align::Bottom)]),
            ("Same distance", &[("Across", Align::Across), ("Down", Align::Down)]),
            ("Same size", &[("Width", Align::Width), ("Height", Align::Height)]),
        ];
        ui.label(format!("{} {}", self.chosen.len(), tr("parts chosen")));
        for (title, row) in ALL {
            if !title.is_empty() {
                ui.caption(tr(title));
            }
            ui.grid(row.len(), 6.0, |ui, i| {
                let width = ui.available_width();
                if ui.add(Button::new(tr(row[i].0)).id((title, i)).width(width)).clicked
                    && let Some(p) = self.work.project.pages.get_mut(self.page)
                {
                    align(p, &self.chosen, row[i].1);
                }
            });
        }
        self.twice_or_away(ui);
    }

    /// The app, the page and what the app remembers.
    fn app(&mut self, ui: &mut Ui) {
        both(ui, "Title of the app", &mut self.work.project.title, 60);
        let p = &mut self.work.project;
        let least = p.parts().filter(|p| !p.kind.is_hidden()).fold(SMALLEST, |m, p| (m.0.max(p.x + p.w), m.1.max(p.y + p.h)));
        two(ui, |ui, n| match n {
            0 => whole(ui, "Width", &mut p.width, least.0.min(LARGEST.0)..=LARGEST.0),
            _ => whole(ui, "Height", &mut p.height, least.1.min(LARGEST.1)..=LARGEST.1),
        });
        ui.separator();
        ui.strong(tr("What the app remembers"));
        self.values(ui);
        ui.separator();
        ui.strong(tr("This page"));
        let Some(now) = self.work.project.pages.get(self.page).map(|p| p.name.clone()) else { return };
        let new = titled(ui, "Name of the page", |ui, width| self.page_naming.show(ui, &self.work.project, &now, width));
        if let Some(new) = new {
            self.work.project.rename(&now, &new);
        }
        let count = self.work.project.pages.len();
        if count > 1 {
            let p = &mut self.work.project;
            ui.toggle(tr("Tabs change between the pages"), &mut p.tabs);
            if p.tabs {
                both(ui, "On its tab", &mut p.pages[self.page].title, 40);
            }
            if ui.add(Button::new(tr("Delete this page")).icon(icons::TRASH)).clicked {
                self.work.project.pages.remove(self.page);
                self.go_to_page(self.page.min(count - 2));
            }
        }
        ui.separator();
        ui.strong(tr("Files of the app"));
        ui.caption(tr("They stay beside the project and go into the app file. System_File$(\"name\") tells the app where they are."));
        let mut gone = None;
        for (i, f) in self.work.project.files.iter().enumerate() {
            ui.row(|ui| {
                ui.label(&**f);
                ui.row_right(|ui| {
                    if ui.add(Button::icon_only(icons::CLOSE).plain().id(("gone", i))).tooltip(ui, tr("Take it out")).clicked {
                        gone = Some(i);
                    }
                });
            });
        }
        if let Some(i) = gone {
            self.work.project.files.remove(i);
        }
        if ui.add(Button::new(tr("Add files…")).icon(icons::PLUS)).clicked {
            ui.ctx.choose_files(FileDialog::open_many("files").title(tr("Add files…")).starts_in("/home/Documents"));
        }
    }

    fn values(&mut self, ui: &mut Ui) {
        let kinds = ["Number", "Words", "List"].map(tr);
        let (mut gone, mut renamed) = (None, None);
        for i in 0..self.work.project.values.len() {
            let is_open = self.value == Some(i);
            let v = &self.work.project.values[i];
            let start = if v.start.is_empty() { "–".into() } else { v.start.replace('|', ", ") };
            let icon = [icons::HASH, icons::TEXT, icons::LIST][v.kind as usize];
            if (Row { icon: Some(icon), title: &v.name, end: &start, selected: is_open, ..Row::default() }).show(ui, ("value", i)).clicked {
                self.value = (!is_open).then_some(i);
            }
            if !is_open {
                continue;
            }
            let old = v.name.clone();
            ui.padded(Insets { left: 10.0, bottom: 8.0, ..Insets::default() }, |ui| {
                ui.spacing = 8.0;
                let new = titled(ui, "Name", |ui, width| self.value_naming.show(ui, &self.work.project, &old, width));
                renamed = new.map(|n| (old, n));
                let v = &mut self.work.project.values[i];
                let mut kind = v.kind as usize;
                let width = ui.available_width();
                ui.add(Segmented::new(&mut kind, &kinds).width(width));
                v.kind = [ValueKind::Number, ValueKind::Text, ValueKind::List][kind.min(2)];
                match v.kind {
                    ValueKind::Number => {
                        let mut n: f64 = v.start.trim().parse().unwrap_or(0.0);
                        let was = n;
                        number(ui, "At the start", &mut n, -1e12..=1e12, 1.0);
                        if n != was {
                            v.start = n.to_string();
                        }
                    }
                    ValueKind::Text => {
                        titled(ui, "At the start", |ui, width| _ = ui.add(TextField::new(tr("Nothing"), &mut v.start).width(width).max_length(4000)))
                    }
                    ValueKind::List => rows(ui, "At the start", &mut v.start),
                }
                if ui.add(Button::new(tr("Delete")).icon(icons::TRASH)).clicked {
                    gone = Some(i);
                }
            });
        }
        if let Some((old, new)) = renamed {
            self.work.project.rename(&old, &new);
        }
        if let Some(i) = gone {
            self.work.project.values.remove(i);
            self.value = None;
        }
        let few = self.work.project.values.len() < MAX_VALUES;
        if ui.enabled(few, |ui| ui.add(Button::new(tr("Add a value")).icon(icons::PLUS)).clicked) {
            let name = self.work.project.free_name("value");
            self.work.project.values.push(Value { name, kind: ValueKind::Number, start: "0".into() });
            self.value = Some(self.work.project.values.len() - 1);
        }
    }

    /// The steps of one thing that can happen.
    fn happens(&mut self, ui: &mut Ui) {
        let page = self.page;
        let all: Vec<(String, Place)> = match self.chosen[..] {
            [i] => {
                let Some(p) = self.work.project.pages.get(page).and_then(|p| p.parts.get(i)) else { return };
                let names = p.events();
                let shown = p.items.shown(self.thai);
                let own = if p.kind == Kind::Menu { crate::model::menu_items(shown) } else { Vec::new() };
                names
                    .iter()
                    .enumerate()
                    .map(|(e, n)| (if p.kind == Kind::Menu { own.get(e).copied().unwrap_or(n) } else { tr(n) }.to_owned(), Place::Event(page, i, e)))
                    .collect()
            }
            [] => vec![(tr("When the app starts").into(), Place::Starts), (tr("When this page opens").into(), Place::Opens(page))],
            _ => {
                ui.caption(tr("Choose only one part to see what happens with it."));
                return;
            }
        };
        if all.is_empty() {
            ui.caption(tr("Nothing happens with this part by itself. Steps of other parts can change it."));
            return;
        }
        self.event = self.event.min(all.len() - 1);
        let names: Vec<String> = all.iter().map(|(n, p)| self.counted(n, *p)).collect();
        if names.len() > 1 {
            let width = ui.available_width();
            ComboBox::new(tr("When"), &mut self.event, &names).hint(tr("Search")).empty(tr("Nothing found")).width(width).show(ui);
        } else {
            ui.strong(&*all[0].0);
        }
        let place = all[self.event.min(all.len() - 1)].1;
        if self.work.project.steps(place).is_some_and(Vec::is_empty) {
            editor::hint(ui);
        }
        self.steps.show(ui, &mut self.work.project, &self.made, place, self.thai);
    }

    fn counted(&self, name: &str, at: Place) -> String {
        match self.work.project.steps(at).map_or(0, |s| crate::model::count(s)) {
            0 => name.to_owned(),
            n => format!("{name} ({n})"),
        }
    }

    /// The pages, above the canvas.
    pub fn pages(&mut self, ui: &mut Ui) {
        Scroll::horizontal().id("pages").show(ui, |ui| {
            ui.endless_row(|ui| {
                ui.spacing = 6.0;
                let mut to = None;
                for (i, p) in self.work.project.pages.iter().enumerate() {
                    if ui.add(Chip::new(&*p.name).icon(icons::LAYERS).selected(i == self.page)).clicked {
                        to = Some(i);
                    }
                }
                if let Some(i) = to {
                    self.go_to_page(i);
                }
                let few = self.work.project.pages.len() < MAX_PAGES;
                if ui.enabled(few, |ui| ui.add(Button::icon_only(icons::PLUS).small().plain()).tooltip(ui, tr("Another page")).clicked) {
                    let name = self.work.project.free_name("page");
                    self.work.project.pages.push(Page { name, ..Page::default() });
                    self.go_to_page(self.work.project.pages.len() - 1);
                }
            })
        });
    }

    pub fn go_to_page(&mut self, page: usize) {
        self.page = page;
        self.chosen.clear();
        self.steps.close();
    }

    /// Brings a file of the user to the project, and returns its name there.
    pub fn bring(&mut self, path: &str) -> Result<String, String> {
        let name = path.rsplit('/').next().unwrap_or_default().to_owned();
        if !make::is_plain(&name) {
            return Err(format!("{name}: {}", tr("A file for an app cannot be called this.")));
        }
        let folder = self.work.folder().to_owned();
        let to = format!("{folder}/{name}");
        if to != path {
            let same = std::fs::read(&to).ok();
            let data = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
            match same {
                Some(old) if old == data => {}
                Some(_) => return Err(format!("{name}: {}", tr("There is another file with this name beside the project."))),
                None => {
                    std::fs::create_dir_all(&folder).map_err(|e| format!("{folder}: {e}"))?;
                    crate::file::save(&to, &data)?;
                }
            }
        }
        Ok(name)
    }

    /// Takes the files that were chosen for the app.
    pub fn take_files(&mut self, ctx: &mut Context) {
        if let Some(path) = ctx.chosen_files("picture").and_then(|f| f.into_iter().next()) {
            match (self.bring(&path.to_string_lossy()), &self.chosen[..]) {
                (Ok(name), [i]) => {
                    if let Some(p) = self.work.project.pages.get_mut(self.page).and_then(|p| p.parts.get_mut(*i)).filter(|p| p.kind == Kind::Picture) {
                        p.file = name;
                    }
                }
                (Err(e), _) => self.wrong = Some(e),
                _ => {}
            }
        }
        for path in ctx.chosen_files("files").unwrap_or_default() {
            match self.bring(&path.to_string_lossy()) {
                Ok(name) if !self.work.project.files.contains(&name) && self.work.project.files.len() < crate::model::MAX_FILES => {
                    self.work.project.files.push(name)
                }
                Ok(_) => {}
                Err(e) => self.wrong = Some(e),
            }
        }
    }

    pub fn delete(&mut self) {
        if let Some(page) = self.work.project.pages.get_mut(self.page) {
            let mut n = 0;
            page.parts.retain(|_| {
                n += 1;
                !self.chosen.contains(&(n - 1))
            });
        }
        self.chosen.clear();
        self.steps.close();
    }

    pub fn copied(&self) -> Vec<Part> {
        let Some(page) = self.work.project.pages.get(self.page) else { return Vec::new() };
        page.parts.iter().enumerate().filter(|(i, _)| self.chosen.contains(i)).map(|p| p.1.clone()).collect()
    }

    pub fn twice(&mut self) {
        let parts = self.copied();
        self.paste(parts);
    }

    /// Puts parts on this page under new names, a little beside those with the same place.
    pub fn paste(&mut self, parts: Vec<Part>) {
        if parts.is_empty() || self.page >= self.work.project.pages.len() {
            return;
        }
        let p = &mut self.work.project;
        let window = (p.width, p.height);
        let taken = |p: &Project, x: i32, y: i32| p.pages[self.page].parts.iter().any(|q| !q.kind.is_hidden() && (q.x, q.y) == (x, y));
        let mut by = 0;
        while by < 400 && parts.iter().any(|q| taken(p, q.x + by, q.y + by)) {
            by += 2 * crate::model::GRID;
        }
        // Steps that are about the parts themselves are about the new ones then.
        let mut names = Vec::new();
        self.chosen.clear();
        for mut q in parts {
            if p.parts().count() >= crate::model::MAX_PARTS {
                break;
            }
            let old = std::mem::take(&mut q.name);
            q.name = if p.wrong_name(&old, "").is_none() { old.clone() } else { p.free_name(if old.is_empty() { q.kind.word() } else { &old }) };
            (q.w, q.h) = (q.w.min(window.0), q.h.min(window.1));
            q.x = (q.x + by).min(window.0 - q.w).max(0);
            q.y = (q.y + by).min(window.1 - q.h).max(0);
            names.push((old, q.name.clone()));
            p.pages[self.page].parts.push(q);
            self.chosen.push(p.pages[self.page].parts.len() - 1);
        }
        let new: Vec<Part> = self.chosen.iter().map(|i| p.pages[self.page].parts[*i].clone()).collect();
        let mut alone = Project { pages: vec![Page { parts: new, ..Page::default() }], ..Project::default() };
        for (old, new) in names.iter().filter(|n| n.0 != n.1) {
            alone.each_steps(&mut |s| crate::model::rename_in(s, old, new));
        }
        for (i, q) in self.chosen.iter().zip(std::mem::take(&mut alone.pages[0].parts)) {
            p.pages[self.page].parts[*i] = q;
        }
    }
}

/// The names in the palette, which has little room.
fn short(k: Kind) -> &'static str {
    match k {
        Kind::Choice => "Choice",
        Kind::Menu => "Menu",
        Kind::Number => "Number",
        k => k.title(),
    }
}

pub fn number_of(c: Color) -> u32 {
    let part = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    part(c.r) << 16 | part(c.g) << 8 | part(c.b)
}
