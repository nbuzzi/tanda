//! Whether a module keeps the rules of `docs/ir.md`. Every pass is followed by this in tests, and nothing that it refuses may be
//! translated. It looks at types, at where values are made and used, and at what is named; it cannot know whether an address is right.
use crate::graph::{graph, Graph};
use crate::text::{name_part, print_inst};
use crate::*;
use std::collections::HashSet;

/// Data and slots larger than this are refused, so that every offset fits in 32 bits.
const MAX_BYTES: usize = 1 << 30;

/// The first thing that is wrong, in one line.
pub fn verify(module: &Module) -> Result<(), String> {
    names("function", module.funcs.iter().map(|f| &f.name))?;
    names("data", module.data.iter().map(|d| &d.name))?;
    names("function of the runtime", module.runtime.iter().map(|r| &r.name))?;
    for door in &module.doors {
        if *door as usize >= module.funcs.len() {
            return Err(format!("a door leads to function {door}, which is not there"));
        }
    }
    for r in &module.runtime {
        runtime(r).map_err(|msg| format!("rt @{}: {msg}", r.name))?;
    }
    let mut bytes = 0;
    for d in &module.data {
        for item in &d.items {
            let there = match item {
                Item::Code(f) => (*f as usize) < module.funcs.len(),
                Item::Data(d) => (*d as usize) < module.data.len(),
                _ => true,
            };
            if !there {
                return Err(format!("data @{}: {item:?} is not there", d.name));
            }
        }
        // Addresses in data are changed when it is loaded, so they are in their place.
        let mut at = 0;
        for item in &d.items {
            if at % 8 != 0 && !matches!(item, Item::Bytes(_)) {
                return Err(format!("data @{}: a number or an address at {at}, which 8 does not divide", d.name));
            }
            at += item.size();
        }
        bytes += at;
    }
    if bytes > MAX_BYTES {
        return Err(format!("{bytes} bytes of data are too much"));
    }
    module.funcs.iter().try_for_each(|f| func(module, f))
}

fn names<'a>(what: &str, list: impl Iterator<Item = &'a String>) -> Result<(), String> {
    let mut seen = HashSet::new();
    for name in list {
        if name.is_empty() || !name.bytes().all(name_part) {
            return Err(format!("{name:?} cannot be the name of a {what}: only letters, digits, _ and ."));
        }
        if !seen.insert(name) {
            return Err(format!("{what} @{name} is there twice"));
        }
    }
    Ok(())
}

fn runtime(r: &Runtime) -> Result<(), String> {
    if r.sig.params.contains(&Type::F64) || r.sig.results.contains(&Type::F64) {
        return Err("a Float goes to the runtime and comes back as its bits, an i64".into());
    }
    if r.sig.params.len() > MAX_ARGS {
        return Err(format!("more than {MAX_ARGS} arguments"));
    }
    if r.sig.results.len() > 1 {
        return Err("more than one result".into());
    }
    if r.pure && (r.sig.fails || r.limits) {
        return Err("a pure function cannot fail or count steps".into());
    }
    if r.name == DROP && *r != drop_function() {
        return Err("it has to be (ptr, i64)".into());
    }
    Ok(())
}

/// How the function that `Release` calls has to be declared.
pub fn drop_function() -> Runtime {
    let sig = Sig { params: vec![Type::Ptr, Type::I64], results: vec![], fails: false };
    Runtime { name: DROP.to_string(), sig, pure: false, limits: false }
}

