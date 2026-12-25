//! Decks of cards, and when each card comes back.
//!
//! A card that was known comes back after a longer time, one that was not after a short one. How
//! fast the time grows belongs to the card: its ease.

use notes::keep::{Read, from_text, to_text};

/// Where the decks are kept.
pub const FILE: &str = "/home/.flashcards";
pub const MAX_CARDS: usize = 20_000;
/// Letters on one side.
pub const MAX_TEXT: usize = 500;
/// New cards of a deck in one day.
pub const NEW_A_DAY: usize = 20;
/// Ease in percent: at the beginning, and the least.
const EASE: u32 = 250;
const LEAST: u32 = 130;
/// The longest time until a card comes back, in days.
const LONGEST: u32 = 3650;

/// How well a card was known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grade {
    Again,
    Hard,
    Good,
    Easy,
}

pub const GRADES: [Grade; 4] = [Grade::Again, Grade::Hard, Grade::Good, Grade::Easy];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    pub front: String,
    pub back: String,
    /// The day it was seen first, and the day it comes back. A new card has neither.
    pub begun: Option<i64>,
    pub due: i64,
    /// Days between the last two times.
    pub wait: u32,
    pub ease: u32,
}

impl Card {
    pub fn new(front: &str, back: &str) -> Self {
        let cut = |s: &str| s.trim().chars().take(MAX_TEXT).collect::<String>();
        Self { front: cut(front), back: cut(back), begun: None, due: 0, wait: 0, ease: EASE }
    }

    /// Days until it comes back after a grade. None is today.
    pub fn next(&self, g: Grade) -> u32 {
        let grown = |percent: u32| (self.wait.saturating_mul(percent) / 100).clamp(self.wait + 1, LONGEST.max(self.wait + 1)).min(LONGEST);
        match (g, self.wait) {
            (Grade::Again, _) => 0,
            (Grade::Hard | Grade::Good, 0) => 1,
            (Grade::Easy, 0) => 4,
            (Grade::Hard, _) => grown(120),
            (Grade::Good, 1) => 3,
            (Grade::Good, _) => grown(self.ease),
            (Grade::Easy, _) => grown(self.ease * 130 / 100).max(4),
        }
    }

    pub fn grade(&mut self, g: Grade, today: i64) {
        self.wait = self.next(g);
        self.due = today + i64::from(self.wait);
        self.begun.get_or_insert(today);
        self.ease = match g {
            Grade::Again => self.ease.saturating_sub(20).max(LEAST),
            Grade::Hard => self.ease.saturating_sub(15).max(LEAST),
            Grade::Good => self.ease,
            Grade::Easy => (self.ease + 15).min(400),
        };
    }

    pub fn is_new(&self) -> bool {
        self.begun.is_none()
    }

