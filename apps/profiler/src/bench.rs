//! Measures how fast the machine is. Each test does the same work every time, checks what came of
//! it, and is done several times: the middle one counts, and how far the others are from it is told.

use std::hint::black_box;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use gfx::{Canvas, Rect, color};

/// Raised when the work of a test changes: results of other numbers cannot be compared.
pub const EDITION: u32 = 1;
const TIMES: usize = 5;
/// A test does its work again until this much time has passed.
const LEAST: f64 = 0.12;

pub struct Test {
    pub name: &'static str,
    pub about: &'static str,
    pub unit: &'static str,
    /// What counts as 1000 points. Fixed numbers, only there to add up different things.
    pub reference: f64,
}

pub const TESTS: [Test; 8] = [
    Test { name: "One core", about: "Sums, sorting and tables of numbers", unit: "rounds/s", reference: 100.0 },
    Test { name: "All cores", about: "The same work on every core at once", unit: "rounds/s", reference: 600.0 },
    Test { name: "Memory, copying", about: "Copies 32 MB from one place to another", unit: "MB/s", reference: 8000.0 },
    Test { name: "Memory, jumping", about: "Reads single numbers all over 32 MB", unit: "M reads/s", reference: 15.0 },
    Test { name: "Files, writing", about: "Writes 16 MB and waits until they are on the disk", unit: "MB/s", reference: 400.0 },
    Test { name: "Files, reading", about: "Reads them again. They may come from memory.", unit: "MB/s", reference: 2000.0 },
    Test { name: "Small files", about: "Makes, reads and deletes 100 files", unit: "files/s", reference: 1500.0 },
    Test { name: "Drawing", about: "Shapes, shadows and see-through pictures, drawn by one core", unit: "pictures/s", reference: 150.0 },
];

/// The result of a test.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Score {
    pub value: f64,
    /// From the slowest to the fastest time, as a part of the middle one.
    pub spread: f64,
}

/// The points of a test.
pub fn points(test: usize, s: &Score) -> f64 {
    s.value / TESTS[test].reference * 1000.0
}

/// One number for all tests: a test that is twice as fast counts the same, whichever it is.
pub fn total(scores: &[Score]) -> f64 {
    if scores.is_empty() || scores.iter().any(|s| s.value <= 0.0) {
        return 0.0;
    }
    (scores.iter().enumerate().map(|(i, s)| points(i, s).ln()).sum::<f64>() / scores.len() as f64).exp()
}

fn middle(mut all: Vec<f64>) -> Score {
    all.sort_by(f64::total_cmp);
    let value = all[all.len() / 2];
    Score { value, spread: (all[all.len() - 1] - all[0]) / value.max(f64::MIN_POSITIVE) }
}

/// A row of numbers that looks like chance but is always the same.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// Work for one core. Returns a number that must always be the same.
fn round() -> u64 {
    let mut n = Numbers(0x9e37_79b9_7f4a_7c15);
    let mut list: Vec<u64> = (0..20_000).map(|_| n.next()).collect();
    let bytes: Vec<u8> = list.iter().flat_map(|v| v.to_le_bytes()).collect();
    let sum = sha256::digest(&bytes);
    list.sort_unstable();
    let mut out = u64::from_le_bytes(sum[..8].try_into().unwrap()) ^ list[10_000];
    // Tables of numbers, multiplied.
    const N: usize = 64;
    let table = |k: u64| -> Vec<f64> { (0..(N * N) as u64).map(|i| ((i * k) % 97) as f64).collect() };
    let (a, b) = (table(31), table(57));
    let mut c = vec![0.0; N * N];
    for y in 0..N {
        for k in 0..N {
            let f = a[y * N + k];
            for x in 0..N {
                c[y * N + x] += f * b[k * N + x];
            }
        }
    }
    // Whole numbers so small are exact.
    out ^= c.iter().sum::<f64>() as u64;
    // Branches that cannot be guessed.
    for _ in 0..200_000 {
        let v = n.next();
        out = if v & 1 == 0 { out.rotate_left(3) ^ v } else { out.wrapping_mul(5).wrapping_add(v >> 9) };
    }
    out
}

struct Stop<'a>(&'a AtomicBool);

impl Stop<'_> {
    fn check(&self) -> Result<(), String> {
        if self.0.load(Ordering::Relaxed) { Err("stopped".into()) } else { Ok(()) }
    }
}

/// How often `work` is done in a second.
fn rate(stop: &Stop, mut work: impl FnMut() -> Result<(), String>) -> Result<Score, String> {
    work()?; // The first time fills caches and gets memory.
    let mut all = Vec::with_capacity(TIMES);
    for _ in 0..TIMES {
        stop.check()?;
        let (start, mut done) = (Instant::now(), 0.0);
        let seconds = loop {
            work()?;
            done += 1.0;
            let s = start.elapsed().as_secs_f64();
            if s >= LEAST {
                break s;
            }
        };
        all.push(done / seconds);
    }
    Ok(middle(all))
}

