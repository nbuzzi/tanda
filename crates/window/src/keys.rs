//! The keys, by their place on the keyboard and not by what is printed on them. The names are those of an English keyboard: the key
//! `Key::Q` is the first letter of the first row, which types an `a` in France. What a key types comes as text.

macro_rules! keys {
    ($($key:ident $name:literal $linux:literal $windows:literal,)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Key { $($key),* }

        impl Key {
            pub const ALL: &'static [Key] = &[$(Key::$key),*];

            /// The name for programs, such as `"left"` or `"a"`
            pub fn name(self) -> &'static str {
                match self { $(Key::$key => $name),* }
            }

            /// From the number that Linux gives the place. X11 gives it with 8 more.
            #[cfg(any(all(unix, not(target_vendor = "apple")), test))]
            pub(crate) fn from_linux(code: u32) -> Option<Key> {
                match code { $($linux => Some(Key::$key),)* _ => None }
            }

            /// From the number that Windows gives the place, with 0x100 for the keys that came later
            #[cfg(any(windows, test))]
            pub(crate) fn from_windows(code: u32) -> Option<Key> {
                match code { $($windows => Some(Key::$key),)* _ => None }
            }
        }
    };
}

#[rustfmt::skip]
keys! {
    Escape "escape" 1 0x01,
    Digit1 "1" 2 0x02, Digit2 "2" 3 0x03, Digit3 "3" 4 0x04, Digit4 "4" 5 0x05, Digit5 "5" 6 0x06,
    Digit6 "6" 7 0x07, Digit7 "7" 8 0x08, Digit8 "8" 9 0x09, Digit9 "9" 10 0x0A, Digit0 "0" 11 0x0B,
    Minus "-" 12 0x0C, Equal "=" 13 0x0D, Backspace "backspace" 14 0x0E,
    Tab "tab" 15 0x0F,
    Q "q" 16 0x10, W "w" 17 0x11, E "e" 18 0x12, R "r" 19 0x13, T "t" 20 0x14,
    Y "y" 21 0x15, U "u" 22 0x16, I "i" 23 0x17, O "o" 24 0x18, P "p" 25 0x19,
    BracketLeft "[" 26 0x1A, BracketRight "]" 27 0x1B, Enter "enter" 28 0x1C,
    ControlLeft "left_ctrl" 29 0x1D,
    A "a" 30 0x1E, S "s" 31 0x1F, D "d" 32 0x20, F "f" 33 0x21, G "g" 34 0x22,
    H "h" 35 0x23, J "j" 36 0x24, K "k" 37 0x25, L "l" 38 0x26,
    Semicolon ";" 39 0x27, Quote "'" 40 0x28, Backquote "`" 41 0x29,
    ShiftLeft "left_shift" 42 0x2A, Backslash "\\" 43 0x2B,
    Z "z" 44 0x2C, X "x" 45 0x2D, C "c" 46 0x2E, V "v" 47 0x2F, B "b" 48 0x30, N "n" 49 0x31, M "m" 50 0x32,
    Comma "," 51 0x33, Period "." 52 0x34, Slash "/" 53 0x35, ShiftRight "right_shift" 54 0x36,
    PadMultiply "pad_*" 55 0x37, AltLeft "left_alt" 56 0x38, Space "space" 57 0x39, CapsLock "caps_lock" 58 0x3A,
    F1 "f1" 59 0x3B, F2 "f2" 60 0x3C, F3 "f3" 61 0x3D, F4 "f4" 62 0x3E, F5 "f5" 63 0x3F, F6 "f6" 64 0x40,
    F7 "f7" 65 0x41, F8 "f8" 66 0x42, F9 "f9" 67 0x43, F10 "f10" 68 0x44, F11 "f11" 87 0x57, F12 "f12" 88 0x58,
    NumLock "num_lock" 69 0x145, ScrollLock "scroll_lock" 70 0x46,
    Pad7 "pad_7" 71 0x47, Pad8 "pad_8" 72 0x48, Pad9 "pad_9" 73 0x49, PadMinus "pad_-" 74 0x4A,
    Pad4 "pad_4" 75 0x4B, Pad5 "pad_5" 76 0x4C, Pad6 "pad_6" 77 0x4D, PadPlus "pad_+" 78 0x4E,
    Pad1 "pad_1" 79 0x4F, Pad2 "pad_2" 80 0x50, Pad3 "pad_3" 81 0x51, Pad0 "pad_0" 82 0x52, PadPeriod "pad_." 83 0x53,
    // Beside the left shift of keyboards with 105 keys
    Angle "<" 86 0x56,
    PadEnter "pad_enter" 96 0x11C, ControlRight "right_ctrl" 97 0x11D, PadDivide "pad_/" 98 0x135,
    PrintScreen "print_screen" 99 0x137, AltRight "right_alt" 100 0x138,
    Home "home" 102 0x147, Up "up" 103 0x148, PageUp "page_up" 104 0x149, Left "left" 105 0x14B, Right "right" 106 0x14D,
    End "end" 107 0x14F, Down "down" 108 0x150, PageDown "page_down" 109 0x151, Insert "insert" 110 0x152, Delete "delete" 111 0x153,
    Pause "pause" 119 0x45, SuperLeft "left_super" 125 0x15B, SuperRight "right_super" 126 0x15C, Menu "menu" 127 0x15D,
}

impl Key {
    /// The keys that a program means by a name: one, or both for `"shift"`, `"ctrl"`, `"alt"` and `"super"`
    pub fn named(name: &str) -> Option<&'static [Key]> {
        match name {
            "shift" => Some(&[Key::ShiftLeft, Key::ShiftRight]),
            "ctrl" => Some(&[Key::ControlLeft, Key::ControlRight]),
            "alt" => Some(&[Key::AltLeft, Key::AltRight]),
            "super" => Some(&[Key::SuperLeft, Key::SuperRight]),
            _ => Key::ALL.iter().position(|k| k.name() == name).map(|at| &Key::ALL[at..=at]),
        }
    }

    /// Its bit in a set of keys. There are fewer than 128.
    pub(crate) fn bit(self) -> u128 {
        1 << self as u32
    }
}
