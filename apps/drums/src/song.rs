//! Patterns of 16 steps, the order they are played in, and how they become sound.

use std::sync::{Arc, LazyLock};

use crate::voices::{CLOSED, OPEN, RATE, VOICES, make};

pub const STEPS: usize = 16;
pub const PATTERNS: usize = 4;
pub const TEMPO: (u32, u32) = (50, 220);
pub const MOST_SWING: u32 = 60;
pub const MOST_VOLUME: u8 = 10;
/// Patterns in a song.
pub const LONGEST: usize = 64;

/// Off, on, or strong.
pub type Hit = u8;
pub const STRONG: Hit = 2;

pub type Pattern = [[Hit; STEPS]; VOICES];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Track {
    pub volume: u8,
    pub mute: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Song {
    /// Beats in a minute; a beat has four steps.
    pub tempo: u32,
    /// How much later every second step comes, in percent.
    pub swing: u32,
    pub tracks: [Track; VOICES],
    pub patterns: [Pattern; PATTERNS],
    /// The patterns one after the other.
    pub order: Vec<u8>,
}

/// A sound and its steps.
type Line = (usize, &'static str);

/// Beats to begin with: name, tempo, swing, and a line for each sound that is used.
pub const EXAMPLES: [(&str, u32, u32, &[Line]); 5] = [
    ("Straight", 112, 0, &[(0, "X.....x.X......."), (1, "....X.......X..."), (3, "x.x.x.x.x.x.x.x."), (4, "..............x.")]),
    ("Dance floor", 124, 0, &[(0, "X...X...X...X..."), (2, "....X.......X..."), (3, "x.xxx.xxx.xxx.xx"), (4, "..x...x...x...x."), (7, "..........x..x..")]),
    ("Slow and heavy", 84, 34, &[(0, "X......x..X....."), (1, "....X..x....X..."), (3, "x.xxx.x.x.xxx.xx"), (5, "..............x.")]),
    (
        "Round trip",
        98,
        18,
        &[(0, "X..x..x.X..x...."), (2, "....x.......x..."), (3, "x.x.x.x.x.x.x.x."), (5, "......x......x.."), (6, "..x.......x....."), (7, "X..x..x...x.x...")],
    ),
    ("Broken", 168, 0, &[(0, "X.x.......x....."), (1, "....X..x.x..X..x"), (3, "x.x.x.x.x.x.x.x."), (4, "..........x.....")]),
];

fn row(text: &str) -> Option<[Hit; STEPS]> {
    let mut all = [0; STEPS];
    if text.len() != STEPS {
        return None;
    }
    for (a, c) in all.iter_mut().zip(text.bytes()) {
        *a = match c {
            b'.' => 0,
            b'x' => 1,
            b'X' => STRONG,
            _ => return None,
        };
    }
    Some(all)
}

pub fn example(i: usize) -> Pattern {
    let mut p = [[0; STEPS]; VOICES];
    for (v, line) in EXAMPLES[i].3 {
        p[*v] = row(line).unwrap_or_default();
    }
    p
}

pub fn letter(p: usize) -> char {
    char::from(b'A' + p as u8)
}

impl Default for Song {
    fn default() -> Self {
        let mut patterns = [[[0; STEPS]; VOICES]; PATTERNS];
        patterns[0] = example(0);
        Self { tempo: EXAMPLES[0].1, swing: 0, tracks: [Track { volume: 8, mute: false }; VOICES], patterns, order: Vec::new() }
    }
}

impl Song {
    pub fn to_text(&self) -> String {
        let order: String = self.order.iter().map(|&p| letter(usize::from(p))).collect();
        let mut out = format!("drums 1\ntempo {}\nswing {}\norder {order}\n", self.tempo, self.swing);
        for (v, t) in self.tracks.iter().enumerate() {
            out += &format!("track {v} {} {}\n", t.volume, u8::from(t.mute));
        }
        for (p, pattern) in self.patterns.iter().enumerate() {
            for (v, steps) in pattern.iter().enumerate().filter(|s| s.1.iter().any(|h| *h > 0)) {
                let line: String = steps.iter().map(|h| char::from(b".xX"[usize::from(*h)])).collect();
                out += &format!("{} {v} {line}\n", letter(p));
            }
        }
        out
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next()?.trim() != "drums 1" {
            return None;
        }
        let mut s = Self { patterns: [[[0; STEPS]; VOICES]; PATTERNS], ..Self::default() };
        let pattern = |c: &str| ["A", "B", "C", "D"].iter().position(|p| *p == c);
        for l in lines.filter(|l| !l.trim().is_empty()) {
            let f: Vec<&str> = l.split_whitespace().collect();
            match f[..] {
                ["tempo", t] => s.tempo = t.parse().ok().filter(|t| (TEMPO.0..=TEMPO.1).contains(t))?,
                ["swing", t] => s.swing = t.parse().ok().filter(|t| *t <= MOST_SWING)?,
                ["order"] => {}
                ["order", all] if all.len() <= LONGEST => {
                    s.order = all.chars().map(|c| pattern(c.encode_utf8(&mut [0; 4])).map(|p| p as u8)).collect::<Option<_>>()?;
                }
                ["track", v, volume, mute] => {
                    let volume = volume.parse().ok().filter(|v| *v <= MOST_VOLUME)?;
                    *s.tracks.get_mut(v.parse::<usize>().ok()?)? = Track { volume, mute: mute == "1" };
                }
                [p, v, line] => *s.patterns[pattern(p)?].get_mut(v.parse::<usize>().ok()?)? = row(line)?,
                _ => return None,
            }
        }
        Some(s)
    }

    /// Samples from the beginning of a step to the next one.
    fn length(&self, step: usize) -> f64 {
        let even = 15.0 * f64::from(RATE) / f64::from(self.tempo);
        let late = f64::from(self.swing) / 200.0;
        even * if step.is_multiple_of(2) { 1.0 + late } else { 1.0 - late }
    }
}

static SOUNDS: LazyLock<Vec<Vec<f32>>> = LazyLock::new(|| (0..VOICES).map(make).collect());

struct Sounding {
    voice: usize,
    at: usize,
    loud: f32,
    /// It fades away quickly, because the hat was closed.
    ends: bool,
}

/// Plays a song: which step comes when, and all that sounds at the same time.
pub struct Machine {
    pub song: Arc<Song>,
    sounding: Vec<Sounding>,
    /// The step that is played, while it runs.
    pub step: Option<usize>,
    /// The pattern that repeats, or the place in the order of the song.
    pub pattern: usize,
    place: Option<usize>,
    left: f64,
}

impl Machine {
    pub fn new(song: Arc<Song>) -> Self {
        Self { song, sounding: Vec::new(), step: None, pattern: 0, place: None, left: 0.0 }
    }

    /// Begins with a pattern, or with the whole song.
    pub fn start(&mut self, pattern: usize, whole: bool) {
        self.place = (whole && !self.song.order.is_empty()).then_some(0);
        self.pattern = self.place.map_or(pattern, |_| usize::from(self.song.order[0]));
        (self.step, self.left) = (None, 0.0);
        self.begin(0);
    }

    pub fn stop(&mut self) {
        self.step = None;
    }

    pub fn is_silent(&self) -> bool {
        self.step.is_none() && self.sounding.is_empty()
    }

    pub fn hit(&mut self, voice: usize, strong: bool) {
        let t = self.song.tracks[voice];
        let loud = (f32::from(t.volume) / f32::from(MOST_VOLUME)).powi(2) * if strong { 1.0 } else { 0.62 };
        if voice == CLOSED || voice == OPEN {
            self.sounding.iter_mut().filter(|s| s.voice == OPEN).for_each(|s| s.ends = true);
        }
        self.sounding.push(Sounding { voice, at: 0, loud, ends: false });
    }

    fn begin(&mut self, step: usize) {
        self.step = Some(step);
        self.left += self.song.length(step);
        for v in 0..VOICES {
            let h = self.song.patterns[self.pattern][v][step];
            if h > 0 && !self.song.tracks[v].mute {
                self.hit(v, h == STRONG);
            }
        }
    }

    /// Goes on to the next step. Returns false when the song is over and does not repeat.
    fn next(&mut self, again: bool) -> bool {
        let step = self.step.map_or(0, |s| (s + 1) % STEPS);
        if step == 0
            && let Some(p) = self.place
        {
            // The order may have become shorter meanwhile.
            let to = if p + 1 < self.song.order.len() { p + 1 } else { 0 };
            if to == 0 && !again {
                return false;
            }
            self.place = Some(to);
            self.pattern = self.song.order.get(to).map_or(self.pattern, |p| usize::from(*p));
        } else if step == 0 && !again {
            return false;
        }
        self.begin(step);
        true
    }

    /// Fills a part with sound. With `again` it repeats for ever, else it stops at the end.
    pub fn play(&mut self, part: &mut [i16], again: bool) {
        for out in part {
            if self.step.is_some() {
                if self.left < 1.0 && !self.next(again) {
                    self.step = None;
                }
                self.left -= 1.0;
            }
            let mut sum = 0.0;
            self.sounding.retain_mut(|s| {
                let Some(x) = SOUNDS[s.voice].get(s.at) else { return false };
                s.at += 1;
                if s.ends {
                    s.loud *= 0.995;
                }
                sum += x * s.loud;
                s.loud > 0.001
            });
            // Many at once get softer instead of being cut off.
            *out = ((0.85 * sum).tanh() * 30_000.0) as i16;
        }
    }
}

/// The song, or a pattern twice, as the contents of a WAV file.
pub fn wav(song: &Song, pattern: usize, whole: bool) -> Vec<u8> {
    let mut m = Machine::new(Arc::new(song.clone()));
    let mut samples: Vec<i16> = Vec::new();
    let mut part = [0; 480];
    let times = if whole && !song.order.is_empty() { 1 } else { 2 };
    for _ in 0..times {
        m.start(pattern, whole);
        while m.step.is_some() {
            m.play(&mut part[..1], false);
            samples.push(part[0]);
        }
        // The last sample already belongs to what comes after.
        samples.pop();
    }
    while !m.is_silent() {
        m.play(&mut part, false);
        samples.extend(part);
    }
    let size = 2 * samples.len() as u32;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
    out.extend([RATE, 2 * RATE].iter().flat_map(|v| v.to_le_bytes()));
    out.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The samples at which each step begins.
    fn begins(song: Song, whole: bool, n: usize) -> Vec<(usize, usize, usize)> {
        let mut m = Machine::new(Arc::new(song));
        m.start(0, whole);
        let mut all = vec![(0, m.pattern, 0)];
        let mut one = [0];
        for i in 1.. {
            m.play(&mut one, true);
            let now = (m.pattern, m.step.expect("it runs"));
            if all.last().map(|a| (a.1, a.2)) != Some(now) {
                all.push((i - 1, now.0, now.1));
            }
            if all.len() == n {
                break;
            }
        }
        all
    }

    #[test]
    fn steps_come_in_time() {
        let song = Song { tempo: 120, ..Song::default() };
        // 120 beats a minute are 8 steps a second, 6000 samples each.
        let all = begins(song.clone(), false, 18);
        assert!(all.iter().enumerate().all(|(i, a)| a.0.abs_diff(6000 * i) <= 1), "{all:?}");
        let swing = begins(Song { swing: 60, ..song }, false, 5);
        let times: Vec<usize> = swing.iter().map(|a| a.0).collect();
        assert!(times.iter().zip([0, 7800, 12_000, 19_800, 24_000]).all(|(a, b)| a.abs_diff(b) <= 1), "{times:?}");
    }

    #[test]
    fn a_song_follows_its_order() {
        let song = Song { tempo: 220, order: vec![0, 2, 2], ..Song::default() };
        let all = begins(song, true, 64);
        let patterns: Vec<usize> = all.chunks(16).map(|c| c[0].1).collect();
        assert_eq!(patterns, [0, 2, 2, 0]);
    }

    #[test]
    fn a_file_is_as_long_as_the_music() {
        let song = Song { tempo: 120, order: vec![0, 1, 0], ..Song::default() };
        let seconds = |b: &[u8]| (b.len() - 44) as f32 / 2.0 / RATE as f32;
        let (whole, twice) = (wav(&song, 0, true), wav(&song, 0, false));
        assert!((6.0..6.7).contains(&seconds(&whole)), "{}", seconds(&whole));
        assert!((4.0..4.7).contains(&seconds(&twice)), "{}", seconds(&twice));
        assert_eq!((&whole[..4], &whole[8..16]), (&b"RIFF"[..], &b"WAVEfmt "[..]));
        let peak = whole[44..].chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max();
        assert!(peak > Some(12_000));
        let silent = wav(&Song { patterns: [[[0; STEPS]; VOICES]; PATTERNS], ..song }, 0, false);
        assert!(silent[44..].iter().all(|b| *b == 0));
    }

    #[test]
    fn a_closed_hat_ends_the_open_one() {
        let mut m = Machine::new(Arc::new(Song::default()));
        m.hit(OPEN, true);
        m.play(&mut [0; 4800], false);
        m.hit(CLOSED, true);
        m.play(&mut [0; 2400], false);
        assert!(m.sounding.iter().all(|s| s.voice != OPEN));
    }

    #[test]
    fn muted_tracks_are_not_heard() {
        let mut song = Song::default();
        song.tracks.iter_mut().for_each(|t| t.mute = true);
        assert!(wav(&song, 0, false)[44..].iter().all(|b| *b == 0));
    }

    #[test]
    fn the_file_gives_back_what_was_written() {
        let mut s = Song { tempo: 97, swing: 12, order: vec![0, 3, 1], ..Song::default() };
        s.patterns[3] = example(3);
        s.tracks[2] = Track { volume: 0, mute: true };
        assert_eq!(Song::parse(&s.to_text()), Some(s));
        assert_eq!(Song::parse(&Song::default().to_text()), Some(Song::default()));
        for bad in [
            "",
            "drums 2",
            "drums 1\ntempo 9",
            "drums 1\nswing 99",
            "drums 1\nE 0 ................",
            "drums 1\nA 8 ................",
            "drums 1\nA 0 x",
            "drums 1\norder AX",
            "drums 1\ntrack 0 11 0",
            "drums 1\nhello",
        ] {
            assert_eq!(Song::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_examples_are_written_well() {
        for (i, e) in EXAMPLES.iter().enumerate() {
            assert!(e.3.iter().all(|(v, line)| *v < VOICES && row(line).is_some()), "{}", e.0);
            assert!((TEMPO.0..=TEMPO.1).contains(&e.1) && e.2 <= MOST_SWING);
            assert!(example(i).iter().flatten().filter(|h| **h > 0).count() > 8);
        }
    }
}
