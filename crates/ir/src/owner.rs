//! Counts of references, looked at before a program runs: every reference that a function gets or makes is used up exactly once on every
//! way, nobody uses a block that may be freed, and nobody changes one that others may have too. docs/ir.md, "Who owns what", has the
//! rules, for whoever writes `lower` or a pass.
//!
//! Each value of kind `ptr` has a state at each place: how many references it has of its own, and what keeps its block alive when it has
//! none. The states go through the blocks of code until nothing changes any more, and only then are mistakes looked for.
use crate::abi::TABLE;
use crate::flow::Flow;
use crate::text::{print_end, print_inst};
use crate::*;
use std::collections::BTreeMap;

/// Everything that is wrong, one line for each. The module has to pass `verify`, and this looks.
pub fn verify_ownership(module: &Module) -> Result<(), String> {
    verify(module)?;
    // Whose address is taken gets the block of a function value as its first parameter, without owning it.
    let mut codes = vec![false; module.funcs.len()];
    for inst in module.funcs.iter().flat_map(|f| &f.blocks).flat_map(|b| &b.insts) {
        if let Op::Func(f) = inst.op {
            codes[f as usize] = true;
        }
    }
    let reached = reached(module);
    let mut wrong = vec![];
    for (at, func) in module.funcs.iter().enumerate().filter(|(at, _)| reached[*at]) {
        let mut check = Owner::new(module, func, &codes, at);
        check.settle();
        check.report();
        wrong.extend(check.wrong.iter().map(|e| format!("f{at} \"{}\" {e}", func.name.escape_debug())));
    }
    if wrong.is_empty() {
        return Ok(());
    }
    Err(wrong.join("\n"))
}

/// The functions that a run can get to. All others are left out, because nothing says how they would be called.
fn reached(module: &Module) -> Vec<bool> {
    let mut reached = vec![module.exports.is_empty(); module.funcs.len()];
    let mut open: Vec<u32> = module.exports.clone();
    while let Some(f) = open.pop() {
        if std::mem::replace(&mut reached[f as usize], true) {
            continue;
        }
        for inst in module.funcs[f as usize].blocks.iter().flat_map(|b| &b.insts) {
            if let Op::Call(f, _) | Op::Func(f) = inst.op {
                open.push(f);
            }
        }
    }
    reached
}

#[derive(Debug, Clone, PartialEq)]
enum State {
    /// Null or a constant: it has as many references as anybody wants. Also after something was wrong, which is said only once.
    Free,
    Counted(Counted),
}

#[derive(Debug, Clone, PartialEq)]
struct Counted {
    /// References of its own. Below 0 inside of a block of code, while a place in memory still has the one that was given away.
    count: i32,
    /// Nobody else has a reference, so that the block may be changed.
    alone: bool,
    /// Without a reference of its own it is alive as long as all of these are. Nothing in here means always, unless it is `gone`.
    by: Vec<Val>,
    /// Without a reference of its own it is dead, whatever stands in `by`.
    gone: bool,
    /// It is also alive as long as one of these is, because it was stored there.
    kept: Vec<Val>,
}

/// An address as what it is made of: two that are equal are the same place.
#[derive(Debug, Clone, PartialEq)]
struct Place {
    /// A ptr, or an addr that nobody knows more about
    root: Val,
    terms: Vec<(Val, u32)>,
    at: i64,
}

#[derive(Debug, Clone, PartialEq, Default)]
struct Here {
    values: BTreeMap<Val, State>,
    /// What was stored in a place or loaded from it. When something else is stored there, one of them has the reference.
    places: Vec<(Place, Vec<Val>)>,
}

/// What a way out says about values
#[derive(Default)]
struct Facts {
    null: Vec<Val>,
    alone: Vec<Val>,
}

struct Owner<'m> {
    module: &'m Module,
    func: &'m Func,
    codes: &'m [bool],
    /// This function is the code of a function value.
    code: bool,
    flow: Flow,
    /// Where each value is made: the block and its operation, which is `None` for a parameter
    made: Vec<Option<(Block, Option<usize>)>>,
    place: Vec<Option<Place>>,
    /// Operations that use up a reference of each value, and how many `retain` it has
    uses: Vec<Vec<(Block, usize)>>,
    retains: Vec<usize>,
    /// What each block gives to those that it leads to
    ends: Vec<Vec<(Block, Here)>>,
    wrong: Vec<String>,
    /// Mistakes are only looked for when the states are settled, and only the first one for each value is said.
    look: bool,
    said: Vec<bool>,
}

