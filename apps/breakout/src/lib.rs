//! Breakout: a ball, a bat and walls of bricks. The pointer or the arrow keys move the bat.
//!
//! From a terminal: `breakout --play LEVEL SEED SECONDS` lets the game play by itself.

mod game;
#[path = "../../chess/src/table.rs"]
mod table;
mod tones;

use abi::{ev, key};
use alovira::prelude::*;
use alovira::{Key, Outline, icons};

use game::{BALL, BAT, BAT_HIGH, BRICK, Brick, DROP, Event, Game, HIGH, Power, Stage, WIDE};
use table::{Act, Plate, Tool, Tools};
use tones::{Tones, noise, tone};

const BEST: &str = "/home/.breakout";
/// Speed of the bat with the keys.
const FAST: f32 = 560.0;
/// Seconds that a spark is seen.
const SPARK: f32 = 0.5;

fn log(s: &str) {
    rt::log(&format!("breakout: {s}"));
}

struct Spark {
    at: Vec2,
    way: Vec2,
    age: f32,
    /// One of the five colors, or none for gray.
    hue: Option<u8>,
}

struct Breakout {
    game: Game,
    paused: bool,
    /// Best score, and the highest level.
    best: Vec<Option<u64>>,
    record: bool,
    sparks: Vec<Spark>,
    /// The keys for left and right are down.
    held: [bool; 2],
    tones: Tones,
    /// Number of the level that was begun, for its name to come up.
    begun: u64,
}

impl Breakout {
    fn new() -> Self {
        log("ready");
        Self {
            game: Game::new(0, table::seed()),
            paused: false,
            best: table::read_best(BEST, 2),
            record: false,
            sparks: Vec::new(),
            held: [false; 2],
            tones: Tones::new(),
            begun: 0,
        }
    }

    fn start(&mut self) {
        self.game = Game::new(0, table::seed());
        (self.paused, self.record, self.sparks) = (false, false, Vec::new());
        self.begun += 1;
        log("new game");
    }

    /// Launches the ball, pauses and goes on, or begins the next game.
    fn toggle(&mut self) {
        match self.game.stage {
            _ if self.paused => self.paused = false,
            Stage::Held => self.game.launch(),
            Stage::Flying => self.paused = true,
            Stage::Over => self.start(),
        }
    }

    fn keys(&mut self, ui: &mut Ui) {
        if self.paused && ui.ctx.take_escape() {
            self.paused = false;
        }
        table::leave(ui);
        for k in table::keys(ui) {
            match k {
                Key::Space | Key::Up | Key::Char('w') if self.game.stage == Stage::Held => self.game.launch(),
                Key::Char('p') | Key::Space => self.toggle(),
                Key::Char('m') => self.tones.on = !self.tones.on,
                // Not in the middle of a game, where it would be a slip.
                Key::Char('n') | Key::Enter if self.game.stage == Stage::Over => self.start(),
                Key::Enter => self.toggle(),
                _ => {}
            }
        }
    }

    fn step(&mut self, ui: &mut Ui) {
        if !ui.ctx.input.focused || !ui.ctx.has_keyboard() {
            self.held = [false; 2];
            self.paused |= self.game.stage == Stage::Flying;
        }
        let dt = ui.ctx.dt();
        let way = f32::from(self.held[1]) - f32::from(self.held[0]);
        if way != 0.0 && !self.paused {
            self.game.move_to(self.game.bat + way * FAST * dt);
            ui.ctx.request_repaint();
        }
        for s in &mut self.sparks {
            s.age += dt;
            s.at += s.way * dt;
            s.way.y += 500.0 * dt;
        }
        self.sparks.retain(|s| s.age < SPARK);
        if !self.sparks.is_empty() {
            ui.ctx.request_repaint();
        }
        if self.paused {
            return;
        }
        if self.game.stage == Stage::Flying {
            self.game.run(dt);
            ui.ctx.request_repaint();
        }
        let still = ui.ctx.theme.reduce_motion;
        for e in std::mem::take(&mut self.game.events) {
            self.hear(e, still);
        }
    }

