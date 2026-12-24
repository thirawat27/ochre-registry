//! Habits: what one wants to do every day or some days a week, with a tick for each time. They are
//! kept in `/home/.habits`.
//!
//! From a terminal: `habits --list`, `habits --add NAME [TIMES A WEEK]`,
//! `habits --tick NUMBER [DAYS AGO]`.

mod habit;

use std::time::Duration;

use abi::ev;
use alovira::access::{AccessNode, Role};
use alovira::prelude::*;
use alovira::{Key, icons, kit};
use notepad::parts::tool;
use notes::keep::{Kept, day_text, today};

use habit::{COLORS, FILE, Habit, MAX_HABITS, MAX_NAME, Streak, monday};

const ROW: f32 = 58.0;
/// The most width that the days of a week take.
const DAY: f32 = 40.0;

fn log(s: &str) {
    rt::log(&format!("habits: {s}"));
}

fn keep() -> Kept<Vec<Habit>> {
    Kept::new("habits", FILE, habit::read, |all| habit::write(all))
}

struct Form {
    /// The habit that is changed, if it is not a new one.
    old: Option<usize>,
    name: String,
    color: usize,
    goal: usize,
    fresh: bool,
}

struct Habits {
    kept: Kept<Vec<Habit>>,
    /// The habit whose year is shown, or all together.
    picked: Option<usize>,
    /// The Monday of the week that is shown.
    week: i64,
    year: i32,
    form: Option<Form>,
}

#[derive(Clone, Copy)]
enum Act {
    Pick(usize),
    Tick(usize, i64),
    Edit(usize),
    Move(usize, isize),
    Remove(usize),
}

impl Habits {
    fn new() -> Self {
        let kept = keep();
        log(&format!("ready with {} habits", kept.now.len()));
        Self { kept, picked: None, week: monday(today().days()), year: today().year(), form: None }
    }

    fn change(&mut self, how: impl FnOnce(&mut Vec<Habit>)) {
        let mut all = self.kept.now.clone();
        how(&mut all);
        self.kept.change(all);
        self.after();
    }

    fn after(&mut self) {
        self.picked = self.picked.filter(|i| *i < self.kept.now.len());
    }

    fn act(&mut self, ui: &mut Ui, a: Act) {
        match a {
            Act::Pick(i) => self.picked = if self.picked == Some(i) { None } else { Some(i) },
            Act::Tick(i, day) if day <= today().days() => {
                self.change(|all| all[i].toggle(day));
                if self.kept.now[i].done.contains(&day) {
                    log(&format!("ticked {}", self.kept.now[i].name));
                }
            }
            Act::Tick(..) => {}
            Act::Edit(i) => {
                let h = &self.kept.now[i];
                self.form = Some(Form { old: Some(i), name: h.name.clone(), color: h.color, goal: usize::from(h.goal), fresh: true });
            }
            Act::Move(i, by) => {
                let to = i.saturating_add_signed(by).min(self.kept.now.len() - 1);
                self.change(|all| all.swap(i, to));
                self.picked = self.picked.map(|p| {
                    if p == i {
                        to
                    } else if p == to {
                        i
                    } else {
                        p
                    }
                });
            }
            Act::Remove(i) => {
                self.change(|all| _ = all.remove(i));
                self.picked = None;
                ui.toast(tr("Removed. Ctrl+Z brings it back."));
            }
        }
        ui.ctx.request_repaint();
    }

    fn add(&mut self) {
        if self.kept.now.len() < MAX_HABITS && self.form.is_none() {
            // A color that is not there yet.
            let color = (0..COLORS).find(|c| self.kept.now.iter().all(|h| h.color != *c)).unwrap_or(self.kept.now.len() % COLORS);
            self.form = Some(Form { old: None, name: String::new(), color, goal: 7, fresh: true });
        }
    }

