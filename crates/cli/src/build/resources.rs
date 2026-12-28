//! What Windows shows of a program: its icon, and its name and version. Written as the section `.rsrc`, in the form of "PE Format" and of
//! "VS_VERSIONINFO" in the documentation of Microsoft.
use super::image::{put, u16_at, u32_at, up_to};

const ICON: u32 = 3;
const ICON_GROUP: u32 = 14;
const VERSION: u32 = 16;
/// English of the United States, and text in UTF-16
const LANGUAGE: u16 = 0x0409;
const CODING: u16 = 1200;

/// The pictures of a file `.ico`: what its table says about each one, and its bytes
#[derive(Debug, PartialEq)]
pub struct Icon(Vec<([u8; 12], Vec<u8>)>);

impl Icon {
    pub fn read(bytes: &[u8]) -> Result<Icon, &'static str> {
        const NOT: &str = "it is not an icon in the format ICO";
        /// Real ones have about ten.
        const MOST: u16 = 100;
        let count = u16_at(bytes, 4).ok_or(NOT)?;
        if u16_at(bytes, 0) != Some(0) || u16_at(bytes, 2) != Some(1) || count == 0 {
            return Err(NOT);
        }
        if count > MOST {
            return Err("it has more than 100 pictures");
        }
        let mut out = vec![];
        for i in 0..usize::from(count) {
            let entry = bytes.get(6 + i * 16..6 + (i + 1) * 16).ok_or(NOT)?;
            let (len, at) = (u32_at(entry, 8).ok_or(NOT)? as usize, u32_at(entry, 12).ok_or(NOT)? as usize);
            let picture = at.checked_add(len).and_then(|end| bytes.get(at..end)).ok_or("one of its pictures is cut")?;
            // PNG, or the header of a bitmap
            if !picture.starts_with(b"\x89PNG\r\n\x1a\n") && u32_at(picture, 0) != Some(40) {
                return Err("one of its pictures is neither PNG nor a bitmap");
            }
            let mut about = [0; 12];
            about.copy_from_slice(&entry[..12]);
            out.push((about, picture.to_vec()));
        }
        Ok(Icon(out))
    }
}

pub struct About<'a> {
    pub icon: Option<Icon>,
    pub name: &'a str,
    /// As the user wrote it, and its numbers
    pub version: &'a str,
    pub numbers: [u16; 4],
    /// The name of the file
    pub file: &'a str,
}

/// The section, which will be at `place` in memory.
pub fn section(about: &About, place: u32) -> Vec<u8> {
    // The kind, the number and the bytes. Both are in order, as Windows wants them.
    let mut all: Vec<(u32, u32, Vec<u8>)> = vec![];
    if let Some(Icon(pictures)) = &about.icon {
        let mut group = [0u16, 1, pictures.len() as u16].map(u16::to_le_bytes).concat();
        for (number, (entry, picture)) in (1u16..).zip(pictures) {
            group.extend(entry);
            group.extend(number.to_le_bytes());
            all.push((ICON, number.into(), picture.clone()));
        }
        all.push((ICON_GROUP, 1, group));
    }
    all.push((VERSION, 1, version(about)));
    tree(&all, place)
}

