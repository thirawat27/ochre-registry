//! Picture Slide: tiles that have to get back into order, with numbers or a picture on them.
//!
//! From a terminal: `slide --shuffle SIZE SEED` prints a mixture, `slide --play SIZE SEED MOVES`
//! plays with the letters l, r, u and d, `slide --picture FILE` tells whether a file can be used.

mod pictures;
#[path = "../../chess/src/table.rs"]
mod table;
mod tiles;

use std::sync::mpsc::{Receiver, Sender, channel};

use alovira::prelude::*;
use alovira::{FileDialog, ImageId, Key, Outline, icons, waker};

use table::{Act, Board, Choice, Plate, Rng, Tool, Tools, Watch, minutes, now};
use tiles::{SIZES, Tiles};

/// Fewest moves and least time for each size, then size and picture of the last game.
const BEST: &str = "/home/.slide";
/// The path of the own picture.
const OWN: &str = "/home/.slide-picture";
const ENDINGS: [&str; 5] = ["png", "jpg", "jpeg", "bmp", "gif"];

/// What is on the tiles.
const NUMBERS: usize = 0;
const FILE: usize = pictures::DRAWN + 1;

fn log(s: &str) {
    rt::log(&format!("slide: {s}"));
}

struct Slide {
    tiles: Tiles,
    /// Where each tile is drawn, in squares. It follows the place where it lies.
    shown: Vec<Vec2>,
    /// The places before each move.
    past: Vec<Tiles>,
    moves: u64,
    watch: Watch,
    best: Vec<Option<u64>>,
    record: bool,
    /// Numbers, a drawn picture, or the file.
    face: usize,
    path: Option<String>,
    picture: Option<ImageId>,
    /// Pictures that a thread made, with their number.
    news: (Sender<Made>, Receiver<Made>),
    question: usize,
    /// The original lies over the tiles.
    peek: bool,
    numbered: bool,
    wrong: Option<String>,
}

/// The number of a picture, and its pixels or what is wrong.
type Made = (usize, Result<Vec<u8>, String>);

impl Slide {
    fn new() -> Self {
        let best = table::read_best(BEST, 8);
        let kept = |i: usize, most: usize, usual: usize| best[i].map_or(usual, |v| v as usize).min(most);
        let (size, mut face) = (kept(6, 2, 0), kept(7, FILE, 1));
        let path = std::fs::read_to_string(OWN).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        if face == FILE && path.is_none() {
            face = 1;
        }
        let tiles = Tiles::solved(SIZES[size]);
        let mut s = Self {
            shown: Vec::new(),
            tiles,
            past: Vec::new(),
            moves: 0,
            watch: Watch::default(),
            best,
            record: false,
            face,
            path,
            picture: None,
            news: channel(),
            question: 0,
            peek: false,
            numbered: false,
            wrong: None,
        };
        s.start(SIZES[size]);
        s.make();
        log("ready");
        s
    }

    fn start(&mut self, n: usize) {
        self.tiles = Tiles::shuffled(n, &mut Rng(table::seed()));
        self.shown = (0..n * n).map(|t| self.place(t)).collect();
        (self.past, self.moves, self.watch, self.record, self.peek) = (Vec::new(), 0, Watch::default(), false, false);
        self.keep(6, self.size() as u64);
        log(&format!("new game {n}x{n}"));
    }

    fn size(&self) -> usize {
        self.tiles.n - SIZES[0]
    }

    fn keep(&mut self, i: usize, v: u64) {
        if self.best[i] != Some(v) {
            self.best[i] = Some(v);
            table::write_best(BEST, &self.best);
        }
    }

    /// Where a tile lies, in squares.
    fn place(&self, tile: usize) -> Vec2 {
        let i = self.tiles.at.iter().position(|&t| usize::from(t) == tile).unwrap_or(0);
        vec2((i % self.tiles.n) as f32, (i / self.tiles.n) as f32)
    }

    /// Makes the picture in a thread.
    fn make(&mut self) {
        self.question += 1;
        if self.face == NUMBERS {
            return;
        }
        let (question, face, path, tell) = (self.question, self.face, self.path.clone(), self.news.0.clone());
        std::thread::spawn(move || {
            let made = if face == FILE { pictures::load(&path.unwrap_or_default()) } else { Ok(pictures::draw(face - 1)) };
            _ = tell.send((question, made));
            waker().wake();
        });
    }

    fn choose_face(&mut self, ctx: &mut Context, face: usize) {
        if face == FILE {
            // Another one can be chosen at any time.
            let folder = if std::path::Path::new("/home/Pictures").is_dir() { "/home/Pictures" } else { "/home" };
            return ctx.choose_files(FileDialog::open("picture").title(tr("Choose a picture")).kind(tr("Pictures"), &ENDINGS).starts_in(folder));
        }
        self.face = face;
        self.keep(7, face as u64);
        self.make();
    }

