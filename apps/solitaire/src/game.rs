//! The rules of Klondike: seven piles that go down in turns of color, and four homes that go up from
//! the ace.

use crate::table::Rng;

/// A card: four suits of thirteen, from the ace to the king.
pub type Card = u8;

pub fn rank(c: Card) -> u8 {
    c % 13
}

/// 0 spades, 1 hearts, 2 clubs, 3 diamonds.
pub fn suit(c: Card) -> usize {
    usize::from(c / 13)
}

pub fn is_red(c: Card) -> bool {
    suit(c) % 2 == 1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Stock,
    Waste,
    Home(usize),
    Pile(usize),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pile {
    pub cards: Vec<Card>,
    /// So many of them, from the first one, show their back.
    pub hidden: usize,
}

impl Pile {
    pub fn open(&self) -> &[Card] {
        &self.cards[self.hidden..]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    /// How many cards are drawn at once: 1 or 3.
    pub draw: usize,
    /// The last one is drawn first.
    pub stock: Vec<Card>,
    pub waste: Vec<Card>,
    /// How many cards of the waste lie side by side.
    pub fan: usize,
    /// Cards in each home, by suit.
    pub homes: [u8; 4],
    pub piles: [Pile; 7],
    pub moves: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    Move(Place, usize, Place),
    Draw,
}

impl Game {
    pub fn deal(seed: u64, draw: usize) -> Self {
        let mut cards: Vec<Card> = (0..52).collect();
        Rng(seed | 1).shuffle(&mut cards);
        let piles = std::array::from_fn(|i| Pile { cards: cards.split_off(cards.len() - i - 1), hidden: i });
        Self { draw, stock: cards, waste: Vec::new(), fan: 0, homes: [0; 4], piles, moves: 0 }
    }

    pub fn is_won(&self) -> bool {
        self.homes == [13; 4]
    }

    /// Nothing is hidden and nothing is left to draw: the rest goes home by itself.
    pub fn is_clear(&self) -> bool {
        self.stock.is_empty() && self.waste.is_empty() && self.piles.iter().all(|p| p.hidden == 0)
    }

    /// The last `count` cards of a place, if they can be taken together.
    pub fn taken(&self, from: Place, count: usize) -> Option<Vec<Card>> {
        match from {
            Place::Waste if count == 1 => self.waste.last().map(|c| vec![*c]),
            Place::Home(s) if count == 1 && self.homes[s] > 0 => Some(vec![s as u8 * 13 + self.homes[s] - 1]),
            Place::Pile(i) if count > 0 => {
                let open = self.piles[i].open();
                open.len().checked_sub(count).map(|n| open[n..].to_vec())
            }
            _ => None,
        }
    }

    /// Whether these cards may lie there.
    pub fn fits(&self, cards: &[Card], to: Place) -> bool {
        let Some(&first) = cards.first() else { return false };
        match to {
            Place::Home(s) => cards.len() == 1 && suit(first) == s && rank(first) == self.homes[s],
            Place::Pile(i) => match self.piles[i].cards.last() {
                Some(&on) => is_red(on) != is_red(first) && rank(on) == rank(first) + 1,
                None => rank(first) == 12,
            },
            _ => false,
        }
    }

    pub fn can_move(&self, from: Place, count: usize, to: Place) -> bool {
        from != to && self.taken(from, count).is_some_and(|c| self.fits(&c, to))
    }

    pub fn play(&mut self, from: Place, count: usize, to: Place) -> bool {
        let Some(cards) = self.taken(from, count).filter(|c| from != to && self.fits(c, to)) else { return false };
        match from {
            Place::Waste => {
                self.waste.pop();
                self.fan = self.fan.saturating_sub(1).max(1).min(self.waste.len());
            }
            Place::Home(s) => self.homes[s] -= 1,
            Place::Pile(i) => {
                let p = &mut self.piles[i];
                p.cards.truncate(p.cards.len() - count);
                // The next one turns over.
                p.hidden = p.hidden.min(p.cards.len().saturating_sub(1));
            }
            Place::Stock => return false,
        }
        match to {
            Place::Home(s) => self.homes[s] += 1,
            Place::Pile(i) => self.piles[i].cards.extend(cards),
            _ => {}
        }
        self.moves += 1;
        true
    }

    /// Draws, or turns the waste over when nothing is left to draw.
    pub fn draw(&mut self) -> bool {
        if self.stock.is_empty() {
            if self.waste.is_empty() {
                return false;
            }
            self.stock = std::mem::take(&mut self.waste);
            self.stock.reverse();
            self.fan = 0;
        } else {
            self.fan = self.draw.min(self.stock.len());
            for _ in 0..self.fan {
                self.waste.extend(self.stock.pop());
            }
        }
        self.moves += 1;
        true
    }

    /// Where a card goes when somebody clicks it twice: home, or else to a pile.
    pub fn best_place(&self, from: Place, count: usize) -> Option<Place> {
        let homes = (0..4).map(Place::Home).filter(|_| !matches!(from, Place::Home(_)));
        // A pile with cards before an empty one.
        let mut piles: Vec<usize> = (0..7).collect();
        piles.sort_by_key(|&i| self.piles[i].cards.is_empty());
        homes.chain(piles.into_iter().map(Place::Pile)).find(|&to| self.can_move(from, count, to))
    }

    /// No card can still need this one in a pile.
    fn is_safe(&self, c: Card) -> bool {
        let other = |s: usize| self.homes[s];
        let least = if is_red(c) { other(0).min(other(2)) } else { other(1).min(other(3)) };
        rank(c) <= 1 || rank(c) <= least
    }

    fn sources(&self) -> impl Iterator<Item = (Place, Card)> {
        let piles = self.piles.iter().enumerate().filter_map(|(i, p)| Some((Place::Pile(i), *p.cards.last()?)));
        self.waste.last().map(|c| (Place::Waste, *c)).into_iter().chain(piles)
    }

    /// A move that helps, and nothing when there is none left.
    pub fn hint(&self) -> Option<Hint> {
        let home = |safe: bool| {
            self.sources().find_map(|(from, c)| {
                let to = Place::Home(suit(c));
                (self.can_move(from, 1, to) && (!safe || self.is_safe(c))).then_some(Hint::Move(from, 1, to))
            })
        };
        let to_pile = |from: Place, count: usize| (0..7).map(Place::Pile).find(|&to| self.can_move(from, count, to)).map(|to| Hint::Move(from, count, to));
        if let Some(h) = home(true) {
            return Some(h);
        }
        // A king waits for an empty pile.
        let king =
            self.waste.last().is_some_and(|&c| rank(c) == 12) || self.piles.iter().any(|p| p.hidden > 0 && p.open().first().is_some_and(|&c| rank(c) == 12));
        // The deepest pile first.
        let mut deep: Vec<usize> = (0..7).filter(|&i| !self.piles[i].cards.is_empty()).collect();
        deep.sort_by_key(|&i| std::cmp::Reverse(self.piles[i].hidden));
        for i in deep {
            let p = &self.piles[i];
            let from_king = p.open().first().is_some_and(|&c| rank(c) == 12);
            if (p.hidden > 0 || king && !from_king)
                && let Some(h) = to_pile(Place::Pile(i), p.open().len())
            {
                return Some(h);
            }
        }
        if let Some(h) = to_pile(Place::Waste, 1).or_else(|| home(false)) {
            return Some(h);
        }
        // A part of a pile moves away, and the card under it goes home.
        for (i, p) in self.piles.iter().enumerate() {
            for count in 1..p.open().len() {
                let under = p.open()[p.open().len() - count - 1];
                if self.fits(&[under], Place::Home(suit(under)))
                    && let Some(h) = to_pile(Place::Pile(i), count)
                {
                    return Some(h);
                }
            }
        }
        self.draws_help().then_some(Hint::Draw)
    }

    /// Whether going through the stock once brings up a card that fits somewhere.
    fn draws_help(&self) -> bool {
        let mut g = self.clone();
        let mut turned = 0;
        while turned < 2 {
            turned += usize::from(g.stock.is_empty());
            if !g.draw() {
                return false;
            }
            if let Some(&c) = g.waste.last()
                && (g.fits(&[c], Place::Home(suit(c))) || (0..7).any(|i| g.fits(&[c], Place::Pile(i))))
            {
                return true;
            }
        }
        false
    }

    /// The game as text, to keep it in a file.
    pub fn to_text(&self) -> String {
        let list = |v: &[Card]| v.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" ");
        let mut lines = vec![format!("{} {} {}", self.draw, self.moves, self.fan), list(&self.stock), list(&self.waste), list(&self.homes)];
        lines.extend(self.piles.iter().map(|p| format!("{} {}", p.hidden, list(&p.cards)).trim_end().to_owned()));
        lines.join("\n") + "\n"
    }

    /// Reads it again. Every card has to be there once.
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines().map(|l| l.split_whitespace().map(|w| w.parse::<u32>().ok()).collect::<Option<Vec<u32>>>());
        let mut next = || lines.next().flatten();
        let cards = |v: &[u32]| v.iter().map(|&c| u8::try_from(c).ok().filter(|c| *c < 52)).collect::<Option<Vec<Card>>>();
        let [draw, moves, fan] = next()?[..] else { return None };
        let (stock, waste) = (cards(&next()?)?, cards(&next()?)?);
        let homes: [u32; 4] = next()?.try_into().ok()?;
        let mut piles: [Pile; 7] = Default::default();
        for p in &mut piles {
            let line = next()?;
            let (hidden, rest) = line.split_first()?;
            *p = Pile { cards: cards(rest)?, hidden: *hidden as usize };
            let runs = p.hidden <= p.cards.len() && p.open().windows(2).all(|w| is_red(w[0]) != is_red(w[1]) && rank(w[0]) == rank(w[1]) + 1);
            if !runs || p.open().is_empty() && !p.cards.is_empty() {
                return None;
            }
        }
        if !matches!(draw, 1 | 3) || homes.iter().any(|h| *h > 13) || fan > draw || fan as usize > waste.len() {
            return None;
        }
        let homes = homes.map(|h| h as u8);
        let mut all: Vec<Card> = stock.iter().chain(&waste).chain(piles.iter().flat_map(|p| &p.cards)).copied().collect();
        all.extend((0..4).flat_map(|s| (0..homes[s]).map(move |r| s as u8 * 13 + r)));
        all.sort_unstable();
        all.iter().copied().eq(0..52).then_some(Self { draw: draw as usize, stock, waste, fan: fan as usize, homes, piles, moves })
    }
}

