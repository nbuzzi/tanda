//! From the IR to the code of x86-64 processors: chooses instructions, gives out registers, writes the bytes. docs/ir.md says how the
//! functions call each other and how the runtime is reached.
//!
//! ```text
//! info ──> live ──> regs ──> emit ──> bytes
//! ```
//!
//! Before that, `branches` turns some short jumps into numbers, and `bare` finds the ways that need no frame. `info` puts the blocks in order and finds what needs no register, `live` finds from where to where the others are needed, `regs`
//! gives them registers or places in the frame, `emit` chooses the instructions, and `enc` knows their bytes. The same module always
//! gives the same bytes.
mod bare;
mod branches;
mod divide;
mod emit;
pub mod enc;
mod info;
mod live;
mod moves;
mod regs;

use enc::{Asm, Label};
use info::Info;
use regs::Regs;
use std::collections::HashMap;
use tanda_ir::{Block, Func, Module, Op, Static, ASCII, ITEMS};

/// Finished code. It works at any place in memory, as long as the constants are where `constants_at` says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Image {
    pub code: Vec<u8>,
    /// Only read, never run. Begins at a multiple of 16.
    pub constants: Vec<u8>,
    /// So many bytes after the beginning of the code: the next multiple of `PAGE`
    pub constants_at: u32,
    /// For each function, where its code begins. Function values have this address.
    pub funcs: Vec<u32>,
    /// For each of `Module::exports`, what the runtime calls: `extern "sysv64" fn(context) -> status`
    pub exports: Vec<u32>,
    /// For each static, where its block begins in `constants`
    pub statics: Vec<u32>,
    /// Where the blocks of each function begin, for who looks at the code
    pub blocks: Vec<Vec<(u32, Block)>>,
}

/// Code and constants are in different pages, so that the one can be run and the other cannot.
pub const PAGE: u32 = 4096;

/// The count of a constant block. It is never changed, and adding or taking a few would leave it below 0.
const CONSTANT: i64 = i64::MIN / 2;

/// What is only read
pub(crate) struct Constants {
    bytes: Vec<u8>,
    texts: Vec<u32>,
    floats: HashMap<u64, u32>,
    tables: Vec<(u32, Vec<Label>)>,
}

impl Constants {
    // These are first: 16 bytes for the sign of a float, and 16 for everything else.
    const SIGN: u32 = 0;
    const NO_SIGN: u32 = 16;

    fn new(module: &Module) -> Constants {
        let mut bytes = Vec::new();
        for half in [1 << 63, 0, (1u64 << 63) - 1, 0] {
            bytes.extend_from_slice(&half.to_le_bytes());
        }
        let mut texts = Vec::new();
        for Static::Text(block, text) in &module.statics {
            bytes.resize(bytes.len().next_multiple_of(16), 0);
            texts.push(bytes.len() as u32);
            let marks = if text.is_ascii() { ASCII } else { 0 };
            let len = text.len() as u64;
            bytes.extend_from_slice(&CONSTANT.to_le_bytes());
            bytes.extend_from_slice(&block.to_le_bytes());
            bytes.extend_from_slice(&marks.to_le_bytes());
            bytes.extend_from_slice(&len.to_le_bytes());
            bytes.extend_from_slice(&len.to_le_bytes());
            debug_assert_eq!(bytes.len() as u32, texts[texts.len() - 1] + ITEMS);
            bytes.extend_from_slice(text);
        }
        Constants { bytes, texts, floats: HashMap::new(), tables: Vec::new() }
    }

    fn float(&mut self, bits: u64) -> u32 {
        if let Some(at) = self.floats.get(&bits) {
            return *at;
        }
        self.bytes.resize(self.bytes.len().next_multiple_of(8), 0);
        let at = self.bytes.len() as u32;
        self.bytes.extend_from_slice(&bits.to_le_bytes());
        self.floats.insert(bits, at);
        at
    }

    /// 4 bytes for each label: how far it is from the table
    fn table(&mut self, labels: Vec<Label>) -> u32 {
        self.bytes.resize(self.bytes.len().next_multiple_of(4), 0);
        let at = self.bytes.len() as u32;
        self.bytes.resize(self.bytes.len() + 4 * labels.len(), 0);
        self.tables.push((at, labels));
        at
    }
}

/// What whoever runs the code promises
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Options {
    /// The stack is large enough for as many calls inside of each other as the depth allows, so `enter` does not look at it.
    pub enough_stack: bool,
}