    fn keys(&mut self, ui: &mut Ui) {
        if !ui.ctx.has_keyboard() || self.form.is_some() || self.kept.is_broken() {
            return;
        }
        if ui.ctx.input.take_shortcut('n') {
            self.add();
        }
        if ui.ctx.input.take_shortcut('z') && self.kept.undo() {
            self.after();
        }
        if self.picked.is_some() && ui.ctx.take_escape() {
            self.picked = None;
        }
        let used = ui.ctx.focus().is_some();
        let count = self.kept.now.len();
        if count == 0 || used {
            return;
        }
        for (key, by) in [(Key::Down, 1), (Key::Up, -1)] {
            if ui.ctx.input.take_key(key) {
                self.picked = Some(self.picked.map_or(0, |i| i.saturating_add_signed(by).min(count - 1)));
            }
        }
        for (key, by) in [(Key::Left, -7), (Key::Right, 7)] {
            if ui.ctx.input.take_key(key) {
                self.show_week(self.week + by);
            }
        }
        if let Some(i) = self.picked {
            if ui.ctx.input.take_key(Key::Space) {
                self.act(ui, Act::Tick(i, today().days()));
            }
            if ui.ctx.input.take_key(Key::Delete) {
                self.act(ui, Act::Remove(i));
            }
            if ui.ctx.input.take_shortcut('e') {
                self.act(ui, Act::Edit(i));
            }
        }
    }

    fn show_week(&mut self, week: i64) {
        self.week = week.clamp(0, monday(today().days()));
    }

    /// The names of the days, with the buttons to go to another week.
    fn week_bar(&mut self, ui: &mut Ui, wide: f32) {
        let names = ui.ctx.theme.words.calendar;
        let now = today().days();
        let r = ui.allocate(vec2(ui.available_width(), 42.0));
        let left = rect(r.min.x, r.min.y, r.width() - 7.0 * wide - 8.0, r.height());
        let mut to = None;
        ui.at(ui.id().with("week"), left, |ui| {
            ui.spacing = 4.0;
            ui.row(|ui| {
                if ui.add(Button::icon_only(icons::CHEVRON_LEFT).plain().small()).tooltip(ui, tr("Week before")).clicked {
                    to = Some(self.week - 7);
                }
                let on = self.week < monday(now);
                if ui.enabled(on, |ui| ui.add(Button::icon_only(icons::CHEVRON_RIGHT).plain().small()).tooltip(ui, tr("Next week")).clicked) {
                    to = Some(self.week + 7);
                }
                let first = Date::from_days(self.week);
                let text = if on { day_text(&names, first) } else { tr("This week").to_owned() };
                let l = ui.layout_text(&text, &ui.ctx.theme.body().weight(Weight::Semibold).max_lines(1), Some(ui.available_width().max(20.0)));
                let r = ui.allocate(l.size);
                let ink = ui.surface.text();
                ui.painter().text(r.min, &l, ink);
            });
        });
        if let Some(to) = to {
            self.show_week(to);
            ui.ctx.request_repaint();
        }
        let s = ui.surface;
        let accent = ui.ctx.theme.accent;
        for k in 0..7 {
            let day = self.week + k;
            let c = vec2(r.max.x - 8.0 - (6 - k) as f32 * wide - 0.5 * wide, r.min.y);
            let is_today = day == now;
            let ink = if is_today { accent.lerp(s.text(), 0.2) } else { s.secondary() };
            let weight = if is_today { Weight::Bold } else { Weight::Regular };
            for (y, text) in [(0.0, names.weekdays[k as usize].to_owned()), (18.0, Date::from_days(day).day().to_string())] {
                let l = ui.layout_text(&text, &ui.ctx.theme.caption().weight(weight), None);
                ui.painter().text(vec2(c.x - 0.5 * l.size.x, c.y + y), &l, ink);
            }
        }
    }

