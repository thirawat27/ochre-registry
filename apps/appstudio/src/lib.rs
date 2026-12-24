//! App Studio: people draw the window of an app, choose what happens in it from menus, and run it
//! at once. What they make is a program in BASIC, which they can read and write as well.

pub mod basic;
pub mod canvas;
pub mod cli;
mod code;
mod dialogs;
pub mod editor;
pub mod examples;
pub mod file;
pub mod formula;
pub mod icon;
mod look;
pub mod make;
pub mod model;
mod rescue;
pub mod run;
pub mod steps;
pub mod words;
pub mod work;

use alovira::prelude::*;
use alovira::{Command, FileDialog, Key, icons};
use notepad::parts::tool;

use crate::basic::{Made, Mistake, Spot};
use crate::canvas::Canvas;
use crate::code::Code;
use crate::dialogs::Maker;
use crate::editor::Editor;
use crate::look::Naming;
use crate::model::{GRID, Page, Place, Project};
use crate::rescue::{Lost, Rescue};
use crate::run::Run;
use crate::work::Work;

const F5: u32 = abi::key::F1 + 4;

/// What was asked for while something was not saved.
#[derive(Clone, PartialEq)]
pub enum After {
    New,
    Open,
    Close,
}

#[derive(Clone, Copy, PartialEq)]
enum Below {
    Nothing,
    Problems,
    Output,
}

pub struct Studio {
    pub work: Work,
    /// The program of the design, and the design that it is of.
    made: Made,
    made_of: Option<Project>,
    /// 0 for the design, 1 for the code.
    tab: usize,
    page: usize,
    chosen: Vec<usize>,
    /// 0 for how it looks, 1 for what happens.
    side: usize,
    event: usize,
    /// The value that is open.
    value: Option<usize>,
    naming: Naming,
    page_naming: Naming,
    value_naming: Naming,
    canvas: Canvas,
    steps: Editor,
    code: Code,
    run: Option<Run>,
    /// The program that runs or ran, its file, and whether it was only looked at.
    ran: (Made, String, bool),
    has_run: bool,
    mistakes: Vec<(Spot, Mistake)>,
    below: Below,
    maker: Maker,
    tour: Option<usize>,
    welcomes: bool,
    recent: Vec<String>,
    rescue: Rescue,
    /// What an earlier studio did not save.
    lost: Vec<Lost>,
    examples: Vec<Project>,
    asks: bool,
    after: Option<After>,
    /// Something that went wrong.
    wrong: Option<String>,
    thai: bool,
}

impl Studio {
    fn new() -> Self {
        let project = Project::default();
        Self {
            code: Code::new(&project),
            work: Work::new(project, None),
            made: Made::default(),
            made_of: None,
            tab: 0,
            page: 0,
            chosen: Vec::new(),
            side: 0,
            event: 0,
            value: None,
            naming: Naming::default(),
            page_naming: Naming::default(),
            value_naming: Naming::default(),
            canvas: Canvas::default(),
            steps: Editor::default(),
            run: None,
            ran: Default::default(),
            has_run: false,
            mistakes: Vec::new(),
            below: Below::Nothing,
            maker: Maker::default(),
            tour: None,
            welcomes: true,
            recent: file::all(),
            rescue: Rescue::default(),
            lost: rescue::lost(),
            examples: examples::all(),
            asks: false,
            after: None,
            wrong: None,
            thai: false,
        }
    }

    /// Begins to work on a project.
    fn start(&mut self, project: Project, path: Option<String>) {
        self.code = Code::new(&project);
        self.tab = usize::from(project.program.is_some());
        self.work = Work::new(project, path);
        (self.made_of, self.run, self.value, self.wrong, self.tour) = (None, None, None, None, None);
        (self.page, self.event, self.side, self.has_run, self.welcomes) = (0, 0, 0, false, false);
        (self.maker, self.below) = (Maker::default(), Below::Nothing);
        self.mistakes.clear();
        self.chosen.clear();
        self.steps.close();
    }

    /// Goes on with what was not saved.
    fn bring_back(&mut self, l: Lost) {
        l.forget();
        self.start(l.project.clone(), l.path);
        self.work.forget_saved();
    }

