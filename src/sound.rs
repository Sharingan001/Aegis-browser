//! Channels, volume and speed of the sound of films (D-058).

use std::collections::VecDeque;

use crate::speaker::RATE;

/// Front left, front right, center, bass, back left, back right, side left, side right: the
/// order of Windows. Every film is brought to these, and the speakers take what they have.
pub const ALL: usize = 8;
pub type Frame = [f32; ALL];
pub const SILENCE: Frame = [0.0; ALL];

/// What a speaker adds to the ones it stands between: half of the power.
const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Puts the channels of a film in their places. `mask` has a bit for each, in the order of
/// Windows; without one, the usual places are taken.
pub fn spread(samples: &[f32], mask: u32) -> Frame {
    let mut frame = SILENCE;
    if let [one] = samples {
        return [*one, *one, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    }
    let mask = if mask.count_ones() as usize == samples.len() {
        mask
    } else {
        match samples.len() {
            2 => 0x3,
            3 => 0x7,
            4 => 0x33,
            5 => 0x37,
            6 => 0x3f,
            7 => 0x70f,
            _ => 0x63f,
        }
    };
    // Without speakers at the sides, those in the back are the ones beside the listener.
    let back = if mask & 0x600 == 0 { 6 } else { 4 };
    let places = (0..32).filter(|bit| mask & 1 << bit != 0);
    for (sample, place) in samples.iter().zip(places) {
        let mut to = |n: usize, part: f32| frame[n] += sample * part;
        match place {
            0..=3 => to(place, 1.0),
            4 | 5 => to(back + place - 4, 1.0),
            // Left and right of the center.
            6 | 7 => {
                to(place - 6, HALF);
                to(2, HALF);
            }
            // The middle of the back.
            8 => {
                to(back, HALF);
                to(back + 1, HALF);
            }
            9 | 10 => to(place - 3, 1.0),
            // Speakers at the ceiling: heard from the same side.
            12 | 15 => to(0, HALF),
            14 | 17 => to(1, HALF),
            _ => {}
        }
    }
    frame
}

/// For 2, 6 or 8 speakers.
pub fn fold(frame: &Frame, speakers: usize, out: &mut Vec<f32>) {
    let [
        left,
        right,
        center,
        bass,
        back_left,
        back_right,
        side_left,
        side_right,
    ] = *frame;
    match speakers {
        ALL => out.extend(frame),
        6 => out.extend([
            left,
            right,
            center,
            bass,
            side_left + back_left,
            side_right + back_right,
        ]),
        // The bass is left out, as the standards say. Small speakers would only hum.
        _ => out.extend([
            left + HALF * (center + side_left + back_left),
            right + HALF * (center + side_right + back_right),
        ]),
    }
}

/// Several films together, or many channels in two speakers, can be louder than full. Cutting
/// that off crackles, so everything becomes quieter for a moment.
pub struct Limiter(f32);

impl Limiter {
    pub fn new() -> Self {
        Self(1.0)
    }

    pub fn apply(&mut self, samples: &mut [f32], channels: usize) {
        for frame in samples.chunks_mut(channels) {
            let peak = frame.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
            // Back to normal within about half a second.
            self.0 = (self.0 + (1.0 - self.0) / 8192.0).min(1.0 / peak.max(1.0));
            frame.iter_mut().for_each(|s| *s *= self.0);
        }
    }
}

/// How much is mixed from one piece into the next: 10 ms.
const PIECE: usize = RATE as usize / 100;
/// How far the next piece may move to fit: 15 ms, which is a whole wave of a deep voice.
const SEARCH: usize = PIECE * 3 / 2;

/// What it needs to go on.
pub const LEAST: usize = SEARCH + 2 * PIECE;

/// Plays faster or slower without changing the pitch: takes pieces from places that are further
/// apart or closer together, and moves each a little to where the waves fit.
#[derive(Default)]
pub struct Stretcher {
    /// What came after the last piece in the film. The next one starts like this.
    after: Vec<Frame>,
    pub ready: VecDeque<Frame>,
    rest: f64,
}

impl Stretcher {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Makes the next piece. Returns how many frames of `sound` are over then, or nothing if
    /// there are too few.
    pub fn fill(&mut self, sound: &VecDeque<Frame>, rate: f64) -> Option<usize> {
        if sound.len() < LEAST {
            return None;
        }
        let voice = |frame: &Frame| frame[0] + frame[1] + frame[2];
        let at = if self.after.is_empty() {
            0
        } else {
            let heard: Vec<f32> = sound.range(..SEARCH + PIECE).map(voice).collect();
            let wanted: Vec<f32> = self.after.iter().map(voice).collect();
            let fits = |at: usize| {
                let piece = &heard[at..at + PIECE];
                let same: f32 = piece.iter().zip(&wanted).map(|(a, b)| a * b).sum();
                let power: f32 = piece.iter().map(|a| a * a).sum();
                same / (power + 1e-9).sqrt()
            };
            let best = |a: &(f32, usize), b: &(f32, usize)| a.0.total_cmp(&b.0);
            let all = (0..SEARCH).step_by(4).map(|at| (fits(at), at));
            let near = all.max_by(best).map_or(0, |(_, at)| at);
            let close = near.saturating_sub(3)..(near + 4).min(SEARCH);
            let all = close.map(|at| (fits(at), at));
            all.max_by(best).map_or(near, |(_, at)| at)
        };
        for (n, frame) in sound.range(at..at + PIECE).enumerate() {
            let part = (n as f32 + 0.5) / PIECE as f32;
            let old = self.after.get(n).unwrap_or(frame);
            let mixed = std::array::from_fn(|c| old[c] + (frame[c] - old[c]) * part);
            self.ready.push_back(mixed);
        }
        let after = sound.range(at + PIECE..at + 2 * PIECE);
        self.after = after.copied().collect();
        self.rest += PIECE as f64 * rate;
        let over = self.rest as usize;
        self.rest -= over as f64;
        Some(over.min(sound.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_find_their_places() {
        assert_eq!(spread(&[0.5], 4)[..3], [0.5, 0.5, 0.0]);
        assert_eq!(spread(&[1.0, 2.0], 0)[..3], [1.0, 2.0, 0.0]);
        // 5.1 with the last two in the back, or at the sides, is the same.
        let film = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        let wanted = [1.0, 2.0, 3.0, 4.0, 0.0, 0.0, 5.0, 6.0];
        for mask in [0, 0x3f, 0x60f, 0xffff_ffff] {
            assert_eq!(spread(&film, mask), wanted, "{mask:x}");
        }
        let film = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
        assert_eq!(spread(&film, 0x63f), film);

        let folded = |speakers| {
            let mut out = Vec::new();
            fold(&wanted, speakers, &mut out);
            out
        };
        assert_eq!(folded(8), wanted);
        assert_eq!(folded(6), [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(folded(2), [1.0 + HALF * 8.0, 2.0 + HALF * 9.0]);
    }

    #[test]
    fn nothing_is_louder_than_full() {
        let mut limiter = Limiter::new();
        let mut loud: Vec<f32> = (0..RATE).map(|n| (n as f32 * 0.05).sin() * 2.0).collect();
        limiter.apply(&mut loud, 2);
        assert!(loud.iter().all(|s| s.abs() <= 1.0));
        assert!(loud.iter().any(|s| s.abs() > 0.9));
        // What fits stays as it is, after a moment.
        let mut quiet = vec![0.5; 4 * RATE as usize];
        limiter.apply(&mut quiet, 2);
        assert!((quiet[quiet.len() - 1] - 0.5).abs() < 0.001);
    }

    #[test]
    fn another_speed_keeps_the_pitch() {
        let wave = |n: usize| (n as f32 * 440.0 / RATE as f32 * std::f32::consts::TAU).sin();
        for rate in [0.5, 0.75, 1.25, 1.5, 2.0, 3.0] {
            let mut sound: VecDeque<Frame> = (0..2 * RATE as usize)
                .map(|n| spread(&[wave(n)], 0))
                .collect();
            let mut stretcher = Stretcher::default();
            while let Some(over) = stretcher.fill(&sound, rate) {
                sound.drain(..over);
            }
            let out: Vec<f32> = stretcher.ready.iter().map(|frame| frame[0]).collect();
            let seconds = out.len() as f64 / f64::from(RATE);
            assert!((seconds * rate - 2.0).abs() < 0.12, "{rate}: {seconds} s");
            let waves = out.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
            let pitch = waves as f64 / seconds;
            assert!((pitch - 440.0).abs() < 6.0, "{rate}: {pitch} Hz");
            // The pieces fit: no step is larger than those of the wave itself, and no hole.
            let step = out
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max);
            assert!(step < 0.07, "{rate}: {step}");
            let parts = out.as_chunks::<PIECE>().0.iter();
            let power = parts.map(|part| part.iter().map(|s| s * s).sum::<f32>() / PIECE as f32);
            assert!(power.fold(1.0, f32::min) > 0.4, "{rate}");
        }
    }
}
