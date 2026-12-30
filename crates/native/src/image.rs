//! What is taken from the library that `clang` linked: its code, its constants and where the exported functions begin. The system never
//! loads the library. The code is mapped like the one of `tanda-x64`, so nothing runs by loading it, and Linux and Windows go the same
//! way. The only thing that depends on where it lies are addresses inside of itself, as in a table of pointers that LLVM made: those are
//! written when it is mapped. A library that needs anything else is refused.

/// Of every system on x86-64
const PAGE: u64 = 4096;
/// No program is as large as this.
const MOST: u64 = 1 << 28;
const MAGIC: &[u8] = b"tandacode1\n";

/// Bytes that go so far behind the beginning
pub struct Piece {
    pub at: usize,
    pub bytes: Vec<u8>,
    pub code: bool,
}

pub struct Image {
    pub pieces: Vec<Piece>,
    pub exports: Vec<usize>,
    /// Where the address of another place has to be written, and which place that is
    pub fix: Vec<(usize, usize)>,
}

/// A part of the file as it was read, before the pieces are moved to begin at 0
struct Part<'a> {
    address: u64,
    bytes: &'a [u8],
    code: bool,
}

fn take(all: &[u8], at: u64, len: u64) -> Option<&[u8]> {
    all.get(usize::try_from(at).ok()?..usize::try_from(at.checked_add(len)?).ok()?)
}
/// A place so far behind another. One that does not fit in the number lies behind every file.
fn after(at: u64, more: u64) -> u64 {
    at.saturating_add(more)
}
fn u16_at(all: &[u8], at: u64) -> Option<u64> {
    Some(u16::from_le_bytes(take(all, at, 2)?.try_into().ok()?).into())
}
fn u32_at(all: &[u8], at: u64) -> Option<u64> {
    Some(u32::from_le_bytes(take(all, at, 4)?.try_into().ok()?).into())
}
fn u64_at(all: &[u8], at: u64) -> Option<u64> {
    Some(u64::from_le_bytes(take(all, at, 8)?.try_into().ok()?))
}
/// The text that ends with a zero
fn text(all: &[u8], at: u64) -> Option<&[u8]> {
    let rest = all.get(usize::try_from(at).ok()?..)?;
    Some(&rest[..rest.iter().position(|&b| b == 0)?])
}
fn export_name(i: usize) -> Vec<u8> {
    format!("tanda_export_{i}").into_bytes()
}

fn together(parts: Vec<Part>, names: Vec<(Vec<u8>, u64)>, exports: usize, fix: Vec<(u64, u64)>) -> Option<Image> {
    let base = parts.iter().map(|p| p.address).min()? / PAGE * PAGE;
    let far = |address: u64| address.checked_sub(base).filter(|far| *far < MOST).map(|far| far as usize);
    let pieces = parts.iter().map(|p| Some(Piece { at: far(p.address)?, bytes: p.bytes.to_vec(), code: p.code }));
    let pieces: Vec<Piece> = pieces.collect::<Option<_>>()?;
    let exports = (0..exports).map(|i| far(names.iter().find(|(name, _)| *name == export_name(i))?.1));
    let fix = fix.into_iter().map(|(at, to)| Some((far(at)?, far(to)?))).collect::<Option<_>>()?;
    let image = Image { pieces, exports: exports.collect::<Option<_>>()?, fix };
    image.holds().then_some(image)
}

