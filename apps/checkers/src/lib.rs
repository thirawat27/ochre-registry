//! Checkers: the Thai game (makhos) and English draughts, against the computer or a friend.
//!
//! From a terminal: `checkers --play thai|english MOVE...`, `checkers --perft thai|english DEPTH`,
//! `checkers --duel thai|english LEVEL SEED`.

mod rules;
mod search;
#[path = "../../chess/src/table.rs"]
mod table;

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use alovira::prelude::*;
use alovira::{Key, icons, waker};

use rules::{DARK, EMPTY, LIGHT, Move, Position, Rules, is_king, is_playable, side_of};
use table::{Act, Board, Choice, Plate, Tool, Tools, now};

/// The computer waits this long, so that its move can be followed.
const PACE: u64 = 300;
/// Seconds that a piece takes from one square of its way to the next.
const HOP: f32 = 0.2;

fn log(s: &str) {
    rt::log(&format!("checkers: {s}"));
}

/// The number of a question, and the move of the computer.
type Answer = (u64, Option<Move>);

struct Checkers {
    now: Position,
    past: Vec<Position>,
    /// All legal moves of the side to move.
    legal: Vec<Move>,
    /// Three levels of the computer, and two players.
    mode: usize,
    /// The side of the user, which is at the bottom.
    own: u8,
    /// The squares of the move that were chosen so far.
    way: Vec<u8>,
    /// The last move and the board before it, and the number of that move: for the movement.
    last: Option<(Move, Position)>,
    step: u64,
    cursor: Option<u8>,
    drawn: bool,
    due: u64,
    question: u64,
    thinking: bool,
    answers: (Sender<Answer>, Receiver<Answer>),
}

impl Checkers {
    fn new(rules: Rules) -> Self {
        let p = Position::start(rules);
        Self {
            now: p,
            past: Vec::new(),
            legal: p.moves(),
            mode: 1,
            own: DARK,
            way: Vec::new(),
            last: None,
            step: 0,
            cursor: None,
            drawn: false,
            due: 0,
            question: 0,
            thinking: false,
            answers: channel(),
        }
    }

    fn start(&mut self, rules: Rules) {
        let old = self.now;
        let begun = !self.past.is_empty() && !self.is_over();
        let answers = std::mem::replace(&mut self.answers, channel());
        *self = Self {
            mode: self.mode,
            own: self.own,
            cursor: self.cursor,
            step: self.step + 1,
            question: self.question + 1,
            due: now() + PACE,
            answers,
            ..Self::new(rules)
        };
        if begun {
            // A new game by mistake can be undone.
            self.past.push(old);
        }
        log(&format!("new {} game", name_of(rules)));
    }

    fn is_over(&self) -> bool {
        self.drawn || self.legal.is_empty()
    }

    fn is_computers_turn(&self) -> bool {
        self.mode < 3 && self.now.turn != self.own && !self.is_over()
    }

    fn play(&mut self, m: Move) {
        if self.is_over() || !self.legal.contains(&m) {
            return;
        }
        let before = self.now;
        self.past.push(before);
        self.now.play(&m);
        (self.last, self.step) = (Some((m, before)), self.step + 1);
        self.due = now() + PACE + (1000.0 * HOP) as u64 * (m.path().len() as u64 - 1);
        self.refresh();
        let same = self.past.iter().filter(|p| p.cells == self.now.cells && p.turn == self.now.turn).count();
        self.drawn = self.now.is_drawn() || same >= 2;
        if self.is_over() {
            log(&format!(
                "game over: {}",
                if self.drawn {
                    "a draw"
                } else if self.now.turn == DARK {
                    "light wins"
                } else {
                    "dark wins"
                }
            ));
            alovira::sound::play("done");
        }
    }

    /// After the position has changed.
    fn refresh(&mut self) {
        self.legal = self.now.moves();
        self.way.clear();
        self.question += 1;
        (self.thinking, self.drawn) = (false, false);
    }

