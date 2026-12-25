//! Recordings and results of the benchmark, how they are kept, and how two of them compare.

use std::sync::Arc;

use notes::keep::{from_text, to_text};

use crate::bench::{Score, TESTS};
use crate::sample::Point;

pub const FILE: &str = "/home/.profiler";
/// A recording ends by itself after an hour.
pub const MOST_POINTS: usize = 3600;
pub const MOST_RUNS: usize = 30;
pub const MOST_SCORES: usize = 50;
pub const MOST_NAME: usize = 60;

/// A recording.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub name: String,
    /// The program, or nothing for the whole machine.
    pub program: String,
    /// Seconds since 1970, in local time.
    pub started: u64,
    pub points: Vec<Point>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Result {
    pub started: u64,
    pub version: String,
    pub cores: u32,
    pub scores: Vec<Score>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub runs: Vec<Arc<Run>>,
    pub results: Vec<Result>,
}

/// The numbers of a recording.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sums {
    pub seconds: f32,
    /// Time of the processor in seconds.
    pub cpu_seconds: f32,
    pub cpu: f32,
    pub cpu_most: f32,
    pub memory_kb: f32,
    pub memory_most_kb: f32,
    pub threads_most: f32,
    pub packets: f32,
}

impl Run {
    pub fn sums(&self) -> Sums {
        let Some(last) = self.points.last() else { return Sums::default() };
        let n = self.points.len() as f32;
        let most = |f: fn(&Point) -> f32| self.points.iter().map(f).fold(0.0, f32::max);
        let seconds = last.at as f32 / 1000.0;
        let cpu_seconds = self.points.iter().map(|p| f64::from(p.cpu_ms)).sum::<f64>() as f32 / 1000.0;
        let mut before = 0;
        let packets = self.points.iter().map(|p| (p.received + p.sent) * (p.at - std::mem::replace(&mut before, p.at)) as f32 / 1000.0).sum();
        Sums {
            seconds,
            cpu_seconds,
            cpu: cpu_seconds * 100.0 / seconds.max(0.001),
            cpu_most: most(|p| p.cpu),
            memory_kb: self.points.iter().map(|p| p.memory_kb as f64).sum::<f64>() as f32 / n,
            memory_most_kb: most(|p| p.memory_kb as f32),
            threads_most: most(|p| p.threads as f32),
            packets,
        }
    }

    pub fn csv(&self) -> String {
        let mut out = String::from("at_ms,cpu_percent_of_one_core,cpu_ms,memory_kb,threads,packets_received_per_s,packets_sent_per_s\r\n");
        for p in &self.points {
            out += &format!("{},{:.1},{},{},{},{:.1},{:.1}\r\n", p.at, p.cpu, p.cpu_ms, p.memory_kb, p.threads, p.received, p.sent);
        }
        out
    }
}

/// How much more or less `b` is than `a`, in percent. Nothing if there is nothing to compare with.
pub fn change(a: f32, b: f32) -> Option<f32> {
    (a > 0.0).then(|| (b / a - 1.0) * 100.0)
}

fn point_text(p: &Point) -> String {
    format!("{} {:.1} {} {} {} {:.1} {:.1}", p.at, p.cpu, p.cpu_ms, p.memory_kb, p.threads, p.received, p.sent)
}

fn point(text: &str) -> Option<Point> {
    let f: Vec<&str> = text.split(' ').collect();
    let [at, cpu, cpu_ms, memory, threads, received, sent] = f[..] else { return None };
    let real = |s: &str| s.parse::<f32>().ok().filter(|v| (0.0..1e12).contains(v));
    Some(Point {
        at: at.parse().ok()?,
        cpu: real(cpu)?,
        cpu_ms: cpu_ms.parse().ok()?,
        memory_kb: memory.parse().ok()?,
        threads: threads.parse().ok()?,
        received: real(received)?,
        sent: real(sent)?,
    })
}

fn points(text: &str) -> Option<Vec<Point>> {
    let all: Vec<Point> = text.split(';').filter(|t| !t.is_empty()).map(point).collect::<Option<_>>()?;
    (all.len() <= MOST_POINTS && all.windows(2).all(|w| w[0].at <= w[1].at)).then_some(all)
}

