//! Sound to listen to: a short tune, a shot from left to right, and an explosion. With the path of a WAV file it plays that.
//!
//! `--check` plays quietly for two seconds, ends by itself, checks what a program can check without ears, and prints one line for each
//! check. It ends with an error when one of them fails. For a computer with sound:
//!
//! ```sh
//! cargo run -p tanda-sound --example beep -- --check
//! ```
use std::process::ExitCode;
use std::time::{Duration, Instant};
use tanda_sound::{Error, Play, Player, Sound, Tone, Voice, Wave, RATE};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.as_slice() {
        [] => tune(),
        [check] if check == "--check" => self::check(),
        [path] if !path.starts_with('-') => file(path),
        _ => {
            eprintln!("usage: beep [--check | FILE.wav]");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn wait(seconds: f64) {
    std::thread::sleep(Duration::from_secs_f64(seconds));
}

fn listen(player: &Player, voice: Voice) {
    while player.is_playing(voice) {
        wait(0.01);
    }
}

fn file(path: &str) -> Result<bool, Error> {
    let bytes = std::fs::read(path).map_err(|e| Error::Format(format!("{path}: {e}")))?;
    let sound = Sound::from_wav(&bytes)?;
    println!("{} channels, {} samples a second, {:.2} s", sound.channels(), sound.rate(), sound.seconds());
    let mut player = Player::open()?;
    let voice = player.play(&sound, Play::default())?;
    listen(&player, voice);
    Ok(true)
}

fn tune() -> Result<bool, Error> {
    let mut player = Player::open()?;
    let quiet = Play { volume: 0.3, ..Play::default() };
    let hum = Sound::tone(Tone { falling: false, ..Tone::new(Wave::Sine, 110.0, 1.0) })?;
    let hum = player.play(&hum, Play { repeat: true, ..quiet })?;
    for hz in [262.0, 330.0, 392.0, 523.0] {
        player.play(&Sound::tone(Tone::new(Wave::Square, hz, 0.6))?, quiet)?;
        wait(0.2);
    }
    player.stop(hum);
    let shot = player.play(&Sound::tone(Tone::new(Wave::Square, 880.0, 1.0))?, Play { pan: -1.0, ..quiet })?;
    for i in 0..50 {
        player.set_pan(shot, f64::from(i) / 25.0 - 1.0)?;
        wait(0.02);
    }
    let explosion = player.play(&Sound::tone(Tone::new(Wave::Noise, 2000.0, 1.5))?, quiet)?;
    listen(&player, explosion);
    Ok(true)
}

fn check() -> Result<bool, Error> {
    let start = Instant::now();
    let mut player = Player::open()?;
    let opened = start.elapsed().as_secs_f64();
    let quiet = Play { volume: 0.05, ..Play::default() };
    let hum = Sound::tone(Tone { falling: false, ..Tone::new(Wave::Sine, 220.0, 1.0) })?;
    let beep = Sound::tone(Tone::new(Wave::Sine, 660.0, 0.15))?;
    // Another rate than the device has
    let old = Sound::from_samples(22_050, 1, (0..4410).map(|i| (f64::from(i) * 0.25).sin() as f32).collect())?;
    let music = player.play(&hum, Play { repeat: true, ..quiet })?;

    // The first moments fill the buffer of the device.
    wait(0.3);
    let (before, start) = (player.stats(), Instant::now());
    let first = player.play(&beep, quiet)?;
    let mut count = 1;
    while start.elapsed() < Duration::from_millis(900) {
        player.play(if count % 2 == 0 { &beep } else { &old }, Play { pan: f64::from(count % 3 - 1), ..quiet })?;
        count += 1;
        wait(0.1);
    }
    // The program is busy, and looks at nothing.
    while start.elapsed() < Duration::from_millis(1700) {
        std::hint::spin_loop();
    }
    let (after, took) = (player.stats(), start.elapsed().as_secs_f64());

    let rate = (after.frames - before.frames) as f64 / took;
    let (ended, repeats) = (!player.is_playing(first), player.is_playing(music));
    player.stop(music);
    wait(0.2);
    let (stopped, end) = (player.playing() == 0, player.stats());
    let closing = Instant::now();
    drop(player);
    let closed = closing.elapsed().as_secs_f64();
    let checks = [
        (format!("the device was open after {opened:.2} s"), opened < 5.0),
        (format!("it took {rate:.0} samples a second, and {RATE} is right"), (rate / f64::from(RATE) - 1.0).abs() < 0.05),
        (format!("{} gaps were counted, {} of them at the start", end.gaps, before.gaps), end.gaps == 0),
        ("the device was there all the time".into(), end.working && end.lost == 0),
        (format!("{count} short sounds were started, and the first has ended"), ended),
        ("the one that repeats played until it was stopped".into(), repeats && stopped),
        (format!("the end took {closed:.2} s"), closed < 0.5),
        ("a second player can be opened after the first one".into(), {
            let mut second = Player::open()?;
            let voice = second.play(&beep, quiet)?;
            wait(0.5);
            !second.is_playing(voice) && second.stats().frames > 0
        }),
    ];
    checks.iter().for_each(|(what, good)| println!("{} {what}", if *good { "ok    " } else { "FAILED" }));
    Ok(checks.iter().all(|(_, good)| *good))
}
