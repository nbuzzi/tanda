//! Adds the sounds that play. What comes out depends only on what went in: there is no clock and no system here.
use crate::{Sound, RATE};

/// Left and right
pub(crate) type Frame = [f32; 2];

/// Changes of volume take 4 ms. A jump would click.
pub(crate) const FADE: usize = RATE as usize / 250;
/// After too many loud sounds everything gets louder again, twice as loud in 0.3 s.
const RECOVER: f32 = 1.0 + std::f32::consts::LN_2 / (0.3 * RATE as f32);

/// A volume on its way to another one
#[derive(Clone, Copy, Default)]
struct Ramp {
    now: f32,
    target: f32,
    step: f32,
}

impl Ramp {
    fn go(&mut self, target: f32, frames: usize) {
        if target != self.target {
            *self = Ramp { now: self.now, target, step: (target - self.now) / frames as f32 };
        }
    }

    #[inline]
    fn next(&mut self) -> f32 {
        if self.now != self.target {
            self.now += self.step;
            let there = if self.step > 0.0 { self.now >= self.target } else { self.now <= self.target || self.step == 0.0 };
            if there {
                self.now = self.target;
            }
        }
        self.now
    }
}

/// One sound that plays
pub(crate) struct Voice {
    sound: Sound,
    repeat: bool,
    /// The place in the sound: whole samples, and parts of 2^32
    at: usize,
    part: u32,
    step: u64,
    /// Samples of the device for the first and last fade. Very short sounds that do not repeat have shorter ones, or nothing would be left of them.
    edge: usize,
    /// Where the last fade begins
    tail: usize,
    volume: [Ramp; 2],
    stopping: bool,
    over: bool,
}

impl Voice {
    /// `volume` is for left and right.
    pub fn new(sound: Sound, repeat: bool, volume: Frame) -> Voice {
        let (step, frames) = (sound.step(), sound.frames());
        let long = ((frames as u64) << 32) / step;
        let edge = if repeat { FADE } else { (long / 4).clamp(1, FADE as u64) as usize };
        let tail = if repeat { usize::MAX } else { frames.saturating_sub(((edge as u64 * step) >> 32) as usize) };
        let mut voice =
            Voice { over: frames == 0, sound, repeat, at: 0, part: 0, step, edge, tail, volume: Default::default(), stopping: false };
        voice.fade_to(volume, edge);
        voice
    }

    fn fade_to(&mut self, volume: Frame, frames: usize) {
        self.volume.iter_mut().zip(volume).for_each(|(ramp, to)| ramp.go(to, frames));
    }

    /// Does nothing after `stop`.
    pub fn set_volume(&mut self, volume: Frame) {
        if !self.stopping {
            self.fade_to(volume, FADE);
        }
    }

    pub fn stop(&mut self) {
        self.fade_to([0.0; 2], FADE);
        self.stopping = true;
    }

    pub fn is_stopping(&self) -> bool {
        self.stopping
    }

    pub fn is_over(&self) -> bool {
        self.over
    }

    /// The sound between two of its samples, on a curve through the four around it
    #[inline]
    fn sample(&self, frames: usize) -> Frame {
        let here = self.sound.frame(self.at);
        if self.part == 0 {
            return here;
        }
        let near = |at: usize| self.sound.frame(if self.repeat { at % frames } else { at });
        let before = match self.at {
            0 if self.repeat => near(frames - 1),
            0 => [0.0; 2],
            at => near(at - 1),
        };
        let (next, after) = (near(self.at + 1), near(self.at + 2));
        let t = self.part as f32 / 4_294_967_296.0;
        std::array::from_fn(|i| {
            let (a, b, c, d) = (before[i], here[i], next[i], after[i]);
            b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
        })
    }

    /// Adds the next samples to `out`.
    pub fn add(&mut self, out: &mut [Frame]) {
        let frames = self.sound.frames();
        for out in out {
            if self.over {
                return;
            }
            let mut sample = self.sample(frames);
            if self.at >= self.tail {
                let left = ((frames - self.at) as u64) << 32;
                let left = (left - u64::from(self.part)) as f32 / self.step as f32;
                let volume = (left / self.edge as f32).min(1.0);
                sample = sample.map(|s| s * volume);
            }
            for i in 0..2 {
                out[i] += sample[i] * self.volume[i].next();
            }
            let next = u64::from(self.part) + self.step;
            self.part = next as u32;
            self.at += (next >> 32) as usize;
            if self.at >= frames {
                self.over = !self.repeat;
                self.at %= frames;
            }
            self.over |= self.stopping && self.volume.iter().all(|v| v.now == 0.0);
        }
    }
}

/// Keeps the sum inside of what a device can play. It turns everything down when it gets too loud, and up again slowly, because cutting
/// off the tops would crackle. What is not too loud stays exactly as it is.
pub(crate) struct Limiter(f32);

impl Limiter {
    pub fn new() -> Limiter {
        Limiter(1.0)
    }

    pub fn apply(&mut self, out: &mut [Frame]) {
        for frame in out {
            let peak = frame[0].abs().max(frame[1].abs());
            if peak * self.0 > 1.0 {
                self.0 = 1.0 / peak;
            } else if self.0 < 1.0 {
                self.0 = (self.0 * RECOVER).min(1.0);
            }
            *frame = frame.map(|s| (s * self.0).clamp(-1.0, 1.0));
        }
    }
}

/// All sounds that play, each with what its owner knows it by
pub(crate) struct Mixer<K> {
    pub voices: Vec<(K, Voice)>,
    limiter: Limiter,
}

impl<K> Mixer<K> {
    /// Never has more than `most` voices, and allocates only here.
    pub fn new(most: usize) -> Mixer<K> {
        Mixer { voices: Vec::with_capacity(most.max(1)), limiter: Limiter::new() }
    }

    /// When it is full, one that is fading out already has to go at once. It is given back.
    pub fn add(&mut self, key: K, voice: Voice) -> Option<(K, Voice)> {
        let gone = (self.voices.len() == self.voices.capacity()).then(|| {
            let at = self.voices.iter().position(|(_, v)| v.is_stopping()).unwrap_or(0);
            self.voices.swap_remove(at)
        });
        self.voices.push((key, voice));
        gone
    }

    pub fn mix(&mut self, out: &mut [Frame]) {
        out.fill([0.0; 2]);
        self.voices.iter_mut().for_each(|(_, voice)| voice.add(out));
        self.limiter.apply(out);
    }
}