fn scaled(s: Score, by: f64) -> Score {
    Score { value: s.value * by, ..s }
}

fn wrong() -> String {
    "the machine worked something out wrongly".into()
}

fn one_core(stop: &Stop) -> Result<Score, String> {
    let right = round();
    rate(stop, || if black_box(round()) == right { Ok(()) } else { Err(wrong()) })
}

fn all_cores(stop: &Stop, cores: usize) -> Result<Score, String> {
    let right = round();
    // Threads take time to start, so each does a few rounds.
    const ROUNDS: usize = 8;
    let work = || {
        std::thread::scope(|s| {
            let one = || (0..ROUNDS).all(|_| black_box(round()) == right);
            let all: Vec<_> = (0..cores).map(|_| std::thread::Builder::new().spawn_scoped(s, one)).collect();
            all.into_iter().try_for_each(|t| {
                let t = t.map_err(|e| e.to_string())?;
                if t.join().unwrap_or(false) { Ok(()) } else { Err(wrong()) }
            })
        })
    };
    Ok(scaled(rate(stop, work)?, (cores * ROUNDS) as f64))
}

const BIG: usize = 32 << 20;

/// A list with room for `n`, or an error if there is not so much memory.
fn list<T: Clone>(n: usize, v: T) -> Result<Vec<T>, String> {
    let mut l = Vec::new();
    l.try_reserve_exact(n).map_err(|_| "there is not enough memory".to_owned())?;
    l.resize(n, v);
    Ok(l)
}

fn copying(stop: &Stop) -> Result<Score, String> {
    let from = list(BIG, 7u8)?;
    let mut to = list(BIG, 0u8)?;
    let s = rate(stop, || {
        to.copy_from_slice(black_box(&from));
        if black_box(&to)[BIG - 1] == 7 { Ok(()) } else { Err(wrong()) }
    })?;
    Ok(scaled(s, BIG as f64 / 1e6))
}

fn jumping(stop: &Stop) -> Result<Score, String> {
    const N: usize = BIG / 4;
    const JUMPS: usize = 200_000;
    // One ring through all places: each says where the next is, so that nothing can be read ahead.
    let mut next = list(N, 0u32)?;
    (0..N).for_each(|i| next[i] = i as u32);
    let mut n = Numbers(88_172_645_463_325_252);
    for i in (1..N).rev() {
        next.swap(i, (n.next() % i as u64) as usize);
    }
    let mut at = 0u32;
    let s = rate(stop, || {
        for _ in 0..JUMPS {
            at = next[at as usize];
        }
        black_box(at);
        Ok(())
    })?;
    Ok(scaled(s, JUMPS as f64 / 1e6))
}

const FILE: usize = 16 << 20;
const FILES: usize = 100;

/// A folder of its own for the files of the tests, gone with them.
struct Folder(PathBuf);