    /// Goes back to the last position in which a person was to move.
    fn undo(&mut self) {
        let Some(mut p) = self.past.pop() else { return };
        while self.mode < 3 && p.turn != self.own {
            let Some(q) = self.past.pop() else { break };
            p = q;
        }
        self.now = p;
        (self.last, self.step, self.due) = (None, self.step + 1, now() + PACE);
        self.refresh();
    }

    fn think(&mut self, ui: &mut Ui) {
        while let Ok((question, m)) = self.answers.1.try_recv() {
            if let Some(m) = m.filter(|_| question == self.question) {
                self.play(m);
            }
        }
        if !self.is_computers_turn() || self.thinking {
            return;
        }
        let wait = self.due.saturating_sub(now());
        if wait > 0 {
            return ui.ctx.request_repaint_after(Duration::from_millis(wait));
        }
        self.thinking = true;
        let from = self.past.len().saturating_sub(usize::from(self.now.quiet));
        let (p, level, question, tell) = (self.now, self.mode, self.question, self.answers.0.clone());
        let seen = self.past[from..].to_vec();
        std::thread::spawn(move || {
            _ = tell.send((question, search::best_move(&p, &seen, level, table::seed(), &now)));
            waker().wake();
        });
    }

    /// The squares that a piece can go to next, after those that are chosen.
    fn next(&self) -> Vec<u8> {
        let mut all: Vec<u8> = self.legal.iter().filter(|m| m.path().starts_with(&self.way)).filter_map(|m| m.path().get(self.way.len()).copied()).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// A click on a square, or Enter with the cursor on it.
    fn choose(&mut self, s: u8) {
        if self.is_computers_turn() || self.is_over() {
            return;
        }
        if !self.way.is_empty() && self.next().contains(&s) {
            self.way.push(s);
            // Without a choice left the piece goes all the way.
            let mut rest = self.legal.iter().filter(|m| m.path().starts_with(&self.way));
            if let (Some(&m), None) = (rest.next(), rest.next()) {
                self.play(m);
            }
            return;
        }
        // The last square of the whole way is enough, when only one way leads there.
        let mut whole = self.legal.iter().filter(|m| !self.way.is_empty() && m.path().starts_with(&self.way) && m.last() == s);
        if let (Some(&m), None) = (whole.next(), whole.next()) {
            return self.play(m);
        }
        let again = self.way.first() == Some(&s);
        self.way.clear();
        if !again && self.legal.iter().any(|m| m.path()[0] == s) {
            self.way.push(s);
        }
    }

    fn keys(&mut self, ui: &mut Ui) {
        if ui.ctx.has_keyboard() && ui.ctx.input.take_shortcut('z') {
            self.undo();
        }
        if !self.way.is_empty() && ui.ctx.take_escape() {
            self.way.clear();
        }
        table::leave(ui);
        for k in table::keys(ui) {
            match k {
                Key::Enter | Key::Space if self.is_over() => self.start(self.now.rules),
                Key::Char('n') => self.start(self.now.rules),
                Key::Char('t') => self.turn_round(),
                Key::Enter | Key::Space => match self.cursor {
                    Some(s) => self.choose(s),
                    None => self.cursor = Some(self.first()),
                },
                k => {
                    if let Some(d) = table::arrow(k) {
                        self.cursor = Some(match self.cursor {
                            Some(s) => self.beside(s, d),
                            None => self.first(),
                        });
                    }
                }
            }
        }
    }

    /// Where the cursor begins: on a piece that can move.
    fn first(&self) -> u8 {
        self.legal.first().map_or(40, |m| m.path()[0])
    }

    /// The next dark square in a direction, as the user sees the board.
    fn beside(&self, s: u8, (dx, dy): (i32, i32)) -> u8 {
        let turn = if self.is_turned() { -1 } else { 1 };
        let (x, y) = ((i32::from(s) % 8), (i32::from(s) / 8));
        let (nx, ny) = (x + turn * dx * 2, y + turn * dy);
        if !(0..8).contains(&ny) || dy == 0 && !(0..8).contains(&nx) {
            return s;
        }
        // The dark squares of the next row are one to the side.
        let nx = if dy == 0 { nx } else { x + if x % 2 == 0 { 1 } else { -1 } };
        (ny * 8 + nx) as u8
    }

    /// The board is turned when light is at the bottom.
    fn is_turned(&self) -> bool {
        self.own == LIGHT
    }

    fn turn_round(&mut self) {
        self.own = 1 - self.own;
        self.cursor = None;
        if self.mode < 3 {
            self.start(self.now.rules);
        }
    }

    fn figures(&self) -> [(&'static str, String); 2] {
        [(tr("Dark"), self.now.count(DARK).to_string()), (tr("Light"), self.now.count(LIGHT).to_string())]
    }

    fn status(&self) -> &'static str {
        if self.is_computers_turn() {
            return tr("The computer is thinking…");
        }
        let takes = self.legal.first().is_some_and(|m| !m.taken().is_empty());
        match (self.now.turn, takes) {
            (DARK, false) => tr("Dark to move"),
            (DARK, true) => tr("Dark has to take"),
            (_, false) => tr("Light to move"),
            (_, true) => tr("Light has to take"),
        }
    }
}

fn name_of(rules: Rules) -> &'static str {
    if rules == Rules::Thai { "Thai" } else { "English" }
}

