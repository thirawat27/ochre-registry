//! Solitaire: Klondike, with one or three cards at a time. The game stays when the window closes.
//!
//! From a terminal: `solitaire --deal 1|3 SEED` deals and checks a game, `solitaire --auto 1|3 SEED`
//! plays it by the hints.

mod cards;
mod game;
#[path = "../../chess/src/table.rs"]
mod table;

use std::time::Duration;

use alovira::prelude::*;
use alovira::{Key, icons};

use cards::TALL;
use game::{Card, Game, Hint, Place};
use table::{Act, Choice, Plate, Tool, Tools, Watch, now};

const BEST: &str = "/home/.solitaire-best";
const KEPT: &str = "/home/.solitaire";
/// Room between two piles, for a card of the width 1.
const GAP: f32 = 0.18;
/// How far the cards of a pile show under each other, for a card of the height 1.
const CLOSED: f32 = 0.1;
const OPEN: f32 = 0.2;
/// How many moves can be undone.
const UNDO: usize = 1000;

fn log(s: &str) {
    rt::log(&format!("solitaire: {s}"));
}

/// Where everything lies.
#[derive(Clone, Copy)]
struct Plan {
    corner: Vec2,
    /// A card.
    size: Vec2,
    bottom: f32,
}

impl Plan {
    fn new(room: Rect) -> Self {
        // As wide as the window allows, and low enough for a pile of usual length.
        let w = (room.width() / (7.0 + 6.0 * GAP)).min(room.height() / 3.9 / TALL).clamp(20.0, 190.0).floor();
        let all = w * (7.0 + 6.0 * GAP);
        Self { corner: vec2((room.center().x - 0.5 * all).round(), room.min.y), size: vec2(w, (w * TALL).round()), bottom: room.max.y }
    }

    fn column(&self, i: usize) -> f32 {
        self.corner.x + (i as f32 * self.size.x * (1.0 + GAP)).round()
    }

    /// The place itself, or the card at `depth` in a pile.
    fn at(&self, g: &Game, p: Place, depth: usize) -> Rect {
        let (x, y) = match p {
            Place::Stock => (self.column(0), self.corner.y),
            Place::Waste => (self.column(1) + depth as f32 * (0.28 * self.size.x).round(), self.corner.y),
            Place::Home(s) => (self.column(3 + s), self.corner.y),
            Place::Pile(i) => {
                let top = self.corner.y + (self.size.y * (1.0 + 0.16)).round();
                let pile = &g.piles[i];
                let steps = |n: usize| n.min(pile.hidden) as f32 * CLOSED + n.saturating_sub(pile.hidden) as f32 * OPEN;
                // A long pile moves together.
                let need = steps(pile.cards.len().saturating_sub(1)) * self.size.y;
                let have = self.bottom - top - self.size.y;
                let k = if need > have { (have / need).max(0.1) } else { 1.0 };
                (self.column(i), top + (steps(depth) * self.size.y * k).round())
            }
        };
        rect(x, y, self.size.x, self.size.y)
    }
}

/// A card and where it is on its way.
#[derive(Clone, Copy)]
struct Moving {
    /// In widths of a card, so that it is right in a window of any size.
    at: Vec2,
    /// 0 shows the back, 1 the face.
    turned: f32,
}

/// Cards that the pointer took.
struct Held {
    from: Place,
    count: usize,
    /// Where the pointer took hold, and the corner of the first card then.
    start: Vec2,
    corner: Vec2,
    moved: bool,
}

struct Solitaire {
    game: Game,
    past: Vec<Game>,
    shown: Option<[Moving; 52]>,
    held: Option<Held>,
    /// Cards that were clicked, or taken with the keyboard. The next click says where to.
    picked: Option<(Place, usize)>,
    cursor: Option<(Place, usize)>,
    hint: Option<(Hint, u64)>,
    watch: Watch,
    /// Seconds of the best game with one card and with three.
    best: Vec<Option<u64>>,
    won: bool,
    record: bool,
    /// When the next card goes home by itself.
    next: u64,
}

