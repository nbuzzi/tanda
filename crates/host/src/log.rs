//! `log_info` and its kin: lines for who runs the program, with a time and a level. docs/decisions/065-logging.md has the reasons.
//!
//! One call is one line, whatever stands in the text: a visitor who chose a part of it can begin no other line, hide none and change no
//! colors of the terminal.
use crate::{outlet, wrong, LocalHost};
use std::fmt::Write as _;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{SystemTime, UNIX_EPOCH};
use tanda_core::Error;

/// What `log_level` takes, from all to nothing
const LEVELS: [&str; 5] = ["debug", "info", "warn", "error", "off"];
/// A line ends after so many characters.
const LONGEST: usize = 16 * 1024;

/// The level from which on lines are written when the program says nothing
pub(crate) const USUAL: u8 = 1;

/// Is it a character that could end the line, move the cursor, or show the text in another order than it has?
fn unsafe_in_a_line(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// The text as a part of one line. A `\` is doubled, so that what was escaped cannot be told apart from what was not.
fn one_line(text: &str, out: &mut String) {
    let mut room = LONGEST;
    for c in text.chars() {
        if room == 0 {
            out.push_str(" ... (cut)");
            break;
        }
        room -= 1;
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if unsafe_in_a_line(c) => {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
            }
            c => out.push(c),
        }
    }
}

/// `2026-12-31T23:59:59.123Z`, from milliseconds since 1970
fn utc(ms: u64) -> String {
    let (seconds, ms) = (ms / 1000, ms % 1000);
    let (days, of_day) = (seconds / 86_400, seconds % 86_400);
    // The calendar in eras of 400 years that begin on the 1st of March, so that the day that leaps is the last one.
    let days = days + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let (month, year) = if month < 10 { (month + 3, year + era * 400) } else { (month - 9, year + era * 400 + 1) };
    let (hour, minute, second) = (of_day / 3600, of_day / 60 % 60, of_day % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{ms:03}Z")
}

impl LocalHost {
    /// `log_level(name)`: lines below this level are left out from now on.
    pub(crate) fn log_level(&self, name: &str) -> Result<(), Error> {
        let Some(at) = LEVELS.iter().position(|level| *level == name) else {
            let all = LEVELS.join(", ");
            return Err(Error::new(
                "R001",
                format!("log_level takes one of {all}, and not {:?}", name.chars().take(20).collect::<String>()),
            ));
        };
        self.level.store(at as u8, Relaxed);
        Ok(())
    }

    /// A builtin whose name is `log_` and a level
    pub(crate) fn log(&self, name: &str, text: &str) -> Result<(), Error> {
        let level = name.strip_prefix("log_").and_then(|name| LEVELS.iter().position(|level| *level == name)).ok_or_else(wrong)?;
        if level < usize::from(self.level.load(Relaxed)) {
            return Ok(());
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let mut line = format!("{} {} ", utc(now), LEVELS[level].to_ascii_uppercase());
        one_line(text, &mut line);
        match self.options.log_stderr {
            // In one piece, so that two threads do not mix. A log that nobody reads any more ends no program, and holds up no server.
            true => {
                line.push('\n');
                outlet::line(outlet::Stream::Err, line.into_bytes());
            }
            // Who collects the output of the program gets these with it.
            false => tanda_core::Host::print(self, &line),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_written_in_utc() {
        for (ms, text) in [
            (0, "1970-01-01T00:00:00.000Z"),
            (951_782_399_999, "2000-02-28T23:59:59.999Z"),
            (951_782_400_000, "2000-02-29T00:00:00.000Z"),
            (951_868_800_000, "2000-03-01T00:00:00.000Z"),
            (1_735_689_599_001, "2024-12-31T23:59:59.001Z"),
            (4_107_542_400_000, "2100-03-01T00:00:00.000Z"),
        ] {
            assert_eq!(utc(ms), text);
        }
    }

    #[test]
    fn nothing_in_a_text_begins_another_line() {
        let line = |text: &str| {
            let mut out = String::new();
            one_line(text, &mut out);
            out
        };
        assert_eq!(line("a\nb\r\nc\td\\n"), "a\\nb\\r\\nc\\td\\\\n");
        assert_eq!(line("\x1b[2J\0\u{85}\u{9b}\x7f"), "\\u{1b}[2J\\u{0}\\u{85}\\u{9b}\\u{7f}");
        assert_eq!(line("\u{2028}\u{2029}\u{202e}\u{2067}"), "\\u{2028}\\u{2029}\\u{202e}\\u{2067}");
        assert_eq!(line("año 漢 🙂"), "año 漢 🙂");
        // Every character there is leaves one line.
        for c in (0..=0x10_ffff).filter_map(char::from_u32) {
            assert!(!line(&c.to_string()).chars().any(unsafe_in_a_line), "{c:?}");
        }
        let long = line(&"x".repeat(LONGEST + 5));
        assert_eq!(long, format!("{} ... (cut)", "x".repeat(LONGEST)));
        assert_eq!(line(&"x".repeat(LONGEST)).len(), LONGEST);
    }
}