impl Image {
    /// A shared library of Linux on x86-64
    pub fn from_elf(file: &[u8], exports: usize) -> Option<Image> {
        const PROGBITS: u64 = 1;
        const RELA: u64 = 4;
        const NOBITS: u64 = 8;
        const REL: u64 = 9;
        const DYNSYM: u64 = 11;
        const RELR: u64 = 19;
        const WRITE: u64 = 1;
        const ALLOC: u64 = 2;
        const EXEC: u64 = 4;
        if take(file, 0, 6)? != b"\x7fELF\x02\x01" || u16_at(file, 18)? != 62 {
            return None;
        }
        let (table, size, count) = (u64_at(file, 0x28)?, u16_at(file, 0x3a)?, u16_at(file, 0x3c)?);
        let header = |i: u64| table.checked_add(i * size);
        let names_at = u64_at(file, after(header(u16_at(file, 0x3e)?)?, 0x18))?;
        let (mut parts, mut names, mut fix) = (vec![], vec![], vec![]);
        for i in 0..count {
            let h = header(i)?;
            let (kind, flags, address) = (u32_at(file, after(h, 4))?, u64_at(file, after(h, 8))?, u64_at(file, after(h, 16))?);
            let (at, len, link) = (u64_at(file, after(h, 24))?, u64_at(file, after(h, 32))?, u32_at(file, after(h, 40))?);
            if matches!(kind, REL | RELR) && len > 0 {
                return None;
            }
            if kind == RELA {
                for entry in 0..len / 24 {
                    let e = after(at, entry * 24);
                    // R_X86_64_RELATIVE, an address inside of itself, and nothing else
                    if u64_at(file, after(e, 8))? != 8 {
                        return None;
                    }
                    fix.push((u64_at(file, e)?, u64_at(file, after(e, 16))?));
                }
                continue;
            }
            if flags & ALLOC != 0 && len > 0 {
                if flags & WRITE != 0 {
                    // What the linker makes for the loader of the system, which there is none of
                    let name = text(file, after(names_at, u32_at(file, h)?))?;
                    // Constants with addresses in them, which are read-only once those are written
                    if kind == PROGBITS && name.starts_with(b".data.rel.ro") {
                        parts.push(Part { address, bytes: take(file, at, len)?, code: false });
                    } else if kind == NOBITS || !matches!(name, b".dynamic" | b".got" | b".got.plt") {
                        return None;
                    }
                } else if kind == PROGBITS {
                    parts.push(Part { address, bytes: take(file, at, len)?, code: flags & EXEC != 0 });
                }
            }
            if kind == DYNSYM {
                let strings = u64_at(file, after(header(link)?, 0x18))?;
                for symbol in 0..len / 24 {
                    let s = after(at, symbol * 24);
                    names.push((text(file, after(strings, u32_at(file, s)?))?.to_vec(), u64_at(file, after(s, 8))?));
                }
            }
        }
        together(parts, names, exports, fix)
    }

    /// A DLL of Windows on x86-64
    pub fn from_pe(file: &[u8], exports: usize) -> Option<Image> {
        const EXEC: u64 = 0x2000_0000;
        const WRITE: u64 = 0x8000_0000;
        const DISCARDABLE: u64 = 0x0200_0000;
        let coff = u32_at(file, 0x3c)? + 4;
        if take(file, 0, 2)? != b"MZ" || take(file, coff - 4, 4)? != b"PE\0\0" || u16_at(file, coff)? != 0x8664 {
            return None;
        }
        let (count, optional) = (u16_at(file, coff + 2)?, coff + 20);
        let directory = |i: u64| Some((u32_at(file, optional + 112 + 8 * i)?, u32_at(file, optional + 116 + 8 * i)?));
        // Nothing to take from other libraries
        if u16_at(file, optional)? != 0x20b || directory(1)?.1 != 0 {
            return None;
        }
        let first = optional + u16_at(file, coff + 16)?;
        let (mut parts, mut spans) = (vec![], vec![]);
        for i in 0..count {
            let h = first + i * 40;
            let (size, address, stored, at) = (u32_at(file, h + 8)?, u32_at(file, h + 12)?, u32_at(file, h + 16)?, u32_at(file, h + 20)?);
            let flags = u32_at(file, h + 36)?;
            // Also of what is not mapped, as of the list of addresses
            spans.push((address, size, at));
            if size == 0 || flags & DISCARDABLE != 0 {
                continue;
            }
            if flags & WRITE != 0 {
                return None;
            }
            // What the file does not have is zero, as the memory is.
            parts.push(Part { address, bytes: take(file, at, size.min(stored))?, code: flags & EXEC != 0 });
        }
        let offset = |rva: u64| spans.iter().find(|(a, size, _)| rva >= *a && rva < a + size).map(|(a, _, at)| rva - a + at);
        let table = offset(directory(0)?.0)?;
        let (functions, strings, numbers) =
            (offset(u32_at(file, table + 28)?)?, offset(u32_at(file, table + 32)?)?, offset(u32_at(file, table + 36)?)?);
        let mut names = vec![];
        for i in 0..u32_at(file, table + 24)? {
            let name = text(file, offset(u32_at(file, strings + 4 * i)?)?)?.to_vec();
            names.push((name, u32_at(file, functions + 4 * u16_at(file, numbers + 2 * i)?)?));
        }
        let (mut fix, (start, size)) = (vec![], directory(5)?);
        let (mut block, linked_at) = (0, u64_at(file, optional + 24)?);
        while block < size {
            let here = offset(start + block)?;
            let (page, length) = (u32_at(file, here)?, u32_at(file, here + 4)?);
            if length < 8 {
                return None;
            }
            for entry in 0..(length - 8) / 2 {
                let entry = u16_at(file, here + 8 + 2 * entry)?;
                match entry >> 12 {
                    // Only there to fill
                    0 => {}
                    // An address of 64 bits
                    10 => {
                        let at = page + (entry & 0xfff);
                        fix.push((at, u64_at(file, offset(at)?)?.checked_sub(linked_at)?));
                    }
                    _ => return None,
                }
            }
            block += length;
        }
        together(parts, names, exports, fix)
    }

