//! Sound for programs. The crate `tanda-sound` does the work; here is what a program may do, and what its values mean.
//!
//! The device opens with the first sound, in a thread of its own, so no call waits for it. A computer without sound is no error: the
//! program goes on as if it were heard, and the end of the run says why it was not. In a test nobody listens, and the time of the sounds
//! goes on with `show`, `wait` and `finish` only, so a test is the same on every computer.
use crate::grants::{not_allowed_at_all, refused};
use crate::window::float;
use crate::{lock, text, wrong, LocalHost};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tanda_core::open::{number, Kind};
use tanda_core::value::Blob;
use tanda_core::window::Word;
use tanda_core::{Effect, Error, Value};
use tanda_sound::{Play, Player, Remote, Size, Sound, Tone, Voice, Wav, Wave, MAX_SAMPLES, RATE};

/// So many sounds may be in memory at once in one run,
pub const MAX_SOUNDS: usize = 1000;
/// with so many bytes and seconds together.
pub const MAX_BYTES: usize = 512_000_000;
const MAX_SECONDS: u64 = 3600;
/// So many samples go on at once in a test
const PIECE: usize = RATE as usize / 10;
/// So often `finish` looks whether the sound has ended
const LOOK: Duration = Duration::from_millis(5);

/// What the sounds of a run take
#[derive(Debug, Default)]
pub struct Used {
    sounds: usize,
    pub bytes: usize,
    milliseconds: u64,
}

/// A part of what a run may have. It is given back when this goes.
struct Share {
    size: Size,
    used: Arc<Mutex<Used>>,
}

impl Share {
    fn milliseconds(size: &Size) -> u64 {
        (size.seconds * 1000.0).ceil() as u64
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        let mut used = lock(&self.used);
        used.sounds -= 1;
        used.bytes -= self.size.bytes;
        used.milliseconds -= Share::milliseconds(&self.size);
    }
}

/// One sound. Its memory goes first, and then its part is given back.
struct Clip {
    sound: Sound,
    _share: Share,
}

#[derive(Default)]
pub struct Sounds {
    pub used: Arc<Mutex<Used>>,
    /// Nobody waits for anything while this is locked.
    pub speaker: Mutex<Speaker>,
}

#[derive(Default)]
pub struct Speaker {
    /// From the first sound on until the end of the run
    player: Option<Player>,
    /// The other end of it, in a test
    pub remote: Option<Remote>,
    tracks: Vec<Track>,
}

/// A sound that plays
struct Track {
    /// Of the value of the program
    number: u64,
    voice: Voice,
    repeat: bool,
    /// Its memory is taken as long as it plays, also when the program has forgotten it.
    _blob: Arc<Blob>,
}

impl Speaker {
    /// Those that play. The others give their memory back.
    fn look(&mut self) {
        let player = &self.player;
        self.tracks.retain(|track| player.as_ref().is_some_and(|player| player.is_playing(track.voice)));
    }

    /// As on a computer without sound, whatever this one has
    #[cfg(test)]
    pub fn without_device(&mut self) {
        self.player = Some(Player::unheard().unwrap());
    }

    /// None when it has ended
    fn find(&mut self, number: u64) -> Option<(&mut Player, &Track)> {
        let player = self.player.as_mut()?;
        let track = self.tracks.iter().find(|track| track.number == number)?;
        player.is_playing(track.voice).then_some((player, track))
    }
}

/// A volume or a side that is not possible
fn number_wrong(e: tanda_sound::Error) -> Error {
    Error::new("R001", e.to_string())
}

fn volume(args: &[Value]) -> Result<f64, Error> {
    let volume = float(args, 1)?;
    Play { volume, ..Play::default() }.check().map_err(number_wrong)?;
    Ok(volume)
}

impl LocalHost {
    pub(crate) fn sound(&self, args: &[Value]) -> Result<Value, Error> {
        let Some(Value::Bytes(bytes)) = args.first() else { return Err(wrong()) };
        let no_sound = |e: tanda_sound::Error| {
            // A sample has at least one byte, so only then it can be the number of samples.
            let limit = matches!(e, tanda_sound::Error::Limit(_)) && bytes.len() > MAX_SAMPLES;
            Error::new(if limit { "R009" } else { "R004" }, e.to_string())
        };
        let wav = Wav::read(bytes).map_err(no_sound)?;
        self.clip(wav.size(), || wav.sound().map_err(no_sound))
    }

    pub(crate) fn tone(&self, args: &[Value]) -> Result<Value, Error> {
        let wave = match text(args, 0)? {
            "sine" => Wave::Sine,
            "square" => Wave::Square,
            "noise" => Wave::Noise,
            other => return Err(Word::Wave.error(other)),
        };
        let tone = Tone::new(wave, float(args, 1)?, float(args, 2)?);
        self.clip(tone.size().map_err(number_wrong)?, || Sound::tone(tone).map_err(number_wrong))
    }

    /// Takes a part of what the run may have, before anything is made: many may do that at once.
    fn share(&self, size: Size) -> Result<Share, Error> {
        // Those that have ended have their memory only until somebody looks.
        lock(&self.sounds.speaker).look();
        let mut used = lock(&self.sounds.used);
        let (bytes, milliseconds) = (used.bytes + size.bytes, used.milliseconds + Share::milliseconds(&size));
        let over = if used.sounds >= MAX_SOUNDS {
            format!("{MAX_SOUNDS} sounds")
        } else if bytes > MAX_BYTES {
            format!("{MAX_BYTES} bytes of sound")
        } else if milliseconds > MAX_SECONDS * 1000 {
            format!("{MAX_SECONDS} s of sound")
        } else {
            *used = Used { sounds: used.sounds + 1, bytes, milliseconds };
            return Ok(Share { size, used: self.sounds.used.clone() });
        };
        let msg = format!("more than {over} are in memory at once: one that no variable has and that does not play is gone");
        Err(Error::new("R009", msg))
    }

