//! PE32+, for Windows: finds the sections of a program, adds one, and changes what the header says about the console and the resources.
use super::image::{put, u16_at, u32_at, up_to, Part, Section, Target};
use std::cmp::Ordering;

const ENTRY: usize = 40;
/// Data that is there from the start and can only be read
const READ_ONLY_DATA: u32 = 0x4000_0040;
/// The places of two tables in the directory of the header
const RESOURCES: usize = 2;
const SIGNATURES: usize = 4;

/// Places in the file of what we read and change. The numbers in the comments are places in the optional header.
struct Header {
    /// The header of the file, behind `PE\0\0`
    coff: usize,
    /// The optional header, which every program has
    optional: usize,
    table: usize,
    count: usize,
}

fn header(part: Part) -> Option<Header> {
    let at = u32_at(&part(0, 64)?, 60)? as usize;
    let head = part(at as u64, 24)?;
    // Only x86-64: there is no runtime for others.
    if head[..4] != *b"PE\0\0" || u16_at(&head, 4)? != 0x8664 {
        return None;
    }
    let optional = at + 24;
    let size = usize::from(u16_at(&head, 20)?);
    let more = part(optional as u64, size)?;
    // PE32+, with all 16 entries of the directory
    if u16_at(&more, 0)? != 0x20b || size < 240 || u32_at(&more, 108)? != 16 {
        return None;
    }
    Some(Header { coff: at + 4, optional, table: optional + size, count: u16_at(&head, 6)?.into() })
}

pub fn sections(part: Part) -> Option<(Target, Vec<Section>)> {
    let head = header(part)?;
    let table = part(head.table as u64, head.count * ENTRY)?;
    let mut out = vec![];
    for entry in table.as_chunks::<ENTRY>().0 {
        let name = entry[..8].split(|b| *b == 0).next()?;
        // In the file it is filled up to a round size, in memory it has its own.
        let len = u32_at(entry, 8)?.min(u32_at(entry, 16)?);
        out.push(Section { name: String::from_utf8_lossy(name).into_owned(), at: u32_at(entry, 20)?.into(), len: len.into() });
    }
    Some((Target::WindowsX64, out))
}

/// A program for Windows whose parts are changed. `finish` gives the file.
pub struct Exe {
    image: Vec<u8>,
    head: Header,
}

impl Exe {
    pub fn open(image: Vec<u8>) -> Result<Exe, String> {
        let head = header(&mut super::image::of_bytes(&image)).ok_or("it is not a program for Windows on x86-64")?;
        let mut exe = Exe { image, head };
        exe.unsign()?;
        exe.whole()?;
        Ok(exe)
    }

    /// The last section ends where the file ends. Otherwise the file is a part of one, or it has something that no table names.
    fn whole(&self) -> Result<(), String> {
        let table = self.image.get(self.head.table..self.head.table + self.head.count * ENTRY).ok_or("its table of sections is cut")?;
        let end = |entry: &[u8; ENTRY]| u64::from(u32_at(entry, 16).unwrap_or(0)) + u64::from(u32_at(entry, 20).unwrap_or(0));
        let end = table.as_chunks::<ENTRY>().0.iter().map(end).max().unwrap_or(0);
        match end.cmp(&(self.image.len() as u64)) {
            Ordering::Greater => Err("it is cut: its last section is not whole".into()),
            Ordering::Less => Err("it has bytes behind its last section".into()),
            Ordering::Equal => Ok(()),
        }
    }

    fn get(&self, at: usize) -> u32 {
        u32_at(&self.image, self.head.optional + at).unwrap_or(0)
    }
    fn set(&mut self, at: usize, value: u32) {
        put(&mut self.image, self.head.optional + at, &value.to_le_bytes());
    }

    /// A signature does not fit the file any more. It stands at the end, or the file is not what it seems.
    fn unsign(&mut self) -> Result<(), String> {
        let entry = 112 + SIGNATURES * 8;
        let (at, len) = (self.get(entry) as usize, self.get(entry + 4) as usize);
        if at == 0 {
            return Ok(());
        }
        if at < self.head.table + self.head.count * ENTRY || at.checked_add(len) != Some(self.image.len()) {
            return Err("its signature is not at its end".into());
        }
        self.image.truncate(at);
        self.set(entry, 0);
        self.set(entry + 4, 0);
        Ok(())
    }