/// One function. Passes that change only one use this.
pub fn func(module: &Module, f: &Func) -> Result<(), String> {
    let count = f.blocks.len();
    let outside = |block: usize, msg: String| format!("@{} ^{block}: {msg}", f.name);
    if count == 0 {
        return Err(format!("@{} has no block", f.name));
    }
    if f.slots.iter().map(|s| *s as usize).sum::<usize>() > MAX_BYTES {
        return Err(format!("@{}: too much room in slots", f.name));
    }

    // Where each value is made: block and position, 0 for a parameter
    let mut made: Vec<Option<(Block, usize)>> = vec![None; f.values.len()];
    for (b, block) in f.blocks.iter().enumerate() {
        let mut make = |v: Val, at: usize| match made.get_mut(v as usize) {
            Some(place @ None) => {
                *place = Some((b as Block, at));
                Ok(())
            }
            Some(_) => Err(outside(b, format!("%{v} is made twice"))),
            None => Err(outside(b, format!("%{v} has no type"))),
        };
        block.params.iter().try_for_each(|v| make(*v, 0))?;
        for (i, inst) in block.insts.iter().enumerate() {
            if (inst.outs == 0) != (inst.out == NONE) {
                return Err(outside(b, "an instruction without results has the first result NONE, and only such a one".into()));
            }
            if inst.out.checked_add(inst.outs).is_none() {
                return Err(outside(b, "too many results".into()));
            }
            inst.results().try_for_each(|v| make(v, i + 1))?;
        }
        for t in targets(&block.end) {
            if t.block as usize >= count {
                return Err(outside(b, format!("there is no block ^{}", t.block)));
            }
            if t.block == 0 {
                return Err(outside(b, "nothing may jump to the first block".into()));
            }
        }
    }

    let check = Check { module, f, made: &made, graph: &graph(f) };
    for (b, block) in f.blocks.iter().enumerate() {
        for (i, inst) in block.insts.iter().enumerate() {
            check.inst(b as Block, i + 1, inst).map_err(|msg| {
                let mut text = String::new();
                print_inst(module, inst, &mut text);
                outside(b, format!("{msg}: {text}"))
            })?;
        }
        check.end(b as Block, block).map_err(|msg| outside(b, format!("{msg}, at the end of the block")))?;
    }
    Ok(())
}

struct Check<'a> {
    module: &'a Module,
    f: &'a Func,
    made: &'a [Option<(Block, usize)>],
    graph: &'a Graph,
}

type Res = Result<(), String>;

