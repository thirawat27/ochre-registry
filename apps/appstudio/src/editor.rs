//! What happens in an app: a list of steps, each one a sentence. The one that is open shows what
//! can be changed in it.

use alovira::icons;
use alovira::prelude::*;

use crate::basic::{self, Made};
use crate::formula::{self, FUNCTIONS, quote, quoted};
use crate::model::{Kind, MAX_DEPTH, MAX_STEPS, Place, Project, Step, Type, ValueKind};
use crate::steps::{Field, SOUNDS, What, groups};

/// Where a step is: in the first or the second list of the one before it, and its number there.
pub type Path = Vec<(bool, usize)>;

#[derive(Default)]
pub struct Editor {
    open: Option<(Place, Path)>,
    /// Which fields of the open step are shown as formulas.
    formulas: Vec<bool>,
    clip: Vec<Step>,
    /// A procedure of the user's own code that is to be shown.
    pub shows: Option<String>,
    /// The field that something was put into, which gets the focus.
    writes: Option<usize>,
}

enum Act {
    Open(Path),
    Add(Path, bool, What),
    Paste(Path, bool),
    Move(Path, bool),
    Twice(Path),
    Copy(Path),
    Delete(Path),
}

fn list<'a>(all: &'a mut Vec<Step>, path: &[(bool, usize)], other: bool) -> Option<&'a mut Vec<Step>> {
    let Some(((_, i), rest)) = path.split_first() else { return Some(all) };
    let step = all.get_mut(*i)?;
    let next = rest.first().map_or(other, |r| r.0);
    list(if next { &mut step.other } else { &mut step.inside }, rest, other)
}

/// The list that a step is in, and its number there.
fn home<'a>(all: &'a mut Vec<Step>, path: &[(bool, usize)]) -> Option<(&'a mut Vec<Step>, usize)> {
    let ((other, i), before) = path.split_last()?;
    let l = list(all, before, *other)?;
    (*i < l.len()).then_some((l, *i))
}

/// How deep the steps in it go.
fn depth(s: &Step) -> usize {
    1 + s.inside.iter().chain(&s.other).map(depth).max().unwrap_or(0)
}

/// The words of a formula that is nothing but text: in English, and in Thai if it has that.
pub fn words(f: &str) -> Option<(String, String)> {
    let f = f.trim();
    let whole = |t: &str| Some(t).filter(|t| t.starts_with('"')).and_then(quoted).filter(|q| q.1 == t.len()).map(|q| q.0);
    if let Some(t) = whole(f) {
        return Some((t, String::new()));
    }
    let inside = f.strip_prefix("say(")?.strip_suffix(')')?.trim();
    let (en, end) = Some(inside).filter(|t| t.starts_with('"')).and_then(quoted)?;
    let rest = inside[end..].trim_start().strip_prefix(',')?.trim();
    Some((en, whole(rest)?))
}

pub fn from_words(en: &str, th: &str) -> String {
    if th.is_empty() { quote(en) } else { format!("say({}, {})", quote(en), quote(th)) }
}

/// What can be put into a formula, or changed: names and what they are.
fn places(p: &Project, changes: bool) -> Vec<(String, Type)> {
    let mut all: Vec<(String, Type)> = p
        .values
        .iter()
        .filter(|v| v.kind != ValueKind::List)
        .map(|v| (v.name.clone(), if v.kind == ValueKind::Number { Type::Number } else { Type::Text }))
        .collect();
    for part in p.parts() {
        all.extend(part.kind.properties().into_iter().filter(|x| x.2 || !changes).map(|x| (format!("{}.{}", part.name, x.0), x.1)));
    }
    all
}

/// The most of a field that a sentence shows.
const SHOWN: usize = 60;

fn short(text: &str) -> String {
    let mut t: String = text.chars().take(SHOWN).collect();
    if t.len() < text.len() {
        t.push('…');
    }
    t
}

/// The sentence of a step, with its fields in it.
pub fn sentence(s: &Step, thai: bool) -> String {
    let mut out = String::new();
    let mut rest = tr(s.what.says());
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let Some((n, after)) = after.split_once('}') else { break };
        let i: usize = n.parse().unwrap_or(0);
        let (text, kind) = (s.fields.get(i).map_or("", |f| f.trim()), s.what.fields().get(i));
        if text.is_empty() {
            out.push('…');
        } else if let Some((en, th)) = words(text).filter(|_| kind.is_some_and(|k| k.is_formula())) {
            let t = if (thai || en.is_empty()) && !th.is_empty() { th } else { en };
            out.push_str(&format!("“{}”", short(&t.replace('\n', "\\n"))));
        } else if kind == Some(&Field::Sound) {
            out.push_str(tr(text));
        } else {
            out.push_str(&short(text));
        }
        rest = after;
    }
    out + rest
}