impl Solitaire {
    fn new() -> Self {
        let mut s = Self {
            game: Game::deal(table::seed(), 1),
            past: Vec::new(),
            shown: None,
            held: None,
            picked: None,
            cursor: None,
            hint: None,
            watch: Watch::default(),
            best: table::read_best(BEST, 2),
            won: false,
            record: false,
            next: 0,
        };
        let kept = std::fs::read_to_string(KEPT).unwrap_or_default();
        match kept.split_once('\n').and_then(|(ms, g)| Some((ms.trim().parse().ok()?, Game::parse(g)?))) {
            Some((ms, g)) if !g.is_won() => {
                (s.game, s.watch) = (g, Watch::after(ms));
                log("goes on with the kept game");
            }
            _ => log("new game"),
        }
        s
    }

    fn keep(&self) {
        // The game goes on without a file.
        _ = std::fs::write(KEPT, format!("{}\n{}", self.watch.read(now()), self.game.to_text()));
    }

    fn start(&mut self, draw: usize) {
        let begun = self.game.moves > 0 && !self.won;
        let old = std::mem::replace(&mut self.game, Game::deal(table::seed(), draw));
        self.past.clear();
        if begun {
            // A new game by mistake can be undone.
            self.past.push(old);
        }
        // The cards come from the stock.
        self.shown = None;
        (self.held, self.picked, self.cursor, self.hint, self.watch) = (None, None, None, None, Watch::default());
        (self.won, self.record) = (false, false);
        self.keep();
        log("new game");
    }

    fn remember(&mut self) {
        if self.past.len() == UNDO {
            self.past.remove(0);
        }
        self.past.push(self.game.clone());
    }

    fn undo(&mut self) {
        if let Some(old) = self.past.pop().filter(|_| !self.won) {
            // Undoing is a move too.
            let moves = self.game.moves + 1;
            self.game = Game { moves, ..old };
            (self.picked, self.held, self.hint) = (None, None, None);
            self.fix_cursor();
            self.keep();
        }
    }

    fn draw(&mut self) {
        let before = self.game.clone();
        if self.game.draw() {
            let after = std::mem::replace(&mut self.game, before);
            self.remember();
            self.game = after;
            self.changed();
        }
        self.picked = None;
    }

    fn play(&mut self, from: Place, count: usize, to: Place) -> bool {
        if !self.game.can_move(from, count, to) {
            return false;
        }
        self.remember();
        self.game.play(from, count, to);
        self.changed();
        true
    }

    fn changed(&mut self) {
        (self.picked, self.hint) = (None, None);
        self.watch.run(now());
        self.next = now() + 160;
        self.fix_cursor();
        if self.game.is_won() {
            self.won = true;
            self.watch.stop(now());
            let time = self.watch.read(now()) / 1000;
            let best = &mut self.best[usize::from(self.game.draw == 3)];
            self.record = best.is_none_or(|b| time < b);
            if self.record {
                *best = Some(time);
                table::write_best(BEST, &self.best);
            }
            log(&format!("won in {} moves", self.game.moves));
            alovira::sound::play("done");
        }
        self.keep();
    }

    /// The cards that the cursor is on may be gone.
    fn fix_cursor(&mut self) {
        if let Some((Place::Pile(i), n)) = &mut self.cursor {
            *n = (*n).min(self.game.piles[*i].open().len()).max(1);
        }
    }

    /// Two clicks send a card where it belongs.
    fn send(&mut self, from: Place, count: usize) {
        if let Some(to) = self.game.best_place(from, count) {
            self.play(from, count, to);
        }
        self.picked = None;
    }

    /// A click on a place, or Enter with the cursor on it.
    fn choose(&mut self, at: Place, count: usize) {
        if at == Place::Stock {
            return self.draw();
        }
        match self.picked.take() {
            Some((from, n)) if from != at => {
                if !self.play(from, n, at) {
                    self.pick(at, count);
                }
            }
            // The same cards again are put down, others of the pile are taken.
            Some((_, n)) if n == count => {}
            _ => self.pick(at, count),
        }
    }

    fn pick(&mut self, at: Place, count: usize) {
        self.picked = self.game.taken(at, count).map(|_| (at, count));
    }

    fn ask(&mut self, ui: &mut Ui) {
        match self.game.hint() {
            Some(h) => self.hint = Some((h, now())),
            None => ui.toast(tr("No useful move is left. Undo, or start a new game.")),
        }
    }

