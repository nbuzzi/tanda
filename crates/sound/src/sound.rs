//! A sound in memory. Copies are the same one.
use crate::{Error, RATE};
use std::sync::Arc;

/// About 23 minutes with two channels at 48,000 samples a second
pub const MAX_SAMPLES: usize = 1 << 27;
/// What a file may say. Telephones have 8,000, and nobody records with more than 768,000.
const RATES: std::ops::RangeInclusive<u32> = 100..=768_000;
/// A file with float samples may be louder than 1. Much more is not a sound, and many of them could not be added.
const LOUDEST: f32 = 8.0;

/// What a sound takes, known before it is made
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub bytes: usize,
    pub seconds: f64,
}

#[derive(Clone, Debug)]
pub struct Sound(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    samples: Samples,
    channels: usize,
    rate: u32,
}

/// Most files have 16 bits, and they stay so: half of the memory.
#[derive(Debug)]
pub(crate) enum Samples {
    Short(Vec<i16>),
    Float(Vec<f32>),
}

impl Samples {
    fn len(&self) -> usize {
        match self {
            Samples::Short(s) => s.len(),
            Samples::Float(s) => s.len(),
        }
    }
}

/// Before anything is allocated
pub(crate) fn check(rate: u32, channels: usize, samples: usize) -> Result<(), Error> {
    if !RATES.contains(&rate) {
        return Err(Error::Limit(format!("a sound has {} to {} samples a second, and this one has {rate}", RATES.start(), RATES.end())));
    }
    if !(1..=2).contains(&channels) {
        return Err(Error::Limit(format!("a sound has one or two channels, and this one has {channels}")));
    }
    if samples > MAX_SAMPLES {
        return Err(Error::Limit(format!("a sound has at most {MAX_SAMPLES} samples, and this one has {samples}")));
    }
    Ok(())
}

impl Sound {
    /// Reads a WAV file: 8, 16, 24 or 32 bits, or float with 32 or 64, and one or two channels.
    pub fn from_wav(bytes: &[u8]) -> Result<Sound, Error> {
        crate::Wav::read(bytes)?.sound()
    }

    /// Samples from -1 to 1. With two channels, left and right take turns. What is no number becomes silence.
    pub fn from_samples(rate: u32, channels: usize, samples: Vec<f32>) -> Result<Sound, Error> {
        Sound::new(rate, channels, Samples::Float(samples))
    }

    pub(crate) fn new(rate: u32, channels: usize, mut samples: Samples) -> Result<Sound, Error> {
        check(rate, channels, samples.len())?;
        if !samples.len().is_multiple_of(channels) {
            return Err(Error::Limit("one channel of the sound has a sample more than the other".into()));
        }
        if let Samples::Float(samples) = &mut samples {
            samples.iter_mut().for_each(|s| *s = if s.is_finite() { s.clamp(-LOUDEST, LOUDEST) } else { 0.0 });
        }
        Ok(Sound(Arc::new(Inner { samples, channels, rate })))
    }

    /// What it takes in memory
    pub fn bytes(&self) -> usize {
        match &self.0.samples {
            Samples::Short(s) => std::mem::size_of_val(&s[..]),
            Samples::Float(s) => std::mem::size_of_val(&s[..]),
        }
    }

    pub fn rate(&self) -> u32 {
        self.0.rate
    }

    pub fn channels(&self) -> usize {
        self.0.channels
    }

    /// Samples of one channel
    pub fn frames(&self) -> usize {
        self.0.samples.len() / self.0.channels
    }

    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / f64::from(self.0.rate)
    }

    /// How far to go in the sound for one sample of the device, in parts of 2^32
    pub(crate) fn step(&self) -> u64 {
        (u64::from(self.0.rate) << 32) / u64::from(RATE)
    }

    /// Left and right. Silence outside of the sound
    #[inline]
    pub(crate) fn frame(&self, at: usize) -> [f32; 2] {
        #[inline]
        fn pick<T: Copy + Default>(samples: &[T], channels: usize, at: usize) -> [T; 2] {
            if channels == 1 {
                return [samples.get(at).copied().unwrap_or_default(); 2];
            }
            samples.as_chunks::<2>().0.get(at).copied().unwrap_or_default()
        }
        match &self.0.samples {
            Samples::Short(s) => pick(s, self.0.channels, at).map(|s| f32::from(s) / 32768.0),
            Samples::Float(s) => pick(s, self.0.channels, at),
        }
    }
}
