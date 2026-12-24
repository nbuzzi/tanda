//! Sounds that need no file.
use crate::sound::Samples;
use crate::{Error, Size, Sound, RATE};

pub const MAX_TONE_SECONDS: f64 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wave {
    /// Soft
    Sine,
    /// Sharp, as in old games
    Square,
    /// Without a pitch: high `hz` hisses, low `hz` rumbles
    Noise,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tone {
    pub wave: Wave,
    /// 440 is the A that instruments are tuned with. Noise takes so many new values a second.
    pub hz: f64,
    pub seconds: f64,
    /// Whether it gets softer until its end, as something that was struck
    pub falling: bool,
}

impl Tone {
    pub fn new(wave: Wave, hz: f64, seconds: f64) -> Tone {
        Tone { wave, hz, seconds, falling: true }
    }

    fn count(&self) -> Result<usize, Error> {
        let Tone { hz, seconds, .. } = *self;
        let rate = f64::from(RATE);
        // Both are written so that NaN is refused.
        if !(1.0..=rate / 2.0).contains(&hz) {
            return Err(Error::Limit(format!("a tone has 1 to {} Hz, and this is {hz}", RATE / 2)));
        }
        if !(seconds > 0.0 && seconds <= MAX_TONE_SECONDS) {
            return Err(Error::Limit(format!("a tone is longer than 0 seconds and at most {MAX_TONE_SECONDS}, and this is {seconds}")));
        }
        Ok(((seconds * rate).round() as usize).max(1))
    }

    /// What the sound will take. The errors are those of `Sound::tone`.
    pub fn size(&self) -> Result<Size, Error> {
        let count = self.count()?;
        Ok(Size { bytes: count * size_of::<i16>(), seconds: count as f64 / f64::from(RATE) })
    }
}

impl Sound {
    pub fn tone(tone: Tone) -> Result<Sound, Error> {
        let Tone { wave, hz, falling, .. } = tone;
        let rate = f64::from(RATE);
        let count = tone.count()?;
        let step = hz / rate;
        let (mut at, mut random) = (0.0, 0x2545_F491_u32);
        let mut noise = || {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            f64::from(random) / f64::from(u32::MAX) * 2.0 - 1.0
        };
        let mut held = noise();
        let sample = |i: usize| {
            let value = match wave {
                Wave::Sine => (at * std::f64::consts::TAU).sin(),
                Wave::Square => (if at < 0.5 { 1.0 } else { -1.0 }) + round_edge(at, step) - round_edge((at + 0.5) % 1.0, step),
                Wave::Noise => held,
            };
            at += step;
            if at >= 1.0 {
                at -= 1.0;
                held = noise();
            }
            let left = 1.0 - i as f64 / count as f64;
            let volume = if falling { left * left } else { 1.0 };
            (value.clamp(-1.0, 1.0) * volume * 32767.0).round() as i16
        };
        Sound::new(RATE, 1, Samples::Short((0..count).map(sample).collect()))
    }
}

/// A jump from -1 to 1 has pitches that no device can play, and they come back as wrong ones. This rounds the samples next to the jump
/// at 0 ("PolyBLEP").
fn round_edge(at: f64, step: f64) -> f64 {
    if at < step {
        let t = at / step;
        2.0 * t - t * t - 1.0
    } else if at > 1.0 - step {
        let t = (at - 1.0) / step;
        t * t + 2.0 * t + 1.0
    } else {
        0.0
    }
}
