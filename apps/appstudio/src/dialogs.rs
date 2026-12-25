//! The first screen, the short tour, and the window that makes an app file.

use alovira::prelude::*;
use alovira::{FileDialog, icons};

use crate::look::{both, number_of};
use crate::model::{Kind, Project, SQUARES};
use crate::{After, Studio, file, icon, make};

/// What the window for making an app shows.
#[derive(Default)]
pub struct Maker {
    pub open: bool,
    page: usize,
    /// The color to draw the icon with; none takes a square away.
    ink: Option<u32>,
    /// What was made, or why not.
    done: Option<Result<String, String>>,
    images: Images,
}

/// Pictures of icons, made anew when they change.
#[derive(Default)]
pub struct Images(Vec<(crate::model::Icon, ImageId)>);

impl Images {
    fn get(&mut self, ctx: &mut Context, i: &crate::model::Icon) -> Option<ImageId> {
        if let Some((_, id)) = self.0.iter().find(|o| o.0 == *i) {
            return Some(*id);
        }
        if self.0.len() > 60 {
            self.0.drain(..).for_each(|o| ctx.remove_image(o.1));
        }
        let id = ctx.add_image(icon::SIDE as u32, icon::SIDE as u32, icon::draw(i))?;
        self.0.push((i.clone(), id));
        Some(id)
    }
}

/// A title, what to do, and whether it is done.
type TourStep = (&'static str, &'static str, fn(&Studio) -> bool);

const TOUR: [TourStep; 5] = [
    ("Put a button on the page", "Drag “Button” from the left to the window in the middle. Move it where you like it; lines help you to place it.", |s| {
        s.work.project.parts().any(|p| p.kind == Kind::Button)
    }),
    ("Say what is on it", "Click the button. On the right, under “Look”, write a text for it in English, and in Thai if you want.", |s| {
        let usual = crate::model::Part::new(Kind::Button, String::new()).text;
        s.work.project.parts().any(|p| p.kind == Kind::Button && p.text != usual)
    }),
    ("Say what happens", "Open “What happens” on the right, press “Add a step”, and take “Show the message …”. Then write the message.", |s| {
        s.work.project.parts().any(|p| p.kind == Kind::Button && p.events.iter().any(|e| !e.is_empty()))
    }),
    ("Try it", "Press “Run” at the top, or F5. Your app opens in a window of its own. Close it, or press “Stop”.", |s| s.has_run),
    (
        "Make it an app",
        "“Make an app” gives your app a name and an icon, and writes one file. A double click on it installs the app, here or on another computer with Ochre OS.",
        |s| matches!(s.maker.done, Some(Ok(_))),
    ),
];

