//! The rules: waves of drones, shots, powers and motherships.
//!
//! The field is 640 wide and 400 high, whatever the size of the window. It runs in steps of 1/120
//! second.

use crate::table::Rng;

pub const WIDE: f32 = 640.0;
pub const HIGH: f32 = 400.0;
/// Height of the ship of the user.
pub const SHIP: f32 = 366.0;
const SHIP_SIZE: f32 = 13.0;
const STEP: f32 = 1.0 / 120.0;
const LIVES: u32 = 3;
const MOST_LIVES: u32 = 5;
/// Seconds between two shots of the ship.
const RELOAD: f32 = 0.32;
/// Seconds that a new ship cannot be hit.
const SAFE: f32 = 2.0;
/// Every fifth wave is a mothership.
const BOSS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Only sways and shoots.
    Moth,
    /// Dives at the ship.
    Dart,
    /// Needs two hits.
    Crab,
    Mother,
}

impl Kind {
    pub fn size(self) -> f32 {
        match self {
            Self::Mother => 44.0,
            _ => 12.0,
        }
    }

    fn points(self) -> u64 {
        match self {
            Self::Moth => 10,
            Self::Dart => 20,
            Self::Crab => 30,
            Self::Mother => 500,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Drone {
    pub kind: Kind,
    /// Its place in the formation.
    home: (f32, f32),
    pub at: (f32, f32),
    pub hits: u32,
    pub most: u32,
    /// Seconds since it left the formation.
    dive: Option<f32>,
    /// Seconds since it was hit, for the flash.
    pub flash: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Shot {
    pub at: (f32, f32),
    pub way: (f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    /// Three shots at once.
    Spread,
    /// Shots follow each other faster.
    Rapid,
    /// Takes one hit.
    Shield,
    Life,
}

pub const POWERS: [Power; 4] = [Power::Spread, Power::Rapid, Power::Shield, Power::Life];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Shot,
    Hit,
    Broken((f32, f32), Kind),
    EnemyShot,
    Caught(Power),
    ShieldLost,
    Lost((f32, f32)),
    Wave,
    Over,
}

pub struct Game {
    /// From 0.
    pub wave: usize,
    pub ship: f32,
    pub drones: Vec<Drone>,
    pub shots: Vec<Shot>,
    pub enemy: Vec<Shot>,
    pub falling: Vec<((f32, f32), Power)>,
    pub lives: u32,
    pub score: u64,
    pub shield: bool,
    pub spread: f32,
    pub rapid: f32,
    /// Seconds in which the ship cannot be hit.
    pub safe: f32,
    pub over: bool,
    pub events: Vec<Event>,
    /// Seconds in this wave.
    pub time: f32,
    reload: f32,
    rest: f32,
    rng: Rng,
}

fn hits(kind: Kind, wave: usize) -> u32 {
    match kind {
        Kind::Crab => 2,
        Kind::Mother => 24 + 8 * (wave / BOSS) as u32,
        _ => 1,
    }
}

pub fn is_boss(wave: usize) -> bool {
    wave % BOSS == BOSS - 1
}

/// The drones of a wave. The shapes follow each other, and get more of the dangerous kinds.
fn formation(wave: usize) -> Vec<Drone> {
    let new = |kind: Kind, x: f32, y: f32| {
        let h = hits(kind, wave);
        Drone { kind, home: (x, y), at: (x, y - 220.0), hits: h, most: h, dive: None, flash: 9.0 }
    };
    if is_boss(wave) {
        let mut all = vec![new(Kind::Mother, 320.0, 80.0)];
        all.extend(
            (0..4 + (wave / BOSS).min(4))
                .map(|i| new(Kind::Dart, 320.0 + (200.0 - 24.0 * (i / 2) as f32) * if i % 2 == 0 { -1.0 } else { 1.0 }, 60.0 + 30.0 * (i / 2) as f32)),
        );
        return all;
    }
    let rows = 3 + (wave / 3).min(2);
    let mut all = Vec::new();
    for r in 0..rows {
        for c in 0..10usize {
            let here = match wave % 4 {
                0 => true,
                // A wedge, a checkerboard, and two wings.
                1 => c.abs_diff(4).min(c.abs_diff(5)) + r <= 4,
                2 => (r + c).is_multiple_of(2) || r == 0,
                _ => !(4..6).contains(&c) || r == 1,
            };
            let kind = match r {
                0 if wave >= 2 => Kind::Crab,
                r if r + 1 >= rows - wave.min(1) => Kind::Dart,
                _ => Kind::Moth,
            };
            if here {
                all.push(new(kind, 104.0 + 48.0 * c as f32, 46.0 + 34.0 * r as f32));
            }
        }
    }
    all
}

fn near(a: (f32, f32), b: (f32, f32), x: f32, y: f32) -> bool {
    (a.0 - b.0).abs() < x && (a.1 - b.1).abs() < y
}

impl Game {
    pub fn new(wave: usize, seed: u64) -> Self {
        Self {
            wave,
            ship: 0.5 * WIDE,
            drones: formation(wave),
            shots: Vec::new(),
            enemy: Vec::new(),
            falling: Vec::new(),
            lives: LIVES,
            score: 0,
            shield: false,
            spread: 0.0,
            rapid: 0.0,
            safe: SAFE,
            over: false,
            events: Vec::new(),
            time: 0.0,
            reload: 0.0,
            rest: 0.0,
            rng: Rng(seed | 1),
        }
    }

    pub fn move_to(&mut self, x: f32) {
        self.ship = x.clamp(SHIP_SIZE + 4.0, WIDE - SHIP_SIZE - 4.0);
    }

    /// Lets `dt` seconds pass. With `fire` the ship shoots as fast as it can.
    pub fn run(&mut self, dt: f32, fire: bool) {
        self.rest += dt.min(0.1);
        while self.rest >= STEP && !self.over {
            self.rest -= STEP;
            self.step(fire);
        }
    }

    fn step(&mut self, fire: bool) {
        self.time += STEP;
        for t in [&mut self.spread, &mut self.rapid, &mut self.safe, &mut self.reload] {
            *t = (*t - STEP).max(0.0);
        }
        if fire && self.reload == 0.0 {
            self.shoot();
        }
        self.fly();
        self.threaten();
        for s in self.shots.iter_mut().chain(&mut self.enemy) {
            s.at = (s.at.0 + s.way.0 * STEP, s.at.1 + s.way.1 * STEP);
        }
        self.strike();
        self.enemy.retain(|s| s.at.1 < HIGH + 8.0 && (-8.0..WIDE + 8.0).contains(&s.at.0));
        self.shots.retain(|s| s.at.1 > -8.0);
        let ship = (self.ship, SHIP);
        for f in &mut self.falling {
            f.0.1 += 90.0 * STEP;
        }
        if let Some(i) = self.falling.iter().position(|f| near(f.0, ship, 26.0, 16.0)) {
            let power = self.falling.remove(i).1;
            self.catch(power);
        }
        self.falling.retain(|f| f.0.1 < HIGH + 12.0);
        if self.drones.is_empty() && !self.over {
            self.wave += 1;
            self.score += 100;
            (self.drones, self.time) = (formation(self.wave), 0.0);
            self.enemy.clear();
            self.events.push(Event::Wave);
        }
    }

    fn shoot(&mut self) {
        self.reload = if self.rapid > 0.0 { 0.5 * RELOAD } else { RELOAD };
        let sides: &[f32] = if self.spread > 0.0 { &[-90.0, 0.0, 90.0] } else { &[0.0] };
        self.shots.extend(sides.iter().map(|&x| Shot { at: (self.ship, SHIP - 16.0), way: (x, -460.0) }));
        self.events.push(Event::Shot);
    }

    /// Moves the drones: with the formation, or on their dive.
    fn fly(&mut self) {
        let t = self.time;
        // It comes from above, sways, and slowly gets lower.
        let come = 220.0 * (1.0 - t / 1.4).max(0.0).powi(2);
        let sway = 54.0 * (0.9 * t).sin();
        let down = (1.4 * t).min(70.0);
        let ship = self.ship;
        for d in &mut self.drones {
            d.flash += STEP;
            let place = match d.kind {
                Kind::Mother => (d.home.0 + 220.0 * (0.7 * t).sin(), d.home.1 - come + 16.0 * (1.6 * t).sin()),
                _ => (d.home.0 + sway, d.home.1 - come + down + 4.0 * (3.0 * t + 0.03 * d.home.0).sin()),
            };
            let Some(s) = &mut d.dive else {
                // Who was on a dive gets back into line.
                let k = 1.0 - (-6.0 * STEP).exp();
                d.at = if t < 1.4 { place } else { (d.at.0 + (place.0 - d.at.0) * k, d.at.1 + (place.1 - d.at.1) * k) };
                continue;
            };
            *s += STEP;
            let aim = (ship - d.at.0).clamp(-110.0, 110.0);
            d.at.0 += (aim * 0.9 + 90.0 * (5.0 * *s).sin()) * STEP;
            d.at.1 += (80.0 + 130.0 * s.min(1.2)) * STEP;
            if d.at.1 > HIGH + 20.0 {
                (d.dive, d.at) = (None, (d.at.0, -20.0));
            }
        }
    }

    /// Drones shoot and dive, more often in later waves.
    fn threaten(&mut self) {
        if self.time < 1.6 || self.drones.is_empty() {
            return;
        }
        let hard = 1.0 + 0.12 * self.wave.min(14) as f32;
        let chance = |rng: &mut Rng, each: f32| (rng.below(100_000) as f32) < 100_000.0 * STEP * hard / each;
        let speed = (150.0 + 8.0 * self.wave as f32).min(260.0);
        let i = self.rng.below(self.drones.len());
        let d = self.drones[i];
        if d.kind == Kind::Mother {
            if chance(&mut self.rng, 0.5) {
                let ways = [-0.5f32, -0.17, 0.17, 0.5];
                self.enemy.extend(ways.map(|a| Shot { at: (d.at.0, d.at.1 + 30.0), way: (speed * a.sin(), speed * a.cos()) }));
                self.events.push(Event::EnemyShot);
            }
        } else if d.at.1 < SHIP - 90.0 && chance(&mut self.rng, 1.3) {
            let aim = ((self.ship - d.at.0) / 260.0).clamp(-0.35, 0.35);
            self.enemy.push(Shot { at: (d.at.0, d.at.1 + 12.0), way: (speed * aim, speed) });
            self.events.push(Event::EnemyShot);
        }
        // The last ones get nervous.
        let each = if self.drones.len() < 5 { 1.2 } else { 3.2 };
        if chance(&mut self.rng, each) {
            let darts: Vec<usize> = (0..self.drones.len()).filter(|&i| self.drones[i].dive.is_none() && self.drones[i].kind == Kind::Dart).collect();
            let few = self.drones.len() < 5;
            let any: Vec<usize> = (0..self.drones.len()).filter(|&i| few && self.drones[i].dive.is_none() && self.drones[i].kind != Kind::Mother).collect();
            let from = if darts.is_empty() { any } else { darts };
            if !from.is_empty() {
                let i = from[self.rng.below(from.len())];
                self.drones[i].dive = Some(0.0);
            }
        }
    }

    /// Who hits whom.
    fn strike(&mut self) {
        let mut i = 0;
        while i < self.shots.len() {
            let s = self.shots[i].at;
            let Some(k) = self.drones.iter().position(|d| near(s, d.at, d.kind.size() + 2.0, 0.7 * d.kind.size() + 4.0)) else {
                i += 1;
                continue;
            };
            self.shots.swap_remove(i);
            let d = &mut self.drones[k];
            (d.hits, d.flash) = (d.hits - 1, 0.0);
            if d.hits > 0 {
                self.events.push(Event::Hit);
                continue;
            }
            let d = self.drones.remove(k);
            // A diving one is harder to hit.
            self.score += d.kind.points() * if d.dive.is_some() { 2 } else { 1 };
            self.events.push(Event::Broken(d.at, d.kind));
            if d.kind == Kind::Mother || self.rng.below(13) == 0 {
                let power = POWERS[[0, 0, 0, 1, 1, 1, 2, 2, 3][self.rng.below(9)]];
                self.falling.push((d.at, power));
            }
        }
        let ship = (self.ship, SHIP);
        let shot = self.enemy.iter().position(|s| near(s.at, ship, SHIP_SIZE, 11.0));
        let rammed = self.drones.iter().position(|d| near(d.at, ship, d.kind.size() + SHIP_SIZE - 4.0, 18.0));
        if self.safe > 0.0 || shot.is_none() && rammed.is_none() {
            return;
        }
        if let Some(i) = shot {
            self.enemy.swap_remove(i);
        }
        if let Some(i) = rammed.filter(|&i| self.drones[i].kind != Kind::Mother) {
            let d = self.drones.remove(i);
            self.events.push(Event::Broken(d.at, d.kind));
        }
        if self.shield {
            (self.shield, self.safe) = (false, 1.0);
            self.events.push(Event::ShieldLost);
            return;
        }
        self.lives -= 1;
        self.events.push(Event::Lost(ship));
        (self.spread, self.rapid, self.safe) = (0.0, 0.0, SAFE);
        self.enemy.clear();
        if self.lives == 0 {
            self.over = true;
            self.events.push(Event::Over);
        }
    }

    fn catch(&mut self, power: Power) {
        self.score += 50;
        self.events.push(Event::Caught(power));
        match power {
            Power::Spread => self.spread = 12.0,
            Power::Rapid => self.rapid = 12.0,
            Power::Shield => self.shield = true,
            Power::Life => self.lives = (self.lives + 1).min(MOST_LIVES),
        }
    }

    /// Plays by itself for one frame: it dodges what comes close, and else follows a drone.
    pub fn play_alone(&mut self, dt: f32) {
        let danger = self
            .enemy
            .iter()
            .map(|s| s.at)
            .chain(self.drones.iter().map(|d| d.at))
            .filter(|p| p.1 > SHIP - 90.0 && p.1 < SHIP + 10.0 && (p.0 - self.ship).abs() < 30.0);
        let first = danger.max_by(|a, b| a.1.total_cmp(&b.1));
        let aim = match first {
            Some(p) => {
                let side = if p.0 > self.ship { -1.0 } else { 1.0 };
                // Not into the corner.
                let side = if self.ship < 40.0 {
                    1.0
                } else if self.ship > WIDE - 40.0 {
                    -1.0
                } else {
                    side
                };
                self.ship + 60.0 * side
            }
            None => self.drones.iter().max_by(|a, b| a.at.1.total_cmp(&b.at.1)).map_or(self.ship, |d| d.at.0),
        };
        let most = 330.0 * dt;
        self.move_to(self.ship + (aim - self.ship).clamp(-most, most));
        self.run(dt, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 60.0;

    #[test]
    fn every_formation_fits_into_the_field() {
        for wave in 0..30 {
            let all = formation(wave);
            assert!(all.len() >= 5, "wave {wave}: {}", all.len());
            assert_eq!(all.iter().any(|d| d.kind == Kind::Mother), is_boss(wave));
            assert!(all.iter().all(|d| d.kind == Kind::Mother || (66.0..574.0).contains(&d.home.0) && (30.0..200.0).contains(&d.home.1)), "wave {wave}");
        }
    }

    #[test]
    fn the_first_ten_waves_can_be_cleared() {
        for wave in 0..10 {
            let mut g = Game::new(wave, 5);
            let mut time = 0.0;
            while g.wave == wave {
                g.lives = 3;
                g.play_alone(FRAME);
                g.events.clear();
                time += FRAME;
                assert!(time < 240.0, "wave {}: {} drones are left", wave + 1, g.drones.len());
            }
        }
    }

    #[test]
    fn a_ship_that_does_nothing_loses() {
        let mut g = Game::new(0, 3);
        let mut time = 0.0;
        while !g.over {
            g.run(FRAME, false);
            time += FRAME;
            assert!(time < 300.0);
        }
        assert_eq!((g.lives, g.score, g.events.last()), (0, 0, Some(&Event::Over)));
        let before = g.time;
        g.run(FRAME, true);
        assert_eq!(g.time, before, "nothing moves any more");
    }

    #[test]
    fn a_shield_takes_one_hit() {
        let mut g = Game::new(0, 1);
        (g.shield, g.safe) = (true, 0.0);
        let shot = Shot { at: (g.ship, SHIP), way: (0.0, 1.0) };
        g.enemy.push(shot);
        g.strike();
        assert_eq!((g.shield, g.lives), (false, LIVES));
        g.enemy.push(shot);
        g.strike();
        assert_eq!(g.lives, LIVES, "a moment of safety");
        g.safe = 0.0;
        g.strike();
        assert_eq!(g.lives, LIVES - 1);
    }

    #[test]
    fn a_crab_needs_two_hits() {
        let mut g = Game::new(0, 1);
        g.drones = vec![Drone { kind: Kind::Crab, home: (100.0, 100.0), at: (100.0, 100.0), hits: 2, most: 2, dive: None, flash: 9.0 }];
        let shot = Shot { at: (100.0, 100.0), way: (0.0, -1.0) };
        g.shots.push(shot);
        g.strike();
        assert_eq!((g.drones.len(), g.score, g.shots.len()), (1, 0, 0));
        g.shots.push(shot);
        g.strike();
        assert_eq!((g.drones.len(), g.score), (0, 30));
    }

    #[test]
    fn powers_do_what_they_say() {
        let mut g = Game::new(0, 1);
        POWERS.into_iter().for_each(|p| g.catch(p));
        assert!(g.shield && g.lives == LIVES + 1);
        g.shoot();
        assert!(g.shots.len() == 3 && g.reload < RELOAD);
        (0..9).for_each(|_| g.catch(Power::Life));
        assert_eq!(g.lives, MOST_LIVES);
    }
}
