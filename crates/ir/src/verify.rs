//! What a module has to keep to, whoever made it: `lower`, a pass, or a test. It stops at the first thing that is wrong and says where.
//! Counts of references are looked at by `verify_ownership`.
use crate::abi::TABLE;
use crate::flow::Flow;
use crate::text::{gives, kind_name, print_end, print_inst};
use crate::*;

type Res<T = ()> = Result<T, String>;

pub fn verify(module: &Module) -> Res {
    for (i, layout) in module.layouts.iter().enumerate() {
        check_layout(layout).map_err(|e| format!("layout l{i}: {e}"))?;
    }
    for (i, block) in module.blocks.iter().enumerate() {
        let layouts = match block {
            BlockKind::List(l) | BlockKind::Box(l) | BlockKind::Func(l) => vec![l],
            BlockKind::Map(k, v) => vec![k, v],
            BlockKind::Text | BlockKind::Value => vec![],
        };
        if let Some(l) = layouts.into_iter().find(|l| **l as usize >= module.layouts.len()) {
            return Err(format!("block k{i}: there is no layout l{l}"));
        }
    }
    for (i, Static::Text(block, bytes)) in module.statics.iter().enumerate() {
        if module.blocks.get(*block as usize) != Some(&BlockKind::Text) {
            return Err(format!("static s{i}: k{block} is not the block of a text"));
        }
        if bytes.len() > u32::MAX as usize {
            return Err(format!("static s{i}: too long"));
        }
    }
    for (i, site) in module.sites.iter().enumerate() {
        if site.func as usize >= module.funcs.len() || site.start > site.end {
            return Err(format!("site {i}: f{} from {} to {} is no place", site.func, site.start, site.end));
        }
    }
    for (i, f) in module.exports.iter().enumerate() {
        if *f as usize >= module.funcs.len() {
            return Err(format!("export: there is no f{f}"));
        }
        if module.exports[..i].contains(f) {
            return Err(format!("export: f{f} is there twice"));
        }
    }
    for (at, func) in module.funcs.iter().enumerate() {
        check_func(module, func).map_err(|e| format!("f{at} \"{}\" {e}", func.name.escape_debug()))?;
    }
    Ok(())
}

fn check_layout(layout: &Layout) -> Res {
    let mut end = 0u64;
    for part in &layout.parts {
        let size = part.mem.size();
        if part.mem == Mem::Addr {
            return Err("an address of code is no part of a value".into());
        }
        if part.nullable && part.mem != Mem::Ptr {
            return Err("only a ptr may be null".into());
        }
        if !part.at.is_multiple_of(size) || !layout.size.is_multiple_of(size) {
            return Err(format!("the part @{} does not stand at a multiple of its size {size}, or the layout has none", part.at));
        }
        if (part.at as u64) < end {
            return Err(format!("the part @{} is inside of the one before", part.at));
        }
        end = part.at as u64 + size as u64;
    }
    if end > layout.size as u64 {
        return Err(format!("the parts need {end} bytes"));
    }
    Ok(())
}

/// Where a value is made: the block, and how many operations of it come before. Parameters are made at 0, the first operation at 1.
type Made = (Block, usize);

