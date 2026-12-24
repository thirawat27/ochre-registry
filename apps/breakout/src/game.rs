//! The rules: walls of bricks, balls that bounce, and powers that fall out of the bricks.
//!
//! The field is 640 wide and 400 high, whatever the size of the window. It runs in steps of 1/240
//! second, so that a ball never jumps over anything.

use crate::table::Rng;

pub const WIDE: f32 = 640.0;
pub const HIGH: f32 = 400.0;
pub const COLUMNS: usize = 16;
pub const ROWS: usize = 12;
pub const BRICK: (f32, f32) = (40.0, 16.0);
/// Between the upper edge and the first row.
pub const TOP: f32 = 36.0;
pub const BALL: f32 = 5.5;
/// The bat: its upper edge, its height, and half of its width.
pub const BAT: f32 = 372.0;
pub const BAT_HIGH: f32 = 11.0;
const HALF: f32 = 44.0;
const HALF_WIDE: f32 = 70.0;
/// Of a power that falls.
pub const DROP: (f32, f32) = (30.0, 14.0);

const STEP: f32 = 1.0 / 240.0;
const LIVES: u32 = 3;
const MOST_LIVES: u32 = 5;
const MOST_BALLS: usize = 9;

/// The walls. `a` to `e` are plain bricks, `h` needs two hits, `s` never breaks.
const WALLS: [&[&str]; 12] = [
    &["................", "aaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbb", "cccccccccccccccc", "dddddddddddddddd"],
    &["a..............a", "bb............bb", "ccc..........ccc", "dddd........dddd", "eeeee......eeeee", "aaaaaa....aaaaaa"],
    &["..h..h....h..h..", "aa.bb.cccc.bb.aa", "aa.bb.cccc.bb.aa", "aa.bb.cccc.bb.aa", "aa.bb.cccc.bb.aa", "..h..h....h..h.."],
    &["......aaaa......", "....bbbbbbbb....", "..cchhccccHHcc..", "..cchhccccHHcc..", "..dddddddddddd..", "....e.e..e.e....", "...e..e..e..e..."],
    &["hhhhhhhhhhhhhhhh", "a.a.a.a.a.a.a.a.", ".b.b.b.b.b.b.b.b", "c.c.c.c.c.c.c.c.", ".d.d.d.d.d.d.d.d", "e.e.e.e.e.e.e.e."],
    &[
        "aaaaaaaaaaaaaaaa",
        "a..............a",
        "a.bbbbbbbbbbbb.a",
        "a.b..........b.a",
        "a.b.hhhhhhhh.b.a",
        "a.b..........b.a",
        "a.bbbbbbbbbbbb.a",
        "a..............a",
    ],
    &[
        ".......hh.......",
        "......abba......",
        ".....abccba.....",
        "....abcddcba....",
        "...abcdeedcba...",
        "....abcddcba....",
        ".....abccba.....",
        "......abba......",
        ".......hh.......",
    ],
    &["aa.bb.cc.dd.ee.a", "aa.bb.cc.dd.ee.a", "s..s..s..s..s..s", "bb.cc.dd.ee.aa.b", "bb.cc.dd.ee.aa.b", "................", "hh.hh.hh.hh.hh.h"],
    &[
        "ddd..........ddd",
        "d.d.hhhhhhhh.d.d",
        "ddd.h.cccc.h.ddd",
        "....h.cbbc.h....",
        "....h.cbbc.h....",
        "ddd.h.cccc.h.ddd",
        "d.d.hhhhhhhh.d.d",
        "ddd..........ddd",
    ],
    &[
        "abcdeabcdeabcdea",
        "................",
        "ssss..hhhh..ssss",
        "................",
        "bcdeabcdeabcdeab",
        "cdeabcdeabcdeabc",
        "................",
        "hh....ssss....hh",
    ],
    &[
        "h..............h",
        ".a....eeee....a.",
        "..b..e....e..b..",
        "...ce..hh..ec...",
        "...ec..hh..ce...",
        "..e..b....b..e..",
        ".e....aaaa....e.",
        "h..............h",
    ],
    &[
        "hhhhhhhhhhhhhhhh",
        "h.a.b.c..c.b.a.h",
        "h.a.b.c..c.b.a.h",
        "hhhhhhhhhhhhhhhh",
        "hs............sh",
        "h.d.e.a..a.e.d.h",
        "h.d.e.a..a.e.d.h",
        "hhhhhhhhhhhhhhhh",
    ],
];
pub const LEVELS: usize = WALLS.len();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brick {
    /// One of five colors.
    Plain(u8),
    Hard,
    /// A hard one after the first hit.
    Cracked,
    Solid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Wide,
    Slow,
    More,
    /// The ball goes through the bricks.
    Strong,
    Life,
}

