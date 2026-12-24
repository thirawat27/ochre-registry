//! The app as a program: what is made from the design, and what the user wrote.

use std::ops::Range;

use alovira::prelude::*;
use alovira::{Theme, icons};
use notepad::buffer::{Buffer, Pos, pos};
use notepad::view::View;

use crate::basic::{self, Made, Mistake, Sort, Spot};
use crate::model::Project;
use crate::words::{self, HELP};

pub struct Code {
    /// The user's own part, or all of it once that is taken over.
    own: Buffer,
    made: Buffer,
    own_view: View,
    made_view: View,
    /// 0 for what is made, 1 for the user's own.
    pub page: usize,
    search: String,
    /// The word that help is shown for, and whether the user looked for it there.
    word: Option<usize>,
    /// Asks before the design is given up, or the code.
    pub asks: Option<bool>,
}

fn colors(line: &str, t: &Theme) -> Vec<(Range<usize>, Color)> {
    let ink = |light: u32, dark: u32| Color::hex(if t.dark { dark } else { light });
    let of = |s: Sort| match s {
        Sort::Word => ink(0x7a_3ec8, 0xc6_a0ff),
        Sort::Window => ink(0x1a_66c2, 0x7c_b9ff),
        Sort::Text => ink(0x2c_7a3a, 0x8f_d694),
        Sort::Number => ink(0xb2_5a00, 0xf2_b56b),
        Sort::Note => ink(0x74_7883, 0x9a_9ea8),
    };
    basic::colors(line).into_iter().map(|(r, s)| (r, of(s))).collect()
}

fn view(read_only: bool) -> View {
    let mut v = View::default();
    (v.mono, v.numbers, v.wrap, v.read_only, v.size) = (true, true, false, read_only, 13.5);
    v.colors = Some(colors);
    v
}

impl Code {
    pub fn new(p: &Project) -> Self {
        let own = Buffer::new(p.program.as_ref().unwrap_or(&p.own));
        Self { own, made: Buffer::new(""), own_view: view(false), made_view: view(true), page: 0, search: String::new(), word: None, asks: None }
    }

    /// The design has changed, and the program with it.
    pub fn take(&mut self, made: &Made) {
        let caret = self.made.caret;
        self.made = Buffer::new(&made.text);
        let caret = self.made.fit(caret);
        self.made.go(caret, false);
    }

    /// Shows a line, for example one with a mistake.
    pub fn go(&mut self, spot: Spot, taken: bool) {
        let (page, line) = match spot {
            Spot::Own(l) => (1, l),
            Spot::Program(l) if taken => (1, l),
            Spot::Program(l) => (0, l),
            Spot::Steps(_) => return,
        };
        self.page = page;
        let (b, v) = if page == 1 { (&mut self.own, &mut self.own_view) } else { (&mut self.made, &mut self.made_view) };
        let at = b.fit(pos(line, 0));
        b.go(at, false);
        v.show_caret();
        v.take_focus();
    }

    /// Shows a procedure of the user, which is written first if there is none.
    pub fn go_to_sub(&mut self, name: &str, p: &mut Project) {
        if !basic::own_subs(&p.own).iter().any(|s| s.eq_ignore_ascii_case(name)) {
            if !p.own.is_empty() && !p.own.ends_with("\n\n") {
                p.own.push_str(if p.own.ends_with('\n') { "\n" } else { "\n\n" });
            }
            p.own.push_str(&format!("SUB {name}\n    \nEND SUB\n"));
            self.own = Buffer::new(&p.own);
        }
        let line = self.own.lines().iter().position(|l| {
            let mut w = l.split_whitespace();
            w.next().is_some_and(|s| s.eq_ignore_ascii_case("sub")) && w.next().is_some_and(|n| n.split('(').next().is_some_and(|n| n.eq_ignore_ascii_case(name)))
        });
        self.go(Spot::Own(line.map_or(0, |l| l + 1)), false);
    }

    /// The word at the caret of the text that is seen.
    fn at_caret(&self) -> Option<usize> {
        let b = if self.page == 1 { &self.own } else { &self.made };
        let word = basic::word_at(b.line(b.caret.line), b.caret.at);
        let found = words::help(word)?;
        HELP.iter().position(|h| h.0 == found.0)
    }

