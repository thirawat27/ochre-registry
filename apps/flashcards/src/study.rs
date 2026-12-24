//! Asking for the cards, one after the other.

use alovira::prelude::*;
use alovira::{Key, icons, kit};
use notepad::parts::tool;
use notepad::words;

use crate::deck::{Deck, GRADES, Grade};

/// A card that was not known comes back after so many others.
const LATER: usize = 4;

/// What the user said.
pub enum Said {
    Nothing,
    Grade(usize, Grade),
    /// Take the last grade back.
    Undo,
    Leave,
}

pub struct Study {
    /// The cards that are still to come.
    left: Vec<usize>,
    /// The states before each grade.
    before: Vec<Vec<usize>>,
    /// The answer is shown.
    open: bool,
    /// The back is asked for its front.
    turned: bool,
    /// All cards, without changing when they come back.
    pub free: bool,
    pub seen: usize,
}

impl Study {
    pub fn new(cards: Vec<usize>, free: bool) -> Self {
        Self { left: cards, before: Vec::new(), open: false, turned: false, free, seen: 0 }
    }

    pub fn is_over(&self) -> bool {
        self.left.is_empty()
    }

    /// Goes on to the next card. One that was not known comes again.
    pub fn next(&mut self, g: Grade) {
        if self.left.is_empty() {
            return;
        }
        self.before.push(self.left.clone());
        let card = self.left.remove(0);
        if g == Grade::Again {
            self.left.insert(LATER.min(self.left.len()), card);
        }
        (self.open, self.seen) = (false, self.seen + 1);
    }

    /// Back to the card before. Returns whether there was one.
    pub fn back(&mut self) -> bool {
        let Some(old) = self.before.pop() else { return false };
        (self.left, self.open, self.seen) = (old, true, self.seen - 1);
        true
    }

    pub fn header(&self, ui: &mut Ui) {
        // Forgotten cards make the way longer.
        let all = self.seen + self.left.len();
        ui.secondary(format!("{} / {all}", (self.seen + 1).min(all)));
    }

    pub fn show(&mut self, ui: &mut Ui, d: &Deck) -> Said {
        let mut said = self.keys(ui);
        let area = ui.area().shrink(if kit::is_narrow(ui) { 12.0 } else { 20.0 });
        let bar = rect(area.min.x, area.min.y, area.width(), 34.0);
        ui.at(ui.id().with("bar"), bar, |ui| {
            ui.row(|ui| {
                if tool(ui, icons::CHEVRON_LEFT, tr("End")) {
                    said = Said::Leave;
                }
                let all = (self.seen + self.left.len()).max(1);
                let width = ui.available_width() - 96.0;
                let r = ui.allocate(vec2(width, 34.0));
                let line = Rect::from_center_size(r.center(), vec2(width - 16.0, 6.0));
                let (ground, accent) = (ui.surface.strong_fill(), ui.ctx.theme.accent);
                ui.painter().fill(line, Corners::Round(3.0), ground);
                let part = line.width() * self.seen as f32 / all as f32;
                ui.painter().fill(Rect::from_min_size(line.min, vec2(part, 6.0)), Corners::Round(3.0), accent);
                if ui.enabled(!self.before.is_empty(), |ui| tool(ui, icons::UNDO, tr("Card before (Ctrl+Z)"))) {
                    said = Said::Undo;
                }
                if tool(ui, icons::SWAP, tr("Ask for the other side")) {
                    (self.turned, self.open) = (!self.turned, false);
                }
            });
        });
        let below = rect(area.min.x, area.max.y - 64.0, area.width(), 64.0);
        let room = Rect::from_min_max(vec2(area.min.x, bar.max.y + 14.0), vec2(area.max.x, below.min.y - 14.0));
        let Some(&i) = self.left.first().filter(|i| **i < d.cards.len()) else {
            let text = format!("{} {}", tr("Cards you went through:"), self.seen);
            if ui.at(ui.id().with("over"), room, |ui| kit::empty(ui, icons::TROPHY, tr("That is all for now!"), &text, Some(tr("Back to the deck")))).inner {
                said = Said::Leave;
            }
            return said;
        };
        let card = &d.cards[i];
        let (ask, reply) = if self.turned { (&card.back, &card.front) } else { (&card.front, &card.back) };
        let width = room.width().min(620.0);
        let place = Rect::from_center_size(room.center(), vec2(width, room.height().min(360.0)));
        let hit = ui.interact(ui.id().with(("card", self.seen)), place, Sense::Press);
        if hit.clicked && !self.open {
            self.open = true;
        }
        self.card(ui, place, ask, reply);
        ui.at(ui.id().with("below"), below, |ui| {
            if !self.open {
                let r = Rect::from_center_size(below.center(), vec2(below.width().min(300.0), 44.0));
                let b = Button::new(tr("Show the answer")).prominent().width(r.width());
                if ui.at(ui.id().with("show"), r, |ui| ui.add(b).tooltip(ui, tr("Space")).clicked).inner {
                    self.open = true;
                    ui.ctx.request_repaint();
                }
                return;
            }
            let wide = below.width().min(620.0);
            let each = (wide - 24.0) / 4.0;
            for (k, g) in GRADES.into_iter().enumerate() {
                let r = rect(below.center().x - 0.5 * wide + (each + 8.0) * k as f32, below.min.y, each, below.height());
                let time = if self.free { String::new() } else { wait(card.next(g)) };
                if grade(ui, r, k, g, &time) {
                    said = Said::Grade(i, g);
                }
            }
        });
        said
    }

