//! Short tones for games, made here and mixed in a thread of their own. It sleeps while nothing is
//! to be heard, and lets go of the sound card then.
//!
//! Star Defence includes this file by its path.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const RATE: usize = 22_050;
/// Samples of one step, 10 ms.
const PART: usize = RATE / 100;
/// Sound that is ready before it is heard.
const AHEAD: Duration = Duration::from_millis(40);
/// More at once are only noise.
const MOST: usize = 12;

/// A tone that glides from one pitch to another and fades away. With `noise` it hisses.
#[derive(Clone, Copy, Debug)]
pub struct Tone {
    pub from: f32,
    pub to: f32,
    pub ms: u32,
    /// 0 to 1.
    pub loud: f32,
    pub noise: bool,
}

pub const fn tone(from: f32, to: f32, ms: u32, loud: f32) -> Tone {
    Tone { from, to, ms, loud, noise: false }
}

pub const fn noise(from: f32, to: f32, ms: u32, loud: f32) -> Tone {
    Tone { from, to, ms, loud, noise: true }
}

pub struct Tones {
    orders: Sender<Tone>,
    pub on: bool,
}

impl Tones {
    pub fn new() -> Self {
        let (orders, get) = channel();
        std::thread::spawn(move || run(&get));
        Self { orders, on: true }
    }

    pub fn play(&self, t: Tone) {
        if self.on {
            _ = self.orders.send(t);
        }
    }
}

struct Voice {
    tone: Tone,
    done: usize,
    phase: f32,
    held: f32,
}

impl Voice {
    /// The next sample, or nothing when it is over.
    fn next(&mut self, random: &mut u32) -> Option<f32> {
        let long = RATE * self.tone.ms as usize / 1000;
        if self.done >= long {
            return None;
        }
        let t = self.done as f32 / long as f32;
        self.done += 1;
        self.phase += (self.tone.from + (self.tone.to - self.tone.from) * t) / RATE as f32;
        if self.phase >= 1.0 {
            self.phase = self.phase.fract();
            *random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            self.held = (*random >> 16) as f32 / 32_768.0 - 1.0;
        }
        // Between a sine and a square: soft, and still heard on small speakers.
        let wave = if self.tone.noise { self.held } else { (2.2 * (std::f32::consts::TAU * self.phase).sin()).clamp(-1.0, 1.0) };
        // A click would be heard without the first milliseconds.
        let begin = (self.done as f32 / 60.0).min(1.0);
        Some(wave * self.tone.loud * begin * (1.0 - t) * (1.0 - t))
    }
}

fn mix(voices: &mut Vec<Voice>, random: &mut u32, part: &mut [i16]) {
    part.fill(0);
    for s in part.iter_mut() {
        let mut sum = 0.0;
        voices.retain_mut(|v| v.next(random).map(|x| sum += x).is_some());
        *s = (sum.clamp(-1.0, 1.0) * 14_000.0) as i16;
    }
}

fn run(orders: &Receiver<Tone>) {
    let (mut voices, mut random) = (Vec::<Voice>::new(), 7u32);
    let mut out = None;
    let (mut start, mut written) = (Instant::now(), Duration::ZERO);
    let mut part = [0i16; PART];
    loop {
        if voices.is_empty() {
            // The next one often comes soon.
            let Ok(t) = orders.recv_timeout(Duration::from_secs(1)).or_else(|_| {
                out = None;
                orders.recv()
            }) else {
                return;
            };
            voices.push(Voice { tone: t, done: 0, phase: 0.0, held: 0.0 });
        }
        while let Ok(t) = orders.try_recv() {
            if voices.len() < MOST {
                voices.push(Voice { tone: t, done: 0, phase: 0.0, held: 0.0 });
            }
        }
        mix(&mut voices, &mut random, &mut part);
        if out.is_none() {
            // Without a sound card there is no sound.
            out = rt::audio::Stream::open(RATE as u32, 1).ok();
        }
        if !out.as_ref().is_some_and(|o| o.write_all(&part).is_ok()) {
            (out, voices) = (None, Vec::new());
            continue;
        }
        let now = start.elapsed();
        if now > written {
            (start, written) = (Instant::now(), Duration::ZERO);
        }
        written += Duration::from_millis(10);
        if let Some(wait) = written.checked_sub(start.elapsed() + AHEAD) {
            std::thread::sleep(wait);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_heard_and_ends() {
        for t in [tone(440.0, 880.0, 25, 1.0), noise(4000.0, 200.0, 25, 1.0)] {
            let mut voices = vec![Voice { tone: t, done: 0, phase: 0.0, held: 0.0 }];
            let mut all = Vec::new();
            for _ in 0..3 {
                let mut part = [0; PART];
                mix(&mut voices, &mut 7, &mut part);
                all.extend(part);
            }
            assert!(voices.is_empty(), "it is over after 25 ms");
            assert!(all.iter().any(|s| s.abs() > 3000));
            assert!(all[0].abs() < 1000 && all[RATE / 40 - 3..].iter().all(|s| s.abs() < 200), "it begins and ends softly");
        }
    }

    #[test]
    fn many_tones_do_not_overflow() {
        let mut voices: Vec<Voice> = (0..40).map(|i| Voice { tone: tone(300.0 + i as f32, 300.0, 50, 1.0), done: 0, phase: 0.0, held: 0.0 }).collect();
        let mut part = [0; 4 * PART];
        mix(&mut voices, &mut 7, &mut part);
        assert!(part.iter().all(|s| s.abs() <= 14_000));
    }
}
