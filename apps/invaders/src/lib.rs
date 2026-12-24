//! Star Defence: waves of drones, and one ship against them. The pointer or the arrow keys move the
//! ship, and it shoots as long as Space or a button of the mouse is down.
//!
//! From a terminal: `invaders --play WAVE SEED SECONDS` lets the game play by itself.

mod game;
#[path = "../../chess/src/table.rs"]
mod table;
#[path = "../../breakout/src/tones.rs"]
mod tones;

use abi::{ev, key};
use alovira::prelude::*;
use alovira::{Key, Outline, icons};

use game::{Event, Game, HIGH, Kind, Power, SHIP, WIDE};
use table::{Act, Plate, Rng, Tool, Tools};
use tones::{Tones, noise, tone};

const BEST: &str = "/home/.invaders";
/// Speed of the ship with the keys.
const FAST: f32 = 380.0;
const SPARK: f32 = 0.6;

// The shapes, drawn for this game: the front is down for drones and up for the ship.
const SHIP_SHAPE: Icon = Icon::solid("defender", "M12 1.5 14 8l1 5 7 5.5v2.5l-7-1.5-1 3h-4l-1-3L2 21v-2.5L9 13l1-5z");
const MOTH: Icon = Icon::solid("moth", "M12 5l2 3 7-5 1.5 9-5 5-3-2.5L12 20l-2.5-5.5-3 2.5-5-5L3 3l7 5z");
const DART: Icon = Icon::solid("dart", "M12 22.5 8.5 14 2 9.5 3 2l6 4.5h6L21 2l1 7.500-6.500 4.500z");
const CRAB: Icon = Icon::solid("crab", "M7 4h10l4 5v5l2 7-4.500-1L17 16h-2l-1.500 3h-3L9 16H7l-1.500 4L1 21l2-7V9z");
const MOTHER: Icon = Icon::solid(
    "mother",
    "M12 6c3 0 5 1.200 5.800 3 3.700.7 6 1.900 6 3.200 0 1.500-2.800 2.800-6.800 3.300L15.500 18h-7L7 15.500C3 15 .2 13.700.2 12.200.2 10.900 2.500 9.700 6.200 9 7 7.200 9 6 12 6z",
);

fn log(s: &str) {
    rt::log(&format!("invaders: {s}"));
}

struct Spark {
    at: Vec2,
    way: Vec2,
    age: f32,
    color: Color,
}

struct Star {
    at: Vec2,
    /// Nearer ones are faster and brighter.
    near: f32,
}

struct Invaders {
    game: Game,
    /// A game that has not begun waits for the user.
    begun: bool,
    paused: bool,
    best: Vec<Option<u64>>,
    record: bool,
    sparks: Vec<Spark>,
    stars: Vec<Star>,
    /// Left, right and fire.
    held: [bool; 3],
    tones: Tones,
    /// Seconds since the wave began, for its name.
    fresh: f32,
}

impl Invaders {
    fn new() -> Self {
        log("ready");
        let mut rng = Rng(77);
        let mut star = || Star { at: vec2(rng.below(640) as f32, rng.below(400) as f32), near: 0.25 + 0.01 * rng.below(75) as f32 };
        Self {
            game: Game::new(0, table::seed()),
            begun: false,
            paused: false,
            best: table::read_best(BEST, 2),
            record: false,
            sparks: Vec::new(),
            stars: (0..70).map(|_| star()).collect(),
            held: [false; 3],
            tones: Tones::new(),
            fresh: 0.0,
        }
    }

    fn start(&mut self) {
        self.game = Game::new(0, table::seed());
        (self.begun, self.paused, self.record, self.sparks, self.fresh) = (true, false, false, Vec::new(), 0.0);
        log("new game");
    }

    fn is_running(&self) -> bool {
        self.begun && !self.paused && !self.game.over
    }

    /// Begins, pauses and goes on.
    fn toggle(&mut self) {
        if !self.begun || self.game.over {
            self.start();
        } else {
            self.paused = !self.paused;
        }
    }