fn check_func(module: &Module, func: &Func) -> Res {
    if func.results.first() != Some(&Kind::Int) {
        return Err("the first result has to be the status, an int".into());
    }
    let Some(first) = func.blocks.first() else { return Err("has no blocks".into()) };
    let mut made: Vec<Option<Made>> = vec![None; func.kinds.len()];
    for (b, block) in func.blocks.iter().enumerate() {
        let params = block.params.iter().map(|v| (v, 0));
        for (v, at) in params.chain(block.insts.iter().enumerate().flat_map(|(i, inst)| inst.out.iter().map(move |v| (v, i + 1)))) {
            match made.get_mut(*v as usize) {
                None => return Err(format!("b{b} makes v{v}, which has no kind")),
                Some(Some(_)) => return Err(format!("b{b} makes v{v}, which is made already")),
                Some(place) => *place = Some((b as Block, at)),
            }
        }
        for to in block.end.to_blocks() {
            if to as usize >= func.blocks.len() {
                return Err(format!("b{b} goes to b{to}, which is not there"));
            }
            if to == 0 {
                return Err(format!("b{b} goes back to b0, where only the function begins"));
            }
        }
    }
    let params: Vec<Kind> = first.params.iter().map(|v| func.kinds[*v as usize]).collect();
    if params != func.params {
        return Err(format!("the parameters of b0 are not those of the function: {params:?} and {:?}", func.params));
    }
    let known: Vec<Option<Kind>> = func.kinds.iter().map(|k| Some(*k)).collect();
    let near = near_addresses(func);
    let check = Check { module, func, made, near, flow: Flow::new(func) };
    for (b, block) in func.blocks.iter().enumerate() {
        for (i, inst) in block.insts.iter().enumerate() {
            let result = check.uses(b as Block, i + 1, &inst.op.reads()).and_then(|_| check.inst(inst));
            result.map_err(|e| format!("b{b}, `{}`: {e}", print_inst(module, func, inst, &known)))?;
        }
        let result = check.uses(b as Block, block.insts.len() + 1, &block.end.reads()).and_then(|_| check.end(&block.end));
        result.map_err(|e| format!("b{b}, `{}`: {e}", print_end(&block.end)))?;
    }
    check.depth()
}

/// Addresses inside of a block on the heap, which are used only in the block of code that made them
fn near_addresses(func: &Func) -> Vec<bool> {
    let mut near = vec![false; func.kinds.len()];
    for inst in func.blocks.iter().flat_map(|b| &b.insts) {
        if let (Op::Item { .. } | Op::Offset(..), Some(v)) = (&inst.op, inst.out.first()) {
            near[*v as usize] = true;
        }
    }
    near
}

struct Check<'m> {
    module: &'m Module,
    func: &'m Func,
    made: Vec<Option<Made>>,
    near: Vec<bool>,
    flow: Flow,
}

