//! A function while it is lowered: its variables, who owns what, the way out after an error, steps, memory and the runtime.
//!
//! A value is a row of parts, as `layout` says, and each part is a value of the IR. `V::temp` says who owns the objects in it: the code
//! that has the value, or somebody else who stays alive for as long as it is used. `owned` is the list of everything that has to be
//! released when something fails now: variables and values that wait for others.
use crate::live::Live;
use crate::program::Lower;
use crate::ssa::{Known, Ssa};
use std::collections::HashMap;
use std::rc::Rc;
use tanda_core::hir::{Expr, ExprKind};
use tanda_core::{Span, Type};
use tanda_ir::object::{BODY, LEN};
use tanda_ir::{Bin, Block, Cmp, End, Mem, Op, Val, NONE};
use tanda_rt::layout::{Field, Kind, Part, Ty};

/// A value in registers
#[derive(Debug, Clone)]
pub struct V {
    pub ty: Ty,
    pub parts: Vec<Val>,
    /// Whoever has it owns its objects, and has to hand them over or release them.
    pub temp: bool,
}

/// A variable. Each part is a variable of `Ssa`.
#[derive(Debug, Clone)]
pub struct Var {
    pub ty: Ty,
    pub parts: Vec<u32>,
    /// False: somebody else owns what is in it, for as long as it can be read. It never changes, and nothing is moved out of it.
    pub owner: bool,
}

/// Something to release when the code leaves. A variable whose value was moved has null in its place.
#[derive(Debug, Clone)]
pub enum Own {
    Var(u32),
    Temp(Ty, Vec<Val>),
}

pub struct Loop {
    pub again: Block,
    pub out: Block,
    /// Length of `owned` outside of its body
    pub height: usize,
    /// The place where its turns are counted, and whether `continue` counts one
    pub turn: Option<Span>,
}

/// Where the result of `return` goes
#[derive(Clone)]
pub enum Exit {
    Leave,
    Jump { block: Block, result: Vec<u32>, height: usize },
}

/// The names of a function, or of a lambda that becomes part of one
pub struct Scope {
    pub vars: Vec<u32>,
    pub live: Rc<Live>,
    pub exit: Exit,
    pub result: Ty,
    pub loops: Vec<Loop>,
}

struct Handler {
    block: Block,
    height: usize,
}

pub struct Fun<'a, 'e> {
    pub up: &'a mut Lower<'e>,
    pub s: Ssa,
    pub scope: Scope,
    pub vars: Vec<Var>,
    pub owned: Vec<Own>,
    handlers: Vec<Handler>,
    /// The ways out that exist: after this object is released, go on there.
    ways: HashMap<(Block, Val), Block>,
    fail: Option<Block>,
    /// Memory of the frame that nobody uses now, by its size
    free: Vec<(u32, u32)>,
}

pub const NO_VAR: u32 = u32::MAX;

impl<'a, 'e> Fun<'a, 'e> {
    pub fn new(up: &'a mut Lower<'e>, s: Ssa, slots: u32, live: Live, result: Ty) -> Fun<'a, 'e> {
        let scope = Scope { vars: vec![NO_VAR; slots as usize], live: Rc::new(live), exit: Exit::Leave, result, loops: vec![] };
        Fun { up, s, scope, vars: vec![], owned: vec![], handlers: vec![], ways: HashMap::new(), fail: None, free: vec![] }
    }

    // Types

    pub fn ty(&mut self, ty: &Type) -> Ty {
        self.up.tables.types.add(ty)
    }
    pub fn kind(&self, ty: Ty) -> Kind {
        self.up.tables.types.get(ty).kind.clone()
    }
    pub fn parts_of(&self, ty: Ty) -> Vec<Part> {
        self.up.tables.types.get(ty).parts.clone()
    }
    pub fn size(&self, ty: Ty) -> u32 {
        self.up.tables.types.get(ty).size
    }
    /// Whether some part is an object
    pub fn heap(&self, ty: Ty) -> bool {
        self.up.tables.types.get(ty).parts.iter().any(|p| p.object.is_some())
    }
    /// The parts of a field in a row of parts
    pub fn range(&self, field: Field) -> std::ops::Range<usize> {
        let first = field.first as usize;
        first..first + self.up.tables.types.get(field.ty).parts.len()
    }

    // Values