/// The start of a name in the menu of steps.
fn menu_name(w: What) -> String {
    let mut t = tr(w.says()).to_owned();
    for i in 0..w.fields().len() {
        t = t.replace(&format!("{{{i}}}"), "…");
    }
    t
}

pub fn sign(w: What) -> Icon {
    match w.group() {
        "Values" => icons::PENCIL,
        "Decisions" if w.is_loop() => icons::REPEAT,
        "Decisions" => icons::SPLIT,
        "Messages" => icons::CHAT,
        "Pages" => icons::LAYERS,
        "Lists" => icons::LIST,
        "Files" => icons::DOCUMENT,
        "Internet" => icons::GLOBE,
        "Timers" => icons::TIMER,
        "Your own code" => icons::CODE,
        _ => icons::PLAY,
    }
}

fn tint(w: What) -> Color {
    Color::hex(match w.group() {
        "Values" => 0xd9_822b,
        "Decisions" => 0x5b_5bd6,
        "Messages" => 0x0f_9d9a,
        "Pages" => 0x2b_7bd9,
        "Lists" => 0x5b_9a3c,
        "Files" => 0x9a_6a3c,
        "Internet" => 0x2b_7bd9,
        "Timers" => 0xc8_323c,
        "Your own code" => 0x6b_7280,
        _ => 0xd6_457a,
    })
}

struct Shown<'a> {
    project: &'a Project,
    made: &'a Made,
    place: Place,
    thai: bool,
    total: usize,
}

impl Editor {
    pub fn close(&mut self) {
        self.open = None;
    }

    /// Opens a step, for example one with a mistake.
    pub fn open(&mut self, project: &Project, place: Place, path: Path) {
        let mut steps = project.steps(place).cloned().unwrap_or_default();
        let step = home(&mut steps, &path).map(|(l, i)| l[i].clone());
        self.formulas = step.map_or(Vec::new(), |s| {
            s.fields.iter().zip(s.what.fields()).map(|(f, k)| *k == Field::Number || if f.is_empty() { *k == Field::Any } else { words(f).is_none() }).collect()
        });
        self.open = Some((place, path));
    }

    /// Shows the steps of one place and changes them.
    pub fn show(&mut self, ui: &mut Ui, project: &mut Project, made: &Made, place: Place, thai: bool) {
        let Some(mut steps) = project.steps(place).cloned() else { return };
        let before = steps.clone();
        let mut act = None;
        let s = Shown { project, made, place, thai, total: project.count() };
        if self.open.as_ref().is_some_and(|o| o.0 != place) {
            self.open = None;
        }
        ui.keyed(("steps", place_key(place)), |ui| self.list(ui, &s, &mut steps, &Vec::new(), false, &mut act));
        match act {
            Some(Act::Open(path)) => {
                if self.open.as_ref().is_some_and(|o| o.1 == path) {
                    self.open = None;
                } else {
                    self.open(project, place, path);
                }
            }
            Some(Act::Add(parent, other, what)) => {
                let new = Step::new(what, what.usual());
                if let Some(l) = list(&mut steps, &parent, other) {
                    l.push(new);
                    let mut path = parent;
                    path.push((other, l.len() - 1));
                    if let Some(at) = project.steps_mut(place) {
                        at.clone_from(&steps);
                    }
                    self.open(project, place, path);
                }
            }
            Some(Act::Paste(parent, other)) => {
                if let Some(l) = list(&mut steps, &parent, other) {
                    l.extend(self.clip.iter().cloned());
                }
            }
            Some(Act::Move(mut path, down)) => {
                if let Some((l, i)) = home(&mut steps, &path) {
                    let to = if down { i + 1 } else { i.wrapping_sub(1) };
                    if to < l.len() {
                        l.swap(i, to);
                        if let Some(last) = path.last_mut() {
                            last.1 = to;
                        }
                        self.open = Some((place, path));
                    }
                }
            }
            Some(Act::Twice(path)) => {
                if let Some((l, i)) = home(&mut steps, &path) {
                    l.insert(i + 1, l[i].clone());
                }
            }
            Some(Act::Copy(path)) => {
                if let Some((l, i)) = home(&mut steps, &path) {
                    self.clip = vec![l[i].clone()];
                    ui.toast(tr("The step is copied. “Add a step” has it at the end."));
                }
            }
            Some(Act::Delete(path)) => {
                if let Some((l, i)) = home(&mut steps, &path) {
                    l.remove(i);
                    self.open = None;
                }
            }
            None => {}
        }
        if steps != before
            && let Some(at) = project.steps_mut(place)
        {
            *at = steps;
            ui.ctx.request_repaint();
        }
    }

