//! The eight sounds, each made of a few sines and some noise.

use std::f32::consts::TAU;

/// Samples in a second.
pub const RATE: u32 = 48_000;
pub const VOICES: usize = 8;
pub const NAMES: [&str; VOICES] = ["Kick", "Snare", "Clap", "Closed hat", "Open hat", "Low tom", "High tom", "Bell"];
/// The two hats are one instrument: the closed one ends the open one.
pub const CLOSED: usize = 3;
pub const OPEN: usize = 4;

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / 2_147_483_648.0 - 1.0
    }
}

/// Lets a band of a sound through (a state variable filter): low, band and high part.
#[derive(Default)]
struct Filter {
    low: f32,
    band: f32,
}

impl Filter {
    fn step(&mut self, x: f32, pitch: f32, width: f32) -> [f32; 3] {
        let f = 2.0 * (std::f32::consts::PI * pitch / RATE as f32).sin();
        let high = x - self.low - width * self.band;
        self.band += f * high;
        self.low += f * self.band;
        [self.low, self.band, high]
    }
}

/// Falls to a third in `time` seconds.
fn fade(t: f32, time: f32) -> f32 {
    (-t / time).exp()
}

/// A drum head: a tone that starts high and falls.
fn head(seconds: f32, from: f32, to: f32, fall: f32, time: f32, click: f32) -> Vec<f32> {
    let (mut phase, mut noise) = (0.0f32, Noise(9));
    let one = |i: usize| {
        let t = i as f32 / RATE as f32;
        phase = (phase + (to + (from - to) * fade(t, fall)) / RATE as f32).fract();
        (TAU * phase).sin() * fade(t, time) + click * noise.next() * fade(t, 0.002)
    };
    samples(seconds, one)
}

fn samples(seconds: f32, one: impl FnMut(usize) -> f32) -> Vec<f32> {
    let n = (seconds * RATE as f32) as usize;
    let mut all: Vec<f32> = (0..n).map(one).collect();
    let top = all.iter().fold(0.001f32, |m, s| m.max(s.abs()));
    for (i, s) in all.iter_mut().enumerate() {
        // Every sound is as loud as the others, and ends without a click.
        *s *= ((n - i) as f32 / 480.0).min(1.0) / top;
    }
    all
}

/// Many tones that do not fit together sound like metal.
fn metal(i: usize) -> f32 {
    [317.0, 465.0, 540.0, 812.0, 1123.0, 1437.0].iter().map(|p| if (p * i as f32 / RATE as f32).fract() < 0.5 { 0.16 } else { -0.16 }).sum()
}

pub fn make(voice: usize) -> Vec<f32> {
    let mut noise = Noise(12_345 + voice as u32);
    let mut filter = Filter::default();
    let time = |i: usize| i as f32 / RATE as f32;
    match voice {
        0 => head(0.5, 190.0, 47.0, 0.028, 0.16, 0.35),
        1 => samples(0.3, |i| {
            let t = time(i);
            let body = (TAU * 186.0 * t).sin() * fade(t, 0.045) + 0.6 * (TAU * 331.0 * t).sin() * fade(t, 0.03);
            0.8 * body + 0.9 * filter.step(noise.next(), 1800.0, 1.2)[2] * fade(t, 0.07)
        }),
        2 => samples(0.32, |i| {
            // Several hands, never quite together.
            let t = time(i);
            let hands: f32 = [0.0, 0.011, 0.021].iter().filter(|s| t >= **s).map(|s| fade(t - s, 0.004)).sum();
            let rest = if t >= 0.03 { fade(t - 0.03, 0.06) } else { 0.0 };
            filter.step(noise.next(), 1250.0, 0.55)[1] * (hands + rest)
        }),
        CLOSED | OPEN => samples(if voice == OPEN { 0.6 } else { 0.12 }, |i| {
            let x = 0.7 * metal(9 * i) + 0.5 * noise.next();
            filter.step(x, 8200.0, 0.9)[2] * fade(time(i), if voice == OPEN { 0.16 } else { 0.022 })
        }),
        5 => head(0.5, 150.0, 84.0, 0.05, 0.15, 0.12),
        6 => head(0.4, 260.0, 158.0, 0.04, 0.11, 0.12),
        _ => samples(0.5, |i| {
            let t = time(i);
            let square = |p: f32| if (p * t).fract() < 0.5 { 1.0 } else { -1.0 };
            filter.step(square(587.0) + square(881.0), 1400.0, 0.7)[1] * (0.7 * fade(t, 0.02) + 0.5 * fade(t, 0.13))
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_loud_short_and_ends_softly() {
        let all: Vec<Vec<f32>> = (0..VOICES).map(make).collect();
        for (v, s) in all.iter().enumerate() {
            let top = s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!((0.8..=1.001).contains(&top) && s.iter().all(|x| x.is_finite()), "{}: {top}", NAMES[v]);
            assert!(s.len() < RATE as usize && s[s.len() - 5..].iter().all(|x| x.abs() < 0.02), "{}", NAMES[v]);
            assert!(all[..v].iter().all(|o| o != s), "{}", NAMES[v]);
        }
        assert!(all[OPEN].len() > 3 * all[CLOSED].len());
    }
}
