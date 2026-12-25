//! Profiler: what programs and the machine use over time, recordings that can be compared, and a
//! benchmark. All numbers come from the kernel; what it does not count is not shown.
//!
//! From a terminal: `profiler --programs`, `profiler --record SECONDS OUT.csv [PROGRAM]`,
//! `profiler --bench`.

mod bench;
mod run;
mod sample;

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use alovira::prelude::*;
use alovira::{FileDialog, icons, kit, waker};
use notes::keep;

use bench::{Score, TESTS};
use run::{Kept, Result as Bench, Run, Sums, change};
use sample::{Moment, Point, Program as Used};

const TICK: Duration = Duration::from_millis(1000);
/// Moments that the lines show.
const SHOWN: usize = 90;
/// The height of the small charts.
const HIGH: f32 = 84.0;
/// Points of a line for a recording.
const LINE: usize = 240;

fn log(s: &str) {
    rt::log(&format!("profiler: {s}"));
}

fn size_text(kb: f32) -> String {
    match kb {
        k if k < 1000.0 => format!("{k:.0} KB"),
        k if k < 1_000_000.0 => format!("{:.1} MB", k / 1024.0),
        k => format!("{:.2} GB", k / 1024.0 / 1024.0),
    }
}

/// `1:05` for 65 seconds.
fn clock(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn when(ui: &Ui, local: u64) -> String {
    let names = ui.ctx.theme.words.calendar;
    let day = Date::from_days((local / 86400) as i64);
    format!("{} {:02}:{:02}", keep::day_text(&names, day), local / 3600 % 24, local / 60 % 60)
}

/// How many points a line has that is this long.
fn steps(seconds: f32) -> usize {
    (seconds.round() as usize).clamp(2, LINE)
}

/// The values of a recording as a line over `seconds`. There is a gap where nothing was recorded.
fn line(run: &Run, seconds: f32, value: fn(&Point) -> f32) -> Vec<f32> {
    let count = steps(seconds);
    let step = f64::from(seconds) * 1000.0 / count as f64;
    let until = |k: usize| run.points.partition_point(|p| p.at as f64 <= k as f64 * step);
    let one = |k| {
        // A point tells about the time that ends with it: a step without one is a part of the next.
        let (first, last) = (until(k), until(k + 1));
        let mine = if first < last { &run.points[first..last] } else { run.points.get(last..=last).unwrap_or(&[]) };
        if mine.is_empty() { f32::NAN } else { mine.iter().map(value).sum::<f32>() / mine.len() as f32 }
    };
    (0..count).map(one).collect()
}

struct Recording {
    run: Run,
    start: u64,
}

enum News {
    Begins(usize),
    Done(Result<Vec<Score>, String>),
}

struct Measuring {
    news: Receiver<News>,
    stop: Arc<AtomicBool>,
    at: usize,
}

impl Drop for Measuring {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Renaming {
    open: bool,
    name: String,
}

struct Profiler {
    page: usize,
    moments: VecDeque<Moment>,
    /// Lines of what is chosen, one point for each moment after the first.
    lines: Vec<Option<Point>>,
    programs: Vec<Used>,
    chosen: Option<String>,
    sort: Sort,
    kept: keep::Kept<Kept>,
    recording: Option<Recording>,
    /// Which recording is shown, and which one it is compared with. 0 is none for the second.
    shown: usize,
    other: usize,
    rename: Renaming,
    measuring: Option<Measuring>,
    error: Option<String>,
    result: usize,
    other_result: usize,
}

impl Profiler {
    fn new() -> Self {
        Self {
            page: 0,
            moments: VecDeque::from([Moment::now()]),
            lines: Vec::new(),
            programs: Vec::new(),
            chosen: None,
            sort: Sort { column: 1, descending: true },
            kept: keep::Kept::new("profiler", run::FILE, run::read, run::write),
            recording: None,
            shown: 0,
            other: 0,
            rename: Renaming::default(),
            measuring: None,
            error: None,
            result: 0,
            other_result: 0,
        }
    }

    fn sections() -> [(Icon, &'static str); 3] {
        [(icons::AREA_CHART, tr("Now")), (icons::HISTORY, tr("Recordings")), (icons::GAUGE, tr("Benchmark"))]
    }

    /// Reads the numbers once in a second.
    fn tick(&mut self, ctx: &mut Context) {
        // Measuring wants the machine for itself.
        if self.measuring.is_some() {
            return;
        }
        let last = self.moments.back().map_or(0, |m| m.at);
        let past = Duration::from_nanos(rt::time::uptime_ns().saturating_sub(last));
        if let Some(rest) = TICK.checked_sub(past).filter(|r| !r.is_zero()) {
            ctx.request_repaint_after(rest);
            return;
        }
        let now = Moment::now();
        if let Some(before) = self.moments.back() {
            self.programs = now.programs(before);
            self.lines.push(now.point(before, self.chosen.as_deref()));
            if let Some(r) = &mut self.recording {
                let program = Some(r.run.program.as_str()).filter(|p| !p.is_empty());
                if let Some(p) = now.point(before, program) {
                    r.run.points.push(Point { at: (now.at - r.start) / 1_000_000, ..p });
                }
            }
        }
        self.moments.push_back(now);
        while self.moments.len() > SHOWN + 1 {
            self.moments.pop_front();
        }
        let more = self.lines.len().saturating_sub(SHOWN);
        self.lines.drain(..more);
        if self.recording.as_ref().is_some_and(|r| r.run.points.len() >= run::MOST_POINTS) {
            self.stop_recording();
        }
        ctx.request_repaint_after(TICK);
    }

    fn choose(&mut self, program: Option<String>) {
        self.chosen = program;
        let all: Vec<&Moment> = self.moments.iter().collect();
        self.lines = all.windows(2).map(|w| w[1].point(w[0], self.chosen.as_deref())).collect();
    }

    fn record(&mut self) {
        let program = self.chosen.clone().unwrap_or_default();
        let what = if program.is_empty() { tr("Whole computer").to_owned() } else { program.clone() };
        let n = self.kept.now.runs.iter().filter(|r| r.program == program).count() + 1;
        let run = Run { name: format!("{what} {n}"), program, started: rt::time::local_secs(), points: Vec::new() };
        // From the last moment that was read, so that the first point is whole.
        self.recording = Some(Recording { run, start: self.moments.back().map_or(0, |m| m.at) });
        log("recording");
    }

    fn stop_recording(&mut self) {
        let Some(r) = self.recording.take() else { return };
        if r.run.points.is_empty() {
            self.error = Some(tr("Nothing was recorded. A recording needs at least a second, and a program that runs.").into());
            return;
        }
        log(&format!("recorded {} points", r.run.points.len()));
        let mut new = self.kept.now.clone();
        new.runs.insert(0, Arc::new(r.run));
        new.runs.truncate(run::MOST_RUNS);
        self.kept.change(new);
        (self.page, self.shown) = (1, 0);
        self.other = usize::from(self.kept.now.runs.len() > 1);
    }

    fn header_button(&mut self, ui: &mut Ui) {
        if let Some(r) = &self.recording {
            let seconds = r.run.points.last().map_or(0, |p| p.at / 1000);
            if ui.add(Button::new(format!("{} {}", tr("Stop"), clock(seconds))).icon(icons::SQUARE).prominent().small().id("record")).clicked {
                self.stop_recording();
            }
        } else if self.page < 2 {
            let what = self.chosen.as_deref().unwrap_or(tr("Whole computer")).to_owned();
            if ui.add(Button::new(tr("Record")).icon(icons::CIRCLE).small().id("record")).tooltip(ui, &format!("{}: {what}", tr("Record"))).clicked {
                self.record();
            }
        }
    }

    fn live(&mut self, ui: &mut Ui) {
        let cores = self.moments.back().map_or(1, |m| m.cores.len()).max(1) as f32;
        let total = self.moments.back().map_or(0, |m| m.total_kb) as f32;
        let whole = self.chosen.is_none();
        let of = |f: fn(&Point) -> f32| -> Vec<f32> {
            let mut all = vec![f32::NAN; SHOWN - self.lines.len()];
            all.extend(self.lines.iter().map(|p| p.as_ref().map_or(f32::NAN, f)));
            all
        };
        let last = self.lines.last().copied().flatten();
        let text = |f: &dyn Fn(&Point) -> String| last.as_ref().map_or("–".to_owned(), f);
        ui.padded(Insets { left: 16.0, top: 8.0, right: 16.0, bottom: 4.0 }, |ui| {
            ui.row(|ui| {
                ui.heading(self.chosen.as_deref().unwrap_or(tr("Whole computer")).to_owned());
                if !whole && ui.add(Button::new(tr("Show whole computer")).plain().small()).clicked {
                    self.chosen = None;
                }
            });
        });
        if self.chosen.is_none() != whole {
            self.choose(None);
            return;
        }
        let highest = of(|p| p.cpu).into_iter().filter(|v| v.is_finite()).fold(1.0, f32::max);
        let most = if whole { 100.0 } else { (highest / 100.0).ceil() * 100.0 };
        let cpu: Vec<f32> = of(|p| p.cpu).into_iter().map(|v| if whole { v / cores } else { v }).collect();
        let memory: Vec<f32> = of(|p| p.memory_kb as f32 / 1024.0);
        ui.padded(Insets { left: 16.0, top: 4.0, right: 16.0, bottom: 8.0 }, |ui| {
            ui.spacing = 12.0;
            ui.columns(&[Length::Fill(1.0), Length::Fill(1.0), Length::Fill(1.0)], |ui, i| match i {
                0 => {
                    let v = text(&|p| format!("{:.0} %", if whole { p.cpu / cores } else { p.cpu }));
                    figure(ui, tr("CPU"), &v, tr(if whole { "of all cores" } else { "of one core" }));
                    ui.add(Chart::new(tr("CPU")).area("", &cpu).range(0.0..=most).height(HIGH).plain());
                }
                1 => {
                    figure(
                        ui,
                        tr("Memory"),
                        &text(&|p| size_text(p.memory_kb as f32)),
                        &if whole { format!("{} {}", tr("of"), size_text(total)) } else { String::new() },
                    );
                    let chart = Chart::new(tr("Memory")).area("", &memory).color(ui.ctx.theme.success).height(HIGH).plain();
                    ui.add(if whole { chart.range(0.0..=(total / 1024.0).max(1.0)) } else { chart });
                }
                _ if whole => {
                    figure(ui, tr("Network"), &text(&|p| format!("{:.0}", p.received + p.sent)), tr("packets a second"));
                    let (r, s) = (of(|p| p.received), of(|p| p.sent));
                    let c = ui.ctx.theme.warning;
                    ui.add(Chart::new(tr("Network")).line(tr("Received"), &r).line(tr("Sent"), &s).color(c).height(HIGH).plain());
                }
                _ => {
                    figure(ui, tr("Threads"), &text(&|p| p.threads.to_string()), "");
                    let c = ui.ctx.theme.warning;
                    ui.add(Chart::new(tr("Threads")).line("", &of(|p| p.threads as f32)).color(c).height(HIGH).plain());
                }
            });
        });
        self.table(ui);
    }

    fn table(&mut self, ui: &mut Ui) {
        let columns = [
            Column::new(tr("Program")).fill().sortable(),
            Column::new(tr("CPU")).width(80.0).at_end().sortable().largest_first(),
            Column::new(tr("Memory")).width(90.0).at_end().sortable().largest_first(),
            Column::new(tr("Threads")).width(80.0).at_end().sortable().largest_first(),
            Column::new(tr("Number")).width(80.0).at_end().sortable(),
        ];
        let mut all: Vec<&Used> = self.programs.iter().collect();
        let sort = self.sort;
        all.sort_by(|a, b| {
            let o = match sort.column {
                0 => a.name.cmp(&b.name),
                1 => a.cpu.total_cmp(&b.cpu),
                2 => a.memory_kb.cmp(&b.memory_kb),
                3 => a.threads.cmp(&b.threads),
                _ => a.pid.cmp(&b.pid),
            };
            (if sort.descending { o.reverse() } else { o }).then(a.pid.cmp(&b.pid))
        });
        let mut at = all.iter().position(|p| Some(&p.name) == self.chosen.as_ref()).map(|row| GridCell { row, column: 0 });
        let before = at;
        let height = ui.available_height();
        let grid = DataGrid::new("programs", &columns).sort(Some(sort)).selected(&mut at).row_height(30.0).height(height);
        let event = grid.empty(tr("Reading…")).keys(|r| all[r].pid as usize).show(ui, all.len(), |c| {
            let p = all[c.row];
            match c.column {
                0 => p.name.as_str().into(),
                1 => format!("{:.1} %", p.cpu).into(),
                2 => size_text(p.memory_kb as f32).into(),
                3 => p.threads.to_string().into(),
                _ => p.pid.to_string().into(),
            }
        });
        let now = at.filter(|a| before.map(|b| b.row) != Some(a.row)).and_then(|a| all.get(a.row)).map(|p| p.name.clone());
        if let Some(GridEvent::Sorted(s)) = event {
            self.sort = s;
        }
        if now.is_some() && now != self.chosen {
            self.choose(now);
        }
    }

    fn recordings(&mut self, ui: &mut Ui) {
        let runs = self.kept.now.runs.clone();
        if runs.is_empty() {
            let text = tr("Choose a program under Now, or none for the whole computer, and record it while you use it. Two recordings can be compared.");
            if self.recording.is_none() && kit::empty(ui, icons::HISTORY, tr("No recordings"), text, Some(tr("Record"))) {
                self.record();
            } else if self.recording.is_some() {
                kit::empty(ui, icons::HISTORY, tr("Recording"), tr("It is shown here when you stop it."), None);
            }
            return;
        }
        self.shown = self.shown.min(runs.len() - 1);
        self.other = self.other.min(runs.len());
        let names: Vec<String> = runs.iter().map(|r| r.name.clone()).collect();
        let others: Vec<String> = std::iter::once(tr("No comparison").to_owned()).chain(names.iter().cloned()).collect();
        let mut export = false;
        Scroll::vertical().id("recordings").show(ui, |ui| {
            ui.padded(16.0, |ui| {
                ui.spacing = 12.0;
                ui.columns(&[Length::Fill(1.0), Length::Fill(1.0)], |ui, i| {
                    let w = ui.available_width();
                    if i == 0 {
                        ui.caption(tr("Recording"));
                        ComboBox::new("shown", &mut self.shown, &names).width(w).show(ui);
                    } else {
                        ui.caption(tr("Compare with"));
                        ComboBox::new("other", &mut self.other, &others).width(w).show(ui);
                    }
                });
                let a = &runs[self.shown];
                let b = self.other.checked_sub(1).and_then(|i| runs.get(i)).filter(|b| !Arc::ptr_eq(a, b));
                let (x, y) = (a.sums(), b.map(|b| b.sums()));
                let seconds = x.seconds.max(y.map_or(0.0, |s| s.seconds)).max(1.0);
                let count = steps(seconds);
                let labels: Vec<String> = (1..=count).map(|k| clock((seconds * k as f32 / count as f32).round() as u64)).collect();
                let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
                type Value = fn(&Point) -> f32;
                let charts: [(&str, &str, Value); 2] = [("CPU", " %", |p| p.cpu), ("Memory", " MB", |p| p.memory_kb as f32 / 1024.0)];
                for (title, unit, value) in charts {
                    ui.strong(tr(title));
                    let (one, two) = (line(a, seconds, value), b.map(|b| line(b, seconds, value)));
                    let mut chart = Chart::new(tr(title)).line(a.name.as_str(), &one).color(ui.ctx.theme.accent);
                    if let (Some(two), Some(b)) = (&two, b) {
                        chart = chart.line(b.name.as_str(), two).color(ui.ctx.theme.success).legend();
                    }
                    let most = [Some(&one), two.as_ref()].into_iter().flatten().flatten().filter(|v| v.is_finite()).fold(1.0, |a: f32, b| a.max(*b));
                    ui.add(chart.range(0.0..=most * 1.1).labels(&labels).unit(unit).decimals(0).height(120.0));
                }
                numbers(ui, &a.name, &x, b.map(|b| b.name.as_str()).zip(y));
                ui.secondary(format!("{}  ·  {}", if a.program.is_empty() { tr("Whole computer") } else { &a.program }, when(ui, a.started)));
                ui.row(|ui| {
                    export = ui.add(Button::new(tr("Save as CSV…")).icon(icons::UPLOAD)).clicked;
                    if ui.add(Button::new(tr("Rename")).icon(icons::PENCIL)).clicked {
                        self.rename = Renaming { open: true, name: a.name.clone() };
                    }
                    if ui.add(Button::new(tr("Delete")).icon(icons::TRASH)).clicked {
                        let mut new = self.kept.now.clone();
                        new.runs.remove(self.shown);
                        self.kept.change(new);
                        self.other = 0;
                        ui.toast(tr("Deleted. Ctrl+Z brings it back."));
                    }
                });
            });
        });
        if export {
            let name: String = names[self.shown].chars().map(|c| if c == '/' { '-' } else { c }).collect();
            ui.ctx.choose_files(FileDialog::save("csv").title(tr("Save as CSV")).kind("CSV", &["csv"]).starts_in("/home").file_name(format!("{name}.csv")));
        }
        if let Some(path) = ui.ctx.chosen_files("csv").and_then(|f| f.into_iter().next())
            && let Some(run) = runs.get(self.shown)
        {
            match std::fs::write(&path, run.csv()) {
                Ok(()) => ui.toast(tr("Saved")),
                Err(e) => self.error = Some(format!("{} {e}", tr("The file cannot be written:"))),
            }
        }
        self.rename(ui);
    }

    fn rename(&mut self, ui: &mut Ui) {
        if !self.rename.open {
            return;
        }
        let (mut go, mut cancel) = (false, false);
        let Renaming { open, name } = &mut self.rename;
        ui.modal("rename", open, 360.0, |ui| {
            ui.heading(tr("Rename"));
            let width = ui.available_width();
            go = ui.add(TextField::new(tr("Name"), name).width(width).max_length(run::MOST_NAME)).submitted(ui);
            ui.row_right(|ui| {
                cancel = ui.add(Button::new(tr("Cancel"))).clicked;
                go |= ui.enabled(!name.trim().is_empty(), |ui| ui.add(Button::new(tr("Rename")).prominent()).clicked);
            });
        });
        if go && !name.trim().is_empty() {
            let mut new = self.kept.now.clone();
            if let Some(r) = new.runs.get_mut(self.shown) {
                Arc::make_mut(r).name = name.trim().into();
                self.kept.change(new);
            }
        }
        self.rename.open &= !(go || cancel);
    }

    fn measure(&mut self) {
        let (send, news) = channel();
        let stop: Arc<AtomicBool> = Arc::default();
        let flag = stop.clone();
        let cores = rt::cpu_stats().len();
        let work = move || {
            let tell = |n| {
                _ = send.send(n);
                waker().wake();
            };
            let done = bench::all(Path::new("/home"), cores, &flag, |i| tell(News::Begins(i)));
            tell(News::Done(done));
        };
        self.error = None;
        match std::thread::Builder::new().name("benchmark".into()).stack_size(1 << 20).spawn(work) {
            Ok(_) => self.measuring = Some(Measuring { news, stop, at: 0 }),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn hear(&mut self) {
        let Some(m) = &mut self.measuring else { return };
        let mut done = None;
        while let Ok(n) = m.news.try_recv() {
            match n {
                News::Begins(i) => m.at = i,
                News::Done(d) => done = Some(d),
            }
        }
        let Some(done) = done else { return };
        self.measuring = None;
        // The time of the benchmark is no moment between two seconds.
        self.moments = VecDeque::from([Moment::now()]);
        self.lines.clear();
        match done {
            Ok(scores) => {
                log(&format!("measured {:.0} points", bench::total(&scores)));
                let mut new = self.kept.now.clone();
                new.results.insert(0, result(scores));
                new.results.truncate(run::MOST_SCORES);
                self.kept.change(new);
                (self.result, self.other_result) = (0, usize::from(self.kept.now.results.len() > 1) * 2);
            }
            Err(e) if e.ends_with("stopped") => {}
            Err(e) => self.error = Some(e),
        }
    }

    fn benchmark(&mut self, ui: &mut Ui) {
        let results = self.kept.now.results.clone();
        kit::page(ui, "benchmark", tr("Benchmark"), |ui| {
            ui.spacing = 12.0;
            if let Some(m) = &self.measuring {
                ui.label(tr("Measuring. The numbers are better when no other program works."));
                ui.add(Progress::new(tr("Measuring"), m.at as f32 / TESTS.len() as f32));
                ui.row(|ui| {
                    ui.secondary(tr(TESTS[m.at].name));
                    ui.row_right(|ui| {
                        if ui.add(Button::new(tr("Stop"))).clicked {
                            m.stop.store(true, Ordering::Relaxed);
                        }
                    });
                });
                return;
            }
            if results.is_empty() {
                ui.label(tr("Measures the processor, memory, files and drawing. It takes about ten seconds, and writes 16 MB that it deletes afterwards."));
                if self.recording.is_none() && ui.add(Button::new(tr("Measure")).icon(icons::PLAY).prominent()).clicked {
                    self.measure();
                }
                return;
            }
            self.result = self.result.min(results.len() - 1);
            self.other_result = self.other_result.min(results.len());
            let names: Vec<String> = results.iter().map(|r| format!("{}  ·  {:.0}", when(ui, r.started), bench::total(&r.scores))).collect();
            let others: Vec<String> = std::iter::once(tr("No comparison").to_owned()).chain(names.iter().cloned()).collect();
            let r = &results[self.result];
            let other = self.other_result.checked_sub(1).filter(|i| *i != self.result).map(|i| &results[i]);
            ui.row(|ui| {
                let style = TextStyle::new(40.0).weight(Weight::Bold);
                let ink = ui.surface.text();
                ui.text(&format!("{:.0}", bench::total(&r.scores)), &style, ink);
                ui.secondary(tr("points"));
                if let Some(o) = other {
                    difference(ui, change(bench::total(&o.scores) as f32, bench::total(&r.scores) as f32), true);
                }
                ui.row_right(|ui| {
                    if ui.enabled(self.recording.is_none(), |ui| ui.add(Button::new(tr("Measure again")).icon(icons::PLAY).prominent()).clicked) {
                        self.measure();
                    }
                });
            });
            ui.columns(&[Length::Fill(1.0), Length::Fill(1.0)], |ui, i| {
                let w = ui.available_width();
                if i == 0 {
                    ui.caption(tr("Result"));
                    ComboBox::new("result", &mut self.result, &names).width(w).show(ui);
                } else {
                    ui.caption(tr("Compare with"));
                    ComboBox::new("other result", &mut self.other_result, &others).width(w).show(ui);
                }
            });
            let most = r.scores.iter().enumerate().map(|(i, s)| bench::points(i, s)).fold(1.0, f64::max);
            for (i, t) in TESTS.iter().enumerate() {
                let s = r.scores[i];
                ui.row(|ui| {
                    ui.strong(tr(t.name));
                    if s.spread > 0.15 {
                        ui.add(Badge::new(format!("± {:.0} %", s.spread * 50.0)))
                            .tooltip(ui, tr("The times were far from each other. Close other programs and measure again."));
                    }
                    ui.row_right(|ui| {
                        if let Some(o) = other {
                            difference(ui, change(o.scores[i].value as f32, s.value as f32), true);
                        }
                        ui.label(format!("{} {}", amount(s.value), tr(t.unit)));
                    });
                });
                ui.add(Progress::new(tr(t.name), (bench::points(i, &s) / most) as f32).width(ui.available_width()));
                ui.caption(tr(t.about));
            }
            ui.secondary(format!("{} {}, {} {}", tr("System"), r.version, r.cores, tr("cores")));
            ui.caption(tr("Every test is worth 1000 points at a fixed speed, and the total is their middle. Results of this program can be compared with each other, not with those of other programs."));
        });
    }
}

fn result(scores: Vec<Score>) -> Bench {
    let m = rt::sysinfo();
    let end = m.version.iter().position(|b| *b == 0).unwrap_or(m.version.len());
    let version = format!("{} ({})", String::from_utf8_lossy(&m.version[..end]), bench::EDITION);
    Bench { started: rt::time::local_secs(), version, cores: m.ncpu, scores }
}

/// Three digits that mean something.
fn amount(v: f64) -> String {
    if v < 10.0 {
        format!("{v:.2}")
    } else if v < 100.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.0}")
    }
}

/// The ground of a small chart that is drawn next.
fn ground(ui: &mut Ui) {
    let (r, fill) = (ui.available(), ui.surface.fill());
    ui.painter().fill(rect(r.min.x, r.min.y, r.width(), HIGH), Corners::Round(9.0), fill);
}

/// A name over a large number.
fn figure(ui: &mut Ui, name: &str, value: &str, more: &str) {
    ui.spacing = 4.0;
    ui.caption(name.to_owned());
    ui.row(|ui| {
        ui.spacing = 6.0;
        ui.subheading(value.to_owned());
        ui.caption(more.to_owned());
    });
    ground(ui);
}

/// How far two numbers are apart. `good` if more is better.
fn difference(ui: &mut Ui, percent: Option<f32>, good: bool) {
    let Some(p) = percent else { return };
    let theme = &ui.ctx.theme;
    let ink = if p.abs() < 3.0 {
        ui.surface.secondary()
    } else if (p > 0.0) == good {
        theme.success
    } else {
        theme.danger
    };
    ui.text(&format!("{p:+.0} %"), &TextStyle::new(13.0).weight(Weight::Bold), ink);
}

/// The table of two recordings.
fn numbers(ui: &mut Ui, a: &str, x: &Sums, other: Option<(&str, Sums)>) {
    type Line = (&'static str, fn(&Sums) -> f32, &'static dyn Fn(f32) -> String);
    let lines: [Line; 8] = [
        ("Length", |s| s.seconds, &|v| format!("{v:.0} s")),
        ("Time of the CPU", |s| s.cpu_seconds, &|v| format!("{v:.1} s")),
        ("CPU, usually", |s| s.cpu, &|v| format!("{v:.0} %")),
        ("CPU, at most", |s| s.cpu_most, &|v| format!("{v:.0} %")),
        ("Memory, usually", |s| s.memory_kb, &size_text),
        ("Memory, at most", |s| s.memory_most_kb, &size_text),
        ("Threads, at most", |s| s.threads_most, &|v| format!("{v:.0}")),
        ("Packets of the computer", |s| s.packets, &|v| format!("{v:.0}")),
    ];
    let mut columns = vec![Column::new("").fill(), Column::new(a).width(130.0).at_end()];
    if let Some((b, _)) = &other {
        columns.push(Column::new(*b).width(130.0).at_end());
        columns.push(Column::new(tr("Difference")).width(100.0).at_end());
    }
    DataGrid::new("numbers", &columns).row_height(28.0).height(34.0 + 28.0 * lines.len() as f32).show(ui, lines.len(), |c| {
        let (name, value, text) = &lines[c.row];
        match (c.column, &other) {
            (0, _) => tr(name).into(),
            (1, _) => text(value(x)).into(),
            (2, Some((_, y))) => text(value(y)).into(),
            (_, Some((_, y))) => change(value(y), value(x)).map_or(String::new(), |p| format!("{p:+.0} %")).into(),
            _ => "".into(),
        }
    });
}

impl Program for Profiler {
    fn header(&mut self, ui: &mut Ui) {
        kit::sections_menu(ui, &mut self.page, &Self::sections());
        ui.row_right(|ui| {
            if self.measuring.is_none() && !self.kept.is_broken() {
                self.header_button(ui);
            }
        });
    }

    fn ui(&mut self, ui: &mut Ui) {
        self.hear();
        self.tick(ui.ctx);
        if self.kept.show_broken(ui) {
            return;
        }
        if !self.rename.open && ui.ctx.input.take_shortcut('z') && self.kept.undo() {
            ui.toast(tr("Taken back"));
        }
        let mut page = self.page;
        kit::sections(ui, &mut page, &Self::sections(), |ui, _| {
            ui.spacing = 0.0;
            self.kept.show_trouble(ui);
            let mut shown = true;
            if let Some(e) = &self.error {
                ui.padded(12.0, |ui| Banner::error(e.as_str()).dismissible(&mut shown).show(ui));
            }
            if !shown {
                self.error = None;
            }
            match self.page {
                0 => self.live(ui),
                1 => self.recordings(ui),
                _ => self.benchmark(ui),
            }
        });
        // Stopping a recording also goes to its page.
        if page != self.page && self.recording.is_none() || self.recording.is_some() {
            self.page = page;
        }
    }

    fn system_event(&mut self, ctx: &mut Context, e: &abi::Event) -> bool {
        if e.kind == abi::ev::FOCUS && self.kept.look_again() {
            ctx.request_repaint();
        }
        false
    }

    fn close_requested(&mut self, _: &mut Context) -> bool {
        if self.recording.is_some() {
            self.stop_recording();
        }
        self.kept.may_close()
    }
}

fn answer(args: &[String]) -> Option<Result<String, String>> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    Some(match args[..] {
        ["--programs"] => {
            let before = Moment::now();
            rt::time::sleep_ms(500);
            let all = Moment::now().programs(&before);
            for p in &all {
                println!("{:>5}  {:>6.1} %  {:>9}  {:>3}  {}", p.pid, p.cpu, size_text(p.memory_kb as f32), p.threads, p.name);
            }
            Ok(format!("{} programs", all.len()))
        }
        ["--record", seconds, out, ref program @ ..] if program.len() < 2 => {
            let Some(seconds) = seconds.parse::<usize>().ok().filter(|s| (1..=run::MOST_POINTS).contains(s)) else {
                return Some(Err(format!("the seconds are a number from 1 to {}", run::MOST_POINTS)));
            };
            let program = program.first().copied();
            let mut run = Run { program: program.unwrap_or_default().into(), ..Run::default() };
            let mut before = Moment::now();
            let start = before.at;
            for _ in 0..seconds {
                rt::time::sleep_ms(1000);
                let now = Moment::now();
                run.points.extend(now.point(&before, program).map(|p| Point { at: (now.at - start) / 1_000_000, ..p }));
                before = now;
            }
            if run.points.is_empty() {
                Err("no such program runs".into())
            } else {
                std::fs::write(out, run.csv()).map(|()| format!("recorded {} points", run.points.len())).map_err(|e| e.to_string())
            }
        }
        ["--bench"] => {
            let done = bench::all(Path::new("/home"), rt::cpu_stats().len(), &AtomicBool::new(false), |i| println!("{}", TESTS[i].name));
            done.map(|s| {
                for (t, s) in TESTS.iter().zip(&s) {
                    println!("{:<18} {:>8} {} (+- {:.0} %)", t.name, amount(s.value), t.unit, s.spread * 50.0);
                }
                format!("measured {:.0} points", bench::total(&s))
            })
        }
        _ => return None,
    })
}

/// Answers a command in the terminal, and writes the same to the log.
fn command(args: &[String]) -> i32 {
    match answer(args) {
        Some(Ok(s)) => {
            println!("profiler: {s}");
            log(&s);
            0
        }
        Some(Err(s)) => {
            println!("profiler: refused: {s}");
            log(&format!("refused: {s}"));
            1
        }
        None => {
            println!("usage: profiler [--programs | --record SECONDS OUT.csv [PROGRAM] | --bench]");
            2
        }
    }
}

pub fn main() {
    alovira::add_words(include_str!("th.txt"));
    let args = rt::args();
    if !args.is_empty() {
        std::process::exit(command(&args));
    }
    log("ready");
    App::new(tr("Profiler")).size(900.0, 640.0).run_program(Profiler::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_that_make_no_sense_say_how() {
        for text in ["--what", "--record", "--record 1 a.csv b c", "--bench 3"] {
            let args: Vec<String> = text.split_whitespace().map(String::from).collect();
            assert_eq!(answer(&args), None, "{text}");
        }
        for text in ["--record x a.csv", "--record 0 a.csv", "--record 99999999 a.csv"] {
            let args: Vec<String> = text.split_whitespace().map(String::from).collect();
            assert!(matches!(answer(&args), Some(Err(e)) if e.contains("from 1 to")), "{text}");
        }
    }

    #[test]
    fn a_short_recording_leaves_a_gap_next_to_a_long_one() {
        let points = [(1000, 10.0), (2000, 30.0)].map(|(at, cpu)| Point { at, cpu, ..Point::default() });
        let run = Run { points: points.into(), ..Run::default() };
        let l = line(&run, 4.0, |p| p.cpu);
        assert_eq!((l.len(), l[0], l[1]), (4, 10.0, 30.0));
        assert!(l[2].is_nan() && l[3].is_nan());
        let long = Run { points: (1..=3600).map(|i| Point { at: i * 1000, cpu: 5.0, ..Point::default() }).collect(), ..Run::default() };
        // A second of the clock is not always a second of the recording.
        let run = Run { points: (1..=9).map(|i| Point { at: i * 1003, cpu: 1.0, ..Point::default() }).collect(), ..Run::default() };
        assert!(line(&run, 9.027, |p| p.cpu).iter().all(|v| *v == 1.0));
        let l = line(&long, 3600.0, |p| p.cpu);
        assert!(l.len() == LINE && l.iter().all(|v| *v == 5.0));
    }

    #[test]
    fn numbers_are_short() {
        assert_eq!([size_text(12.0), size_text(2048.0), size_text(3_145_728.0)], ["12 KB", "2.0 MB", "3.00 GB"]);
        assert_eq!([amount(1.234), amount(56.78), amount(1234.5)], ["1.23", "56.8", "1234"]);
        assert_eq!(clock(3605), "60:05");
    }
}
