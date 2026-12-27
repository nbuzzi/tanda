use super::*;
use crate::mixer::FADE;
use crate::*;

const LOOP: Play = Play { volume: 1.0, pan: 0.0, repeat: true };

#[test]
fn a_sound_is_heard_until_its_end() {
    let (mut p, mut r) = Player::without_device();
    let voice = p.play(&flat(0.5, 1000), Play::default()).unwrap();
    assert!(p.is_playing(voice) && p.playing() == 1);
    let out = r.take(2000);
    assert_eq!((out.len(), out[1000], out[1001]), (4000, 0.5, 0.5));
    assert!(out[2000..].iter().all(|s| *s == 0.0));
    assert!(!p.is_playing(voice) && p.playing() == 0);
    assert_eq!(p.stats(), Stats { frames: 2000, gaps: 0, lost: 0, working: true });
}

#[test]
fn volume_sides_and_stop() {
    let (mut p, mut r) = Player::without_device();
    let sound = flat(0.5, 100);
    let voice = p.play(&sound, Play { pan: -1.0, ..LOOP }).unwrap();
    let end = |r: &mut Remote| *r.take(1000).last_chunk::<2>().unwrap();
    assert_eq!(end(&mut r), [0.5, 0.0]);
    p.set_pan(voice, 0.5).unwrap();
    assert_eq!(end(&mut r), [0.25, 0.5]);
    p.set_pan(voice, 0.0).unwrap();
    p.set_volume(voice, 0.5).unwrap();
    assert_eq!(end(&mut r), [0.25, 0.25]);
    p.set_volume_of_all(0.5).unwrap();
    assert_eq!(end(&mut r), [0.125, 0.125]);
    p.stop(voice);
    assert!(!p.is_playing(voice));
    assert_eq!(end(&mut r), [0.0, 0.0]);
    // It is gone, and nothing that is done with it matters.
    p.set_volume(voice, 1.0).unwrap();
    p.set_pan(voice, 1.0).unwrap();
    p.stop(voice);
    p.stop(Voice(999));
    assert_eq!(end(&mut r), [0.0, 0.0]);
}

#[test]
fn one_sound_many_times_and_all_stopped() {
    let (mut p, mut r) = Player::without_device();
    let sound = flat(0.125, 100);
    for _ in 0..4 {
        p.play(&sound, LOOP).unwrap();
    }
    assert_eq!(*r.take(1000).last().unwrap(), 0.5);
    p.stop_all();
    assert_eq!(p.playing(), 0);
    let out = left(&r.take(1000));
    assert!(roughest(&out) < 1.0 / FADE as f32 && out[999] == 0.0);
}

#[test]
fn left_and_right_of_a_sound_stay_there() {
    let (mut p, mut r) = Player::without_device();
    let sound = Sound::from_samples(RATE, 2, [0.5, -0.25].repeat(1000)).unwrap();
    p.play(&sound, LOOP).unwrap();
    let out = r.take(500);
    assert_eq!((left(&out)[499], right(&out)[499]), (0.5, -0.25));
}

#[test]
fn numbers_that_cannot_be() {
    let (mut p, mut r) = Player::without_device();
    let sound = flat(0.5, 100);
    let voice = p.play(&sound, LOOP).unwrap();
    for volume in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.1, 10.1, 1e300] {
        let error = Error::Limit(format!("a volume is a number from 0 to 10, and this is {volume}"));
        assert_eq!(p.play(&sound, Play { volume, ..LOOP }), Err(error.clone()));
        assert_eq!(p.set_volume(voice, volume), Err(error.clone()));
        assert_eq!(p.set_volume_of_all(volume), Err(error));
    }
    for pan in [f64::NAN, f64::INFINITY, -1.1, 1.1] {
        let error = Error::Limit(format!("a side is a number from -1, left, to 1, right, and this is {pan}"));
        assert_eq!(p.play(&sound, Play { pan, ..LOOP }), Err(error.clone()));
        assert_eq!(p.set_pan(voice, pan), Err(error));
    }
    assert_eq!(p.playing(), 1);
    assert_eq!(*r.take(1000).last().unwrap(), 0.5);
}