/// Folders for the kind, the number and the language, then one entry for each resource, then the bytes
fn tree(all: &[(u32, u32, Vec<u8>)], place: u32) -> Vec<u8> {
    const HEAD: usize = 16;
    const ENTRY: usize = 8;
    const FOLDER: u32 = 1 << 31;
    let kinds: Vec<&[(u32, u32, Vec<u8>)]> = all.chunk_by(|a, b| a.0 == b.0).collect();
    let folder = |entries: &[(u32, u32)]| {
        let mut out = vec![0; HEAD];
        put(&mut out, 14, &(entries.len() as u16).to_le_bytes());
        out.extend(entries.iter().flat_map(|(id, at)| [id.to_le_bytes(), at.to_le_bytes()].concat()));
        out
    };
    // Where the folders of the second and of the third level begin, and the entries
    let second = HEAD + kinds.len() * ENTRY;
    let third = second + kinds.len() * HEAD + all.len() * ENTRY;
    let entries = third + all.len() * (HEAD + ENTRY);
    let bytes = entries + all.len() * 16;

    let mut out = vec![];
    let mut at = second;
    let mut first = vec![];
    for kind in &kinds {
        first.push((kind[0].0, at as u32 | FOLDER));
        at += HEAD + kind.len() * ENTRY;
    }
    out.extend(folder(&first));
    let mut number = 0;
    for kind in &kinds {
        let list: Vec<(u32, u32)> =
            kind.iter().zip(number..).map(|(one, n)| (one.1, (third + n * (HEAD + ENTRY)) as u32 | FOLDER)).collect();
        number += kind.len();
        out.extend(folder(&list));
    }
    for n in 0..all.len() {
        out.extend(folder(&[(LANGUAGE.into(), (entries + n * 16) as u32)]));
    }
    let mut at = up_to(bytes as u64, 8);
    for (_, _, data) in all {
        for value in [place.wrapping_add(at as u32), data.len() as u32, 0, 0] {
            out.extend(value.to_le_bytes());
        }
        at = up_to(at + data.len() as u64, 8);
    }
    for (_, _, data) in all {
        out.resize(out.len().next_multiple_of(8), 0);
        out.extend(data);
    }
    out
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// One block of the version: its lengths, its name, its value and the blocks inside of it, each one at a multiple of 4
fn block(name: &str, value: &[u8], text: bool, inside: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0; 6];
    out.extend(wide(name));
    for part in [value].into_iter().chain(inside.iter().map(Vec::as_slice)).filter(|part| !part.is_empty()) {
        out.resize(out.len().next_multiple_of(4), 0);
        out.extend(part);
    }
    // The length of a text is counted in characters of 16 bits.
    let len = if text { value.len() / 2 } else { value.len() };
    for (at, value) in [(0, out.len()), (2, len), (4, text.into())] {
        put(&mut out, at, &(value as u16).to_le_bytes());
    }
    out
}