    fn keys(&mut self, ui: &mut Ui) -> Said {
        if !ui.ctx.has_keyboard() {
            return Said::Nothing;
        }
        if ui.ctx.take_escape() {
            return Said::Leave;
        }
        if ui.ctx.input.take_shortcut('z') {
            return Said::Undo;
        }
        let next = ui.ctx.focus().is_none() && (ui.ctx.input.take_key(Key::Space) || ui.ctx.input.take_key(Key::Enter));
        let Some(&i) = self.left.first() else { return if next { Said::Leave } else { Said::Nothing } };
        if !self.open {
            self.open = next;
            return Said::Nothing;
        }
        // The digits, also on a Thai keyboard.
        const KEYS: [[char; 3]; 4] = [['1', 'ๅ', '๑'], ['2', '/', '๒'], ['3', '-', '๓'], ['4', 'ภ', '๔']];
        for (k, g) in KEYS.into_iter().zip(GRADES) {
            if k.into_iter().any(|c| ui.ctx.input.take_key(Key::Char(c))) {
                return Said::Grade(i, g);
            }
        }
        if next { Said::Grade(i, Grade::Good) } else { Said::Nothing }
    }

    fn card(&self, ui: &mut Ui, r: Rect, ask: &str, reply: &str) {
        let content = ui.ctx.theme.content();
        let paper = if ui.ctx.theme.dark { Color::hex(0x2b2b31) } else { Color::WHITE };
        let corners = Corners::Smooth(20.0);
        ui.on_surface(content, |ui| {
            let (ink, edge, accent) = (ui.surface.text(), ui.surface.separator(), ui.ctx.theme.accent);
            ui.painter().shadow(r.translate(vec2(0.0, 4.0)), corners, 22.0, Color::BLACK.alpha(0.16));
            ui.painter().fill(r, corners, paper);
            ui.painter().stroke(r, corners, 1.0, edge);
            // The question moves up when the answer comes.
            let id = ui.id().with(("open", self.seen, self.turned));
            let to = f32::from(self.open);
            let t = if ui.ctx.theme.reduce_motion { to } else { ui.ctx.animate(id, to, Motion::SMOOTH).clamp(0.0, 1.0) };
            let half = 0.5 * r.height();
            let upper = Rect::from_min_size(r.min, vec2(r.width(), r.height() - half * t));
            fitted(ui, upper.shrink(18.0), ask, 34.0, ink);
            if self.open {
                let line = rect(r.center().x - 0.35 * r.width(), r.center().y, 0.7 * r.width(), 1.0);
                ui.painter().fill(line, Corners::Sharp, edge.alpha(edge.a * t));
                let lower = Rect::from_min_max(vec2(r.min.x, r.center().y), r.max);
                fitted(ui, lower.shrink(18.0), reply, 34.0, accent.lerp(ink, 0.25).alpha(t));
            }
        });
    }
}

