//! Devices that are not there: the thread and everything around it are real.
use super::*;
use crate::mixer::Frame;
use crate::output::{owed, Device, ASLEEP};
use crate::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct World {
    /// Whether there is a device
    plugged: AtomicBool,
    /// The device takes nothing.
    asleep: AtomicBool,
    /// Its next call does not come back.
    stuck: AtomicBool,
    opened: AtomicUsize,
    finished: AtomicBool,
    heard: Mutex<Vec<Frame>>,
}

struct Fake(Arc<World>);

impl Device for Fake {
    fn room(&mut self) -> Result<usize, Error> {
        std::thread::sleep(Duration::from_millis(1));
        match self.0.plugged.load(Relaxed) {
            true if self.0.asleep.load(Relaxed) => Ok(0),
            true => Ok(48),
            false => Err(Error::Lost("pulled out".into())),
        }
    }

    fn write(&mut self, samples: &[Frame]) -> Result<(), Error> {
        while self.0.stuck.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.0.heard.lock().unwrap().extend(samples);
        Ok(())
    }

    fn gaps(&mut self) -> u64 {
        0
    }

    fn finish(&mut self) {
        self.0.finished.store(true, Relaxed);
    }
}

/// As if a device could never be slow, so that a busy computer changes nothing in a test
const LONG: Duration = Duration::from_secs(600);

fn player() -> (Player, Arc<World>) {
    player_with(LONG)
}

fn player_with(patience: Duration) -> (Player, Arc<World>) {
    let world = Arc::new(World::default());
    world.plugged.store(true, Relaxed);
    let theirs = world.clone();
    let open = move || {
        theirs.opened.fetch_add(1, Relaxed);
        match theirs.plugged.load(Relaxed) {
            true => Ok(Box::new(Fake(theirs.clone())) as Box<dyn Device>),
            false => Err(Error::NoDevice("nothing there".into())),
        }
    };
    (Player::on(open, patience).unwrap(), world)
}