    /// Each export begins in code, and each address is written into constants and leads to a piece.
    fn holds(&self) -> bool {
        let within = |at: usize, len: usize, code: Option<bool>| {
            self.pieces.iter().any(|p| code.is_none_or(|code| p.code == code) && at >= p.at && at - p.at + len <= p.bytes.len())
        };
        self.exports.iter().all(|&at| within(at, 1, Some(true)))
            && self.fix.iter().all(|&(at, to)| within(at, 8, Some(false)) && within(to, 0, None))
    }

    /// As it is kept, in the folder for caches or in a built program
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        let number = |out: &mut Vec<u8>, n: usize| out.extend((n as u32).to_le_bytes());
        number(&mut out, self.pieces.len());
        for piece in &self.pieces {
            number(&mut out, piece.at);
            number(&mut out, piece.bytes.len());
            out.push(u8::from(piece.code));
            out.extend(&piece.bytes);
        }
        number(&mut out, self.exports.len());
        self.exports.iter().for_each(|&at| number(&mut out, at));
        number(&mut out, self.fix.len());
        for &(at, to) in &self.fix {
            number(&mut out, at);
            number(&mut out, to);
        }
        out
    }

    pub fn read(all: &[u8]) -> Option<Image> {
        let mut rest = all.strip_prefix(MAGIC)?;
        let mut next = |len: usize| {
            let (these, after) = (rest.get(..len)?, rest.get(len..)?);
            rest = after;
            Some(these)
        };
        let number = |bytes: &[u8]| Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize);
        let mut pieces = vec![];
        for _ in 0..number(next(4)?)? {
            let (at, len, code) = (number(next(4)?)?, number(next(4)?)?, next(1)?[0]);
            if at as u64 >= MOST || code > 1 {
                return None;
            }
            pieces.push(Piece { at, bytes: next(len)?.to_vec(), code: code == 1 });
        }
        let mut exports = vec![];
        for _ in 0..number(next(4)?)? {
            exports.push(number(next(4)?)?);
        }
        let mut fix = vec![];
        for _ in 0..number(next(4)?)? {
            fix.push((number(next(4)?)?, number(next(4)?)?));
        }
        rest.is_empty().then_some(())?;
        let image = Image { pieces, exports, fix };
        image.holds().then_some(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Offsets as large as they can be, which lead nowhere
    #[test]
    fn no_offset_of_a_file_overflows() {
        let mut elf = vec![0u8; 128];
        elf[..6].copy_from_slice(b"\x7fELF\x02\x01");
        elf[18] = 62;
        (elf[0x3a], elf[0x3c]) = (64, 2);
        for table in [u64::MAX, u64::MAX - 40] {
            elf[0x28..0x30].copy_from_slice(&table.to_le_bytes());
            assert!(Image::from_elf(&elf, 1).is_none());
        }
    }

    #[test]
    fn it_comes_back_as_it_was_and_a_damaged_one_does_not() {
        let image = Image {
            pieces: vec![Piece { at: 0, bytes: vec![1], code: false }, Piece { at: 4096, bytes: vec![2, 3], code: true }],
            exports: vec![4097],
            fix: vec![],
        };
        let bytes = image.bytes();
        assert_eq!(Image::read(&bytes).unwrap().bytes(), bytes);
        for len in 0..bytes.len() {
            assert!(Image::read(&bytes[..len]).is_none(), "{len}");
        }
        // An export that is not in the code
        let mut wrong = Image::read(&bytes).unwrap();
        wrong.exports[0] = 0;
        assert!(Image::read(&wrong.bytes()).is_none());
        // An address that would be written into code, or outside of it all
        for bad in [(4096, 0), (0, 0), (9999, 0)] {
            let mut wrong = Image::read(&bytes).unwrap();
            wrong.fix.push(bad);
            assert!(Image::read(&wrong.bytes()).is_none(), "{bad:?}");
        }
        assert!(Image::from_elf(b"\x7fELF", 1).is_none() && Image::from_pe(b"MZ", 1).is_none());
    }
}