impl Program for Checkers {
    fn header(&mut self, ui: &mut Ui) {
        let kinds = [tr("Thai checkers"), tr("English draughts")];
        let modes = [tr("Easy"), tr("Medium"), tr("Hard"), tr("2 players")];
        let choices = [
            Choice { name: tr("Game"), options: &kinds, chosen: usize::from(self.now.rules == Rules::English) },
            Choice { name: tr("Level"), options: &modes, chosen: self.mode },
        ];
        let more = [Tool { icon: icons::ARROWS_VERTICAL, name: tr("Change sides"), keys: "T", on: true }];
        match (Tools { figures: &self.figures(), choices: &choices, more: &more, undo: Some(!self.past.is_empty()) }).show(ui) {
            Some(Act::Undo) => self.undo(),
            Some(Act::Choose(0, k)) => self.start([Rules::Thai, Rules::English][k]),
            Some(Act::Choose(_, m)) => {
                self.mode = m;
                self.start(self.now.rules);
            }
            Some(Act::Tool(_)) => self.turn_round(),
            Some(Act::New) => self.start(self.now.rules),
            None => {}
        }
    }

    fn ui(&mut self, ui: &mut Ui) {
        self.keys(ui);
        self.think(ui);
        let mut room = table::room(ui, &self.figures());
        room.max.y -= 18.0;
        let board = Board::fit(room, 8, 8);
        self.board(ui, &board);
        if !self.is_over() {
            let (ink, size) = (ui.surface.secondary(), ui.ctx.theme.body_size);
            let foot = rect(room.min.x, board.rect.max.y + 10.0, room.width(), 22.0);
            return table::label(ui, foot, self.status(), size, Weight::Semibold, ink, 1.0);
        }
        let (title, text) = if self.drawn {
            (tr("A draw"), tr("Nobody gets any further."))
        } else if self.now.turn == DARK {
            (tr("Light wins!"), tr("Dark has no move left."))
        } else {
            (tr("Dark wins!"), tr("Light has no move left."))
        };
        if (Plate { icon: icons::TROPHY, title, text, button: tr("New game") }).show(ui, room) {
            self.start(self.now.rules);
        }
    }
}