    /// `data` gets the place of the section in memory. Gives that place and the size.
    fn add(&mut self, name: &str, data: impl FnOnce(u32) -> Vec<u8>) -> Result<(u32, u32), String> {
        let (memory, file) = (u64::from(self.get(32)), u64::from(self.get(36)));
        let entry = self.head.table + self.head.count * ENTRY;
        let room =
            self.image.get(entry..entry + ENTRY).is_some_and(|b| b.iter().all(|b| *b == 0)) && entry + ENTRY <= self.get(60) as usize;
        if !room {
            return Err("its header has no room for one more section".into());
        }
        let large = || "it would be larger than 2 GB".to_string();
        let mut at = 0;
        for old in self.image[self.head.table..entry].as_chunks::<ENTRY>().0 {
            let size = |i| u64::from(u32_at(old, i).unwrap_or(0));
            at = up_to(size(12) + size(8).max(size(16)), memory).max(at);
        }
        let place = u32::try_from(at).map_err(|_| large())?;
        let data = data(place);
        let from = up_to(self.image.len() as u64, file);
        let end = up_to(from + data.len() as u64, file);
        let whole = up_to(at + data.len() as u64, memory);
        // Windows takes no larger image.
        if end.max(whole) > i32::MAX as u64 {
            return Err(large());
        }
        let (len, filled) = (data.len() as u32, (end - from) as u32);
        self.image.resize(from as usize, 0);
        self.image.extend(data);
        self.image.resize(end as usize, 0);

        let mut new = [0; ENTRY];
        put(&mut new, 0, name.as_bytes());
        for (i, value) in [(8, len), (12, place), (16, filled), (20, from as u32), (36, READ_ONLY_DATA)] {
            put(&mut new, i, &value.to_le_bytes());
        }
        put(&mut self.image, entry, &new);
        self.head.count += 1;
        put(&mut self.image, self.head.coff + 2, &(self.head.count as u16).to_le_bytes());
        self.set(8, self.get(8).saturating_add(filled)); // the size of all data
        self.set(56, whole as u32); // the size in memory
        Ok((place, len))
    }

    pub fn section(&mut self, name: &str, data: Vec<u8>) -> Result<(), String> {
        self.add(name, |_| data).map(|_| ())
    }

    /// `data` gives the section with the resources for its place in memory.
    pub fn resources(&mut self, data: impl FnOnce(u32) -> Vec<u8>) -> Result<(), String> {
        let entry = 112 + RESOURCES * 8;
        if self.get(entry) != 0 {
            return Err("it has resources of its own, such as an icon, and joining them is not possible yet".into());
        }
        let (place, len) = self.add(".rsrc", data)?;
        self.set(entry, place);
        self.set(entry + 4, len);
        Ok(())
    }

    /// Windows opens no console window for it.
    pub fn without_console(&mut self) {
        const WINDOWS: u16 = 2;
        put(&mut self.image, self.head.optional + 68, &WINDOWS.to_le_bytes());
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.set(64, 0);
        let sum = checksum(&self.image);
        self.set(64, sum);
        self.image
    }
}

/// The one of the header, which has to be 0 there: the sum of all words of 16 bits with its carries, and the length of the file
fn checksum(image: &[u8]) -> u32 {
    let mut sum = 0u32;
    for pair in image.chunks(2) {
        sum += u32::from(pair[0]) + (u32::from(*pair.get(1).unwrap_or(&0)) << 8);
        sum = (sum & 0xffff) + (sum >> 16);
    }
    ((sum & 0xffff) + (sum >> 16)).wrapping_add(image.len() as u32)
}

#[cfg(test)]
pub mod tests {
    use super::super::image::{of_bytes, section, sections};
    use super::*;

    const PE: usize = 64;
    const OPTIONAL: usize = PE + 24;

