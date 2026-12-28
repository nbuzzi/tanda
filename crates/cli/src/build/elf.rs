//! ELF, 64 bits, for Linux: finds the sections of a program and adds one that is not loaded into memory.
use super::image::{put, u16_at, u32_at, u64_at, up_to, Part, Section, Target};

/// The sizes of the header of the file, of a segment and of a section
const HEADER: usize = 64;
const SEGMENT: usize = 56;
const ENTRY: usize = 64;
const PROGBITS: u32 = 1;
/// A section without bytes in the file
const NOBITS: u32 = 8;

struct Table {
    target: Target,
    /// Where the table of sections begins, and its bytes
    at: u64,
    bytes: Vec<u8>,
    /// The section with the names of all of them
    names: usize,
}

fn table(part: Part) -> Option<Table> {
    let head = part(0, HEADER)?;
    // 64 bits, little endian, version 1
    if head[4..7] != [2, 1, 1] {
        return None;
    }
    let target = match u16_at(&head, 18)? {
        62 => Target::LinuxX64,
        183 => Target::LinuxArm64,
        _ => return None,
    };
    let (at, size, count, names) = (u64_at(&head, 40)?, u16_at(&head, 58)?, u16_at(&head, 60)?, u16_at(&head, 62)?);
    // From 0xff00 on the numbers stand elsewhere. No program that we know has so many.
    if at == 0 || usize::from(size) != ENTRY || names >= count || count >= 0xff00 {
        return None;
    }
    Some(Table { target, at, bytes: part(at, usize::from(count) * ENTRY)?, names: names.into() })
}

/// Its name as a place in the names, its kind, and where it lies in the file
fn entry(bytes: &[u8]) -> Option<(usize, u32, u64, u64)> {
    Some((u32_at(bytes, 0)? as usize, u32_at(bytes, 4)?, u64_at(bytes, 24)?, u64_at(bytes, 32)?))
}

pub fn sections(part: Part) -> Option<(Target, Vec<Section>)> {
    let table = table(part)?;
    let (_, _, at, len) = entry(&table.bytes[table.names * ENTRY..])?;
    let names = part(at, usize::try_from(len).ok()?)?;
    let mut out = vec![];
    for bytes in table.bytes.as_chunks::<ENTRY>().0 {
        let (name, kind, at, len) = entry(bytes)?;
        let name = names.get(name..)?.split(|b| *b == 0).next()?;
        let len = if kind == NOBITS { 0 } else { len };
        out.push(Section { name: String::from_utf8_lossy(name).into_owned(), at, len });
    }
    Some((table.target, out))
}

