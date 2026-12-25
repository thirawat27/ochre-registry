//! The rules of Thai checkers (makhos) and of English draughts.
//!
//! Both are played on the dark squares, men go forward, and who can take has to. What differs: Thai
//! checkers has 8 men each and kings that fly over any distance, but that land right behind what
//! they take; English draughts has 12 men each and kings that go one step in every direction.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rules {
    Thai,
    English,
}

pub const DARK: u8 = 0;
pub const LIGHT: u8 = 1;

/// What is on a square: nothing, or a man or king of a side.
pub type Cell = u8;
pub const EMPTY: Cell = 0;

pub const fn man(side: u8) -> Cell {
    1 + 2 * side
}

pub const fn king(side: u8) -> Cell {
    2 + 2 * side
}

pub fn side_of(c: Cell) -> Option<u8> {
    (c != EMPTY).then(|| (c - 1) / 2)
}

pub fn is_king(c: Cell) -> bool {
    c != EMPTY && c.is_multiple_of(2)
}

/// So many moves without a man that moves and without a piece that is taken end a game.
const MOST_QUIET: u16 = 80;

/// A move: the squares that a piece goes to, one after the other, and what it takes on the way.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Move {
    path: [u8; 14],
    long: u8,
    taken: [u8; 13],
    takes: u8,
}

impl Move {
    fn from(at: u8) -> Self {
        let mut path = [0; 14];
        path[0] = at;
        Self { path, long: 1, taken: [0; 13], takes: 0 }
    }

    fn step(mut self, to: u8, over: Option<u8>) -> Self {
        self.path[usize::from(self.long)] = to;
        self.long += 1;
        if let Some(o) = over {
            self.taken[usize::from(self.takes)] = o;
            self.takes += 1;
        }
        self
    }

    /// From the first square to the last.
    pub fn path(&self) -> &[u8] {
        &self.path[..usize::from(self.long)]
    }

    pub fn taken(&self) -> &[u8] {
        &self.taken[..usize::from(self.takes)]
    }

    pub fn last(&self) -> u8 {
        self.path[usize::from(self.long) - 1]
    }

    /// `c3-d4`, or `c3xe5xg7` when something is taken.
    pub fn text(&self) -> String {
        let names: Vec<String> = self.path().iter().map(|&s| name(s)).collect();
        names.join(if self.takes > 0 { "x" } else { "-" })
    }
}

impl std::fmt::Debug for Move {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text())
    }
}

/// `a1` is the lower left square.
pub fn name(square: u8) -> String {
    format!("{}{}", char::from(b'a' + square % 8), 8 - square / 8)
}

pub fn is_playable(square: usize) -> bool {
    (square % 8 + square / 8) % 2 == 1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub rules: Rules,
    /// Row by row from the top. Dark begins at the bottom.
    pub cells: [Cell; 64],
    pub turn: u8,
    /// Moves since a man moved or something was taken.
    pub quiet: u16,
}

const WAYS: [(i8, i8); 4] = [(-1, -1), (1, -1), (-1, 1), (1, 1)];

fn go(from: u8, (dx, dy): (i8, i8)) -> Option<u8> {
    let (x, y) = ((from % 8) as i8 + dx, (from / 8) as i8 + dy);
    ((0..8).contains(&x) && (0..8).contains(&y)).then_some((y * 8 + x) as u8)
}

/// The row in which the men of a side become kings.
fn is_last_row(side: u8, square: u8) -> bool {
    square / 8 == if side == DARK { 0 } else { 7 }
}

impl Position {
    pub fn start(rules: Rules) -> Self {
        let rows = if rules == Rules::Thai { 2 } else { 3 };
        let cells = std::array::from_fn(|i| match i / 8 {
            _ if !is_playable(i) => EMPTY,
            y if y < rows => man(LIGHT),
            y if y >= 8 - rows => man(DARK),
            _ => EMPTY,
        });
        Self { rules, cells, turn: DARK, quiet: 0 }
    }

    fn at(&self, s: u8) -> Cell {
        self.cells[usize::from(s)]
    }

    pub fn count(&self, side: u8) -> usize {
        self.cells.iter().filter(|&&c| side_of(c) == Some(side)).count()
    }

