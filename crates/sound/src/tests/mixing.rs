use super::*;
use crate::mixer::{Frame, Limiter, Mixer, Voice, FADE};
use crate::RATE;
use std::f64::consts::TAU;

const FULL: Frame = [1.0, 1.0];

fn play(voice: &mut Voice, frames: usize) -> Vec<f32> {
    let mut out = vec![[0.0; 2]; frames];
    voice.add(&mut out);
    left(&out.into_flattened())
}

fn sine(rate: u32, hz: f64, frames: usize) -> Vec<f32> {
    (0..frames).map(|i| (i as f64 * hz / f64::from(rate) * TAU).sin() as f32 * 0.5).collect()
}

#[test]
fn a_sound_at_the_rate_of_the_device_stays_exact() {
    let samples = sine(RATE, 440.0, 4800);
    let out = play(&mut Voice::new(mono(&samples), false, FULL), 5000);
    assert_eq!(out[FADE..4800 - FADE], samples[FADE..4800 - FADE]);
    assert!(out[4800..].iter().all(|s| *s == 0.0));
}

#[test]
fn another_rate_sounds_the_same() {
    for (rate, wrong) in [(8_000, 0.001), (11_025, 0.0005), (22_050, 5e-5), (44_100, 5e-6), (96_000, 0.0), (192_000, 0.0)] {
        let frames = rate as usize / 2;
        let sound = Sound::from_samples(rate, 1, sine(rate, 440.0, frames)).unwrap();
        let mut voice = Voice::new(sound, false, FULL);
        let out = play(&mut voice, RATE as usize);
        let ideal = sine(RATE, 440.0, RATE as usize / 2);
        let worst = (FADE..ideal.len() - 2 * FADE).map(|i| (out[i] - ideal[i]).abs()).fold(0.0, f32::max);
        assert!(worst <= wrong, "{rate}: {worst}");
        // Half a second is half a second. One sample more or less is rounding.
        assert!(voice.is_over() && out[RATE as usize / 2 + 1..].iter().all(|s| *s == 0.0), "{rate}");
        assert!(out[RATE as usize / 2 - FADE..RATE as usize / 2 - FADE / 2].iter().any(|s| *s != 0.0), "{rate}");
    }
}

#[test]
fn high_pitches_get_softer_and_nothing_worse() {
    for (hz, wrong) in [(5_000.0, 0.01), (10_000.0, 0.1)] {
        let sound = Sound::from_samples(44_100, 1, sine(44_100, hz, 44_100)).unwrap();
        let (out, ideal) = (play(&mut Voice::new(sound, false, FULL), RATE as usize), sine(RATE, hz, RATE as usize));
        let worst = (FADE..ideal.len() - 2 * FADE).map(|i| (out[i] - ideal[i]).abs() / 0.5).fold(0.0, f32::max);
        assert!(worst < wrong, "{hz}: {worst}");
    }
}

#[test]
fn starting_ending_and_stopping_do_not_click() {
    let gentle = 1.5 / FADE as f32;
    let mut voice = Voice::new(flat(1.0, 5000), false, FULL);
    let whole = play(&mut voice, 6000);
    assert!(roughest(&whole) < gentle && whole[0] < gentle && loudest(&whole) == 1.0 && voice.is_over());

    let mut voice = Voice::new(flat(1.0, 50_000), false, FULL);
    let mut out = play(&mut voice, 1000);
    voice.stop();
    out.extend(play(&mut voice, 1000));
    assert!(roughest(&out) < gentle && voice.is_over());
    assert!(out[1000 + FADE + 1..].iter().all(|s| *s == 0.0));

    // Volume and side
    let mut voice = Voice::new(flat(1.0, 50_000), false, FULL);
    let mut out = play(&mut voice, 1000);
    voice.set_volume([0.25, 0.0]);
    out.extend(play(&mut voice, 1000));
    assert!(roughest(&out) < gentle && out[1999] == 0.25);
}

#[test]
fn stopping_in_the_first_fade_or_twice_is_fine() {
    let mut voice = Voice::new(flat(1.0, 50_000), true, FULL);
    let mut out = play(&mut voice, 10);
    voice.stop();
    out.extend(play(&mut voice, 50));
    voice.stop();
    voice.set_volume(FULL);
    out.extend(play(&mut voice, FADE * 2));
    assert!(voice.is_over() && roughest(&out) < 1.5 / FADE as f32 && *out.last().unwrap() == 0.0);

    // One that nobody hears ends too.
    let mut silent = Voice::new(flat(1.0, 50_000), true, [0.0; 2]);
    silent.stop();
    play(&mut silent, 1);
    assert!(silent.is_over());
}

