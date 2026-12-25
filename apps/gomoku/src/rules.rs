//! The board of 15 by 15, who has five in a row, and the computer that looks for it.
//!
//! Everything is counted by *lines*: every five places in a row, in each of the four directions. A
//! line that holds stones of one side only can still become a five for it.

use std::sync::LazyLock;

use crate::table::Rng;

pub const SIDE: usize = 15;
pub const PLACES: usize = SIDE * SIDE;
pub const BLACK: u8 = 1;
pub const WHITE: u8 = 2;
/// Names of the levels in the terminal.
pub const LEVELS: [&str; 3] = ["easy", "medium", "hard"];

/// The strongest level thinks this long, in milliseconds.
const LONG: u64 = 900;
/// What a line is worth with so many stones of one side.
const WORTH: [i32; 6] = [0, 1, 14, 130, 1100, 0];
const WON: i32 = 1_000_000;

pub fn other(side: u8) -> u8 {
    3 - side
}

struct Lines {
    all: Vec<[u8; 5]>,
    /// The lines through each place.
    through: Vec<Vec<u16>>,
}

static LINES: LazyLock<Lines> = LazyLock::new(|| {
    let mut l = Lines { all: Vec::new(), through: vec![Vec::new(); PLACES] };
    for y in 0..SIDE {
        for x in 0..SIDE {
            for (dx, dy) in [(1i32, 0i32), (0, 1), (1, 1), (-1, 1)] {
                let at = |k: i32| (x as i32 + k * dx, y as i32 + k * dy);
                let (ex, ey) = at(4);
                if !(0..SIDE as i32).contains(&ex) || ey >= SIDE as i32 {
                    continue;
                }
                let line = std::array::from_fn(|k| {
                    let (x, y) = at(k as i32);
                    (y * SIDE as i32 + x) as u8
                });
                line.iter().for_each(|&p| l.through[usize::from(p)].push(l.all.len() as u16));
                l.all.push(line);
            }
        }
    }
    l
});

#[derive(Clone, PartialEq, Eq)]
pub struct Field {
    cells: [u8; PLACES],
    /// Stones of both sides on each line.
    counts: Vec<[u8; 2]>,
    /// What the lines are worth for each side.
    sums: [i32; 2],
    pub stones: usize,
    /// The side that has five.
    pub winner: Option<u8>,
}

impl Field {
    pub fn new() -> Self {
        Self { cells: [0; PLACES], counts: vec![[0; 2]; LINES.all.len()], sums: [0; 2], stones: 0, winner: None }
    }

    pub fn at(&self, p: usize) -> u8 {
        self.cells[p]
    }

    pub fn is_full(&self) -> bool {
        self.stones == PLACES
    }

    pub fn is_over(&self) -> bool {
        self.winner.is_some() || self.is_full()
    }

    fn count(&mut self, p: usize, side: u8, by: i8) {
        let s = usize::from(side - 1);
        for &l in &LINES.through[p] {
            let c = &mut self.counts[usize::from(l)];
            for k in 0..2 {
                self.sums[k] -= if c[1 - k] == 0 { WORTH[usize::from(c[k])] } else { 0 };
            }
            c[s] = c[s].wrapping_add_signed(by);
            if c[s] == 5 {
                self.winner = Some(side);
            }
            for k in 0..2 {
                self.sums[k] += if c[1 - k] == 0 { WORTH[usize::from(c[k])] } else { 0 };
            }
        }
    }

    /// Puts a stone on a free place.
    pub fn put(&mut self, p: usize, side: u8) -> bool {
        if self.cells.get(p) != Some(&0) || self.winner.is_some() {
            return false;
        }
        self.cells[p] = side;
        self.stones += 1;
        self.count(p, side, 1);
        true
    }

    pub fn take(&mut self, p: usize) {
        let side = std::mem::take(&mut self.cells[p]);
        if side != 0 {
            (self.winner, self.stones) = (None, self.stones - 1);
            self.count(p, side, -1);
        }
    }