    pub fn undef(&mut self, ty: Ty) -> V {
        let parts = self.parts_of(ty).iter().map(|p| self.s.zero(p.mem.ty())).collect();
        V { ty, parts, temp: false }
    }
    pub fn unit(&mut self) -> V {
        let ty = self.ty(&Type::Unit);
        V { ty, parts: vec![], temp: false }
    }
    pub fn plain(&mut self, ty: &Type, value: Val) -> V {
        V { ty: self.ty(ty), parts: vec![value], temp: false }
    }
    pub fn object(&mut self, ty: Ty, value: Val) -> V {
        V { ty, parts: vec![value], temp: true }
    }
    /// The only part of a value. In code that nobody gets to there can be none.
    pub fn one(&mut self, v: &V) -> Val {
        v.parts.first().copied().unwrap_or_else(|| self.s.int(0))
    }

    pub fn retain(&mut self, ty: Ty, parts: &[Val]) {
        for (part, v) in self.parts_of(ty).iter().zip(parts) {
            if part.object.is_some() && !self.s.fixed(*v) {
                self.s.op(Op::Retain { object: *v, maybe: part.null });
            }
        }
    }
    pub fn release(&mut self, ty: Ty, parts: &[Val]) {
        for (part, v) in self.parts_of(ty).iter().zip(parts) {
            if let (Some(ty), false) = (part.object, self.s.fixed(*v)) {
                self.s.op(Op::Release { object: *v, ty, maybe: part.null });
            }
        }
    }
    /// The parts, with their owners.
    pub fn keep(&mut self, v: V) -> Vec<Val> {
        if !v.temp {
            self.retain(v.ty, &v.parts);
        }
        v.parts
    }
    /// Nobody needs this value any more.
    pub fn done(&mut self, v: &V) {
        if v.temp {
            self.release(v.ty, &v.parts);
        }
    }

    // Variables

    pub fn new_var(&mut self, ty: Ty, parts: &[Val], owner: bool) -> u32 {
        let vars = self.parts_of(ty).iter().map(|p| self.s.var(p.mem.ty())).collect();
        self.vars.push(Var { ty, parts: vars, owner });
        let var = self.vars.len() as u32 - 1;
        self.write(var, parts);
        var
    }
    pub fn write(&mut self, var: u32, parts: &[Val]) {
        for (i, v) in parts.iter().enumerate() {
            self.s.write(self.vars[var as usize].parts[i], *v);
        }
    }
    pub fn read(&mut self, var: u32) -> Vec<Val> {
        (0..self.vars[var as usize].parts.len()).map(|i| self.s.read(self.vars[var as usize].parts[i])).collect()
    }
    /// The variable of a slot
    pub fn var(&self, slot: u32) -> u32 {
        self.scope.vars[slot as usize]
    }
    /// A variable that owns this value and is released when `owned` gets shorter.
    pub fn owner(&mut self, ty: Ty, parts: &[Val]) -> u32 {
        let var = self.new_var(ty, parts, true);
        if self.heap(ty) {
            self.owned.push(Own::Var(var));
        }
        var
    }
    /// Takes the objects out of some parts of a variable.
    pub fn take(&mut self, var: u32, first: usize, count: usize) -> Vec<Val> {
        let parts = self.parts_of(self.vars[var as usize].ty);
        let mut out = vec![];
        for i in first..first + count {
            let of = self.vars[var as usize].parts[i];
            out.push(self.s.read(of));
            if parts[i].object.is_some() {
                let null = self.s.op(Op::Null);
                self.s.write(of, null);
            }
        }
        out
    }

    // Owners

    pub fn mark(&self) -> usize {
        self.owned.len()
    }
    /// Until `owned` is this long again, an error releases this value.
    pub fn hold(&mut self, v: &V) {
        if v.temp && self.heap(v.ty) {
            self.owned.push(Own::Temp(v.ty, v.parts.clone()));
        }
    }
    /// Somebody else owns everything from there on now.
    pub fn forget(&mut self, mark: usize) {
        self.owned.truncate(mark);
    }
    /// Releases everything from there on. It stays in the list, for the code that is written next.
    pub fn clear(&mut self, mark: usize) {
        for i in (mark..self.owned.len()).rev() {
            match self.owned[i].clone() {
                Own::Var(var) => {
                    let parts = self.read(var);
                    self.release(self.vars[var as usize].ty, &parts);
                }
                Own::Temp(ty, parts) => self.release(ty, &parts),
            }
        }
    }
    pub fn end(&mut self, mark: usize) {
        self.clear(mark);
        self.owned.truncate(mark);
    }

    // Errors

    /// Something is written in another block, and then the present one goes on.
    fn aside(&mut self, block: Block, write: impl FnOnce(&mut Self)) {
        let here = self.s.b.block;
        self.s.go(block);
        write(self);
        self.s.go(here);
    }