#[test]
fn a_loop_has_no_seam() {
    // Exactly 10 waves
    for rate in [RATE, RATE / 2] {
        let samples = sine(rate, f64::from(rate) / 100.0, 1000);
        let mut voice = Voice::new(Sound::from_samples(rate, 1, samples).unwrap(), true, FULL);
        let out = play(&mut voice, 20_000);
        let ideal = sine(RATE, f64::from(rate) / 100.0, 20_000);
        assert!((FADE..20_000).all(|i| (out[i] - ideal[i]).abs() < 0.001), "{rate}");
        assert!(!voice.is_over());
    }
}

#[test]
fn very_short_sounds_are_still_heard() {
    for frames in [1, 2, 3, 10, 100] {
        let mut voice = Voice::new(flat(1.0, frames), false, FULL);
        let out = play(&mut voice, 200);
        assert!(voice.is_over() && loudest(&out) > 0.4, "{frames}: {}", loudest(&out));
        let mut voice = Voice::new(flat(1.0, frames), true, FULL);
        assert_eq!(play(&mut voice, 5000)[4999], 1.0, "{frames}");
        assert!(!voice.is_over());
    }
    for repeat in [false, true] {
        let mut nothing = Voice::new(flat(1.0, 0), repeat, FULL);
        assert!(play(&mut nothing, 10).iter().all(|s| *s == 0.0) && nothing.is_over());
    }
    // Shorter than one sample of the device
    let mut voice = Voice::new(Sound::from_samples(768_000, 1, vec![1.0; 3]).unwrap(), false, FULL);
    play(&mut voice, 10);
    assert!(voice.is_over());
    let mut voice = Voice::new(Sound::from_samples(768_000, 1, vec![0.5; 3]).unwrap(), true, FULL);
    assert_eq!(play(&mut voice, 1000)[999], 0.5);
}

#[test]
fn what_is_not_too_loud_is_only_added() {
    let mut mixer = Mixer::new(4);
    mixer.add((), Voice::new(flat(0.5, 9000), false, [1.0, 0.5]));
    mixer.add((), Voice::new(flat(-0.125, 9000), false, FULL));
    let mut out = vec![[9.0; 2]; 1000];
    mixer.mix(&mut out);
    assert_eq!(out[999], [0.375, 0.125]);
}

#[test]
fn many_loud_sounds_get_quieter_and_do_not_crackle() {
    let wave = sine(RATE, 440.0, RATE as usize);
    let mut out: Vec<Frame> = wave.iter().map(|s| [s * 40.0; 2]).collect();
    let cut: Vec<f32> = wave.iter().map(|s| (s * 40.0).clamp(-1.0, 1.0)).collect();
    Limiter::new().apply(&mut out);
    let out = left(&out.into_flattened());
    assert!(loudest(&out) <= 1.0 && loudest(&out[4800..]) > 0.95);
    // How far it is from a clean wave, next to cutting off the tops
    let far = |samples: &[f32]| (4800..samples.len()).map(|i| (samples[i] - wave[i] * 2.0).abs()).fold(0.0, f32::max);
    assert!(far(&out) < 0.02, "{}", far(&out));
    assert!(far(&cut) > 0.5);
}

#[test]
fn after_loud_sounds_it_is_as_loud_as_before() {
    let mut limiter = Limiter::new();
    limiter.apply(&mut [[30.0, 0.0]; 100]);
    let mut out = vec![[0.5; 2]; 4 * RATE as usize];
    limiter.apply(&mut out);
    assert!(out[0][0] < 0.02 && out[out.len() - 1] == [0.5; 2]);
    assert!(out.windows(2).all(|w| w[0][0] <= w[1][0]));
}

#[test]
fn a_short_loop_begins_as_softly_as_a_long_one() {
    let out = play(&mut Voice::new(flat(1.0, 10), true, FULL), 1000);
    assert!(roughest(&out) < 1.5 / FADE as f32 && out[999] == 1.0);
}

#[test]
fn a_full_mixer_drops_one_that_fades_out() {
    let mut mixer = Mixer::new(3);
    for key in 0..3 {
        assert!(mixer.add(key, Voice::new(flat(0.1, 9000), true, FULL)).is_none());
    }
    mixer.voices[1].1.stop();
    assert_eq!(mixer.add(3, Voice::new(flat(0.1, 9000), true, FULL)).unwrap().0, 1);
    assert_eq!(mixer.voices.len(), 3);
    assert_eq!(mixer.voices.capacity(), 3);
}
