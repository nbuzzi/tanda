use crate::*;

fn part(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = [&name[..], &(body.len() as u32).to_le_bytes(), body].concat();
    out.resize(out.len().next_multiple_of(2), 0);
    out
}

fn format(kind: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
    let size = channels.wrapping_mul(bits / 8);
    let mut out = vec![];
    [kind, channels].iter().for_each(|v| out.extend(v.to_le_bytes()));
    [rate, rate.wrapping_mul(size.into())].iter().for_each(|v| out.extend(v.to_le_bytes()));
    [size, bits].iter().for_each(|v| out.extend(v.to_le_bytes()));
    out
}

fn riff(parts: &[Vec<u8>]) -> Vec<u8> {
    let body = [b"WAVE".to_vec(), parts.concat()].concat();
    [b"RIFF".to_vec(), (body.len() as u32).to_le_bytes().to_vec(), body].concat()
}

fn wav(kind: u16, channels: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
    riff(&[part(b"fmt ", &format(kind, channels, rate, bits)), part(b"data", data)])
}

fn frames(bytes: &[u8]) -> Vec<[f32; 2]> {
    let sound = Sound::from_wav(bytes).unwrap();
    (0..sound.frames()).map(|i| sound.frame(i)).collect()
}

fn why(bytes: &[u8]) -> String {
    Sound::from_wav(bytes).unwrap_err().to_string()
}

#[test]
fn all_kinds_of_samples() {
    let same = |values: &[f32]| values.iter().map(|v| [*v; 2]).collect::<Vec<_>>();
    assert_eq!(frames(&wav(1, 1, 8000, 8, &[0, 128, 192])), same(&[-1.0, 0.0, 0.5]));
    assert_eq!(frames(&wav(1, 1, 8000, 16, &[0, 0x80, 0, 0, 0, 0x40, 1, 0])), same(&[-1.0, 0.0, 0.5, 1.0 / 32768.0]));
    assert_eq!(frames(&wav(1, 1, 8000, 24, &[0, 0, 0x80, 0, 0, 0x40, 1, 0, 0])), same(&[-1.0, 0.5, 1.0 / 8_388_608.0]));
    assert_eq!(frames(&wav(1, 1, 8000, 32, &[0, 0, 0, 0x80, 0, 0, 0, 0x40])), same(&[-1.0, 0.5]));
    let float = [0.25f32, -1.5].map(f32::to_le_bytes).concat();
    assert_eq!(frames(&wav(3, 1, 8000, 32, &float)), same(&[0.25, -1.5]));
    let double = [0.25f64, -1.5].map(f64::to_le_bytes).concat();
    assert_eq!(frames(&wav(3, 1, 8000, 64, &double)), same(&[0.25, -1.5]));
    assert_eq!(frames(&wav(1, 2, 8000, 8, &[0, 128, 192, 0])), [[-1.0, 0.0], [0.5, -1.0]]);
    let sound = Sound::from_wav(&wav(1, 2, 44_100, 16, &[0; 44_100 * 4])).unwrap();
    assert_eq!((sound.rate(), sound.channels(), sound.frames(), sound.seconds()), (44_100, 2, 44_100, 1.0));
}

#[test]
fn other_parts_are_passed_over() {
    let format = part(b"fmt ", &format(1, 1, 8000, 8));
    let file = riff(&[part(b"LIST", b"odd"), format, part(b"fact", &[0; 4]), part(b"data", &[192]), part(b"id3 ", &[7; 9])]);
    assert_eq!(frames(&file), [[0.5; 2]]);
}