    fn row(&self, ui: &mut Ui, i: usize, wide: f32) -> Option<Act> {
        let h = &self.kept.now[i];
        let now = today().days();
        let mut act = None;
        let r = ui.allocate_response(ui.id().with(("habit", i)), vec2(ui.available_width(), ROW), Sense::Press);
        ui.focusable(&r);
        let content = ui.ctx.theme.content();
        let (dark, color) = (ui.ctx.theme.dark, color(&ui.ctx.theme, h.color));
        let chosen = self.picked == Some(i);
        ui.on_surface(content, |ui| {
            let s = ui.surface;
            let corners = Corners::Smooth(14.0);
            let card = r.rect.shrink(1.0);
            ui.painter().fill(card, corners, if dark { Color::hex(0x2b2b31) } else { Color::WHITE });
            let (edge, width) = if chosen { (color, 2.0) } else { (s.separator(), 1.0) };
            ui.painter().stroke(card, corners, width, edge);
            ui.focus_ring(r.id, card, corners);
            let days = card.max.x - 7.0 - 7.0 * wide;
            ui.painter().fill(rect(card.min.x + 12.0, card.center().y - 14.0, 5.0, 28.0), Corners::Round(2.5), color);
            let x = card.min.x + 28.0;
            let room = (days - x - 6.0).max(20.0);
            let name = ui.layout_text(&h.name, &ui.ctx.theme.body().weight(Weight::Semibold).max_lines(1), Some(room));
            let small = ui.layout_text(&streak_text(h, h.streak(now), true), &ui.ctx.theme.caption().max_lines(1), Some(room));
            let top = card.center().y - 0.5 * (name.size.y + small.size.y);
            ui.painter().text(vec2(x, top), &name, s.text());
            ui.painter().text(vec2(x, top + name.size.y), &small, s.secondary());
            for k in 0..7 {
                let day = self.week + k;
                let place = Rect::from_center_size(vec2(days + (k as f32 + 0.5) * wide, card.center().y), Vec2::splat(wide.min(44.0) - 4.0));
                let id = ui.id().with(("day", i, k));
                let hit = ui.interact(id, place, if day <= now { Sense::Click } else { Sense::Hover });
                tick(ui, id, place, color, (h.done.contains(&day), day > now, day == now, hit.hovered && day <= now));
                let names = ui.ctx.theme.words.calendar;
                ui.describe(|| {
                    AccessNode::new(id, Role::CheckBox, place, format!("{} {}", h.name, day_text(&names, Date::from_days(day)))).selected(h.done.contains(&day))
                });
                if hit.clicked {
                    act = Some(Act::Tick(i, day));
                }
            }
        });
        if r.clicked && act.is_none() {
            act = Some(Act::Pick(i));
        }
        r.context_menu(ui, |ui| {
            let last = self.kept.now.len() - 1;
            let items = [
                (icons::PENCIL, "Edit…", Act::Edit(i), true),
                (icons::ARROW_UP, "Move up", Act::Move(i, -1), i > 0),
                (icons::ARROW_DOWN, "Move down", Act::Move(i, 1), i < last),
            ];
            for (icon, name, what, on) in items {
                if ui.enabled(on, |ui| ui.add(MenuItem::new(tr(name)).icon(icon)).clicked) {
                    act = Some(what);
                }
            }
            if ui.add(MenuItem::new(tr("Remove")).icon(icons::TRASH).shortcut("Delete").destructive()).clicked {
                act = Some(Act::Remove(i));
            }
        });
        act
    }