    fn hear(&mut self, ctx: &mut Context) {
        let dropped = ctx.input.files.first().cloned();
        if let Some(p) = ctx.chosen_files("picture").and_then(|v| v.into_iter().next()).or(dropped) {
            self.path = Some(p.to_string_lossy().into_owned());
            self.face = FILE;
            self.make();
        }
        while let Ok((question, made)) = self.news.1.try_recv() {
            if question != self.question {
                continue;
            }
            match made {
                Ok(rgba) => {
                    let side = pictures::SIDE as u32;
                    if let Some(old) = self.picture.take() {
                        ctx.remove_image(old);
                    }
                    self.picture = ctx.add_image(side, side, rgba);
                    if self.face == FILE {
                        _ = std::fs::write(OWN, self.path.as_deref().unwrap_or_default());
                        self.keep(7, FILE as u64);
                    }
                    log(&format!("picture {}", self.face));
                }
                Err(e) => {
                    log(&format!("cannot use the picture: {e}"));
                    self.wrong = self.path.take();
                    self.face = NUMBERS;
                }
            }
        }
    }

    fn slide(&mut self, how: impl Fn(&mut Tiles) -> usize) {
        if self.tiles.is_solved() || self.peek {
            return;
        }
        let before = self.tiles.clone();
        if how(&mut self.tiles) == 0 {
            return;
        }
        self.past.push(before);
        self.moves += 1;
        self.watch.run(now());
        if self.tiles.is_solved() {
            self.watch.stop(now());
            self.win();
        }
    }

    fn win(&mut self) {
        let (size, seconds) = (self.size(), self.watch.read(now()) / 1000);
        let before = self.best[size];
        self.record = before.is_none_or(|b| self.moves < b);
        let least = self.best[3 + size].map_or(seconds, |b| b.min(seconds));
        self.best[3 + size] = Some(least);
        self.keep(size, before.map_or(self.moves, |b| b.min(self.moves)));
        table::write_best(BEST, &self.best);
        log(&format!("solved {0}x{0} in {1} moves", self.tiles.n, self.moves));
        alovira::sound::play("done");
    }

    fn undo(&mut self) {
        if !self.tiles.is_solved()
            && let Some(t) = self.past.pop()
        {
            self.tiles = t;
            self.moves -= 1;
        }
    }

    fn keys(&mut self, ui: &mut Ui) {
        if ui.ctx.has_keyboard() && ui.ctx.input.take_shortcut('z') {
            self.undo();
        }
        if self.peek && ui.ctx.take_escape() {
            self.peek = false;
        }
        table::leave(ui);
        for k in table::keys(ui) {
            match k {
                Key::Char('n') => self.start(self.tiles.n),
                Key::Enter | Key::Space if self.tiles.is_solved() => self.start(self.tiles.n),
                Key::Char('p') if self.face != NUMBERS => self.peek = !self.peek,
                Key::Char('i') if self.face != NUMBERS => self.numbered = !self.numbered,
                k => {
                    if let Some(d) = table::arrow(k) {
                        self.slide(|t| t.step(d));
                    }
                }
            }
        }
    }

    /// Moves what is drawn towards where it lies.
    fn follow(&mut self, ui: &mut Ui) {
        let k = if ui.ctx.theme.reduce_motion { 1.0 } else { 1.0 - (-22.0 * ui.ctx.dt()).exp() };
        for t in 0..self.shown.len() {
            let to = self.place(t);
            let d = to - self.shown[t];
            if d == Vec2::ZERO {
                continue;
            }
            self.shown[t] = if d.x.abs() + d.y.abs() < 0.004 { to } else { self.shown[t] + d * k };
            ui.ctx.request_repaint();
        }
    }

    fn figures(&self) -> [(&'static str, String); 3] {
        let best = self.best[self.size()].map_or("–".into(), |b| b.to_string());
        [(tr("Time"), minutes(self.watch.read(now()))), (tr("Moves"), self.moves.to_string()), (tr("Best"), best)]
    }
}

impl Program for Slide {
    fn header(&mut self, ui: &mut Ui) {
        let faces = [tr("Numbers"), tr("Mountains"), tr("Balloons"), tr("Garden"), tr("Own picture…")];
        let choices = [
            Choice { name: tr("Size"), options: &["3 × 3", "4 × 4", "5 × 5"], chosen: self.size() },
            Choice { name: tr("Picture"), options: &faces, chosen: self.face },
        ];
        let on = self.face != NUMBERS;
        let more = [
            Tool { icon: if self.peek { icons::EYE_OFF } else { Icon::Eye }, name: tr("Show the picture"), keys: "P", on },
            Tool { icon: icons::HASH, name: tr("Show numbers"), keys: "I", on },
        ];
        let undo = !self.past.is_empty() && !self.tiles.is_solved();
        match (Tools { figures: &self.figures(), choices: &choices, more: &more, undo: Some(undo) }).show(ui) {
            Some(Act::Undo) => self.undo(),
            Some(Act::Choose(0, k)) => self.start(SIZES[k]),
            Some(Act::Choose(_, k)) => self.choose_face(ui.ctx, k),
            Some(Act::Tool(0)) => self.peek = !self.peek,
            Some(Act::Tool(_)) => self.numbered = !self.numbered,
            Some(Act::New) => self.start(self.tiles.n),
            None => {}
        }
    }