pub const POWERS: [Power; 5] = [Power::Wide, Power::Slow, Power::More, Power::Strong, Power::Life];

#[derive(Clone, Copy, Debug)]
pub struct Ball {
    pub at: (f32, f32),
    /// Direction, 1 long.
    pub way: (f32, f32),
}

#[derive(Clone, Copy, Debug)]
pub struct Falling {
    pub at: (f32, f32),
    pub power: Power,
}

/// What happened, for the sound and the sparks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Edge,
    Bat,
    /// The middle of the brick, and what it was.
    Broken((f32, f32), Brick),
    Knock,
    Caught(Power),
    Lost,
    Cleared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The ball lies on the bat.
    Held,
    Flying,
    Over,
}

pub struct Game {
    pub level: usize,
    pub bricks: [Option<Brick>; COLUMNS * ROWS],
    pub bat: f32,
    pub balls: Vec<Ball>,
    pub falling: Vec<Falling>,
    pub stage: Stage,
    pub lives: u32,
    pub score: u64,
    /// Seconds that the powers go on.
    pub wide: f32,
    pub slow: f32,
    pub strong: f32,
    pub events: Vec<Event>,
    /// Bricks since the bat was touched: each is worth more.
    row: u64,
    /// Seconds without a broken brick.
    dull: f32,
    rest: f32,
    rng: Rng,
}

pub fn wall(level: usize) -> [Option<Brick>; COLUMNS * ROWS] {
    let mut all = [None; COLUMNS * ROWS];
    for (y, row) in WALLS[level % LEVELS].iter().enumerate() {
        for (x, c) in row.bytes().enumerate() {
            all[y * COLUMNS + x] = match c {
                b'a'..=b'e' => Some(Brick::Plain(c - b'a')),
                b'h' | b'H' => Some(Brick::Hard),
                b's' => Some(Brick::Solid),
                _ => None,
            };
        }
    }
    all
}

/// The middle of a brick.
pub fn middle(i: usize) -> (f32, f32) {
    ((i % COLUMNS) as f32 * BRICK.0 + 0.5 * BRICK.0, TOP + (i / COLUMNS) as f32 * BRICK.1 + 0.5 * BRICK.1)
}

impl Game {
    pub fn new(level: usize, seed: u64) -> Self {
        let mut g = Self {
            level,
            bricks: wall(level),
            bat: 0.5 * WIDE,
            balls: Vec::new(),
            falling: Vec::new(),
            stage: Stage::Held,
            lives: LIVES,
            score: 0,
            wide: 0.0,
            slow: 0.0,
            strong: 0.0,
            events: Vec::new(),
            row: 0,
            dull: 0.0,
            rest: 0.0,
            rng: Rng(seed | 1),
        };
        g.hold();
        g
    }

    fn hold(&mut self) {
        self.stage = Stage::Held;
        self.balls = vec![Ball { at: (self.bat, BAT - BALL), way: (0.0, -1.0) }];
        self.falling.clear();
        (self.wide, self.slow, self.strong, self.row, self.dull) = (0.0, 0.0, 0.0, 0, 0.0);
    }

    /// How many bricks still have to go.
    pub fn left(&self) -> usize {
        self.bricks.iter().flatten().filter(|b| **b != Brick::Solid).count()
    }

    /// Half of the width of the bat.
    pub fn half(&self) -> f32 {
        // It grows and shrinks within a moment.
        let k = (self.wide * 5.0).clamp(0.0, 1.0);
        HALF + (HALF_WIDE - HALF) * k
    }

    fn speed(&self) -> f32 {
        let s = (250.0 + 12.0 * self.level as f32).min(430.0);
        if self.slow > 0.0 { 0.65 * s } else { s }
    }

