//! Five in a Row: against the computer, or a friend.
//!
//! From a terminal: `gomoku --play PLACE...` puts stones in turns, `gomoku --best LEVEL PLACE...`
//! tells the answer of the computer, `gomoku --duel LEVEL SEED` lets it play itself.

mod rules;
#[path = "../../chess/src/table.rs"]
mod table;

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use alovira::prelude::*;
use alovira::{Key, icons, waker};

use rules::{BLACK, Field, PLACES, SIDE, WHITE, best_move, other};
use table::{Act, Board, Choice, Plate, Tool, Tools, now};

/// The computer waits this long, so that its move can be followed.
const PACE: u64 = 250;

fn log(s: &str) {
    rt::log(&format!("gomoku: {s}"));
}

/// The number of a question, and the move of the computer.
type Answer = (u64, Option<usize>);

struct Gomoku {
    field: Field,
    /// The stones in the order they were put. Black begins.
    past: Vec<usize>,
    /// The game before a new one that somebody began by mistake.
    before: Vec<usize>,
    /// Three levels of the computer, and two players.
    mode: usize,
    /// The side of the user.
    own: u8,
    cursor: Option<usize>,
    step: u64,
    due: u64,
    question: u64,
    thinking: bool,
    answers: (Sender<Answer>, Receiver<Answer>),
}

impl Gomoku {
    fn new() -> Self {
        Self {
            field: Field::new(),
            past: Vec::new(),
            before: Vec::new(),
            mode: 1,
            own: BLACK,
            cursor: None,
            step: 0,
            due: 0,
            question: 0,
            thinking: false,
            answers: channel(),
        }
    }

    fn turn(&self) -> u8 {
        if self.past.len().is_multiple_of(2) { BLACK } else { WHITE }
    }

    fn start(&mut self) {
        self.before = if self.field.is_over() { Vec::new() } else { std::mem::take(&mut self.past) };
        self.past.clear();
        self.field = Field::new();
        self.changed();
        log("new game");
    }

    fn changed(&mut self) {
        self.step += 1;
        self.question += 1;
        self.thinking = false;
        self.due = now() + PACE;
    }

    fn is_computers_turn(&self) -> bool {
        self.mode < 3 && self.turn() != self.own && !self.field.is_over()
    }

    fn play(&mut self, p: usize) {
        if !self.field.put(p, self.turn()) {
            return;
        }
        self.past.push(p);
        self.before.clear();
        self.changed();
        if self.field.is_over() {
            let end = match self.field.winner {
                Some(BLACK) => "black wins",
                Some(_) => "white wins",
                None => "a draw",
            };
            log(&format!("game over: {end} with {} stones", self.past.len()));
            alovira::sound::play("done");
        }
    }

    /// Goes back to the last position in which a person was to move.
    fn undo(&mut self) {
        if self.past.is_empty() {
            for p in std::mem::take(&mut self.before) {
                self.field.put(p, self.turn());
                self.past.push(p);
            }
            return self.changed();
        }
        while let Some(p) = self.past.pop() {
            self.field.take(p);
            if !self.is_computers_turn() {
                break;
            }
        }
        self.changed();
    }