    /// The year of a habit, or of all of them: a square for each day.
    fn year(&mut self, ui: &mut Ui, r: Rect) {
        let theme = &ui.ctx.theme;
        let (names, small, dark) = (theme.words.calendar, theme.caption(), theme.dark);
        let tint = self.picked.map_or(theme.accent, |i| color(theme, self.kept.now[i].color));
        let now = today();
        let days_of = |y: i32| Date::new(y, 1, 1).map_or(0, Date::days);
        let (first, end) = (days_of(self.year), days_of(self.year + 1));
        let all = &self.kept.now;
        let shown: Vec<&Habit> = self.picked.map_or(all.iter().collect(), |i| vec![&all[i]]);
        let times: usize = shown.iter().map(|h| h.done.range(first..end).count()).sum();
        let title = self.picked.map_or(tr("All habits").to_owned(), |i| all[i].name.clone());
        let mut detail = format!("{} {times}", tr("Times this year:"));
        if let [h] = shown[..] {
            let k = h.streak(now.days());
            detail = format!("{}  ·  {} {}  ·  {detail}", streak_text(h, k, false), tr("Longest:"), unit(h, k.best));
        }
        let (mut to, mut edit) = (self.year, false);
        ui.at(ui.id().with("yearbar"), rect(r.min.x, r.min.y, r.width(), 40.0), |ui| {
            ui.row(|ui| {
                let room = (ui.available_width() - 170.0).max(60.0);
                let (a, b) = (
                    ui.layout_text(&title, &ui.ctx.theme.body().weight(Weight::Bold).max_lines(1), Some(room)),
                    ui.layout_text(&detail, &small.max_lines(1), Some(room)),
                );
                let place = ui.allocate(vec2(room, a.size.y + b.size.y));
                let s = ui.surface;
                ui.painter().text(place.min, &a, s.text());
                ui.painter().text(place.min + vec2(0.0, a.size.y), &b, s.secondary());
                ui.row_right(|ui| {
                    ui.spacing = 2.0;
                    if ui.add(Button::icon_only(icons::CHEVRON_LEFT).plain().small().id("before")).tooltip(ui, tr("Year before")).clicked {
                        to -= 1;
                    }
                    ui.strong((self.year + names.year_offset).to_string());
                    if ui.enabled(self.year < now.year(), |ui| {
                        ui.add(Button::icon_only(icons::CHEVRON_RIGHT).plain().small().id("next")).tooltip(ui, tr("Next year")).clicked
                    }) {
                        to += 1;
                    }
                    if self.picked.is_some() && tool(ui, icons::PENCIL, tr("Edit (Ctrl+E)")) {
                        edit = true;
                    }
                });
            });
        });
        let start = monday(first);
        let weeks = ((end - 1 - start) / 7 + 1) as f32;
        let cell = (r.width() / weeks).min((r.height() - 64.0) / 7.0).min(20.0);
        let grid = Rect::from_min_size(vec2(r.center().x - 0.5 * cell * weeks, r.min.y + 62.0), vec2(cell * weeks, 7.0 * cell));
        let s = ui.surface;
        let mut last = f32::MIN;
        for m in 1..=12u8 {
            let x = grid.min.x + cell * ((Date::new(self.year, m, 1).map_or(0, Date::days) - start) / 7) as f32;
            let l = ui.layout_text(names.short_months[usize::from(m) - 1], &small, None);
            if x > last && x + l.size.x <= r.max.x {
                ui.painter().text(vec2(x, grid.min.y - 18.0), &l, s.secondary());
                last = x + l.size.x + 4.0;
            }
        }
        let hit = ui.interact(ui.id().with("year"), grid, Sense::Press);
        let over = hit
            .pointer
            .filter(|_| hit.hovered)
            .map(|p| (p - grid.min) / cell)
            .map(|p| start + 7 * p.x as i64 + (p.y as i64).min(6))
            .filter(|d| (first..end).contains(d));
        let gap = (0.14 * cell).clamp(1.0, 2.5);
        for d in first..end {
            let at = vec2(((d - start) / 7) as f32, ((d - start) % 7) as f32) * cell;
            let place = Rect::from_min_size(grid.min + at, Vec2::splat(cell)).shrink(0.5 * gap);
            let done = shown.iter().filter(|h| h.done.contains(&d)).count();
            let ground = s.text().alpha(if d > now.days() { 0.035 } else { 0.09 });
            let fill = if done == 0 {
                ground
            } else {
                let part = done as f32 / shown.len() as f32;
                tint.alpha(if dark { 0.35 } else { 0.3 } + 0.65 * part)
            };
            let corners = Corners::Round(0.22 * cell);
            ui.painter().fill(place, corners, fill);
            if d == now.days() || over == Some(d) {
                ui.painter().stroke(place.expand(0.5), corners, 1.5, s.text().alpha(0.7));
            }
        }
        if let Some(d) = over {
            hit.tooltip(ui, &format!("{}  {}", names.weekdays[usize::from(Date::from_days(d).weekday())], day_text(&names, Date::from_days(d))));
            if let Some(i) = self.picked.filter(|_| hit.clicked) {
                self.act(ui, Act::Tick(i, d));
            } else if hit.clicked {
                // The whole week of a day can be ticked above.
                self.show_week(monday(d));
                ui.ctx.request_repaint();
            }
        }
        if to != self.year {
            self.year = to.max(1970);
            ui.ctx.request_repaint();
        }
        if let Some(i) = self.picked.filter(|_| edit) {
            self.act(ui, Act::Edit(i));
        }
    }