/// Values that stand for the parameters of the next block, until everything that has the old names is gone
const NEXT: Val = 1 << 31;

/// Functions of the runtime that give a block which nobody else has
const ALONE: [&str; 6] = ["block_new", "block_own", "list_new", "list_own", "list_room", "map_new"];

impl<'m> Owner<'m> {
    fn new(module: &'m Module, func: &'m Func, codes: &'m [bool], at: usize) -> Owner<'m> {
        let count = func.kinds.len();
        let mut owner = Owner {
            module,
            func,
            codes,
            code: codes[at],
            flow: Flow::new(func),
            made: vec![None; count],
            place: vec![None; count],
            uses: vec![vec![]; count],
            retains: vec![0; count],
            ends: vec![vec![]; func.blocks.len()],
            wrong: vec![],
            look: false,
            said: vec![false; count],
        };
        for (b, block) in func.blocks.iter().enumerate() {
            let b = b as Block;
            block.params.iter().for_each(|v| owner.made[*v as usize] = Some((b, None)));
            for (i, inst) in block.insts.iter().enumerate() {
                inst.out.iter().for_each(|v| owner.made[*v as usize] = Some((b, Some(i))));
            }
        }
        for (b, block) in func.blocks.iter().enumerate() {
            let b = b as Block;
            for (i, inst) in block.insts.iter().enumerate() {
                let place = match &inst.op {
                    Op::Offset(p, a) => Some(owner.further(*p, *a, 1, 0)),
                    Op::Item { base, index, size, more } => Some(owner.further(*base, *index, *size, *more as i64)),
                    // Inside of the map that they get, at a place that only the runtime knows
                    Op::Rt(at, args) if TABLE[*at as usize].results.contains(&Kind::Addr) => {
                        let v = inst.out[1];
                        owner.place[v as usize] = Some(Place { root: args[0], terms: vec![(v, 1)], at: 0 });
                        None
                    }
                    // Where the entries of a map are, or the code of a function, which nobody reads
                    Op::Load(Mem::Addr, p, _) if owner.pointer(*p) => Some(Place { root: *p, terms: vec![(inst.out[0], 1)], at: 0 }),
                    _ => None,
                };
                if let Some(place) = place {
                    owner.place[inst.out[0] as usize] = Some(place);
                }
                let (takes, _) = owner.arguments(&inst.op);
                takes.iter().for_each(|v| owner.uses[*v as usize].push((b, i)));
                if let Op::Retain(v) = inst.op {
                    owner.retains[v as usize] += 1;
                }
            }
            let (end, i) = (&block.end, block.insts.len());
            end.reads().iter().filter(|v| func.kinds[**v as usize] == Kind::Ptr).for_each(|v| owner.uses[*v as usize].push((b, i)));
        }
        owner
    }

    fn place(&self, p: Val) -> Place {
        self.place[p as usize].clone().unwrap_or(Place { root: p, terms: vec![], at: 0 })
    }
    fn further(&self, p: Val, index: Val, size: u32, more: i64) -> Place {
        let mut place = self.place(p);
        match self.op(index) {
            Some(Op::Int(n)) => place.at = place.at.wrapping_add(n.wrapping_mul(size as i64)),
            _ => {
                place.terms.push((index, size));
                place.terms.sort_unstable();
            }
        }
        place.at = place.at.wrapping_add(more);
        place
    }
    fn inst(&self, v: Val) -> Option<&'m Inst> {
        let (block, at) = self.made.get(v as usize).copied().flatten()?;
        self.func.blocks[block as usize].insts.get(at?)
    }
    fn op(&self, v: Val) -> Option<&'m Op> {
        self.inst(v).map(|i| &i.op)
    }
    fn pointer(&self, v: Val) -> bool {
        self.func.kinds[v as usize] == Kind::Ptr
    }

    /// The pointers that an operation takes the references of, and those it borrows. One may be there twice.
    fn arguments(&self, op: &Op) -> (Vec<Val>, Vec<Val>) {
        let pointers = |args: &[Val]| args.iter().copied().filter(|v| self.pointer(*v)).collect::<Vec<_>>();
        match op {
            Op::Release(p) | Op::Store(Mem::Ptr, _, _, p) => (vec![*p], vec![]),
            Op::Retain(p) => (vec![], vec![*p]),
            Op::CallPtr(_, args, _) => (pointers(&args[1..]), pointers(&args[..1])),
            Op::Call(f, args) if self.codes[*f as usize] => (pointers(&args[1..]), pointers(&args[..1])),
            Op::Call(_, args) => (pointers(args), vec![]),
            Op::Rt(at, args) => {
                let rt = &TABLE[*at as usize];
                let place = 3..3 + if rt.name == "change" { self.count_of_place(args) } else { 0 };
                let takes = |i: usize| rt.takes.contains(&(i as u8)) || rt.name == "free" || place.contains(&i);
                let some = |taken: bool| (0..args.len()).filter(|i| takes(*i) == taken).map(|i| args[i]).collect::<Vec<_>>();
                (pointers(&some(true)), pointers(&some(false)))
            }
            _ => (vec![], vec![]),
        }
    }
    /// The third argument of `change`, which `verify` has seen as a constant
    fn count_of_place(&self, args: &[Val]) -> usize {
        match self.op(args[2]) {
            Some(Op::Int(n)) => *n as usize,
            _ => 0,
        }
    }

    // Going through the function

    fn settle(&mut self) {
        let order = self.flow.order.clone();
        let mut again = vec![false; self.func.blocks.len()];
        again[0] = true;
        // It ends because each round only finds out that values may be less than was thought. The limit is for mistakes in this file.
        for _ in 0..100 + 4 * order.len() {
            if !again.contains(&true) {
                break;
            }
            for b in &order {
                if !std::mem::replace(&mut again[*b as usize], false) {
                    continue;
                }
                let new = self.through(*b);
                let old = std::mem::replace(&mut self.ends[*b as usize], new);
                for (i, (to, here)) in self.ends[*b as usize].iter().enumerate() {
                    again[*to as usize] |= old.get(i).map(|o| &o.1) != Some(here);
                }
            }
        }
    }

    /// What holds at the beginning of a block: that on which all ways to it agree
    fn begin(&self, b: Block) -> Option<Here> {
        if b == 0 {
            let mut first = Here::default();
            for (i, v) in self.func.blocks[0].params.iter().enumerate().filter(|(_, v)| self.pointer(**v)) {
                let lent = i == 0 && self.code;
                let state = Counted { count: !lent as i32, alone: false, by: vec![], gone: !lent, kept: vec![] };
                first.values.insert(*v, State::Counted(state));
            }
            return Some(first);
        }
        let mut all: Option<Here> = None;
        for (_, here) in self.leading_to(b) {
            all = Some(match all {
                None => here.clone(),
                Some(all) => join(&all, here),
            });
        }
        all
    }
    fn leading_to(&self, b: Block) -> Vec<(Block, &Here)> {
        let mut from = self.flow.before[b as usize].clone();
        from.sort_unstable();
        from.dedup();
        from.iter().flat_map(|f| self.ends[*f as usize].iter().filter(|(to, _)| *to == b).map(|(_, here)| (*f, here))).collect()
    }

    fn report(&mut self) {
        self.look = true;
        for b in self.flow.order.clone() {
            let mut clash = vec![];
            for v in self.begin(b).map_or(vec![], |here| here.values.into_keys().collect()) {
                let counts: Vec<(Block, i32)> = (self.leading_to(b).iter())
                    .filter_map(|(from, here)| match here.values.get(&v) {
                        Some(State::Counted(c)) => Some((*from, c.count)),
                        _ => None,
                    })
                    .collect();
                if let Some((other, less)) = counts.iter().find(|w| w.1 != counts[0].1) {
                    let (from, count) = counts[0];
                    let (count, less) = (references(count), references(*less));
                    clash.push((v, format!("v{v} has {count} coming from b{from}, and {less} coming from b{other}{}", self.history(v))));
                }
            }
            for (v, text) in clash {
                if !std::mem::replace(&mut self.said[v as usize], true) {
                    self.wrong.push(format!("b{b}: {text}"));
                }
            }
            self.through(b);
        }
    }

    fn error(&mut self, b: Block, i: usize, v: Val, text: String) {
        if !self.look || std::mem::replace(&mut self.said[v as usize], true) {
            return;
        }
        let block = &self.func.blocks[b as usize];
        let known: Vec<_> = self.func.kinds.iter().map(|k| Some(*k)).collect();
        let line = match block.insts.get(i) {
            Some(inst) => print_inst(self.module, self.func, inst, &known),
            None => print_end(&block.end),
        };
        self.wrong.push(format!("b{b}, `{line}`: {text}"));
    }

    /// Where a value comes from and who takes its reference, for whoever looks for the mistake
    fn history(&self, v: Val) -> String {
        let known: Vec<_> = self.func.kinds.iter().map(|k| Some(*k)).collect();
        let line = |b: Block, i: usize| {
            let block = &self.func.blocks[b as usize];
            let line = block.insts.get(i).map_or_else(|| print_end(&block.end), |inst| print_inst(self.module, self.func, inst, &known));
            format!("`{line}` in b{b}")
        };
        let made = match self.made[v as usize] {
            Some((b, None)) => format!("a parameter of b{b}"),
            Some((b, Some(i))) => format!("made by {}", line(b, i)),
            None => return String::new(),
        };
        let mut uses: Vec<String> = self.uses[v as usize].iter().take(4).map(|(b, i)| line(*b, *i)).collect();
        uses.dedup();
        let uses = if uses.is_empty() { "nothing takes its reference".into() } else { format!("taken by {}", uses.join(", ")) };
        format!(" ({made}; {uses})")
    }

    /// From the beginning of a block to each one that it leads to
    fn through(&mut self, b: Block) -> Vec<(Block, Here)> {
        let Some(mut here) = self.begin(b) else { return vec![] };
        let block = &self.func.blocks[b as usize];
        // Values whose reference was given away while a place still has it, and where that was
        let mut owed: Vec<(Val, usize)> = vec![];
        for (i, inst) in block.insts.iter().enumerate() {
            self.step(&mut here, b, i, inst, &mut owed);
        }
        let last = block.insts.len();
        self.pay(&mut here, b, &mut owed);
        if let End::Ret(values) = &block.end {
            self.give_back(&mut here, b, last, values);
            return vec![];
        }
        let mut out = vec![];
        for (to, facts) in self.ways(&block.end) {
            out.push((to.block, self.way(here.clone(), b, last, to, facts)));
        }
        out
    }

    fn step(&mut self, here: &mut Here, b: Block, i: usize, inst: &Inst, owed: &mut Vec<(Val, usize)>) {
        if matches!(inst.op, Op::Call(..) | Op::CallPtr(..) | Op::Rt(..)) {
            self.pay(here, b, owed);
        }
        let result = inst.out.first().copied();
        match &inst.op {
            Op::Null | Op::Static(_) => {
                result.map(|v| here.values.insert(v, State::Free));
            }
            Op::Select(_, x, y) if self.pointer(*x) => {
                let by: Vec<Val> = [*x, *y].into_iter().filter(|v| matches!(here.values.get(v), Some(State::Counted(_)))).collect();
                let state = if by.is_empty() { State::Free } else { lent(by) };
                result.map(|v| here.values.insert(v, state));
            }
            Op::Load(mem, p, n) => {
                let place = self.touch(here, b, i, *p, *n);
                let (Mem::Ptr, Some(v)) = (mem, result) else { return };
                let by = if self.pointer(place.root) { vec![place.root] } else { vec![] };
                here.values.insert(v, lent(by));
                match here.places.iter_mut().find(|(p, _)| *p == place) {
                    Some((_, values)) => values.push(v),
                    None => here.places.push((place, vec![v])),
                }
            }
            Op::Store(mem, p, n, x) => {
                let place = self.touch(here, b, i, *p, *n);
                self.change(here, b, i, place.root);
                if *mem == Mem::Int && place.terms.is_empty() && place.at == LEN as i64 {
                    self.shorten(here, place.root, *x);
                }
                if *mem == Mem::Ptr {
                    self.store(here, b, i, place, *x, owed);
                }
            }
            Op::Retain(v) => {
                self.alive(here, b, i, *v);
                if let Some(State::Counted(c)) = here.values.get_mut(v) {
                    c.count += 1;
                }
                // Whoever has the same pointer under another name is not alone any more either.
                let same: Vec<Val> = here.places.iter().filter(|(_, all)| all.contains(v)).flat_map(|(_, all)| all.clone()).collect();
                same.iter().chain([v]).for_each(|v| not_alone(here, *v));
            }
            Op::Release(v) => self.take(here, b, i, *v, Some(owed)),
            op @ (Op::Call(..) | Op::CallPtr(..) | Op::Rt(..)) => self.call(here, b, i, op, &inst.out, owed),
            _ => {}
        }
    }

    /// A reference that was given away and still stood in a place has to be written over before anybody could find it there.
    fn pay(&mut self, here: &mut Here, b: Block, owed: &mut Vec<(Val, usize)>) {
        for (v, i) in owed.drain(..) {
            if matches!(here.values.get(&v), Some(State::Counted(c)) if c.count < 0) {
                here.values.insert(v, State::Free);
                self.error(
                    b,
                    i,
                    v,
                    format!("v{v} has no reference to give away, and the place that has it still does afterwards{}", self.history(v)),
                );
            }
        }
    }

    /// Reads or writes at an address: its block has to be alive.
    fn touch(&mut self, here: &mut Here, b: Block, i: usize, p: Val, n: i32) -> Place {
        let mut place = self.place(p);
        place.at = place.at.wrapping_add(n as i64);
        if self.pointer(place.root) {
            self.alive(here, b, i, place.root);
        }
        place
    }

    fn change(&mut self, here: &mut Here, b: Block, i: usize, root: Val) {
        if !self.pointer(root) {
            return;
        }
        match here.values.get(&root) {
            Some(State::Free) => self.error(b, i, root, format!("v{root} is null or a constant and cannot be changed")),
            Some(State::Counted(c)) if !c.alone => {
                let text = format!(
                    "others may have the block of v{root} too: `block_own` or `list_own` comes before a change{}",
                    self.history(root)
                );
                self.error(b, i, root, text);
            }
            _ => return,
        }
        here.values.insert(root, State::Free);
    }

    fn store(&mut self, here: &mut Here, b: Block, i: usize, place: Place, x: Val, owed: &mut Vec<(Val, usize)>) {
        self.take(here, b, i, x, Some(owed));
        if let Some(at) = here.places.iter().position(|(p, _)| *p == place) {
            let (_, before) = here.places.remove(at);
            self.inherit(here, before);
        }
        if let Some(State::Counted(c)) = here.values.get_mut(&x) {
            if self.func.kinds[place.root as usize] != Kind::Ptr {
                c.gone = false;
                c.by.clear();
            } else if !c.kept.contains(&place.root) && place.root != x {
                c.kept.push(place.root);
            }
        }
        here.places.push((place, vec![x]));
    }

    /// The reference that stood in a place goes to whoever loaded it, or is lost.
    fn inherit(&self, here: &mut Here, before: Vec<Val>) {
        let counted: Vec<Val> = before.into_iter().filter(|v| matches!(here.values.get(v), Some(State::Counted(_)))).collect();
        // When several did, it is the one that somebody uses up and nobody retains.
        let heir = counted.iter().rev().find(|v| self.retains[**v as usize] == 0 && !self.uses[**v as usize].is_empty()).or(counted.last());
        if let Some(State::Counted(c)) = heir.and_then(|v| here.values.get_mut(v)) {
            c.count += 1;
            c.gone = true;
        }
    }

    /// With `n` items, item `n` is no part of the list any more: this is how the last one is taken away.
    fn shorten(&self, here: &mut Here, list: Val, n: Val) {
        let out = |p: &Place| p.root == list && matches!(p.terms[..], [(index, _)] if index == n);
        while let Some(at) = here.places.iter().position(|(p, _)| out(p)) {
            let (_, before) = here.places.remove(at);
            self.inherit(here, before);
        }
    }

    /// Uses up one reference.
    fn take(&mut self, here: &mut Here, b: Block, i: usize, v: Val, owed: Option<&mut Vec<(Val, usize)>>) {
        let placed = here.places.iter().any(|(_, values)| values.contains(&v)) && alive(here, v);
        let Some(State::Counted(c)) = here.values.get_mut(&v) else { return };
        if c.count > 0 {
            c.count -= 1;
            return;
        }
        if let (0, true, Some(owed)) = (c.count, placed, owed) {
            c.count = -1;
            owed.push((v, i));
            return;
        }
        here.values.insert(v, State::Free);
        self.error(b, i, v, format!("v{v} has no reference to give away{}", self.history(v)));
    }

    fn alive(&mut self, here: &mut Here, b: Block, i: usize, v: Val) {
        if !alive(here, v) {
            here.values.insert(v, State::Free);
            self.error(b, i, v, format!("v{v} may be freed already{}", self.history(v)));
        }
    }

    fn call(&mut self, here: &mut Here, b: Block, i: usize, op: &Op, out: &[Val], owed: &mut Vec<(Val, usize)>) {
        let (takes, borrows) = self.arguments(op);
        borrows.iter().for_each(|v| self.alive(here, b, i, *v));
        // These two always come back, and what they give is stored in the same place right after.
        let own = matches!(op, Op::Rt(at, _) if ["block_own", "list_own"].contains(&TABLE[*at as usize].name));
        takes.iter().for_each(|v| self.take(here, b, i, *v, own.then_some(&mut *owed)));
        // Also after the others are gone: `text_add(v1, v1)` needs two references.
        borrows.iter().for_each(|v| self.alive(here, b, i, *v));
        let mut alone = false;
        if let Op::Rt(at, _) = op {
            let rt = &TABLE[*at as usize];
            alone = ALONE.contains(&rt.name);
            if !rt.plain && (rt.more_results || rt.results.contains(&Kind::Ptr)) {
                // What it gives may have the same block inside.
                borrows.iter().for_each(|v| not_alone(here, *v));
            }
            if !rt.plain && rt.results.contains(&Kind::Addr) {
                // The map keeps the key. It stays with who has it.
                borrows[1..].iter().for_each(|v| not_alone(here, *v));
            }
        }
        for v in out.iter().filter(|v| self.pointer(**v)) {
            here.values.insert(*v, State::Counted(Counted { count: 1, alone, by: vec![], gone: true, kept: vec![] }));
        }
    }

    fn give_back(&mut self, here: &mut Here, b: Block, last: usize, values: &[Val]) {
        let failed = matches!(self.op(values[0]), Some(Op::Int(n)) if *n != 0);
        let values: Vec<Val> = values.iter().copied().filter(|v| self.pointer(*v)).collect();
        for v in &values {
            if failed && matches!(here.values.get(v), Some(State::Counted(_))) {
                here.values.insert(*v, State::Free);
                self.error(b, last, *v, format!("with status 1 nothing is given back, and v{v} may be more than null{}", self.history(*v)));
            }
            self.take(here, b, last, *v, None);
        }
        for (v, state) in &here.values {
            if let State::Counted(c) = state {
                if c.count > 0 {
                    let text = format!("v{v} still has {}, and nobody releases it{}", references(c.count), self.history(*v));
                    self.error(b, last, *v, text);
                }
            }
        }
    }

    // From one block to the next

    /// What is known on each way out. A status that is not 0 means that all other results are null.
    fn ways<'e>(&self, end: &'e End) -> Vec<(&'e To, Facts)> {
        match end {
            End::Jump(to) => vec![(to, Facts::default())],
            End::Branch(c, a, b) => vec![(a, self.facts(*c, true)), (b, self.facts(*c, false))],
            End::Switch(v, cases, other) => {
                let null = |yes: bool| Facts { null: if yes { self.null_beside(*v) } else { vec![] }, alone: vec![] };
                let mut all: Vec<_> = cases.iter().map(|(n, to)| (to, null(*n != 0))).collect();
                all.push((other, null(cases.iter().any(|(n, _)| *n == 0))));
                all
            }
            End::Ret(_) | End::Trap => vec![],
        }
    }

    fn facts(&self, c: Val, holds: bool) -> Facts {
        let mut facts = Facts::default();
        match self.op(c) {
            Some(Op::One(One::Not, x)) => return self.facts(*x, !holds),
            // `a && b` and `a || b` without a branch: one side is a constant, and when that is not what came out, it was the other one.
            Some(Op::Select(first, a, b)) => {
                let constant = |v: Val| matches!(self.op(v), Some(Op::Bool(x)) if *x != holds);
                let (side, other) = match (constant(*a), constant(*b)) {
                    (false, true) => (true, *a),
                    (true, false) => (false, *b),
                    _ => return facts,
                };
                let (one, two) = (self.facts(*first, side), self.facts(other, holds));
                facts.null = [one.null, two.null].concat();
                facts.alone = [one.alone, two.alone].concat();
            }
            Some(Op::Cmp(o @ (Cmp::Eq | Cmp::Ne), a, b)) => {
                let same = (*o == Cmp::Eq) == holds;
                for (x, y) in [(*a, *b), (*b, *a)] {
                    match (self.op(y), self.op(x)) {
                        (Some(Op::Null), _) if same => facts.null.push(x),
                        // One reference, looked at by the code itself
                        (Some(Op::Int(1)), Some(Op::Load(Mem::Int, p, 0))) if same && self.pointer(*p) => facts.alone.push(*p),
                        (Some(Op::Int(n)), _) if (*n != 0) == same => facts.null.extend(self.null_beside(x)),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        facts
    }
    fn pointers_after(&self, status: Val, first: usize) -> Vec<Val> {
        match self.inst(status) {
            Some(inst) if inst.out[0] == status => inst.out.iter().skip(first).copied().filter(|v| self.pointer(*v)).collect(),
            _ => vec![],
        }
    }
    /// The results that are null when this status is not 0
    fn null_beside(&self, status: Val) -> Vec<Val> {
        match self.op(status) {
            Some(Op::Call(..) | Op::CallPtr(..)) => self.pointers_after(status, 1),
            Some(Op::Rt(at, args)) if TABLE[*at as usize].fails => {
                let change = TABLE[*at as usize].name == "change";
                self.pointers_after(status, 1 + if change { self.count_of_place(args) } else { 0 })
            }
            _ => vec![],
        }
    }

    /// Whether a value is still the same one in this block, and not made anew there
    fn seen(&self, v: Val, block: Block) -> bool {
        self.made[v as usize].is_some_and(|(from, _)| from != block && self.flow.dominates(from, block))
    }

    fn way(&mut self, mut here: Here, b: Block, last: usize, to: &To, facts: Facts) -> Here {
        facts.null.iter().for_each(|v| {
            here.values.insert(*v, State::Free);
        });
        for v in &facts.alone {
            if let Some(State::Counted(c)) = here.values.get_mut(v) {
                c.alone = true;
            }
        }
        // Each parameter gets the reference of its value, or borrows as this did.
        let params = &self.func.blocks[to.block as usize].params;
        let mut moved: Vec<(Val, Val)> = vec![];
        let args: Vec<(usize, Val)> = to.args.iter().copied().enumerate().filter(|(_, v)| self.pointer(*v)).collect();
        for (i, v) in &args {
            let param = NEXT + *i as Val;
            let state = match here.values.get_mut(v) {
                Some(State::Counted(c)) if c.count > 0 => {
                    c.count -= 1;
                    c.kept.push(param);
                    State::Counted(Counted { count: 1, alone: c.alone, by: vec![], gone: true, kept: vec![] })
                }
                // It lives for the same reason. The value itself may be gone on another way to the same block.
                Some(State::Counted(c)) => {
                    let state = c.clone();
                    self.alive(&mut here, b, last, *v);
                    State::Counted(state)
                }
                Some(State::Free) | None => State::Free,
            };
            moved.push((*v, param));
            here.values.insert(param, state);
        }
        // What the next block cannot see must have no reference left.
        let ends: Vec<Val> = here.values.keys().copied().filter(|v| *v < NEXT && !self.seen(*v, to.block)).collect();
        for v in &ends {
            if let Some(State::Counted(c)) = here.values.get(v) {
                if c.count > 0 {
                    let text = format!(
                        "v{v} still has {} on the way to b{}, where nobody knows it{}",
                        references(c.count),
                        to.block,
                        self.history(*v)
                    );
                    self.error(b, last, *v, text);
                }
            }
        }
        // Then other values may not speak of them any more either.
        let old = here.clone();
        let seen = |v: Val| self.seen(v, to.block);
        let stays = |v: Val| v >= NEXT || seen(v);
        for (_, state) in here.values.iter_mut().filter(|(v, _)| stays(**v)) {
            let State::Counted(c) = state else { continue };
            let mut by = vec![];
            for v in std::mem::take(&mut c.by) {
                match keepers(&old, v, &stays) {
                    Some(all) => all.into_iter().filter(|v| !by.contains(v)).collect::<Vec<_>>().into_iter().for_each(|v| by.push(v)),
                    None => c.gone = true,
                }
            }
            by.sort_unstable();
            c.by = by;
            let mut kept: Vec<Val> = vec![];
            for v in std::mem::take(&mut c.kept) {
                // Always alive, or alive with one other value: more than one would mean all of them.
                match keepers(&old, v, &stays).as_deref() {
                    Some([]) => c.gone = false,
                    Some([one]) if !kept.contains(one) => kept.push(*one),
                    _ => {}
                }
            }
            kept.sort_unstable();
            c.kept = kept;
            // Where it was stored may be what keeps it alive on this way, and where it was loaded from on another one. Said in the same
            // words, `join` sees that they are the same.
            if c.gone && !c.kept.is_empty() {
                c.by = vec![c.kept.remove(0)];
                c.gone = false;
            }
        }
        let name = |v: Val| match moved.iter().find(|(from, _)| *from == v && !seen(v)) {
            Some((_, param)) => Some(*param),
            None => seen(v).then_some(v),
        };
        let mut places = vec![];
        for (place, values) in here.places {
            // A place goes on when its block does, or when that has a new name.
            let root = moved.iter().find(|(from, _)| *from == place.root).map(|(_, param)| *param).or(name(place.root));
            let values: Vec<Val> = values.iter().filter_map(|v| name(*v)).collect();
            if let (Some(root), false, true) = (root, values.is_empty(), place.terms.iter().all(|(v, _)| seen(*v))) {
                places.push((Place { root, ..place }, values));
            }
        }
        // Now the parameters can have their real names.
        let real = |v: Val| if v >= NEXT { params[(v - NEXT) as usize] } else { v };
        let values = here.values.into_iter().filter(|(v, _)| stays(*v)).map(|(v, mut state)| {
            if let State::Counted(c) = &mut state {
                c.by.iter_mut().chain(&mut c.kept).for_each(|v| *v = real(*v));
                c.by.sort_unstable();
                c.kept.sort_unstable();
            }
            (real(v), state)
        });
        let values = values.collect();
        for (place, all) in &mut places {
            place.root = real(place.root);
            all.iter_mut().for_each(|v| *v = real(*v));
        }
        Here { values, places }
    }
}

fn references(count: i32) -> String {
    match count {
        0 => "no reference".into(),
        1 => "1 reference".into(),
        n => format!("{n} references"),
    }
}

fn lent(by: Vec<Val>) -> State {
    State::Counted(Counted { count: 0, alone: false, by, gone: false, kept: vec![] })
}

fn not_alone(here: &mut Here, v: Val) {
    if let Some(State::Counted(c)) = here.values.get_mut(&v) {
        c.alone = false;
    }
}

fn alive(here: &Here, v: Val) -> bool {
    fn look(here: &Here, v: Val, open: &mut Vec<Val>) -> bool {
        // In a circle nobody keeps anybody alive.
        if open.contains(&v) {
            return false;
        }
        let Some(State::Counted(c)) = here.values.get(&v) else { return true };
        if c.count != 0 {
            return c.count > 0;
        }
        open.push(v);
        let yes = (!c.gone && c.by.iter().all(|v| look(here, *v, open))) || c.kept.iter().any(|v| look(here, *v, open));
        open.pop();
        yes
    }
    look(here, v, &mut vec![])
}

/// The values that stay and that have to be alive so that `v` is, or `None` when it is dead
fn keepers(here: &Here, v: Val, stays: &dyn Fn(Val) -> bool) -> Option<Vec<Val>> {
    fn look(here: &Here, v: Val, stays: &dyn Fn(Val) -> bool, open: &mut Vec<Val>) -> Option<Vec<Val>> {
        if stays(v) {
            return Some(vec![v]);
        }
        if open.contains(&v) {
            return None;
        }
        let Some(State::Counted(c)) = here.values.get(&v) else { return Some(vec![]) };
        if c.count > 0 {
            // It is lost, which is said already.
            return Some(vec![]);
        }
        open.push(v);
        let mut all = if c.gone { None } else { Some(vec![]) };
        for v in &c.by {
            all = match (all, look(here, *v, stays, open)) {
                (Some(all), Some(more)) => Some([all, more].concat()),
                _ => None,
            };
        }
        let all = all.or_else(|| c.kept.iter().find_map(|v| look(here, *v, stays, open)));
        open.pop();
        all
    }
    look(here, v, stays, &mut vec![])
}

/// What holds on both ways
fn join(a: &Here, b: &Here) -> Here {
    let mut values = a.values.clone();
    for (v, other) in &b.values {
        let state = match (values.get(v), other) {
            (None | Some(State::Free), x) | (Some(x), State::Free) => x.clone(),
            // Where the counts are not the same, `report` says so.
            (Some(State::Counted(x)), State::Counted(y)) => {
                let mut by = [&x.by[..], &y.by[..]].concat();
                by.sort_unstable();
                by.dedup();
                State::Counted(Counted {
                    count: x.count,
                    alone: x.alone && y.alone,
                    by,
                    gone: x.gone || y.gone,
                    kept: x.kept.iter().copied().filter(|v| y.kept.contains(v)).collect(),
                })
            }
        };
        values.insert(*v, state);
    }
    let mut places = vec![];
    for (place, all) in &a.places {
        let Some((_, other)) = b.places.iter().find(|(p, _)| p == place) else { continue };
        let both: Vec<Val> = all.iter().copied().filter(|v| other.contains(v)).collect();
        if !both.is_empty() {
            places.push((place.clone(), both));
        }
    }
    Here { values, places }
}