    fn act(&mut self, a: Act, ui: &mut Ui) {
        match a {
            Act::New => self.start(self.game.draw),
            Act::Undo => self.undo(),
            Act::Choose(_, k) => self.start([1, 3][k]),
            Act::Tool(_) => self.ask(ui),
        }
    }

    fn keys(&mut self, ui: &mut Ui) {
        if ui.ctx.has_keyboard() && ui.ctx.input.take_shortcut('z') {
            self.undo();
        }
        if self.picked.is_some() && ui.ctx.take_escape() {
            self.picked = None;
        }
        table::leave(ui);
        for k in table::keys(ui) {
            if let Some(d) = table::arrow(k) {
                self.go(d);
                continue;
            }
            match k {
                Key::Enter if self.won => self.start(self.game.draw),
                Key::Char('n') => self.start(self.game.draw),
                Key::Char('h') => self.ask(ui),
                Key::Char('f') => {
                    if let Some((at, n)) = self.cursor {
                        self.send(at, n);
                    }
                }
                Key::Space => self.draw(),
                Key::Enter => match self.cursor {
                    Some((at, n)) => self.choose(at, n),
                    None => self.cursor = Some((Place::Stock, 1)),
                },
                _ => {}
            }
        }
    }

    /// Moves the cursor: along the places, and up and down in a pile.
    fn go(&mut self, (dx, dy): (i32, i32)) {
        const TOP: [Place; 6] = [Place::Stock, Place::Waste, Place::Home(0), Place::Home(1), Place::Home(2), Place::Home(3)];
        let Some((at, n)) = self.cursor else {
            self.cursor = Some((Place::Stock, 1));
            return;
        };
        let step = |i: usize, len: i32| (i as i32 + dx).clamp(0, len - 1) as usize;
        self.cursor = Some(match at {
            Place::Pile(i) if dx != 0 => (Place::Pile(step(i, 7)), 1),
            Place::Pile(i) if dy > 0 => (at, n.saturating_sub(1).max(1).min(self.game.piles[i].open().len().max(1))),
            Place::Pile(i) if n < self.game.piles[i].open().len() => (at, n + 1),
            Place::Pile(i) => (TOP[i.saturating_sub(1).min(5)], 1),
            top => {
                let i = TOP.iter().position(|p| *p == top).unwrap_or(0);
                if dy > 0 { (Place::Pile(if i < 2 { i } else { i + 1 }), 1) } else { (TOP[step(i, 6)], 1) }
            }
        });
    }

    /// What lies under a point: the place, and how many cards from there to the end of a pile.
    fn under(&self, plan: &Plan, p: Vec2) -> Option<(Place, usize)> {
        let g = &self.game;
        let top = [Place::Stock, Place::Home(0), Place::Home(1), Place::Home(2), Place::Home(3)];
        if let Some(at) = top.into_iter().find(|&t| plan.at(g, t, 0).contains(p)) {
            return Some((at, 1));
        }
        if plan.at(g, Place::Waste, g.fan.saturating_sub(1)).contains(p) {
            return Some((Place::Waste, 1));
        }
        for i in 0..7 {
            let len = g.piles[i].cards.len();
            if let Some(d) = (0..len.max(1)).rev().find(|&d| plan.at(g, Place::Pile(i), d).contains(p)) {
                // A click on a back does nothing.
                return Some((Place::Pile(i), if d < g.piles[i].hidden { 0 } else { len.saturating_sub(d).max(1) }));
            }
        }
        None
    }

    fn pointer(&mut self, ui: &mut Ui, plan: &Plan, room: Rect) {
        let hit = ui.interact(ui.id().with("table"), room, Sense::Drag);
        let Some(p) = hit.pointer else { return };
        if self.won {
            return;
        }
        if hit.pressed {
            self.cursor = None;
            let Some((at, count)) = self.under(plan, p) else {
                self.picked = None;
                return;
            };
            if hit.double_clicked && at != Place::Stock {
                self.held = None;
                return self.send(at, count);
            }
            let depth = match at {
                Place::Pile(i) => self.game.piles[i].cards.len().saturating_sub(count),
                Place::Waste => self.game.fan.saturating_sub(1),
                _ => 0,
            };
            self.held = Some(Held { from: at, count, start: p, corner: plan.at(&self.game, at, depth).min, moved: false });
        }
        if let Some(h) = &mut self.held {
            let can = self.game.taken(h.from, h.count).is_some();
            h.moved |= can && p.distance(h.start) > 4.0;
            if h.moved {
                self.picked = None;
                ui.ctx.set_cursor(Cursor::Grab);
            }
        }
        if hit.released
            && let Some(h) = self.held.take()
        {
            if !h.moved {
                return self.choose(h.from, h.count);
            }
            if let Some(to) = self.target(plan, h.corner + p - h.start, h.from, h.count) {
                self.play(h.from, h.count, to);
            }
        }
    }

