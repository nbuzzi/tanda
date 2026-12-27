//! Sound for programs that have a loop of their own:
//!
//! ```no_run
//! use tanda_sound::{Play, Player, Sound, Tone, Wave};
//! let mut player = Player::open()?;
//! let music = Sound::from_wav(&std::fs::read("music.wav").unwrap())?;
//! let shot = Sound::tone(Tone::new(Wave::Square, 440.0, 0.2))?;
//! let song = player.play(&music, Play { volume: 0.5, repeat: true, ..Play::default() })?;
//! player.play(&shot, Play::default())?;
//! player.set_volume(song, 0.2)?;
//! player.stop(song);
//! # Ok::<(), tanda_sound::Error>(())
//! ```
//!
//! `wav.rs` and `tone.rs` make sounds, `mixer.rs` adds those that play. They know no system, and the same sounds give the same samples.
//! `player.rs` is the end of the program, `output.rs` the thread that feeds a device, and also what happens when the device goes away.
//! `wasapi.rs` and `pulse.rs` are the devices, and only the first has `unsafe` code. Nothing of a system is loaded or asked before a
//! player is opened. docs/decisions/012-sound.md has the reasons.
#![deny(unsafe_code)]

mod mixer;
// Without a device only the clock of it is used.
#[cfg_attr(not(any(windows, all(unix, not(target_vendor = "apple")))), allow(dead_code))]
mod output;
mod player;
#[cfg(all(unix, not(target_vendor = "apple")))]
mod pulse;
mod sound;
#[cfg(test)]
mod tests;
mod tone;
#[cfg(windows)]
#[allow(unsafe_code)]
mod wasapi;
mod wav;

pub use player::{Play, Player, Remote, Stats, Voice, MAX_VOICES, MAX_VOLUME};
pub use sound::{Size, Sound, MAX_SAMPLES};
pub use tone::{Tone, Wave, MAX_TONE_SECONDS};
pub use wav::Wav;

/// Samples a second that every device gets, in two channels. Sounds with another rate are changed to it while they play.
pub const RATE: u32 = 48_000;

/// Why something did not work. The text is for the user.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// There is nothing that plays sound, or it cannot be reached
    NoDevice(String),
    /// These bytes are no sound that can be read
    Format(String),
    /// A size or number that is not possible
    Limit(String),
    /// The device went away. A player that is open goes on without it and never gives this.
    Lost(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let (Error::NoDevice(text) | Error::Format(text) | Error::Limit(text) | Error::Lost(text)) = self;
        f.write_str(text)
    }
}

impl std::error::Error for Error {}
