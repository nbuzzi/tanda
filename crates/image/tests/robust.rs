//! No bytes may break a reader, whatever they are: random bytes, and good files with random damage. A reader may refuse them, but it
//! never panics, never goes on for ever, and never gives more than the limits allow. The numbers come from a small generator with a
//! fixed seed, so every run tries the same.
mod common;
use common::{bytes, hex, lines, Random};
use tanda_image::flate::{crc32, inflate, inflate_part, zlib};
use tanda_image::{png, Limits};

const SMALL: Limits = Limits { side: 80, pixels: 3000, file_bytes: 100_000 };

/// Reads the bytes as PNG and checks what must be true of every answer.
fn sound(file: &[u8]) -> bool {
    match png::decode_with(file, &SMALL) {
        Ok(picture) => {
            let (width, height) = (picture.width(), picture.height());
            assert!(width >= 1 && height >= 1 && width <= SMALL.side && height <= SMALL.side);
            assert!(u64::from(width) * u64::from(height) <= SMALL.pixels);
            assert_eq!(picture.rgba().len() as u64, u64::from(width) * u64::from(height) * 4);
            true
        }
        Err(error) => {
            let text = error.to_string();
            assert!(!text.is_empty() && !text.contains('\n') && text.len() < 250, "{text:?}");
            false
        }
    }
}

/// Unpacks the bytes in each way, with a limit, and checks that the limit holds.
fn sound_data(data: &[u8], limit: usize) {
    for out in [zlib::decode(data, limit), inflate(data, limit), inflate_part(data, limit).map(|(out, _)| out)].into_iter().flatten() {
        assert!(out.len() <= limit);
    }
    if let Ok((_, used)) = inflate_part(data, limit) {
        assert!(used <= data.len());
    }
}

/// Changes some bytes, cuts, repeats or adds, as a bad disk or a hostile hand would.
fn damage(random: &mut Random, data: &mut Vec<u8>) {
    for _ in 0..1 + random.below(3) {
        if data.is_empty() {
            data.push(random.below(256) as u8);
        }
        let at = random.below(data.len());
        match random.below(8) {
            0 => data[at] = random.below(256) as u8,
            1 => data[at] ^= 1 << random.below(8),
            2 => data[at] = [0, 1, 0x7F, 0x80, 0xFF][random.below(5)],
            3 => data.truncate(at),
            4 => data.insert(at, random.below(256) as u8),
            5 => drop(data.remove(at)),
            6 => {
                let end = (at + random.below(40)).min(data.len());
                let piece = data[at..end].to_vec();
                data.splice(at..at, piece);
            }
            _ => {
                let end = (at + 1 + random.below(8)).min(data.len());
                data[at..end].fill(if random.below(2) == 0 { 0 } else { 0xFF });
            }
        }
    }
}

/// The chunks of a good file: each name and body.
fn chunks(file: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let (mut at, mut all) = (8, Vec::new());
    while at < file.len() {
        let length = u32::from_be_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        all.push((file[at + 4..at + 8].to_vec(), file[at + 8..at + 8 + length].to_vec()));
        at += 12 + length;
    }
    all
}

/// A file from chunks, with the CRC of each as it has to be: so damage in a chunk gets past the first check.
fn file(chunks: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    for (name, body) in chunks {
        file.extend_from_slice(&(body.len() as u32).to_be_bytes());
        file.extend_from_slice(name);
        file.extend_from_slice(body);
        file.extend_from_slice(&crc32(&[&name[..], &body[..]].concat()).to_be_bytes());
    }
    file
}

fn good_files() -> Vec<Vec<u8>> {
    let names = lines("png/manifest.txt");
    let names = names.iter().filter_map(|line| line.strip_prefix("ok ")).map(|rest| rest.split_once(' ').unwrap().0);
    names.filter(|name| !name.starts_with("big-idat-bytes")).map(|name| bytes(&format!("png/{name}"))).collect()
}

#[test]
fn random_bytes() {
    let mut random = Random(0x5EED);
    for round in 0..20_000 {
        let n = random.below(if round % 50 == 0 { 3000 } else { 120 });
        let mut data = random.bytes(n);
        sound_data(&data, 4096);
        sound(&data);
        // Behind a good signature, and behind a good signature and the head of a small picture
        let mut behind = b"\x89PNG\r\n\x1a\n".to_vec();
        behind.extend_from_slice(&data);
        sound(&behind);
        let head = (b"IHDR".to_vec(), vec![0, 0, 0, 1 + n as u8 % 9, 0, 0, 0, 1 + round as u8 % 7, 8, [0, 2, 3, 4, 6][round % 5], 0, 0, 0]);
        let mut behind = file(std::slice::from_ref(&head));
        behind.extend_from_slice(&data);
        sound(&behind);
        // As the data of a picture, with the wrapper of zlib around it when the round is even
        if round % 2 == 0 {
            data.splice(0..0, [0x78, 0x9C]);
        }
        sound(&file(&[head, (b"IDAT".to_vec(), data), (b"IEND".to_vec(), vec![])]));
    }
}

#[test]
fn good_files_with_damage() {
    let mut random = Random(0xDA4A6E);
    let files = good_files();
    let (mut read, mut refused) = (0, 0);
    for round in 0..40_000 {
        let good = &files[random.below(files.len())];
        let mut bad = good.clone();
        match round % 4 {
            // Anywhere in the file: mostly the CRC of a chunk finds it
            0 => damage(&mut random, &mut bad),
            // Inside of one chunk, and the CRC is made right again
            1 | 2 => {
                let mut all = chunks(good);
                let which = random.below(all.len());
                damage(&mut random, &mut all[which].1);
                if round % 8 == 1 {
                    let other = random.below(all.len());
                    all.swap(which, other);
                }
                bad = file(&all);
            }
            // Inside of the pixels before they are packed, so that the checksum of zlib is right too
            _ => {
                let mut all = chunks(good);
                let data: Vec<u8> = all.iter().filter(|(name, _)| name == b"IDAT").flat_map(|(_, body)| body.clone()).collect();
                let mut raw = zlib::decode(&data, 1 << 20).unwrap();
                damage(&mut random, &mut raw);
                all.retain(|(name, _)| name != b"IDAT");
                let end = all.len() - 1;
                all.insert(end, (b"IDAT".to_vec(), zlib::encode(&raw)));
                bad = file(&all);
            }
        }
        if sound(&bad) {
            read += 1;
        } else {
            refused += 1;
        }
    }
    // Both happen: damage that the reader has to find, and damage that only changes colors
    assert!(read > 1000 && refused > 10_000, "{read} read, {refused} refused");
}

#[test]
fn good_streams_with_damage() {
    let mut random = Random(0xF1A7E);
    let streams: Vec<Vec<u8>> = lines("flate/manifest.txt").iter().map(|line| hex(line.rsplit_once(' ').unwrap().1)).collect();
    for _ in 0..60_000 {
        let mut bad = streams[random.below(streams.len())].clone();
        damage(&mut random, &mut bad);
        sound_data(&bad, 5000);
        sound_data(&bad[2.min(bad.len())..], 5000);
    }
}

#[test]
fn a_block_that_says_much_and_has_little() {
    // The head of a block with codes of its own, cut at every bit, and then with every byte that could follow
    let stream = hex(lines("flate/manifest.txt")[62].rsplit_once(' ').unwrap().1);
    for end in 0..stream.len().min(80) {
        for last in 0..=255u8 {
            let mut bad = stream[..end].to_vec();
            bad.push(last);
            sound_data(&bad, 5000);
        }
    }
}