    /// The place that the held cards cover most, of those where they fit.
    fn target(&self, plan: &Plan, corner: Vec2, from: Place, count: usize) -> Option<Place> {
        let r = Rect::from_min_size(corner, plan.size);
        let cover = |to: Place| {
            let depth = if let Place::Pile(i) = to { self.game.piles[i].cards.len().saturating_sub(1) } else { 0 };
            let v = plan.at(&self.game, to, depth).intersect(r);
            if v.is_empty() { 0.0 } else { v.area() }
        };
        let all = (0..4).map(Place::Home).chain((0..7).map(Place::Pile));
        let fits = all.filter(|&to| self.game.can_move(from, count, to) && cover(to) > 0.0);
        fits.max_by(|&a, &b| cover(a).total_cmp(&cover(b)))
    }

    /// When nothing is left to think about, the cards go home one after the other.
    fn finish(&mut self, ui: &mut Ui) {
        if self.won || !self.game.is_clear() || self.held.is_some() {
            return;
        }
        let wait = self.next.saturating_sub(now());
        if wait > 0 {
            return ui.ctx.request_repaint_after(Duration::from_millis(wait));
        }
        let lowest =
            (0..7).filter_map(|i| Some((Place::Pile(i), *self.game.piles[i].cards.last()?))).filter(|&(_, c)| self.game.fits(&[c], Place::Home(game::suit(c))));
        if let Some((from, c)) = lowest.min_by_key(|&(_, c)| game::rank(c)) {
            self.play(from, 1, Place::Home(game::suit(c)));
        }
        ui.ctx.request_repaint();
    }

    fn figures(&self) -> Vec<(&'static str, String)> {
        let mut all = vec![(tr("Time"), table::minutes(self.watch.read(now()))), (tr("Moves"), self.game.moves.to_string())];
        if let Some(b) = self.best[usize::from(self.game.draw == 3)] {
            all.push((tr("Best"), table::minutes(1000 * b)));
        }
        all
    }
}

impl Program for Solitaire {
    fn header(&mut self, ui: &mut Ui) {
        let draws = [tr("Draw one"), tr("Draw three")];
        let choices = [Choice { name: tr("Cards"), options: &draws, chosen: usize::from(self.game.draw == 3) }];
        let more = [Tool { icon: icons::LIGHT_BULB, name: tr("Hint"), keys: "H", on: !self.won }];
        let undo = Some(!self.past.is_empty() && !self.won);
        if let Some(a) = (Tools { figures: &self.figures(), choices: &choices, more: &more, undo }).show(ui) {
            self.act(a, ui);
        }
    }

    fn close_requested(&mut self, _ctx: &mut Context) -> bool {
        self.watch.stop(now());
        self.keep();
        true
    }

    fn ui(&mut self, ui: &mut Ui) {
        self.keys(ui);
        self.finish(ui);
        // Time counts while somebody plays.
        if ui.ctx.input.focused && self.game.moves > 0 && !self.won {
            self.watch.run(now());
        } else {
            self.watch.stop(now());
        }
        self.watch.tick(ui, now());
        let all = ui.area();
        let room = table::room(ui, &self.figures());
        let plan = Plan::new(room);
        self.pointer(ui, &plan, all);
        self.table(ui, &plan);
        if self.won {
            let mut text = format!("{}: {} · {}: {}", tr("Time"), table::minutes(self.watch.read(now())), tr("Moves"), self.game.moves);
            if self.record {
                text = format!("{text} · {}", tr("a new best"));
            }
            if (Plate { icon: icons::TROPHY, title: tr("Solved!"), text: &text, button: tr("New game") }).show(ui, room) {
                self.start(self.game.draw);
            }
        }
    }
}

