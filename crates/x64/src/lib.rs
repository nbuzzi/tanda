//! From the IR to machine code for x86-64: which instructions, which registers, which bytes.
//!
//! **Owner: the backend agent.** It knows nothing about Tanda. docs/ir.md says what each instruction means, the first lines of
//! `crates/rt/src/abi.rs` have the convention of both systems.
//!
//! ```text
//! ir ──facts, select──> machine (registers without a place) ──order, allocate──> machine ──emit──> bytes ──load──> memory
//! ```
//!
//! `convention.rs` says which registers mean something everywhere. Only SSE2 is needed, which every x86-64 has.
//!
//! The image is one block of memory: the code, then, at the next multiple of `PAGE`, the data. Code finds data by its distance, and calls
//! the runtime through cells in the data. So nothing in the code depends on where it is loaded, all places that do are in the data
//! (`Object::fixes`), and the code is never written after it was copied. The same bytes go into a file later.
use encode::{Goal, Rel};
use tanda_ir::{Module, Op};

mod allocate;
mod convention;
mod emit;
pub mod encode;
mod facts;
pub mod load;
mod machine;
mod order;
mod pool;
mod select;

/// The data begins at a multiple of this. No system that is supported has smaller pages.
pub const PAGE: usize = 4096;

/// Whose C convention the doors have and the runtime is called with
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Windows,
    /// Linux, macOS and others
    SystemV,
}