    fn load(&mut self, path: &str) {
        match file::load(path) {
            Ok((p, notes)) => {
                self.start(p, Some(path.to_owned()));
                if !notes.is_empty() {
                    self.wrong = Some(format!(
                        "{} {}",
                        tr("Some lines of the file were not understood and are left out:"),
                        notes.join(" · ").chars().take(300).collect::<String>()
                    ));
                }
            }
            Err(e) => self.wrong = Some(format!("{path}: {e}")),
        }
    }

    fn begin(&mut self, ctx: &mut Context, what: After) {
        if self.work.is_changed() && !self.welcomes {
            (self.after, self.asks) = (Some(what), true);
        } else {
            self.go_on(ctx, what);
        }
    }

    fn go_on(&mut self, ctx: &mut Context, what: After) {
        match what {
            After::New => {
                self.start(Project::default(), None);
                (self.welcomes, self.recent) = (true, file::all());
            }
            After::Open => {
                let ask = FileDialog::open("open").title(tr("Open a project")).kind(tr("App Studio projects"), &[file::ENDING]);
                ctx.choose_files(ask.starts_in(file::FOLDER));
            }
            After::Close => {
                self.rescue.end();
                ctx.command(Command::Close);
            }
        }
    }

    fn save(&mut self, ctx: &mut Context, asks: bool) {
        match self.work.path.clone().filter(|_| !asks) {
            Some(path) => self.write(ctx, &path),
            None => {
                let p = file::free_path(&self.work.project.name);
                let name = p.rsplit('/').next().unwrap_or(&p).to_owned();
                _ = std::fs::create_dir_all(file::FOLDER);
                let ask = FileDialog::save("save").title(tr("Save the project")).kind(tr("App Studio projects"), &[file::ENDING]);
                ctx.choose_files(ask.starts_in(self.work.folder().to_owned()).file_name(name));
            }
        }
    }

    fn write(&mut self, ctx: &mut Context, path: &str) {
        let (from, files) = (self.work.folder().to_owned(), make::files(&self.work.project));
        if let Err(e) = self.work.save(path) {
            self.wrong = Some(format!("{path}: {e}"));
            self.after = None;
            return;
        }
        // The files of the app go along when the project gets another place.
        let to = self.work.folder().to_owned();
        for f in files.iter().filter(|f| from != to && !std::path::Path::new(&format!("{to}/{f}")).exists()) {
            if let Err(e) = std::fs::copy(format!("{from}/{f}"), format!("{to}/{f}")) {
                self.wrong = Some(format!("{f}: {e}"));
            }
        }
        if let Some(a) = self.after.take() {
            self.go_on(ctx, a);
        }
    }

    /// Takes the answers of dialogs, and keeps everything up that follows from the project.
    fn follow(&mut self, ctx: &mut Context) {
        if let Some(path) = ctx.chosen_files("open").and_then(|f| f.into_iter().next()) {
            self.load(&path.to_string_lossy());
        }
        if let Some(files) = ctx.chosen_files("save") {
            match files.into_iter().next().map(|f| f.to_string_lossy().into_owned()) {
                Some(p) if p.ends_with(&format!(".{}", file::ENDING)) => self.write(ctx, &p),
                Some(p) => self.write(ctx, &format!("{p}.{}", file::ENDING)),
                None => self.after = None,
            }
        }
        self.take_files(ctx);
        if self.work.follow(ctx.time(), ctx.input.down) {
            ctx.request_repaint_after(std::time::Duration::from_millis(700));
        }
        self.rescue.follow(&self.work, ctx.time(), !self.welcomes);
        self.page = self.page.min(self.work.project.pages.len().saturating_sub(1));
        let count = self.work.project.pages.get(self.page).map_or(0, |p| p.parts.len());
        self.chosen.retain(|i| *i < count);
        self.value = self.value.filter(|v| *v < self.work.project.values.len());
        if self.made_of.as_ref() != Some(&self.work.project) {
            let made = basic::make(&self.work.project);
            if made != self.made {
                self.code.take(&made);
                self.made = made;
            }
            self.made_of = Some(self.work.project.clone());
        }
        if let Some(name) = self.steps.shows.take() {
            self.code.go_to_sub(&name, &mut self.work.project);
            self.tab = 1;
        }
    }