/// Waits for a state and not for a time. A minute is only so that a mistake does not hang.
fn until(what: &str, is: impl Fn() -> bool) {
    let start = Instant::now();
    while !is() {
        assert!(start.elapsed() < Duration::from_secs(60), "never: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_busy_program_makes_no_gap() {
    let (mut p, world) = player();
    p.play(&flat(0.5, 100), Play { repeat: true, ..Play::default() }).unwrap();
    until("heard", || world.heard.lock().unwrap().last().is_some_and(|f| f[0] == 0.5));
    // The program does nothing for a while, in the worst place that there is: while it starts a sound.
    let held = p.hold();
    let before = world.heard.lock().unwrap().len();
    until("goes on", || world.heard.lock().unwrap().len() > before + 5000);
    assert!(world.heard.lock().unwrap()[before..].iter().all(|f| *f == [0.5; 2]));
    drop(held);
}

#[test]
fn the_end_fades_out() {
    let (mut p, world) = player();
    p.play(&flat(1.0, 100), Play { repeat: true, ..Play::default() }).unwrap();
    until("heard", || world.heard.lock().unwrap().last().is_some_and(|f| f[0] == 1.0));
    drop(p);
    let heard = world.heard.lock().unwrap().concat();
    assert!(world.finished.load(Relaxed) && *heard.last().unwrap() == 0.0);
    assert!(roughest(&left(&heard)) < 0.01);
}

#[test]
fn a_device_that_goes_away_is_no_error() {
    let (mut p, world) = player();
    let long = p.play(&flat(0.5, 100), Play { repeat: true, ..Play::default() }).unwrap();
    until("heard", || !world.heard.lock().unwrap().is_empty());
    world.plugged.store(false, Relaxed);
    until("lost", || !p.stats().working);
    assert_eq!(p.stats().lost, 1);
    // Time goes on: what is started now ends as if somebody heard it.
    let short = p.play(&flat(0.5, 4800), Play::default()).unwrap();
    until("ends unheard", || !p.is_playing(short));
    assert!(p.is_playing(long));
    until("tries again", || world.opened.load(Relaxed) >= 3);

    let before = world.heard.lock().unwrap().len();
    world.plugged.store(true, Relaxed);
    until("back", || p.stats().working);
    until("heard again", || world.heard.lock().unwrap().len() > before + 1000);
    assert_eq!(*world.heard.lock().unwrap().last().unwrap(), [0.5; 2]);
    assert_eq!(p.stats().lost, 1);
}

#[test]
fn the_end_without_a_device() {
    let (mut p, world) = player();
    p.play(&flat(0.5, 100), Play { repeat: true, ..Play::default() }).unwrap();
    world.plugged.store(false, Relaxed);
    until("lost", || !p.stats().working);
    drop(p);
    assert!(!world.finished.load(Relaxed));
    // The thread is gone, and with it everything that it knew.
    assert_eq!(Arc::strong_count(&world), 1);
}

#[test]
fn time_goes_on_while_the_device_sleeps() {
    let (mut p, world) = player_with(ASLEEP);
    world.asleep.store(true, Relaxed);
    let voice = p.play(&flat(0.5, 4800), Play::default()).unwrap();
    until("ends", || !p.is_playing(voice));
    assert_eq!(p.stats().lost, 0);
}

#[test]
fn no_device_is_an_error_at_the_start() {
    let error = Player::on(|| Err(Error::NoDevice("nothing there".into())), LONG).err();
    assert_eq!(error, Some(Error::NoDevice("nothing there".into())));
}

#[test]
fn a_player_that_nobody_hears_ends_its_sounds() {
    let mut p = Player::unheard().unwrap();
    let music = p.play(&flat(0.5, 100), Play { repeat: true, ..Play::default() }).unwrap();
    let short = p.play(&flat(0.5, 4800), Play::default()).unwrap();
    until("ends", || !p.is_playing(short));
    // Also one that begins later
    let short = p.play(&flat(0.5, 480), Play::default()).unwrap();
    until("ends", || !p.is_playing(short));
    assert!(p.is_playing(music));
    assert_eq!(p.stats(), Stats { frames: 0, gaps: 0, lost: 0, working: false });
    // The end does not wait for sounds that repeat.
    drop(p);
}

#[test]
fn the_clock_loses_and_adds_nothing() {
    let start = Instant::now();
    let (mut heard, mut now, mut sum) = (start, start, 0);
    // Turns of different length, some shorter than a sample, 10 s in all
    let mut i = 0;
    while now < start + Duration::from_secs(10) {
        now = (now + Duration::from_nanos([3, 7_000, 10_000_001, 333_333][i % 4])).min(start + Duration::from_secs(10));
        sum += owed(&mut heard, now);
        assert!(heard <= now);
        i += 1;
    }
    assert!((479_999..=480_000).contains(&sum), "{sum}");
    assert_eq!(owed(&mut heard, start), 0);
    // After a long sleep of the computer only 10 s are caught up, and only once.
    now += Duration::from_secs(36_000);
    assert_eq!(owed(&mut heard, now), 480_000);
    assert_eq!(owed(&mut heard, now), 0);
}

#[test]
fn a_program_does_not_wait_for_a_slow_device() {
    let world = Arc::new(World::default());
    world.plugged.store(true, Relaxed);
    let (theirs, (ready, wait)) = (world.clone(), std::sync::mpsc::channel::<()>());
    let open = move || {
        let _ = wait.recv();
        Ok(Box::new(Fake(theirs.clone())) as Box<dyn Device>)
    };
    let mut p = Player::soon_on(open, LONG).unwrap();
    // The device is not there, and the program has gone on. What waits has not begun, and can be stopped.
    let short = p.play(&flat(0.5, 4800), Play::default()).unwrap();
    let gone = p.play(&flat(0.25, 4800), Play::default()).unwrap();
    p.stop(gone);
    assert!(p.is_playing(short) && !p.is_playing(gone) && !p.stats().working);
    ready.send(()).unwrap();
    until("heard to its end", || !p.is_playing(short));
    assert_eq!(p.close(), None);
    let heard = world.heard.lock().unwrap();
    // All but the edges, and nothing of the other one
    assert!(heard.iter().filter(|f| **f == [0.5; 2]).count() > 4000 && heard.iter().all(|f| f[0] <= 0.5));
}

#[test]
fn without_a_device_the_end_says_why() {
    let nothing = || Error::NoDevice("nothing there".into());
    let mut p = Player::soon_on(move || Err(nothing()), LONG).unwrap();
    let short = p.play(&flat(0.5, 480), Play::default()).unwrap();
    until("ends unheard", || !p.is_playing(short));
    assert_eq!(p.close(), Some(nothing()));
    // Also when it ends at once
    assert_eq!(Player::soon_on(move || Err(nothing()), LONG).unwrap().close(), Some(nothing()));
}

#[test]
fn a_system_that_never_answers_holds_nobody() {
    let world = Arc::new(World::default());
    world.plugged.store(true, Relaxed);
    let (theirs, (ready, wait)) = (world.clone(), std::sync::mpsc::channel::<()>());
    let open = move || {
        let _ = wait.recv();
        Ok(Box::new(Fake(theirs.clone())) as Box<dyn Device>)
    };
    let mut p = Player::soon_on(open, Duration::from_millis(1)).unwrap();
    for _ in 0..6 {
        let short = p.play(&flat(0.5, 480), Play::default()).unwrap();
        until("ends unheard", || !p.is_playing(short));
    }
    // When it answers at last, what still plays is heard.
    let music = p.play(&flat(0.5, 100), Play { repeat: true, ..Play::default() }).unwrap();
    ready.send(()).unwrap();
    until("heard", || !world.heard.lock().unwrap().is_empty());
    assert!(p.is_playing(music));
    assert_eq!(p.close(), None);

    let (_ready, wait) = std::sync::mpsc::channel::<()>();
    let open = move || Err(Error::NoDevice(wait.recv().unwrap_err().to_string()));
    let p = Player::soon_on(open, LONG).unwrap();
    assert_eq!(p.close(), Some(Error::NoDevice("the system for sound does not answer".into())));
}

#[test]
fn a_device_that_never_comes_back_holds_nobody() {
    let (mut p, world) = player_with(Duration::from_millis(1));
    until("works", || p.stats().frames > 0);
    world.stuck.store(true, Relaxed);
    let short = p.play(&flat(0.5, 4800), Play::default()).unwrap();
    until("ends unheard", || !p.is_playing(short));
    // It comes to an end while the device does not.
    drop(p);
    assert!(!world.finished.load(Relaxed));
    world.stuck.store(false, Relaxed);
}

#[test]
fn the_end_is_a_matter_of_the_clock() {
    // Each look takes as long as on a very busy computer. 500 of them, which were counted before, are 25 s.
    let start = Instant::now();
    let slow = || {
        std::thread::sleep(Duration::from_millis(50));
        false
    };
    assert!(!crate::player::until(start + Duration::from_millis(200), slow));
    assert!(start.elapsed() < Duration::from_secs(20));
    assert!(crate::player::until(start, || true), "what has happened counts, also when it is late");
}