impl Studio {
    /// What there is before a project is open.
    pub fn welcome(&mut self, ui: &mut Ui) {
        let mut open = None;
        let page = |ui: &mut Ui| {
            ui.spacing = 16.0;
            ui.heading(tr("Make an app"));
            ui.secondary(tr("Draw the window of your app, say what happens in it, and run it at once. No need to know a programming language, and all of BASIC is there if you do."));
            ui.row(|ui| {
                if ui.add(Button::new(tr("An empty app")).icon(icons::PLUS).prominent()).clicked {
                    self.start(Project::default(), None);
                }
                if ui.add(Button::new(tr("The first steps")).icon(icons::GRADUATION_CAP)).tooltip(ui, tr("A tour in five short steps")).clicked {
                    self.start(Project::default(), None);
                    self.tour = Some(0);
                }
                if ui.add(Button::new(tr("Open…")).icon(icons::FOLDER_OPEN)).clicked {
                    self.begin(ui.ctx, After::Open);
                }
            });
            for (i, l) in std::mem::take(&mut self.lost).into_iter().enumerate() {
                let text = tr("App Studio ended before this was saved. It is all still here.");
                let mut stays = true;
                let title = format!("{}: {}", tr("Not saved"), l.project.title.shown(self.thai));
                let back = ui.keyed(("lost", i), |ui| Banner::warning(title).text(text).action(tr("Bring it back")).dismissible(&mut stays).show(ui)).inner;
                match () {
                    () if back => self.bring_back(l),
                    () if stays => self.lost.push(l),
                    () => l.forget(),
                }
            }
            if !self.recent.is_empty() {
                ui.space(4.0);
                ui.strong(tr("Your projects"));
                let recent = std::mem::take(&mut self.recent);
                ui.column(ui.available_width(), |ui| {
                    ui.spacing = 0.0;
                    for path in recent.iter().take(8) {
                        let name = path.rsplit('/').next().unwrap_or(path).trim_end_matches(&format!(".{}", file::ENDING)).to_owned();
                        if (notepad::parts::Row { icon: Some(icons::DOCUMENT), title: &name, ..Default::default() }).show(ui, path).clicked {
                            open = Some(path.clone());
                        }
                    }
                });
                self.recent = recent;
            }
            ui.space(4.0);
            ui.strong(tr("Examples to look at and to change"));
            let columns = if ui.available_width() > 520.0 { 3 } else { 2 };
            let all = std::mem::take(&mut self.examples);
            for row in all.chunks(columns) {
                ui.grid(columns, 12.0, |ui, i| {
                    if let Some(p) = row.get(i)
                        && self.example(ui, p)
                    {
                        self.start(p.clone(), None);
                    }
                });
            }
            self.examples = all;
        };
        Scroll::vertical().id("welcome").show(ui, |ui| ui.padded(24.0, |ui| ui.centered(760.0, page)));
        if let Some(path) = open {
            self.load(&path);
        }
    }

    fn example(&mut self, ui: &mut Ui, p: &Project) -> bool {
        let id = ui.name(&p.name);
        let r = ui.allocate_response(id, vec2(ui.available_width(), 128.0), Sense::Click);
        ui.focusable(&r);
        let (s, corners) = (ui.surface, Corners::Round(14.0));
        ui.painter().fill(r.rect, corners, if r.hovered { s.strong_fill() } else { s.fill() });
        let at = r.rect.min + vec2(12.0, 12.0);
        if let Some(i) = self.maker.images.get(ui.ctx, &p.icon) {
            ui.painter().image(rect(at.x, at.y, 36.0, 36.0), 0.0, i);
        }
        let width = r.rect.width() - 24.0;
        let strong = TextStyle::new(ui.ctx.theme.body_size).weight(Weight::Semibold).max_lines(1);
        let title = ui.layout_text(p.title.shown(self.thai), &strong, Some(width));
        ui.painter().text(at + vec2(0.0, 44.0), &title, s.text());
        let small = ui.ctx.theme.caption().max_lines(2);
        let about = ui.layout_text(p.summary.shown(self.thai), &small, Some(width));
        ui.painter().text(at + vec2(0.0, 46.0 + title.size.y), &about, s.secondary());
        ui.focus_ring(id, r.rect, corners);
        if r.hovered {
            ui.ctx.set_cursor(Cursor::Hand);
        }
        r.clicked
    }

    /// The strip that tells a newcomer what to do. Returns nothing; it has its room already.
    pub fn guide(&mut self, ui: &mut Ui) {
        let Some(at) = self.tour else { return };
        let Some((title, text, is_done)) = TOUR.get(at) else { return self.tour = None };
        let done = is_done(self);
        let accent = ui.ctx.theme.accent;
        let area = ui.area();
        ui.painter().fill(area, Corners::Round(14.0), accent.alpha(0.12));
        ui.padded(Insets { left: 14.0, top: 10.0, right: 10.0, bottom: 10.0 }, |ui| {
            ui.spacing = 4.0;
            ui.row(|ui| {
                ui.add(Badge::new(format!("{} / {}", at + 1, TOUR.len())).tint(accent));
                ui.strong(tr(title));
                if done {
                    let r = ui.allocate(vec2(18.0, 18.0));
                    let ink = ui.ctx.theme.success;
                    ui.painter().icon(r.center(), 18.0, icons::CHECK, ink);
                }
                ui.row_right(|ui| {
                    if ui.add(Button::icon_only(icons::CLOSE).plain().small()).tooltip(ui, tr("End the tour")).clicked {
                        self.tour = None;
                    }
                    let last = at + 1 == TOUR.len();
                    let next = Button::new(tr(if last { "Finish" } else { "Next" })).small().id("next");
                    if ui.add(if done { next.prominent() } else { next }).clicked {
                        self.tour = (!last).then_some(at + 1);
                    }
                    if at > 0 && ui.add(Button::new(tr("Back")).small().plain()).clicked {
                        self.tour = Some(at - 1);
                    }
                });
            });
            ui.label(tr(text));
        });
    }