    fn editor(&mut self, ui: &mut Ui) {
        let Some(mut f) = self.form.take() else { return };
        let (mut open, mut save, mut cancel, mut remove) = (true, false, false, false);
        ui.modal("habit", &mut open, 380.0, |ui| {
            ui.heading(if f.old.is_some() { tr("Habit") } else { tr("New habit") });
            let width = ui.available_width();
            let r = ui.add(TextField::new(tr("What do you want to do?"), &mut f.name).width(width).max_length(MAX_NAME));
            if std::mem::take(&mut f.fresh) {
                ui.ctx.set_focus(Some(r.id));
            }
            save = r.submitted(ui);
            ui.space(4.0);
            ui.caption(tr("Days a week"));
            let mut goal = f.goal - 1;
            ui.add(Segmented::new(&mut goal, &["1", "2", "3", "4", "5", "6", "7"]).width(width));
            f.goal = goal + 1;
            ui.space(4.0);
            ui.caption(tr("Color"));
            let r = ui.allocate(vec2(width, 34.0));
            for c in 0..COLORS {
                let place = Rect::from_center_size(vec2(r.min.x + 17.0 + 42.0 * c as f32, r.center().y), Vec2::splat(28.0));
                let hit = ui.interact(ui.id().with(("color", c)), place, Sense::Click);
                let ink = color(&ui.ctx.theme, c);
                ui.painter().fill(place, Corners::Round(14.0), ink);
                if f.color == c {
                    ui.painter().stroke(place.expand(3.0), Corners::Round(17.0), 2.0, ink);
                    ui.painter().icon(place.center(), 16.0, icons::CHECK, Color::WHITE);
                }
                if hit.clicked {
                    f.color = c;
                    ui.ctx.request_repaint();
                }
            }
            ui.space(8.0);
            ui.row(|ui| {
                if f.old.is_some() {
                    remove = ui.add(Button::new(tr("Remove")).icon(icons::TRASH)).clicked;
                }
                ui.row_right(|ui| {
                    cancel = ui.add(Button::new(tr("Cancel"))).clicked;
                    save |= ui.enabled(!f.name.trim().is_empty(), |ui| ui.add(Button::new(tr("Save")).prominent()).clicked);
                });
            });
        });
        if let Some(i) = f.old.filter(|_| remove) {
            return self.act(ui, Act::Remove(i));
        }
        if cancel || !open {
            return ui.ctx.request_repaint();
        }
        if !save || f.name.trim().is_empty() {
            self.form = Some(f);
            return;
        }
        let new = Habit::new(&f.name, f.color, f.goal as u8);
        self.change(|all| match f.old {
            Some(i) => all[i] = Habit { done: std::mem::take(&mut all[i].done), ..new },
            None => all.push(new),
        });
        ui.ctx.request_repaint();
    }
}

/// Eight colors that stay the same when the accent color changes.
fn color(theme: &Theme, i: usize) -> Color {
    const ALL: [u32; COLORS] = [0x2f9e6e, 0x3f7fd6, 0xe08a1e, 0xd2496b, 0x8a5cc8, 0x1d9aa8, 0xc9562f, 0x7f8b2a];
    let c = Color::hex(ALL[i % COLORS]);
    if theme.dark { c.lerp(Color::WHITE, 0.16) } else { c }
}