    fn list(&mut self, ui: &mut Ui, s: &Shown, steps: &mut [Step], parent: &Path, other: bool, act: &mut Option<Act>) {
        ui.spacing = 6.0;
        for (i, step) in steps.iter_mut().enumerate() {
            let mut path = parent.clone();
            path.push((other, i));
            ui.keyed(i, |ui| self.step(ui, s, step, &path, act));
        }
        self.adding(ui, s, parent, other, act);
    }

    fn adding(&mut self, ui: &mut Ui, s: &Shown, parent: &Path, other: bool, act: &mut Option<Act>) {
        let room = s.total < MAX_STEPS && parent.len() < MAX_DEPTH;
        ui.enabled(room, |ui| {
            MenuButton::new(tr("Add a step")).icon(icons::PLUS).name(format!("add {parent:?} {other}")).menu_width(300.0).show(ui, |ui| {
                Scroll::vertical().id("steps").height(340.0).show(ui, |ui| {
                    ui.spacing = 0.0;
                    let fits = |c: &Step| parent.len() + depth(c) <= MAX_DEPTH;
                    if !self.clip.is_empty() && self.clip.iter().all(fits) && ui.add(MenuItem::new(tr("Paste the copied step")).icon(icons::PASTE)).clicked {
                        *act = Some(Act::Paste(parent.clone(), other));
                    }
                    for g in groups() {
                        ui.space(6.0);
                        ui.padded(Insets { left: 10.0, ..Insets::default() }, |ui| ui.caption(tr(g)));
                        for w in What::ALL.iter().filter(|w| w.group() == g) {
                            if ui.add(MenuItem::new(menu_name(*w)).icon(sign(*w))).clicked {
                                *act = Some(Act::Add(parent.clone(), other, *w));
                            }
                        }
                    }
                });
            });
        });
    }