    fn clip(&self, size: Size, make: impl FnOnce() -> Result<Sound, Error>) -> Result<Value, Error> {
        let share = self.share(size)?;
        let clip = Clip { sound: make()?, _share: share };
        let kind = Kind::of("Sound").ok_or_else(wrong)?;
        Ok(Value::Data(kind, Arc::new(Blob { inside: Box::new(clip), bytes: size.bytes })))
    }

    pub(crate) fn play(&self, args: &[Value], repeat: bool) -> Result<Value, Error> {
        let Some(Value::Data(_, blob)) = args.first() else { return Err(wrong()) };
        let clip = blob.inside.downcast_ref::<Clip>().ok_or_else(wrong)?;
        let volume = volume(args)?;
        // In a test nobody hears it, so nobody has to allow it.
        let test = self.options.hold;
        if !test && !self.options.sound {
            return Err(not_allowed_at_all("cannot play a sound: the user has not allowed it", Effect::Sound));
        }
        if !self.declared().sound {
            return Err(refused("sound is not declared: the program has to begin with needs sound".into()));
        }
        if self.options.plan {
            return Err(refused("cannot play a sound: this is only a plan, and nothing is heard in it".into()));
        }
        let speaker = &mut *lock(&self.sounds.speaker);
        // With the lock: `stop` first says that it is over and then takes the player away, so none is opened after that.
        self.left()?;
        speaker.look();
        let player = match &mut speaker.player {
            Some(player) => player,
            none if test => {
                let (player, remote) = Player::without_device();
                speaker.remote = Some(remote);
                none.insert(player)
            }
            none => none.insert(Player::start().map_err(|e| Error::new("R012", e.to_string()))?),
        };
        // What is left to go wrong: all that play repeat, and there is no place for more.
        let voice = player.play(&clip.sound, Play { volume, repeat, ..Play::default() }).map_err(|e| Error::new("R009", e.to_string()))?;
        let number = number();
        speaker.tracks.push(Track { number, voice, repeat, _blob: blob.clone() });
        Ok(Value::Open(Kind::of("Playing").ok_or_else(wrong)?, number))
    }

    /// The methods of a sound that plays. After its end they do nothing: a program cannot know when that is.
    pub(crate) fn playing(&self, name: &str, args: &[Value]) -> Result<Value, Error> {
        let Some(Value::Open(_, number)) = args.first() else { return Err(wrong()) };
        if name == "playing.finish" {
            return self.finish(*number);
        }
        // Wrong numbers are wrong at any time.
        let (volume, pan) = match name {
            "playing.volume" => (volume(args)?, 0.0),
            "playing.side" => {
                let pan = float(args, 1)?;
                Play { pan, ..Play::default() }.check().map_err(number_wrong)?;
                (0.0, pan)
            }
            _ => (0.0, 0.0),
        };
        let mut speaker = lock(&self.sounds.speaker);
        let found = speaker.find(*number).map(|(player, track)| (player, track.voice));
        if name == "playing.is_playing" {
            return Ok(Value::Bool(found.is_some()));
        }
        let Some((player, voice)) = found else { return Ok(Value::Unit) };
        match name {
            "playing.volume" => player.set_volume(voice, volume).map_err(number_wrong)?,
            "playing.side" => player.set_pan(voice, pan).map_err(number_wrong)?,
            "playing.stop" => player.stop(voice),
            _ => return Err(wrong()),
        }
        Ok(Value::Unit)
    }

    fn finish(&self, number: u64) -> Result<Value, Error> {
        loop {
            let left = self.left()?;
            {
                let speaker = &mut *lock(&self.sounds.speaker);
                let Some((_, track)) = speaker.find(number) else { return Ok(Value::Unit) };
                if track.repeat {
                    return Err(Error::new("R010", "this sound repeats, so waiting for its end would never end: stop() ends it"));
                }
                if let Some(remote) = &mut speaker.remote {
                    remote.take(PIECE);
                    continue;
                }
            }
            let state = lock(&self.halt.state);
            let pause = left.map_or(LOOK, |left| left.min(LOOK));
            // A stop wakes it up at once.
            drop(self.halt.news.wait_timeout_while(state, pause, |state| !state.stopped));
        }
    }

    /// In a test, where nothing else moves the time of the sounds
    pub(crate) fn sounds_go_on(&self, seconds: f64) {
        let speaker = &mut *lock(&self.sounds.speaker);
        let (Some(player), Some(remote)) = (&speaker.player, &mut speaker.remote) else { return };
        let mut left = (seconds * f64::from(RATE)).round() as usize;
        while left > 0 && player.playing() > 0 {
            let some = left.min(PIECE);
            remote.take(some);
            left -= some;
        }
    }

    /// Everything begins to fade out. It does not wait.
    pub(crate) fn hush(&self) {
        if let Some(player) = &mut lock(&self.sounds.speaker).player {
            player.stop_all();
        }
    }

    /// The end of all sounds. They fade out, and that takes a second at most when the system does not answer. Says why nobody heard them,
    /// when there was no device.
    pub(crate) fn silence(&self) {
        let speaker = std::mem::take(&mut *lock(&self.sounds.speaker));
        if let Some(error) = speaker.player.and_then(Player::close) {
            self.note(Some(format!("note: nothing was heard: {error}")));
        }
    }
}