    /// Starts the app, or only looks for mistakes in it.
    fn start_app(&mut self, only_check: bool) {
        self.run = None;
        self.mistakes.clear();
        self.has_run |= !only_check;
        let taken = self.work.project.program.clone();
        if taken.is_none() && !self.made.problems.is_empty() {
            self.below = Below::Problems;
            return;
        }
        let made = taken.map_or_else(|| self.made.clone(), |text| Made { text, ..Made::default() });
        // The program lies beside the project, because that is where it finds its files.
        let name = format!(".{}.run.bas", self.work.project.name);
        let path = format!("{}/{name}", self.work.folder());
        match Run::start(&path, &made.text, only_check) {
            Ok(r) => {
                log(&format!("runs {name}"));
                self.run = Some(r);
                self.ran = (made, name, only_check);
                if only_check {
                    self.below = Below::Output;
                }
            }
            Err(e) => self.wrong = Some(format!("{} {e}", tr("The app could not be started."))),
        }
    }

    fn is_running(&self) -> bool {
        self.run.as_ref().is_some_and(|r| r.ended().is_none())
    }

    fn stop(&mut self) {
        if let Some(r) = &mut self.run {
            r.stop();
        }
    }

    /// Finds the lines that the program complained about.
    fn hear(&mut self) {
        let Some(r) = &mut self.run else { return };
        let ran = r.ended().is_none();
        r.hear();
        if let Some(code) = r.ended().filter(|_| ran) {
            log(&format!("the app ended with {code}"));
        }
        if r.ended().is_none_or(|e| e == 0) || r.stopped || !self.mistakes.is_empty() {
            return;
        }
        let taken = self.work.project.program.is_some();
        let found = basic::mistakes(&r.text(), &self.ran.1);
        self.mistakes = found.into_iter().map(|m| (if taken { Spot::Program(m.line) } else { self.ran.0.spot(m.line) }, m)).collect();
        if !self.mistakes.is_empty() {
            self.below = Below::Output;
        }
    }

    /// Shows the place of a problem in the design.
    fn go_to(&mut self, place: Place, path: Option<editor::Path>) {
        self.tab = 0;
        self.side = 1;
        match place {
            Place::Starts => {
                self.chosen.clear();
                self.event = 0;
            }
            Place::Opens(p) => {
                self.page = p;
                self.chosen.clear();
                self.event = 1;
            }
            Place::Event(p, i, e) => (self.page, self.chosen, self.event) = (p, vec![i], e),
        }
        match path {
            Some(path) => self.steps.open(&self.work.project, place, path),
            None => self.steps.close(),
        }
    }

    fn go_to_spot(&mut self, spot: Spot) {
        match spot {
            Spot::Steps(p) => self.go_to(p, None),
            s => {
                self.tab = 1;
                self.code.go(s, self.work.project.program.is_some());
            }
        }
    }

    fn undo(&mut self, back: bool) {
        if back {
            self.work.undo()
        } else {
            self.work.redo()
        }
        self.steps.close();
    }

    fn is_free(&self) -> bool {
        !self.asks && !self.maker.open && self.code.asks.is_none()
    }

