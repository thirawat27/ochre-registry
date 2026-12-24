//! Habits, the days on which they were done, and streaks.

use std::collections::BTreeSet;

use notes::keep::{from_text, to_text};

/// Where they are kept.
pub const FILE: &str = "/home/.habits";
pub const MAX_HABITS: usize = 50;
pub const MAX_NAME: usize = 60;
/// How many colors there are to choose from.
pub const COLORS: usize = 8;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Habit {
    pub name: String,
    pub color: usize,
    /// How often it is meant to be done in a week, 1 to 7.
    pub goal: u8,
    /// Days since 1970.
    pub done: BTreeSet<i64>,
}

/// A row of days, or of weeks when the goal is less than every day.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Streak {
    pub now: usize,
    pub best: usize,
}

/// The Monday of the week of a day.
pub fn monday(day: i64) -> i64 {
    // The first of January 1970 was a Thursday.
    day - (day + 3).rem_euclid(7)
}

impl Habit {
    pub fn new(name: &str, color: usize, goal: u8) -> Self {
        Self { name: name.trim().chars().take(MAX_NAME).collect(), color: color % COLORS, goal: goal.clamp(1, 7), done: BTreeSet::new() }
    }

    pub fn is_daily(&self) -> bool {
        self.goal == 7
    }

    pub fn toggle(&mut self, day: i64) {
        if !self.done.remove(&day) {
            self.done.insert(day);
        }
    }

    pub fn in_week(&self, monday: i64) -> usize {
        self.done.range(monday..monday + 7).count()
    }

    /// How many days or weeks in a row the goal was reached. The day or week that is not over yet
    /// does not end a streak.
    pub fn streak(&self, today: i64) -> Streak {
        let (step, last) = if self.is_daily() { (1, today) } else { (7, monday(today)) };
        let mut good: Vec<i64> = if self.is_daily() { self.done.iter().copied().collect() } else { self.done.iter().map(|d| monday(*d)).collect() };
        good.dedup();
        good.retain(|&d| d <= last && (self.is_daily() || self.in_week(d) >= usize::from(self.goal)));
        let (mut row, mut best, mut before) = (0, 0, i64::MIN);
        for &d in &good {
            row = if before.checked_add(step) == Some(d) { row + 1 } else { 1 };
            best = best.max(row);
            before = d;
        }
        Streak { now: if before >= last - step { row } else { 0 }, best }
    }
}

/// The days in a short form: `20000-20004 20006`.
fn days_text(days: &BTreeSet<i64>) -> String {
    let mut runs: Vec<(i64, i64)> = Vec::new();
    for &d in days {
        match runs.last_mut() {
            Some(r) if r.1 + 1 == d => r.1 = d,
            _ => runs.push((d, d)),
        }
    }
    let texts: Vec<String> = runs.iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{a}-{b}") }).collect();
    texts.join(" ")
}

fn parse_days(text: &str) -> Option<BTreeSet<i64>> {
    /// No more days than a very long life has.
    const MOST: i64 = 60_000;
    let mut all = BTreeSet::new();
    for run in text.split_whitespace() {
        let (a, b) = run.split_once('-').unwrap_or((run, run));
        let (a, b): (i64, i64) = (a.parse().ok()?, b.parse().ok()?);
        if !(0..=b).contains(&a) || b - a > MOST || all.len() as i64 > MOST {
            return None;
        }
        all.extend(a..=b);
    }
    Some(all)
}

pub fn write(all: &[Habit]) -> String {
    to_text("habits", all.iter().map(|h| vec![h.name.clone(), h.color.to_string(), h.goal.to_string(), days_text(&h.done)]))
}

pub fn read(text: &str) -> (Vec<Habit>, Option<usize>, usize) {
    let r = from_text("habits", text, |f| {
        let [name, color, goal, days] = f else { return None };
        let goal = goal.parse().ok().filter(|g| (1..=7).contains(g))?;
        Some(Habit { done: parse_days(days)?, ..Habit::new(name, color.parse().ok()?, goal) })
    });
    let count = r.items.len();
    (r.items, r.bad, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn habit(goal: u8, days: &[i64]) -> Habit {
        Habit { done: days.iter().copied().collect(), ..Habit::new("x", 0, goal) }
    }

    #[test]
    fn weeks_begin_on_monday() {
        // The 23rd of December 2024 was a Monday, 20080 days after 1970.
        assert!((20_080..20_087).all(|d| monday(d) == 20_080));
        assert_eq!((monday(20_079), monday(20_087)), (20_073, 20_087));
    }

    #[test]
    fn a_daily_streak_waits_for_today() {
        let h = habit(7, &[100, 101, 102, 103, 110, 111, 112]);
        assert_eq!(h.streak(112), Streak { now: 3, best: 4 });
        assert_eq!(h.streak(113), Streak { now: 3, best: 4 }, "today can still be ticked");
        assert_eq!(h.streak(114), Streak { now: 0, best: 4 });
        assert_eq!(habit(7, &[]).streak(5), Streak::default());
        assert_eq!(h.streak(102), Streak { now: 3, best: 3 }, "days to come do not count");
    }

    #[test]
    fn a_weekly_goal_counts_weeks() {
        let m = 20_080;
        let mut h = habit(3, &[m - 14, m - 12, m - 10, m - 7, m - 6, m - 1, m]);
        assert_eq!(h.streak(m + 2), Streak { now: 2, best: 2 });
        h.toggle(m + 1);
        h.toggle(m + 2);
        assert_eq!(h.streak(m + 2), Streak { now: 3, best: 3 });
        h.toggle(m - 6);
        assert_eq!(h.streak(m + 2), Streak { now: 1, best: 1 });
        assert_eq!(h.in_week(m), 3);
    }

    #[test]
    fn the_file_gives_back_what_was_written() {
        let all = vec![habit(7, &[1, 2, 3, 9, 20_000]), Habit::new("ออกกำลังกาย\tทุกวัน", 5, 3), habit(1, &[])];
        assert!(write(&all).contains("1-3 9 20000"));
        assert_eq!(read(&write(&all)), (all, None, 3));
        for days in ["5-3", "-4", "x", "1-99999999999", "1-"] {
            assert_eq!(parse_days(days), None, "{days}");
        }
        let (ok, bad, _) = read("habits 1\nRead\t0\t7\t1-3\nWalk\t0\t9\t1\nend 2\n");
        assert_eq!((ok.len(), bad), (1, Some(3)));
    }
}