impl Check<'_> {
    /// The value has this type, and it exists when position `at` of this block is reached.
    fn val(&self, v: Val, ty: Type, block: Block, at: usize) -> Res {
        let Some(Some((from, place))) = self.made.get(v as usize) else { return Err(format!("%{v} is not made anywhere")) };
        let found = self.f.values[v as usize];
        if found != ty {
            return Err(format!("%{v} is {found:?} and not {ty:?}"));
        }
        // In a block that is never reached there is no before and after, except in the block itself.
        let before = if *from == block {
            *place < at
        } else {
            !self.graph.reached(block) || self.graph.reached(*from) && self.graph.dominates(*from, block)
        };
        if !before {
            return Err(format!("%{v} may not exist yet"));
        }
        Ok(())
    }

    fn vals(&self, vals: &[Val], types: &[Type], block: Block, at: usize) -> Res {
        if vals.len() != types.len() {
            return Err(format!("{} values and not {}", vals.len(), types.len()));
        }
        vals.iter().zip(types).try_for_each(|(v, ty)| self.val(*v, *ty, block, at))
    }

    fn inst(&self, block: Block, at: usize, inst: &Inst) -> Res {
        use Type::*;
        let outs = self.module.outs(&inst.op).ok_or("it calls something that is not there")?;
        let types: Vec<Type> = inst.results().map(|v| self.f.values[v as usize]).collect();
        if types != outs {
            return Err(format!("its results are {outs:?} and not {types:?}"));
        }
        let vals = |vals: &[Val], types: &[Type]| self.vals(vals, types, block, at);
        match &inst.op {
            Op::Int(_) | Op::Float(_) | Op::Bool(_) | Op::Null | Op::Enter | Op::Leave => Ok(()),
            Op::Data(d, at) => match self.module.data.get(*d as usize) {
                Some(data) if (0..=data.size() as i64).contains(&(*at as i64)) => Ok(()),
                Some(_) => Err("it is outside of the data".into()),
                None => Err("there is no such data".into()),
            },
            Op::Code(f) if *f as usize >= self.module.funcs.len() => Err("there is no such function".into()),
            Op::Code(_) => Ok(()),
            Op::Slot(s) if *s as usize >= self.f.slots.len() => Err("there is no such slot".into()),
            Op::Slot(_) => Ok(()),
            Op::Bin(_, a, b) | Op::Checked(_, a, b) => vals(&[*a, *b], &[I64, I64]),
            Op::Logic(_, a, b) => vals(&[*a, *b], &[Bool, Bool]),
            Op::Compare(cmp, a, b) => {
                let ty = self.f.values.get(*a as usize).copied().unwrap_or(I64);
                if ty == F64 {
                    return Err("two Floats are compared with fcmp".into());
                }
                if ty != I64 && !matches!(cmp, Cmp::Eq | Cmp::Ne) {
                    return Err("only whole numbers have an order".into());
                }
                vals(&[*a, *b], &[ty, ty])
            }
            Op::FloatBin(_, a, b) => vals(&[*a, *b], &[F64, F64]),
            Op::FloatCompare(cmp, a, b) => {
                if matches!(cmp, Cmp::Below | Cmp::BelowEq | Cmp::Above | Cmp::AboveEq) {
                    return Err("a Float always has a sign".into());
                }
                vals(&[*a, *b], &[F64, F64])
            }
            Op::FloatUn(_, a) | Op::FloatToInt(a) | Op::Convert(Convert::FloatBits, a) => vals(&[*a], &[F64]),
            Op::Convert(Convert::IntToFloat | Convert::BitsFloat, a) | Op::Step(a) => vals(&[*a], &[I64]),
            Op::Convert(Convert::BoolToInt, a) => vals(&[*a], &[Bool]),
            Op::Select(ty, c, a, b) => vals(&[*c, *a, *b], &[Bool, *ty, *ty]),
            Op::Address { base, index, scale, .. } => {
                if *scale < 1 || index.is_none() && *scale != 1 {
                    return Err("the scale is at least 1, and 1 without an index".into());
                }
                vals(&[*base], &[Ptr])?;
                index.map_or(Ok(()), |i| vals(&[i], &[I64]))
            }
            Op::Load { base, .. } => vals(&[*base], &[Ptr]),
            Op::Store { mem, base, value, .. } => vals(&[*base, *value], &[Ptr, mem.ty()]),
            Op::Call(f, args) => {
                let f = self.module.funcs.get(*f as usize).ok_or("there is no such function")?;
                vals(args, &f.sig().params)
            }
            Op::CallIndirect(code, sig, args) => {
                vals(&[*code], &[Ptr])?;
                vals(args, &self.module.sigs.get(*sig as usize).ok_or("there is no such signature")?.params)
            }
            Op::CallRuntime(f, args) => vals(args, &self.module.runtime.get(*f as usize).ok_or("there is no such function")?.sig.params),
            Op::Retain { object, .. } | Op::Unique(object) => vals(&[*object], &[Ptr]),
            Op::Release { object, .. } => {
                if self.module.runtime(DROP).is_none() {
                    return Err("release needs `rt @drop(ptr, i64)`".into());
                }
                vals(&[*object], &[Ptr])
            }
            Op::Place(p) if p.start >= 1 << 31 => Err("the place is too far".into()),
            Op::Place(_) => Ok(()),
        }
    }

    fn end(&self, b: Block, block: &BlockData) -> Res {
        let at = block.insts.len() + 1;
        for t in targets(&block.end) {
            let types: Vec<Type> = self.f.blocks[t.block as usize].params.iter().map(|v| self.f.values[*v as usize]).collect();
            self.vals(&t.args, &types, b, at).map_err(|msg| format!("{msg}, for ^{}", t.block))?;
        }
        match &block.end {
            End::Branch { cond, .. } => self.val(*cond, Type::Bool, b, at),
            End::Switch { value, cases, .. } => {
                let mut seen = HashSet::new();
                if let Some((x, _)) = cases.iter().find(|(x, _)| !seen.insert(*x)) {
                    return Err(format!("the case {x} is there twice"));
                }
                self.val(*value, Type::I64, b, at)
            }
            End::Return(values) => self.vals(values, &self.f.results, b, at),
            End::Fail if !self.f.fails => Err("the function does not say that it fails".into()),
            End::Fail | End::Jump(_) | End::Unreachable => Ok(()),
        }
    }
}