/// Plays by the hints alone, for at most so many moves. Returns whether that wins.
pub fn play_by_hints(g: &mut Game, most: u32) -> bool {
    while g.moves < most && !g.is_won() {
        let done = match g.hint() {
            Some(Hint::Move(from, count, to)) => g.play(from, count, to),
            Some(Hint::Draw) => g.draw(),
            None => false,
        };
        if !done {
            break;
        }
    }
    g.is_won()
}

/// `7H`, `10S`, `KD`.
pub fn name(c: Card) -> String {
    format!("{}{}", RANKS[usize::from(rank(c))], ["S", "H", "C", "D"][suit(c)])
}

pub const RANKS: [&str; 13] = ["A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K"];

#[cfg(test)]
mod tests {
    use super::*;

    const SPADE: u8 = 0;
    const HEART: u8 = 13;
    const CLUB: u8 = 26;
    const DIAMOND: u8 = 39;

    fn empty() -> Game {
        Game { draw: 1, stock: Vec::new(), waste: Vec::new(), fan: 0, homes: [0; 4], piles: Default::default(), moves: 0 }
    }

    #[test]
    fn a_deal_has_every_card_once() {
        for seed in 1..50 {
            let g = Game::deal(seed, 3);
            assert_eq!(g.stock.len(), 24);
            assert!(g.piles.iter().enumerate().all(|(i, p)| p.cards.len() == i + 1 && p.hidden == i));
            assert_eq!(Game::parse(&g.to_text()), Some(g), "it is read again only when all cards are there");
        }
        assert_ne!(Game::deal(1, 1), Game::deal(3, 1));
    }

