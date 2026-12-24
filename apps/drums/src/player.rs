//! The thread that plays. It sleeps while nothing is to be heard.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use alovira::waker;

use crate::song::{Machine, Song};
use crate::voices::RATE;

/// Samples of one part, 5 ms.
const PART: usize = RATE as usize / 200;
/// Sound that is ready before it is heard. Less would break off, more would come late after a key.
const AHEAD: Duration = Duration::from_millis(40);
/// No step.
const NONE: u32 = u32::MAX;

pub enum Order {
    Song(Arc<Song>),
    /// A pattern, or the whole song.
    Play(usize, bool),
    /// Another pattern repeats from the next step on.
    Pattern(usize),
    Stop,
    Hit(usize),
}

struct Shared {
    /// Pattern times 100 and step.
    at: AtomicU32,
    silent: AtomicBool,
}

pub struct Player {
    orders: Sender<Order>,
    shared: Arc<Shared>,
}

impl Player {
    pub fn new(song: Arc<Song>) -> Self {
        let (orders, get) = channel();
        let shared = Arc::new(Shared { at: AtomicU32::new(NONE), silent: AtomicBool::new(false) });
        let s = shared.clone();
        std::thread::spawn(move || run(&get, &s, Machine::new(song)));
        Self { orders, shared }
    }

    pub fn order(&self, o: Order) {
        _ = self.orders.send(o);
    }

    /// Pattern and step that are played.
    pub fn at(&self) -> Option<(usize, usize)> {
        let at = self.shared.at.load(Relaxed);
        (at != NONE).then_some((at as usize / 100, at as usize % 100))
    }

    /// The sound card does not take anything.
    pub fn is_silent(&self) -> bool {
        self.shared.silent.load(Relaxed)
    }
}

fn run(orders: &Receiver<Order>, s: &Shared, mut m: Machine) {
    let mut out = None;
    let (mut start, mut written) = (Instant::now(), Duration::ZERO);
    let mut part = [0; PART];
    loop {
        let idle = m.is_silent();
        // Without anything to play it waits here, until the program ends.
        let mut next = if idle { orders.recv().ok() } else { orders.try_recv().ok() };
        if idle && next.is_none() {
            return;
        }
        while let Some(o) = next {
            match o {
                Order::Song(song) => m.song = song,
                Order::Play(pattern, whole) => m.start(pattern, whole),
                Order::Pattern(p) => m.pattern = p,
                Order::Stop => m.stop(),
                Order::Hit(v) => m.hit(v, true),
            }
            next = orders.try_recv().ok();
        }
        m.play(&mut part, true);
        let at = m.step.map_or(NONE, |step| (100 * m.pattern + step) as u32);
        if s.at.swap(at, Relaxed) != at {
            waker().wake();
        }
        if m.is_silent() && part.iter().all(|s| *s == 0) {
            continue;
        }
        if out.is_none() {
            out = rt::audio::Stream::open(RATE, 1).ok();
        }
        let good = out.as_ref().is_some_and(|o| o.write_all(&part).is_ok());
        if !good {
            out = None;
        }
        if s.silent.swap(!good, Relaxed) == good {
            waker().wake();
        }
        // Time goes on without a sound card too, so that the steps still move.
        let now = start.elapsed();
        if now > written {
            (start, written) = (Instant::now(), Duration::ZERO);
        }
        written += Duration::from_secs_f64(PART as f64 / f64::from(RATE));
        if let Some(wait) = written.checked_sub(start.elapsed() + AHEAD) {
            std::thread::sleep(wait);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Waits until it is so. How long a thread takes depends on what else the computer does.
    fn wait(p: &Player, what: impl Fn(Option<(usize, usize)>) -> bool) {
        let start = Instant::now();
        while !what(p.at()) {
            assert!(start.elapsed() < Duration::from_secs(20), "{:?}", p.at());
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn it_plays_until_it_is_stopped() {
        let p = Player::new(Arc::new(Song { tempo: 220, ..Song::default() }));
        assert_eq!(p.at(), None);
        p.order(Order::Play(1, false));
        wait(&p, |at| at.is_some_and(|a| a.0 == 1 && a.1 > 2));
        p.order(Order::Pattern(2));
        wait(&p, |at| at.is_some_and(|a| a.0 == 2));
        p.order(Order::Stop);
        wait(&p, |at| at.is_none());
        p.order(Order::Hit(0));
        p.order(Order::Play(0, false));
        wait(&p, |at| at.is_some());
    }
}
