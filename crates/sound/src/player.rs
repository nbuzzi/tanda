//! The end of the program: starts sounds, changes and stops them. It shares three things with the thread that mixes: the sounds that wait
//! to begin, a few numbers for each sound, and numbers for all. The program only ever holds the lock for the time of a push, and the other
//! side does not wait for it: a sound whose turn does not come begins 10 ms later.
use crate::mixer::{Frame, Mixer, Voice as Playing};
use crate::output::ASLEEP;
use crate::{Error, Sound};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, TryLockError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Sounds at the same time. One more takes the place of the oldest that does not repeat.
pub const MAX_VOICES: usize = 128;
pub const MAX_VOLUME: f64 = 10.0;
/// So many samples are mixed at once: 10 ms. A change is heard at the next piece.
const PIECE: usize = crate::RATE as usize / 100;

/// The end of a player waits so long at most for a system that does not answer. A busy computer adds to it, and a second is promised.
const END: Duration = Duration::from_millis(500);

/// How a sound is played
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Play {
    /// 1 is as it was recorded, at most `MAX_VOLUME`
    pub volume: f64,
    /// -1 is only left, 1 only right. In the middle both sides are as they were recorded.
    pub pan: f64,
    /// Again and again until it is stopped
    pub repeat: bool,
}

impl Default for Play {
    fn default() -> Play {
        Play { volume: 1.0, pan: 0.0, repeat: false }
    }
}

impl Play {
    /// Is it possible? `play` looks too, and for a sound that has ended this is the only one who does.
    pub fn check(&self) -> Result<(), Error> {
        volume_from(self.volume)?;
        pan_from(self.pan).map(drop)
    }
}

/// A sound that was started. When it has ended, everything that is done with it does nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Voice(pub u64);

/// What the device did until now
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stats {
    /// Samples of one channel that the device took
    pub frames: u64,
    /// How often it had nothing to play, because this program came too late
    pub gaps: u64,
    /// How often a device went away
    pub lost: u64,
    /// Whether there is a device now
    pub working: bool,
}

/// A number that two threads share
#[derive(Default)]
struct Number(AtomicU32);

impl Number {
    fn new(value: f64) -> Number {
        Number(AtomicU32::new((value as f32).to_bits()))
    }

    fn set(&self, value: f64) {
        self.0.store((value as f32).to_bits(), Relaxed);
    }

    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }
}

struct Controls {
    volume: Number,
    pan: Number,
    stop: AtomicBool,
    /// The mixer has let go of the sound.
    over: AtomicBool,
}

impl Controls {
    fn volume(&self, all: f32) -> Frame {
        let (volume, pan) = (self.volume.get() * all, self.pan.get());
        [volume * (1.0 - pan).min(1.0), volume * (1.0 + pan).min(1.0)]
    }
}

struct Waiting {
    sound: Sound,
    repeat: bool,
    controls: Arc<Controls>,
}

pub(crate) struct Shared {
    waiting: Mutex<Vec<Waiting>>,
    volume: Number,
    pub leaving: AtomicBool,
    pub frames: AtomicU64,
    pub gaps: AtomicU64,
    pub lost: AtomicU64,
    pub working: AtomicBool,
    /// Whether the system has not said yet if there is a device, for a player that does not wait for it
    pub asked: AtomicBool,
    /// There is a device, or somebody looks for it, and nothing has come of it for a while. The sounds go on by the clock.
    pub hangs: AtomicBool,
    /// Why there was no device from the start, for a player that did not wait for one
    pub trouble: OnceLock<Error>,
}

/// The side that mixes. It never waits for the program, and allocates nothing.
pub(crate) struct Engine {
    pub shared: Arc<Shared>,
    mixer: Mixer<Arc<Controls>>,
}

/// Lets go of the sound first: whoever sees `over` holds the last copy, so the memory is given back there and not in this thread.
fn end((controls, voice): (Arc<Controls>, Playing)) {
    drop(voice);
    controls.over.store(true, Release);
}

impl Engine {
    pub fn mix(&mut self, out: &mut [Frame]) {
        out.chunks_mut(PIECE).for_each(|piece| self.piece(piece));
    }