    fn ui(&mut self, ui: &mut Ui) {
        self.hear(ui.ctx);
        self.keys(ui);
        self.follow(ui);
        self.watch.tick(ui, now());
        let room = table::room(ui, &self.figures());
        let n = self.tiles.n;
        let board = Board::fit(room.shrink(4.0), n, n);
        self.board(ui, &board);
        if self.tiles.is_solved() {
            let mut text = format!("{}: {} · {}: {}", tr("Time"), minutes(self.watch.read(now())), tr("Moves"), self.moves);
            if self.record {
                text += &format!(" · {}", tr("a new best"));
            }
            if (Plate { icon: icons::TROPHY, title: tr("Solved!"), text: &text, button: tr("New game") }).show(ui, room) {
                self.start(n);
            }
        }
        let mut open = self.wrong.is_some();
        let text = self.wrong.clone().unwrap_or_default();
        ui.alert(&mut open, tr("Cannot open the picture"), &text, &[tr("OK")]);
        if !open {
            self.wrong = None;
        }
    }
}

impl Slide {
    fn board(&mut self, ui: &mut Ui, board: &Board) {
        board.tray(ui);
        let hit = ui.interact(ui.id().with("board"), board.rect, Sense::Press);
        let over = hit.pointer.filter(|_| hit.hovered).and_then(|p| board.square(p)).map(|(x, y)| y * board.columns + x);
        if let Some(p) = over.filter(|_| hit.pressed) {
            if self.peek {
                self.peek = false;
            } else {
                self.slide(|t| t.push(p));
            }
        }
        let n = self.tiles.n;
        let last = n * n - 1;
        let solved = self.tiles.is_solved();
        let picture = self.picture.filter(|_| self.face != NUMBERS);
        if let Some(p) = picture.filter(|_| self.peek) {
            return ui.painter().image(board.rect, table::ROUND, p);
        }
        let theme = &ui.ctx.theme;
        let [_, tile] = table::squares(theme);
        let (paper, accent) = (table::paper(theme), theme.accent);
        let ink = if theme.dark { Color::WHITE } else { Color::hex(0x2a2430) };
        let free = self.tiles.hole();
        let can = |i: usize| i != free && (i % n == free % n || i / n == free / n);
        let c = board.cell;
        for (t, at) in self.shown.iter().enumerate().filter(|(t, _)| *t != last || solved && picture.is_some()) {
            let gap = if solved && picture.is_some() { 0.0 } else { 1.5 };
            let r = board.at(at.x, at.y).shrink(gap);
            let corners = if gap == 0.0 { Corners::Sharp } else { Corners::Round((0.08 * c).min(12.0)) };
            let bright = over.is_some_and(|i| can(i) && usize::from(self.tiles.at[i]) == t) && !solved;
            if let Some(p) = picture {
                let part = rect((t % n) as f32 / n as f32, (t / n) as f32 / n as f32, 1.0 / n as f32, 1.0 / n as f32);
                let mut painter = ui.painter().inside(Outline::new(board.rect, table::ROUND));
                painter.image_part(r, corners, p, part, Color::WHITE);
                if gap > 0.0 {
                    painter.stroke(r, corners, 1.0, Color::WHITE.alpha(if bright { 0.9 } else { 0.22 }));
                }
                if self.numbered && !solved {
                    let badge = Rect::from_min_size(r.min + Vec2::splat(6.0), Vec2::splat((0.26 * c).clamp(18.0, 30.0)));
                    ui.painter().fill(badge, Corners::Round(0.5 * badge.width()), Color::BLACK.alpha(0.55));
                    table::label(ui, badge, &(t + 1).to_string(), 0.5 * badge.width(), Weight::Bold, Color::WHITE, 1.0);
                }
                continue;
            }
            // Tiles in their place are filled, so that the progress shows.
            let home = self.place(t) == vec2((t % n) as f32, (t / n) as f32);
            let mut fill = if home { tile } else { paper.lerp(tile, 0.22) };
            if bright {
                fill = fill.lerp(accent, 0.3);
            }
            ui.painter().fill(r.translate(vec2(0.0, 0.02 * c)), corners, fill.lerp(Color::BLACK, 0.3));
            ui.painter().fill(r, corners, Paint::vertical(fill.lerp(Color::WHITE, 0.12), fill));
            table::label(ui, r, &(t + 1).to_string(), 0.4 * c, Weight::Bold, ink, 1.0);
        }
    }
}

/// Answers a command in the terminal, and writes the same to the log.
fn command(args: &[String]) -> i32 {
    match answer(args) {
        Some(Ok(s)) => {
            println!("slide: {s}");
            log(&s);
            0
        }
        Some(Err(s)) => {
            println!("slide: refused: {s}");
            log(&format!("refused: {s}"));
            1
        }
        None => {
            println!("usage: slide [--shuffle SIZE SEED | --play SIZE SEED MOVES | --picture FILE]");
            2
        }
    }
}

fn answer(args: &[String]) -> Option<Result<String, String>> {
    let arg = |i: usize| args.get(i).map(String::as_str);
    let begin = || {
        let n = arg(1).and_then(|s| s.parse().ok()).filter(|n| SIZES.contains(n)).ok_or("the sizes are 3, 4 and 5")?;
        let seed: u64 = arg(2).and_then(|s| s.parse().ok()).ok_or("say a number for the mixture")?;
        Ok::<Tiles, String>(Tiles::shuffled(n, &mut Rng(seed | 1)))
    };
    Some(match arg(0)? {
        "--shuffle" => begin().map(|t| t.text()),
        "--play" => begin().and_then(|mut t| {
            for (i, m) in arg(3).unwrap_or_default().chars().enumerate() {
                let way = match m {
                    'l' => (-1, 0),
                    'r' => (1, 0),
                    'u' => (0, -1),
                    'd' => (0, 1),
                    _ => return Err(format!("\"{m}\" is no move (l, r, u, d)")),
                };
                if t.step(way) == 0 {
                    return Err(format!("move {} \"{m}\" is not possible", i + 1));
                }
            }
            Ok(format!("{}{}", t.text(), if t.is_solved() { ", solved" } else { "" }))
        }),
        "--picture" => pictures::load(arg(1)?).map(|p| format!("picture with {} colors", p.chunks(4).collect::<std::collections::HashSet<_>>().len())),
        _ => return None,
    })
}

pub fn main() {
    alovira::add_words(include_str!("th.txt"));
    let args = rt::args();
    if !args.is_empty() {
        std::process::exit(command(&args));
    }
    App::new(tr("Picture Slide")).size(680.0, 640.0).run_program(Slide::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(line: &str) -> Option<Result<String, String>> {
        answer(&line.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn the_lines_that_the_tests_of_the_system_wait_for() {
        let Some(Ok(s)) = ask("--shuffle 3 7") else { panic!("a mixture") };
        assert_eq!(s.split(" / ").count(), 3);
        assert_eq!(ask("--play 3 7"), Some(Ok(s)), "no moves");
        assert_eq!(ask("--play 3 7 x"), Some(Err("\"x\" is no move (l, r, u, d)".into())));
        assert_eq!(ask("--play 3 7 llll"), Some(Err(format!("move {} \"l\" is not possible", first_wall()))));
        assert_eq!(ask("--shuffle 6 1"), Some(Err("the sizes are 3, 4 and 5".into())));
        assert_eq!([ask(""), ask("--what"), ask("--picture")], [None, None, None]);
        assert!(matches!(ask("--picture /no/file"), Some(Err(_))));
    }

    /// How many tiles right of the free place can go left, plus one.
    fn first_wall() -> usize {
        3 - Tiles::shuffled(3, &mut Rng(7)).hole() % 3
    }

    fn game() -> Slide {
        let mut s = Slide::new();
        s.start(3);
        s
    }

    #[test]
    fn undo_goes_back_and_a_solved_game_ends() {
        let mut s = game();
        let first = s.tiles.clone();
        let near = if s.tiles.hole().is_multiple_of(3) { s.tiles.hole() + 1 } else { s.tiles.hole() - 1 };
        s.slide(|t| t.push(near));
        assert_eq!((s.moves, s.past.len()), (1, 1));
        s.undo();
        assert_eq!((s.moves, &s.tiles), (0, &first));
        s.tiles = Tiles::solved(3);
        s.tiles.push(7);
        s.slide(|t| t.push(8));
        assert!(s.tiles.is_solved() && !s.watch.is_running() && s.best[0].is_some());
        s.undo();
        s.slide(|t| t.push(7));
        assert!(s.tiles.is_solved(), "a solved one stays");
    }

    #[test]
    fn nothing_moves_under_the_original() {
        let mut s = game();
        s.peek = true;
        s.slide(|t| t.step((1, 0)) + t.step((-1, 0)));
        assert_eq!(s.moves, 0);
    }
}