    fn step(&mut self, ui: &mut Ui, s: &Shown, step: &mut Step, path: &Path, act: &mut Option<Act>) {
        let is_open = self.open.as_ref().is_some_and(|o| o.1 == *path);
        let wrong = s.made.problems.iter().any(|x| x.place == s.place && x.path == *path);
        let width = ui.available_width();
        let style = ui.ctx.theme.body();
        let text = sentence(step, s.thai);
        let l = ui.layout_text(&text, &style, Some((width - 46.0 - if wrong { 22.0 } else { 0.0 }).max(40.0)));
        let id = ui.name("step");
        let r = ui.allocate_response(id, vec2(width, l.size.y + 14.0), Sense::Click);
        ui.focusable(&r);
        let (surface, color, corners) = (ui.surface, tint(step.what), Corners::Round(9.0));
        ui.painter().fill(r.rect, corners, if is_open || r.hovered { surface.strong_fill() } else { surface.fill() });
        ui.painter().fill(rect(r.rect.min.x, r.rect.min.y + 5.0, 3.0, r.rect.height() - 10.0), Corners::Capsule, color);
        ui.painter().icon(vec2(r.rect.min.x + 20.0, r.rect.min.y + 17.0), 16.0, sign(step.what), color.lerp(Color::WHITE, 0.3 * surface.darkness));
        ui.painter().text(vec2(r.rect.min.x + 36.0, r.rect.min.y + 7.0), &l, surface.text());
        if wrong {
            let danger = ui.ctx.theme.danger;
            ui.painter().icon(vec2(r.rect.max.x - 16.0, r.rect.min.y + 17.0), 16.0, icons::WARNING, danger);
        }
        ui.focus_ring(id, r.rect, corners);
        if r.hovered {
            ui.ctx.set_cursor(Cursor::Hand);
        }
        if r.clicked {
            *act = Some(Act::Open(path.clone()));
        }
        r.context_menu(ui, |ui| self.item_menu(ui, path, act));
        if is_open {
            ui.padded(Insets { left: 10.0, top: 2.0, right: 0.0, bottom: 6.0 }, |ui| {
                ui.spacing = 8.0;
                self.fields(ui, s, step, path);
                ui.row(|ui| {
                    ui.spacing = 4.0;
                    let mut tool =
                        |icon: Icon, name: &str, on: bool| ui.enabled(on, |ui| ui.add(Button::icon_only(icon).plain()).tooltip(ui, tr(name)).clicked);
                    let i = path.last().map_or(0, |p| p.1);
                    if tool(icons::ARROW_UP, "Earlier", i > 0) {
                        *act = Some(Act::Move(path.clone(), false));
                    }
                    if tool(icons::ARROW_DOWN, "Later", true) {
                        *act = Some(Act::Move(path.clone(), true));
                    }
                    if tool(icons::COPY, "Copy", true) {
                        *act = Some(Act::Copy(path.clone()));
                    }
                    if tool(icons::PLUS, "Once more", true) {
                        *act = Some(Act::Twice(path.clone()));
                    }
                    if tool(icons::TRASH, "Delete", true) {
                        *act = Some(Act::Delete(path.clone()));
                    }
                });
            });
        }
        for (other, title, inside) in [(false, step.what.inside(), &mut step.inside), (true, step.what.other(), &mut step.other)] {
            // What need not be there is only offered while the step is open.
            let optional = other || matches!(step.what, What::Read | What::Write | What::Recall | What::Fetch | What::Pick | What::PickNew);
            if title.is_empty() || (optional && inside.is_empty() && !is_open) {
                continue;
            }
            ui.keyed(("inside", other), |ui| {
                ui.padded(Insets { left: 14.0, ..Insets::default() }, |ui| {
                    ui.spacing = 4.0;
                    ui.caption(tr(title));
                    self.list(ui, s, inside, path, other, act);
                    let r = ui.area();
                    let ink = ui.surface.separator();
                    let bottom = ui.available().min.y;
                    ui.painter().line(vec2(r.min.x - 8.0, r.min.y + 2.0), vec2(r.min.x - 8.0, bottom - 4.0), 2.0, ink);
                });
            });
        }
    }

    fn item_menu(&self, ui: &mut Ui, path: &Path, act: &mut Option<Act>) {
        for (icon, name, what) in [
            (icons::COPY, "Copy", Act::Copy(path.clone())),
            (icons::PLUS, "Once more", Act::Twice(path.clone())),
            (icons::ARROW_UP, "Earlier", Act::Move(path.clone(), false)),
            (icons::ARROW_DOWN, "Later", Act::Move(path.clone(), true)),
        ] {
            if ui.add(MenuItem::new(tr(name)).icon(icon)).clicked {
                *act = Some(what);
            }
        }
        if ui.add(MenuItem::new(tr("Delete")).icon(icons::TRASH).destructive()).clicked {
            *act = Some(Act::Delete(path.clone()));
        }
    }

    fn fields(&mut self, ui: &mut Ui, s: &Shown, step: &mut Step, path: &Path) {
        let what = step.what;
        self.formulas.resize(what.fields().len(), false);
        for (i, (kind, hint)) in what.fields().iter().zip(what.hints()).enumerate() {
            let problem = s.made.problems.iter().find(|x| x.place == s.place && x.path == *path && x.field == i);
            let error = problem.map_or(String::new(), |x| format!("{} {}", tr(x.wrong.text), x.wrong.word).trim().to_owned());
            let Some(text) = step.fields.get_mut(i) else { continue };
            ui.keyed(("field", i), |ui| {
                ui.spacing = 3.0;
                ui.caption(tr(hint));
                let names = match kind {
                    Field::Number | Field::Text | Field::Any => return self.formula(ui, s, text, i, Asked { kind: *kind, hint: tr(hint), error: &error }),
                    Field::Line => {
                        let width = ui.available_width();
                        ui.add(TextField::new(tr(hint), text).width(width).max_length(400));
                        return;
                    }
                    Field::Place => places(s.project, true).into_iter().map(|p| p.0).collect(),
                    Field::Page => s.project.pages.iter().map(|p| p.name.clone()).collect(),
                    Field::Timer => s.project.parts().filter(|p| p.kind == Kind::Timer).map(|p| p.name.clone()).collect(),
                    Field::List => lists(s.project),
                    Field::Sound => SOUNDS.iter().map(|s| (*s).to_owned()).collect(),
                    Field::Own => basic::own_subs(&s.project.own),
                };
                self.name(ui, text, &names, *kind, tr(hint));
                if !error.is_empty() && (!names.is_empty() || *kind == Field::Own) {
                    say_wrong(ui, &error);
                }
            });
        }
        if what.fields().contains(&Field::Place) && s.project.values.is_empty() {
            ui.caption(tr("To keep something in mind, add a value: click beside the parts, then “What the app remembers”."));
        }
    }