fn scores(text: &str) -> Option<Vec<Score>> {
    let one = |t: &str| {
        let (value, spread) = t.split_once(' ')?;
        let good = |s: &str| s.parse::<f64>().ok().filter(|v| (0.0..1e15).contains(v));
        Some(Score { value: good(value)?, spread: good(spread)? })
    };
    let all: Vec<Score> = text.split(';').map(one).collect::<Option<_>>()?;
    (all.len() == TESTS.len()).then_some(all)
}

pub fn write(k: &Kept) -> String {
    let runs = k.runs.iter().map(|r| {
        let points: Vec<String> = r.points.iter().map(point_text).collect();
        vec!["run".into(), r.name.clone(), r.program.clone(), r.started.to_string(), points.join(";")]
    });
    let results = k.results.iter().map(|r| {
        let scores: Vec<String> = r.scores.iter().map(|s| format!("{:.4} {:.4}", s.value, s.spread)).collect();
        vec!["bench".into(), r.version.clone(), r.cores.to_string(), r.started.to_string(), scores.join(";")]
    });
    to_text("profiler", runs.chain(results))
}

pub fn read(text: &str) -> (Kept, Option<usize>, usize) {
    let mut kept = Kept::default();
    let read = from_text("profiler", text, |f| {
        let [kind, a, b, started, rest] = f else { return None };
        let started = started.parse().ok()?;
        match kind.as_str() {
            "run" => kept.runs.push(Arc::new(Run { name: a.clone(), program: b.clone(), started, points: points(rest)? })),
            "bench" => kept.results.push(Result { started, version: a.clone(), cores: b.parse().ok()?, scores: scores(rest)? }),
            _ => return None,
        }
        Some(())
    });
    (kept, read.bad, read.items.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run() -> Run {
        let p = |at, cpu, cpu_ms, memory_kb| Point { at, cpu, cpu_ms, memory_kb, threads: 3, received: 2.0, sent: 1.0 };
        Run { name: "One\tof two".into(), program: "edit".into(), started: 99, points: vec![p(1000, 50.0, 500, 100), p(3000, 100.0, 2000, 300)] }
    }

    fn result() -> Result {
        Result { started: 5, version: "1.0".into(), cores: 4, scores: TESTS.iter().map(|_| Score { value: 12.5, spread: 0.01 }).collect() }
    }

    #[test]
    fn the_numbers_of_a_recording() {
        let s = run().sums();
        assert_eq!((s.seconds, s.cpu_seconds, s.cpu_most, s.memory_kb, s.memory_most_kb, s.packets), (3.0, 2.5, 100.0, 200.0, 300.0, 9.0));
        assert!((s.cpu - 83.33).abs() < 0.01, "a long step counts for more than a short one");
        assert_eq!(Run::default().sums(), Sums::default());
    }

    #[test]
    fn two_recordings_differ_by_a_part_of_the_first() {
        assert_eq!((change(100.0, 150.0), change(4.0, 1.0), change(0.0, 5.0)), (Some(50.0), Some(-75.0), None));
    }

    #[test]
    fn everything_comes_back_from_the_file() {
        let k = Kept { runs: vec![Arc::new(run()), Arc::default()], results: vec![result()] };
        assert_eq!(read(&write(&k)), (k, None, 3));
    }

    #[test]
    fn damage_is_noticed() {
        let whole = write(&Kept { runs: vec![Arc::new(run())], results: vec![result()] });
        for end in 0..whole.len() - 1 {
            if whole.is_char_boundary(end) {
                assert!(read(&whole[..end]).1.is_some(), "cut off at {end}");
            }
        }
        for (from, to) in [("3000 ", "300 "), ("100.0 2000", "nan 2000"), ("12.5000", "-1"), ("bench", "bank"), (" 300 ", " x ")] {
            assert!(read(&whole.replace(from, to)).1.is_some(), "{from}");
        }
    }

    #[test]
    fn csv_has_a_line_for_each_point() {
        let csv = run().csv();
        assert_eq!(csv.lines().count(), 3);
        assert_eq!(csv.lines().nth(1), Some("1000,50.0,500,100,3,2.0,1.0"));
    }
}