    /// The directions in which a piece moves and takes.
    fn ways(c: Cell) -> &'static [(i8, i8)] {
        match c {
            _ if is_king(c) => &WAYS,
            _ if side_of(c) == Some(DARK) => &WAYS[..2],
            _ => &WAYS[2..],
        }
    }

    fn flies(&self, c: Cell) -> bool {
        self.rules == Rules::Thai && is_king(c)
    }

    /// What a piece on `from` can take in a direction: the piece, and the square behind it.
    fn prey(&self, c: Cell, from: u8, way: (i8, i8)) -> Option<(u8, u8)> {
        let mut at = go(from, way)?;
        while self.at(at) == EMPTY && self.flies(c) {
            at = go(at, way)?;
        }
        let enemy = side_of(self.at(at)).is_some_and(|s| Some(s) != side_of(c));
        let behind = go(at, way).filter(|_| enemy)?;
        (self.at(behind) == EMPTY).then_some((at, behind))
    }

    fn captures(&mut self, c: Cell, m: Move, all: &mut Vec<Move>) {
        let from = m.last();
        let mut further = false;
        // A man that has become a king waits for the next turn.
        let crowned = m.takes > 0 && !is_king(c) && is_last_row(self.turn, from);
        if !crowned {
            for &way in Self::ways(c) {
                if let Some((over, to)) = self.prey(c, from, way) {
                    further = true;
                    let was = std::mem::replace(&mut self.cells[usize::from(over)], EMPTY);
                    self.captures(c, m.step(to, Some(over)), all);
                    self.cells[usize::from(over)] = was;
                }
            }
        }
        if !further && m.takes > 0 {
            all.push(m);
        }
    }

    /// All legal moves. Taking is a duty, and has to go on as long as it can.
    pub fn moves(&self) -> Vec<Move> {
        let mut all = Vec::with_capacity(16);
        let mut p = *self;
        let own = |i: u8| side_of(self.at(i)) == Some(self.turn);
        for i in (0..64).filter(|&i| own(i)) {
            let c = std::mem::replace(&mut p.cells[usize::from(i)], EMPTY);
            p.captures(c, Move::from(i), &mut all);
            p.cells[usize::from(i)] = c;
        }
        if !all.is_empty() {
            return all;
        }
        for i in (0..64).filter(|&i| own(i)) {
            let c = self.at(i);
            for &way in Self::ways(c) {
                let mut to = go(i, way);
                while let Some(t) = to.filter(|&t| self.at(t) == EMPTY) {
                    all.push(Move::from(i).step(t, None));
                    to = if self.flies(c) { go(t, way) } else { None };
                }
            }
        }
        all
    }

    pub fn play(&mut self, m: &Move) {
        let (from, to) = (usize::from(m.path[0]), m.last());
        let mut c = std::mem::replace(&mut self.cells[from], EMPTY);
        self.quiet = if m.takes > 0 || !is_king(c) { 0 } else { self.quiet + 1 };
        for &t in m.taken() {
            self.cells[usize::from(t)] = EMPTY;
        }
        if is_last_row(self.turn, to) {
            c = king(self.turn);
        }
        self.cells[usize::from(to)] = c;
        self.turn = 1 - self.turn;
    }

    /// Neither side gets any further.
    pub fn is_drawn(&self) -> bool {
        self.quiet >= MOST_QUIET
    }

    /// The board, 64 letters: `d` and `l` men, `D` and `L` kings, `.` nothing.
    pub fn text(&self) -> String {
        self.cells.iter().map(|&c| char::from(b".dDlL"[usize::from(c)])).collect()
    }

    /// Finds a legal move by its text.
    pub fn find(&self, text: &str) -> Option<Move> {
        self.moves().into_iter().find(|m| m.text() == text)
    }
}