    pub fn launch(&mut self) {
        if self.stage == Stage::Held {
            self.stage = Stage::Flying;
            let side = if self.rng.below(2) == 0 { -1.0 } else { 1.0 };
            let turn = side * (0.25 + 0.01 * self.rng.below(30) as f32);
            self.balls[0].way = (turn.sin(), -turn.cos());
        }
    }

    /// Puts the bat where the user wants it.
    pub fn move_to(&mut self, x: f32) {
        let half = self.half();
        self.bat = x.clamp(half, WIDE - half);
        if self.stage == Stage::Held
            && let Some(b) = self.balls.first_mut()
        {
            b.at = (self.bat, BAT - BALL);
        }
    }

    /// Lets `dt` seconds pass.
    pub fn run(&mut self, dt: f32) {
        if self.stage != Stage::Flying {
            return;
        }
        self.rest += dt.min(0.1);
        while self.rest >= STEP && self.stage == Stage::Flying {
            self.rest -= STEP;
            self.step();
        }
        // A bat that has just become wider stays in the field.
        self.move_to(self.bat);
    }

    fn step(&mut self) {
        for t in [&mut self.wide, &mut self.slow, &mut self.strong] {
            *t = (*t - STEP).max(0.0);
        }
        self.dull += STEP;
        let way = self.speed() * STEP;
        for i in (0..self.balls.len()).rev() {
            if !self.fly(i, way) {
                self.balls.remove(i);
            }
        }
        let half = self.half();
        for i in (0..self.falling.len()).rev() {
            let f = &mut self.falling[i];
            f.at.1 += 110.0 * STEP;
            let (x, y) = f.at;
            if y + 0.5 * DROP.1 >= BAT && y - 0.5 * DROP.1 <= BAT + BAT_HIGH && (x - self.bat).abs() <= half + 0.5 * DROP.0 {
                let power = self.falling.remove(i).power;
                self.catch(power);
            } else if y > HIGH + DROP.1 {
                self.falling.remove(i);
            }
        }
        if self.left() == 0 {
            self.score += 500;
            self.level += 1;
            self.bricks = wall(self.level);
            self.events.push(Event::Cleared);
            self.hold();
        } else if self.balls.is_empty() {
            self.lives -= 1;
            self.events.push(Event::Lost);
            self.hold();
            if self.lives == 0 {
                (self.stage, self.balls) = (Stage::Over, Vec::new());
            }
        }
    }

    /// The brick that a ball touches at a point.
    fn touched(&self, (x, y): (f32, f32)) -> Option<usize> {
        let near = |i: usize| {
            let m = middle(i);
            let (dx, dy) = (((x - m.0).abs() - 0.5 * BRICK.0).max(0.0), ((y - m.1).abs() - 0.5 * BRICK.1).max(0.0));
            (dx * dx + dy * dy < BALL * BALL).then_some((x - m.0).abs() / BRICK.0 + (y - m.1).abs() / BRICK.1)
        };
        let (cx, cy) = ((x / BRICK.0) as usize, ((y - TOP) / BRICK.1).max(0.0) as usize);
        let around = (cy.saturating_sub(1)..(cy + 2).min(ROWS)).flat_map(|r| (cx.saturating_sub(1)..(cx + 2).min(COLUMNS)).map(move |c| r * COLUMNS + c));
        let all = around.filter(|&i| self.bricks[i].is_some()).filter_map(|i| Some((near(i)?, i)));
        all.min_by(|a, b| a.0.total_cmp(&b.0)).map(|n| n.1)
    }