    fn keys(&mut self, ui: &mut Ui) {
        if !ui.ctx.has_keyboard() || !self.is_free() || self.canvas.is_busy() {
            return;
        }
        let shift = ui.ctx.input.modifiers.shift;
        let mut asked = |k: char| ui.ctx.input.take_shortcut(k);
        let (new, open, save) = (asked('n'), asked('o'), asked('s'));
        if new {
            self.begin(ui.ctx, After::New);
        }
        if open {
            self.begin(ui.ctx, After::Open);
        }
        if self.welcomes {
            return;
        }
        if save {
            self.save(ui.ctx, shift);
        }
        let is_other = ui.ctx.wants_keyboard() && !self.canvas.has_focus(ui.ctx);
        if is_other || self.tab != 0 || self.work.project.program.is_some() {
            return;
        }
        let mut asked = |k: char| ui.ctx.input.take_shortcut(k);
        let (undo, redo, copy, cut, all, twice) = (asked('z'), asked('y'), asked('c'), asked('x'), asked('a'), asked('d'));
        if undo || redo {
            self.undo(undo && !shift);
        }
        if (copy || cut) && !self.chosen.is_empty() {
            // As text, so that parts also go from one window to another.
            let page = Page { name: "copy".into(), parts: self.copied(), ..Page::default() };
            ui.ctx.copy_text(file::write(&Project { pages: vec![page], ..Project::default() }));
        }
        let input = &mut ui.ctx.input;
        if cut || input.take_key(Key::Delete) || input.take_key(Key::Backspace) {
            self.delete();
        }
        if twice {
            self.twice();
        }
        if all {
            self.chosen = (0..self.work.project.pages.get(self.page).map_or(0, |p| p.parts.len())).collect();
        }
        if ui.ctx.input.take_key(Key::Escape) {
            self.chosen.clear();
        }
        if let Some(text) = ui.ctx.input.paste.take()
            && let Ok((mut p, _)) = file::read(&text)
        {
            self.paste(std::mem::take(&mut p.pages[0].parts));
        }
        if self.chosen.is_empty() {
            return;
        }
        let by = if shift { 1 } else { GRID };
        for (key, x, y) in [(Key::Left, -by, 0), (Key::Right, by, 0), (Key::Up, 0, -by), (Key::Down, 0, by)] {
            if ui.ctx.input.take_key(key) {
                self.nudge(x, y);
            }
        }
    }

    /// Moves what is chosen, as long as all of it stays on the page.
    fn nudge(&mut self, x: i32, y: i32) {
        let (w, h) = (self.work.project.width, self.work.project.height);
        let Some(page) = self.work.project.pages.get_mut(self.page) else { return };
        let mut all: Vec<_> = page.parts.iter_mut().enumerate().filter(|(i, p)| self.chosen.contains(i) && !p.kind.is_hidden()).map(|p| p.1).collect();
        if all.iter().all(|p| p.x + x >= 0 && p.y + y >= 0 && p.x + x + p.w <= w && p.y + y + p.h <= h) {
            all.iter_mut().for_each(|p| (p.x, p.y) = (p.x + x, p.y + y));
        }
    }

    fn bar(&mut self, ui: &mut Ui) {
        if self.welcomes {
            return;
        }
        let narrow = ui.ctx.screen().width() < 900.0;
        let taken = self.work.project.program.is_some();
        ui.add(Segmented::new(&mut self.tab, &[tr("Design"), tr("Code")]).fit());
        if self.tab == 0 && !taken {
            for (on, icon, name, back) in [(self.work.can_undo(), Icon::Undo, "Undo", true), (self.work.can_redo(), icons::REDO, "Redo", false)] {
                let keys = if back { "Ctrl+Z" } else { "Ctrl+Y" };
                if ui.enabled(on, |ui| tool(ui, icon, &format!("{} ({keys})", tr(name)))) {
                    self.undo(back);
                }
            }
        }
        ui.row_right(|ui| {
            MenuButton::icon_only(Icon::More).name(tr("More")).menu_width(250.0).show(ui, |ui| self.menu(ui));
            let make = if narrow { Button::icon_only(icons::PACKAGE) } else { Button::new(tr("Make an app")).icon(icons::PACKAGE) };
            if ui.add(make.id("make")).tooltip(ui, tr("One file that installs with a double click")).clicked {
                self.maker.open = true;
            }
            if self.is_running() {
                if ui.add(Button::new(tr("Stop")).icon(icons::STOP).prominent().id("stop")).tooltip(ui, "F5").clicked {
                    self.stop();
                }
            } else if ui.add(Button::new(tr("Run")).icon(icons::PLAY).prominent().id("run")).tooltip(ui, "F5").clicked {
                self.start_app(false);
            }
        });
    }

