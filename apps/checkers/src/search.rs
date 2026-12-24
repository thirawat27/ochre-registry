//! The computer: it looks ahead (alpha-beta) and counts what is left.

use crate::rules::{DARK, Move, Position, Rules, is_king, side_of};
use crate::table::Rng;

/// Names of the levels in the terminal.
pub const LEVELS: [&str; 3] = ["easy", "medium", "hard"];
const WON: i32 = 100_000;
/// The strongest level thinks this long, in milliseconds.
const LONG: u64 = 900;

struct Search<'a> {
    clock: &'a dyn Fn() -> u64,
    end: u64,
    nodes: u64,
    stop: bool,
    /// Positions that were there before: going back to them wins nothing.
    seen: &'a [Position],
}

/// How good it is for the side to move.
fn value(p: &Position) -> i32 {
    let crown = if p.rules == Rules::Thai { 330 } else { 160 };
    let mut sum = 0;
    for (i, &c) in p.cells.iter().enumerate() {
        let Some(side) = side_of(c) else { continue };
        let (x, y) = ((i % 8) as i32, (i / 8) as i32);
        let center = 3 - (2 * x - 7).abs() / 2;
        let v = if is_king(c) {
            crown + 2 * center + 3 - (2 * y - 7).abs() / 2
        } else {
            let gone = if side == DARK { 7 - y } else { y };
            // Men at home keep the others from getting kings.
            100 + 3 * gone + center + if gone == 0 { 9 } else { 0 }
        };
        sum += if side == p.turn { v } else { -v };
    }
    sum
}

impl Search<'_> {
    fn look(&mut self, p: &Position, depth: i32, ply: i32, mut alpha: i32, beta: i32) -> i32 {
        self.nodes += 1;
        if self.nodes.is_multiple_of(1024) && (self.clock)() >= self.end {
            self.stop = true;
        }
        if self.stop {
            return 0;
        }
        if p.is_drawn() || self.seen.iter().any(|s| s.cells == p.cells && s.turn == p.turn) {
            return 0;
        }
        let mut moves = p.moves();
        let Some(first) = moves.first() else { return ply - WON };
        let takes = !first.taken().is_empty();
        // It never stops in the middle of an exchange.
        if depth <= 0 && !takes || ply > 40 {
            return value(p);
        }
        // Long captures first.
        moves.sort_by_key(|m| std::cmp::Reverse(m.taken().len()));
        let mut best = -WON;
        for m in &moves {
            let mut next = *p;
            next.play(m);
            // A move without a choice costs no depth.
            let left = if moves.len() == 1 && ply < 20 { depth } else { depth - 1 };
            let v = -self.look(&next, left, ply + 1, -beta, -alpha);
            if self.stop {
                return 0;
            }
            best = best.max(v);
            alpha = alpha.max(v);
            if alpha >= beta {
                break;
            }
        }
        best
    }
}

/// The move of the computer at a level from 0 to 2.
pub fn best_move(p: &Position, seen: &[Position], level: usize, seed: u64, clock: &dyn Fn() -> u64) -> Option<Move> {
    let mut rng = Rng(seed | 1);
    let mut moves = p.moves();
    rng.shuffle(&mut moves);
    if moves.len() <= 1 {
        return moves.pop();
    }
    let end = if level == 2 { clock() + LONG } else { u64::MAX };
    let mut s = Search { clock, end, nodes: 0, stop: false, seen };
    if level < 2 {
        let (depth, slip) = [(2, 70), (5, 6)][level];
        let mut scored: Vec<(i32, Move)> = Vec::new();
        for m in moves {
            let mut next = *p;
            next.play(&m);
            // Small mistakes, larger on the easy level.
            let v = -s.look(&next, depth - 1, 1, -WON, WON) + rng.below(slip) as i32;
            scored.push((v, m));
        }
        return scored.into_iter().max_by_key(|m| m.0).map(|m| m.1);
    }
    for depth in 1..40 {
        let mut alpha = -WON;
        let mut best = 0;
        for (i, m) in moves.iter().enumerate() {
            let mut next = *p;
            next.play(m);
            let v = -s.look(&next, depth - 1, 1, -WON, -alpha);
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
        // The best one is the first to be looked at in the next round.
        let m = moves.remove(best);
        moves.insert(0, m);
        if alpha.abs() > WON - 100 {
            break;
        }
    }
    moves.into_iter().next()
}

/// Lets two levels play until somebody wins. Returns the winner and the number of moves.
pub fn duel(rules: Rules, levels: [usize; 2], most: usize, seed: u64, clock: &dyn Fn() -> u64) -> (Option<u8>, usize) {
    let mut p = Position::start(rules);
    let mut seen = Vec::new();
    for n in 0..most {
        if p.is_drawn() {
            return (None, n);
        }
        let Some(m) = best_move(&p, &seen, levels[usize::from(p.turn)], seed.wrapping_mul(31).wrapping_add(n as u64), clock) else {
            return (Some(1 - p.turn), n);
        };
        seen.push(p);
        p.play(&m);
    }
    (None, most)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{LIGHT, tests::board};

    fn never() -> u64 {
        0
    }

    #[test]
    fn no_level_gives_a_piece_away() {
        // On d4 the man would be taken for nothing.
        for rules in [Rules::Thai, Rules::English] {
            let p = board(rules, DARK, ["........", "........", ".....l..", "....l...", "........", "..d.....", "........", "d......."]);
            for level in 0..2 {
                let m = best_move(&p, &[], level, 5, &never).expect("a move");
                assert_ne!(m.text(), "c3-d4", "{rules:?}, level {level}");
            }
        }
    }

    #[test]
    fn a_better_level_wins_more_often() {
        for rules in [Rules::Thai, Rules::English] {
            let mut points = 0i32;
            for seed in 0..4 {
                let strong = (seed % 2) as u8;
                let levels = if strong == DARK { [1, 0] } else { [0, 1] };
                let (won, _) = duel(rules, levels, 150, seed + 1, &never);
                points += won.map_or(0, |w| if w == strong { 1 } else { -1 });
            }
            assert!(points >= 2, "{rules:?}: {points} of 4");
        }
    }

    #[test]
    fn it_stops_when_the_time_is_over() {
        let ticks = std::cell::Cell::new(0);
        let clock = || {
            ticks.set(ticks.get() + 100);
            ticks.get()
        };
        assert!(best_move(&Position::start(Rules::Thai), &[], 2, 1, &clock).is_some());
        assert!(ticks.get() < 3000);
    }

    #[test]
    fn who_cannot_move_has_no_move() {
        let p = board(Rules::Thai, LIGHT, ["........", "........", "........", "........", "...d....", "........", "........", "........"]);
        assert!(best_move(&p, &[], 2, 1, &never).is_none());
    }
}