/// Text in the middle, as large as it fits.
fn fitted(ui: &mut Ui, r: Rect, text: &str, most: f32, color: Color) {
    let text = words::spaced(text);
    let mut size = most;
    loop {
        let l = ui.layout_text(&text, &TextStyle::new(size).weight(Weight::Semibold), Some(r.width()));
        if l.size.y <= r.height() && l.size.x <= r.width() + 0.5 || size <= 12.0 {
            return ui.painter().clipped(r).text_centered(r, &l, color, 1.0);
        }
        size *= 0.85;
    }
}

/// The time until a card comes back.
fn wait(days: u32) -> String {
    match days {
        0 => tr("soon").into(),
        1 => tr("1 day").into(),
        2..45 => format!("{days} {}", tr("days")),
        45..365 => format!("{} {}", (days + 15) / 30, tr("months")),
        _ => format!("{:.1} {}", days as f32 / 365.0, tr("years")),
    }
}

/// A button for a grade: its name, and when the card comes back.
fn grade(ui: &mut Ui, r: Rect, k: usize, g: Grade, time: &str) -> bool {
    let name = tr(["Again", "Hard", "Good", "Easy"][k]);
    let theme = &ui.ctx.theme;
    let color = match g {
        Grade::Again => theme.danger,
        Grade::Hard => theme.warning,
        Grade::Good => theme.success,
        Grade::Easy => theme.accent,
    };
    let id = ui.id().with(("grade", k));
    let hit = ui.interact(id, r, Sense::Click);
    let s = ui.surface;
    let corners = Corners::Smooth(14.0);
    let strength = if hit.held {
        0.42
    } else if hit.hovered {
        0.32
    } else {
        0.2
    };
    ui.painter().fill(r, corners, color.alpha(strength));
    ui.focus_ring(id, r, corners);
    let bold = ui.ctx.theme.body().weight(Weight::Bold).max_lines(1);
    let (title, small) =
        (ui.layout_text(name, &bold, Some(r.width() - 8.0)), ui.layout_text(time, &ui.ctx.theme.caption().max_lines(1), Some(r.width() - 8.0)));
    let high = title.size.y + if time.is_empty() { 0.0 } else { small.size.y };
    let top = r.center().y - 0.5 * high;
    ui.painter().text(vec2(r.center().x - 0.5 * title.size.x, top), &title, s.text());
    if !time.is_empty() {
        ui.painter().text(vec2(r.center().x - 0.5 * small.size.x, top + title.size.y), &small, s.secondary());
    }
    ui.describe(|| alovira::access::AccessNode::new(id, alovira::access::Role::Button, r, name));
    hit.tooltip(ui, &(k + 1).to_string()).clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_forgotten_card_comes_again() {
        let mut s = Study::new((0..8).collect(), false);
        s.next(Grade::Again);
        assert_eq!(s.left, [1, 2, 3, 4, 0, 5, 6, 7]);
        s.next(Grade::Good);
        assert_eq!((s.left.len(), s.seen), (7, 2));
        assert!(s.back() && s.back() && !s.back());
        assert_eq!((s.left.len(), s.seen, s.open), (8, 0, true));
        let mut last = Study::new(vec![3], false);
        last.next(Grade::Again);
        assert_eq!(last.left, [3], "the last one stays until it is known");
        last.next(Grade::Hard);
        assert!(last.is_over());
        last.next(Grade::Hard);
        assert_eq!(last.seen, 2, "nothing is left to grade");
    }

    #[test]
    fn times_are_short() {
        assert_eq!([0, 1, 9, 60, 730].map(wait), ["soon", "1 day", "9 days", "2 months", "2.0 years"]);
    }
}
