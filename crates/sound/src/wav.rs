//! Reads WAV files. The time and the memory follow the bytes that are there, and never what the file says about itself.
use crate::sound::{check, Samples};
use crate::{Error, Size, Sound};

const PCM: u16 = 1;
const FLOAT: u16 = 3;
/// The real format comes later, in the first two bytes of a longer number.
const EXTENSIBLE: u16 = 0xFFFE;
/// A program that writes into a pipe does not know the size before the end, and writes one that is about the biggest there is.
const UNKNOWN: usize = 0x7FFF_0000;

fn bad(text: impl Into<String>) -> Error {
    Error::Format(text.into())
}

#[derive(Debug, Clone, Copy)]
struct Format {
    kind: u16,
    channels: u16,
    rate: u32,
    bits: u16,
}

/// A WAV file that was understood. Its samples are not made yet, so that whoever has a limit can look at the size before.
#[derive(Debug, Clone, Copy)]
pub struct Wav<'a> {
    format: Format,
    /// Whole samples for all channels
    data: &'a [u8],
}

impl Wav<'_> {
    /// Reads 8, 16, 24 or 32 bits, or float with 32 or 64, and one or two channels.
    pub fn read(bytes: &[u8]) -> Result<Wav<'_>, Error> {
        read(bytes)
    }

    fn count(&self) -> usize {
        self.data.len() / usize::from(self.format.bits / 8)
    }

    /// What the sound will take
    pub fn size(&self) -> Size {
        let width = if self.format.bits <= 16 { size_of::<i16>() } else { size_of::<f32>() };
        let frames = self.count() / usize::from(self.format.channels);
        Size { bytes: self.count() * width, seconds: frames as f64 / f64::from(self.format.rate) }
    }

    pub fn sound(&self) -> Result<Sound, Error> {
        samples(&self.format, self.data)
    }
}

fn read(bytes: &[u8]) -> Result<Wav<'_>, Error> {
    let mut rest = match bytes {
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'A', b'V', b'E', rest @ ..] => rest,
        _ => return Err(bad(format!("this is no WAV file{}", guess(bytes)))),
    };
    let mut format = None;
    // Each turn takes at least the 8 bytes of a head away.
    while let Some((head, body)) = rest.split_first_chunk::<8>() {
        let [a, b, c, d, size @ ..] = *head;
        let size = u32::from_le_bytes(size) as usize;
        match &[a, b, c, d] {
            b"fmt " => format = Some(read_format(body.get(..size).ok_or_else(|| bad("the WAV file ends inside of its format"))?)?),
            b"data" => {
                let format = format.ok_or_else(|| bad("the WAV file has no format before its samples"))?;
                let data = match body.get(..size) {
                    Some(data) => data,
                    None if size >= UNKNOWN => body,
                    None => return Err(bad(format!("the WAV file is cut off: {} of its {size} bytes of sound are there", body.len()))),
                };
                // Half a frame at the end is dropped.
                let frame = usize::from(format.channels * (format.bits / 8));
                let wav = Wav { format, data: &data[..data.len() / frame * frame] };
                check(format.rate, format.channels.into(), wav.count())?;
                return Ok(wav);
            }
            _ => {}
        }
        // Parts begin at an even place.
        rest = size.checked_add(size % 2).and_then(|size| body.get(size..)).unwrap_or_default();
    }
    Err(bad("the WAV file has no samples in it"))
}

fn guess(bytes: &[u8]) -> &'static str {
    match bytes {
        [b'O', b'g', b'g', b'S', ..] => ", but Ogg: save it as WAV",
        [b'I', b'D', b'3', ..] | [0xFF, 0xE0..=0xFF, ..] => ", but MP3: save it as WAV",
        [b'f', b'L', b'a', b'C', ..] => ", but FLAC: save it as WAV",
        _ => "",
    }
}

fn read_format(part: &[u8]) -> Result<Format, Error> {
    let short = |at: usize| part.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let (Some(mut kind), Some(channels), Some(low), Some(high), Some(size), Some(bits)) =
        (short(0), short(2), short(4), short(6), short(12), short(14))
    else {
        return Err(bad("the format of the WAV file is too short"));
    };
    if kind == EXTENSIBLE {
        kind = short(24).ok_or_else(|| bad("the format of the WAV file is too short"))?;
    }
    if !matches!((kind, bits), (PCM, 8 | 16 | 24 | 32) | (FLOAT, 32 | 64)) {
        let what = match kind {
            PCM | FLOAT => format!("it has {bits} bits"),
            _ => format!("it is compressed, with number {kind}"),
        };
        return Err(bad(format!("a WAV file has 8, 16, 24 or 32 bits, or float, and {what}")));
    }
    let rate = u32::from(high) << 16 | u32::from(low);
    check(rate, channels.into(), 0)?;
    if size != channels * (bits / 8) {
        return Err(bad(format!("the format of the WAV file does not fit together: {channels} times {bits} bits are not {size} bytes")));
    }
    Ok(Format { kind, channels, rate, bits })
}

fn samples(format: &Format, data: &[u8]) -> Result<Sound, Error> {
    let samples = match (format.kind, format.bits) {
        (_, 8) => Samples::Short(data.iter().map(|b| (i16::from(*b) - 128) << 8).collect()),
        (_, 16) => Samples::Short(data.as_chunks().0.iter().map(|b| i16::from_le_bytes(*b)).collect()),
        (_, 24) => Samples::Float(data.as_chunks().0.iter().map(|[a, b, c]| whole([0, *a, *b, *c])).collect()),
        (PCM, _) => Samples::Float(data.as_chunks().0.iter().map(|b| whole(*b)).collect()),
        (_, 32) => Samples::Float(data.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect()),
        _ => Samples::Float(data.as_chunks().0.iter().map(|b| f64::from_le_bytes(*b) as f32).collect()),
    };
    Sound::new(format.rate, format.channels.into(), samples)
}

fn whole(bytes: [u8; 4]) -> f32 {
    i32::from_le_bytes(bytes) as f32 / 2_147_483_648.0
}