    fn piece(&mut self, out: &mut [Frame]) {
        let all = self.shared.volume.get();
        let waiting = match self.shared.waiting.try_lock() {
            Ok(waiting) => Some(waiting),
            Err(TryLockError::Poisoned(waiting)) => Some(waiting.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        if let Some(mut waiting) = waiting {
            for Waiting { sound, repeat, controls } in waiting.drain(..) {
                let voice = Playing::new(sound, repeat, controls.volume(all));
                if let Some(gone) = self.mixer.add(controls, voice) {
                    end(gone);
                }
            }
        }
        let leaving = self.shared.leaving.load(Relaxed);
        for (controls, voice) in &mut self.mixer.voices {
            if leaving || controls.stop.load(Relaxed) {
                voice.stop();
            } else {
                voice.set_volume(controls.volume(all));
            }
        }
        self.mixer.mix(out);
        let mut i = 0;
        while let Some((_, voice)) = self.mixer.voices.get(i) {
            if voice.is_over() {
                end(self.mixer.voices.swap_remove(i));
            } else {
                i += 1;
            }
        }
    }

    pub fn is_silent(&self) -> bool {
        self.mixer.voices.is_empty()
    }
}

struct Started {
    id: u64,
    /// Only so that the last copy is not dropped by the thread that mixes
    _sound: Sound,
    repeat: bool,
    controls: Arc<Controls>,
}

impl Started {
    fn plays(&self) -> bool {
        !self.controls.stop.load(Relaxed) && !self.controls.over.load(Acquire)
    }
}

pub struct Player {
    shared: Arc<Shared>,
    started: Vec<Started>,
    last: u64,
    threads: Vec<JoinHandle<()>>,
}

fn volume_from(volume: f64) -> Result<f64, Error> {
    // Written so that NaN is refused
    match (0.0..=MAX_VOLUME).contains(&volume) {
        true => Ok(volume),
        false => Err(Error::Limit(format!("a volume is a number from 0 to {MAX_VOLUME}, and this is {volume}"))),
    }
}

fn pan_from(pan: f64) -> Result<f64, Error> {
    match (-1.0..=1.0).contains(&pan) {
        true => Ok(pan),
        false => Err(Error::Limit(format!("a side is a number from -1, left, to 1, right, and this is {pan}"))),
    }
}

impl Player {
    /// Opens the device that the user has chosen for sound. The error says what is missing when there is none.
    ///
    /// When the device goes away later, that is no error: the sounds go on unheard, and are heard again on the next device.
    pub fn open() -> Result<Player, Error> {
        let (player, engine) = Player::new();
        player.with(open_system(engine))
    }

    /// The same for a program that cannot wait, because a system may take seconds to say whether it has sound. Sounds that are started
    /// before the device is there begin with it, or after half a second without it. Until there is one, and when there is none, they go on by
    /// the clock as with `unheard`, and `close` says why.
    pub fn start() -> Result<Player, Error> {
        let (player, engine) = Player::new();
        player.with(start_system(engine))
    }

    /// Ends it as dropping it does. The error is there when nobody heard anything because `start` found no device, or no answer.
    pub fn close(self) -> Option<Error> {
        let shared = self.shared.clone();
        drop(self);
        // First whether it was still asked for: when it was not, its error is there.
        let silent = shared.asked.load(Acquire).then(|| Error::NoDevice("the system for sound does not answer".into()));
        shared.trouble.get().cloned().or(silent)
    }

    /// A player that nobody hears, for a computer without sound. Its sounds go on by the clock and end when they would have ended. It
    /// never looks for a device, and `Stats::working` is false. It is an error only where a program can have no second thread.
    pub fn unheard() -> Result<Player, Error> {
        let (player, engine) = Player::new();
        player.with(crate::output::start_unheard(engine))
    }

    /// The sound goes to a device of the test
    #[cfg(test)]
    pub(crate) fn on(open: impl crate::output::Open, patience: Duration) -> Result<Player, Error> {
        let (player, engine) = Player::new();
        player.with(crate::output::start(engine, open, patience))
    }

    #[cfg(test)]
    pub(crate) fn soon_on(open: impl crate::output::Open, patience: Duration) -> Result<Player, Error> {
        let (player, engine) = Player::new();
        player.with(crate::output::start_soon(engine, open, patience))
    }

    fn with(mut self, threads: Result<Vec<JoinHandle<()>>, Error>) -> Result<Player, Error> {
        self.threads = threads?;
        Ok(self)
    }

    /// A player that nobody hears. The other one gives the samples, and time goes on only when it is asked: for tests, also of programs.
    pub fn without_device() -> (Player, Remote) {
        let (player, engine) = Player::new();
        engine.shared.working.store(true, Relaxed);
        (player, Remote(engine))
    }

    pub(crate) fn new() -> (Player, Engine) {
        let shared = Arc::new(Shared {
            waiting: Mutex::default(),
            volume: Number::new(1.0),
            leaving: AtomicBool::new(false),
            frames: AtomicU64::new(0),
            gaps: AtomicU64::new(0),
            lost: AtomicU64::new(0),
            working: AtomicBool::new(false),
            asked: AtomicBool::new(false),
            hangs: AtomicBool::new(false),
            trouble: OnceLock::new(),
        });
        // Twice as many, for those that fade out while others begin
        let engine = Engine { shared: shared.clone(), mixer: Mixer::new(2 * MAX_VOICES) };
        (Player { shared, started: vec![], last: 0, threads: vec![] }, engine)
    }

    /// Starts a sound. It does not wait for anything. The same sound can play many times at once.
    ///
    /// When `MAX_VOICES` play already, the oldest that does not repeat is stopped. It is an error when all of them repeat.
    pub fn play(&mut self, sound: &Sound, how: Play) -> Result<Voice, Error> {
        let (volume, pan) = (volume_from(how.volume)?, pan_from(how.pan)?);
        self.started.retain(|s| !s.controls.over.load(Acquire));
        if self.started.iter().filter(|s| s.plays()).count() >= MAX_VOICES {
            let oldest = self.started.iter().find(|s| !s.repeat && s.plays());
            let oldest =
                oldest.ok_or_else(|| Error::Limit(format!("{MAX_VOICES} sounds repeat at once, and there is no place for more")))?;
            oldest.controls.stop.store(true, Relaxed);
        }
        let controls = Arc::new(Controls { volume: Number::new(volume), pan: Number::new(pan), stop: false.into(), over: false.into() });
        let mut waiting = self.shared.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        // Those that were stopped before they began. So the list stays short, also when nobody takes from it.
        waiting.retain(|w| {
            let stopped = w.controls.stop.load(Relaxed);
            w.controls.over.fetch_or(stopped, Release);
            !stopped
        });
        waiting.push(Waiting { sound: sound.clone(), repeat: how.repeat, controls: controls.clone() });
        drop(waiting);
        self.last += 1;
        self.started.push(Started { id: self.last, _sound: sound.clone(), repeat: how.repeat, controls });
        Ok(Voice(self.last))
    }

    fn find(&self, voice: Voice) -> Option<&Started> {
        self.started.iter().find(|s| s.id == voice.0 && s.plays())
    }

    /// Until it has ended or was stopped. A sound that repeats never ends by itself.
    pub fn is_playing(&self, voice: Voice) -> bool {
        self.find(voice).is_some()
    }

    /// How many sounds play now
    pub fn playing(&self) -> usize {
        self.started.iter().filter(|s| s.plays()).count()
    }

    pub fn set_volume(&mut self, voice: Voice, volume: f64) -> Result<(), Error> {
        let volume = volume_from(volume)?;
        self.find(voice).inspect(|s| s.controls.volume.set(volume));
        Ok(())
    }

    /// From -1, only left, to 1, only right
    pub fn set_pan(&mut self, voice: Voice, pan: f64) -> Result<(), Error> {
        let pan = pan_from(pan)?;
        self.find(voice).inspect(|s| s.controls.pan.set(pan));
        Ok(())
    }

    /// The volume of everything together. It multiplies the one of each sound.
    pub fn set_volume_of_all(&mut self, volume: f64) -> Result<(), Error> {
        self.shared.volume.set(volume_from(volume)?);
        Ok(())
    }

    pub fn stop(&mut self, voice: Voice) {
        self.find(voice).inspect(|s| s.controls.stop.store(true, Relaxed));
    }

    pub fn stop_all(&mut self) {
        self.started.iter().for_each(|s| s.controls.stop.store(true, Relaxed));
    }

    pub fn stats(&self) -> Stats {
        let shared = &self.shared;
        Stats {
            frames: shared.frames.load(Relaxed),
            gaps: shared.gaps.load(Relaxed),
            lost: shared.lost.load(Relaxed),
            working: shared.working.load(Relaxed),
        }
    }
}

impl Drop for Player {
    /// Everything fades out, and the device is closed. That takes less than a tenth of a second.
    fn drop(&mut self) {
        self.shared.leaving.store(true, Relaxed);
        // A system that does not answer shall not hold up the end of the program.
        let end = Instant::now() + END;
        for thread in self.threads.drain(..) {
            // Nothing fades out where nobody hears it, so a device that hangs is not waited for.
            if until(end, || thread.is_finished() || self.shared.hangs.load(Relaxed)) && thread.is_finished() {
                let _ = thread.join();
            }
        }
    }
}

/// Waits for something, and not longer than until `end`. By the clock: on a busy computer a short sleep may take ten times as long.
pub(crate) fn until(end: Instant, mut is: impl FnMut() -> bool) -> bool {
    while !is() {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        std::thread::sleep(left.min(Duration::from_millis(2)));
    }
    true
}

/// The other end of a player without a device
pub struct Remote(Engine);

impl Remote {
    /// The next samples that would be heard, left and right in turns: two for each of the `frames`
    pub fn take(&mut self, frames: usize) -> Vec<f32> {
        let mut out = vec![[0.0; 2]; frames];
        self.0.mix(&mut out);
        self.0.shared.frames.fetch_add(frames as u64, Relaxed);
        out.into_flattened()
    }
}

#[cfg(windows)]
fn open_system(engine: Engine) -> Result<Vec<JoinHandle<()>>, Error> {
    crate::output::start(engine, crate::wasapi::open, ASLEEP)
}

#[cfg(windows)]
fn start_system(engine: Engine) -> Result<Vec<JoinHandle<()>>, Error> {
    crate::output::start_soon(engine, crate::wasapi::open, ASLEEP)
}

#[cfg(all(unix, not(target_vendor = "apple")))]
fn open_system(engine: Engine) -> Result<Vec<JoinHandle<()>>, Error> {
    crate::output::start(engine, crate::pulse::open, ASLEEP)
}

#[cfg(all(unix, not(target_vendor = "apple")))]
fn start_system(engine: Engine) -> Result<Vec<JoinHandle<()>>, Error> {
    crate::output::start_soon(engine, crate::pulse::open, ASLEEP)
}

#[cfg(not(any(windows, all(unix, not(target_vendor = "apple")))))]
fn open_system(_: Engine) -> Result<Vec<JoinHandle<()>>, Error> {
    Err(nowhere())
}

#[cfg(not(any(windows, all(unix, not(target_vendor = "apple")))))]
fn start_system(engine: Engine) -> Result<Vec<JoinHandle<()>>, Error> {
    crate::output::start_soon(engine, || Err(nowhere()), ASLEEP)
}

#[cfg(not(any(windows, all(unix, not(target_vendor = "apple")))))]
fn nowhere() -> Error {
    let here = if std::env::consts::OS.is_empty() { std::env::consts::ARCH } else { std::env::consts::OS };
    Error::NoDevice(format!("sound works on Windows and Linux, and this is {here}"))
}

#[cfg(test)]
impl Player {
    /// How many sounds are kept in memory
    pub(crate) fn kept(&self) -> usize {
        self.started.len()
    }

    /// While this is held, the program is in the middle of `play`.
    pub(crate) fn hold(&self) -> impl Drop + '_ {
        self.shared.waiting.lock().unwrap()
    }
}