/// Counts the positions after so many moves, to check the rules against known numbers.
pub fn perft(p: &Position, depth: u32) -> u64 {
    if depth == 0 {
        return 1;
    }
    p.moves()
        .iter()
        .map(|m| {
            let mut next = *p;
            next.play(m);
            perft(&next, depth - 1)
        })
        .sum()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A position from a drawing, the top row first.
    pub fn board(rules: Rules, turn: u8, rows: [&str; 8]) -> Position {
        let text: Vec<u8> = rows.concat().bytes().collect();
        let cells = std::array::from_fn(|i| b".dDlL".iter().position(|c| *c == text[i]).expect("a letter of a board") as Cell);
        Position { rules, cells, turn, quiet: 0 }
    }

    fn texts(p: &Position) -> Vec<String> {
        let mut all: Vec<String> = p.moves().iter().map(Move::text).collect();
        all.sort();
        all
    }

    #[test]
    fn english_draughts_has_the_known_number_of_positions() {
        let p = Position::start(Rules::English);
        assert_eq!([1, 2, 3, 4, 5, 6, 7].map(|d| perft(&p, d)), [7, 49, 302, 1469, 7361, 36768, 179_740]);
    }

    #[test]
    fn thai_checkers_begins_with_two_rows() {
        let p = Position::start(Rules::Thai);
        assert_eq!((p.count(DARK), p.count(LIGHT), p.turn), (8, 8, DARK));
        assert_eq!(texts(&p), ["b2-a3", "b2-c3", "d2-c3", "d2-e3", "f2-e3", "f2-g3", "h2-g3"]);
        assert_eq!(perft(&p, 2), 49);
    }

    #[test]
    fn men_only_take_forward() {
        for rules in [Rules::Thai, Rules::English] {
            let p = board(rules, DARK, ["........", "........", "........", "........", "...d....", "..l.....", "........", "........"]);
            assert_eq!(texts(&p), ["d4-c5", "d4-e5"], "{rules:?}");
        }
    }

    #[test]
    fn taking_is_a_duty_and_goes_on() {
        for rules in [Rules::Thai, Rules::English] {
            let p = board(rules, DARK, ["........", "........", ".....l..", "........", "...l....", "..d.....", "........", "d......."]);
            assert_eq!(texts(&p), ["c3xe5xg7"], "{rules:?}");
            let mut q = p;
            q.play(&p.moves()[0]);
            assert_eq!((q.count(LIGHT), q.count(DARK), q.turn), (0, 2, LIGHT));
            assert!(q.moves().is_empty(), "nothing left: light has lost");
        }
    }

    #[test]
    fn a_king_flies_only_in_thai_checkers() {
        let rows = ["........", "........", "........", "........", "...D....", "........", "........", "........"];
        assert_eq!(board(Rules::English, DARK, rows).moves().len(), 4);
        assert_eq!(board(Rules::Thai, DARK, rows).moves().len(), 13);
    }

    #[test]
    fn a_flying_king_lands_right_behind() {
        let p = board(Rules::Thai, DARK, ["........", "......l.", "........", "........", "........", "........", ".D......", "........"]);
        assert_eq!(texts(&p), ["b2xh8"]);
        let p = board(Rules::Thai, DARK, ["........", "........", "........", "....l...", "........", "..l.....", ".D......", "........"]);
        assert!(texts(&p).contains(&"b2xd4xf6".to_string()), "{:?}", texts(&p));
        // Two in a row protect each other.
        let p = board(Rules::Thai, DARK, ["........", "........", "........", "....l...", "...l....", "........", ".D......", "........"]);
        assert!(texts(&p).iter().all(|m| !m.contains('x')));
    }

    #[test]
    fn a_flying_king_goes_on_from_a_distance_and_turns_back() {
        // It takes d4, lands on e5, and sees g3 two steps further in another direction.
        let p = board(Rules::Thai, DARK, ["........", "........", "........", "........", "...l....", "......l.", "........", "D......."]);
        assert_eq!(texts(&p), ["a1xe5xh2"]);
        // Taken pieces are gone at once, so that it may cross the square again.
        let p = board(Rules::Thai, DARK, ["........", "..l.l...", "........", "..l.l...", "...D....", "........", "........", "........"]);
        assert!(p.moves().iter().any(|m| m.taken().len() == 4), "{:?}", texts(&p));
    }

    #[test]
    fn a_new_king_waits() {
        for rules in [Rules::Thai, Rules::English] {
            let p = board(rules, DARK, ["........", "..l.l...", ".d......", "........", "........", "........", "........", "........"]);
            assert_eq!(texts(&p), ["b6xd8"], "{rules:?}");
            let mut q = p;
            q.play(&p.moves()[0]);
            assert_eq!(q.cells[3], king(DARK));
        }
    }

    #[test]
    fn long_games_without_an_event_end() {
        let mut p = board(Rules::English, DARK, [".L......", "........", "........", "........", "........", "........", "........", "d.....D."]);
        p.quiet = MOST_QUIET - 1;
        let mut man = p;
        man.play(&p.find("a1-b2").expect("the man moves"));
        assert!(man.quiet == 0 && !man.is_drawn());
        p.play(&p.find("g1-f2").expect("the king moves"));
        assert!(p.is_drawn());
    }

    #[test]
    fn moves_are_found_by_their_text() {
        let p = Position::start(Rules::English);
        assert!(p.find("b6-a5").is_none(), "the other side");
        assert!(p.find("c3-d4").is_some() && p.find("c3-c4").is_none() && p.find("").is_none());
    }
}
