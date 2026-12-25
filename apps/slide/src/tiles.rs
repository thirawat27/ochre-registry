//! The rules: tiles in a square with one place free, and only those next to it move.

use crate::table::Rng;

pub const SIZES: [usize; 3] = [3, 4, 5];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tiles {
    pub n: usize,
    /// Which tile lies on each place, from 0. The last one is the free place.
    pub at: Vec<u8>,
}

impl Tiles {
    pub fn solved(n: usize) -> Self {
        Self { n, at: (0..(n * n) as u8).collect() }
    }

    /// A mixture that can be solved, and that is not solved yet.
    pub fn shuffled(n: usize, rng: &mut Rng) -> Self {
        let mut t = Self::solved(n);
        loop {
            rng.shuffle(&mut t.at);
            if !t.can_be_solved() {
                // Two tiles that change places make the other half of all mixtures.
                let two: Vec<usize> = (0..n * n).filter(|&i| i != t.hole()).take(2).collect();
                t.at.swap(two[0], two[1]);
            }
            if !t.is_solved() {
                return t;
            }
        }
    }

    pub fn is_solved(&self) -> bool {
        self.at.iter().enumerate().all(|(i, &t)| i == usize::from(t))
    }

    pub fn hole(&self) -> usize {
        self.at.iter().position(|&t| usize::from(t) == self.n * self.n - 1).unwrap_or(0)
    }

    /// Every move changes both the order of the tiles and the row of the free place, or neither.
    pub fn can_be_solved(&self) -> bool {
        let last = (self.n * self.n - 1) as u8;
        let tiles: Vec<u8> = self.at.iter().copied().filter(|&t| t != last).collect();
        let wrong: usize = tiles.iter().enumerate().map(|(i, a)| tiles[i..].iter().filter(|b| a > b).count()).sum();
        let below = self.n - 1 - self.hole() / self.n;
        (wrong + if self.n.is_multiple_of(2) { below } else { 0 }).is_multiple_of(2)
    }

    /// Moves the tiles between a place and the free one, when they are in one row or column.
    /// Returns how many moved.
    pub fn push(&mut self, place: usize) -> usize {
        let (n, hole) = (self.n, self.hole());
        let (dx, dy) = ((place % n) as i32 - (hole % n) as i32, (place / n) as i32 - (hole / n) as i32);
        if place >= n * n || place == hole || dx != 0 && dy != 0 {
            return 0;
        }
        let step = dx.signum() + dy.signum() * n as i32;
        let many = (dx + dy).unsigned_abs() as usize;
        for i in 0..many as i32 {
            let a = hole as i32 + i * step;
            self.at.swap(a as usize, (a + step) as usize);
        }
        many
    }

    /// Moves one tile in a direction, into the free place.
    pub fn step(&mut self, (dx, dy): (i32, i32)) -> usize {
        let (n, hole) = (self.n as i32, self.hole() as i32);
        let (x, y) = (hole % n - dx, hole / n - dy);
        if (0..n).contains(&x) && (0..n).contains(&y) { self.push((y * n + x) as usize) } else { 0 }
    }

    /// The numbers row by row, `.` for the free place.
    pub fn text(&self) -> String {
        let name = |&t: &u8| if usize::from(t) + 1 == self.at.len() { ".".into() } else { (t + 1).to_string() };
        let rows: Vec<String> = self.at.chunks(self.n).map(|r| r.iter().map(name).collect::<Vec<_>>().join(" ")).collect();
        rows.join(" / ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_move_into_the_free_place_only() {
        let mut t = Tiles::solved(4);
        assert_eq!((t.push(0), t.push(15), t.push(99)), (0, 0, 0));
        assert_eq!(t.push(14), 1);
        assert_eq!(t.text(), "1 2 3 4 / 5 6 7 8 / 9 10 11 12 / 13 14 . 15");
        assert_eq!(t.push(2), 3, "three of a column at once");
        assert_eq!(t.text(), "1 2 . 4 / 5 6 3 8 / 9 10 7 12 / 13 14 11 15");
        t.push(14);
        t.push(15);
        assert!(t.is_solved());
    }

    #[test]
    fn a_tile_goes_where_the_arrow_points() {
        let mut t = Tiles::solved(3);
        assert_eq!((t.step((-1, 0)), t.step((0, -1))), (0, 0), "nothing is on the other side");
        assert_eq!(t.step((1, 0)), 1);
        assert_eq!(t.text(), "1 2 3 / 4 5 6 / 7 . 8");
        assert_eq!((t.step((0, 1)), t.step((-1, 0)), t.step((0, -1))), (1, 1, 1));
        assert_eq!(t.text(), "1 2 3 / 4 6 8 / 7 5 .");
    }

    #[test]
    fn half_of_all_orders_can_be_solved() {
        // All 24 orders of a 2 by 2 square, against those that moves really reach.
        let mut reached = vec![Tiles::solved(2)];
        let mut i = 0;
        while i < reached.len() {
            for d in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let mut t = reached[i].clone();
                if t.step(d) > 0 && !reached.contains(&t) {
                    reached.push(t);
                }
            }
            i += 1;
        }
        assert_eq!(reached.len(), 12);
        for k in 0..256u32 {
            let at: Vec<u8> = (0..4).map(|i| (k >> (2 * i) & 3) as u8).collect();
            let mut sorted = at.clone();
            sorted.sort_unstable();
            if sorted == [0, 1, 2, 3] {
                let t = Tiles { n: 2, at };
                assert_eq!(t.can_be_solved(), reached.contains(&t), "{}", t.text());
            }
        }
    }

    #[test]
    fn mixtures_can_be_solved_and_stay_so() {
        let mut rng = Rng(9);
        for n in SIZES {
            for _ in 0..200 {
                let mut t = Tiles::shuffled(n, &mut rng);
                assert!(t.can_be_solved() && !t.is_solved());
                t.push(rng.below(n * n));
                assert!(t.can_be_solved(), "a move does not change that");
            }
        }
    }
}