    /// Moves a ball, first to the side and then up or down. Returns whether it is still in the field.
    fn fly(&mut self, i: usize, way: f32) -> bool {
        let mut b = self.balls[i];
        for axis in 0..2 {
            let before = b.at;
            if axis == 0 {
                b.at.0 += b.way.0 * way;
            } else {
                b.at.1 += b.way.1 * way;
            }
            let edge = if axis == 0 { b.at.0 < BALL && b.way.0 < 0.0 || b.at.0 > WIDE - BALL && b.way.0 > 0.0 } else { b.at.1 < BALL && b.way.1 < 0.0 };
            let brick = self.touched(b.at);
            if let Some(k) = brick
                && !self.hit(k)
            {
                continue;
            }
            if edge || brick.is_some() {
                b.at = before;
                if axis == 0 {
                    b.way.0 = -b.way.0;
                } else {
                    b.way.1 = -b.way.1;
                }
            }
            if edge {
                self.events.push(Event::Edge);
            }
        }
        let half = self.half();
        let (dx, dy) = (b.at.0 - self.bat, b.at.1 + BALL - BAT);
        if b.way.1 > 0.0 && (0.0..BAT_HIGH + BALL).contains(&dy) && dx.abs() <= half + BALL {
            // Where it meets the bat tells where it goes.
            let turn = (dx / half).clamp(-1.0, 1.0) * 1.05;
            b.way = (turn.sin(), -turn.cos());
            b.at.1 = BAT - BALL;
            self.row = 0;
            self.events.push(Event::Bat);
        }
        // Nearly level flights take forever, and so do circles between solid bricks.
        if self.dull > 12.0 {
            let turn = 0.02 * self.rng.below(41) as f32 - 0.4;
            b.way = (b.way.0 * turn.cos() - b.way.1 * turn.sin(), b.way.0 * turn.sin() + b.way.1 * turn.cos());
            self.dull = 6.0;
        }
        if b.way.1.abs() < 0.2 {
            let up = if b.way.1 > 0.0 { 1.0 } else { -1.0 };
            b.way = (b.way.0.signum() * (1.0f32 - 0.04).sqrt(), 0.2 * up);
        }
        self.balls[i] = b;
        b.at.1 < HIGH + 2.0 * BALL
    }

    /// A ball touches a brick. Returns whether it bounces.
    fn hit(&mut self, k: usize) -> bool {
        let Some(brick) = self.bricks[k] else { return false };
        let strong = self.strong > 0.0;
        match brick {
            Brick::Solid => {
                self.events.push(Event::Knock);
                return true;
            }
            Brick::Hard if !strong => {
                self.bricks[k] = Some(Brick::Cracked);
                self.events.push(Event::Knock);
                self.dull = 0.0;
                return true;
            }
            _ => {}
        }
        self.bricks[k] = None;
        self.dull = 0.0;
        self.row += 1;
        self.score += if matches!(brick, Brick::Plain(_)) { 10 } else { 25 } + 2 * (self.row - 1).min(20);
        self.events.push(Event::Broken(middle(k), brick));
        if self.rng.below(7) == 0 {
            // A life is rare.
            let power = POWERS[[0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 4][self.rng.below(12)]];
            self.falling.push(Falling { at: middle(k), power });
        }
        !strong
    }

    fn catch(&mut self, power: Power) {
        self.score += 20;
        self.events.push(Event::Caught(power));
        match power {
            Power::Wide => self.wide = 14.0,
            Power::Slow => self.slow = 10.0,
            Power::Strong => self.strong = 7.0,
            Power::Life => self.lives = (self.lives + 1).min(MOST_LIVES),
            Power::More => {
                for b in self.balls.clone() {
                    for turn in [-0.4f32, 0.4] {
                        if self.balls.len() < MOST_BALLS {
                            let way = (b.way.0 * turn.cos() - b.way.1 * turn.sin(), b.way.0 * turn.sin() + b.way.1 * turn.cos());
                            self.balls.push(Ball { way, ..b });
                        }
                    }
                }
            }
        }
    }