    /// One of some names.
    fn name(&mut self, ui: &mut Ui, text: &mut String, names: &[String], kind: Field, hint: &str) {
        let none = match kind {
            Field::Timer => "There is no timer yet. Take one from the left.",
            Field::List => "There is no list yet. Take one from the left.",
            Field::Place => "There is nothing to change yet.",
            _ => "",
        };
        let width = ui.available_width();
        if names.is_empty() && !none.is_empty() {
            ui.caption(tr(none));
        } else if !names.is_empty() {
            let shown: Vec<&str> = names.iter().map(|n| if kind == Field::Sound { tr(n) } else { n }).collect();
            let mut now = names.iter().position(|n| n.eq_ignore_ascii_case(text)).unwrap_or(usize::MAX);
            if ComboBox::new(hint, &mut now, &shown).hint(tr("Search")).empty(tr("Nothing found")).width(width).show(ui)
                && let Some(n) = names.get(now)
            {
                text.clone_from(n);
            }
        }
        if kind == Field::Own {
            ui.row(|ui| {
                let there = names.iter().any(|n| n.eq_ignore_ascii_case(text));
                if ui.add(Button::new(tr(if there { "Show it" } else { "Write a new one" })).icon(icons::CODE).small()).clicked {
                    if !there {
                        *text = (1..).map(|n| format!("MyStep{n}")).find(|n| !names.contains(n)).unwrap_or_default();
                    }
                    self.shows = Some(text.clone());
                }
            });
        }
    }

    /// The field with this number of the step: a formula, or for a text just its words.
    fn formula(&mut self, ui: &mut Ui, s: &Shown, text: &mut String, i: usize, asked: Asked) {
        let Asked { kind, hint, error } = asked;
        let width = ui.available_width();
        let simple = if text.trim().is_empty() { Some(Default::default()) } else { words(text) };
        let is_formula = kind == Field::Number || self.formulas[i] || simple.is_none();
        if is_formula {
            let r = ui.add(TextField::new(tr("A formula, such as price * 2"), text).name(hint).width(width).max_length(1000).error(error));
            if self.writes == Some(i) {
                self.writes = None;
                ui.ctx.set_focus(Some(r.id));
            }
        } else if let Some((mut en, mut th)) = simple {
            let was = (en.clone(), th.clone());
            ui.add(TextField::new(tr("Words in English"), &mut en).name(hint).width(width).max_length(1000).error(error));
            ui.add(TextField::new(tr("Words in Thai, if they differ"), &mut th).width(width).max_length(1000));
            if (&en, &th) != (&was.0, &was.1) {
                *text = from_words(&en, &th);
            }
        }
        ui.row(|ui| {
            if kind != Field::Number {
                let mut now = usize::from(is_formula);
                let can = !is_formula || words(text).is_some() || text.trim().is_empty();
                ui.enabled(can, |ui| ui.add(Segmented::new(&mut now, &[tr("Words"), tr("Formula")]).fit().scale(0.85)));
                self.formulas[i] = now == 1;
            }
            if is_formula {
                let mut new = None;
                MenuButton::new(tr("Insert")).chevron().menu_width(300.0).show(ui, |ui| insert_menu(ui, s.project, &mut new));
                if let Some(new) = new {
                    if !text.is_empty() && !text.ends_with([' ', '(']) {
                        text.push(' ');
                    }
                    text.push_str(&new);
                    self.writes = Some(i);
                }
            }
        });
    }
}

/// What a field of a step asks for.
struct Asked<'a> {
    kind: Field,
    hint: &'a str,
    error: &'a str,
}