impl Checkers {
    fn board(&mut self, ui: &mut Ui, board: &Board) {
        let turned = self.is_turned();
        let place = |s: u8| {
            let s = if turned { 63 - s } else { s };
            board.place(usize::from(s % 8), usize::from(s / 8))
        };
        board.tray(ui);
        let hit = ui.interact(ui.id().with("board"), board.rect, Sense::Press);
        let over = hit.pointer.filter(|_| hit.hovered).and_then(|p| board.square(p)).map(|(x, y)| (y * 8 + x) as u8).map(|s| if turned { 63 - s } else { s });
        if hit.pressed {
            self.cursor = None;
        }
        if let Some(s) = over.filter(|_| hit.clicked) {
            self.choose(s);
        }
        let c = board.cell;
        // The accent color would not be seen on squares of its own shade.
        let (accent, help) = (ui.ctx.theme.accent, ui.ctx.theme.success);
        let [light, dark] = table::squares(&ui.ctx.theme);
        let last = self.last.map(|(m, _)| m);
        for s in 0..64u8 {
            let mut fill = if is_playable(usize::from(s)) { dark } else { light };
            if last.is_some_and(|m| m.path()[0] == s || m.last() == s) || self.way.contains(&s) {
                fill = fill.lerp(accent, 0.5);
            }
            ui.painter().inside(board.outline()).fill(place(s), Corners::Sharp, fill);
        }
        // How far the piece of the last move is on its way, in squares.
        let hops = last.map_or(0, |m| m.path().len() - 1) as f32;
        let id = ui.id().with(("step", self.step));
        let t = if hops > 0.0 && !ui.ctx.theme.reduce_motion { ui.ctx.play(id, &Track::new(0.0).to(hops, HOP * hops, Easing::LINEAR)) } else { hops };
        let mine = !self.is_computers_turn() && !self.is_over() && t >= hops;
        let can: Vec<u8> = if mine { self.legal.iter().map(|m| m.path()[0]).collect() } else { Vec::new() };
        for s in 0..64u8 {
            let piece = self.now.cells[usize::from(s)];
            if piece == EMPTY || t < hops && last.is_some_and(|m| m.last() == s) {
                continue;
            }
            let chosen = self.way.first() == Some(&s);
            // After the first steps of a longer move it stands where it is now.
            let at = if chosen { place(self.way[self.way.len() - 1]) } else { place(s) };
            draw(ui, at.center(), c, piece, 1.0);
            if can.contains(&s) && self.way.is_empty() {
                let ring = Rect::from_center_size(at.center(), Vec2::splat(0.86 * c));
                ui.painter().stroke(ring, Corners::Round(0.43 * c), 2.5, help.alpha(if over == Some(s) { 1.0 } else { 0.7 }));
            }
        }
        if let (Some((m, before)), true) = (self.last, t < hops) {
            // What is taken stays until the piece has come over it.
            for (i, &s) in m.taken().iter().enumerate().filter(|(i, _)| t < *i as f32 + 0.8) {
                draw(ui, place(s).center(), c, before.cells[usize::from(s)], (0.8 + i as f32 - t).clamp(0.0, 0.3) / 0.3);
            }
            let i = (t as usize).min(m.path().len() - 2);
            let part = t - i as f32;
            let (a, b) = (place(m.path()[i]).center(), place(m.path()[i + 1]).center());
            let lift = 0.16 * c * (std::f32::consts::PI * part).sin() * f32::from(m.taken().len().min(1) as u8);
            draw(ui, a.lerp(b, part * part * (3.0 - 2.0 * part)) - vec2(0.0, lift), c, before.cells[usize::from(m.path()[0])], 1.0);
        }
        if mine && !self.way.is_empty() {
            for s in self.next() {
                let size = if over == Some(s) { 0.5 } else { 0.28 };
                table::dot(&mut ui.painter(), place(s).center(), size * c, help);
            }
        }
        if let Some(s) = self.cursor {
            table::mark(ui, place(s));
        }
    }
}