    fn menu(&mut self, ui: &mut Ui) {
        let mut item = |name: &str, icon: Icon, keys: &str| ui.add(MenuItem::new(tr(name)).icon(icon).shortcut(keys)).clicked;
        let (new, open) = (item("New", icons::PLUS, "Ctrl+N"), item("Open…", icons::FOLDER_OPEN, "Ctrl+O"));
        let (save, save_as) = (item("Save", icons::SAVE, "Ctrl+S"), item("Save as…", icons::SAVE, "Ctrl+Shift+S"));
        let (check, tour) = (item("Check for mistakes", icons::CHECK, ""), item("The first steps", icons::GRADUATION_CAP, ""));
        let others = item("Into the App Store…", icons::STORE, "");
        if new {
            self.begin(ui.ctx, After::New);
        }
        if open {
            self.begin(ui.ctx, After::Open);
        }
        if save || save_as {
            self.save(ui.ctx, save_as);
        }
        if check {
            self.start_app(true);
        }
        if tour {
            (self.tour, self.tab) = (Some(0), 0);
        }
        if others {
            self.maker.for_others();
        }
    }

    /// The line at the bottom: what is not right yet, and what the app says.
    fn foot(&mut self, ui: &mut Ui) {
        let problems = if self.work.project.program.is_some() { 0 } else { self.made.problems.len() };
        let area = ui.area();
        let edge = ui.surface.separator();
        ui.painter().line(area.min, vec2(area.max.x, area.min.y), 1.0, edge);
        ui.padded(Insets { left: 10.0, top: 3.0, right: 10.0, bottom: 0.0 }, |ui| {
            ui.row(|ui| {
                ui.spacing = 6.0;
                let mut show = |ui: &mut Ui, icon: Icon, name: String, what: Below| {
                    let on = self.below == what;
                    if ui.add(Button::new(name).icon(icon).small().plain().selected(on).id(what as usize)).clicked {
                        self.below = if on { Below::Nothing } else { what };
                    }
                };
                if problems > 0 {
                    show(ui, icons::WARNING, format!("{} ({problems})", tr("Not finished yet")), Below::Problems);
                }
                show(ui, icons::TERMINAL, tr("What the app says").into(), Below::Output);
                ui.row_right(|ui| {
                    let name = self.work.path.as_deref().and_then(|p| p.rsplit('/').next()).unwrap_or(tr("Not saved yet"));
                    ui.caption(if self.work.is_changed() && self.work.path.is_some() { format!("{name} •") } else { name.to_owned() });
                });
            });
        });
    }

    fn panel(&mut self, ui: &mut Ui) {
        let area = ui.area();
        let edge = ui.surface.separator();
        ui.painter().line(area.min, vec2(area.max.x, area.min.y), 1.0, edge);
        let (mut problem, mut spot) = (None, None);
        Scroll::vertical().id(("below", self.below as usize)).show(ui, |ui| {
            ui.padded(Insets { left: 12.0, top: 6.0, right: 14.0, bottom: 8.0 }, |ui| {
                ui.spacing = 4.0;
                if self.below == Below::Problems {
                    if self.made.problems.is_empty() {
                        ui.secondary(tr("Everything is finished. The app can run."));
                    }
                    for (i, x) in self.made.problems.iter().take(100).enumerate() {
                        let text = format!("{} {}", tr(x.wrong.text), x.wrong.word);
                        if line(ui, i, &self.where_is(x.place), &text) {
                            problem = Some((x.place, x.path.clone()));
                        }
                    }
                    return;
                }
                let Some(r) = &self.run else {
                    ui.secondary(tr("Press Run to start the app. What it writes with PRINT stands here."));
                    return;
                };
                for (i, (s, m)) in self.mistakes.iter().enumerate() {
                    let at = match s {
                        Spot::Steps(p) => self.where_is(*p),
                        Spot::Own(l) => format!("{}, {} {}", tr("Your own code"), tr("line"), l + 1),
                        Spot::Program(l) => format!("{} {}", tr("Line"), l + 1),
                    };
                    if line(ui, i, &at, &m.text) {
                        spot = Some(*s);
                    }
                }
                let text = r.text();
                if !text.trim().is_empty() {
                    let width = ui.available_width();
                    let l = ui.layout_text(text.trim_end(), &TextStyle::new(12.5).monospace(), Some(width));
                    let at = ui.allocate(l.size);
                    let ink = ui.surface.text();
                    ui.painter().text(at.min, &l, ink);
                }
                ui.caption(match r.ended() {
                    None => tr("The app runs.").to_owned(),
                    Some(_) if r.stopped => tr("The app was stopped.").to_owned(),
                    Some(0) => tr(if self.ran.2 { "No mistakes were found." } else { "The app has ended." }).to_owned(),
                    Some(n) => format!("{} ({n})", tr("The app has ended with a mistake.")),
                });
            });
        });
        if let Some((place, path)) = problem {
            self.go_to(place, Some(path));
        }
        if let Some(s) = spot {
            self.go_to_spot(s);
        }
    }

