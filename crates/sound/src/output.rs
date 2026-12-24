//! Two threads. One brings samples to a device: the device says when it has room, and gets what the mixer gives. No call of a system for
//! sound is sure to come back, so nothing else happens in that thread. The other one looks at the clock. When there is no device, or it
//! takes nothing for a while, whatever it waits for, the sounds go on by the clock and nobody hears them, until a device takes some.
use crate::mixer::Frame;
use crate::player::{Engine, Shared};
use crate::{Error, RATE};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What lies ready in the device. Longer is heard as late, shorter has gaps on a busy computer.
#[cfg_attr(test, allow(dead_code))]
pub(crate) const READY: Duration = Duration::from_millis(40);
/// At most so many samples at once
const MOST: usize = RATE as usize / 20;
/// A device that takes nothing for so long is asleep, or was not found yet, and time goes on without it.
pub(crate) const ASLEEP: Duration = Duration::from_millis(500);
/// How often another device is looked for
const AGAIN: Duration = Duration::from_secs(1);
/// How often the clock is looked at
const TICK: Duration = Duration::from_millis(10);
/// After a computer slept for hours, nobody wants to hear where the music would be.
const CATCH_UP: Duration = Duration::from_secs(10);

/// All of it is called by one thread. An error means that the device is gone.
pub(crate) trait Device {
    /// Waits until there is room, about 0.1 s when all is well, and says for how many samples.
    fn room(&mut self) -> Result<usize, Error>;
    /// Never more than there is room for
    fn write(&mut self, samples: &[Frame]) -> Result<(), Error>;
    /// How often it ran dry since the last question
    fn gaps(&mut self) -> u64;
    /// Waits until everything was heard, about 0.2 s when all is well.
    fn finish(&mut self);
}

pub(crate) trait Open: FnMut() -> Result<Box<dyn Device>, Error> + Send + 'static {}
impl<T: FnMut() -> Result<Box<dyn Device>, Error> + Send + 'static> Open for T {}

/// What the two threads share
struct Line {
    shared: Arc<Shared>,
    /// Never locked while a device is asked for something
    engine: Mutex<Engine>,
    begin: Instant,
    /// When a device took something for the last time, in nanoseconds since `begin`
    moved: AtomicU64,
    /// There is no device, so nobody has to wait whether it takes something.
    absent: AtomicBool,
    /// How long that is waited for
    patience: Duration,
}

impl Line {
    fn new(engine: Engine, patience: Duration, absent: bool) -> Arc<Line> {
        let (shared, begin) = (engine.shared.clone(), Instant::now());
        Arc::new(Line { shared, engine: Mutex::new(engine), begin, moved: AtomicU64::new(0), absent: absent.into(), patience })
    }

    fn engine(&self) -> MutexGuard<'_, Engine> {
        self.engine.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn moves(&self) {
        self.moved.store(self.begin.elapsed().as_nanos() as u64, Release);
    }

    fn has(&self, device: bool) {
        self.shared.working.store(device, Relaxed);
        if device {
            self.moves();
        }
        self.absent.store(!device, Release);
    }

    /// All sounds have faded out at the end.
    fn is_done(&self) -> bool {
        self.shared.leaving.load(Relaxed) && self.engine().is_silent()
    }
}

/// Gives the error of the first device. Those of later ones are nobody's business.
pub(crate) fn start(engine: Engine, mut open: impl Open, patience: Duration) -> Result<Vec<JoinHandle<()>>, Error> {
    let line = Line::new(engine, patience, false);
    let (tell, told) = mpsc::channel();
    let theirs = line.clone();
    let device = spawn(move || match open() {
        Err(error) => drop(tell.send(Err(error))),
        Ok(device) => {
            theirs.has(true);
            if tell.send(Ok(())).is_ok() {
                Output::new(theirs, open, device).run();
            }
        }
    })?;
    told.recv().unwrap_or_else(|_| Err(Error::NoDevice("cannot play sound".into())))?;
    Ok(vec![device, spawn(move || by_the_clock(&line))?])
}

/// The same without waiting for it. The time of the sounds begins when it is known whether there is a device, so none loses its beginning,
/// and after `patience` without it.
pub(crate) fn start_soon(engine: Engine, mut open: impl Open, patience: Duration) -> Result<Vec<JoinHandle<()>>, Error> {
    let line = Line::new(engine, patience, false);
    line.shared.asked.store(true, Relaxed);
    let theirs = line.clone();
    let clock = spawn(move || by_the_clock(&theirs))?;
    let device = spawn(move || {
        let opened = open();
        // The time begins now.
        line.moves();
        match opened {
            Ok(device) => {
                line.has(true);
                line.shared.asked.store(false, Release);
                Output::new(line, open, device).run();
            }
            Err(error) => {
                let _ = line.shared.trouble.set(error);
                line.has(false);
                line.shared.asked.store(false, Release);
            }
        }
    })?;
    Ok(vec![device, clock])
}