/// A piece: a round slab with a groove, and a crown on a king.
fn draw(ui: &mut Ui, at: Vec2, c: f32, piece: u8, opacity: f32) {
    let is_dark = side_of(piece) == Some(DARK);
    let (top, low, side) = if is_dark {
        (Color::hex(0x56505c), Color::hex(0x2b2730), Color::hex(0x15121a))
    } else {
        (Color::hex(0xfffdf8), Color::hex(0xe6ddcd), Color::hex(0xaa9c86))
    };
    let size = 0.74 * c;
    let thick = 0.07 * c;
    ui.faded(opacity, |ui| {
        let mut p = ui.painter();
        let round = Corners::Round(0.5 * size);
        let r = Rect::from_center_size(at - vec2(0.0, 0.5 * thick), Vec2::splat(size));
        p.shadow(r.translate(vec2(0.0, thick)), round, 0.1 * c, Color::BLACK.alpha(0.35));
        p.fill(Rect::from_min_max(r.min, r.max + vec2(0.0, thick)), round, side);
        p.fill(r, round, Paint::vertical(top, low));
        let groove = r.shrink(0.1 * c);
        let line = if is_dark { Color::WHITE.alpha(0.16) } else { Color::BLACK.alpha(0.14) };
        p.stroke(groove, Corners::Round(0.5 * groove.width()), (0.025 * c).max(1.0), line);
        if is_king(piece) {
            let gold = if is_dark { Color::hex(0xf2bd58) } else { Color::hex(0xb46a14) };
            p.icon(r.center() - vec2(0.0, 0.01 * c), 0.42 * c, icons::CROWN_SOLID, gold);
        }
    });
}

/// Answers a command in the terminal, and writes the same to the log.
fn command(args: &[String]) -> i32 {
    match answer(args) {
        Some(Ok(s)) => {
            println!("checkers: {s}");
            log(&s);
            0
        }
        Some(Err(s)) => {
            println!("checkers: refused: {s}");
            log(&format!("refused: {s}"));
            1
        }
        None => {
            println!("usage: checkers [--play thai|english MOVE... | --perft thai|english DEPTH | --duel thai|english LEVEL SEED]");
            2
        }
    }
}

fn answer(args: &[String]) -> Option<Result<String, String>> {
    let arg = |i: usize| args.get(i).map(String::as_str);
    let rules = match arg(1)? {
        "thai" => Rules::Thai,
        "english" => Rules::English,
        other => return Some(Err(format!("unknown game \"{other}\" (thai or english)"))),
    };
    let number = |i: usize| arg(i).and_then(|s| s.parse::<u64>().ok());
    Some(match arg(0)? {
        "--play" => {
            let mut p = Position::start(rules);
            for (i, m) in args[2..].iter().enumerate() {
                let Some(found) = p.find(m) else { return Some(Err(format!("move {} \"{m}\" is not legal", i + 1))) };
                p.play(&found);
            }
            for row in p.text().as_bytes().chunks(8) {
                println!("{}", String::from_utf8_lossy(row));
            }
            Ok(format!(
                "{} after {} moves: dark {} light {}, {} to move",
                name_of(rules),
                args.len() - 2,
                p.count(DARK),
                p.count(LIGHT),
                ["dark", "light"][usize::from(p.turn)]
            ))
        }
        "--perft" => match number(2).filter(|d| (1..=8).contains(d)) {
            Some(d) => Ok(format!("perft {} {d} = {}", name_of(rules), rules::perft(&Position::start(rules), d as u32))),
            None => Err("the depth must be 1 to 8".into()),
        },
        "--duel" => match search::LEVELS.iter().position(|l| Some(*l) == arg(2)) {
            Some(level) => {
                let (won, n) = search::duel(rules, [level; 2], 300, number(3).unwrap_or(1), &now);
                let end = won.map_or("a draw", |w| ["dark wins", "light wins"][usize::from(w)]);
                Ok(format!("duel {}: {end} after {n} moves", name_of(rules)))
            }
            None => Err("the levels are easy, medium and hard".into()),
        },
        _ => return None,
    })
}