    /// A place in the design, in words.
    fn where_is(&self, p: Place) -> String {
        match p {
            Place::Starts => tr("When the app starts").into(),
            Place::Opens(n) => format!("{}: {}", self.work.project.pages.get(n).map_or("", |p| &p.name), tr("When this page opens")),
            Place::Event(n, i, e) => {
                let part = self.work.project.pages.get(n).and_then(|p| p.parts.get(i));
                part.map_or(String::new(), |p| format!("{}: {}", p.name, p.events().get(e).map_or("", |e| tr(e))))
            }
        }
    }

    fn show(&mut self, ui: &mut Ui) {
        let all = ui.area();
        let id = ui.id().with("studio");
        if self.wrong.is_some() {
            // It lies above everything else at the bottom until it is closed.
            let mut shown = true;
            let r = rect(all.min.x + 0.5 * (all.width() - 460.0).max(24.0), all.max.y - 120.0, all.width().min(460.0) - 24.0, 100.0);
            let surface = ui.surface;
            ui.layer(alovira::context::Order::Bar, id.with("wrong"), r, surface, |ui| {
                Banner::error(tr("That did not work")).text(self.wrong.as_deref().unwrap_or("")).dismissible(&mut shown).show(ui);
            });
            if !shown {
                self.wrong = None;
            }
        }
        if self.welcomes {
            return self.welcome(ui);
        }
        let foot = 34.0;
        let below = if self.below == Below::Nothing { 0.0 } else { (0.28 * all.height()).clamp(90.0, 200.0) };
        let mut rest = rect(all.min.x, all.min.y, all.width(), all.height() - foot - below);
        ui.at(id.with("foot"), rect(all.min.x, all.max.y - foot, all.width(), foot), |ui| self.foot(ui));
        if below > 0.0 {
            let r = rect(all.min.x, rest.max.y, all.width(), below);
            ui.at(id.with("below"), r, |ui| ui.clipped(r, |ui| self.panel(ui)));
        }
        if self.tab == 1 {
            let spots = std::mem::take(&mut self.mistakes);
            let check = ui.at(id.with("code"), rest, |ui| self.code.show(ui, &mut self.work.project, &spots)).inner;
            self.mistakes = spots;
            if check {
                self.start_app(true);
            }
            return;
        }
        if self.work.project.program.is_some() {
            ui.at(id.with("taken"), rest, |ui| {
                let text = "The whole program is written by you, so the design is no longer used. Going back to it throws your version away.";
                if alovira::kit::empty(ui, icons::CODE, tr("You write this app yourself"), tr(text), Some(tr("Back to the design…"))) {
                    self.code.asks = Some(false);
                }
            });
            return;
        }
        if self.tour.is_some() {
            let height = if all.width() < 900.0 { 96.0 } else { 76.0 };
            ui.at(id.with("tour"), rect(rest.min.x + 8.0, rest.min.y + 6.0, rest.width() - 16.0, height), |ui| self.guide(ui));
            rest.min.y += height + 8.0;
        }
        let small = all.width() < 1000.0;
        let (left, right) = (if small { 56.0 } else { 208.0 }, if small { 290.0 } else { 330.0 });
        let edge = ui.surface.separator();
        let l = rect(rest.min.x, rest.min.y, left, rest.height());
        ui.at(id.with("left"), l, |ui| {
            Scroll::vertical().id("palette").show(ui, |ui| ui.padded(if small { 8.0 } else { 12.0 }, |ui| self.palette(ui, small)));
        });
        let r = rect(rest.max.x - right, rest.min.y, right, rest.height());
        ui.at(id.with("right"), r, |ui| {
            Scroll::vertical()
                .id(("side", self.side, self.chosen.first().copied()))
                .show(ui, |ui| ui.padded(Insets { left: 14.0, top: 10.0, right: 16.0, bottom: 16.0 }, |ui| self.side(ui)));
        });
        let middle = rect(l.max.x, rest.min.y, rest.width() - left - right, rest.height());
        let ground = if ui.ctx.theme.dark { Color::BLACK.alpha(0.22) } else { Color::BLACK.alpha(0.05) };
        ui.painter().fill(middle, 0.0, ground);
        ui.painter().line(vec2(middle.max.x, rest.min.y), vec2(middle.max.x, rest.max.y), 1.0, edge);
        ui.at(id.with("pages"), rect(middle.min.x + 10.0, middle.min.y + 6.0, middle.width() - 20.0, 36.0), |ui| self.pages(ui));
        let sheet = rect(middle.min.x, middle.min.y + 44.0, middle.width(), middle.height() - 44.0);
        ui.at(id.with("sheet"), sheet, |ui| {
            if self.canvas.show(ui, &mut self.work, self.page, &mut self.chosen, self.thai) {
                (self.side, self.event) = (1, 0);
            }
        });
        let is_empty = self.work.project.pages.get(self.page).is_some_and(|p| p.parts.is_empty());
        if is_empty && !self.canvas.is_busy() {
            ui.at(id.with("hint"), sheet, |ui| ui.reachable(false, canvas::hint));
        }
    }