#[test]
fn thousands_at_once_take_the_place_of_the_oldest() {
    let (mut p, mut r) = Player::without_device();
    let music = p.play(&flat(0.01, 100), LOOP).unwrap();
    let long = flat(0.001, 1 << 20);
    // Nobody takes samples meanwhile, as when the system is stuck.
    let voices: Vec<Voice> = (0..10_000).map(|_| p.play(&long, Play::default()).unwrap()).collect();
    assert_eq!(p.playing(), MAX_VOICES);
    assert!(p.is_playing(music) && !p.is_playing(voices[0]) && p.is_playing(*voices.last().unwrap()));
    let last = *r.take(1000).last().unwrap();
    assert!((last - 0.137).abs() < 1e-4, "{last}");
    for _ in 0..20 {
        for _ in 0..1000 {
            p.play(&long, Play::default()).unwrap();
        }
        assert!(loudest(&r.take(100)) < 0.3);
        assert_eq!(p.playing(), MAX_VOICES);
    }
}

#[test]
fn only_loops_and_no_place_is_an_error() {
    let (mut p, mut r) = Player::without_device();
    let sound = flat(0.001, 100);
    let voices: Vec<Voice> = (0..MAX_VOICES).map(|_| p.play(&sound, LOOP).unwrap()).collect();
    let error = p.play(&sound, Play::default()).unwrap_err();
    assert_eq!(error.to_string(), "128 sounds repeat at once, and there is no place for more");
    p.stop(voices[7]);
    p.play(&sound, LOOP).unwrap();
    r.take(1000);
    assert_eq!(p.playing(), MAX_VOICES);
}

#[test]
fn a_sound_that_was_stopped_before_it_began_is_not_heard() {
    let (mut p, mut r) = Player::without_device();
    let voice = p.play(&flat(1.0, 9000), LOOP).unwrap();
    p.stop(voice);
    assert!(r.take(1000).iter().all(|s| *s == 0.0));
}

#[test]
fn the_same_calls_give_the_same_samples() {
    let run = || {
        let (mut p, mut r) = Player::without_device();
        let noise = Sound::tone(Tone::new(Wave::Noise, 9000.0, 0.1)).unwrap();
        let old = Sound::from_samples(11_025, 1, (0..2000).map(|i| (i as f32 * 0.1).sin()).collect()).unwrap();
        let mut out = vec![];
        for i in 0..20 {
            p.play(if i % 2 == 0 { &noise } else { &old }, Play { pan: f64::from(i) / 20.0, ..Play::default() }).unwrap();
            out.extend(r.take(777));
        }
        out
    };
    assert_eq!(run(), run());
}

#[test]
fn the_player_can_go_first_and_the_other_end_too() {
    let (mut p, mut r) = Player::without_device();
    p.play(&flat(1.0, 9000), LOOP).unwrap();
    r.take(1000);
    drop(p);
    assert_eq!(*r.take(1000).last().unwrap(), 0.0);

    let (mut p, r) = Player::without_device();
    drop(r);
    for _ in 0..1000 {
        p.play(&flat(1.0, 10), Play::default()).unwrap();
    }
    p.stop_all();
}

/// The memory of a sound is given back once it has ended, and by the program.
#[test]
fn nothing_keeps_a_sound_that_has_ended() {
    let (mut p, mut r) = Player::without_device();
    for _ in 0..1000 {
        p.play(&flat(0.1, 100), Play::default()).unwrap();
        r.take(200);
    }
    assert!(p.kept() <= 1);
}

#[test]
fn what_cannot_be_played_is_known_before() {
    for (volume, pan, good) in [
        (0.0, -1.0, true),
        (10.0, 1.0, true),
        (10.01, 0.0, false),
        (-0.1, 0.0, false),
        (f64::NAN, 0.0, false),
        (1.0, f64::NAN, false),
        (1.0, 1.1, false),
    ] {
        assert_eq!(Play { volume, pan, repeat: false }.check().is_ok(), good, "{volume} {pan}");
    }
}