impl System {
    /// The one that this program runs on
    pub fn here() -> System {
        if cfg!(windows) {
            System::Windows
        } else {
            System::SystemV
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Object {
    pub code: Vec<u8>,
    /// `Module::data` and the cells for the runtime, and constants if the backend likes
    pub data: Vec<u8>,
    /// Cells of 8 bytes in the data that get an address when it is loaded
    pub fixes: Vec<Fix>,
    /// Where each function of `Module::doors` can be entered, in bytes from the beginning of the code. docs/ir.md, "From outside", has the
    /// signature.
    pub doors: Vec<u32>,
    /// Where each function begins, for looking at the code
    pub funcs: Vec<u32>,
    /// For Windows, empty on other systems: where the table of functions is in the code, 12 bytes for each, and how many there are.
    /// `load` tells the system about it, so that debuggers, profilers and the text of a panic can walk over our frames.
    pub unwind: (u32, u32),
    /// The most bytes of the stack that one call of any function takes, with everything: return address, saved registers, arguments
    pub frame: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fix {
    /// Bytes from the beginning of the data, a multiple of 8
    pub at: u32,
    pub to: To,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum To {
    /// So many bytes from the beginning of the code
    Code(u32),
    /// So many bytes from the beginning of the data
    Data(u32),
    /// The function at this position in `Module::runtime`
    Runtime(u32),
}

impl Object {
    /// Bytes from the beginning of the image to the data
    pub fn data_at(&self) -> usize {
        self.code.len().next_multiple_of(PAGE)
    }
}

/// The module has passed `tanda_ir::verify`. An error is something that is too large for this backend, never an instruction that it does
/// not know.
pub fn compile(module: &Module, system: System) -> Result<Object, String> {
    let mut pool = pool::pool(module)?;
    let pins = convention::pins(module);
    let all = convention::usable(pins);
    // What each function changes, once it is known. Until then a call loses everything.
    let mut kills = vec![all; module.funcs.len()];
    let mut out = Object { funcs: vec![0; module.funcs.len()], ..Object::default() };
    let mut rels: Vec<Rel> = vec![];
    let mut frames: Vec<(u32, u32, emit::Unwind)> = vec![];
    for f in callees_first(module) {
        let what = |msg: String| format!("@{}: {msg}", module.funcs[f as usize].name);
        let mut func = module.funcs[f as usize].clone();
        facts::recover(&mut func, module);
        let facts = facts::facts(&func, module);
        let mut code = select::select(module, &func, &facts, &mut pool, pins, convention::outside(system)).map_err(what)?;
        for ins in code.blocks.iter_mut().flat_map(|b| &mut b.ins) {
            if let machine::Ins::Call { to: machine::Callee::Func(g), kills: lost, .. } = ins {
                *lost = kills[*g as usize];
            }
        }
        order::split(&mut code);
        let order = order::order(&code);
        let placed = allocate::allocate(code, &order, pins).map_err(what)?;
        let done = emit::function(f, &placed.code, &order, &func.slots, placed.slots, &mut pool).map_err(what)?;
        let mut writes = placed.writes & all;
        if done.frame >= emit::PROBE {
            writes |= 1 << encode::RBP | 1 << encode::R12;
        }
        kills[f as usize] = writes;
        out.funcs[f as usize] = add(&mut out, &mut rels, &mut frames, done)?;
    }
    for f in &module.doors {
        let done = emit::door(*f, &module.funcs[*f as usize].sig(), kills[*f as usize], pins, system);
        let at = add(&mut out, &mut rels, &mut frames, done)?;
        out.doors.push(at);
    }
    if system == System::Windows {
        unwind(&mut out, &frames);
    }

    let data_at = out.data_at();
    if data_at + pool.bytes.len() > i32::MAX as usize {
        return Err("the program is too large".into());
    }
    for rel in rels {
        let to = match rel.to {
            Goal::Data(at) => data_at as i64 + at as i64,
            Goal::Func(f) => out.funcs[f as usize] as i64,
        };
        let distance = to + rel.plus as i64 - (rel.at + rel.tail) as i64;
        let distance = i32::try_from(distance).map_err(|_| "the program is too large")?;
        out.code[rel.at as usize..][..4].copy_from_slice(&distance.to_le_bytes());
    }
    for fix in &mut pool.fixes {
        if let To::Code(f) = fix.to {
            fix.to = To::Code(out.funcs[f as usize]);
        }
    }
    pool.fixes.extend(pool.blocks.iter().map(|(at, f, block)| Fix { at: *at, to: To::Code(out.funcs[*f as usize] + block) }));
    (out.data, out.fixes) = (pool.bytes, pool.fixes);
    Ok(out)
}

/// Every function behind those that it calls, as far as they do not call each other.
fn callees_first(module: &Module) -> Vec<u32> {
    let calls = |f: u32| -> Vec<u32> {
        let insts = module.funcs[f as usize].blocks.iter().flat_map(|b| &b.insts);
        insts.filter_map(|i| if let Op::Call(g, _) = i.op { Some(g) } else { None }).collect()
    };
    let mut seen = vec![false; module.funcs.len()];
    let mut order = vec![];
    for f in 0..module.funcs.len() as u32 {
        if std::mem::replace(&mut seen[f as usize], true) {
            continue;
        }
        let mut open = vec![(f, calls(f))];
        while let Some((f, left)) = open.last_mut() {
            match left.pop() {
                Some(g) => {
                    if !std::mem::replace(&mut seen[g as usize], true) {
                        open.push((g, calls(g)));
                    }
                }
                None => {
                    order.push(*f);
                    open.pop();
                }
            }
        }
    }
    order
}

/// Puts a function at the end of the code. Gives its beginning.
fn add(out: &mut Object, rels: &mut Vec<Rel>, frames: &mut Vec<(u32, u32, emit::Unwind)>, done: emit::Done) -> Result<u32, String> {
    let start = out.code.len().next_multiple_of(32);
    if start + done.code.bytes.len() > i32::MAX as usize {
        return Err("the program is too large".into());
    }
    // `int3` between the functions: whoever gets there stops.
    out.code.resize(start, 0xcc);
    out.code.extend(&done.code.bytes);
    rels.extend(done.code.rels.iter().map(|r| Rel { at: r.at + start as u32, ..*r }));
    out.frame = out.frame.max(done.frame);
    frames.push((start as u32, out.code.len() as u32, done.unwind));
    Ok(start as u32)
}

/// The tables of Windows, "x64 exception handling": for each function its beginning, its end and what its first instructions did to the
/// stack. They lie behind the code and are only read. No language needs them here, because nothing is ever thrown through our frames.
fn unwind(out: &mut Object, frames: &[(u32, u32, emit::Unwind)]) {
    use emit::Stack;
    let mut table: Vec<[u32; 3]> = vec![];
    for (start, end, unwind) in frames {
        // Each step is 2 bytes, position and what it was, and perhaps numbers behind it. The last step comes first.
        let mut codes: Vec<u16> = vec![];
        for (at, step) in unwind.steps.iter().rev() {
            let code = |op: u16, info: u32| *at as u16 | op << 8 | (info as u16) << 12;
            match *step {
                Stack::Push(r) => codes.push(code(0, r as u32)),
                Stack::Room(size @ 8..=128) => codes.push(code(2, size / 8 - 1)),
                Stack::Room(size) if size / 8 <= 0xffff => codes.extend([code(1, 0), (size / 8) as u16]),
                Stack::Room(size) => codes.extend([code(1, 1), size as u16, (size >> 16) as u16]),
                Stack::Save(r, at) => codes.extend([code(8, r as u32), (at / 16) as u16]),
            }
        }
        out.code.resize(out.code.len().next_multiple_of(4), 0xcc);
        table.push([*start, *end, out.code.len() as u32]);
        let prologue = unwind.steps.last().map_or(0, |s| s.0);
        out.code.extend([1, prologue, codes.len() as u8, 0]);
        out.code.extend(codes.iter().flat_map(|c| c.to_le_bytes()));
    }
    out.code.resize(out.code.len().next_multiple_of(4), 0xcc);
    out.unwind = (out.code.len() as u32, table.len() as u32);
    out.code.extend(table.iter().flatten().flat_map(|x| x.to_le_bytes()));
}