/// A number with its unit: days for what is done every day, weeks for the rest.
fn unit(h: &Habit, n: usize) -> String {
    let name = match (h.is_daily(), n) {
        (true, 1) => tr("day"),
        (true, _) => tr("days"),
        (false, 1) => tr("week"),
        (false, _) => tr("weeks"),
    };
    format!("{n} {name}")
}

fn streak_text(h: &Habit, k: Streak, short: bool) -> String {
    let goal = if h.is_daily() { tr("Every day").to_owned() } else { format!("{} {}", h.goal, tr("days a week")) };
    match (k.now, short) {
        (0, _) => goal,
        (n, true) => format!("{} {}", unit(h, n), tr("in a row")),
        (n, false) => format!("{goal}  ·  {} {}", unit(h, n), tr("in a row")),
    }
}

/// The circle of a day.
fn tick(ui: &mut Ui, id: Id, r: Rect, color: Color, (done, later, today, over): (bool, bool, bool, bool)) {
    let to = f32::from(done);
    let t = if ui.ctx.theme.reduce_motion { to } else { ui.ctx.animate(id, to, Motion::BOUNCY) };
    let s = ui.surface;
    let circle = Rect::from_center_size(r.center(), Vec2::splat(r.width().min(32.0) - 4.0));
    let round = Corners::Round(0.5 * circle.width());
    ui.painter().fill(
        circle,
        round,
        s.text().alpha(if later {
            0.03
        } else if over {
            0.14
        } else {
            0.07
        }),
    );
    if today {
        ui.painter().stroke(circle, round, 1.5, color);
    }
    if t > 0.02 {
        let size = circle.width() * t.min(1.15);
        ui.painter().fill(Rect::from_center_size(circle.center(), Vec2::splat(size)), Corners::Round(0.5 * size), color);
        ui.painter().icon(circle.center(), 0.6 * size, icons::CHECK, Color::WHITE);
    }
}

impl Program for Habits {
    fn header(&mut self, ui: &mut Ui) {
        if self.kept.is_broken() || self.kept.now.is_empty() {
            return;
        }
        ui.row_right(|ui| {
            let new = Button::new(tr("New habit")).icon(icons::PLUS).prominent();
            if ui.add(new).tooltip(ui, "Ctrl+N").clicked {
                self.add();
            }
        });
    }

    fn ui(&mut self, ui: &mut Ui) {
        if self.kept.show_broken(ui) {
            return self.after();
        }
        self.keys(ui);
        // At midnight another day begins.
        ui.ctx.request_repaint_after(Duration::from_secs(86_400 - rt::time::local_secs() as u64 % 86_400));
        let mut all = ui.available();
        if self.kept.trouble().is_some() {
            let head = ui.at(ui.id().with("trouble"), all.shrink(12.0), |ui| self.kept.show_trouble(ui));
            all.min.y = head.rect.max.y;
            if head.inner {
                self.after();
            }
        }
        let id = ui.id();
        if self.kept.now.is_empty() {
            let text = tr("Drink water, read a page, go for a walk: add something small that you want to do often.");
            if ui.at(id.with("none"), all, |ui| kit::empty(ui, icons::CHECK, tr("No habits yet"), text, Some(tr("New habit")))).inner {
                self.add();
            }
            return self.editor(ui);
        }
        let side = if kit::is_narrow(ui) { 12.0 } else { 20.0 };
        let width = (all.width() - 2.0 * side).min(980.0);
        let left = all.center().x - 0.5 * width;
        let wide = DAY.min(0.6 * width / 7.0);
        let cell = (width / 54.0).min(20.0);
        let below = 64.0 + 7.0 * cell + 14.0;
        ui.at(id.with("bar"), rect(left, all.min.y + 8.0, width, 42.0), |ui| self.week_bar(ui, wide));
        let list = Rect::from_min_max(vec2(left, all.min.y + 52.0), vec2(left + width, all.max.y - below - 10.0));
        let mut act = None;
        ui.at(id.with("list"), list, |ui| {
            Scroll::vertical().id("habits").show(ui, |ui| {
                ui.spacing = 6.0;
                for i in 0..self.kept.now.len() {
                    act = self.row(ui, i, wide).or(act);
                }
            });
        });
        if let Some(a) = act {
            self.act(ui, a);
        }
        let line = rect(left, all.max.y - below - 6.0, width, 1.0);
        let edge = ui.surface.separator();
        ui.painter().fill(line, Corners::Sharp, edge);
        self.year(ui, rect(left, all.max.y - below, width, below - 14.0));
        self.editor(ui);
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
            println!("habits: {s}");
            log(&s);
            0
        }
        Some(Err(s)) => {
            println!("habits: refused: {s}");
            log(&format!("refused: {s}"));
            1
        }
        None => {
            println!("usage: habits [--list | --add NAME [TIMES A WEEK] | --tick NUMBER [DAYS AGO]]");
            2
        }
    }
}