    /// Where an error goes from here: the block that releases all that is owned now and leaves the function, or goes on behind `try`.
    pub fn way_out(&mut self) -> Block {
        let (mut to, height) = match (self.handlers.last(), self.fail) {
            (Some(h), _) => (h.block, h.height),
            (None, Some(fail)) => (fail, 0),
            (None, None) => {
                let fail = self.s.cold();
                self.aside(fail, |me| me.s.end_with(End::Fail));
                self.fail = Some(fail);
                (fail, 0)
            }
        };
        for i in height..self.owned.len() {
            let (ty, values) = match self.owned[i].clone() {
                Own::Var(var) => (self.vars[var as usize].ty, self.read(var)),
                Own::Temp(ty, parts) => (ty, parts),
            };
            for (part, v) in self.parts_of(ty).into_iter().zip(values) {
                let Some(ty) = part.object else { continue };
                if self.s.fixed(v) {
                    continue;
                }
                to = match self.ways.get(&(to, v)) {
                    Some(way) => *way,
                    None => {
                        let way = self.s.cold();
                        self.aside(way, |me| {
                            me.s.op(Op::Release { object: v, ty, maybe: part.null });
                            me.s.jump(to, &[]);
                        });
                        self.ways.insert((to, v), way);
                        way
                    }
                };
            }
        }
        to
    }

    /// Leaves when the last call failed. With a place when nobody has given it one.
    pub fn leave_if(&mut self, failed: Val, place: Option<Span>) {
        if self.s.dead() {
            return;
        }
        let (out, next) = (self.way_out(), self.s.block(&[]));
        match place {
            None => self.s.branch(failed, out, next),
            Some(span) => {
                let site = self.s.cold();
                self.s.branch(failed, site, next);
                self.s.enter(site);
                self.s.place(span.start, span.end);
                self.s.jump(out, &[]);
            }
        }
        self.s.enter(next);
    }

    /// Makes an error here and leaves with it. What is written after this is never reached.
    pub fn raise(&mut self, name: &str, args: &[Val], span: Span) {
        self.rt(name, args);
        self.s.place(span.start, span.end);
        let out = self.way_out();
        self.s.jump(out, &[]);
        let next = self.s.block(&[]);
        self.s.enter(next);
    }

    /// Runs something seldom, when `cond` is true. It may leave or come back.
    pub fn seldom(&mut self, cond: Val, run: impl FnOnce(&mut Self)) {
        if self.s.dead() {
            return;
        }
        let (site, next) = (self.s.cold(), self.s.block(&[]));
        self.s.branch(cond, site, next);
        self.s.enter(site);
        run(self);
        self.s.jump(next, &[]);
        self.s.enter(next);
    }

    /// Errors go to a new block from now on.
    pub fn catch(&mut self) -> Block {
        let block = self.s.cold();
        self.handlers.push(Handler { block, height: self.owned.len() });
        block
    }
    pub fn end_catch(&mut self) {
        self.handlers.pop();
    }

    /// One of two values, each made in its own block. Both own what they give.
    pub fn either(&mut self, cond: Val, ty: Ty, yes: impl FnOnce(&mut Self) -> Vec<Val>, no: impl FnOnce(&mut Self) -> Vec<Val>) -> Vec<Val> {
        let (a, b, end) = (self.s.block(&[]), self.s.block(&[]), self.s.block(&[]));
        let out = self.result_vars(ty);
        self.s.branch(cond, a, b);
        self.s.enter(a);
        let parts = yes(self);
        self.write_all(&out, &parts);
        self.s.jump(end, &[]);
        self.s.enter(b);
        let parts = no(self);
        self.write_all(&out, &parts);
        self.s.jump(end, &[]);
        self.s.enter(end);
        self.read_all(&out)
    }

    /// Variables for a value that several blocks make
    pub fn result_vars(&mut self, ty: Ty) -> Vec<u32> {
        self.parts_of(ty).iter().map(|p| self.s.var(p.mem.ty())).collect()
    }
    pub fn write_all(&mut self, vars: &[u32], parts: &[Val]) {
        vars.iter().zip(parts).for_each(|(var, v)| self.s.write(*var, *v));
    }
    pub fn read_all(&mut self, vars: &[u32]) -> Vec<Val> {
        vars.iter().map(|var| self.s.read(*var)).collect()
    }

    // The runtime