pub fn main() {
    alovira::add_words(include_str!("th.txt"));
    let args = rt::args();
    if !args.is_empty() {
        std::process::exit(command(&args));
    }
    log("ready");
    App::new(tr("Checkers")).size(740.0, 650.0).run_program(Checkers::new(Rules::Thai));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(line: &str) -> Option<Result<String, String>> {
        answer(&line.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn a_piece_is_chosen_and_then_its_square() {
        let mut g = Checkers::new(Rules::Thai);
        g.mode = 3;
        g.choose(49);
        assert_eq!((g.way.as_slice(), g.next()), (&[49][..], vec![40, 42]));
        g.choose(49);
        assert!(g.way.is_empty(), "the same square puts it down");
        g.choose(20);
        assert!(g.way.is_empty(), "nothing is there");
        g.choose(49);
        g.choose(51);
        assert_eq!(g.way, [51], "another piece");
        g.choose(42);
        assert_eq!((g.now.turn, g.past.len(), g.way.len()), (LIGHT, 1, 0));
    }

    #[test]
    fn a_long_way_is_chosen_step_by_step_or_at_once() {
        let rows = ["........", "..l.l...", "........", "..l.l...", "...D....", "........", "........", "........"];
        let position = rules::tests::board(Rules::Thai, DARK, rows);
        let mut g = Checkers::new(Rules::Thai);
        (g.now, g.mode) = (position, 3);
        g.refresh();
        let m = g.legal.iter().copied().find(|m| m.path()[1] == 21).expect("over e5");
        g.choose(m.path()[0]);
        for &s in &m.path()[1..] {
            if g.now.turn == DARK {
                g.choose(s);
            }
        }
        assert_eq!(g.now.count(LIGHT), 0);
    }

    #[test]
    fn undo_goes_back_to_the_turn_of_the_user() {
        let mut g = Checkers::new(Rules::English);
        let first = g.now;
        g.play(g.legal[0]);
        assert!(g.is_computers_turn());
        g.play(g.legal[0]);
        g.undo();
        assert!(g.now == first && g.past.is_empty() && !g.is_computers_turn());
        g.play(g.legal[0]);
        g.start(Rules::Thai);
        assert_eq!((g.now, g.past.len()), (Position::start(Rules::Thai), 1));
    }

    #[test]
    fn the_same_position_three_times_is_a_draw() {
        let rows = ["........", "........", ".D......", "........", "........", "......L.", "........", "........"];
        let mut g = Checkers::new(Rules::English);
        (g.now, g.mode) = (rules::tests::board(Rules::English, DARK, rows), 3);
        g.refresh();
        for m in ["b6-a7", "g3-h4", "a7-b6", "h4-g3"].repeat(2) {
            assert!(!g.is_over());
            g.play(g.now.find(m).expect("legal"));
        }
        assert!(g.drawn);
    }

    #[test]
    fn the_cursor_stays_on_dark_squares() {
        for own in [DARK, LIGHT] {
            let mut g = Checkers::new(Rules::Thai);
            g.own = own;
            for s in (0..64).filter(|&s| is_playable(usize::from(s))) {
                for d in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let to = g.beside(s, d);
                    assert!(is_playable(usize::from(to)), "{s} {d:?} -> {to}");
                }
            }
        }
    }

    #[test]
    fn the_lines_that_the_tests_of_the_system_wait_for() {
        assert_eq!(ask("--perft english 5"), Some(Ok("perft English 5 = 7361".into())));
        assert_eq!(ask("--play thai b2-c3 a7-b6"), Some(Ok("Thai after 2 moves: dark 8 light 8, dark to move".into())));
        assert_eq!(ask("--play thai b2-b3"), Some(Err("move 1 \"b2-b3\" is not legal".into())));
        assert_eq!(ask("--play chinese"), Some(Err("unknown game \"chinese\" (thai or english)".into())));
        assert_eq!(ask("--duel thai silly"), Some(Err("the levels are easy, medium and hard".into())));
        assert!(matches!(ask("--duel thai easy 3"), Some(Ok(s)) if s.starts_with("duel Thai: ")));
        assert_eq!([ask(""), ask("--perft"), ask("--what thai")], [None, None, None]);
    }
}