/// Never looks for a device: the sounds only go on by the clock.
pub(crate) fn start_unheard(engine: Engine) -> Result<Vec<JoinHandle<()>>, Error> {
    let line = Line::new(engine, Duration::ZERO, true);
    Ok(vec![spawn(move || by_the_clock(&line))?])
}

fn spawn(run: impl FnOnce() + Send + 'static) -> Result<JoinHandle<()>, Error> {
    let thread = std::thread::Builder::new().name("sound".into()).spawn(run);
    thread.map_err(|e| Error::NoDevice(format!("cannot play sound: {e}")))
}

/// Lets the time of the sounds go on while no device does.
fn by_the_clock(line: &Line) {
    let mut samples = vec![[0.0; 2]; MOST];
    // Until when it has gone on here
    let mut heard = None;
    while !line.is_done() {
        std::thread::sleep(TICK);
        let opening = line.shared.asked.load(Acquire);
        let absent = line.absent.load(Acquire);
        let moved = line.begin + Duration::from_nanos(line.moved.load(Acquire));
        if !absent && moved.elapsed() < line.patience {
            heard = None;
            line.shared.hangs.store(false, Relaxed);
            continue;
        }
        line.shared.hangs.store(!absent, Relaxed);
        // The first device did not come: what waits for it begins now.
        let heard = heard.get_or_insert_with(|| if opening { Instant::now() } else { moved });
        let mut left = owed(heard, Instant::now());
        while left > 0 {
            let some = left.min(MOST);
            line.engine().mix(&mut samples[..some]);
            left -= some;
        }
    }
}

/// How many samples the time since `heard` is, at most those of `CATCH_UP`. `heard` goes on by exactly these, so that nothing is lost
/// between two calls.
pub(crate) fn owed(heard: &mut Instant, now: Instant) -> usize {
    let late = now.saturating_duration_since(*heard);
    if late > CATCH_UP {
        *heard += late - CATCH_UP;
    }
    let frames = late.min(CATCH_UP).as_nanos() as u64 * u64::from(RATE) / 1_000_000_000;
    // Rounded up, or the same sample could be owed twice
    *heard += Duration::from_nanos((frames * 1_000_000_000).div_ceil(RATE.into()));
    frames as usize
}

struct Output<O> {
    line: Arc<Line>,
    open: O,
    device: Option<Box<dyn Device>>,
    samples: Vec<Frame>,
    /// When a device was looked for the last time
    tried: Option<Instant>,
}

impl<O: Open> Output<O> {
    fn new(line: Arc<Line>, open: O, device: Box<dyn Device>) -> Output<O> {
        Output { line, open, device: Some(device), samples: vec![[0.0; 2]; MOST], tried: None }
    }

    fn run(mut self) {
        while !self.line.is_done() {
            self.turn();
            // At the end nobody needs another one.
            if self.device.is_none() && self.line.shared.leaving.load(Relaxed) {
                return;
            }
        }
        if let Some(mut device) = self.device {
            device.finish();
        }
    }

    fn turn(&mut self) {
        if self.feed().is_err() {
            self.device = None;
            self.tried = None;
            self.line.has(false);
            self.line.shared.lost.fetch_add(1, Relaxed);
        }
        if self.device.is_some() || self.line.shared.leaving.load(Relaxed) {
            return;
        }
        if self.tried.is_none_or(|t| t.elapsed() >= AGAIN) {
            self.device = (self.open)().ok();
            self.tried = Some(Instant::now());
            if self.device.is_some() {
                self.line.has(true);
            }
        } else {
            std::thread::sleep(TICK);
        }
    }

    fn feed(&mut self) -> Result<(), Error> {
        let Some(device) = &mut self.device else { return Ok(()) };
        let room = device.room()?.min(MOST);
        let shared = &self.line.shared;
        shared.gaps.fetch_add(device.gaps(), Relaxed);
        if room == 0 {
            return Ok(());
        }
        let samples = &mut self.samples[..room];
        self.line.engine().mix(samples);
        device.write(samples)?;
        shared.frames.fetch_add(room as u64, Relaxed);
        self.line.moves();
        Ok(())
    }
}