    fn keys(&mut self, ui: &mut Ui) {
        if self.paused && ui.ctx.take_escape() {
            self.paused = false;
        }
        table::leave(ui);
        for k in table::keys(ui) {
            match k {
                Key::Char('p') => self.toggle(),
                Key::Char('m') => self.tones.on = !self.tones.on,
                // Space shoots while the game runs. After its end it waits for the last shots.
                Key::Space if self.is_running() || self.game.over => {}
                Key::Enter | Key::Space => self.toggle(),
                Key::Char('n') if !self.is_running() => self.start(),
                _ => {}
            }
        }
    }

    fn step(&mut self, ui: &mut Ui, shoot: bool) {
        if !ui.ctx.input.focused || !ui.ctx.has_keyboard() {
            self.held = [false; 3];
            self.paused |= self.is_running();
        }
        let dt = ui.ctx.dt();
        for s in &mut self.sparks {
            s.age += dt;
            s.at += s.way * dt;
        }
        self.sparks.retain(|s| s.age < SPARK);
        if !self.sparks.is_empty() {
            ui.ctx.request_repaint();
        }
        if !self.is_running() {
            return;
        }
        self.fresh += dt;
        if !ui.ctx.theme.reduce_motion {
            for s in &mut self.stars {
                s.at.y = (s.at.y + 60.0 * s.near * s.near * dt) % HIGH;
            }
        }
        let way = f32::from(self.held[1]) - f32::from(self.held[0]);
        if way != 0.0 {
            self.game.move_to(self.game.ship + way * FAST * dt);
        }
        let fire = self.held[2] || shoot;
        self.game.run(dt, fire);
        ui.ctx.request_repaint();
        let hues: [Color; 5] = table::hues(&ui.ctx.theme);
        let still = ui.ctx.theme.reduce_motion;
        for e in std::mem::take(&mut self.game.events) {
            self.hear(e, &hues, still);
        }
    }

    fn burst(&mut self, at: (f32, f32), n: usize, fast: f32, color: Color) {
        for i in 0..n {
            let a = std::f32::consts::TAU * i as f32 / n as f32 + 0.3;
            let v = fast * (0.6 + 0.4 * ((i * 7 % 5) as f32 / 4.0));
            self.sparks.push(Spark { at: vec2(at.0, at.1), way: vec2(a.cos(), a.sin()) * v, age: 0.0, color });
        }
    }

    fn hear(&mut self, e: Event, hues: &[Color; 5], still: bool) {
        let t = &self.tones;
        match e {
            Event::Shot => t.play(tone(980.0, 320.0, 90, 0.18)),
            Event::EnemyShot => t.play(tone(260.0, 160.0, 90, 0.14)),
            Event::Hit => t.play(noise(6000.0, 3000.0, 40, 0.25)),
            Event::Broken(at, kind) => {
                let big = kind == Kind::Mother;
                t.play(noise(5000.0, 300.0, if big { 900 } else { 180 }, if big { 0.7 } else { 0.4 }));
                if !still {
                    self.burst(at, if big { 28 } else { 9 }, if big { 190.0 } else { 110.0 }, look(kind, hues).1);
                }
            }
            Event::Caught(_) => t.play(tone(520.0, 1040.0, 180, 0.4)),
            Event::ShieldLost => t.play(tone(700.0, 200.0, 250, 0.4)),
            Event::Lost(at) => {
                t.play(noise(3000.0, 100.0, 600, 0.6));
                t.play(tone(240.0, 50.0, 500, 0.5));
                if !still {
                    self.burst(at, 18, 150.0, Color::hex(0xffb35c));
                }
            }
            Event::Wave => {
                self.fresh = 0.0;
                t.play(tone(440.0, 880.0, 300, 0.4));
                log(&format!("wave {}", self.game.wave + 1));
                self.keep();
            }
            Event::Over => {
                self.keep();
                log(&format!("game over: score {} in wave {}", self.game.score, self.game.wave + 1));
            }
        }
    }

    fn keep(&mut self) {
        let (best, wave) = (self.best[0].unwrap_or(0), self.game.wave as u64 + 1);
        self.record |= self.game.score > best;
        if self.game.score > best || Some(wave) > self.best[1] {
            self.best = vec![Some(self.game.score.max(best)), Some(wave.max(self.best[1].unwrap_or(0)))];
            table::write_best(BEST, &self.best);
        }
    }