impl Check<'_> {
    /// Each value that is read has to be there on every way.
    fn uses(&self, block: Block, at: usize, values: &[Val]) -> Res {
        values.iter().find_map(|v| self.not_there(block, at, *v)).map_or(Ok(()), Err)
    }

    fn not_there(&self, block: Block, at: usize, v: Val) -> Option<String> {
        let Some((from, place)) = self.made.get(v as usize).copied().flatten() else { return Some(format!("v{v} is made nowhere")) };
        if from == block {
            return (place >= at).then(|| format!("v{v} is made only later"));
        }
        if self.near[v as usize] {
            return Some(format!("the address v{v} is used outside of b{from}, where it was made"));
        }
        // Nobody gets to such a block, so there is no way on which a value could be missing.
        (self.flow.reached(block) && !self.flow.dominates(from, block))
            .then(|| format!("v{v} is made in b{from}, which not every way to b{block} goes through"))
    }

    fn kind(&self, v: Val) -> Kind {
        self.func.kinds[v as usize]
    }

    fn want(&self, v: Val, kind: Kind) -> Res {
        if self.kind(v) != kind {
            return Err(format!("v{v} is {} and has to be {}", kind_name(self.kind(v)), kind_name(kind)));
        }
        Ok(())
    }

    fn all(&self, what: &str, values: &[Val], kinds: &[Kind]) -> Res {
        if values.len() != kinds.len() {
            return Err(format!("{what}: {} values, and {} are wanted", values.len(), kinds.len()));
        }
        values.iter().zip(kinds).try_for_each(|(v, k)| self.want(*v, *k)).map_err(|e| format!("{what}: {e}"))
    }

    fn place(&self, v: Val) -> Res {
        match self.kind(v) {
            Kind::Ptr | Kind::Addr => Ok(()),
            _ => self.want(v, Kind::Addr),
        }
    }

    fn inst(&self, inst: &Inst) -> Res {
        use Kind::*;
        match &inst.op {
            Op::Int(_) | Op::Bool(_) | Op::Float(_) | Op::Null | Op::Context | Op::Enter | Op::Leave => {}
            Op::Static(s) => {
                self.module.statics.get(*s as usize).ok_or("there is no such constant")?;
            }
            Op::Func(f) => {
                let func = self.module.funcs.get(*f as usize).ok_or("there is no such function")?;
                if func.params.first() != Some(&Ptr) {
                    return Err("the code of a function value has the block of the function, a ptr, as its first parameter".into());
                }
            }
            Op::Bin(_, a, b) | Op::Over(_, a, b) => self.all("operands", &[*a, *b], &[Int, Int])?,
            Op::Cmp(Cmp::Eq | Cmp::Ne, a, b) => {
                if self.kind(*a) == Float {
                    return Err("floats are compared with `feq` and `fne`".into());
                }
                self.want(*b, self.kind(*a))?;
            }
            Op::Cmp(_, a, b) => self.all("operands", &[*a, *b], &[Int, Int])?,
            Op::Float2(_, a, b) | Op::FloatCmp(_, a, b) => self.all("operands", &[*a, *b], &[Float, Float])?,
            Op::One(o, a) => self.want(
                *a,
                match o {
                    One::FloatNeg | One::FloatAbs | One::Sqrt | One::ToInt | One::Bits => Float,
                    One::ToFloat | One::Unbits => Int,
                    One::Not | One::Word => Bool,
                },
            )?,
            Op::Select(c, a, b) => {
                self.want(*c, Bool)?;
                self.want(*b, self.kind(*a))?;
            }
            Op::Load(_, p, _) => self.place(*p)?,
            Op::Store(mem, p, _, a) => {
                self.place(*p)?;
                self.want(*a, mem.kind())?;
            }
            Op::Offset(p, a) | Op::Item { base: p, index: a, .. } => {
                self.place(*p)?;
                self.want(*a, Int)?;
            }
            Op::Retain(p) | Op::Release(p) => self.want(*p, Ptr)?,
            Op::Step(n) => {
                if *n == 0 || *n > i32::MAX as u32 {
                    return Err("the number of steps is 1 to 2147483647".into());
                }
            }
            Op::StepBy(a) => self.want(*a, Int)?,
            Op::Call(f, args) => {
                let func = self.module.funcs.get(*f as usize).ok_or("there is no such function")?;
                self.all("arguments", args, &func.params)?;
            }
            Op::CallPtr(p, args, results) => {
                self.want(*p, Addr)?;
                if args.first().map(|v| self.kind(*v)) != Some(Ptr) {
                    return Err("the first argument has to be the block of the function, a ptr".into());
                }
                if results.first() != Some(&Int) {
                    return Err("the first result has to be the status, an int".into());
                }
            }
            Op::Rt(at, args) => return self.rt(*at, args, &inst.out),
        }
        let gives = gives(&inst.op, &|f| self.module.funcs.get(f as usize).map(|f| &f.results[..]), &|v| Some(self.kind(v)));
        self.all("results", &inst.out, &gives.into_iter().flatten().collect::<Vec<_>>())
    }

    fn rt(&self, at: u16, args: &[Val], out: &[Val]) -> Res {
        let rt = TABLE.get(at as usize).ok_or("the runtime has no such function")?;
        let fixed = |what: &str, values: &[Val], kinds: &[Kind], more: bool| {
            if values.len() < kinds.len() || (values.len() > kinds.len() && !more) {
                let least = if more { "at least " } else { "" };
                return Err(format!("{what}: {} values, and {least}{} are wanted", values.len(), kinds.len()));
            }
            self.all(what, &values[..kinds.len()], kinds)?;
            match values[kinds.len()..].iter().find(|v| self.kind(**v) == Kind::Addr) {
                Some(v) => Err(format!("{what}: v{v} is an addr, which is no part of a value")),
                None => Ok(()),
            }
        };
        fixed("arguments", args, rt.args, rt.more_args)?;
        fixed("results", out, rt.results, rt.more_results)?;
        if rt.name == "change" {
            let count =
                self.constant(args[2]).and_then(|n| usize::try_from(n).ok()).ok_or("how many components the place has is a constant")?;
            let kinds = |values: &[Val]| values.iter().map(|v| self.kind(*v)).collect::<Vec<_>>();
            match (args[3..].get(..count), out[1..].get(..count)) {
                (Some(place), Some(after)) if kinds(place) == kinds(after) => {}
                _ => {
                    return Err(format!(
                        "the place has {count} components, and they are not both the first arguments and the first results"
                    ))
                }
            }
        }
        // Positions in the module, where they are constants, as they always are after `lower`
        let block = args.first().and_then(|v| self.constant(*v));
        let fits: fn(&BlockKind) -> bool = match rt.name {
            "block_new" => |b| matches!(b, BlockKind::Box(_) | BlockKind::Func(_)),
            "list_new" | "list_range" => |b| matches!(b, BlockKind::List(_)),
            "map_new" => |b| matches!(b, BlockKind::Map(..)),
            _ => return Ok(()),
        };
        match block {
            Some(k) if !usize::try_from(k).ok().and_then(|k| self.module.blocks.get(k)).is_some_and(fits) => {
                Err(format!("k{k} is no block that `{}` makes", rt.name))
            }
            _ => Ok(()),
        }
    }

    fn constant(&self, v: Val) -> Option<i64> {
        let (block, at) = self.made[v as usize]?;
        match self.func.blocks[block as usize].insts.get(at.checked_sub(1)?)?.op {
            Op::Int(n) => Some(n),
            _ => None,
        }
    }

    fn end(&self, end: &End) -> Res {
        match end {
            End::Branch(c, ..) => self.want(*c, Kind::Bool)?,
            End::Switch(v, cases, _) => {
                self.want(*v, Kind::Int)?;
                let mut numbers: Vec<i64> = cases.iter().map(|(n, _)| *n).collect();
                numbers.sort_unstable();
                if let Some(pair) = numbers.windows(2).find(|p| p[0] == p[1]) {
                    return Err(format!("{} is there twice", pair[0]));
                }
            }
            End::Ret(values) => self.all("results", values, &self.func.results)?,
            End::Jump(_) | End::Trap => {}
        }
        let mut result = Ok(());
        end.ways(&mut |to| {
            if result.is_ok() {
                let kinds: Vec<Kind> = self.func.blocks[to.block as usize].params.iter().map(|v| self.kind(*v)).collect();
                result = self.all(&format!("values for b{}", to.block), &to.args, &kinds);
            }
        });
        result
    }

    /// `enter` and `leave` come in pairs on every way. How many are open at a place never depends on how it was reached.
    fn depth(&self) -> Res {
        let mut open: Vec<Option<(i64, Block)>> = vec![None; self.func.blocks.len()];
        open[0] = Some((0, 0));
        for b in &self.flow.order {
            let block = &self.func.blocks[*b as usize];
            // In this order one of the blocks before was seen.
            let mut now = open[*b as usize].map_or(0, |o| o.0);
            for inst in &block.insts {
                now += (inst.op == Op::Enter) as i64 - (inst.op == Op::Leave) as i64;
                if now < 0 {
                    return Err(format!("b{b}: `leave` without `enter`"));
                }
            }
            if matches!(block.end, End::Ret(_)) && now != 0 {
                return Err(format!("b{b}: returns, and {now} `enter` have no `leave`"));
            }
            for to in block.end.to_blocks() {
                match open[to as usize] {
                    None => open[to as usize] = Some((now, *b)),
                    Some((other, from)) if other != now => {
                        return Err(format!("b{to}: {now} `enter` are open coming from b{b}, and {other} coming from b{from}"));
                    }
                    Some(_) => {}
                }
            }
        }
        Ok(())
    }
}