    #[test]
    fn piles_go_down_in_turns_of_color() {
        let mut g = empty();
        g.piles[0].cards = vec![HEART + 7];
        g.piles[1].cards = vec![SPADE + 6];
        g.piles[2].cards = vec![DIAMOND + 6];
        g.piles[3].cards = vec![CLUB + 12, DIAMOND + 11];
        assert!(g.can_move(Place::Pile(1), 1, Place::Pile(0)), "a black seven on a red eight");
        assert!(!g.can_move(Place::Pile(2), 1, Place::Pile(0)), "red on red");
        assert!(!g.can_move(Place::Pile(0), 1, Place::Pile(1)), "an eight on a seven");
        assert!(!g.can_move(Place::Pile(1), 1, Place::Pile(5)), "only a king goes to an empty pile");
        assert!(!g.can_move(Place::Pile(3), 1, Place::Pile(5)));
        assert!(g.play(Place::Pile(3), 2, Place::Pile(5)));
        assert_eq!(g.piles[5].cards, [CLUB + 12, DIAMOND + 11]);
        assert!(!g.play(Place::Pile(3), 1, Place::Pile(0)), "nothing is left there");
    }

    #[test]
    fn homes_go_up_from_the_ace() {
        let mut g = empty();
        g.piles[0] = Pile { cards: vec![HEART + 1, HEART], hidden: 1 };
        assert!(!g.can_move(Place::Pile(0), 1, Place::Home(0)), "another suit");
        assert!(g.play(Place::Pile(0), 1, Place::Home(1)));
        assert_eq!((g.piles[0].hidden, g.piles[0].open()), (0, &[HEART + 1][..]), "the next one turns over");
        assert!(g.play(Place::Pile(0), 1, Place::Home(1)));
        g.piles[1].cards = vec![SPADE + 2];
        assert!(g.play(Place::Home(1), 1, Place::Pile(1)), "a card may come back");
        assert_eq!(g.homes, [0, 1, 0, 0]);
    }