    /// Calls a function of the runtime: its result, and whether it failed. `NONE` for what it does not have.
    pub fn rt(&mut self, name: &str, args: &[Val]) -> (Val, Val) {
        let index = self.up.runtime(name);
        let sig = &self.up.module.runtime[index as usize].sig;
        let (outs, results, fails) = (sig.outs(), sig.results.len() as u32, sig.fails);
        let out = self.s.b.emit(Op::CallRuntime(index, args.to_vec()), &outs);
        (if results > 0 { out } else { NONE }, if fails { out + results } else { NONE })
    }
    /// The same, and an error of it belongs to this place.
    pub fn call(&mut self, name: &str, args: &[Val], span: Span) -> Val {
        let (out, failed) = self.rt(name, args);
        self.leave_if(failed, Some(span));
        out
    }
    pub fn number(&mut self, ty: Ty) -> Val {
        self.s.int(ty as i64)
    }

    // Steps

    pub fn step(&mut self, steps: Val, span: Span) {
        let empty = self.s.op(Op::Step(steps));
        self.seldom(empty, |me| {
            me.call("more", &[steps], span);
        });
    }
    pub fn steps(&mut self, steps: i64, span: Span) {
        let steps = self.s.int(steps);
        self.step(steps, span);
    }

    /// What the value weighs. None: nothing, whatever is in it.
    pub fn weight(&mut self, v: &V) -> Option<Val> {
        let shift = match self.kind(v.ty) {
            Kind::Str | Kind::Bytes => 10,
            Kind::List(_) => 5,
            Kind::Map(_) => 4,
            Kind::Json => return Some(self.rt("json_weight", &v.parts).0),
            _ => return None,
        };
        let object = *v.parts.first()?;
        if let Some(Known::Static(length)) = self.s.known(object) {
            return (length >> shift != 0).then(|| self.s.int(length >> shift));
        }
        let (length, shift) = (self.s.load(Mem::I64, object, LEN), self.s.int(shift));
        Some(self.s.bin(Bin::ShrZero, length, shift))
    }
    /// Counts the weight of this value.
    pub fn pay(&mut self, v: &V, span: Span) {
        if let Some(weight) = self.weight(v) {
            self.step(weight, span);
        }
    }

    // Memory

    /// Room in the frame, until `give_back`.
    pub fn room(&mut self, bytes: u32) -> (u32, Val) {
        let bytes = bytes.max(8).next_multiple_of(16);
        let known = self.free.iter().position(|(_, size)| *size == bytes);
        let slot = known.map_or_else(|| self.s.b.slot(bytes), |i| self.free.swap_remove(i).0);
        (slot, self.s.op(Op::Slot(slot)))
    }
    pub fn give_back(&mut self, slot: u32) {
        let bytes = self.s.b.func.slots[slot as usize];
        self.free.push((slot, bytes));
    }
    /// The value in memory. Nothing changes about its owners.
    pub fn spill(&mut self, ty: Ty, parts: &[Val]) -> (u32, Val) {
        let (slot, at) = self.room(self.size(ty));
        self.put(at, 0, ty, parts);
        (slot, at)
    }
    pub fn put(&mut self, base: Val, at: i32, ty: Ty, parts: &[Val]) {
        for (part, v) in self.parts_of(ty).iter().zip(parts) {
            self.s.store(part.mem, base, at + part.at as i32, *v);
        }
    }
    pub fn get(&mut self, base: Val, at: i32, ty: Ty) -> Vec<Val> {
        self.parts_of(ty).iter().map(|part| self.s.load(part.mem, base, at + part.at as i32)).collect()
    }

    /// Puts parts into a new box. It takes their owners, also when it fails.
    pub fn boxed(&mut self, ty: Ty, inner: Ty, parts: Vec<Val>, span: Span) -> Vec<Val> {
        let mark = self.mark();
        self.hold(&V { ty: inner, parts: parts.clone(), temp: true });
        let size = self.s.int(self.size(inner) as i64);
        let object = self.call("new", &[size], span);
        self.forget(mark);
        self.put(object, BODY, inner, &parts);
        debug_assert!(matches!(self.kind(ty), Kind::Boxed(_)));
        vec![object]
    }
    /// A value of this type from the parts that it has outside of a box.
    pub fn closed(&mut self, ty: Ty, parts: Vec<Val>, span: Span) -> V {
        let parts = if let Kind::Boxed(inner) = self.kind(ty) { self.boxed(ty, inner, parts, span) } else { parts };
        V { ty, parts, temp: true }
    }
    /// The same value outside of its box. Its parts belong to the box.
    pub fn open(&mut self, v: &V) -> (Ty, Vec<Val>) {
        let Kind::Boxed(inner) = self.kind(v.ty) else { return (v.ty, v.parts.clone()) };
        let object = self.one(v);
        (inner, self.get(object, BODY, inner))
    }