/// What formulas are made of.
fn insert_menu(ui: &mut Ui, p: &Project, new: &mut Option<String>) {
    Scroll::vertical().id("insert").height(320.0).show(ui, |ui| {
        ui.spacing = 0.0;
        let title = |ui: &mut Ui, t: &str| {
            ui.space(6.0);
            ui.padded(Insets { left: 10.0, ..Insets::default() }, |ui| ui.caption(tr(t)));
        };
        let all = places(p, false);
        if !all.is_empty() {
            title(ui, "Values and parts");
        }
        for (name, _) in all {
            if ui.add(MenuItem::new(&*name)).clicked {
                *new = Some(name);
            }
        }
        let lists = lists(p);
        if !lists.is_empty() {
            title(ui, "Lists");
        }
        for name in lists {
            if ui.add(MenuItem::new(&*name)).clicked {
                *new = Some(name);
            }
        }
        title(ui, "Functions");
        for (_, _, _, usage, about) in FUNCTIONS {
            if ui.add(MenuItem::new(*usage)).tooltip(ui, tr(about)).clicked {
                *new = Some((*usage).to_owned());
            }
        }
        title(ui, "Signs");
        for (sign, about) in [
            ("&", "puts two texts together"),
            ("=", "the same"),
            ("<>", "not the same"),
            ("and", "both are true"),
            ("or", "one of them is true"),
            ("not", "turns yes into no"),
        ] {
            if ui.add(MenuItem::new(format!("{sign}   {}", tr(about)))).clicked {
                *new = Some(sign.to_owned());
            }
        }
    });
}

fn lists(p: &Project) -> Vec<String> {
    let own = p.values.iter().map(|v| &v.name).chain(p.parts().map(|p| &p.name));
    own.filter(|n| formula::list(n, p).is_some()).cloned().collect()
}

pub fn say_wrong(ui: &mut Ui, text: &str) {
    let width = ui.available_width();
    let l = ui.layout_text(text, &ui.ctx.theme.caption(), Some(width));
    let r = ui.allocate(l.size);
    let danger = ui.ctx.theme.danger;
    ui.painter().text(r.min, &l, danger);
}

fn place_key(p: Place) -> (usize, usize, usize, usize) {
    match p {
        Place::Starts => (0, 0, 0, 0),
        Place::Opens(p) => (1, p, 0, 0),
        Place::Event(p, i, e) => (2, p, i, e),
    }
}

/// Nothing happens here yet.
pub fn hint(ui: &mut Ui) {
    ui.caption(tr("Nothing yet. Add what is to happen, one step after the other."));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_told_from_formulas() {
        let two = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(words("\"Hello\""), two("Hello", ""));
        assert_eq!(words(" say(\"Hello, you\" , \"สวัสดี\") "), two("Hello, you", "สวัสดี"));
        for f in ["\"a\" & \"b\"", "say(\"a\", b)", "say(\"a\", \"b\") & \"c\"", "price", "", "\"open"] {
            assert_eq!(words(f), None, "{f}");
        }
        for (en, th) in [("a \"b\"\nc", ""), ("a", "ก"), ("", "ก"), ("", "")] {
            assert_eq!(words(&from_words(en, th)), two(en, th));
        }
    }

    #[test]
    fn a_path_leads_to_its_step() {
        let mut a = Step::new(What::If, &["yes"]);
        a.inside = vec![Step::new(What::Note, &["1"]), Step::new(What::Note, &["2"])];
        let mut b = Step::new(What::Ask, &["\"?\""]);
        b.other.push(Step::new(What::Note, &["3"]));
        a.other.push(b);
        let mut all = vec![Step::new(What::Close, &[]), a];
        let mut at = |path: &[(bool, usize)]| home(&mut all, path).map(|(l, i)| l[i].fields.concat());
        assert_eq!(at(&[(false, 1)]).as_deref(), Some("yes"));
        assert_eq!(at(&[(false, 1), (false, 1)]).as_deref(), Some("2"));
        assert_eq!(at(&[(false, 1), (true, 0), (true, 0)]).as_deref(), Some("3"));
        assert_eq!((at(&[(false, 1), (true, 0), (false, 0)]), at(&[(false, 9)]), at(&[])), (None, None, None));
        assert_eq!(list(&mut all, &[(false, 1)], true).unwrap().len(), 1);
        assert_eq!(depth(&all[1]), 3);
    }

    #[test]
    fn sentences_have_their_fields_in_them() {
        let s = Step::new(What::Set, &["total.text", "\"Hi\""]);
        assert_eq!(sentence(&s, false), "Set total.text to “Hi”");
        assert_eq!(sentence(&Step::new(What::Message, &["say(\"a\", \"ก\")"]), true), "Show the message “ก”");
        assert_eq!(sentence(&Step::new(What::Repeat, &[""]), false), "Repeat … times");
    }
}
