use super::*;
use crate::*;

fn samples(sound: &Sound) -> Vec<f32> {
    (0..sound.frames()).map(|i| sound.frame(i)[0]).collect()
}

fn steady(wave: Wave, hz: f64) -> Vec<f32> {
    samples(&Sound::tone(Tone { falling: false, ..Tone::new(wave, hz, 1.0) }).unwrap())
}

/// How often it goes from below zero to above
fn waves(samples: &[f32]) -> usize {
    samples.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
}

#[test]
fn they_have_their_pitch_length_and_volume() {
    for wave in [Wave::Sine, Wave::Square] {
        for hz in [50.0, 440.0, 3000.0] {
            let s = steady(wave, hz);
            assert_eq!(s.len(), 48_000);
            assert!(waves(&s).abs_diff(hz as usize) <= 1, "{wave:?} {hz}: {}", waves(&s));
            assert!(loudest(&s) > 0.99 && loudest(&s) <= 1.0);
        }
    }
    assert_eq!(Sound::tone(Tone::new(Wave::Sine, 440.0, 0.25)).unwrap().seconds(), 0.25);
    assert_eq!(Sound::tone(Tone::new(Wave::Sine, 440.0, 1e-9)).unwrap().frames(), 1);
}

#[test]
fn a_falling_one_ends_in_silence() {
    let s = samples(&Sound::tone(Tone::new(Wave::Square, 440.0, 1.0)).unwrap());
    let parts: Vec<f32> = s.chunks(4800).map(loudest).collect();
    assert!(parts.windows(2).all(|w| w[0] > w[1]) && parts[0] > 0.9 && parts[9] < 0.02, "{parts:?}");
}

#[test]
fn a_square_has_two_levels_and_no_wrong_pitches() {
    let s = steady(Wave::Square, 100.0);
    assert!(s.iter().filter(|s| s.abs() > 0.99).count() > 47_000);
    // At 7 kHz only one more wave of a square, at 21 kHz, can be played. All else is wrong: here at 1 kHz, where 49 kHz would come back.
    let level = |s: &[f32], hz: f64| {
        let at = |i: usize| i as f64 * hz / 48_000.0 * std::f64::consts::TAU;
        let (a, b) =
            s.iter().enumerate().fold((0.0, 0.0), |(a, b), (i, s)| (a + f64::from(*s) * at(i).cos(), b + f64::from(*s) * at(i).sin()));
        a.hypot(b) * 2.0 / s.len() as f64
    };
    let s = steady(Wave::Square, 7000.0);
    let naive: Vec<f32> = (0..48_000).map(|i| if (f64::from(i) * 7000.0 / 48_000.0).fract() < 0.5 { 1.0 } else { -1.0 }).collect();
    assert!(level(&s, 7000.0) > 1.0);
    assert!(level(&s, 1000.0) < level(&naive, 1000.0) / 4.0, "{} {}", level(&s, 1000.0), level(&naive, 1000.0));
}

#[test]
fn noise_is_the_same_each_time_and_has_no_pattern() {
    let s = steady(Wave::Noise, 24_000.0);
    assert_eq!(s, steady(Wave::Noise, 24_000.0));
    let mean = s.iter().sum::<f32>() / s.len() as f32;
    assert!(mean.abs() < 0.02 && loudest(&s) > 0.99);
    // A new value 100 times a second
    let slow = steady(Wave::Noise, 100.0);
    assert!(slow.windows(2).filter(|w| w[0] != w[1]).count().abs_diff(100) <= 1);
}

#[test]
fn what_cannot_be_is_an_error() {
    let nan = f64::NAN;
    for (hz, seconds) in [(nan, 1.0), (0.0, 1.0), (-440.0, 1.0), (24_001.0, 1.0), (f64::INFINITY, 1.0)] {
        let error = Sound::tone(Tone::new(Wave::Sine, hz, seconds)).unwrap_err();
        assert_eq!(error, Error::Limit(format!("a tone has 1 to 24000 Hz, and this is {hz}")));
    }
    for seconds in [nan, 0.0, -1.0, 60.001, f64::INFINITY, 1e300] {
        assert!(matches!(Sound::tone(Tone::new(Wave::Noise, 440.0, seconds)), Err(Error::Limit(_))), "{seconds}");
    }
    assert_eq!(Sound::tone(Tone::new(Wave::Square, 24_000.0, MAX_TONE_SECONDS)).unwrap().seconds(), 60.0);
}