    /// The places of the five, or more, that won.
    pub fn five(&self) -> Vec<usize> {
        let mut all: Vec<usize> = (LINES.all.iter().zip(&self.counts)).filter(|(_, c)| c.contains(&5)).flat_map(|(l, _)| l.map(usize::from)).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// What a stone at a free place is worth: for the lines of its side, and against those of the other.
    fn promise(&self, p: usize, side: u8) -> i32 {
        let s = usize::from(side - 1);
        let mut sum = 0;
        for &l in &LINES.through[p] {
            let c = self.counts[usize::from(l)];
            sum += match (c[s], c[1 - s]) {
                (0, 0) => 1,
                (n, 0) => [0, 12, 110, 900, 50_000][usize::from(n)],
                (0, n) => [0, 8, 70, 600, 20_000][usize::from(n)],
                _ => 0,
            };
        }
        sum
    }

    /// Free places near a stone, the best ones first.
    fn places(&self, side: u8, most: usize) -> Vec<(i32, usize)> {
        let near = |p: usize| {
            let (x, y) = (p % SIDE, p / SIDE);
            (y.saturating_sub(2)..(y + 3).min(SIDE)).any(|v| (x.saturating_sub(2)..(x + 3).min(SIDE)).any(|u| self.cells[v * SIDE + u] != 0))
        };
        let mut all: Vec<(i32, usize)> = (0..PLACES).filter(|&p| self.cells[p] == 0 && near(p)).map(|p| (self.promise(p, side), p)).collect();
        all.sort_unstable_by(|a, b| b.cmp(a));
        all.truncate(most);
        all
    }
}

/// `h8` is the middle.
pub fn name(p: usize) -> String {
    format!("{}{}", char::from(b'a' + (p % SIDE) as u8), SIDE - p / SIDE)
}

pub fn parse(s: &str) -> Option<usize> {
    let mut letters = s.chars();
    let x = (letters.next()? as usize).checked_sub('a' as usize).filter(|x| *x < SIDE)?;
    let y = letters.as_str().parse::<usize>().ok().filter(|y| (1..=SIDE).contains(y))?;
    Some((SIDE - y) * SIDE + x)
}

struct Search<'a> {
    clock: &'a dyn Fn() -> u64,
    end: u64,
    nodes: u64,
    stop: bool,
}

impl Search<'_> {
    fn look(&mut self, f: &mut Field, side: u8, depth: i32, ply: i32, mut alpha: i32, beta: i32) -> i32 {
        self.nodes += 1;
        if self.nodes.is_multiple_of(256) && (self.clock)() >= self.end {
            self.stop = true;
        }
        if self.stop || f.is_full() {
            return 0;
        }
        let places = f.places(side, 12);
        let Some(&(best, _)) = places.first() else { return 0 };
        // A five in the next move.
        if best >= 50_000 {
            return WON - ply;
        }
        let forced = best >= 20_000;
        if depth <= 0 && !forced || ply > 24 {
            let (own, its) = (f.sums[usize::from(side - 1)], f.sums[usize::from(other(side) - 1)]);
            // The side to move is half a move ahead.
            return own + own / 4 - its;
        }
        let mut found = -WON;
        for &(worth, p) in &places {
            // Against a four there is only one answer.
            if forced && worth < 20_000 {
                break;
            }
            f.put(p, side);
            let v = -self.look(f, other(side), if forced { depth } else { depth - 1 }, ply + 1, -beta, -alpha);
            f.take(p);
            if self.stop {
                return 0;
            }
            found = found.max(v);
            alpha = alpha.max(v);
            if alpha >= beta {
                break;
            }
        }
        found
    }
}

/// The move of the computer at a level from 0 to 2.
pub fn best_move(field: &Field, side: u8, level: usize, seed: u64, clock: &dyn Fn() -> u64) -> Option<usize> {
    if field.is_over() {
        return None;
    }
    let mut rng = Rng(seed | 1);
    if field.stones == 0 {
        return Some(PLACES / 2);
    }
    let mut f = field.clone();
    let mut places = f.places(side, if level == 0 { 8 } else { 16 });
    // Who can win does, and who has to answer a four does that.
    if level == 0 || places.first().is_none_or(|p| p.0 >= 20_000) {
        // The easy one sees single lines, and not always right.
        let sure = places.first().is_some_and(|p| p.0 >= 20_000);
        let noise = |v: i32, r: usize| if sure { v } else { v * (40 + r as i32) / 100 };
        return places.iter().map(|&(v, p)| (noise(v, rng.below(100)), p)).max().map(|m| m.1).or_else(|| (0..PLACES).find(|&p| f.at(p) == 0));
    }
    let end = if level == 2 { clock() + LONG } else { u64::MAX };
    let mut s = Search { clock, end, nodes: 0, stop: false };
    let depths = if level == 2 { 2..=12 } else { 2..=2 };
    // A little chance, so that no game is like the one before.
    places.iter_mut().for_each(|p| p.0 += rng.below(6) as i32);
    places.sort_unstable_by(|a, b| b.cmp(a));
    for depth in depths {
        let (mut alpha, mut best) = (-WON, 0);
        for (i, &(_, p)) in places.iter().enumerate() {
            f.put(p, side);
            let v = -s.look(&mut f, other(side), depth - 1, 1, -WON, -alpha);
            f.take(p);
            if s.stop {
                break;
            }
            if v > alpha {
                (alpha, best) = (v, i);
            }
        }
        if s.stop {
            break;
        }
        let p = places.remove(best);
        places.insert(0, p);
        if alpha.abs() > WON - 100 {
            break;
        }
    }
    places.first().map(|p| p.1)
}

