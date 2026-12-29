//! The words that the builtins of a window and of sound take: keys, buttons, colors and waves. The checker looks at constants with them,
//! and the host at everything else. The crates that do the work know the same words, and tests of the host compare them.
use crate::{closest, Error};

pub const BUTTONS: &[&str] = &["left", "middle", "right"];

pub const COLORS: &[&str] = &["black", "white", "gray", "red", "green", "blue", "yellow", "orange", "purple", "pink", "cyan", "brown"];

/// What `tone` can make
pub const WAVES: &[&str] = &["sine", "square", "noise"];

/// By the place on an English keyboard. The first four are both keys of that name.
#[rustfmt::skip]
pub const KEYS: &[&str] = &[
    "shift", "ctrl", "alt", "super",
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s", "t", "u", "v", "w", "x", "y", "z",
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "-", "=", "[", "]", ";", "'", "`", "\\", ",", ".", "/", "<",
    "left", "right", "up", "down", "space", "enter", "escape", "tab", "backspace", "insert", "delete", "home", "end", "page_up", "page_down",
    "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12",
    "left_shift", "right_shift", "left_ctrl", "right_ctrl", "left_alt", "right_alt", "left_super", "right_super",
    "caps_lock", "num_lock", "scroll_lock", "print_screen", "pause", "menu",
    "pad_0", "pad_1", "pad_2", "pad_3", "pad_4", "pad_5", "pad_6", "pad_7", "pad_8", "pad_9",
    "pad_+", "pad_-", "pad_*", "pad_/", "pad_.", "pad_enter",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Word {
    Key,
    Button,
    Color,
    Wave,
}

impl Word {
    /// Which argument of this builtin is such a word, counted with the one before the dot
    pub fn of(builtin: &str) -> Option<(usize, Word)> {
        Some(match builtin {
            "tone" => (0, Word::Wave),
            "window.held" | "window.pressed" | "gl_key_held" | "gl_key_pressed" => (1, Word::Key),
            "window.clicked" | "window.dragging" | "gl_clicked" | "gl_dragging" => (1, Word::Button),
            "window.clear" => (1, Word::Color),
            "window.polygon" => (2, Word::Color),
            "window.circle" => (4, Word::Color),
            "window.rect" | "window.text" | "gl_text" => (5, Word::Color),
            "window.line" | "window.round_rect" => (6, Word::Color),
            _ => return None,
        })
    }

    pub fn is(self, text: &str) -> bool {
        match self {
            Word::Key => KEYS.contains(&text),
            Word::Button => BUTTONS.contains(&text),
            Word::Wave => WAVES.contains(&text),
            Word::Color => match text.strip_prefix('#') {
                Some(digits) => matches!(digits.len(), 3 | 6 | 8) && digits.bytes().all(|b| b.is_ascii_hexdigit()),
                None => COLORS.contains(&text),
            },
        }
    }

    /// What is wrong with a text that is none, and the word that was probably meant
    pub fn wrong(self, text: &str) -> (String, Option<&'static str>) {
        let (what, words, hint) = match self {
            Word::Key => ("key", KEYS, "keys are \"a\", \"1\", \"left\", \"space\", \"enter\", \"escape\", \"shift\" and so on".into()),
            Word::Button => ("button", BUTTONS, "there are \"left\", \"middle\" and \"right\"".into()),
            Word::Wave => ("wave", WAVES, "there are \"sine\", \"square\" and \"noise\"".into()),
            Word::Color => ("color", COLORS, format!("write \"#ff8800\", \"#ff880080\" with alpha, or one of {}", COLORS.join(", "))),
        };
        // An exact match in another case is never a guess; otherwise leave single-letter words alone.
        let near = words
            .iter()
            .copied()
            .find(|word| word.eq_ignore_ascii_case(text) && *word != text)
            .or_else(|| closest(text, words.iter().copied()).filter(|near| near.len() > 1));
        let more = near.map_or(format!(": {hint}"), |near| format!(", did you mean {near:?}?"));
        (format!("there is no {what} {text:?}{more}"), near)
    }

    pub fn error(self, text: &str) -> Error {
        Error::new("R004", self.wrong(text).0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_known_or_explained() {
        for text in ["#fff", "#FF8800", "#ff880080", "red"] {
            assert!(Word::Color.is(text), "{text}");
        }
        for text in ["", "#", "#ff", "#ffff", "#ggg", "#+12", "Red", "ff8800", "#ññ1"] {
            assert!(!Word::Color.is(text), "{text}");
        }
        assert_eq!(Word::Key.error("Left").to_string(), "R004 there is no key \"Left\", did you mean \"left\"?");
        assert_eq!(Word::Key.wrong("A").1, Some("a"));
        assert_eq!((Word::Key.wrong("ñ").1, Word::Key.wrong("").1), (None, None));
        assert!(Word::Key.wrong("ñ").0.contains("keys are \"a\""));
        assert_eq!(Word::Button.wrong("rigth").1, Some("right"));
        assert_eq!((Word::Wave.wrong("sin").1, Word::Wave.wrong("").1), (Some("sine"), None));
        assert!(Word::Color.wrong("#12").0.ends_with("cyan, brown"));
    }

    #[test]
    fn the_word_is_a_text_of_the_builtin() {
        for b in crate::builtins::ALL {
            let sig = crate::types::signature(b.sig);
            if let Some((at, word)) = Word::of(b.name) {
                assert_eq!(sig.params[at], crate::Type::Str, "{}", b.name);
                assert!(word != Word::Color || at + 1 == sig.params.len(), "{}", b.name);
            }
        }
    }
}