    /// Name, icon and file of the finished app, and how others get it.
    pub fn make_dialog(&mut self, ui: &mut Ui) {
        let mut open = self.maker.open;
        let room = ui.ctx.screen().height();
        let mut asked = false;
        ui.modal("make", &mut open, 480.0, |ui| {
            ui.row(|ui| {
                ui.subheading(tr("Make an app"));
                ui.row_right(|ui| ui.add(Button::icon_only(icons::CLOSE).plain()).tooltip(ui, tr("Close")).clicked.then(|| self.maker.open = false));
            });
            let width = ui.available_width();
            ui.add(Segmented::new(&mut self.maker.page, &[tr("About it"), tr("Icon"), tr("For others")]).width(width));
            Scroll::vertical().id(("make", self.maker.page)).height((room - 260.0).clamp(180.0, 380.0)).show(ui, |ui| {
                ui.padded(Insets { right: 12.0, bottom: 8.0, ..Insets::default() }, |ui| {
                    ui.spacing = 10.0;
                    match self.maker.page {
                        0 => self.about(ui),
                        1 => self.icon_page(ui),
                        _ => publishing(ui),
                    }
                });
            });
            match &self.maker.done {
                Some(Ok(path)) => {
                    let text = format!("{path}\n{}", tr("A double click on it installs the app, also on other computers with Ochre OS."));
                    Banner::success(tr("The app is made")).text(text).show(ui);
                }
                Some(Err(e)) => _ = Banner::error(tr("The app could not be made")).text(&**e).show(ui),
                None => {}
            }
            ui.row_right(|ui| {
                asked = ui.add(Button::new(tr("Make the app file…")).icon(icons::PACKAGE).prominent()).clicked;
            });
        });
        self.maker.open &= open;
        if asked {
            self.maker.done = None;
            // Whatever is wrong is told before a place is asked for.
            match make::package(&self.work.project, self.work.folder()) {
                Ok(_) => {
                    let p = &self.work.project;
                    let ask = FileDialog::save("app").title(tr("Make the app file…")).kind(tr("Apps"), &["oapp"]).starts_in("/home/Documents");
                    ui.ctx.choose_files(ask.file_name(format!("{}-{}.oapp", p.name, p.version)));
                }
                Err(e) => self.maker.done = Some(Err(e)),
            }
        }
        if let Some(path) = ui.ctx.chosen_files("app").and_then(|f| f.into_iter().next()) {
            let mut path = path.to_string_lossy().into_owned();
            if !path.ends_with(".oapp") {
                path.push_str(".oapp");
            }
            let made = make::package(&self.work.project, self.work.folder()).and_then(|data| file::save(&path, &data));
            self.maker.done = Some(made.map(|()| path));
        }
    }