/// A card to draw: where it belongs, whether it shows its face, and whether another one lies on it.
struct Lying {
    card: Card,
    at: Rect,
    open: bool,
    covered: bool,
    held: bool,
}

impl Solitaire {
    fn lying(&self, plan: &Plan, pointer: Option<Vec2>) -> Vec<Lying> {
        let g = &self.game;
        let mut all = Vec::with_capacity(52);
        let mut put = |card, at, open, covered| all.push(Lying { card, at, open, covered, held: false });
        for &c in &g.stock {
            put(c, plan.at(g, Place::Stock, 0), false, false);
        }
        let first = g.waste.len() - g.fan;
        for (i, &c) in g.waste.iter().enumerate() {
            put(c, plan.at(g, Place::Waste, i.saturating_sub(first)), true, false);
        }
        for s in 0..4 {
            (0..g.homes[s]).for_each(|k| put(s as u8 * 13 + k, plan.at(g, Place::Home(s), 0), true, false));
        }
        for (i, p) in g.piles.iter().enumerate() {
            for (d, &c) in p.cards.iter().enumerate() {
                put(c, plan.at(g, Place::Pile(i), d), d >= p.hidden, d + 1 < p.cards.len());
            }
        }
        if let (Some(h), Some(p)) = (self.held.as_ref().filter(|h| h.moved), pointer)
            && let Some(cards) = g.taken(h.from, h.count)
        {
            for l in all.iter_mut().filter(|l| cards.contains(&l.card)) {
                l.at = l.at.translate(p - h.start);
                l.held = true;
            }
        }
        all
    }

    fn table(&mut self, ui: &mut Ui, plan: &Plan) {
        let g = &self.game;
        let around = if g.stock.is_empty() && !g.waste.is_empty() { Some(Icon::Refresh) } else { None };
        cards::place(ui, plan.at(g, Place::Stock, 0), around);
        cards::place(ui, plan.at(g, Place::Waste, 0), None);
        for s in 0..4 {
            cards::place(ui, plan.at(g, Place::Home(s), 0), Some(cards::SUITS[s]));
        }
        for i in 0..7 {
            let empty = Rect::from_min_size(vec2(plan.column(i), plan.at(g, Place::Pile(i), 0).min.y), plan.size);
            cards::place(ui, empty, None);
        }
        let pointer = ui.ctx.input.pointer;
        let mut all = self.lying(plan, pointer);
        let w = plan.size.x;
        let to = |r: Rect| (r.min - plan.corner) / w;
        let begin = to(plan.at(g, Place::Stock, 0));
        // At the start of a game all cards are in the stock.
        let shown = self.shown.get_or_insert([Moving { at: begin, turned: 0.0 }; 52]);
        let still = ui.ctx.theme.reduce_motion;
        let part = if still { 1.0 } else { 1.0 - (-15.0 * ui.ctx.dt()).exp() };
        let mut moves = false;
        let mut order: Vec<(bool, bool)> = Vec::with_capacity(52);
        for l in &all {
            let (m, goal, open) = (&mut shown[usize::from(l.card)], to(l.at), f32::from(l.open));
            let far = m.at.distance(goal) > 0.004;
            m.at = if l.held || !far { goal } else { m.at.lerp(goal, part) };
            m.turned = if (m.turned - open).abs() < 0.02 { open } else { m.turned + (open - m.turned) * part };
            moves |= m.at != goal || m.turned != open;
            order.push((l.held, far && !l.held));
        }
        if moves {
            ui.ctx.request_repaint();
        }
        // What moves is above what lies, and what is held above everything.
        let mut turn: Vec<usize> = (0..all.len()).collect();
        turn.sort_by_key(|&i| order[i]);
        let picked: Vec<Card> = self.picked.and_then(|(p, n)| self.game.taken(p, n)).unwrap_or_default();
        let accent = ui.ctx.theme.accent;
        // Only the last few of a stack are seen.
        let mut seen = std::collections::HashMap::<(i32, i32), usize>::new();
        for &i in turn.iter().rev() {
            let l = &all[i];
            let n = seen.entry((l.at.min.x as i32, l.at.min.y as i32)).or_default();
            *n += 1;
            if *n > 2 && order[i] == (false, false) {
                all[i].at = rect(0.0, 0.0, 0.0, 0.0);
            }
        }
        for i in turn {
            let l = &all[i];
            if l.at.is_empty() {
                continue;
            }
            let m = shown[usize::from(l.card)];
            let r = Rect::from_min_size(plan.corner + m.at * w, plan.size);
            cards::draw(ui, r, l.card, m.turned, l.covered && !l.held, l.held);
            if picked.contains(&l.card) {
                ui.painter().stroke(r.expand(1.0), cards::corners(r), 3.0, accent);
            }
        }
        self.marks(ui, plan);
    }