    fn hear(&mut self, e: Event, still: bool) {
        let t = &self.tones;
        match e {
            Event::Edge => t.play(tone(320.0, 300.0, 40, 0.25)),
            Event::Bat => t.play(tone(220.0, 260.0, 60, 0.5)),
            Event::Knock => t.play(tone(900.0, 700.0, 50, 0.35)),
            Event::Broken((x, y), brick) => {
                let hue = if let Brick::Plain(n) = brick { Some(n) } else { None };
                t.play(tone(440.0 + 80.0 * f32::from(hue.unwrap_or(5)), 300.0, 80, 0.45));
                if !still {
                    let ways = [(-90.0, -120.0), (90.0, -120.0), (-50.0, -40.0), (50.0, -40.0), (-20.0, -170.0), (30.0, -150.0)];
                    self.sparks.extend(ways.map(|(dx, dy)| Spark { at: vec2(x + 0.12 * dx, y), way: vec2(dx, dy), age: 0.0, hue }));
                }
            }
            Event::Caught(_) => {
                t.play(tone(520.0, 1040.0, 160, 0.4));
            }
            Event::Lost => {
                t.play(tone(300.0, 70.0, 400, 0.6));
                t.play(noise(3000.0, 300.0, 200, 0.2));
                if self.game.stage == Stage::Over {
                    self.finish();
                }
            }
            Event::Cleared => {
                t.play(tone(520.0, 1560.0, 400, 0.5));
                self.begun += 1;
                log(&format!("level {}", self.game.level + 1));
                self.keep();
            }
        }
    }

    fn keep(&mut self) {
        self.record = self.game.score > self.best[0].unwrap_or(0);
        let level = self.game.level as u64 + 1;
        if self.record || Some(level) > self.best[1] {
            self.best = vec![Some(self.game.score.max(self.best[0].unwrap_or(0))), Some(level.max(self.best[1].unwrap_or(0)))];
            table::write_best(BEST, &self.best);
        }
    }

    fn finish(&mut self) {
        // What was a new best at the last level still is one.
        let before = self.record;
        self.keep();
        self.record |= before;
        log(&format!("game over: score {} on level {}", self.game.score, self.game.level + 1));
    }

    fn figures(&self) -> [(&'static str, String); 3] {
        let best = self.best[0].unwrap_or(0).max(self.game.score);
        [(tr("Score"), self.game.score.to_string()), (tr("Best"), best.to_string()), (tr("Level"), (self.game.level + 1).to_string())]
    }
}

impl Program for Breakout {
    fn header(&mut self, ui: &mut Ui) {
        let runs = self.game.stage == Stage::Flying && !self.paused;
        let (icon, name) = if runs { (Icon::Pause, tr("Pause")) } else { (Icon::Play, tr("Play")) };
        let sound = if self.tones.on { (icons::SPEAKER, tr("Sound off")) } else { (icons::SPEAKER_MUTE, tr("Sound on")) };
        let more = [Tool { icon, name, keys: "P", on: self.game.stage != Stage::Over }, Tool { icon: sound.0, name: sound.1, keys: "M", on: true }];
        match (Tools { figures: &self.figures(), more: &more, ..Tools::default() }).show(ui) {
            Some(Act::Tool(0)) => self.toggle(),
            Some(Act::Tool(_)) => self.tones.on = !self.tones.on,
            Some(_) => self.start(),
            None => {}
        }
    }

    fn system_event(&mut self, _ctx: &mut Context, e: &abi::Event) -> bool {
        let side = match e.code {
            c if c == key::LEFT || c == key::letter(b'a') => 0,
            c if c == key::RIGHT || c == key::letter(b'd') => 1,
            _ => return false,
        };
        match e.kind {
            ev::KEY_DOWN => self.held[side] = true,
            ev::KEY_UP => self.held[side] = false,
            _ => {}
        }
        false
    }

