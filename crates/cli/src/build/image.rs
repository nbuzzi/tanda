//! The files that Windows and Linux start: which system they are for, and which sections they have. Only what is needed to find a section
//! and to add one. PE is described by Microsoft ("PE Format"), ELF by the System V ABI.
use std::io::{Read, Seek, SeekFrom};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    WindowsX64,
    LinuxX64,
    LinuxArm64,
}

pub const TARGETS: &[(&str, Target)] =
    &[("windows-x64", Target::WindowsX64), ("linux-x64", Target::LinuxX64), ("linux-arm64", Target::LinuxArm64)];

impl Target {
    /// The system that this `tanda` runs on, when it is one of them
    pub fn here() -> Option<Target> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("windows", "x86_64") => Some(Target::WindowsX64),
            ("linux", "x86_64") => Some(Target::LinuxX64),
            ("linux", "aarch64") => Some(Target::LinuxArm64),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        TARGETS.iter().find(|(_, target)| *target == self).map_or("", |(name, _)| name)
    }
    /// How the package of a release calls it
    pub fn package(self) -> &'static str {
        match self {
            Target::WindowsX64 => "x86_64-pc-windows-msvc",
            Target::LinuxX64 => "x86_64-unknown-linux-gnu",
            Target::LinuxArm64 => "aarch64-unknown-linux-gnu",
        }
    }
    pub fn is_windows(self) -> bool {
        self == Target::WindowsX64
    }
}

/// Where the bytes of a section lie in the file
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub name: String,
    pub at: u64,
    pub len: u64,
}

/// Gives a part of a file, or None when it is not there.
pub type Part<'a> = &'a mut dyn FnMut(u64, usize) -> Option<Vec<u8>>;

/// For a file that is in memory
pub fn of_bytes(bytes: &[u8]) -> impl FnMut(u64, usize) -> Option<Vec<u8>> + '_ {
    |at, len| {
        let at = usize::try_from(at).ok()?;
        bytes.get(at..at.checked_add(len)?).map(<[u8]>::to_vec)
    }
}

/// For a file on the disk, of which only a few parts are read
pub fn of_file(mut file: std::fs::File) -> impl FnMut(u64, usize) -> Option<Vec<u8>> {
    move |at, len| {
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut out = vec![];
        (&mut file).take(len as u64).read_to_end(&mut out).ok()?;
        (out.len() == len).then_some(out)
    }
}

pub fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    bytes.get(at..)?.first_chunk().map(|b| u16::from_le_bytes(*b))
}
pub fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..)?.first_chunk().map(|b| u32::from_le_bytes(*b))
}
pub fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    bytes.get(at..)?.first_chunk().map(|b| u64::from_le_bytes(*b))
}
/// The caller has read this place before, so it is there.
pub fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}
pub fn up_to(value: u64, align: u64) -> u64 {
    value.next_multiple_of(align.max(1))
}

/// None when it is no file that one of the systems starts, or has no table of sections.
pub fn sections(part: Part) -> Option<(Target, Vec<Section>)> {
    match &*part(0, 4)? {
        [b'M', b'Z', ..] => super::pe::sections(part),
        [0x7f, b'E', b'L', b'F'] => super::elf::sections(part),
        _ => None,
    }
}

/// The bytes of the section with this name
pub fn section(part: Part, name: &str) -> Option<Vec<u8>> {
    let (_, all) = sections(part)?;
    let found = all.iter().find(|s| s.name == name)?;
    part(found.at, usize::try_from(found.len).ok()?)
}