    fn think(&mut self, ui: &mut Ui) {
        while let Ok((question, p)) = self.answers.1.try_recv() {
            if let Some(p) = p.filter(|_| question == self.question) {
                self.play(p);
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
        let (field, side, level, question, tell) = (self.field.clone(), self.turn(), self.mode, self.question, self.answers.0.clone());
        std::thread::spawn(move || {
            _ = tell.send((question, best_move(&field, side, level, table::seed(), &now)));
            waker().wake();
        });
    }

    fn keys(&mut self, ui: &mut Ui) {
        if ui.ctx.has_keyboard() && ui.ctx.input.take_shortcut('z') {
            self.undo();
        }
        table::leave(ui);
        for k in table::keys(ui) {
            match (k, self.cursor) {
                (Key::Enter | Key::Space, _) if self.field.is_over() => self.start(),
                (Key::Char('n'), _) => self.start(),
                (Key::Char('t'), _) => self.turn_round(),
                (Key::Enter | Key::Space, Some(p)) if !self.is_computers_turn() => self.play(p),
                (k, at) => {
                    let way = table::arrow(k).or(matches!(k, Key::Enter | Key::Space).then_some((0, 0)));
                    if let Some((dx, dy)) = way {
                        // It begins at the last stone, where the next one probably goes.
                        let p = at.or(self.past.last().copied()).unwrap_or(PLACES / 2) as i32;
                        let (dx, dy) = if at.is_none() { (0, 0) } else { (dx, dy) };
                        let side = SIDE as i32;
                        self.cursor = Some(((p / side + dy).clamp(0, side - 1) * side + (p % side + dx).clamp(0, side - 1)) as usize);
                    }
                }
            }
        }
    }

    fn turn_round(&mut self) {
        self.own = other(self.own);
        if self.mode < 3 {
            self.start();
        }
    }

    fn figures(&self) -> [(&'static str, String); 1] {
        [(tr("Stones"), self.past.len().to_string())]
    }

    fn status(&self) -> &'static str {
        if self.is_computers_turn() {
            tr("The computer is thinking…")
        } else if self.turn() == BLACK {
            tr("Black to move")
        } else {
            tr("White to move")
        }
    }
}

impl Program for Gomoku {
    fn header(&mut self, ui: &mut Ui) {
        let modes = [tr("Easy"), tr("Medium"), tr("Hard"), tr("2 players")];
        let choices = [Choice { name: tr("Level"), options: &modes, chosen: self.mode }];
        let more = [Tool { icon: icons::ARROWS_VERTICAL, name: tr("Change sides"), keys: "T", on: self.mode < 3 }];
        // The first stone of the computer cannot be taken back.
        let own = self.past.len() > usize::from(self.mode < 3 && self.own == WHITE);
        match (Tools { figures: &self.figures(), choices: &choices, more: &more, undo: Some(own || !self.before.is_empty()) }).show(ui) {
            Some(Act::Undo) => self.undo(),
            Some(Act::Choose(_, m)) => {
                self.mode = m;
                self.start();
            }
            Some(Act::Tool(_)) => self.turn_round(),
            Some(Act::New) => self.start(),
            None => {}
        }
    }

    fn ui(&mut self, ui: &mut Ui) {
        self.keys(ui);
        self.think(ui);
        let mut room = table::room(ui, &self.figures());
        room.max.y -= 18.0;
        let board = Board::fit(room, SIDE, SIDE);
        self.board(ui, &board);
        if !self.field.is_over() {
            let (ink, size) = (ui.surface.secondary(), ui.ctx.theme.body_size);
            let foot = rect(room.min.x, board.rect.max.y + 10.0, room.width(), 22.0);
            return table::label(ui, foot, self.status(), size, Weight::Semibold, ink, 1.0);
        }
        let title = match self.field.winner {
            Some(BLACK) => tr("Black wins!"),
            Some(_) => tr("White wins!"),
            None => tr("A draw"),
        };
        let text = format!("{}: {}", tr("Stones"), self.past.len());
        if (Plate { icon: icons::TROPHY, title, text: &text, button: tr("New game") }).show(ui, room) {
            self.start();
        }
    }
}

impl Gomoku {
    fn board(&mut self, ui: &mut Ui, board: &Board) {
        board.tray(ui);
        let hit = ui.interact(ui.id().with("board"), board.rect, Sense::Click);
        let over = hit.pointer.filter(|_| hit.hovered).and_then(|p| board.square(p)).map(|(x, y)| y * SIDE + x);
        if hit.pressed {
            self.cursor = None;
        }
        let free = !self.is_computers_turn() && !self.field.is_over();
        if let Some(p) = over.filter(|_| hit.clicked && free) {
            self.play(p);
        }
        let c = board.cell;
        let theme = &ui.ctx.theme;
        let [light, dark] = table::squares(theme);
        let ground = if theme.dark { dark } else { light.lerp(dark, 0.45) };
        let (line, accent) = (Color::BLACK.alpha(if theme.dark { 0.45 } else { 0.35 }), theme.accent);
        ui.painter().fill(board.rect, table::ROUND, ground);
        let center = |p: usize| board.place(p % SIDE, p / SIDE).center();
        let (first, last) = (center(0), center(PLACES - 1));
        for i in 0..SIDE {
            let p = center(i * SIDE + i);
            for (from, to) in [(vec2(first.x, p.y), vec2(last.x, p.y)), (vec2(p.x, first.y), vec2(p.x, last.y))] {
                let r = Rect::from_min_max(vec2(from.x.floor(), from.y.floor()), vec2(to.x.floor() + 1.0, to.y.floor() + 1.0));
                ui.painter().fill(r, Corners::Sharp, line);
            }
        }
        for p in [(3, 3), (11, 3), (7, 7), (3, 11), (11, 11)].map(|(x, y)| y * SIDE + x) {
            table::dot(&mut ui.painter(), center(p), (0.18 * c).max(5.0), line);
        }
        let id = ui.id().with(("stone", self.step));
        for p in 0..PLACES {
            let scale = if self.past.last() == Some(&p) { table::pop(ui, id) } else { 1.0 };
            match self.field.at(p) {
                0 if over == Some(p) && free => stone(ui, center(p), 0.86 * c, self.turn(), 0.45),
                0 => {}
                side => stone(ui, center(p), 0.86 * c * scale, side, 1.0),
            }
        }
        if let Some(&p) = self.past.last().filter(|_| self.field.winner.is_none()) {
            table::dot(&mut ui.painter(), center(p), 0.24 * c, accent);
        }
        for p in self.field.five().into_iter().filter(|_| self.field.winner.is_some()) {
            let r = Rect::from_center_size(center(p), Vec2::splat(0.92 * c));
            ui.painter().stroke(r, Corners::Round(0.46 * c), (0.1 * c).max(2.0), accent);
        }
        if let Some(p) = self.cursor {
            table::mark(ui, board.place(p % SIDE, p / SIDE));
        }
    }
}

fn stone(ui: &mut Ui, at: Vec2, size: f32, side: u8, opacity: f32) {
    let (top, low) = if side == BLACK { (Color::hex(0x55555c), Color::hex(0x17171b)) } else { (Color::WHITE, Color::hex(0xd6d1c8)) };
    let r = Rect::from_center_size(at, Vec2::splat(size));
    let round = Corners::Round(0.5 * size);
    ui.faded(opacity, |ui| {
        let mut p = ui.painter();
        p.fill(r.translate(vec2(0.0, 0.05 * size)), round, Color::BLACK.alpha(0.3));
        p.fill(r, round, Paint::vertical(top, low));
    });
}

/// Answers a command in the terminal, and writes the same to the log.
fn command(args: &[String]) -> i32 {
    match answer(args) {
        Some(Ok(s)) => {
            println!("gomoku: {s}");
            log(&s);
            0
        }
        Some(Err(s)) => {
            println!("gomoku: refused: {s}");
            log(&format!("refused: {s}"));
            1
        }
        None => {
            println!("usage: gomoku [--play PLACE... | --best LEVEL PLACE... | --duel LEVEL SEED]");
            2
        }
    }
}

fn answer(args: &[String]) -> Option<Result<String, String>> {
    let arg = |i: usize| args.get(i).map(String::as_str);
    let level = || rules::LEVELS.iter().position(|l| Some(*l) == arg(1)).ok_or_else(|| "the levels are easy, medium and hard".to_owned());
    let put = |places: &[String]| -> Result<Field, String> {
        let mut f = Field::new();
        for (i, s) in places.iter().enumerate() {
            let side = if i % 2 == 0 { BLACK } else { WHITE };
            let p = rules::parse(s).ok_or_else(|| format!("there is no place \"{s}\" (a1 to o15)"))?;
            if !f.put(p, side) {
                return Err(format!("stone {} cannot go to {s}", i + 1));
            }
        }
        Ok(f)
    };
    let end = |w: Option<u8>| ["nobody has five", "black wins", "white wins"][usize::from(w.unwrap_or(0))];
    Some(match arg(0)? {
        "--play" if args.len() > 1 => put(&args[1..]).map(|f| format!("{} stones: {}", f.stones, end(f.winner))),
        "--best" => level().and_then(|level| {
            let f = put(&args[2..])?;
            let side = if f.stones.is_multiple_of(2) { BLACK } else { WHITE };
            best_move(&f, side, level, 1, &now).map(|p| format!("best move {}", rules::name(p))).ok_or("the game is over".into())
        }),
        "--duel" => level().map(|level| {
            let (won, n) = rules::duel([level; 2], arg(2).and_then(|s| s.parse().ok()).unwrap_or(1), &now);
            format!("duel: {} after {n} stones", end(won))
        }),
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
    App::new(tr("Five in a Row")).size(660.0, 640.0).run_program(Gomoku::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(line: &str) -> Option<Result<String, String>> {
        answer(&line.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn undo_goes_back_to_the_turn_of_the_user() {
        let mut g = Gomoku::new();
        g.play(112);
        assert!(g.is_computers_turn());
        g.play(113);
        g.undo();
        assert_eq!((g.past.len(), g.field.stones), (0, 0));
        g.play(112);
        g.play(113);
        g.start();
        assert_eq!((g.past.len(), g.field.stones), (0, 0));
        g.undo();
        assert_eq!((g.past.as_slice(), g.field.stones, g.is_computers_turn()), (&[112, 113][..], 2, false), "a new game by mistake");
    }

    #[test]
    fn a_taken_place_changes_nothing() {
        let mut g = Gomoku::new();
        g.mode = 3;
        g.play(5);
        g.play(5);
        assert_eq!((g.past.len(), g.turn()), (1, WHITE));
    }

    #[test]
    fn the_computer_begins_when_the_user_is_white() {
        let mut g = Gomoku::new();
        g.turn_round();
        assert!(g.is_computers_turn());
        g.play(112);
        g.play(98);
        g.play(99);
        g.undo();
        assert_eq!((g.past.len(), g.is_computers_turn()), (1, false));
    }

    #[test]
    fn the_lines_that_the_tests_of_the_system_wait_for() {
        assert_eq!(ask("--play h8 a1 i8 a2 j8 a3 k8 a4 l8"), Some(Ok("9 stones: black wins".into())));
        assert_eq!(ask("--play h8 h8"), Some(Err("stone 2 cannot go to h8".into())));
        assert_eq!(ask("--play z9"), Some(Err("there is no place \"z9\" (a1 to o15)".into())));
        assert_eq!(ask("--best medium h8 a1 i8 a2 j8 a3 k8 g8"), Some(Ok("best move l8".into())));
        assert_eq!(ask("--best silly"), Some(Err("the levels are easy, medium and hard".into())));
        assert!(matches!(ask("--duel easy 2"), Some(Ok(s)) if s.starts_with("duel: ")));
        assert_eq!([ask(""), ask("--play"), ask("--what")], [None, None, None]);
    }
}