#[test]
fn the_longer_format() {
    let long = |kind: u16| {
        let mut f = format(0xFFFE, 1, 8000, 16);
        f.extend([22, 0, 16, 0, 4, 0, 0, 0]);
        f.extend(kind.to_le_bytes());
        f.extend([0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
        riff(&[part(b"fmt ", &f), part(b"data", &[0, 0x40])])
    };
    assert_eq!(frames(&long(1)), [[0.5; 2]]);
    assert_eq!(why(&long(85)), "a WAV file has 8, 16, 24 or 32 bits, or float, and it is compressed, with number 85");
    let short = riff(&[part(b"fmt ", &format(0xFFFE, 1, 8000, 16)), part(b"data", &[0, 0x40])]);
    assert_eq!(why(&short), "the format of the WAV file is too short");
}

#[test]
fn a_size_that_nobody_knew_goes_to_the_end() {
    for size in [u32::MAX, 0x7FFF_FFFF, 0x7FFF_F000] {
        let mut file = wav(1, 1, 8000, 8, &[192, 192, 192, 192]);
        let at = file.len() - 8;
        file[at..at + 4].copy_from_slice(&size.to_le_bytes());
        assert_eq!(frames(&file).len(), 4, "{size:x}");
    }
}

#[test]
fn sizes_that_lie_are_errors() {
    let file = wav(1, 1, 8000, 16, &[1; 100]);
    assert_eq!(why(&file[..file.len() - 40]), "the WAV file is cut off: 60 of its 100 bytes of sound are there");
    let mut file = wav(1, 1, 8000, 8, &[0; 10]);
    file[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(why(&file), "the WAV file ends inside of its format");
    // A part that is longer than the file, and nothing after it
    let mut file = riff(&[part(b"LIST", &[0; 4]), part(b"fmt ", &format(1, 1, 8000, 8)), part(b"data", &[0; 4])]);
    file[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(why(&file), "the WAV file has no samples in it");
    // The size of the whole file is not even looked at.
    let mut file = wav(1, 1, 8000, 8, &[192]);
    file[4..8].copy_from_slice(&3u32.to_le_bytes());
    assert_eq!(frames(&file), [[0.5; 2]]);
}

#[test]
fn numbers_that_cannot_be() {
    let with = |kind, channels, rate, bits| why(&wav(kind, channels, rate, bits, &[0; 64]));
    for rate in [0, 99, 768_001, u32::MAX] {
        assert_eq!(with(1, 1, rate, 16), format!("a sound has 100 to 768000 samples a second, and this one has {rate}"));
    }
    for channels in [0, 3, 6, u16::MAX] {
        assert_eq!(with(1, channels, 8000, 16), format!("a sound has one or two channels, and this one has {channels}"));
    }
    for (kind, bits, what) in [
        (1, 0, "it has 0 bits"),
        (1, 12, "it has 12 bits"),
        (1, 64, "it has 64 bits"),
        (3, 16, "it has 16 bits"),
        (2, 4, "it is compressed, with number 2"),
        (0, 16, "it is compressed, with number 0"),
    ] {
        assert_eq!(with(kind, 1, 8000, bits), format!("a WAV file has 8, 16, 24 or 32 bits, or float, and {what}"));
    }
    let mut file = wav(1, 2, 8000, 16, &[0; 64]);
    file[32] = 7;
    assert_eq!(why(&file), "the format of the WAV file does not fit together: 2 times 16 bits are not 7 bytes");
}

#[test]
fn what_is_no_wav() {
    for (bytes, end) in [
        (&b""[..], ""),
        (b"RIFF", ""),
        (b"RIFF\0\0\0\0AVI ", ""),
        (b"OggS....", ", but Ogg: save it as WAV"),
        (b"ID3\x04", ", but MP3: save it as WAV"),
        (&[0xFF, 0xFB, 0x90], ", but MP3: save it as WAV"),
        (b"fLaC", ", but FLAC: save it as WAV"),
    ] {
        assert_eq!(why(bytes), format!("this is no WAV file{end}"));
    }
    assert_eq!(why(b"RIFF\0\0\0\0WAVE"), "the WAV file has no samples in it");
    assert_eq!(why(&riff(&[part(b"data", &[0; 4])])), "the WAV file has no format before its samples");
}

#[test]
fn an_empty_one_and_half_a_frame() {
    assert_eq!(frames(&wav(1, 2, 8000, 16, &[])), [[0.0; 2]; 0]);
    assert_eq!(frames(&wav(1, 2, 8000, 16, &[0, 0x40, 0, 0x40, 9, 9, 9])), [[0.5; 2]]);
}

#[test]
fn what_is_no_number_is_silence() {
    let samples = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, -1e9, 0.5].map(f32::to_le_bytes).concat();
    let mono = [0.0, 0.0, 0.0, 8.0, -8.0, 0.5].map(|v| [v; 2]);
    assert_eq!(frames(&wav(3, 1, 8000, 32, &samples)), mono);
    assert_eq!(frames(&wav(3, 1, 8000, 64, &f64::MAX.to_le_bytes())), [[0.0; 2]]);
}

/// Broken in every place, and cut at every length: no panic, and never more samples than there are bytes
#[test]
fn broken_files() {
    let float = [0.5f32; 16].map(f32::to_le_bytes).concat();
    let files = [wav(1, 2, 44_100, 16, &[7; 64]), wav(3, 1, 8000, 32, &float), wav(1, 1, 8000, 24, &[1; 63])];
    let look = |bytes: &[u8]| {
        if let Ok(sound) = Sound::from_wav(bytes) {
            assert!(sound.frames() * sound.channels() <= bytes.len());
            let (mut player, mut remote) = Player::without_device();
            player.play(&sound, Play { repeat: true, ..Play::default() }).unwrap();
            assert!(remote.take(100).iter().all(|s| s.abs() <= 1.0));
        }
    };
    for file in files {
        for len in 0..file.len() {
            look(&file[..len]);
        }
        for at in 0..file.len() {
            for value in [0, 1, 0x7F, 0x80, 0xFF, file[at] ^ 1] {
                let mut broken = file.clone();
                broken[at] = value;
                look(&broken);
            }
        }
    }
}

#[test]
fn many_small_parts_take_no_more_time_than_their_bytes() {
    let mut parts = vec![part(b"junk", &[]); 1 << 20];
    parts.extend([part(b"fmt ", &format(1, 1, 8000, 8)), part(b"data", &[192])]);
    assert_eq!(frames(&riff(&parts)), [[0.5; 2]]);
}

#[test]
fn samples_from_the_program() {
    let limit = |rate, channels, samples| matches!(Sound::from_samples(rate, channels, samples), Err(Error::Limit(_)));
    assert!(limit(48_000, 2, vec![0.0; 3]) && limit(0, 1, vec![]) && limit(48_000, 0, vec![]) && limit(48_000, 3, vec![0.0; 3]));
    let sound = Sound::from_samples(48_000, 2, vec![0.5, f32::NAN, 1e30, -0.5]).unwrap();
    assert_eq!([sound.frame(0), sound.frame(1), sound.frame(2)], [[0.5, 0.0], [8.0, -0.5], [0.0, 0.0]]);
    assert!(crate::sound::check(48_000, 2, MAX_SAMPLES).is_ok() && crate::sound::check(48_000, 2, MAX_SAMPLES + 1).is_err());
}

#[test]
fn says_what_it_takes_in_memory() {
    assert_eq!(Sound::tone(Tone::new(Wave::Sine, 440.0, 1.0)).unwrap().bytes(), 96_000);
    assert_eq!(Sound::from_samples(100, 2, vec![0.0; 6]).unwrap().bytes(), 24);
}

#[test]
fn the_size_is_known_before() {
    for (kind, channels, bits) in [(1, 1, 8), (1, 2, 16), (1, 2, 24), (1, 1, 32), (3, 2, 32), (3, 1, 64)] {
        // Half a frame too much
        let file = wav(kind, channels, 8000, bits, &vec![0; 4807]);
        let wav = Wav::read(&file).unwrap();
        let sound = wav.sound().unwrap();
        assert_eq!(wav.size(), Size { bytes: sound.bytes(), seconds: sound.seconds() }, "{kind} {channels} {bits}");
    }
    let empty = wav(1, 1, 8000, 8, &[]);
    assert_eq!(Wav::read(&empty).unwrap().size(), Size { bytes: 0, seconds: 0.0 });
    for seconds in [0.000_001, 0.1, 0.123_456, 60.0] {
        let tone = Tone::new(Wave::Square, 440.0, seconds);
        let sound = Sound::tone(tone).unwrap();
        assert_eq!(tone.size(), Ok(Size { bytes: sound.bytes(), seconds: sound.seconds() }));
    }
    let long = Tone::new(Wave::Square, 440.0, 61.0);
    assert_eq!(long.size().unwrap_err(), Sound::tone(long).unwrap_err());
}