    /// Shows it. `mistakes` are lines of what is run. Returns whether it is to be checked.
    pub fn show(&mut self, ui: &mut Ui, p: &mut Project, mistakes: &[(Spot, Mistake)]) -> bool {
        let all = ui.area();
        let id = ui.id().with("code");
        let side = if all.width() >= 700.0 { 250.0 } else { 0.0 };
        let taken = p.program.is_some();
        if taken {
            self.page = 1;
        }
        let mut check = false;
        ui.at(id.with("top"), rect(all.min.x + 12.0, all.min.y + 6.0, all.width() - 24.0, 40.0), |ui| {
            ui.row(|ui| {
                ui.spacing = 8.0;
                if taken {
                    ui.add(Badge::new(tr("The whole program is yours")).tint(ui.ctx.theme.info));
                } else {
                    ui.add(Segmented::new(&mut self.page, &[tr("Made from the design"), tr("Your own code")]).fit());
                }
                ui.row_right(|ui| {
                    let label = tr(if taken { "Back to the design…" } else { "Take it over…" });
                    if ui.add(Button::new(label)).tooltip(ui, tr("Who writes the program: the design, or you")).clicked {
                        self.asks = Some(!taken);
                    }
                    check = ui.add(Button::new(tr("Check")).icon(icons::CHECK)).tooltip(ui, tr("Looks for mistakes without starting the app")).clicked;
                });
            });
        });
        let note = tr(match (taken, self.page) {
            (true, _) => "The design is no longer used. Whatever you write here is the app.",
            (_, 0) => "This is written anew whenever the design changes, so it cannot be changed here.",
            _ => "SUBs and FUNCTIONs that steps and other code can use. The design never touches them.",
        });
        let style = ui.ctx.theme.caption();
        let l = ui.layout_text(note, &style, Some(all.width() - side - 28.0));
        let ink = ui.surface.secondary();
        ui.painter().text(vec2(all.min.x + 14.0, all.min.y + 50.0), &l, ink);
        let top = all.min.y + 58.0 + l.size.y;
        let text = rect(all.min.x, top, all.width() - side, all.max.y - top);
        let marks: Vec<(Pos, Pos)> = mistakes
            .iter()
            .filter_map(|(spot, _)| match (*spot, self.page) {
                (Spot::Own(l), 1) => Some(l),
                (Spot::Program(l), n) if (n == 1) == taken => Some(l),
                _ => None,
            })
            .map(|l| {
                let b = if self.page == 1 { &self.own } else { &self.made };
                let l = l.min(b.lines().len() - 1);
                (pos(l, 0), pos(l, b.line(l).len()))
            })
            .collect();
        ui.at(id.with("text"), text, |ui| {
            ui.clipped(text, |ui| {
                if self.page == 0 {
                    self.made_view.show(ui, tr("The program"), &mut self.made, &marks);
                } else if self.own_view.show(ui, tr("Your own code"), &mut self.own, &marks).changed {
                    let t = self.own.text("\n");
                    if taken { p.program = Some(t) } else { p.own = t }
                }
                if self.page == 1 && self.own.is_empty() {
                    let l = ui.layout_text("SUB Hello\n    Dialog_Message \"Hello\"\nEND SUB", &TextStyle::new(13.5).monospace(), None);
                    let ink = ui.surface.tertiary();
                    ui.painter().text(vec2(text.min.x + 60.0, text.min.y + 40.0), &l, ink);
                }
            });
        });
        if side > 0.0 {
            let r = rect(all.max.x - side, top, side, all.max.y - top);
            ui.at(id.with("help"), r, |ui| ui.clipped(r, |ui| self.help(ui)));
        }
        check
    }

    fn help(&mut self, ui: &mut Ui) {
        if self.search.is_empty() {
            self.word = self.at_caret().or(self.word);
        }
        Scroll::vertical().id("help").show(ui, |ui| {
            ui.padded(12.0, |ui| {
                ui.spacing = 8.0;
                let width = ui.available_width();
                ui.add(TextField::new(tr("Find a word"), &mut self.search).search().width(width).max_length(40));
                let wanted = self.search.trim().to_lowercase();
                if wanted.is_empty() {
                    match self.word {
                        Some(i) => entry(ui, i),
                        None => _ = ui.caption(tr("Put the caret on a word to see what it does. Or look for one here.")),
                    }
                    return;
                }
                let of = |i: &usize| HELP[*i].0.to_lowercase().contains(&wanted) || tr(HELP[*i].2).to_lowercase().contains(&wanted);
                let mut found: Vec<usize> = (0..HELP.len()).filter(of).collect();
                found.sort_by_key(|i| !HELP[*i].0.to_lowercase().starts_with(&wanted));
                if found.is_empty() {
                    ui.caption(tr("Nothing found"));
                }
                for i in found.into_iter().take(30) {
                    entry(ui, i);
                    ui.separator();
                }
            });
        });
    }

    /// Asks before something is lost that cannot come back.
    pub fn question(&mut self, ui: &mut Ui, p: &mut Project, made: &Made) {
        let Some(over) = self.asks else { return };
        let mut open = true;
        let (title, text, button) = if over {
            (
                "Write the whole program yourself?",
                "You get all of it to change. But changes in the code do not come back into the design: windows and steps can no longer be changed by drawing. Going back to the design throws your version away.",
                "Take it over",
            )
        } else {
            ("Go back to the design?", "The program is made from the design again. What you changed in the whole program is lost.", "Back to the design")
        };
        let answer = ui.alert(&mut open, tr(title), tr(text), &[tr("Cancel"), tr(button)]);
        if answer == Some(1) {
            p.program = over.then(|| made.text.clone());
            *self = Self::new(p);
            self.take(made);
            self.page = usize::from(over);
        }
        if answer.is_some() || !open {
            self.asks = None;
        }
    }
}

fn entry(ui: &mut Ui, i: usize) {
    let (word, usage, about) = HELP[i];
    ui.keyed(("word", i), |ui| {
        ui.spacing = 4.0;
        ui.strong(word);
        let width = ui.available_width();
        let l = ui.layout_text(usage, &TextStyle::new(12.5).monospace(), Some(width));
        let r = ui.allocate(l.size);
        let ink = ui.surface.secondary();
        ui.painter().text(r.min, &l, ink);
        ui.label(tr(about));
    });
}