    fn question(&mut self, ui: &mut Ui) {
        let answers = [tr("Cancel"), tr("Don't save"), tr("Save")];
        let asked = self.asks;
        match ui.alert(&mut self.asks, tr("Save this project?"), tr("Your changes are lost otherwise."), &answers) {
            Some(2) => self.save(ui.ctx, false),
            Some(1) => {
                if let Some(a) = self.after.take() {
                    self.go_on(ui.ctx, a);
                }
            }
            Some(_) => self.after = None,
            None if asked && !self.asks => self.after = None,
            None => {}
        }
    }
}

/// A row with a place and what is wrong there. Returns whether it was clicked.
fn line(ui: &mut Ui, key: usize, place: &str, text: &str) -> bool {
    let width = ui.available_width();
    let (small, body) = (ui.ctx.theme.caption(), ui.ctx.theme.body());
    let at = ui.layout_text(place, &small, Some(width - 34.0));
    let what = ui.layout_text(text.trim(), &body, Some(width - 34.0));
    let id = ui.name(("line", key));
    let r = ui.allocate_response(id, vec2(width, at.size.y + what.size.y + 8.0), Sense::Click);
    ui.focusable(&r);
    let s = ui.surface;
    if r.hovered {
        ui.painter().fill(r.rect, Corners::Round(8.0), s.fill());
        ui.ctx.set_cursor(Cursor::Hand);
    }
    let danger = ui.ctx.theme.danger;
    ui.painter().icon(vec2(r.rect.min.x + 14.0, r.rect.center().y), 16.0, icons::WARNING, danger);
    ui.painter().text(r.rect.min + vec2(30.0, 4.0), &what, s.text());
    ui.painter().text(r.rect.min + vec2(30.0, 4.0 + what.size.y), &at, s.secondary());
    ui.focus_ring(id, r.rect, Corners::Round(8.0));
    r.clicked
}

impl Program for Studio {
    fn header(&mut self, ui: &mut Ui) {
        self.bar(ui);
    }

    fn system_event(&mut self, ctx: &mut Context, e: &abi::Event) -> bool {
        if e.kind == abi::ev::KEY_DOWN && e.code == F5 && !self.welcomes && self.is_free() {
            if self.is_running() {
                self.stop()
            } else {
                self.start_app(false)
            }
            ctx.request_repaint();
            return true;
        }
        false
    }