    fn ui(&mut self, ui: &mut Ui) {
        self.keys(ui);
        self.step(ui);
        let room = table::room(ui, &self.figures());
        let k = (room.width() / WIDE).min(room.height() / HIGH).max(0.1);
        let size = vec2((WIDE * k).round(), (HIGH * k).round());
        let field = Rect::from_min_size(vec2((room.center().x - 0.5 * size.x).round(), (room.center().y - 0.5 * size.y).round()), size);
        self.field(ui, field, k);
        let score = format!("{}: {}", tr("Score"), self.game.score);
        let over = if self.record { format!("{score} · {}", tr("a new best")) } else { score };
        let plate = match self.game.stage {
            Stage::Over => Plate { icon: icons::TROPHY, title: tr("Game over"), text: &over, button: tr("New game") },
            _ if self.paused => Plate { icon: Icon::Pause, title: tr("Paused"), text: tr("Space goes on."), button: tr("Resume") },
            _ => return,
        };
        // Not over what is steered.
        let upper = rect(room.min.x, room.min.y, room.width(), 0.66 * room.height());
        if plate.show(ui, upper) {
            self.toggle();
        }
    }
}

fn sign(p: Power) -> Icon {
    match p {
        Power::Wide => icons::ARROWS_HORIZONTAL,
        Power::Slow => icons::HOURGLASS_SOLID,
        Power::More => icons::PLUS,
        Power::Strong => icons::FLAME_SOLID,
        Power::Life => icons::HEART,
    }
}

impl Breakout {
    fn field(&mut self, ui: &mut Ui, field: Rect, k: f32) {
        let hit = ui.interact(ui.id().with("field"), field, Sense::Press);
        // The pointer leads as long as it moves, so that it does not fight with the keys.
        if let Some(p) = ui.ctx.input.pointer.filter(|_| ui.ctx.input.pointer_delta != Vec2::ZERO && !self.paused) {
            self.game.move_to((p.x - field.min.x) / k);
        }
        if hit.clicked && !self.paused && self.game.stage == Stage::Held {
            self.game.launch();
            ui.ctx.request_repaint();
        }
        let theme = &ui.ctx.theme;
        let (paper, ink, accent, dark) = (table::paper(theme), ui.surface.text(), theme.accent, theme.dark);
        let hues: [Color; 5] = table::hues(theme);
        let (success, danger) = (theme.success, theme.danger);
        let (faint, edge) = (ui.surface.secondary(), ui.surface.separator());
        let place = |x: f32, y: f32, w: f32, h: f32| Rect::from_center_size(field.min + vec2(x, y) * k, vec2(w, h) * k);
        let shape = Outline::new(field, table::ROUND);
        ui.painter().fill(field, table::ROUND, paper);
        ui.painter().stroke(field.expand(1.0), table::ROUND, 1.0, edge);
        for (i, b) in self.game.bricks.iter().enumerate().filter_map(|(i, b)| Some((i, (*b)?))) {
            let (x, y) = game::middle(i);
            // On whole pixels, or the gaps would be of different width.
            let (a, z) = (place(x - 0.5 * BRICK.0, y - 0.5 * BRICK.1, 0.0, 0.0).min, place(x + 0.5 * BRICK.0, y + 0.5 * BRICK.1, 0.0, 0.0).min);
            let r = Rect::from_min_max(vec2(a.x.round() + 1.0, a.y.round() + 1.0), vec2(z.x.round() - 1.0, z.y.round() - 1.0));
            let steel = if dark { Color::hex(0x8d8d99) } else { Color::hex(0x9a98a4) };
            let color = match b {
                Brick::Plain(n) => hues[usize::from(n)],
                Brick::Hard | Brick::Cracked => steel,
                Brick::Solid => steel.lerp(Color::BLACK, 0.5),
            };
            let corners = Corners::Round(3.0 * k);
            ui.painter().fill(r, corners, color.lerp(Color::BLACK, 0.28));
            let face = Rect::from_min_max(r.min, r.max - vec2(0.0, (2.5 * k).round()));
            ui.painter().fill(face, corners, Paint::vertical(color.lerp(Color::WHITE, 0.22), color));
            let c = face.center();
            match b {
                Brick::Hard => ui.painter().fill(Rect::from_center_size(c, vec2(18.0, 3.0) * k), Corners::Round(1.5 * k), Color::WHITE.alpha(0.55)),
                Brick::Cracked => {
                    let crack = [(-9.0, -5.0), (-3.0, 1.5), (3.0, -2.0), (8.0, 5.0)].map(|(x, y)| c + vec2(x, y) * k);
                    crack.windows(2).for_each(|w| ui.painter().line(w[0], w[1], 1.4 * k, Color::BLACK.alpha(0.6)));
                }
                Brick::Solid => {
                    for x in [-14.0, 14.0] {
                        table::dot(&mut ui.painter(), c + vec2(x * k, 0.0), 3.5 * k, Color::WHITE.alpha(0.45));
                    }
                }
                Brick::Plain(_) => {}
            }
        }
        for s in &self.sparks {
            let color = s.hue.map_or(faint, |h| hues[usize::from(h)]);
            let r = place(s.at.x, s.at.y, 5.0, 5.0);
            ui.painter().inside(shape).fill(r, Corners::Round(1.5 * k), color.alpha(1.0 - s.age / SPARK));
        }
        for f in &self.game.falling {
            let r = place(f.at.0, f.at.1, DROP.0, DROP.1);
            let color = if f.power == Power::Life { danger } else { success };
            ui.painter().inside(shape).fill(r, Corners::Round(0.5 * r.height()), color);
            ui.painter().inside(shape).icon(r.center(), 11.0 * k, sign(f.power), Color::WHITE);
        }
        let half = self.game.half();
        let bat = place(self.game.bat, BAT + 0.5 * BAT_HIGH, 2.0 * half, BAT_HIGH);
        let round = Corners::Round(0.5 * bat.height());
        ui.painter().shadow(bat, round, 6.0 * k, Color::BLACK.alpha(0.25));
        ui.painter().fill(bat, round, Paint::vertical(accent.lerp(Color::WHITE, 0.3), accent));
        let grip = Rect::from_center_size(bat.center(), vec2(bat.width() * 0.4, 2.0 * k));
        ui.painter().fill(grip, Corners::Round(k), Color::WHITE.alpha(0.5));
        for b in &self.game.balls {
            let c = field.min + vec2(b.at.0, b.at.1) * k;
            let strong = self.game.strong > 0.0;
            let color = if strong { danger } else { ink };
            if self.game.stage == Stage::Flying {
                for n in 1..4 {
                    let d = vec2(b.way.0, b.way.1) * (-6.0 * k * n as f32);
                    let size = 2.0 * BALL * k * (1.0 - 0.2 * n as f32);
                    let (c, tail) = (c + d, color.alpha(if strong { 0.35 } else { 0.14 } / n as f32));
                    ui.painter().inside(shape).fill(Rect::from_center_size(c, Vec2::splat(size)), Corners::Round(0.5 * size), tail);
                }
            }
            table::dot(&mut ui.painter().inside(shape), c, 2.0 * BALL * k, color);
        }
        // The lives, and the powers with the time that is left.
        for i in 0..self.game.lives {
            ui.painter().icon(field.min + vec2(18.0 + 18.0 * i as f32, 17.0) * k, 13.0 * k, icons::HEART, danger);
        }
        let g = &self.game;
        let running = [(Power::Wide, g.wide, 14.0), (Power::Slow, g.slow, 10.0), (Power::Strong, g.strong, 7.0)];
        for (i, (p, left, long)) in running.into_iter().filter(|r| r.1 > 0.0).enumerate() {
            let c = vec2(field.max.x, field.min.y) + vec2(-20.0 - 26.0 * i as f32, 17.0) * k;
            ui.painter().icon(c, 11.0 * k, sign(p), ink);
            ui.painter().arc(c, 9.5 * k, 2.0 * k, 0.0, std::f32::consts::TAU * left / long, [success; 2]);
        }
        if self.game.stage == Stage::Held && !self.paused {
            let line = |ui: &mut Ui, y: f32, text: &str, size: f32, weight: Weight, color: Color| {
                let l = ui.layout_text(text, &TextStyle::new(size).weight(weight), Some(field.width() - 24.0));
                ui.painter().text(vec2(field.center().x - 0.5 * l.size.x, field.min.y + y * k), &l, color);
            };
            let t = table::ease(ui, ui.id().with(("level", self.begun)), 1.0, Motion::SMOOTH);
            let size = (26.0 * k).clamp(16.0, 40.0);
            line(ui, 252.0 - 6.0 * (1.0 - t), &format!("{} {}", tr("Level"), self.game.level + 1), size, Weight::Bold, ink.alpha(t.clamp(0.0, 1.0)));
            let small = ui.ctx.theme.body_size;
            line(ui, 296.0, tr("Space or a click lets the ball go."), small, Weight::Regular, faint);
        }
    }
}

/// Answers a command in the terminal, and writes the same to the log.
fn command(args: &[String]) -> i32 {
    match answer(args) {
        Some(Ok(s)) => {
            println!("breakout: {s}");
            log(&s);
            0
        }
        Some(Err(s)) => {
            println!("breakout: refused: {s}");
            log(&format!("refused: {s}"));
            1
        }
        None => {
            println!("usage: breakout [--play LEVEL SEED SECONDS]");
            2
        }
    }
}

fn answer(args: &[String]) -> Option<Result<String, String>> {
    if args.first().map(String::as_str) != Some("--play") {
        return None;
    }
    let number = |i: usize| args.get(i).and_then(|s| s.parse::<u64>().ok());
    let Some(level) = number(1).filter(|l| (1..=game::LEVELS as u64).contains(l)) else {
        return Some(Err(format!("the levels are 1 to {}", game::LEVELS)));
    };
    let (Some(seed), Some(seconds)) = (number(2), number(3).filter(|s| (1..=3600).contains(s))) else {
        return Some(Err("say a number for the chance, and 1 to 3600 seconds".into()));
    };
    let mut g = Game::new(level as usize - 1, seed);
    let all = g.left();
    let mut frames = 0;
    while frames < seconds * 60 && g.level + 1 == level as usize && g.stage != Stage::Over {
        g.play_alone(1.0 / 60.0);
        g.events.clear();
        frames += 1;
    }
    let broken = if g.level + 1 == level as usize { all - g.left() } else { all };
    Some(Ok(format!("played level {level} for {} s: {broken} of {all} bricks, score {}", frames.div_ceil(60), g.score)))
}

pub fn main() {
    alovira::add_words(include_str!("th.txt"));
    let args = rt::args();
    if !args.is_empty() {
        std::process::exit(command(&args));
    }
    App::new(tr("Breakout")).size(820.0, 550.0).run_program(Breakout::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(line: &str) -> Option<Result<String, String>> {
        answer(&line.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn the_lines_that_the_tests_of_the_system_wait_for() {
        let Some(Ok(s)) = ask("--play 1 7 600") else { panic!("it plays") };
        assert!(s.starts_with("played level 1 for ") && s.contains(": 64 of 64 bricks, score "), "{s}");
        assert_eq!(ask("--play 99 1 1"), Some(Err("the levels are 1 to 12".into())));
        assert!(matches!(ask("--play 1 1"), Some(Err(_))) && ask("").is_none() && ask("--what").is_none());
    }

    #[test]
    fn one_key_does_the_next_thing() {
        let mut b = Breakout::new();
        b.toggle();
        assert!(b.game.stage == Stage::Flying && !b.paused);
        b.toggle();
        assert!(b.paused);
        b.toggle();
        assert!(!b.paused);
        b.game.stage = Stage::Over;
        b.toggle();
        assert!(b.game.stage == Stage::Held && b.game.score == 0);
    }

    #[test]
    fn every_power_has_a_sign() {
        for (i, a) in game::POWERS.into_iter().enumerate() {
            assert!(game::POWERS[..i].iter().all(|&b| sign(a) != sign(b)));
        }
    }
}