    #[test]
    fn the_stock_goes_round() {
        let mut g = Game::deal(9, 3);
        let first = g.stock.clone();
        for _ in 0..8 {
            assert!(g.draw());
        }
        assert_eq!((g.stock.len(), g.waste.len(), g.fan), (0, 24, 3));
        assert!(g.draw());
        assert_eq!((&g.stock, g.waste.len(), g.fan), (&first, 0, 0));
        assert!(!empty().draw(), "nothing to draw at all");
        let mut one = empty();
        one.stock = vec![3, 4];
        (one.draw, one.fan) = (3, 0);
        assert!(one.draw());
        assert_eq!((one.waste.as_slice(), one.fan), (&[4, 3][..], 2));
    }

    #[test]
    fn the_fan_gets_smaller_when_a_card_is_taken() {
        let mut g = empty();
        (g.draw, g.waste, g.fan) = (3, vec![SPADE + 5, SPADE, HEART], 3);
        assert!(g.play(Place::Waste, 1, Place::Home(1)));
        assert!(g.play(Place::Waste, 1, Place::Home(0)));
        assert_eq!((g.waste.len(), g.fan), (1, 1));
        g.homes[0] = 5;
        assert!(g.play(Place::Waste, 1, Place::Home(0)));
        assert_eq!((g.waste.len(), g.fan), (0, 0));
    }

    #[test]
    fn hints_are_legal_end_and_sometimes_win() {
        let mut won = 0;
        for seed in 1..=300 {
            let mut g = Game::deal(seed * 2 + 1, 1);
            won += usize::from(play_by_hints(&mut g, 5000));
            assert!(g.moves < 5000, "seed {seed}: the hints go round in circles");
            assert!(Game::parse(&g.to_text()).is_some(), "seed {seed}: a card is lost");
        }
        assert!(won > 60, "only {won} of 300 games were won");
    }

    #[test]
    fn a_lost_game_has_no_hint() {
        let mut g = empty();
        g.waste = vec![SPADE + 5];
        g.piles[0] = Pile { cards: vec![SPADE, CLUB + 5], hidden: 1 };
        assert_eq!(g.hint(), None);
        g.piles[1].cards = vec![HEART + 6];
        assert_eq!(g.hint(), Some(Hint::Move(Place::Pile(0), 1, Place::Pile(1))));
    }

    #[test]
    fn a_double_click_finds_the_place() {
        let mut g = empty();
        g.piles[0].cards = vec![DIAMOND];
        g.piles[2].cards = vec![SPADE + 1];
        assert_eq!(g.best_place(Place::Pile(0), 1), Some(Place::Home(3)), "home before a pile");
        g.piles[3].cards = vec![SPADE + 12];
        assert_eq!(g.best_place(Place::Pile(3), 1), Some(Place::Pile(1)));
        assert_eq!(g.best_place(Place::Stock, 1), None);
    }

    #[test]
    fn damaged_files_are_refused() {
        let good = Game::deal(5, 1).to_text();
        assert!(Game::parse(&good).is_some());
        assert_eq!(Game::parse(""), None);
        assert_eq!(Game::parse(&good.replacen("1 0 0", "2 0 0", 1)), None);
        assert_eq!(Game::parse(&good.replacen("\n0 0 0 0\n", "\n1 0 0 0\n", 1)), None, "a card twice");
        for n in 0..good.len() {
            // Whatever is cut off, it only must not panic.
            _ = Game::parse(&good[..n]);
        }
    }
}