    /// The cursor of the keyboard, the hint, and the place where held cards would go.
    fn marks(&mut self, ui: &mut Ui, plan: &Plan) {
        let accent = ui.ctx.theme.accent;
        let around = |g: &Game, at: Place, count: usize| match at {
            Place::Pile(i) => {
                let len = g.piles[i].cards.len();
                plan.at(g, at, len.saturating_sub(count)).union(plan.at(g, at, len.saturating_sub(1)))
            }
            Place::Waste => plan.at(g, at, g.fan.saturating_sub(1)),
            _ => plan.at(g, at, 0),
        };
        if let Some((at, n)) = self.cursor.filter(|_| !self.won) {
            let r = around(&self.game, at, n).expand(3.0);
            ui.painter().stroke(r, Corners::Round(0.1 * plan.size.x + 3.0), 3.0, accent);
        }
        if let (Some(h), Some(p)) = (self.held.as_ref().filter(|h| h.moved), ui.ctx.input.pointer)
            && let Some(to) = self.target(plan, h.corner + p - h.start, h.from, h.count)
        {
            let r = around(&self.game, to, 1).expand(2.0);
            ui.painter().stroke(r, Corners::Round(0.1 * plan.size.x + 2.0), 3.0, accent.alpha(0.8));
        }
        if let Some((hint, since)) = self.hint {
            const LONG: u64 = 1600;
            let age = now().saturating_sub(since);
            if age >= LONG {
                self.hint = None;
                return;
            }
            let (from, to) = match hint {
                Hint::Draw => (around(&self.game, Place::Stock, 1), None),
                Hint::Move(a, n, b) => (around(&self.game, a, n), Some(around(&self.game, b, 1))),
            };
            let still = ui.ctx.theme.reduce_motion;
            // First the cards, then the place for them.
            let t = if still { 1.0 } else { (age as f32 / 700.0).min(1.0) };
            let r = to.map_or(from, |b| from.lerp(Rect::from_min_size(b.min, from.size()), t * t * (3.0 - 2.0 * t)));
            let round = Corners::Round(0.1 * plan.size.x + 2.0);
            let color = ui.ctx.theme.success;
            ui.painter().stroke(from.expand(2.0), round, 3.0, color);
            ui.painter().fill(r, round, color.alpha(0.25));
            if let Some(b) = to.filter(|_| t >= 1.0) {
                ui.painter().stroke(b.expand(2.0), round, 3.0, color);
            }
            if still {
                ui.ctx.request_repaint_after(Duration::from_millis(LONG - age));
            } else if t < 1.0 {
                ui.ctx.request_repaint();
            } else {
                ui.ctx.request_repaint_after(Duration::from_millis(LONG - age));
            }
        }
    }
}

/// Answers a command in the terminal, and writes the same to the log.
fn command(args: &[String]) -> i32 {
    let tell = |s: &str| {
        println!("solitaire: {s}");
        log(s);
    };
    let number = |i: usize| args.get(i).and_then(|s| s.parse::<u64>().ok());
    let what = args.first().map(String::as_str);
    if !matches!(what, Some("--deal" | "--auto")) {
        println!("usage: solitaire [--deal 1|3 SEED | --auto 1|3 SEED]");
        return 2;
    }
    let (Some(draw @ (1 | 3)), Some(seed)) = (number(1), number(2)) else {
        tell("refused: say 1 or 3 cards, and a number for the deal");
        return 1;
    };
    let mut g = Game::deal(seed, draw as usize);
    if what == Some("--deal") {
        for (i, p) in g.piles.iter().enumerate() {
            println!("{}: {}", i + 1, p.cards.iter().map(|&c| game::name(c)).collect::<Vec<_>>().join(" "));
        }
        tell(&format!("dealt {} cards, {} to draw: every card once: {}", 52 - g.stock.len(), g.stock.len(), Game::parse(&g.to_text()).is_some()));
    } else {
        let won = game::play_by_hints(&mut g, 5000);
        let home: u8 = g.homes.iter().sum();
        tell(&format!("played by the hints: {} after {} moves, {home} cards home", if won { "won" } else { "stuck" }, g.moves));
    }
    0
}