    fn figures(&self) -> [(&'static str, String); 3] {
        let best = self.best[0].unwrap_or(0).max(self.game.score);
        [(tr("Score"), self.game.score.to_string()), (tr("Best"), best.to_string()), (tr("Wave"), (self.game.wave + 1).to_string())]
    }
}

impl Program for Invaders {
    fn header(&mut self, ui: &mut Ui) {
        let (icon, name) = if self.is_running() { (Icon::Pause, tr("Pause")) } else { (Icon::Play, tr("Play")) };
        let sound = if self.tones.on { (icons::SPEAKER, tr("Sound off")) } else { (icons::SPEAKER_MUTE, tr("Sound on")) };
        let more = [Tool { icon, name, keys: "P", on: true }, Tool { icon: sound.0, name: sound.1, keys: "M", on: true }];
        match (Tools { figures: &self.figures(), more: &more, ..Tools::default() }).show(ui) {
            Some(Act::Tool(0)) => self.toggle(),
            Some(Act::Tool(_)) => self.tones.on = !self.tones.on,
            Some(_) => self.start(),
            None => {}
        }
    }

    fn system_event(&mut self, _ctx: &mut Context, e: &abi::Event) -> bool {
        let which = match e.code {
            c if c == key::LEFT || c == key::letter(b'a') => 0,
            c if c == key::RIGHT || c == key::letter(b'd') => 1,
            c if c == key::SPACE => 2,
            _ => return false,
        };
        match e.kind {
            ev::KEY_DOWN => self.held[which] = true,
            ev::KEY_UP => self.held[which] = false,
            _ => {}
        }
        false
    }