    fn about(&mut self, ui: &mut Ui) {
        let p = &mut self.work.project;
        let width = ui.available_width();
        let fits = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        ui.grid(2, 12.0, |ui, i| {
            let width = ui.available_width();
            ui.spacing = 3.0;
            if i == 0 {
                ui.caption(tr("Name of the program"));
                let error = if make::is_name(&p.name) { "" } else { tr("Small letters, digits and -, and first a letter") };
                ui.add(TextField::new("my-app", &mut p.name).accept(fits).max_length(32).width(width).error(error));
            } else {
                ui.caption(tr("Version"));
                let error = if pkg::Version::parse(&p.version).is_ok() { "" } else { tr("Numbers with dots, such as 1.2") };
                ui.add(TextField::new("1.0", &mut p.version).max_length(20).width(width).error(error));
            }
        });
        both(ui, "Title of the app", &mut p.title, 60);
        both(ui, "What it is for, in one line", &mut p.summary, 100);
        ui.caption(tr("Category"));
        let names: Vec<&str> = pkg::CATEGORIES.iter().map(|c| tr(category(c))).collect();
        let mut now = pkg::CATEGORIES.iter().position(|c| *c == p.category).unwrap_or(usize::MAX);
        if ComboBox::new(tr("Category"), &mut now, &names).hint(tr("Search")).empty(tr("Nothing found")).width(width).show(ui) {
            p.category = pkg::CATEGORIES[now.min(pkg::CATEGORIES.len() - 1)].into();
        }
    }

    fn icon_page(&mut self, ui: &mut Ui) {
        let mut own = usize::from(self.work.project.icon.squares.is_some());
        let picture = self.maker.images.get(ui.ctx, &self.work.project.icon);
        let i = &mut self.work.project.icon;
        ui.row(|ui| {
            ui.spacing = 14.0;
            if let Some(image) = picture {
                ui.image(image, vec2(72.0, 72.0), 0.0);
            }
            if ui.add(Segmented::new(&mut own, &[tr("Choose a sign"), tr("Draw it")]).fit()).changed {
                i.squares = (own == 1).then(|| vec![None; SQUARES * SQUARES]);
            }
        });
        ui.caption(tr("Ground"));
        colors(ui, "ground", &mut i.ground);
        let Some(squares) = &mut i.squares else {
            ui.caption(tr("Sign"));
            colors(ui, "ink", &mut i.ink);
            for (r, row) in icon::SIGNS.chunks(7).enumerate() {
                ui.grid(7, 6.0, |ui, c| {
                    let Some((name, sign)) = row.get(c) else { return };
                    let n = r * 7 + c;
                    let width = ui.available_width();
                    let id = ui.name(name);
                    let hit = ui.allocate_response(id, vec2(width, 38.0), Sense::Click);
                    ui.focusable(&hit);
                    let (s, corners) = (ui.surface, Corners::Round(9.0));
                    ui.painter().fill(hit.rect, corners, if i.sign == n || hit.hovered { s.strong_fill() } else { s.fill() });
                    if i.sign == n {
                        let accent = ui.ctx.theme.accent;
                        ui.painter().stroke(hit.rect, corners, 2.0, accent);
                    }
                    ui.painter().icon(hit.rect.center(), 22.0, *sign, s.text());
                    ui.focus_ring(id, hit.rect, corners);
                    if hit.clicked {
                        i.sign = n;
                    }
                });
            }
            return;
        };
        ui.caption(tr("Draw with this colour"));
        let mut ink = self.maker.ink.unwrap_or(0xff_ffff);
        ui.row(|ui| {
            let mut rubs = self.maker.ink == Some(u32::MAX);
            if rubs {
                ink = 0xff_ffff;
            }
            ui.chip(tr("Rub out"), &mut rubs);
            if ui.add(Button::new(tr("Clear all")).small()).clicked {
                squares.fill(None);
            }
            if rubs != (self.maker.ink == Some(u32::MAX)) {
                self.maker.ink = rubs.then_some(u32::MAX);
            }
        });
        let before = ink;
        colors(ui, "draw", &mut ink);
        if ink != before {
            self.maker.ink = Some(ink);
        }
        let side = (ui.available_width().min(288.0) / SQUARES as f32).floor();
        let id = ui.name("squares");
        let r = ui.allocate_response(id, Vec2::splat(side * SQUARES as f32), Sense::Drag);
        ui.painter().fill(r.rect, Corners::Round(8.0), Color::hex(i.ground));
        let line = Color::hex(i.ground).contrasting().alpha(0.18);
        for n in 1..SQUARES {
            let d = n as f32 * side;
            ui.painter().line(r.rect.min + vec2(d, 0.0), vec2(r.rect.min.x + d, r.rect.max.y), 1.0, line);
            ui.painter().line(r.rect.min + vec2(0.0, d), vec2(r.rect.max.x, r.rect.min.y + d), 1.0, line);
        }
        for (n, c) in squares.iter().enumerate() {
            if let Some(c) = c {
                let at = r.rect.min + vec2((n % SQUARES) as f32, (n / SQUARES) as f32) * side;
                ui.painter().fill(rect(at.x, at.y, side, side), 0.0, Color::hex(*c));
            }
        }
        if let Some(p) = r.pointer.filter(|p| r.held && r.rect.contains(*p)) {
            let at = (p - r.rect.min) / side;
            let n = (at.y as usize).min(SQUARES - 1) * SQUARES + (at.x as usize).min(SQUARES - 1);
            squares[n] = if self.maker.ink == Some(u32::MAX) { None } else { Some(ink) };
        }
    }
}