pub fn main() {
    alovira::add_words(include_str!("th.txt"));
    let args = rt::args();
    if !args.is_empty() {
        std::process::exit(command(&args));
    }
    App::new(tr("Solitaire")).size(780.0, 580.0).run_program(Solitaire::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game() -> Solitaire {
        let mut s = Solitaire::new();
        s.game = Game::deal(77, 1);
        (s.past, s.won) = (Vec::new(), false);
        s
    }

    #[test]
    fn undo_brings_back_every_card() {
        let mut s = game();
        let first = s.game.clone();
        s.draw();
        s.draw();
        s.undo();
        s.undo();
        assert_eq!(Game { moves: 0, ..s.game.clone() }, first);
        assert_eq!(s.game.moves, 4, "undoing counts");
        s.undo();
        assert_eq!(s.game.moves, 4, "nothing is left to undo");
    }

    #[test]
    fn a_click_takes_cards_and_the_next_one_says_where() {
        let mut s = game();
        s.game.piles = Default::default();
        s.game.piles[0].cards = vec![20];
        s.game.piles[1].cards = vec![6];
        s.choose(Place::Pile(1), 1);
        assert_eq!(s.picked, Some((Place::Pile(1), 1)));
        s.choose(Place::Pile(0), 1);
        assert_eq!((s.game.piles[0].cards.as_slice(), s.picked), (&[20, 6][..], None));
        s.choose(Place::Pile(0), 1);
        s.choose(Place::Pile(0), 1);
        assert_eq!(s.picked, None, "the same cards again are put down");
        s.choose(Place::Pile(3), 1);
        assert_eq!(s.picked, None, "nothing lies there");
    }

    #[test]
    fn the_table_fits_and_a_point_finds_its_card() {
        let mut s = game();
        let room = rect(16.0, 16.0, 768.0, 460.0);
        let plan = Plan::new(room);
        s.game.piles[6].cards = (0..19).collect();
        s.game.piles[6].hidden = 6;
        for i in 0..7 {
            let len = s.game.piles[i].cards.len();
            for d in 0..len {
                let r = plan.at(&s.game, Place::Pile(i), d);
                assert!(room.expand(0.5).contains_rect(r), "pile {i}, card {d}: {r:?}");
            }
            let last = plan.at(&s.game, Place::Pile(i), len - 1);
            assert_eq!(s.under(&plan, last.center()), Some((Place::Pile(i), 1)));
        }
        let back = plan.at(&s.game, Place::Pile(6), 0);
        assert_eq!(s.under(&plan, back.min + vec2(3.0, 1.0)), Some((Place::Pile(6), 0)));
        assert_eq!(s.under(&plan, plan.at(&s.game, Place::Stock, 0).center()), Some((Place::Stock, 1)));
        assert_eq!(s.under(&plan, vec2(1.0, 1.0)), None);
    }

    #[test]
    fn the_keyboard_reaches_every_place() {
        let mut s = game();
        s.go((1, 0));
        assert_eq!(s.cursor, Some((Place::Stock, 1)));
        for _ in 0..9 {
            s.go((1, 0));
        }
        assert_eq!(s.cursor, Some((Place::Home(3), 1)));
        s.go((0, 1));
        assert_eq!(s.cursor, Some((Place::Pile(6), 1)));
        s.go((0, -1));
        assert_eq!(s.cursor, Some((Place::Home(3), 1)), "only one card is open there");
        s.go((0, 1));
        s.go((-1, 0));
        assert_eq!(s.cursor, Some((Place::Pile(5), 1)));
    }
}
