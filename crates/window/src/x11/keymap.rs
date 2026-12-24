//! What a key types. The server says which signs (keysyms) are on each key; the choice between them, and dead keys such as the accents
//! of Spanish and French, are left to the program. It knows the first two layouts of a keyboard. It does not know input methods, so
//! Chinese and Japanese cannot be typed.
use super::wire::{Connection, Fields, Request};
use crate::{accents, Error};

const SHIFT: u16 = 1;
const LOCK: u16 = 2;
const CONTROL: u16 = 4;
const ALT: u16 = 8;

#[derive(Debug, Default)]
pub(crate) struct Keymap {
    pub first: u8,
    /// Signs on each key, 0 where there is none
    pub each: usize,
    pub signs: Vec<u32>,
    /// The bits of the state for the third level (AltGr) and for the lock of the numbers
    pub third: u16,
    pub numbers: u16,
    /// A dead key that waits for its letter
    pub mark: Option<char>,
}

impl Keymap {
    pub fn ask(server: &mut Connection) -> Result<Keymap, Error> {
        // With this extension the state has the layout, and a key that is held repeats without going up in between.
        let extension = server.ask(Request::new(98, 0).u16(9).u16(0).bytes(b"XKEYBOARD"))?;
        if extension.u8(8)? != 0 {
            let code = extension.u8(9)?;
            let version = server.ask(Request::new(code, 0).u16(1).u16(0))?;
            if version.u8(1)? != 0 {
                server.ask(Request::new(code, 21).u16(0x100).u16(0).u32(1).u32(1).u32(0).u32(0).u32(0))?;
                // From here on the server tells of another keyboard or layout only in the way of the extension: a new keyboard (1), and a
                // change of any part of the one that is there (2).
                server.keyboard = Some(extension.u8(10)?);
                server.send(Request::new(code, 1).u16(0x100).u16(1 | 2).u16(0).u16(1 | 2).u16(0xFF).u16(0xFF))?;
            }
        }
        let (first, last) = server.screen.keys;
        let count = last.saturating_sub(first).saturating_add(1);
        let answer = server.ask(Request::new(101, 0).bytes(&[first, count, 0, 0]))?;
        let signs = answer[32..].as_chunks().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
        let mut keymap = Keymap { first, each: answer.u8(1)?.into(), signs, ..Keymap::default() };
        let modifiers = server.ask(Request::new(119, 0))?;
        keymap.modifiers(modifiers[32..].chunks(usize::from(modifiers.u8(1)?).max(1)));
        Ok(keymap)
    }

    /// Which modifier is AltGr, and which the lock of the numbers. Each of the eight has a list of its keys.
    pub fn modifiers<'a>(&mut self, lists: impl Iterator<Item = &'a [u8]>) {
        const MODE_SWITCH: u32 = 0xFF7E;
        const NUM_LOCK: u32 = 0xFF7F;
        const LEVEL3_SHIFT: u32 = 0xFE03;
        for (bit, keys) in lists.enumerate().take(8).skip(3) {
            let has = |wanted: &[u32]| keys.iter().filter(|k| **k != 0).any(|k| self.key(*k).iter().any(|s| wanted.contains(s)));
            let (third, numbers) = (has(&[MODE_SWITCH, LEVEL3_SHIFT]), has(&[NUM_LOCK]));
            self.third |= u16::from(third) << bit;
            self.numbers |= u16::from(numbers) << bit;
        }
    }

    fn key(&self, code: u8) -> &[u32] {
        let at = usize::from(code.wrapping_sub(self.first)) * self.each;
        self.signs.get(at..at + self.each).unwrap_or_default()
    }

    /// The sign of a key with this state
    fn sign(&self, code: u8, state: u16) -> u32 {
        let key = self.key(code);
        let at = |i: usize| key.get(i).copied().unwrap_or(0);
        let shift = state & SHIFT != 0;
        // First two of the first layout, then two of the second, then the third level of both
        let second = state >> 13 & 3 == 1 && (at(2) != 0 || at(3) != 0);
        let (plain, third) = if second { (2, 6) } else { (0, 4) };
        if self.third & state != 0 {
            let sign = if shift && at(third + 1) != 0 { at(third + 1) } else { at(third) };
            if sign != 0 {
                return sign;
            }
        }
        let (low, high) = (at(plain), if at(plain + 1) != 0 { at(plain + 1) } else { at(plain) });
        let pad = (0xFF80..=0xFFBD).contains(&high);
        let upper = if pad {
            shift != (self.numbers & state != 0)
        } else {
            // The lock of the capitals is only for letters.
            shift != (state & LOCK != 0 && character(low).is_some_and(char::is_alphabetic))
        };
        if upper {
            high
        } else {
            low
        }
    }

    /// The characters that this key types now. A dead key types nothing and changes the next one.
    pub fn typed(&mut self, code: u8, state: u16) -> [Option<char>; 2] {
        let third = self.third & state != 0;
        if state & CONTROL != 0 && !third || state & ALT & !self.third != 0 {
            return [None; 2];
        }
        let sign = self.sign(code, state);
        if let Some(mark) = dead(sign) {
            // Twice the same is the mark itself.
            return match self.mark.replace(mark) {
                Some(old) if old == mark => {
                    self.mark = None;
                    [Some(accents::alone(mark)), None]
                }
                old => [old.map(accents::alone), None],
            };
        }
        let Some(c) = character(sign) else { return [None; 2] };
        match self.mark.take() {
            None => [Some(c), None],
            Some(mark) if c == ' ' => [Some(accents::alone(mark)), None],
            Some(mark) => match accents::join(c, mark) {
                Some(whole) => [Some(whole), None],
                None => [Some(accents::alone(mark)), Some(c)],
            },
        }
    }

    pub fn forget(&mut self) {
        self.mark = None;
    }
}