    /// Known for so long that it only comes back once in a while.
    pub fn is_known(&self) -> bool {
        self.wait >= 21
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deck {
    pub name: String,
    pub cards: Vec<Card>,
}

impl Deck {
    /// The cards to ask for today: first those that come back, then some new ones.
    pub fn today(&self, today: i64) -> Vec<usize> {
        let mut back: Vec<usize> = (0..self.cards.len()).filter(|&i| !self.cards[i].is_new() && self.cards[i].due <= today).collect();
        back.sort_by_key(|&i| self.cards[i].due);
        let begun = self.cards.iter().filter(|c| c.begun == Some(today)).count();
        let new = (0..self.cards.len()).filter(|&i| self.cards[i].is_new()).take(NEW_A_DAY.saturating_sub(begun));
        back.extend(new);
        back
    }

    /// The day on which the next card comes back.
    pub fn next_day(&self, today: i64) -> Option<i64> {
        let new = self.cards.iter().any(Card::is_new).then_some(today + 1);
        self.cards.iter().filter(|c| !c.is_new()).map(|c| c.due).chain(new).min()
    }
}

/// The text of the file: a line for each deck, followed by its cards.
pub fn write(all: &[Deck]) -> String {
    let rows = all.iter().flat_map(|d| {
        let cards = d.cards.iter().map(|c| {
            let begun = c.begun.map_or("-".into(), |b| b.to_string());
            vec!["card".into(), c.front.clone(), c.back.clone(), begun, c.due.to_string(), c.wait.to_string(), c.ease.to_string()]
        });
        [vec!["deck".into(), d.name.clone()]].into_iter().chain(cards)
    });
    to_text("flashcards", rows)
}

pub fn read(text: &str) -> (Vec<Deck>, Option<usize>, usize) {
    enum Line {
        Deck(String),
        Card(Card),
    }
    let mut begun = false;
    let r: Read<Line> = from_text("flashcards", text, |f| match f {
        [kind, name] if kind == "deck" => {
            begun = true;
            Some(Line::Deck(name.clone()))
        }
        [kind, front, back, first, due, wait, ease] if kind == "card" && begun => {
            let first = if first == "-" { None } else { Some(first.parse().ok()?) };
            let (due, wait, ease) = (due.parse().ok()?, wait.parse().ok().filter(|w| *w <= LONGEST)?, ease.parse().ok().filter(|e| (LEAST..=400).contains(e))?);
            Some(Line::Card(Card { front: front.clone(), back: back.clone(), begun: first, due, wait, ease }))
        }
        _ => None,
    });
    let mut all: Vec<Deck> = Vec::new();
    for line in r.items {
        match line {
            Line::Deck(name) => all.push(Deck { name, cards: Vec::new() }),
            Line::Card(c) => all.iter_mut().last().into_iter().for_each(|d| d.cards.push(c.clone())),
        }
    }
    let count = all.iter().map(|d| d.cards.len()).sum();
    (all, r.bad, count)
}

/// A small deck to begin with.
pub fn first() -> Deck {
    const WORDS: [(&str, &str); 48] = [
        ("water", "น้ำ"),
        ("rice", "ข้าว"),
        ("house", "บ้าน"),
        ("friend", "เพื่อน"),
        ("morning", "ตอนเช้า"),
        ("evening", "ตอนเย็น"),
        ("today", "วันนี้"),
        ("tomorrow", "พรุ่งนี้"),
        ("yesterday", "เมื่อวาน"),
        ("to eat", "กิน"),
        ("to drink", "ดื่ม"),
        ("to sleep", "นอน"),
        ("to walk", "เดิน"),
        ("to read", "อ่าน"),
        ("to write", "เขียน"),
        ("to listen", "ฟัง"),
        ("to speak", "พูด"),
        ("to buy", "ซื้อ"),
        ("to sell", "ขาย"),
        ("to learn", "เรียน"),
        ("to work", "ทำงาน"),
        ("to help", "ช่วย"),
        ("big", "ใหญ่"),
        ("small", "เล็ก"),
        ("hot", "ร้อน"),
        ("cold", "หนาว, เย็น"),
        ("new", "ใหม่"),
        ("old (thing)", "เก่า"),
        ("beautiful", "สวย"),
        ("delicious", "อร่อย"),
        ("expensive", "แพง"),
        ("cheap", "ถูก"),
        ("fast", "เร็ว"),
        ("slow", "ช้า"),
        ("near", "ใกล้"),
        ("far", "ไกล"),
        ("rain", "ฝน"),
        ("sun", "ดวงอาทิตย์"),
        ("sea", "ทะเล"),
        ("mountain", "ภูเขา"),
        ("tree", "ต้นไม้"),
        ("market", "ตลาด"),
        ("school", "โรงเรียน"),
        ("book", "หนังสือ"),
        ("money", "เงิน"),
        ("question", "คำถาม"),
        ("answer", "คำตอบ"),
        ("thank you", "ขอบคุณ"),
    ];
    Deck { name: "English – ไทย".into(), cards: WORDS.iter().map(|(a, b)| Card::new(a, b)).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Grade::{Again, Easy, Good, Hard};

    #[test]
    fn a_known_card_comes_back_later_and_later() {
        let mut c = Card::new("a", "b");
        let mut day = 100;
        let mut waits = Vec::new();
        for _ in 0..6 {
            c.grade(Good, day);
            waits.push(c.wait);
            day = c.due;
        }
        assert_eq!(waits, [1, 3, 7, 17, 42, 105]);
        assert!(c.is_known() && c.begun == Some(100));
        c.grade(Again, day);
        assert_eq!((c.wait, c.due, c.ease), (0, day, 230), "forgotten: again today, and slower from now on");
    }

    #[test]
    fn better_grades_never_come_back_sooner() {
        for wait in [0, 1, 2, 3, 10, 400, LONGEST] {
            for ease in [LEAST, EASE, 400] {
                let c = Card { wait, ease, ..Card::new("a", "b") };
                let all = GRADES.map(|g| c.next(g));
                assert!(all.is_sorted(), "{wait} {ease}: {all:?}");
                assert!(all[3] <= LONGEST && all[1] >= wait.min(LONGEST), "{all:?}");
            }
        }
    }

    #[test]
    fn the_ease_stays_in_its_limits() {
        let mut c = Card::new("a", "b");
        (0..50).for_each(|_| c.grade(Hard, 1));
        assert_eq!(c.ease, LEAST);
        (0..50).for_each(|_| c.grade(Easy, 1));
        assert_eq!((c.ease, c.wait), (400, LONGEST));
    }

    #[test]
    fn only_some_new_cards_a_day() {
        let mut d = Deck { name: "x".into(), cards: (0..50).map(|i| Card::new(&i.to_string(), "")).collect() };
        assert_eq!(d.today(10).len(), NEW_A_DAY);
        d.cards[..5].iter_mut().for_each(|c| c.grade(Good, 10));
        assert_eq!(d.today(10).len(), NEW_A_DAY - 5);
        assert_eq!(d.today(11).len(), NEW_A_DAY + 5, "the five come back, before the new ones");
        assert_eq!(d.today(11)[..5], [0, 1, 2, 3, 4]);
        assert_eq!((d.next_day(10), Deck::default().next_day(10)), (Some(11), None));
    }

    #[test]
    fn the_file_gives_back_what_was_written() {
        let mut d = first();
        d.cards[0].grade(Good, 20_000);
        d.cards[1] = Card::new("two\nlines\tand a tab", "\\");
        let all = vec![d, Deck { name: "Empty".into(), cards: vec![] }];
        let (again, bad, count) = read(&write(&all));
        assert_eq!((&again, bad, count), (&all, None, 48));
        let (none, bad, _) = read("");
        assert!(none.is_empty() && bad.is_some());
        let damaged = write(&all).replacen("\t250\n", "\tx\n", 1);
        assert_eq!(read(&damaged).2, 47, "the others are still there");
        assert!(read(&damaged).1.is_some());
    }

    #[test]
    fn the_first_deck_has_no_card_twice() {
        let d = first();
        for (i, a) in d.cards.iter().enumerate() {
            assert!(!a.front.is_empty() && !a.back.is_empty());
            assert!(d.cards[..i].iter().all(|b| b.front != a.front && b.back != a.back), "{}", a.front);
        }
    }
}