/// Adds a section at the end. The names and the table of sections, which stand behind everything else, are written again behind it.
pub fn add(image: &mut Vec<u8>, name: &str, data: &[u8]) -> Result<(), String> {
    let table = table(&mut super::image::of_bytes(image)).ok_or("it has no table of sections")?;
    let odd = || "its table of sections is broken".to_string();
    let (segments, count) = (u64_at(image, 32).ok_or_else(odd)?, u16_at(image, 56).ok_or_else(odd)?);

    // What is used by something else than the two parts that move
    let mut end = segments.saturating_add(u64::from(count) * SEGMENT as u64).max(HEADER as u64);
    for i in 0..usize::from(count) {
        let at = usize::try_from(segments).ok().and_then(|s| s.checked_add(i * SEGMENT)).ok_or_else(odd)?;
        let (from, len) = (u64_at(image, at.saturating_add(8)).ok_or_else(odd)?, u64_at(image, at.saturating_add(32)).ok_or_else(odd)?);
        end = end.max(from.saturating_add(len));
    }
    let (mut names, mut last) = (vec![], table.at + table.bytes.len() as u64);
    for (i, bytes) in table.bytes.as_chunks::<ENTRY>().0.iter().enumerate() {
        let (_, kind, from, len) = entry(bytes).ok_or_else(odd)?;
        if kind == NOBITS && i != table.names {
            continue;
        }
        let whole = from.checked_add(len).filter(|whole| *whole <= image.len() as u64).ok_or_else(odd)?;
        if i == table.names {
            names = image[from as usize..whole as usize].to_vec();
            last = last.max(whole);
        } else {
            end = end.max(whole);
        }
    }
    let end = usize::try_from(end).ok().filter(|end| *end <= image.len()).ok_or_else(odd)?;
    if last.max(end as u64) < image.len() as u64 {
        return Err("it has bytes behind its last section".into());
    }

    image.truncate(end);
    let mut place = |bytes: &[u8], align: u64| {
        image.resize(up_to(image.len() as u64, align) as usize, 0);
        let at = image.len() as u64;
        image.extend(bytes);
        at
    };
    let mut entries = table.bytes;
    let data_at = place(data, 16);
    let mut new = [0; ENTRY];
    put(&mut new, 0, &(names.len() as u32).to_le_bytes());
    put(&mut new, 4, &PROGBITS.to_le_bytes());
    put(&mut new, 24, &data_at.to_le_bytes());
    put(&mut new, 32, &(data.len() as u64).to_le_bytes());
    put(&mut new, 48, &1u64.to_le_bytes());
    names.extend(name.as_bytes());
    names.push(0);
    let names_at = place(&names, 1);
    put(&mut entries, table.names * ENTRY + 24, &names_at.to_le_bytes());
    put(&mut entries, table.names * ENTRY + 32, &(names.len() as u64).to_le_bytes());
    entries.extend(new);
    let table_at = place(&entries, 8);
    put(image, 40, &table_at.to_le_bytes());
    put(image, 60, &((entries.len() / ENTRY) as u16).to_le_bytes());
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::super::image::{of_bytes, section, sections};
    use super::*;

    /// The smallest one with a segment, a section for the mark, and the two parts at the end that move
    pub fn small(mark: &[u8], machine: u16) -> Vec<u8> {
        let names = b"\0.tandart\0.shstrtab\0";
        let mark_at = HEADER + SEGMENT;
        let names_at = mark_at + mark.len();
        let table_at = up_to((names_at + names.len()) as u64, 8) as usize;
        let mut out = vec![0; HEADER + SEGMENT];
        put(&mut out, 0, &[0x7f, b'E', b'L', b'F', 2, 1, 1]);
        put(&mut out, 18, &machine.to_le_bytes());
        put(&mut out, 32, &(HEADER as u64).to_le_bytes());
        put(&mut out, 40, &(table_at as u64).to_le_bytes());
        for (at, value) in [(54, SEGMENT), (56, 1), (58, ENTRY), (60, 3), (62, 2)] {
            put(&mut out, at, &(value as u16).to_le_bytes());
        }
        put(&mut out, HEADER + 32, &(names_at as u64).to_le_bytes()); // the segment holds all until here
        out.extend(mark);
        out.extend(names);
        out.resize(table_at, 0);
        for (name, kind, at, len) in [(0, 0, 0, 0), (1, 1, mark_at, mark.len()), (10, 3, names_at, names.len())] {
            let mut entry = [0; ENTRY];
            put(&mut entry, 0, &(name as u32).to_le_bytes());
            put(&mut entry, 4, &(kind as u32).to_le_bytes());
            put(&mut entry, 24, &(at as u64).to_le_bytes());
            put(&mut entry, 32, &(len as u64).to_le_bytes());
            out.extend(entry);
        }
        out
    }

    #[test]
    fn adds_a_section_and_keeps_the_others() {
        let mut image = small(b"mark", 62);
        let before = image.clone();
        add(&mut image, ".tanda", b"hello").unwrap();
        let (target, all) = sections(&mut of_bytes(&image)).unwrap();
        assert_eq!(target, Target::LinuxX64);
        assert_eq!(all.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["", ".tandart", ".shstrtab", ".tanda"]);
        assert_eq!(section(&mut of_bytes(&image), ".tanda").unwrap(), b"hello");
        assert_eq!(section(&mut of_bytes(&image), ".tandart").unwrap(), b"mark");
        // The table is the last thing, and what is loaded has not moved.
        let end = u64_at(&image, 40).unwrap() as usize + 4 * ENTRY;
        assert_eq!(end, image.len());
        assert_eq!(image[HEADER..HEADER + SEGMENT + 4], before[HEADER..HEADER + SEGMENT + 4]);
        // The old names and the old table are gone: there is one of each.
        assert_eq!(image.windows(9).filter(|w| *w == b".shstrtab").count(), 1);
    }

    #[test]
    fn strange_files_are_refused() {
        let good = small(b"mark", 183);
        assert!(add(&mut good.clone(), ".x", b"").is_ok());
        let mut more = good.clone();
        more.extend(b"behind");
        assert!(add(&mut more, ".x", b"").unwrap_err().contains("behind its last section"));
        // Cut anywhere or with any byte changed: an answer, and never a crash.
        for len in 0..good.len() {
            let mut cut = good[..len].to_vec();
            assert!(add(&mut cut, ".x", b"").is_err(), "{len}");
        }
        for at in 0..good.len() {
            for value in [0, 0x7f, 0xff] {
                let mut odd = good.clone();
                odd[at] = value;
                let _ = sections(&mut of_bytes(&odd));
                let _ = add(&mut odd, ".x", b"data");
            }
        }
    }
}