/// The usual colors, and any other one.
fn colors(ui: &mut Ui, key: &str, now: &mut u32) {
    ui.keyed(key, |ui| {
        ui.row(|ui| {
            ui.spacing = 6.0;
            for c in icon::COLORS {
                let id = ui.name(c);
                let r = ui.allocate_response(id, vec2(24.0, 24.0), Sense::Click);
                ui.focusable(&r);
                let edge = if *now == c { ui.surface.text() } else { ui.surface.separator() };
                ui.painter().fill(r.rect, Corners::Capsule, Color::hex(c));
                ui.painter().stroke(r.rect, Corners::Capsule, if *now == c { 2.5 } else { 1.0 }, edge);
                ui.focus_ring(id, r.rect, Corners::Capsule);
                if r.clicked {
                    *now = c;
                }
            }
            let mut c = Color::hex(*now);
            if ui.add(ColorPicker::new(tr("Another colour"), &mut c).hex_field()).changed {
                *now = number_of(c);
            }
        });
    });
}

/// How the app gets into the App Store, as in `CONTRIBUTING.md` of the registry.
fn publishing(ui: &mut Ui) {
    ui.label(tr("Anybody with Ochre OS can use your app file: send it, or put it on a USB stick. To have it in the App Store, for everyone:"));
    for (i, (title, text)) in [
        ("Put it on GitHub", "Make a public repository with a licence. Put your project file in it, so that others can see how the app is made."),
        ("Make a release", "Its tag is the version, such as v1.0. Add the .oapp file from here to it, with the name it was given: name-version.oapp."),
        ("Tell the store", "In github.com/thirawat27/ochre-registry add the file sources/NAME.txt with one line, your-name/your-repository, and open a pull request. The web site can do all of that."),
        ("Wait for the answer", "A bot looks at the app and says what is not right yet. Once somebody has merged it, the App Store has your app."),
        ("A new version", "Change the version here, make the file again, and make another release. The store finds it within six hours."),
    ]
    .iter()
    .enumerate()
    {
        ui.row(|ui| {
            ui.add(Badge::new((i + 1).to_string()).tint(ui.ctx.theme.accent));
            ui.strong(tr(title));
        });
        ui.padded(Insets { left: 34.0, ..Insets::default() }, |ui| ui.secondary(tr(text)));
    }
    ui.caption(tr("A version is for good: to repair one, publish the next. The name of an app belongs to whoever was first."));
}

fn category(c: &str) -> &'static str {
    match c {
        "development" => "Development",
        "education" => "Education",
        "games" => "Games",
        "graphics" => "Graphics",
        "office" => "Office",
        "utilities" => "Utilities",
        _ => "Other",
    }
}

impl Maker {
    /// Opens it where it tells how others get the app.
    pub fn for_others(&mut self) {
        (self.open, self.page) = (true, 2);
    }
}