    fn close_requested(&mut self, _ctx: &mut Context) -> bool {
        if self.work.is_changed() && !self.welcomes {
            (self.after, self.asks) = (Some(After::Close), true);
            return false;
        }
        self.rescue.end();
        true
    }

    fn ui(&mut self, ui: &mut Ui) {
        self.thai = alovira::is_thai();
        self.keys(ui);
        self.follow(ui.ctx);
        self.hear();
        self.show(ui);
        self.make_dialog(ui);
        self.code.question(ui, &mut self.work.project, &self.made);
        self.question(ui);
    }
}

fn log(s: &str) {
    rt::log(&format!("appstudio: {s}"));
}

pub fn main() {
    let args = rt::args();
    let all: Vec<&str> = args.iter().map(|a| a.as_ref()).collect();
    if let Some(code) = cli::run(&all) {
        std::process::exit(code);
    }
    alovira::add_words(include_str!("th.txt"));
    log("ready");
    let mut s = Studio::new();
    if let Some(path) = all.first() {
        s.load(path);
    }
    App::new("App Studio").size(1200.0, 760.0).run_program(s);
}

#[cfg(test)]
mod tests {
    use alovira::TextEngine;
    use alovira::context::Viewport;
    use alovira::input::Event;

    use super::*;
    use crate::{formula, model, steps, words};

    /// The studio in a window that nobody sees.
    fn frame(ctx: &mut Context, s: &mut Studio, time: &mut f64, events: impl IntoIterator<Item = Event>) {
        *time += 1.0 / 60.0;
        let view = Viewport { size: vec2(1200.0, 760.0), pixels_per_point: 1.0 };
        ctx.run(view, *time, events, |ctx| alovira::run(ctx, |ui| s.ui(ui)));
    }

    #[test]
    fn keys_work_on_a_part_after_a_click_on_it() {
        let mut project = Project::default();
        let mut part = model::Part::new(model::Kind::List, "rows".into());
        (part.x, part.y, part.w, part.h) = (40, 40, 200, 160);
        project.pages[0].parts = vec![part];
        let mut s = Studio::new();
        s.start(project, None);
        let (mut ctx, mut time) =
            (Context::new(TextEngine::from_fonts([include_bytes!("../../../../ochre-os/assets/fonts/NotoSans-Regular.ttf").to_vec()])), 0.0);
        for _ in 0..4 {
            frame(&mut ctx, &mut s, &mut time, []);
        }
        let at = s.canvas.on_screen(vec2(140.0, 120.0));
        for e in [Event::PointerMoved(at), Event::PointerDown, Event::PointerUp] {
            frame(&mut ctx, &mut s, &mut time, [e]);
        }
        assert_eq!(s.chosen, [0]);
        frame(&mut ctx, &mut s, &mut time, [Event::Key(Key::Right)]);
        assert_eq!(s.work.project.pages[0].parts[0].x, 40 + GRID);
        frame(&mut ctx, &mut s, &mut time, [Event::Key(Key::Delete)]);
        assert!(s.work.project.pages[0].parts.is_empty());
    }

    #[test]
    fn everything_that_is_explained_has_thai_words() {
        let system = include_str!("../../../../ochre-os/assets/lang/th.txt");
        let known: std::collections::HashSet<&str> =
            include_str!("th.txt").lines().chain(system.lines()).filter_map(|l| l.split_once(" = ").filter(|t| !t.1.is_empty())).map(|t| t.0).collect();
        let mut all: Vec<&str> = words::HELP.iter().map(|w| w.2).chain(formula::FUNCTIONS.iter().map(|f| f.4)).collect();
        for w in steps::What::ALL {
            all.extend([w.group(), w.says(), w.inside(), w.other()]);
            all.extend(w.hints());
        }
        all.extend(model::Kind::ALL.iter().map(|k| k.title()));
        all.extend(model::LOOKS);
        all.extend(steps::SOUNDS);
        let events = model::Kind::ALL.iter().filter(|k| **k != model::Kind::Menu).flat_map(|k| model::Part::new(*k, "a".into()).events());
        let all = all.into_iter().map(str::to_owned).chain(events);
        let missing: Vec<String> = all.filter(|t| !t.is_empty() && !known.contains(t.as_str())).collect();
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