impl Folder {
    fn new(place: &Path) -> Result<Self, String> {
        let path = place.join(format!(".profiler-{}-{}", std::process::id(), rt::time::uptime_ns()));
        std::fs::create_dir(&path).map_err(|e| e.to_string())?;
        Ok(Self(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.0);
    }
}

fn writing(stop: &Stop, f: &Folder) -> Result<Score, String> {
    let bytes: Vec<u8> = (0..FILE).map(|i| (i % 251) as u8).collect();
    let path = f.0.join("big");
    let s = rate(stop, || {
        let mut file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
        bytes.chunks(1 << 20).try_for_each(|c| file.write_all(c)).and_then(|()| file.sync_all()).map_err(|e| e.to_string())
    })?;
    Ok(scaled(s, FILE as f64 / 1e6))
}

fn reading(stop: &Stop, f: &Folder) -> Result<Score, String> {
    let path = f.0.join("big");
    let mut part = vec![0u8; 1 << 20];
    let s = rate(stop, || {
        let mut file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
        for k in 0..FILE / part.len() {
            file.read_exact(&mut part).map_err(|e| e.to_string())?;
            if part[0] != ((k * part.len()) % 251) as u8 {
                return Err("the disk gave back something else".into());
            }
        }
        Ok(())
    })?;
    Ok(scaled(s, FILE as f64 / 1e6))
}

fn small_files(stop: &Stop, f: &Folder) -> Result<Score, String> {
    let bytes = [42u8; 1000];
    let s = rate(stop, || {
        let path = |i: usize| f.0.join(format!("small{i}"));
        let all = (0..FILES).try_for_each(|i| std::fs::write(path(i), bytes));
        let same = all.and_then(|()| (0..FILES).try_fold(true, |same, i| Ok(same && std::fs::read(path(i))? == bytes)));
        let gone = (0..FILES).try_for_each(|i| std::fs::remove_file(path(i)));
        match same.and_then(|s| gone.map(|()| s)) {
            Ok(true) => Ok(()),
            Ok(false) => Err("the disk gave back something else".into()),
            Err(e) => Err(e.to_string()),
        }
    })?;
    Ok(scaled(s, FILES as f64))
}

const WIDE: i32 = 640;
const HIGH: i32 = 400;

fn picture(buf: &mut [gfx::Px], stamp: &[gfx::Px]) -> gfx::Px {
    let mut n = Numbers(2_463_534_242);
    let mut c = Canvas::new(buf, WIDE, HIGH, WIDE);
    c.clear(color::rgb(240, 238, 234));
    for _ in 0..40 {
        let v = n.next();
        let (x, y) = ((v % 560) as i32, ((v >> 16) % 320) as i32);
        let ink = color::alpha(color::hex((v >> 32) as u32 & 0xff_ffff), 160);
        c.shadow(Rect::new(x, y, 90, 60), 12, 10, 4, color::argb8(0x4000_0000));
        c.round_rect(Rect::new(x, y, 90, 60), 12, ink);
        c.circle(x + 30, y + 30, 22, ink);
        c.line(x, y, x + 80, y + 70, ink, 3);
        c.blit_blend(stamp, 64, 64, 64, x + 10, y + 10);
    }
    c.get(WIDE / 2, HIGH / 2)
}

fn drawing(stop: &Stop) -> Result<Score, String> {
    let mut buf = list((WIDE * HIGH) as usize, 0)?;
    let stamp: Vec<gfx::Px> = (0..64 * 64).map(|i| color::argb8(0x8000_0000 | (i * 2047))).collect();
    let right = picture(&mut buf, &stamp);
    rate(stop, || if black_box(picture(&mut buf, &stamp)) == right { Ok(()) } else { Err(wrong()) })
}

/// Does all tests, one after the other. `told` hears about each one before it begins.
pub fn all(place: &Path, cores: usize, stop: &AtomicBool, mut told: impl FnMut(usize)) -> Result<Vec<Score>, String> {
    let stop = &Stop(stop);
    let mut out = Vec::new();
    let mut folder = None;
    for (i, test) in TESTS.iter().enumerate() {
        told(i);
        stop.check()?;
        if i == 4 {
            folder = Some(Folder::new(place)?);
        }
        let score = match (i, &folder) {
            (0, _) => one_core(stop),
            (1, _) => all_cores(stop, cores.max(1)),
            (2, _) => copying(stop),
            (3, _) => jumping(stop),
            (4, Some(f)) => writing(stop, f),
            (5, Some(f)) => reading(stop, f),
            (6, Some(f)) => small_files(stop, f),
            _ => drawing(stop),
        };
        out.push(score.map_err(|e| format!("{}: {e}", test.name))?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_work_is_the_same_every_time() {
        assert_eq!(round(), round());
        let stamp = vec![color::argb8(0x80ff_0000); 64 * 64];
        let draw = || {
            let mut b = vec![0; (WIDE * HIGH) as usize];
            picture(&mut b, &stamp);
            b
        };
        assert!(draw() == draw());
    }

    #[test]
    fn the_middle_counts() {
        let s = middle(vec![9.0, 1.0, 10.0, 11.0, 10.5]);
        assert_eq!((s.value, s.spread), (10.0, 1.0));
    }

    #[test]
    fn a_thousand_points_are_the_reference() {
        let same: Vec<Score> = TESTS.iter().map(|t| Score { value: t.reference, spread: 0.0 }).collect();
        assert!((total(&same) - 1000.0).abs() < 1e-6);
        let mut one = same.clone();
        one[4].value *= 256.0;
        assert!((total(&one) - 2000.0).abs() < 1e-6, "{}", total(&one));
        one[4].value = 0.0;
        assert_eq!((total(&one), total(&[])), (0.0, 0.0));
    }

    #[test]
    fn files_of_a_test_are_gone_afterwards() {
        let place = std::env::temp_dir().join(format!("profiler-test-{}", std::process::id()));
        std::fs::create_dir(&place).unwrap();
        let no = AtomicBool::new(false);
        {
            let f = Folder::new(&place).unwrap();
            assert!(small_files(&Stop(&no), &f).unwrap().value > 0.0);
        }
        assert_eq!(std::fs::read_dir(&place).unwrap().count(), 0);
        assert!(Folder::new(&place.join("not there")).is_err());
        std::fs::remove_dir(&place).unwrap();
    }

    #[test]
    fn it_can_be_stopped() {
        let mut begun = Vec::new();
        let r = all(&std::env::temp_dir(), 1, &AtomicBool::new(true), |i| begun.push(i));
        assert_eq!((r, begun), (Err("stopped".into()), vec![0]));
    }
}