/// Lets two levels play. Returns the winner and the number of stones.
pub fn duel(levels: [usize; 2], seed: u64, clock: &dyn Fn() -> u64) -> (Option<u8>, usize) {
    let mut f = Field::new();
    let mut side = BLACK;
    while let Some(p) = best_move(&f, side, levels[usize::from(side - 1)], seed.wrapping_mul(131).wrapping_add(f.stones as u64), clock) {
        f.put(p, side);
        side = other(side);
    }
    (f.winner, f.stones)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every look at it is 60 ms later.
    fn clock() -> impl Fn() -> u64 {
        let t = std::cell::Cell::new(0);
        move || t.replace(t.get() + 60)
    }

    fn field(black: &str, white: &str) -> Field {
        let mut f = Field::new();
        for (all, side) in [(black, BLACK), (white, WHITE)] {
            for s in all.split_whitespace() {
                assert!(f.put(parse(s).expect(s), side), "{s}");
            }
        }
        f
    }

    #[test]
    fn five_in_a_row_wins_in_every_direction() {
        for five in ["a1 b1 c1 d1 e1", "o11 o12 o13 o14 o15", "a1 b2 c3 d4 e5", "o1 n2 m3 l4 k5"] {
            let mut f = Field::new();
            for (i, s) in five.split(' ').enumerate() {
                assert_eq!(f.winner, None, "{five}, {i} stones");
                assert!(f.put(parse(s).expect("a place"), WHITE));
            }
            assert_eq!((f.winner, f.five().len()), (Some(WHITE), 5));
            assert!(!f.put(100, BLACK), "the game is over");
        }
        let six = field("a1 b1 c1 e1 f1 d1", "");
        assert_eq!((six.winner, six.five().len()), (Some(BLACK), 6), "more than five count too");
        let edge = field("m1 n1 o1 a2 b2", "");
        assert_eq!(edge.winner, None, "a row ends at the edge");
    }

    #[test]
    fn taking_a_stone_back_leaves_nothing() {
        let mut f = field("h8 h9", "g7");
        let before = f.clone();
        for p in ["i9", "h10", "a15"].map(|s| parse(s).expect("a place")) {
            f.put(p, WHITE);
            f.take(p);
        }
        assert!(f == before);
        let mut five = field("a1 b1 c1 d1 e1", "");
        five.take(parse("c1").expect("a place"));
        assert_eq!((five.winner, five.stones), (None, 4));
        assert!(!f.put(parse("h8").expect("a place"), WHITE), "taken");
    }

    #[test]
    fn every_level_wins_when_it_can_and_stops_a_four() {
        for level in 0..3 {
            let f = field("h8 i8 j8 k8", "a1 g8 c5 d9");
            assert_eq!(best_move(&f, BLACK, level, 3, &clock()).map(name), Some("l8".into()), "level {level}");
            assert_eq!(best_move(&f, WHITE, level, 3, &clock()).map(name), Some("l8".into()), "level {level}");
            let both = field("h8 i8 j8 k8 a1", "c3 c4 c5 c6 l8");
            let m = best_move(&both, WHITE, level, 3, &clock()).map(name).expect("a move");
            assert!(m == "c2" || m == "c7", "its own five is better than to defend: {m}");
        }
    }

    #[test]
    fn better_levels_stop_three_in_a_row() {
        let f = field("h8 i8 j8", "a1 c13");
        for level in 1..3 {
            let m = best_move(&f, WHITE, level, 3, &clock());
            let m = m.map(name).expect("a move");
            assert!(["f8", "g8", "k8", "l8"].contains(&m.as_str()), "level {level}: {m}");
        }
    }

    #[test]
    fn a_better_level_wins_more_often() {
        let mut points = 0;
        for seed in 0..4 {
            let strong = if seed % 2 == 0 { BLACK } else { WHITE };
            let levels = if strong == BLACK { [1, 0] } else { [0, 1] };
            points += duel(levels, seed + 1, &clock()).0.map_or(0, |w| if w == strong { 1 } else { -1 });
        }
        assert!(points >= 3, "{points} of 4");
    }

    #[test]
    fn names_of_places() {
        assert_eq!((parse("h8"), name(PLACES / 2)), (Some(PLACES / 2), "h8".into()));
        assert!((0..PLACES).all(|p| parse(&name(p)) == Some(p)));
        for s in ["", "h", "p1", "a0", "a16", "H8", "8h", "h-1", "ก1"] {
            assert_eq!(parse(s), None, "{s}");
        }
    }

    #[test]
    fn a_full_board_ends() {
        let mut f = Field::new();
        // Two rows of each color in turns, moved by two: nobody gets five.
        for p in 0..PLACES {
            let (x, y) = (p % SIDE, p / SIDE);
            f.put(p, if (x / 2 + y) % 2 == 0 { BLACK } else { WHITE });
        }
        assert_eq!((f.winner, f.is_over()), (None, true));
        assert_eq!(best_move(&f, BLACK, 1, 1, &clock()), None);
    }
}