fn dead(sign: u32) -> Option<char> {
    Some(match sign {
        0xFE50 => '\u{300}',
        0xFE51 => '\u{301}',
        0xFE52 => '\u{302}',
        0xFE53 => '\u{303}',
        0xFE54 => '\u{304}',
        0xFE55 => '\u{306}',
        0xFE56 => '\u{307}',
        0xFE57 => '\u{308}',
        0xFE58 => '\u{30a}',
        0xFE59 => '\u{30b}',
        0xFE5A => '\u{30c}',
        0xFE5B => '\u{327}',
        0xFE5C => '\u{328}',
        0xFE6E => '\u{326}',
        _ => return None,
    })
}

/// Latin 2, 3 and 4 from 0xA1 on. A box stands where nothing is.
const LATIN: [&str; 3] = [
    "Ą˘Ł¤ĽŚ§¨ŠŞŤŹ-ŽŻ°ą˛ł´ľśˇ¸šşťź˝žżŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢßŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙",
    "Ħ˘£¤□Ĥ§¨İŞĞĴ-□Ż°ħ²³´µĥ·¸ışğĵ½□żÀÁÂ□ÄĊĈÇÈÉÊËÌÍÎÏ□ÑÒÓÔĠÖ×ĜÙÚÛÜŬŜßàáâ□äċĉçèéêëìíîï□ñòóôġö÷ĝùúûüŭŝ˙",
    "ĄĸŖ¤ĨĻ§¨ŠĒĢŦ-Ž¯°ą˛ŗ´ĩļˇ¸šēģŧŊžŋĀÁÂÃÄÅÆĮČÉĘËĖÍÎĪĐŅŌĶÔÕÖ×ØŲÚÛÜŨŪßāáâãäåæįčéęëėíîīđņōķôõö÷øųúûüũū˙",
];
/// From 0x6A1 and from 0x6C0 on
const CYRILLIC: [&str; 2] = ["ђѓёєѕіїјљњћќґўџ№ЂЃЁЄЅІЇЈЉЊЋЌҐЎЏ", "юабцдефгхийклмнопярстужвьызшэщчъЮАБЦДЕФГХИЙКЛМНОПЯРСТУЖВЬЫЗШЭЩЧЪ"];
/// From 0x7A1 and from 0x7C1 on
const GREEK: [&str; 2] = ["ΆΈΉΊΪ□ΌΎΫ□Ώ□□□□□άέήίϊΐόύϋΰώ", "ΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣ□ΤΥΦΧΨΩ□□□□□□□αβγδεζηθικλμνξοπρσςτυφχψω"];

/// The character of a sign, when it is one
pub(crate) fn character(sign: u32) -> Option<char> {
    let nth = |text: &str, from: u32| text.chars().nth((sign - from) as usize).filter(|c| *c != '□');
    match sign {
        0x20..=0x7E | 0xA0..=0xFF => char::from_u32(sign),
        // All newer signs are their number in Unicode.
        0x0100_0100..=0x0110_FFFF => char::from_u32(sign - 0x0100_0000),
        0x1A1..=0x1FF => nth(LATIN[0], 0x1A1),
        0x2A1..=0x2FF => nth(LATIN[1], 0x2A1),
        0x3A1..=0x3FF => nth(LATIN[2], 0x3A1),
        0x5AC..=0x5F2 => char::from_u32(sign - 0x5A0 + 0x600),
        0x6A1..=0x6BF => nth(CYRILLIC[0], 0x6A1),
        0x6C0..=0x6FF => nth(CYRILLIC[1], 0x6C0),
        0x7A1..=0x7BB => nth(GREEK[0], 0x7A1),
        0x7C1..=0x7F9 => nth(GREEK[1], 0x7C1),
        0xCE0..=0xCFA => char::from_u32(sign - 0xCE0 + 0x5D0),
        0xDA1..=0xDF9 => char::from_u32(sign - 0xDA1 + 0xE01),
        0x13BC => Some('Œ'),
        0x13BD => Some('œ'),
        0x13BE => Some('Ÿ'),
        0x20AC => Some('€'),
        0x8FB..=0x8FE => nth("←↑→↓", 0x8FB),
        0xAC3..=0xAC6 => nth("⅛⅜⅝⅞", 0xAC3),
        0xAC9 => Some('™'),
        0xAA9 => Some('—'),
        0xAAA => Some('–'),
        0xAAE => Some('…'),
        0xAD0 => Some('‘'),
        0xAD1 => Some('’'),
        0xAD2 => Some('“'),
        0xAD3 => Some('”'),
        0xFF80 => Some(' '),
        0xFFAA..=0xFFB9 | 0xFFBD => char::from_u32(sign - 0xFF80),
        _ => None,
    }
}