    /// Where a field of a record or tuple is, in a box or not
    pub fn field_of(&self, ty: Ty, i: usize) -> Option<Field> {
        match &self.up.tables.types.get(ty).kind {
            Kind::Boxed(inner) => self.field_of(*inner, i),
            Kind::Fields(fields) => fields.get(i).copied(),
            _ => None,
        }
    }
    /// Where something that a variant carries is
    pub fn payload_of(&self, ty: Ty, variant: u32, i: usize) -> Option<Field> {
        match &self.up.tables.types.get(ty).kind {
            Kind::Boxed(inner) => self.payload_of(*inner, variant, i),
            Kind::Option { item, .. } => Some(*item),
            Kind::Variants(variants) => variants.get(variant as usize)?.get(i).copied(),
            _ => None,
        }
    }
    /// A piece of a value, which still belongs to the whole.
    pub fn part(&mut self, v: &V, field: Option<Field>) -> V {
        let Some(field) = field.filter(|_| !v.parts.is_empty() || !self.s.dead()) else { return self.unit() };
        let parts = if matches!(self.kind(v.ty), Kind::Boxed(_)) {
            let base = self.one(v);
            self.get(base, BODY + field.at as i32, field.ty)
        } else {
            v.parts[self.range(field)].to_vec()
        };
        V { ty: field.ty, parts, temp: false }
    }
    /// The same. When the whole value is owned the piece is taken out of it, and the rest is released.
    pub fn unpack(&mut self, v: &V, field: Option<Field>) -> V {
        let piece = self.part(v, field);
        let (true, Some(field)) = (v.temp, field) else { return piece };
        if matches!(self.kind(v.ty), Kind::Boxed(_)) {
            self.retain(piece.ty, &piece.parts);
            self.done(v);
        } else {
            let null = self.s.op(Op::Null);
            let mut rest = v.parts.clone();
            rest[self.range(field)].fill(null);
            self.release(v.ty, &rest);
        }
        V { temp: true, ..piece }
    }

    /// The number of a variant. An Option that uses null has none.
    pub fn is_variant(&mut self, v: &V, variant: u32) -> Val {
        match self.kind(v.ty) {
            Kind::Option { null: Some(at), .. } => {
                let null = self.s.op(Op::Null);
                self.s.compare(if variant == 0 { Cmp::Eq } else { Cmp::Ne }, v.parts[at as usize], null)
            }
            Kind::Boxed(inner) => {
                let base = self.one(v);
                match self.kind(inner) {
                    Kind::Variants(_) | Kind::Option { null: None, .. } => {
                        let (tag, want) = (self.s.load(Mem::U32, base, BODY), self.s.int(variant as i64));
                        self.s.compare(Cmp::Eq, tag, want)
                    }
                    _ => {
                        let (ty, parts) = self.open(v);
                        self.is_variant(&V { ty, parts, temp: false }, variant)
                    }
                }
            }
            _ => {
                let (tag, want) = (self.one(v), self.s.int(variant as i64));
                self.s.compare(Cmp::Eq, tag, want)
            }
        }
    }
    /// `Some(x)`, `Err(x)` or a variant of an enum. It takes the owners of its arguments.
    pub fn variant(&mut self, ty: Ty, variant: u32, args: &[Vec<Val>], span: Span) -> V {
        let flat = if let Kind::Boxed(inner) = self.kind(ty) { inner } else { ty };
        let mut parts = self.undef(flat).parts;
        let fields = match self.kind(flat) {
            Kind::Option { item, null } => {
                if null.is_none() {
                    parts[0] = self.s.int(variant as i64);
                }
                if variant == 1 { vec![item] } else { vec![] }
            }
            Kind::Variants(variants) => {
                parts[0] = self.s.int(variant as i64);
                variants[variant as usize].clone()
            }
            _ => vec![],
        };
        for (field, arg) in fields.iter().zip(args) {
            parts[self.range(*field)].copy_from_slice(arg);
        }
        self.closed(ty, parts, span)
    }

    // Reading ahead

    /// The variable that a path such as `x.a[i]` begins with, when its value can be used without an owner of its own
    pub fn root(e: &Expr) -> Option<u32> {
        match &e.kind {
            ExprKind::Local(slot) => Some(*slot),
            ExprKind::Field(a, _) => Self::root(a),
            ExprKind::Index(a, _) if matches!(a.ty, Type::List(_) | Type::Map(..)) => Self::root(a),
            ExprKind::Block { items, value: true } if items.len() == 1 => Self::root(&items[0]),
            _ => None,
        }
    }
    pub fn disturbed(&self, slot: u32, later: &[&Expr]) -> bool {
        later.iter().any(|e| self.scope.live.disturbs(e, slot))
    }
}
