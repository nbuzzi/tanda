//! The thread that brings samples to a device. The device says when it has room, and gets what the mixer gives. When it goes away, the
//! sounds go on by the clock and nobody hears them, until another device can be opened.
use crate::mixer::Frame;
use crate::player::Engine;
use crate::{Error, RATE};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What lies ready in the device. Longer is heard as late, shorter has gaps on a busy computer.
#[cfg_attr(test, allow(dead_code))]
pub(crate) const READY: Duration = Duration::from_millis(40);
/// At most so many samples at once
const MOST: usize = RATE as usize / 20;
/// A device that takes nothing for so long is asleep, and time goes on without it.
const ASLEEP: Duration = Duration::from_millis(500);
/// How often another device is looked for
const AGAIN: Duration = Duration::from_secs(1);
/// After a computer slept for hours, nobody wants to hear where the music would be.
const CATCH_UP: Duration = Duration::from_secs(10);

/// All of it is called by one thread. An error means that the device is gone.
pub(crate) trait Device {
    /// Waits until there is room, at most about 0.1 s, and says for how many samples.
    fn room(&mut self) -> Result<usize, Error>;
    /// Never more than there is room for
    fn write(&mut self, samples: &[Frame]) -> Result<(), Error>;
    /// How often it ran dry since the last question
    fn gaps(&mut self) -> u64;
    /// Waits until everything was heard, at most about 0.2 s.
    fn finish(&mut self);
}

pub(crate) trait Open: FnMut() -> Result<Box<dyn Device>, Error> + Send + 'static {}
impl<T: FnMut() -> Result<Box<dyn Device>, Error> + Send + 'static> Open for T {}

/// Gives the error of the first device. Those of later ones are nobody's business.
pub(crate) fn start(engine: Engine, mut open: impl Open) -> Result<JoinHandle<()>, Error> {
    let (tell, told) = mpsc::channel();
    let run = move || match open() {
        Err(error) => drop(tell.send(Err(error))),
        Ok(device) => {
            engine.shared.working.store(true, Relaxed);
            if tell.send(Ok(())).is_ok() {
                Output::new(engine, open, Some(device)).run();
            }
        }
    };
    let thread = spawn(run)?;
    told.recv().unwrap_or_else(|_| Err(Error::NoDevice("cannot play sound".into())))?;
    Ok(thread)
}

/// The same without waiting for it. The time of the sounds begins when it is known whether there is a device, so none loses its beginning.
pub(crate) fn start_soon(engine: Engine, mut open: impl Open) -> Result<JoinHandle<()>, Error> {
    spawn(move || match open() {
        Ok(device) => {
            engine.shared.working.store(true, Relaxed);
            Output::new(engine, open, Some(device)).run();
        }
        Err(error) => {
            let _ = engine.shared.trouble.set(error);
            unheard(engine);
        }
    })
}

/// Never looks for a device: the sounds only go on by the clock.
pub(crate) fn start_unheard(engine: Engine) -> Result<JoinHandle<()>, Error> {
    spawn(|| unheard(engine))
}

fn unheard(engine: Engine) {
    Output::new(engine, || Err(Error::NoDevice("no device is wanted".into())), None).run()
}

fn spawn(run: impl FnOnce() + Send + 'static) -> Result<JoinHandle<()>, Error> {
    let thread = std::thread::Builder::new().name("sound".into()).spawn(run);
    thread.map_err(|e| Error::NoDevice(format!("cannot play sound: {e}")))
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
    engine: Engine,
    open: O,
    device: Option<Box<dyn Device>>,
    samples: Vec<Frame>,
    /// Until when the time of the sounds has gone on
    heard: Instant,
    /// When a device was looked for the last time
    tried: Option<Instant>,
}

impl<O: Open> Output<O> {
    fn new(engine: Engine, open: O, device: Option<Box<dyn Device>>) -> Output<O> {
        Output { engine, open, device, samples: vec![[0.0; 2]; MOST], heard: Instant::now(), tried: None }
    }

    fn run(mut self) {
        while !self.engine.shared.leaving.load(Relaxed) || !self.engine.is_silent() {
            self.turn();
        }
        if let Some(mut device) = self.device {
            device.finish();
        }
    }

    fn turn(&mut self) {
        match self.feed() {
            Ok(true) => return,
            Ok(false) => {}
            Err(_) => {
                self.device = None;
                self.tried = None;
                self.engine.shared.working.store(false, Relaxed);
                self.engine.shared.lost.fetch_add(1, Relaxed);
            }
        }
        if self.device.is_none() {
            if self.tried.is_none_or(|t| t.elapsed() >= AGAIN) {
                self.device = (self.open)().ok();
                self.tried = Some(Instant::now());
                self.engine.shared.working.store(self.device.is_some(), Relaxed);
            } else {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        if self.device.is_none() || self.heard.elapsed() >= ASLEEP {
            self.unheard();
        }
    }

    /// Whether the device took something
    fn feed(&mut self) -> Result<bool, Error> {
        let Some(device) = &mut self.device else { return Ok(false) };
        let room = device.room()?.min(MOST);
        let shared = &self.engine.shared;
        shared.gaps.fetch_add(device.gaps(), Relaxed);
        if room == 0 {
            return Ok(false);
        }
        let samples = &mut self.samples[..room];
        self.engine.mix(samples);
        device.write(samples)?;
        self.engine.shared.frames.fetch_add(room as u64, Relaxed);
        self.heard = Instant::now();
        Ok(true)
    }

    fn unheard(&mut self) {
        let mut left = owed(&mut self.heard, Instant::now());
        while left > 0 {
            let some = left.min(MOST);
            self.engine.mix(&mut self.samples[..some]);
            left -= some;
        }
    }
}
