//! The data of the image: that of the module, then the addresses of the runtime, then what the code needs, such as constants.
use crate::{Fix, To};
use std::collections::HashMap;
use tanda_ir::{Item, Module};

#[derive(Debug, Default)]
pub struct Pool {
    pub bytes: Vec<u8>,
    /// Addresses in the data. Those of code have the number of a function, until all of them are known.
    pub fixes: Vec<Fix>,
    /// Cells with the address of a block: where, the function, bytes from its beginning
    pub blocks: Vec<(u32, u32, u32)>,
    /// Where each `Module::data` begins
    pub data: Vec<u32>,
    /// Where the address of each function of the runtime is
    pub runtime: Vec<u32>,
    words: HashMap<u64, u32>,
    pairs: HashMap<u64, u32>,
}

pub fn pool(module: &Module) -> Result<Pool, String> {
    let mut p = Pool::default();
    let mut at = 0;
    for data in &module.data {
        p.data.push(u32::try_from(at).map_err(|_| "the data is too large")?);
        at = (at + data.size()).next_multiple_of(16);
    }
    if at > i32::MAX as usize / 2 {
        return Err("the data is too large".into());
    }
    for (data, from) in module.data.iter().zip(p.data.clone()) {
        p.bytes.resize(from as usize, 0);
        for item in &data.items {
            let at = p.bytes.len() as u32;
            let word = match item {
                Item::Bytes(bytes) => {
                    p.bytes.extend(bytes);
                    continue;
                }
                Item::I64(x) => *x as u64,
                Item::F64(bits) => *bits,
                Item::Code(f) => {
                    p.fixes.push(Fix { at, to: To::Code(*f) });
                    0
                }
                Item::Data(d) => {
                    p.fixes.push(Fix { at, to: To::Data(p.data[*d as usize]) });
                    0
                }
            };
            p.bytes.extend(word.to_le_bytes());
        }
    }
    for i in 0..module.runtime.len() {
        let at = p.room(8, 16);
        p.runtime.push(at);
        p.fixes.push(Fix { at, to: To::Runtime(i as u32) });
    }
    Ok(p)
}

impl Pool {
    pub fn room(&mut self, bytes: usize, align: usize) -> u32 {
        let at = self.bytes.len().next_multiple_of(align);
        self.bytes.resize(at + bytes, 0);
        at as u32
    }

    /// 8 bytes with this content
    pub fn word(&mut self, bits: u64) -> u32 {
        if let Some(at) = self.words.get(&bits) {
            return *at;
        }
        let at = self.room(8, 8);
        self.bytes[at as usize..][..8].copy_from_slice(&bits.to_le_bytes());
        self.words.insert(bits, at);
        at
    }

    /// 16 bytes: this word twice, at an address that 16 divides
    pub fn pair(&mut self, bits: u64) -> u32 {
        if let Some(at) = self.pairs.get(&bits) {
            return *at;
        }
        let at = self.room(16, 16);
        self.bytes[at as usize..][..8].copy_from_slice(&bits.to_le_bytes());
        self.bytes[at as usize + 8..][..8].copy_from_slice(&bits.to_le_bytes());
        self.pairs.insert(bits, at);
        at
    }
}