fn answer(args: &[String]) -> Option<Result<String, String>> {
    let arg = |i: usize| args.get(i).map(String::as_str);
    let kind = arg(0).filter(|k| *k == "--list" || ["--add", "--tick"].contains(k) && args.len() > 1)?;
    let mut kept = keep();
    if kept.is_broken() {
        return Some(Err(format!("{FILE} is damaged")));
    }
    let now = today().days();
    let mut all = kept.now.clone();
    let said = match kind {
        "--list" => {
            for (i, h) in all.iter().enumerate() {
                println!("{}  {}  {}", i + 1, h.name, streak_text(h, h.streak(now), false));
            }
            return Some(Ok(format!("{} habits", all.len())));
        }
        "--add" => {
            let goal = match arg(2).map(str::parse) {
                None => 7,
                Some(Ok(g @ 1..=7)) => g,
                _ => return Some(Err("it can be done 1 to 7 days a week".into())),
            };
            let new = Habit::new(arg(1)?, all.len(), goal);
            if new.name.is_empty() || all.len() >= MAX_HABITS {
                return Some(Err("a habit needs a name, and there is room for 50".into()));
            }
            all.push(new);
            format!("added habit {}", all.len())
        }
        _ => {
            let n = arg(1).and_then(|s| s.parse::<usize>().ok()).and_then(|n| n.checked_sub(1));
            let ago = arg(2).map_or(Some(0), |s| s.parse::<i64>().ok()).filter(|a| (0..=now).contains(a));
            let (Some(h), Some(ago)) = (n.and_then(|n| all.get_mut(n)), ago) else { return Some(Err("there is no such habit or day".into())) };
            h.toggle(now - ago);
            let k = h.streak(now);
            format!("{} {}, {} in a row, longest {}", if h.done.contains(&(now - ago)) { "ticked" } else { "cleared" }, h.name, k.now, k.best)
        }
    };
    kept.change(all);
    Some(kept.trouble().map_or(Ok(said), |e| Err(e.to_owned())))
}

pub fn main() {
    alovira::add_words(include_str!("th.txt"));
    let args = rt::args();
    if !args.is_empty() {
        std::process::exit(command(&args));
    }
    App::new(tr("Habits")).size(780.0, 600.0).run_program(Habits::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_that_make_no_sense_say_how() {
        for line in ["", "--add", "--tick", "--what 1"] {
            let args: Vec<String> = line.split_whitespace().map(String::from).collect();
            assert_eq!(answer(&args), None, "{line}");
        }
    }

    #[test]
    fn streaks_are_told_in_the_right_unit() {
        let (daily, weekly) = (Habit::new("a", 0, 7), Habit::new("b", 0, 3));
        assert_eq!(streak_text(&daily, Streak { now: 1, best: 1 }, true), "1 day in a row");
        assert_eq!(streak_text(&daily, Streak { now: 5, best: 9 }, false), "Every day  ·  5 days in a row");
        assert_eq!(streak_text(&weekly, Streak { now: 2, best: 2 }, true), "2 weeks in a row");
        assert_eq!(streak_text(&weekly, Streak::default(), true), "3 days a week");
    }
}