    /// The smallest one with the mark in its only section
    pub fn small(mark: &[u8]) -> Vec<u8> {
        let mut out = vec![0; 1024];
        put(&mut out, 0, b"MZ");
        put(&mut out, 60, &(PE as u32).to_le_bytes());
        put(&mut out, PE, b"PE\0\0");
        for (at, value) in [(4, 0x8664u16), (6, 1), (20, 240), (24, 0x20b), (24 + 68, 3)] {
            put(&mut out, PE + at, &value.to_le_bytes());
        }
        for (at, value) in [(32, 4096u32), (36, 512), (56, 8192), (60, 512), (108, 16)] {
            put(&mut out, OPTIONAL + at, &value.to_le_bytes());
        }
        let table = OPTIONAL + 240;
        put(&mut out, table, b".tandart");
        for (at, value) in [(8, mark.len() as u32), (12, 4096), (16, 512), (20, 512), (36, READ_ONLY_DATA)] {
            put(&mut out, table + at, &value.to_le_bytes());
        }
        put(&mut out, 512, mark);
        out
    }

    #[test]
    fn adds_sections_and_resources() {
        let mut exe = Exe::open(small(b"mark")).unwrap();
        exe.section(".tanda", vec![7; 5000]).unwrap();
        exe.resources(|place| place.to_le_bytes().to_vec()).unwrap();
        exe.without_console();
        assert!(exe.resources(|_| vec![]).unwrap_err().contains("resources of its own"));
        let image = exe.finish();
        let (_, all) = sections(&mut of_bytes(&image)).unwrap();
        let places: Vec<_> = all.iter().map(|s| (s.name.as_str(), s.at, s.len)).collect();
        assert_eq!(places, [(".tandart", 512, 4), (".tanda", 1024, 5000), (".rsrc", 1024 + 5120, 4)]);
        assert_eq!(section(&mut of_bytes(&image), ".tanda").unwrap(), [7; 5000]);
        // In memory: 1, 2 and 1 pages of 4096 behind the header
        assert_eq!(section(&mut of_bytes(&image), ".rsrc").unwrap(), (4 * 4096u32).to_le_bytes());
        let get = |at| u32_at(&image, OPTIONAL + at).unwrap();
        assert_eq!((get(56), get(112 + 16), get(112 + 20)), (5 * 4096, 4 * 4096, 4));
        assert_eq!(u16_at(&image, OPTIONAL + 68), Some(2));
        assert_eq!(image.len(), 1024 + 5120 + 512);
        let mut plain = image.clone();
        put(&mut plain, OPTIONAL + 64, &[0; 4]);
        assert!(get(64) != 0 && get(64) == checksum(&plain));
    }

    #[test]
    fn a_signature_goes_away() {
        let mut signed = small(b"mark");
        let end = signed.len() as u32;
        signed.extend([9; 80]);
        put(&mut signed, OPTIONAL + 112 + 32, &end.to_le_bytes());
        put(&mut signed, OPTIONAL + 112 + 36, &80u32.to_le_bytes());
        let image = Exe::open(signed.clone()).unwrap().finish();
        assert_eq!(image, Exe::open(small(b"mark")).unwrap().finish());
        signed.push(0);
        assert!(Exe::open(signed).is_err());
    }

    /// A copy that was not finished still has its header. A program made of it would only fail at its user.
    #[test]
    fn a_file_that_is_cut_or_longer_is_refused() {
        let good = small(b"mark");
        for len in [good.len() - 1, 600, 512] {
            assert!(Exe::open(good[..len].to_vec()).err().unwrap().contains("it is cut"), "{len}");
        }
        assert!(Exe::open([good, vec![0]].concat()).err().unwrap().contains("behind its last section"));
    }

    #[test]
    fn strange_files_are_refused() {
        let good = small(b"mark");
        for len in 0..OPTIONAL + 240 {
            assert!(Exe::open(good[..len].to_vec()).is_err(), "{len}");
        }
        for at in 0..OPTIONAL + 280 {
            for value in [0, 0x7f, 0xff] {
                let mut odd = good.clone();
                odd[at] = value;
                let _ = sections(&mut of_bytes(&odd));
                if let Ok(mut exe) = Exe::open(odd) {
                    let _ = exe.section(".x", vec![1]);
                }
            }
        }
    }

    #[test]
    fn a_full_header_is_said() {
        let mut exe = Exe::open(small(b"mark")).unwrap();
        let error = (0..20).find_map(|_| exe.section(".x", vec![1]).err()).unwrap();
        assert!(error.contains("no room"), "{error}");
    }
}