/// `module` has to be one that `ir::verify` accepts.
pub fn compile(module: &Module) -> Image {
    compile_with(module, Options::default())
}

pub fn compile_with(module: &Module, options: Options) -> Image {
    let mut asm = Asm::default();
    let mut constants = Constants::new(module);
    let mut funcs = Vec::new();
    let mut blocks = Vec::new();
    // Functions whose address is taken get an entry as well, and the way to it stands before them (docs/ir.md, "Calling back").
    let mut taken = vec![false; module.funcs.len()];
    for inst in module.funcs.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.insts) {
        if let Op::Func(f) = inst.op {
            taken[f as usize] = true;
        }
    }
    for (i, func) in module.funcs.iter().enumerate() {
        asm.align(16);
        if taken[i] {
            asm.code.extend_from_slice(&[0xcc; 16]);
        }
        funcs.push(asm.at());
        let changed = branches::without_jumps(func);
        let func = changed.as_ref().unwrap_or(func);
        let bare = bare::split(func).and_then(|bare| {
            let info = info::look(&bare.func);
            let live = live::look(&bare.func, &info);
            let regs = regs::give(&bare.func, &info, &live, Some(&bare.blocks))?;
            Some((bare, info, regs))
        });
        let mut write = |func: &Func, info: &Info, regs: &Regs, bare: &[bool]| {
            emit::function(emit::Work { module, func, info, regs, bare, options }, &mut asm, &mut constants)
        };
        blocks.push(match &bare {
            Some((bare, info, regs)) => write(&bare.func, info, regs, &bare.blocks),
            None => {
                let info = info::look(func);
                let live = live::look(func, &info);
                let regs = regs::give(func, &info, &live, None).expect("whoever gets no register gets a place in the frame");
                write(func, &info, &regs, &vec![false; func.blocks.len()])
            }
        });
    }
    let mut entries = vec![0; module.funcs.len()];
    for f in module.exports.iter().copied().chain((0..module.funcs.len() as u32).filter(|f| taken[*f as usize])) {
        if entries[f as usize] == 0 {
            asm.align(16);
            entries[f as usize] = asm.at();
            emit::stub(&module.funcs[f as usize], f, &mut asm);
        }
    }
    for f in (0..module.funcs.len()).filter(|f| taken[*f]) {
        let far = i64::from(entries[f]) - i64::from(funcs[f]);
        let end = funcs[f] as usize;
        asm.code[end - 8..end].copy_from_slice(&far.to_le_bytes());
    }
    let exports = module.exports.iter().map(|f| entries[*f as usize]).collect();
    let constants_at = asm.at().next_multiple_of(PAGE);
    asm.fill(&funcs, constants_at);
    let Constants { mut bytes, texts, tables, .. } = constants;
    for (at, labels) in tables {
        for (i, label) in labels.into_iter().enumerate() {
            let far = i64::from(asm.place(label)) - i64::from(constants_at + at);
            let to = at as usize + 4 * i;
            bytes[to..to + 4].copy_from_slice(&(far as i32).to_le_bytes());
        }
    }
    Image { code: asm.code, constants: bytes, constants_at, funcs, exports, statics: texts, blocks }
}

impl Image {
    /// The names of what begins at a place of the code, one on each line
    pub fn marks_at(&self, module: &Module, at: u32) -> String {
        let mut text = String::new();
        for (i, (from, func)) in self.funcs.iter().zip(&module.funcs).enumerate() {
            if *from == at {
                text += &format!("\nf{i} \"{}\":\n", func.name.escape_debug());
            }
            // Blocks that are written as nothing begin where the next one does.
            for (_, b) in self.blocks[i].iter().filter(|(from, _)| *from == at) {
                text += &format!("b{b}:\n");
            }
        }
        for (from, f) in self.exports.iter().zip(&module.exports) {
            if *from == at {
                text += &format!("\nexport f{f}:\n");
            }
        }
        text
    }

    /// The bytes of the code, 16 on a line, with the names of functions and blocks between them
    pub fn listing(&self, module: &Module) -> String {
        let mut text = String::new();
        let mut on_line = 0;
        for (at, byte) in self.code.iter().enumerate() {
            let marks = self.marks_at(module, at as u32);
            if on_line == 16 || (on_line > 0 && !marks.is_empty()) {
                text.push('\n');
                on_line = 0;
            }
            text += &marks;
            if on_line == 0 {
                text += &format!("  {at:6x} ");
            }
            text += &format!(" {byte:02x}");
            on_line += 1;
        }
        text.push('\n');
        text
    }
}