    fn ui(&mut self, ui: &mut Ui) {
        self.keys(ui);
        let room = table::room(ui, &self.figures());
        let k = (room.width() / WIDE).min(room.height() / HIGH).max(0.1);
        let size = vec2((WIDE * k).round(), (HIGH * k).round());
        let field = Rect::from_min_size(vec2((room.center().x - 0.5 * size.x).round(), (room.center().y - 0.5 * size.y).round()), size);
        let hit = ui.interact(ui.id().with("field"), field, Sense::Press);
        // The pointer leads as long as it moves, so that it does not fight with the keys.
        if let Some(p) = ui.ctx.input.pointer.filter(|_| ui.ctx.input.pointer_delta != Vec2::ZERO && self.is_running()) {
            self.game.move_to((p.x - field.min.x) / k);
        }
        self.step(ui, hit.held || hit.pressed);
        self.field(ui, field, k);
        let score = format!("{}: {}", tr("Score"), self.game.score);
        let over = if self.record { format!("{score} · {}", tr("a new best")) } else { score };
        let plate = if self.game.over {
            Plate { icon: icons::TROPHY, title: tr("Game over"), text: &over, button: tr("New game") }
        } else if self.paused {
            Plate { icon: Icon::Pause, title: tr("Paused"), text: tr("Enter goes on."), button: tr("Resume") }
        } else if !self.begun {
            Plate {
                icon: SHIP_SHAPE,
                title: tr("Star Defence"),
                text: tr("Move with the pointer or the arrow keys, and shoot with Space or a click."),
                button: tr("Start"),
            }
        } else {
            return;
        };
        // Not over what is steered.
        let upper = rect(room.min.x, room.min.y, room.width(), 0.66 * room.height());
        if plate.show(ui, upper) {
            self.toggle();
        }
    }
}

fn look(kind: Kind, hues: &[Color; 5]) -> (Icon, Color) {
    match kind {
        Kind::Moth => (MOTH, hues[2]),
        Kind::Dart => (DART, hues[0]),
        Kind::Crab => (CRAB, hues[3]),
        Kind::Mother => (MOTHER, hues[4]),
    }
}

fn sign(p: Power) -> Icon {
    match p {
        Power::Spread => icons::ARROWS_HORIZONTAL,
        Power::Rapid => icons::BOLT,
        Power::Shield => icons::SHIELD_SOLID,
        Power::Life => icons::HEART,
    }
}

impl Invaders {
    fn field(&self, ui: &mut Ui, field: Rect, k: f32) {
        let g = &self.game;
        let hues: [Color; 5] = table::hues(&ui.ctx.theme);
        let (success, danger, edge) = (ui.ctx.theme.success, ui.ctx.theme.danger, ui.surface.separator());
        let at = |(x, y): (f32, f32)| field.min + vec2(x, y) * k;
        let shape = Outline::new(field, table::ROUND);
        // Space is dark in both themes.
        ui.painter().fill(field, table::ROUND, Paint::vertical(Color::hex(0x0b0d1c), Color::hex(0x1b1836)));
        ui.painter().stroke(field.expand(1.0), table::ROUND, 1.0, edge);
        let mut p = ui.painter().inside(shape);
        for s in &self.stars {
            table::dot(&mut p, at((s.at.x, s.at.y)), (0.8 + 1.6 * s.near) * k, Color::WHITE.alpha(0.15 + 0.5 * s.near));
        }
        for s in &g.enemy {
            let r = Rect::from_center_size(at(s.at), Vec2::splat(7.0 * k));
            p.fill(r.expand(2.5 * k), Corners::Round(6.0 * k), danger.alpha(0.3));
            p.fill(r, Corners::Round(3.5 * k), danger.lerp(Color::WHITE, 0.45));
        }
        for s in &g.shots {
            let r = Rect::from_center_size(at(s.at), vec2(3.0, 13.0) * k);
            p.fill(r.expand(2.0 * k), Corners::Round(3.5 * k), Color::hex(0x7fd8ff).alpha(0.25));
            p.fill(r, Corners::Round(1.5 * k), Color::hex(0xd8f4ff));
        }
        for d in &g.drones {
            let (icon, color) = look(d.kind, &hues);
            let color = color.lerp(Color::WHITE, 0.25);
            let color = if d.flash < 0.08 { Color::WHITE } else { color };
            let c = at(d.at);
            p.icon(c, 2.3 * d.kind.size() * k, icon, color);
            if d.kind == Kind::Mother {
                for x in [-20.0, -7.0, 7.0, 20.0] {
                    table::dot(&mut p, c + vec2(x, 1.5) * k, 5.0 * k, Color::hex(0x1b1836).alpha(0.75));
                }
                let bar = Rect::from_center_size(c - vec2(0.0, 36.0 * k), vec2(80.0, 4.0) * k);
                p.fill(bar, Corners::Round(2.0 * k), Color::WHITE.alpha(0.2));
                let left = bar.width() * d.hits as f32 / d.most as f32;
                p.fill(Rect::from_min_size(bar.min, vec2(left, bar.height())), Corners::Round(2.0 * k), danger);
            } else {
                for x in [-3.0, 3.0] {
                    table::dot(&mut p, c + vec2(x, 0.5) * k, 3.0 * k, Color::hex(0x14132a));
                }
                if d.hits == 1 && d.most == 2 {
                    p.line(c + vec2(-7.0, -6.0) * k, c + vec2(5.0, 6.0) * k, 1.5 * k, Color::hex(0x14132a));
                }
            }
        }
        for (place, power) in &g.falling {
            let c = at(*place);
            table::dot(&mut p, c, 21.0 * k, if *power == Power::Life { danger } else { success });
            p.icon(c, 13.0 * k, sign(*power), Color::WHITE);
        }
        for s in &self.sparks {
            let size = 4.0 * k * (1.0 - 0.5 * s.age / SPARK);
            table::dot(&mut p, at((s.at.x, s.at.y)), size, s.color.lerp(Color::WHITE, 0.3).alpha(1.0 - s.age / SPARK));
        }
        if !g.over {
            let c = at((g.ship, SHIP));
            // A new ship blinks as long as it cannot be hit.
            let seen = if self.begun && g.safe > 0.0 && (g.safe * 6.0).fract() > 0.5 { 0.35 } else { 1.0 };
            if self.is_running() {
                let flame = 7.0 + 3.0 * (g.time * 40.0).sin();
                p.fill(
                    Rect::from_center_size(c + vec2(0.0, 13.0 + 0.5 * flame) * k, vec2(4.0, flame) * k),
                    Corners::Round(2.0 * k),
                    Color::hex(0xffb35c).alpha(0.9 * seen),
                );
            }
            p.icon(c, 30.0 * k, SHIP_SHAPE, Color::hex(0xe8f1ff).alpha(seen));
            table::dot(&mut p, c + vec2(0.0, -2.0) * k, 5.0 * k, Color::hex(0x4aa8ff).alpha(seen));
            if g.shield {
                let r = Rect::from_center_size(c, Vec2::splat(42.0 * k));
                p.fill(r, Corners::Round(21.0 * k), Color::hex(0x7fd8ff).alpha(0.12));
                p.stroke(r, Corners::Round(21.0 * k), 1.5 * k, Color::hex(0x7fd8ff).alpha(0.8));
            }
        }
        for i in 0..g.lives {
            p.icon(field.min + vec2(18.0 + 20.0 * i as f32, 382.0) * k, 14.0 * k, SHIP_SHAPE, Color::hex(0xe8f1ff).alpha(0.8));
        }
        let running = [(Power::Spread, g.spread), (Power::Rapid, g.rapid)];
        for (i, (power, left)) in running.into_iter().filter(|r| r.1 > 0.0).enumerate() {
            let c = field.max - vec2(20.0 + 26.0 * i as f32, 18.0) * k;
            p.icon(c, 11.0 * k, sign(power), Color::WHITE);
            p.arc(c, 9.5 * k, 2.0 * k, 0.0, std::f32::consts::TAU * left / 12.0, [success; 2]);
        }
        if self.is_running() && self.fresh < 1.8 {
            let fade = ((1.8 - self.fresh) / 0.4).clamp(0.0, 1.0);
            let text = if game::is_boss(g.wave) { tr("The mothership!").to_owned() } else { format!("{} {}", tr("Wave"), g.wave + 1) };
            let l = ui.layout_text(&text, &TextStyle::new((26.0 * k).clamp(16.0, 40.0)).weight(Weight::Bold), None);
            ui.painter().text(vec2(field.center().x - 0.5 * l.size.x, field.min.y + 226.0 * k), &l, Color::WHITE.alpha(fade));
        }
    }
}

/// Answers a command in the terminal, and writes the same to the log.
fn command(args: &[String]) -> i32 {
    match answer(args) {
        Some(Ok(s)) => {
            println!("invaders: {s}");
            log(&s);
            0
        }
        Some(Err(s)) => {
            println!("invaders: refused: {s}");
            log(&format!("refused: {s}"));
            1
        }
        None => {
            println!("usage: invaders [--play WAVE SEED SECONDS]");
            2
        }
    }
}

fn answer(args: &[String]) -> Option<Result<String, String>> {
    if args.first().map(String::as_str) != Some("--play") {
        return None;
    }
    let number = |i: usize| args.get(i).and_then(|s| s.parse::<u64>().ok());
    let (Some(wave), Some(seed), Some(seconds)) = (number(1).filter(|w| (1..=100).contains(w)), number(2), number(3).filter(|s| (1..=3600).contains(s))) else {
        return Some(Err("say a wave from 1 to 100, a number for the chance, and 1 to 3600 seconds".into()));
    };
    let mut g = Game::new(wave as usize - 1, seed);
    let mut frames = 0;
    while frames < seconds * 60 && !g.over {
        g.play_alone(1.0 / 60.0);
        g.events.clear();
        frames += 1;
    }
    Some(Ok(format!("played {} s from wave {wave} to {}: score {}, {} lives left", frames.div_ceil(60), g.wave + 1, g.score, g.lives)))
}

pub fn main() {
    alovira::add_words(include_str!("th.txt"));
    let args = rt::args();
    if !args.is_empty() {
        std::process::exit(command(&args));
    }
    App::new(tr("Star Defence")).size(820.0, 550.0).run_program(Invaders::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(line: &str) -> Option<Result<String, String>> {
        answer(&line.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn the_lines_that_the_tests_of_the_system_wait_for() {
        assert!(matches!(ask("--play 1 7 60"), Some(Ok(s)) if s.starts_with("played ") && s.contains(" from wave 1 to ")));
        assert_eq!(ask("--play 1 7 60"), ask("--play 1 7 60"), "the same chance, the same game");
        assert!(matches!(ask("--play 0 1 1"), Some(Err(_))) && ask("").is_none() && ask("--what").is_none());
    }

    #[test]
    fn it_waits_for_the_user_and_can_pause() {
        let mut v = Invaders::new();
        assert!(!v.is_running());
        v.toggle();
        assert!(v.is_running());
        v.toggle();
        assert!(v.paused && !v.is_running());
        v.toggle();
        v.game.over = true;
        v.toggle();
        assert!(v.is_running() && v.game.score == 0);
    }
}
