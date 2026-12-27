//! Sound, all of it without a device. Nothing here is heard.
use super::*;
use crate::sound::{MAX_BYTES, MAX_SOUNDS};
use tanda_core::window::WAVES;

fn held(change: impl FnOnce(&mut Options)) -> Project {
    Project::with(&[], |o| {
        o.hold = true;
        change(o);
    })
}
fn call(p: &Project, name: &str, args: &[Value]) -> Result<Value, Error> {
    p.host.call(name, args, &[])
}
#[track_caller]
fn ok(p: &Project, name: &str, args: &[Value]) -> Value {
    call(p, name, args).unwrap_or_else(|e| panic!("{name}: {e}"))
}
#[track_caller]
fn fails(p: &Project, wants: &str, name: &str, args: &[Value]) {
    let e = call(p, name, args).err().unwrap_or_else(|| panic!("{name} should fail"));
    assert!(e.to_string().contains(wants) && !e.msg.contains('\n'), "{name}: {e}");
}
fn f(x: f64) -> Value {
    Value::Float(x)
}
fn tone_args(wave: &str, hz: f64, seconds: f64) -> [Value; 3] {
    [Value::str(wave), f(hz), f(seconds)]
}
fn tone(p: &Project, seconds: f64) -> Value {
    ok(p, "tone", &tone_args("square", 1000.0, seconds))
}
fn play(p: &Project, sound: &Value, volume: f64) -> Value {
    ok(p, "sound.play", &[sound.clone(), f(volume)])
}
fn play_loop(p: &Project, sound: &Value) -> Value {
    ok(p, "sound.play_loop", &[sound.clone(), f(1.0)])
}
fn plays(p: &Project, playing: &Value) -> bool {
    ok(p, "playing.is_playing", std::slice::from_ref(playing)) == Value::Bool(true)
}
fn one(value: &Value) -> &[Value] {
    std::slice::from_ref(value)
}
/// The next samples: the loudest on the left and on the right
fn heard(p: &Project, frames: usize) -> (f32, f32) {
    let samples = lock(&p.host.sounds.speaker).remote.as_mut().unwrap().take(frames);
    let most = |side: usize| samples.iter().skip(side).step_by(2).fold(0.0f32, |most, s| most.max(s.abs()));
    (most(0), most(1))
}
/// A file with 8 bits, one channel and these samples
fn wav(rate: u32, samples: &[u8]) -> Value {
    let mut out = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    out.extend(rate.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend(b"\x01\0\x08\0data");
    out.extend((samples.len() as u32).to_le_bytes());
    out.extend(samples);
    Value::Bytes(Arc::new(out))
}

#[test]
fn plays_and_changes_what_plays() {
    let p = held(|_| {});
    let sound = ok(&p, "sound", &[wav(48_000, &[255; 48_000])]);
    let a = play(&p, &sound, 0.5);
    heard(&p, 480);
    let (left, right) = heard(&p, 480);
    assert!((left - 0.5).abs() < 0.01 && left == right, "{left} {right}");
    ok(&p, "playing.volume", &[a.clone(), f(0.25)]);
    ok(&p, "playing.side", &[a.clone(), f(-1.0)]);
    heard(&p, 960);
    let (left, right) = heard(&p, 480);
    assert!((left - 0.25).abs() < 0.01 && right == 0.0, "{left} {right}");
    // The same sound again is another one, and a copy is the same.
    let b = play(&p, &sound, 1.0);
    assert!(a != b && a.clone() == a && sound.clone() == sound && sound != tone(&p, 0.1));
    ok(&p, "playing.stop", one(&a));
    assert!(!plays(&p, &a) && plays(&p, &b), "at once");
    ok(&p, "open.close", one(&b));
    assert!(!plays(&p, &b), "close() is stop()");
    heard(&p, 960);
    assert_eq!(heard(&p, 480), (0.0, 0.0));
}

#[test]
fn after_the_end_nothing_is_an_error_but_wrong_numbers() {
    let p = held(|_| {});
    let playing = play(&p, &tone(&p, 0.01), 1.0);
    heard(&p, 960);
    assert!(!plays(&p, &playing));
    for (name, args) in [("volume", vec![f(0.5)]), ("side", vec![f(1.0)]), ("stop", vec![]), ("finish", vec![])] {
        assert_eq!(ok(&p, &format!("playing.{name}"), &[one(&playing), &args].concat()), Value::Unit);
    }
    for (volume, shown) in [(-0.5, "-0.5"), (10.5, "10.5"), (f64::NAN, "NaN"), (f64::INFINITY, "inf")] {
        let wants = format!("R001 a volume is a number from 0 to 10, and this is {shown}");
        fails(&p, &wants, "playing.volume", &[playing.clone(), f(volume)]);
        fails(&p, &wants, "sound.play", &[tone(&p, 0.1), f(volume)]);
        fails(&p, &wants, "sound.play_loop", &[tone(&p, 0.1), f(volume)]);
    }
    fails(&p, "R001 a side is a number from -1, left, to 1, right, and this is 1.5", "playing.side", &[playing, f(1.5)]);
}

#[test]
fn a_test_moves_the_time_itself() {
    let p = held(|o| (o.seconds, o.window) = (None, true));
    let sound = tone(&p, 0.1);
    // `finish` waits for nobody.
    let playing = play(&p, &sound, 1.0);
    assert!(plays(&p, &playing));
    ok(&p, "playing.finish", one(&playing));
    assert!(!plays(&p, &playing));
    // 0.1 s are 6 frames, and the first one takes no time.
    let window = ok(&p, "window", &[Value::str("a"), Value::Int(1), Value::Int(1)]);
    let playing = play(&p, &sound, 1.0);
    let frames = (0..100).take_while(|_| {
        ok(&p, "window.show", one(&window));
        plays(&p, &playing)
    });
    assert!((6..=7).contains(&frames.count()));
    let playing = play(&p, &sound, 1.0);
    ok(&p, "wait", &[f(0.05)]);
    assert!(plays(&p, &playing));
    ok(&p, "wait", &[f(0.06)]);
    assert!(!plays(&p, &playing));
}

#[test]
fn one_that_repeats_has_no_end() {
    let p = held(|_| {});
    let music = play_loop(&p, &tone(&p, 0.01));
    heard(&p, 48_000);
    assert!(plays(&p, &music));
    fails(&p, "R010 this sound repeats", "playing.finish", one(&music));
    ok(&p, "playing.stop", one(&music));
    ok(&p, "playing.finish", one(&music));
}

#[test]
fn what_is_no_sound() {
    let p = held(|_| {});
    let bytes = |text: &[u8]| [Value::Bytes(Arc::new(text.to_vec()))];
    fails(&p, "R004 this is no WAV file", "sound", &bytes(b""));
    fails(&p, "R004 this is no WAV file, but Ogg: save it as WAV", "sound", &bytes(b"OggS1234"));
    fails(&p, "R004 a sound has 100 to 768000 samples a second, and this one has 5", "sound", &[wav(5, &[1])]);
    fails(&p, "R004 there is no wave \"sin\", did you mean \"sine\"?", "tone", &tone_args("sin", 440.0, 1.0));
    fails(&p, "R004 there is no wave \"ñ\"", "tone", &tone_args("ñ", 440.0, 1.0));
    for hz in [0.0, -1.0, 24_001.0, f64::NAN] {
        fails(&p, "R001 a tone has 1 to 24000 Hz", "tone", &tone_args("sine", hz, 1.0));
    }
    for seconds in [0.0, -1.0, 60.1, f64::NAN, f64::INFINITY] {
        fails(&p, "R001 a tone is longer than 0 seconds and at most 60", "tone", &tone_args("sine", 440.0, seconds));
    }
    for wave in WAVES {
        ok(&p, "tone", &tone_args(wave, 440.0, 0.01));
    }
    // An empty one ends at once, also when it should repeat.
    let empty = ok(&p, "sound", &[wav(8000, &[])]);
    let playing = play(&p, &empty, 1.0);
    ok(&p, "playing.finish", one(&playing));
}

#[test]
fn sounds_have_limits() {
    let p = held(|_| {});
    let tones: Vec<Value> = (0..MAX_SOUNDS).map(|_| tone(&p, 0.001)).collect();
    let short = tone_args("sine", 440.0, 0.001);
    fails(&p, "R009 more than 1000 sounds are in memory at once", "tone", &short);
    drop(tones);
    ok(&p, "tone", &short);

    // Seconds count together, and few samples a second make them cheap.
    let minute = [wav(100, &[128; 6000])];
    let minutes: Vec<Value> = (0..60).map(|_| ok(&p, "sound", &minute)).collect();
    fails(&p, "R009 more than 3600 s of sound are in memory", "tone", &short);
    // One that plays still has its place, also when the program has forgotten it.
    let playing = play(&p, &minutes[0], 1.0);
    drop(minutes);
    let most: Vec<Value> = (0..59).map(|_| ok(&p, "sound", &minute)).collect();
    fails(&p, "R009 more than 3600 s", "tone", &short);
    ok(&p, "playing.stop", one(&playing));
    ok(&p, "tone", &short);
    drop(most);
    fails(&p, "R009 more than 3600 s", "sound", &[wav(100, &[128; 360_001])]);
    ok(&p, "sound", &[wav(100, &[128; 360_000])]);

    // A sample of a tone has two bytes. As if others had taken all but 96 of them
    lock(&p.host.sounds.used).bytes = MAX_BYTES - 96;
    ok(&p, "tone", &short);
    fails(&p, "R009 more than 512000000 bytes of sound are in memory", "tone", &tone_args("sine", 440.0, 49.0 / 48_000.0));
    ok(&p, "tone", &short);
}

#[test]
fn many_at_once() {
    let p = held(|_| {});
    let sound = tone(&p, 1.0);
    let first = play(&p, &sound, 0.01);
    let music = play_loop(&p, &sound);
    // A game may start more than anybody can hear: the oldest goes, and music stays.
    for _ in 0..500 {
        play(&p, &sound, 0.01);
    }
    assert!(!plays(&p, &first) && plays(&p, &music));
    let loops: Vec<Value> = (0..127).map(|_| play_loop(&p, &sound)).collect();
    fails(&p, "R009 128 sounds repeat at once", "sound.play", &[sound.clone(), f(1.0)]);
    ok(&p, "playing.stop", &loops[..1]);
    play(&p, &sound, 1.0);
}

#[test]
fn only_for_who_is_allowed() {
    let play = |p: &Project| [tone(p, 0.01), f(1.0)];
    let p = Project::new(&[]);
    // Making one needs nothing.
    fails(&p, "R011 cannot play a sound: the user has not allowed it; the option --allow-sound allows it", "sound.play", &play(&p));
    let p = Project::with(&[], |o| (o.sound, o.window, o.plan) = (true, true, true));
    fails(&p, "R011 cannot play a sound: this is only a plan", "sound.play_loop", &play(&p));
    p.host.declare(&[need(Effect::Window, &[])]).unwrap();
    fails(&p, "R011 sound is not declared: the program has to begin with needs sound", "sound.play", &play(&p));
    // In a test nobody hears it, so nobody has to allow it. It says what it needs all the same.
    let p = held(|_| {});
    ok(&p, "sound.play", &play(&p));
    p.host.declare(&[]).unwrap();
    fails(&p, "R011 sound is not declared", "sound.play", &play(&p));
}

#[test]
fn the_end_of_a_run_ends_them() {
    for end in ["commit", "take_back", "stop"] {
        let p = held(|o| o.seconds = None);
        let sound = tone(&p, 0.01);
        let music = play_loop(&p, &sound);
        match end {
            "commit" => drop(p.host.commit().unwrap()),
            "take_back" => p.host.take_back().unwrap(),
            _ => p.host.stop().unwrap(),
        }
        assert!(!plays(&p, &music), "{end}");
        ok(&p, "playing.volume", &[music, f(0.5)]);
        assert!(p.host.printed().is_empty(), "a test says nothing about devices");
        if end == "stop" {
            fails(&p, "R009 stopped", "sound.play", &[sound, f(1.0)]);
        }
    }
}

#[test]
fn a_stop_and_the_time_end_a_wait() {
    // As without a device: the clock of the crate moves the sound, and nobody hears it.
    let waiting = |seconds: Option<u64>, stop: bool| {
        let p = Project::with(&[], |o| (o.sound, o.seconds) = (true, seconds));
        lock(&p.host.sounds.speaker).without_device();
        // On a busy computer a second may be over before anything plays, so it begins here.
        *p.host.end.write().unwrap() = None;
        let playing = play(&p, &ok(&p, "sound", &[wav(100, &[128; 60_000])]), 1.0);
        *p.host.end.write().unwrap() = end_of(seconds);
        std::thread::scope(|scope| {
            let run = scope.spawn(|| call(&p, "playing.finish", one(&playing)).unwrap_err().to_string());
            if stop {
                p.host.stop().unwrap();
            }
            run.join().unwrap()
        })
    };
    assert_eq!(waiting(None, true), "R009 stopped");
    assert_eq!(waiting(Some(1), false), "R009 the program took more than 1 s");
    // And its end without either
    let p = Project::with(&[], |o| o.sound = true);
    lock(&p.host.sounds.speaker).without_device();
    let playing = play(&p, &tone(&p, 0.05), 1.0);
    ok(&p, "playing.finish", one(&playing));
    assert!(!plays(&p, &playing));
}

#[test]
fn many_that_are_made_at_once_keep_the_limit() {
    let p = held(|_| {});
    // Ten minutes each, so there is room for six.
    let long = [wav(100, &[128; 60_000])];
    let made = std::thread::scope(|scope| {
        let runs: Vec<_> = (0..16).map(|_| scope.spawn(|| call(&p, "sound", &long))).collect();
        runs.into_iter().map(|run| run.join().unwrap()).collect::<Vec<_>>()
    });
    assert_eq!(made.iter().filter(|made| made.is_ok()).count(), 6);
    assert!(made.iter().filter_map(|made| made.as_ref().err()).all(|e| e.to_string().starts_with("R009 more than 3600 s")));
    drop(made);
    // What was refused, or was no sound, has taken nothing.
    fails(&p, "R004", "sound", &[Value::Bytes(Arc::new(vec![1]))]);
    fails(&p, "R001", "tone", &tone_args("sine", 440.0, 61.0));
    assert_eq!(format!("{:?}", lock(&p.host.sounds.used)), "Used { sounds: 0, bytes: 0, milliseconds: 0 }");
}