fn version(about: &About) -> Vec<u8> {
    let [a, b, c, d] = about.numbers.map(u32::from);
    let (high, low) = (a << 16 | b, c << 16 | d);
    // The signature, the version of the form, the file and the product, which flags count, none, Windows, a program
    let fixed = [0xfeef_04bd, 0x0001_0000, high, low, high, low, 0x3f, 0, 0x0004_0004, 1, 0, 0, 0].map(u32::to_le_bytes).concat();
    let made = concat!("Made with Tanda ", env!("CARGO_PKG_VERSION"));
    let texts = [
        ("Comments", made),
        ("FileDescription", about.name),
        ("FileVersion", about.version),
        ("OriginalFilename", about.file),
        ("ProductName", about.name),
        ("ProductVersion", about.version),
    ];
    let texts: Vec<Vec<u8>> = texts.iter().map(|(name, text)| block(name, &wide(text), true, &[])).collect();
    let table = block(&format!("{LANGUAGE:04x}{CODING:04x}"), &[], true, &texts);
    let languages = block("Translation", &[LANGUAGE, CODING].map(u16::to_le_bytes).concat(), false, &[]);
    let inside = [block("StringFileInfo", &[], true, &[table]), block("VarFileInfo", &[], true, &[languages])];
    block("VS_VERSION_INFO", &fixed, false, &inside)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Two pictures of one point: a bitmap, and something that begins as PNG
    pub fn icon() -> Vec<u8> {
        let mut bitmap = vec![0u8; 40];
        for (at, value) in [(0, 40u32), (4, 1), (8, 2), (12, 1 | 32 << 16)] {
            put(&mut bitmap, at, &value.to_le_bytes());
        }
        bitmap.extend([0x20, 0x60, 0xd0, 0xff, 0, 0, 0, 0]); // the point, and its mask
        let png = b"\x89PNG\r\n\x1a\nrest".to_vec();
        let mut out = [0u16, 1, 2].map(u16::to_le_bytes).concat();
        let mut at = 6 + 32;
        for picture in [&bitmap, &png] {
            out.extend([1, 1, 0, 0, 1, 0, 32, 0]);
            out.extend((picture.len() as u32).to_le_bytes());
            out.extend((at as u32).to_le_bytes());
            at += picture.len();
        }
        [out, bitmap, png].concat()
    }

    #[test]
    fn icons_are_checked() {
        let good = icon();
        assert_eq!(Icon::read(&good).unwrap().0.len(), 2);
        for bad in [&b""[..], b"GIF89a", &good[..5], &good[..20], &[0, 0, 1, 0, 0, 0], &[0, 0, 2, 0, 1, 0]] {
            assert!(Icon::read(bad).unwrap_err().contains("not an icon"));
        }
        assert!(Icon::read(&good[..good.len() - 1]).unwrap_err().contains("cut"));
        let mut odd = good.clone();
        put(&mut odd, 38, &[1]);
        assert!(Icon::read(&odd).unwrap_err().contains("neither"));
        // As many as the table can say, all the same picture
        let mut many = [0u16, 1, u16::MAX].map(u16::to_le_bytes).concat();
        let at = 6 + 16 * u32::from(u16::MAX);
        for _ in 0..u16::MAX {
            many.extend([[1, 1, 0, 0, 1, 0, 32, 0], [12, 0, 0, 0, 0, 0, 0, 0]].concat());
            let end = many.len() - 4;
            put(&mut many, end, &at.to_le_bytes());
        }
        many.extend(b"\x89PNG\r\n\x1a\nrest");
        assert!(Icon::read(&many).unwrap_err().contains("more than"));
    }

    /// Goes through the tree as Windows does.
    fn find(section: &[u8], place: u32, kind: u32, number: u32) -> Option<Vec<u8>> {
        let step = |folder: u32, id: u32| {
            let folder = folder as usize & 0x7fff_ffff;
            let count = usize::from(u16_at(section, folder + 14)?);
            let entry = (0..count).map(|i| folder + 16 + i * 8).find(|at| u32_at(section, *at) == Some(id))?;
            u32_at(section, entry + 4)
        };
        let entry = step(step(step(0, kind)?, number)?, LANGUAGE.into())? as usize;
        let (at, len) = ((u32_at(section, entry)? - place) as usize, u32_at(section, entry + 4)? as usize);
        assert_eq!(at % 4, 0);
        section.get(at..at + len).map(<[u8]>::to_vec)
    }

    #[test]
    fn windows_finds_what_was_written() {
        let icon = Icon::read(&icon()).unwrap();
        let (bitmap, png) = (icon.0[0].1.clone(), icon.0[1].1.clone());
        let about = About { icon: Some(icon), name: "Añ", version: "1.2", numbers: [1, 2, 0, 0], file: "a.exe" };
        let all = section(&about, 0x5000);
        assert_eq!(find(&all, 0x5000, ICON, 1), Some(bitmap));
        assert_eq!(find(&all, 0x5000, ICON, 2), Some(png));
        let group = find(&all, 0x5000, ICON_GROUP, 1).unwrap();
        assert_eq!((group.len(), u16_at(&group, 4), u16_at(&group, 6 + 12), u16_at(&group, 6 + 26)), (6 + 28, Some(2), Some(1), Some(2)));
        let version = find(&all, 0x5000, VERSION, 1).unwrap();
        assert_eq!(usize::from(u16_at(&version, 0).unwrap()), version.len());
        assert_eq!(u32_at(&version, 40), Some(0xfeef_04bd));
        assert_eq!(u32_at(&version, 48), Some(0x0001_0002));
        for text in ["ProductName", "Añ", "1.2", "a.exe", "040904b0"] {
            assert!(version.windows(wide(text).len()).any(|w| w == wide(text)), "{text}");
        }
        assert_eq!(find(&all, 0x5000, 24, 1), None);
        // Without an icon there is only the version.
        let plain = section(&About { icon: None, ..about }, 0);
        assert!(find(&plain, 0, ICON_GROUP, 1).is_none() && find(&plain, 0, VERSION, 1).is_some());
    }
}
