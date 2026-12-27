mod mixing;
mod output;
mod playing;
#[cfg(all(unix, not(target_vendor = "apple")))]
mod pulse;
mod reading;
mod tones;

use crate::Sound;

/// One channel at the rate of the device
fn mono(samples: &[f32]) -> Sound {
    Sound::from_samples(crate::RATE, 1, samples.to_vec()).unwrap()
}

/// So many samples that are all the same
fn flat(value: f32, frames: usize) -> Sound {
    mono(&vec![value; frames])
}

fn left(samples: &[f32]) -> Vec<f32> {
    samples.iter().step_by(2).copied().collect()
}

fn right(samples: &[f32]) -> Vec<f32> {
    samples.iter().skip(1).step_by(2).copied().collect()
}

/// The biggest step from one sample to the next. A click is a big one.
fn roughest(samples: &[f32]) -> f32 {
    samples.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

fn loudest(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |most, s| most.max(s.abs()))
}
