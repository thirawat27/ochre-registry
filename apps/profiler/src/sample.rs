//! What the kernel says about programs and the machine, moment by moment.

use abi::{CpuStat, ProcInfo};

const ZOMBIE: u32 = 3;

/// A program between two moments.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub pid: u32,
    pub name: String,
    /// Of one core, in percent: a program with two busy threads has 200.
    pub cpu: f32,
    pub cpu_ms: u64,
    pub memory_kb: u64,
    pub threads: u32,
    pub windows: u32,
}

/// The whole machine, or the programs of one name, between two moments.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    /// Since the start of the recording, in milliseconds.
    pub at: u64,
    /// Of one core, in percent.
    pub cpu: f32,
    /// Time of the processor since the last point.
    pub cpu_ms: u32,
    pub memory_kb: u64,
    pub threads: u32,
    /// Packets of the whole machine in a second.
    pub received: f32,
    pub sent: f32,
}

/// What was read at one time.
#[derive(Clone, Default)]
pub struct Moment {
    /// Since the start of the machine, in nanoseconds.
    pub at: u64,
    pub programs: Vec<ProcInfo>,
    pub cores: Vec<CpuStat>,
    pub used_kb: u64,
    pub total_kb: u64,
    pub received: u64,
    pub sent: u64,
}

impl Moment {
    pub fn now() -> Self {
        let (m, net) = (rt::sysinfo(), rt::net::info());
        Self {
            at: rt::time::uptime_ns(),
            programs: rt::proc::ps(),
            cores: rt::cpu_stats(),
            used_kb: m.total_mem.saturating_sub(m.free_mem) / 1024,
            total_kb: m.total_mem / 1024,
            received: net.rx_packets,
            sent: net.tx_packets,
        }
    }

    fn ms_since(&self, before: &Moment) -> f32 {
        (self.at.saturating_sub(before.at) as f32 / 1e6).max(1.0)
    }

    /// The programs that run, and what they used since `before`.
    pub fn programs(&self, before: &Moment) -> Vec<Program> {
        let ms = self.ms_since(before);
        let one = |p: &ProcInfo| {
            // A number can go to another program after the first one has ended.
            let old = before.programs.iter().find(|q| q.pid == p.pid && q.name == p.name).map_or(p.cpu_ms, |q| q.cpu_ms);
            let used = p.cpu_ms.saturating_sub(old);
            Program {
                pid: p.pid,
                name: p.name().into(),
                cpu: used as f32 * 100.0 / ms,
                cpu_ms: used,
                memory_kb: p.mem_kb,
                threads: p.threads,
                windows: p.windows,
            }
        };
        self.programs.iter().filter(|p| p.state != ZOMBIE).map(one).collect()
    }

    /// How busy each core was, in percent.
    pub fn cores(&self, before: &Moment) -> Vec<f32> {
        let one = |(i, b): (usize, &CpuStat)| {
            let a = before.cores.get(i).unwrap_or(b);
            let (busy, idle) = (b.busy_ms.saturating_sub(a.busy_ms), b.idle_ms.saturating_sub(a.idle_ms));
            busy as f32 * 100.0 / (busy + idle).max(1) as f32
        };
        self.cores.iter().enumerate().map(one).collect()
    }

    /// The machine, or the programs with this name together. Nothing if none runs.
    pub fn point(&self, before: &Moment, name: Option<&str>) -> Option<Point> {
        let ms = self.ms_since(before);
        let rate = |new: u64, old: u64| new.saturating_sub(old) as f32 * 1000.0 / ms;
        let programs = self.programs(before);
        let mut p = Point { received: rate(self.received, before.received), sent: rate(self.sent, before.sent), ..Point::default() };
        match name {
            None => {
                let busy: u64 = self.cores.iter().zip(&before.cores).map(|(b, a)| b.busy_ms.saturating_sub(a.busy_ms)).sum();
                p.cpu = self.cores(before).iter().sum();
                p.cpu_ms = u32::try_from(busy).unwrap_or(u32::MAX);
                p.memory_kb = self.used_kb;
                p.threads = programs.iter().map(|q| q.threads).sum();
            }
            Some(name) => {
                let mine: Vec<&Program> = programs.iter().filter(|q| q.name == name).collect();
                if mine.is_empty() {
                    return None;
                }
                p.cpu = mine.iter().map(|q| q.cpu).sum();
                p.cpu_ms = u32::try_from(mine.iter().map(|q| q.cpu_ms).sum::<u64>()).unwrap_or(u32::MAX);
                p.memory_kb = mine.iter().map(|q| q.memory_kb).sum();
                p.threads = mine.iter().map(|q| q.threads).sum();
            }
        }
        Some(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(pid: u32, name: &str, cpu_ms: u64, state: u32) -> ProcInfo {
        let mut p = ProcInfo { pid, cpu_ms, state, mem_kb: 10, threads: 2, ..Default::default() };
        p.name[..name.len()].copy_from_slice(name.as_bytes());
        p
    }

    fn core(busy_ms: u64, idle_ms: u64) -> CpuStat {
        CpuStat { busy_ms, idle_ms, ..Default::default() }
    }

    fn two() -> (Moment, Moment) {
        let a = Moment {
            at: 5_000_000_000,
            programs: vec![program(1, "init", 100, 2), program(2, "edit", 0, 2), program(3, "old", 900, 2)],
            cores: vec![core(0, 0), core(50, 50)],
            received: 10,
            sent: 9,
            ..Moment::default()
        };
        let b = Moment {
            at: 7_000_000_000,
            programs: vec![
                program(1, "init", 300, 0),
                program(2, "edit", 3000, 2),
                program(3, "new", 950, 1),
                program(4, "edit", 5, 3),
                program(5, "edit", 70, 1),
            ],
            cores: vec![core(500, 1500), core(2050, 50)],
            used_kb: 777,
            received: 30,
            sent: 4,
            ..Moment::default()
        };
        (a, b)
    }

    #[test]
    fn programs_have_what_they_used_since_then() {
        let (a, b) = two();
        let all = b.programs(&a);
        assert_eq!(all.iter().map(|p| (p.pid, p.cpu)).collect::<Vec<_>>(), [(1, 10.0), (2, 150.0), (3, 0.0), (5, 0.0)]);
    }

    #[test]
    fn a_point_is_the_machine_or_all_programs_of_a_name() {
        let (a, b) = two();
        let all = b.point(&a, None).unwrap();
        assert_eq!((all.cpu, all.cpu_ms, all.memory_kb, all.threads), (125.0, 2500, 777, 8));
        assert_eq!((all.received, all.sent), (10.0, 0.0), "a counter that went back is no traffic");
        let edit = b.point(&a, Some("edit")).unwrap();
        assert_eq!((edit.cpu, edit.memory_kb, edit.threads), (150.0, 20, 4));
        assert_eq!(b.point(&a, Some("old")), None);
    }

    #[test]
    fn no_time_between_two_moments_is_no_trouble() {
        let (_, b) = two();
        let p = b.point(&b, None).unwrap();
        assert_eq!((p.cpu, p.received), (0.0, 0.0));
        assert!(Moment::default().point(&b, None).unwrap().cpu == 0.0);
    }
}