    /// Plays by itself for one frame: the bat follows the ball that comes down first.
    pub fn play_alone(&mut self, dt: f32) {
        self.launch();
        let next = self.balls.iter().filter(|b| b.way.1 > 0.0).max_by(|a, b| a.at.1.total_cmp(&b.at.1)).or(self.balls.first());
        if let Some(b) = next {
            // Never the middle, or the ball would go up and down in one place.
            let aim = b.at.0 + self.half() * (0.7 * ((self.score as f32) * 0.37 + self.dull).sin());
            let most = 700.0 * dt;
            self.move_to(self.bat + (aim - self.bat).clamp(-most, most));
        }
        self.run(dt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_wall_is_drawn_well() {
        for (n, w) in WALLS.iter().enumerate() {
            assert!(w.len() <= ROWS && w.iter().all(|r| r.len() == COLUMNS), "level {}", n + 1);
            assert!(w.iter().all(|r| r.bytes().all(|c| b"abcdehHs.".contains(&c))), "level {}", n + 1);
            let g = Game::new(n, 1);
            assert!(g.left() >= 30, "level {} has {} bricks", n + 1, g.left());
        }
    }

    #[test]
    fn every_level_can_be_cleared() {
        for level in 0..LEVELS {
            let mut g = Game::new(level, 11);
            let mut time = 0.0;
            while g.level == level {
                g.lives = 3;
                g.play_alone(1.0 / 60.0);
                g.events.clear();
                time += 1.0 / 60.0;
                assert!(time < 900.0, "level {}: {} bricks are left", level + 1, g.left());
            }
            assert_eq!((g.stage, g.balls.len(), g.falling.len()), (Stage::Held, 1, 0));
        }
    }

    #[test]
    fn balls_stay_in_the_field_and_keep_their_speed() {
        let mut g = Game::new(7, 3);
        for _ in 0..20_000 {
            g.lives = 3;
            g.play_alone(1.0 / 60.0);
            for b in &g.balls {
                assert!((0.0..=WIDE).contains(&b.at.0) && (0.0..=HIGH + 20.0).contains(&b.at.1), "{b:?}");
                assert!((b.way.0.hypot(b.way.1) - 1.0).abs() < 0.01, "{b:?}");
            }
            assert!(g.balls.len() <= MOST_BALLS);
            g.events.clear();
        }
    }

    #[test]
    fn a_ball_that_gets_past_costs_a_life() {
        let mut g = Game::new(0, 1);
        for lives in (0..LIVES).rev() {
            g.launch();
            g.balls[0] = Ball { at: (20.0, 300.0), way: (0.0, 1.0) };
            g.move_to(600.0);
            for _ in 0..120 {
                g.run(1.0 / 60.0);
            }
            assert_eq!((g.lives, g.stage), (lives, if lives == 0 { Stage::Over } else { Stage::Held }));
        }
        assert!(g.events.contains(&Event::Lost));
        g.launch();
        assert_eq!(g.stage, Stage::Over);
    }

    #[test]
    fn the_place_on_the_bat_tells_where_the_ball_goes() {
        for (dx, side) in [(-40.0, -1.0), (0.0, 0.0), (40.0, 1.0)] {
            let mut g = Game::new(0, 1);
            g.launch();
            g.balls[0] = Ball { at: (g.bat + dx, BAT - BALL - 1.0), way: (0.0, 1.0) };
            g.run(0.02);
            let way = g.balls[0].way;
            assert!(way.1 < 0.0 && (way.0 == 0.0 && side == 0.0 || way.0 * side > 0.5), "{dx}: {way:?}");
        }
    }

    #[test]
    fn hard_bricks_need_two_hits_and_solid_ones_stay() {
        let mut g = Game::new(0, 1);
        g.bricks = [None; COLUMNS * ROWS];
        (g.bricks[0], g.bricks[1], g.bricks[2]) = (Some(Brick::Hard), Some(Brick::Solid), Some(Brick::Plain(0)));
        assert!(g.hit(0) && g.bricks[0] == Some(Brick::Cracked));
        assert!(g.hit(0) && g.bricks[0].is_none());
        assert!(g.hit(1) && g.bricks[1] == Some(Brick::Solid));
        assert_eq!(g.left(), 1, "a solid brick does not have to go");
        g.strong = 1.0;
        assert!(!g.hit(2) && g.left() == 0, "a strong ball goes through");
        assert!(g.hit(1), "but not through a solid one");
    }

    #[test]
    fn powers_do_what_they_say() {
        let mut g = Game::new(0, 1);
        g.launch();
        let (half, speed) = (g.half(), g.speed());
        POWERS.into_iter().for_each(|p| g.catch(p));
        assert!(g.half() > half && g.speed() < speed);
        assert_eq!((g.balls.len(), g.lives), (3, 4));
        for _ in 0..5 {
            g.catch(Power::More);
            g.catch(Power::Life);
        }
        assert_eq!((g.balls.len(), g.lives), (MOST_BALLS, MOST_LIVES));
    }

    #[test]
    fn a_slow_computer_plays_the_same_game() {
        let end = |dt: f32, n: usize| {
            let mut g = Game::new(0, 5);
            g.launch();
            (0..n).for_each(|_| g.run(dt));
            (g.left(), g.balls[0].at)
        };
        let ((a, p), (b, q)) = (end(1.0 / 120.0, 120), end(1.0 / 30.0, 30));
        assert!(a == b && (p.0 - q.0).abs() < 4.0 && (p.1 - q.1).abs() < 4.0, "{p:?} {q:?}");
    }
}
